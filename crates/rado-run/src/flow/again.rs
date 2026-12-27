//! What the stages of a changed flow do with the rows of its last run (EDT-23).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rado_bot::stage::{Stage, Work as Defined};
use rado_bot::{Bot, Checked, Flow};
use serde_json::{Map, Value, json};

use super::history::{FlowHistory, Stages};
use super::store::StoreFile;
use super::way::Way;
use super::work::{Row, Values};
use super::{Building, FlowEvent, Shared, Tell, has_store};
use crate::browser::{SessionOptions, SharedBrowser};
use crate::convert;
use crate::error::Error;
use crate::history::lines_of;
use crate::run::{Next, Options};
use crate::secret::Secrets;
use crate::trace::{PASSED_ROWS, STORE};

/// How long it may take. Only scripts take long.
const LIMIT: Duration = Duration::from_secs(30);

/// The rows after a stage of a flow as it is now, from those that its last run kept. No bot runs
/// for it, and no file of the person is read.
#[derive(Debug, Clone)]
pub struct Again {
    /// The folder of the run.
    run: PathBuf,
    stage: String,
    /// `None` if the rows are those of the run.
    made: Option<Made>,
    /// The stages that are others than in the run, though the rows of a bot or file are from there.
    changed: Vec<String>,
}

/// Rows that were worked out anew.
#[derive(Debug, Clone)]
struct Made {
    stages: Stages,
    /// The rows after each stage, as the trace has them.
    passed: Vec<Value>,
    /// How it went, like that of a run.
    summary: Value,
    /// Whether the run had more rows than it kept.
    is_part: bool,
    /// Why there are no more.
    error: Option<String>,
}

impl Again {
    /// Works out the rows after `stage`. `run` is the folder of the last run, and `given` are the
    /// inputs that the next one would have. Scripts run in the browser that `session` describes,
    /// but never in one that a person uses.
    pub async fn new(
        run: PathBuf,
        checked: &Checked,
        given: &Map<String, Value>,
        stage: &str,
        session: &SessionOptions,
    ) -> Result<Self, String> {
        let history = FlowHistory::read_stages(run.clone())?;
        let inputs = inputs(&checked.flow, given, &history.summary()["inputs"])?;
        let look = Look::new(&run, checked, &history, &inputs)?;
        if look.now.get(stage).is_none() {
            return Err(format!("there is no stage {stage:?} in the flow"));
        }
        let mut found = Found::default();
        let is_kept = look.find(stage, &mut found)?;
        let mut behind = BTreeSet::new();
        found.sites.iter().for_each(|id| look.up(id, &mut behind));
        let ids = look.now.all.iter().filter_map(|stage| stage["id"].as_str());
        let changed = ids.filter(|id| behind.contains(*id) && look.is_changed(id));
        let changed = changed.map(str::to_owned).collect();
        let made = match is_kept {
            true => None,
            false => {
                let browser = SessionOptions {
                    args: session.args.clone(),
                    ..Default::default()
                };
                Some(look.make(stage, &found, inputs, browser).await?)
            }
        };
        Ok(Self {
            run,
            stage: stage.to_owned(),
            made,
            changed,
        })
    }

    /// Whether the rows are not those of the run itself.
    pub fn is_made(&self) -> bool {
        self.made.is_some()
    }

    /// The run with these rows, to find where their values came from.
    pub fn history(&self) -> Result<FlowHistory, String> {
        let history = FlowHistory::read_stages(self.run.clone())?;
        Ok(match &self.made {
            Some(made) => history.with(
                made.stages.clone(),
                made.passed.clone(),
                made.summary.clone(),
            ),
            None => history,
        })
    }

    /// The rows, compared as by [`FlowHistory::compared`]. `isAgain` says that they were worked out
    /// anew, `isPart` that the run had more than it kept, and `error` why there are no more.
    /// `changed` are the stages whose older version the rows are from.
    pub fn compared(&self) -> Result<Value, String> {
        let mut found = self.history()?.compared(&self.stage)?;
        found["changed"] = self.changed.clone().into();
        if let Some(made) = &self.made {
            found["isAgain"] = true.into();
            found["isPart"] = made.is_part.into();
            found["error"] = made.error.clone().into();
        }
        Ok(found)
    }
}

/// The inputs that stages see. Secret ones only go to bots. One that nobody gave is as it was in
/// the run.
fn inputs(
    flow: &Flow,
    given: &Map<String, Value>,
    last: &Value,
) -> Result<Map<String, Value>, String> {
    let mut declared = flow.inputs.clone();
    declared.retain(|_, input| !input.secret);
    let mut given = given.clone();
    given.retain(|name, _| declared.contains_key(name));
    for (name, input) in &mut declared {
        input.required = false;
        if let (None, false, Some(last)) =
            (&input.default, given.contains_key(name), last.get(name))
        {
            given.insert(name.clone(), last.clone());
        }
    }
    convert::inputs(&declared, &given).map_err(|errors| {
        let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
        errors.join("; ")
    })
}

/// The flow as it is now beside that of the run.
struct Look<'c> {
    run: &'c Path,
    checked: &'c Checked,
    now: Stages,
    then: Stages,
    /// What the run kept after each stage, and how it went.
    lines: Vec<Value>,
    summary: &'c Value,
    /// The inputs that have another value than in the run.
    inputs: Vec<String>,
}

/// What the rows after a stage are made from.
#[derive(Default)]
struct Found {
    /// The stages whose rows are taken from the run.
    starts: BTreeSet<String>,
    /// The bots and files whose rows these are, in the end.
    sites: BTreeSet<String>,
    /// The stages that work again.
    made: BTreeSet<String>,
}

/// Whether a stage gets its rows from elsewhere.
fn is_site(stage: &Value) -> bool {
    stage["do"] == "bot" || stage["do"] == "read"
}

/// The ids of the last stages in this one, which give it rows.
fn inner(stage: &Value) -> Vec<&str> {
    let sources = stage["sources"].as_array().into_iter().flatten();
    let lists = sources.chain(stage.get("stages"));
    let last = lists.filter_map(|stages| stages.as_array()?.last()?["id"].as_str());
    last.collect()
}

/// The stage without those in it.
fn own(stage: &Value) -> Value {
    let mut own = stage.clone();
    if let Some(own) = own.as_object_mut() {
        own.shift_remove("sources");
        own.shift_remove("stages");
    }
    own
}

impl<'c> Look<'c> {
    fn new(
        run: &'c Path,
        checked: &'c Checked,
        history: &'c FlowHistory,
        inputs: &Map<String, Value>,
    ) -> Result<Self, String> {
        let source = std::fs::read_to_string(run.join("flow.json"));
        let source = source.map_err(|e| format!("cannot read the flow of the run: {e}"))?;
        // Written in the same way as the one now, or what only looks different would be changed.
        let then = Flow::parse(&source, &mut |path| {
            let bot = checked.bots.get(path);
            bot.map(|(_, source)| source.clone())
                .ok_or_else(|| "it is not in the flow any more".to_owned())
        });
        let then = match then {
            Ok(then) => then.flow.to_json(),
            Err(_) => serde_json::from_str(&source).unwrap_or_default(),
        };
        let summary = history.summary();
        let last = &summary["inputs"];
        let other = inputs.iter().filter(|(name, value)| last[*name] != **value);
        Ok(Self {
            run,
            checked,
            now: Stages::of(&checked.flow.to_json()),
            then: Stages::of(&then),
            lines: history.lines()?,
            summary,
            inputs: other.map(|(name, _)| name.clone()).collect(),
        })
    }

    /// Finds what the rows after a stage are made from. Returns whether they are those of the run.
    fn find(&self, id: &str, found: &mut Found) -> Result<bool, String> {
        let stage = self.now.get(id).unwrap_or(&Value::Null);
        if is_site(stage) {
            let is_same = |then: &&Value| then["do"] == stage["do"] && then["bot"] == stage["bot"];
            if self.then.get(id).filter(is_same).is_none() {
                return Err(format!("{id} has not run yet"));
            }
            found.sites.insert(id.to_owned());
            return Ok(true);
        }
        let before = self.now.before.get(id).map(String::as_str);
        let sources: Vec<_> = before.into_iter().chain(inner(stage)).collect();
        let mut kept = Vec::new();
        for source in &sources {
            if self.find(source, found)? {
                kept.push(*source);
            }
        }
        if kept.len() == sources.len() && !self.is_changed(id) {
            return Ok(true);
        }
        found.starts.extend(kept.into_iter().map(str::to_owned));
        found.made.insert(id.to_owned());
        Ok(false)
    }

    /// Adds a stage and all that its rows come through.
    fn up(&self, id: &str, all: &mut BTreeSet<String>) {
        if !all.insert(id.to_owned()) {
            return;
        }
        let before = self.now.before.get(id).map(String::as_str);
        let inner = self.now.get(id).map(inner).unwrap_or_default();
        before
            .into_iter()
            .chain(inner)
            .for_each(|id| self.up(id, all));
    }

    /// Whether a stage is not what it was in the run, whatever became of those before it.
    fn is_changed(&self, id: &str) -> bool {
        let (Some(now), Some(then)) = (self.now.get(id), self.then.get(id)) else {
            return true;
        };
        own(now) != own(then)
            || inner(now) != inner(then)
            || self.now.before.get(id) != self.then.before.get(id)
            || self.has_other_input(now)
            || self.has_other_bot(now)
    }

    fn has_other_input(&self, stage: &Value) -> bool {
        let text = own(stage).to_string();
        // What a script does with `input` is not known.
        let is_script = text.contains("\"js\":") && text.contains("input");
        let mut names = self.inputs.iter();
        names.any(|name| is_script || text.contains(&format!("${{input.{name}}}")))
    }

    fn has_other_bot(&self, stage: &Value) -> bool {
        let bot = stage["bot"]
            .as_str()
            .and_then(|bot| self.checked.bots.get(bot));
        let Some((bot, _)) = bot else {
            return false;
        };
        let here = |line: &&Value| line["stage"] == stage["id"];
        let runs = self.lines.iter().filter(here);
        let mut runs = runs.filter_map(|line| line["way"].as_array()?.last()?["run"].as_str());
        let read = |run: &str| {
            let path = self.run.parent()?.join(run).join("bot.json");
            Bot::parse(&std::fs::read_to_string(path).ok()?).ok()
        };
        let then = runs.next().and_then(read).or_else(|| {
            // It gave no rows. The events can be many, so they are only read then.
            let events = lines_of(&self.run.join("events.jsonl")).ok()?;
            let mut events = events.iter().filter(here);
            read(events.find(|event| event["event"] == "run")?["run"].as_str()?)
        });
        then.is_some_and(|then| then != *bot)
    }

    /// Gives the rows of the run to the stages after them.
    async fn make(
        &self,
        id: &str,
        found: &Found,
        inputs: Map<String, Value>,
        browser: SessionOptions,
    ) -> Result<Made, String> {
        let stages = up_to(&self.checked.flow.stages, id).unwrap_or_default();
        let text = |name: &str| self.summary[name].as_str().unwrap_or_default().to_owned();
        let values = Values {
            inputs: inputs.clone(),
            id: text("run"),
            time: text("started"),
        };
        let store = has_store(stages).then(|| {
            StoreFile::compare(
                &self.run.join(STORE),
                Secrets::default(),
                values.time.clone(),
            )
        });
        let store = store.transpose()?.map(Arc::new);
        let counts = self.summary["stages"].as_array();
        let mut is_part = false;
        let mut kept = HashMap::new();
        for start in &found.starts {
            let stage: Arc<str> = start.as_str().into();
            let lines = self.lines.iter().filter(|line| line["stage"] == **start);
            let rows: Vec<_> = lines
                .map(|line| {
                    let mut row = Row::from(line["row"].as_object().cloned().unwrap_or_default());
                    let way = line["way"].as_array().cloned().unwrap_or_default();
                    row.way = Way::kept(&stage, way);
                    row
                })
                .collect();
            let mut counts = counts.into_iter().flatten();
            let count = counts.find(|count| count["stage"] == **start);
            let count = count.and_then(|count| count["out"].as_u64());
            is_part |= count > Some(rows.len() as u64);
            kept.insert(start.clone(), rows);
        }
        let building = Building {
            checked: self.checked,
            values: &values,
            store: store.as_ref(),
            shares: HashMap::new(),
            most: None,
            kept,
        };
        let chain = building.chain(stages);
        let mut chain = chain.map_err(|errors| {
            let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
            errors.join("; ")
        })?;
        let browser = Arc::new(SharedBrowser::new(browser));
        let shared = Shared {
            values,
            scripts: browser.clone(),
            browser,
            open_inputs: inputs,
            options: Options::default(),
            tells_all_rows: true,
            is_again: true,
            tracing: None,
        };

        let is_made = |stage: &str| found.made.contains(stage);
        let of_run = self.lines.iter();
        let of_run = of_run.filter(|line| !line["stage"].as_str().is_some_and(is_made));
        let mut passed: Vec<_> = of_run.cloned().collect();
        let mut went = HashMap::<String, usize>::new();
        let mut on_event = |event: FlowEvent<'_>| {
            if let FlowEvent::Passed { stage, row, way } = event
                && is_made(stage)
            {
                let count = went.entry(stage.to_owned()).or_default();
                *count += 1;
                if *count <= PASSED_ROWS {
                    passed.push(json!({ "stage": stage, "row": row, "way": way }));
                }
            }
            Next::Continue(())
        };
        let secrets = Secrets::default();
        let mut tell = Tell {
            secrets: &secrets,
            on_event: &mut on_event,
            absorbed: 0,
            warned: Default::default(),
            saved: Default::default(),
        };
        let all = async {
            while chain.next(&shared, &mut tell).await?.is_some() {}
            Ok::<_, Error>(())
        };
        let error = match tokio::time::timeout(LIMIT, all).await {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.to_string()),
            Err(_) => Some(format!("it took longer than {} seconds", LIMIT.as_secs())),
        };
        chain.end();
        chain.close().await;
        shared.scripts.close().await;

        let kept = |id: &str| self.lines.iter().filter(|line| line["stage"] == id).count();
        let out = |id: &str| match is_made(id) {
            true => went.get(id).copied().unwrap_or_default(),
            false => kept(id),
        };
        let counts = found.made.iter().map(|id| {
            let came = self.now.before.get(id).map(|before| out(before));
            json!({ "stage": id, "in": came, "out": out(id) })
        });
        let summary = json!({ "ok": error.is_none(), "stages": counts.collect::<Vec<_>>() });
        // The rows of the run came through stages as they were then.
        let mut stages = self.now.clone();
        for stage in &mut stages.all {
            let id = stage["id"].as_str().unwrap_or_default();
            if let (false, Some(then)) = (is_made(id), self.then.get(id)) {
                *stage = then.clone();
            }
        }
        let gone = self.then.all.iter();
        let gone = gone.filter(|then| !self.now.all.iter().any(|now| now["id"] == then["id"]));
        stages.all.extend(gone.cloned());
        Ok(Made {
            stages,
            passed,
            summary,
            is_part,
            error,
        })
    }
}

/// The stages up to the one with this id, in the list that it is in.
fn up_to<'f>(stages: &'f [Stage], id: &str) -> Option<&'f [Stage]> {
    if let Some(at) = stages.iter().position(|stage| stage.common.id.0 == id) {
        return Some(&stages[..=at]);
    }
    stages.iter().find_map(|stage| match &stage.work {
        Defined::Merge(merge) => merge.sources.iter().find_map(|source| up_to(source, id)),
        Defined::Join(join) => up_to(&join.stages, id),
        _ => None,
    })
}
