//! Flows: bots, and work on their rows (spec section 11).
//!
//! Rows are pulled through the stages from the end, so nothing is read or run that nobody needs.

mod again;
mod bots;
mod history;
mod order;
mod rows;
mod script;
mod sources;
mod store;
mod way;
mod work;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use rado_bot::stage::{OnRowError, Read, Stage, Work as Defined};
use rado_bot::{Checked, Field, Flow, Type};
use serde_json::{Map, Value, json};

pub use self::again::Again;
use self::bots::{BotSource, shares};
pub use self::history::{FlowHistory, Origin, ReadBy};
use self::rows::{FileRows, Given};
use self::script::{Answers, ScriptSource, scripts_of};
use self::sources::{JoinSource, MergeSource};
use self::store::StoreFile;
pub use self::store::{empty_store, store_rows};
use self::way::Place;
pub use self::way::Way;
use self::work::{Row, Took, Values, Work};
use crate::browser::{SessionOptions, SharedBrowser};
use crate::capture::Capture;
use crate::convert::{self, Mismatch, convert};
use crate::error::{Code, Error};
use crate::run::{Next, Options, Result, Summary, new_id};
use crate::secret::Secrets;
use crate::trace::Trace;

/// How often it tells how far it is.
const PAUSE: Duration = Duration::from_millis(100);

/// Gives [`rado_bot::Flow::parse`] the bots of a flow whose file is in `folder`. None can be
/// elsewhere, also not by a link (FLW-4).
pub fn bots_in(folder: &Path) -> impl FnMut(&str) -> std::result::Result<String, String> {
    // The folder of `flow.json` has an empty path.
    let folder = match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    };
    let folder = folder.to_owned();
    move |path| {
        let within = folder.canonicalize().map_err(|e| e.to_string())?;
        let file = within.join(path).canonicalize();
        let file = file.map_err(|e| e.to_string())?;
        if !file.starts_with(&within) {
            return Err("it is a link to a file outside the flow's folder".into());
        }
        std::fs::read_to_string(file).map_err(|e| e.to_string())
    }
}

/// What a flow tells while it runs.
#[derive(Debug)]
pub enum FlowEvent<'e> {
    /// A row came to the end.
    Row {
        row: &'e Map<String, Value>,
        /// Which row it is, from 1.
        number: usize,
        /// The stages that it came through.
        way: &'e Way,
    },
    /// A run of a bot is over.
    Ran(&'e BotRun),
    /// An error that `onError` passed over.
    Absorbed(&'e Error),
    /// Something that people should know. Each is told once.
    Warning(&'e str),
    /// A bot saved a file.
    Saved,
    /// A row went on after a stage. Only told if [`FlowPlan::tell_all_rows`] asked for it.
    Passed {
        /// The stage's id.
        stage: &'e str,
        row: &'e Map<String, Value>,
        /// The stages that it came through, this one last.
        way: &'e Way,
    },
    /// How far it is. It comes now and then.
    Progress(&'e [StageCount]),
}

/// A run of a bot for a stage.
#[derive(Debug)]
pub struct BotRun {
    /// The stage's id.
    pub stage: String,
    /// The number of the row that it was for, from 0. The first stage has none.
    pub row: Option<u64>,
    /// The run's id.
    pub run: String,
    pub rows: usize,
    pub time: Duration,
    /// Why it failed.
    pub error: Option<Error>,
}

impl BotRun {
    /// The event in a trace.
    pub(crate) fn to_json(&self) -> Value {
        let mut json = json!({ "event": "run", "stage": self.stage });
        if let Some(row) = self.row {
            json["row"] = row.into();
        }
        json["run"] = self.run.as_str().into();
        json["rows"] = self.rows.into();
        json["ms"] = millis(self.time).into();
        if let Some(error) = &self.error {
            json["error"] = error.to_json();
        }
        json
    }
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// How many rows a stage had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageCount {
    /// The stage's id.
    pub stage: String,
    /// The rows that came in; `None` for one that makes them.
    pub came: Option<u64>,
    /// The rows that went on.
    pub went: u64,
    /// The rows that were dropped after an error.
    pub dropped: u64,
    /// How long it worked. For a bot, that is while at least one ran.
    pub time: Duration,
    pub state: StageState,
}

/// What a stage does right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageState {
    /// It has no rows to work on.
    Waits,
    Works,
    /// No more rows will come out of it.
    Done,
}

impl StageState {
    fn of(is_over: bool, works: bool) -> Self {
        match (is_over, works) {
            (true, _) => Self::Done,
            (_, true) => Self::Works,
            _ => Self::Waits,
        }
    }

    /// The state in one word.
    pub fn name(self) -> &'static str {
        match self {
            Self::Waits => "waits",
            Self::Works => "works",
            Self::Done => "done",
        }
    }
}

impl StageCount {
    /// The count as `--json` prints it.
    pub fn to_json(&self) -> Value {
        let mut json = json!({ "stage": self.stage });
        if let Some(came) = self.came {
            json["in"] = came.into();
        }
        json["out"] = self.went.into();
        json["dropped"] = self.dropped.into();
        json["ms"] = millis(self.time).into();
        json
    }
}

/// One run of a flow, ready to start.
pub struct FlowPlan<'f> {
    flow: &'f Flow,
    shared: Shared,
    secrets: Secrets,
    chain: Chain<'f>,
    store: Option<Arc<StoreFile>>,
    /// What people should know before it runs.
    pub warnings: Vec<String>,
}

/// What the stages share.
struct Shared {
    values: Values,
    /// Started once a bot needs it.
    browser: Arc<SharedBrowser>,
    /// The browser for scripts, which may be the same.
    scripts: Arc<SharedBrowser>,
    /// The inputs that scripts see: all but secrets.
    open_inputs: Map<String, Value>,
    options: Options,
    tells_all_rows: bool,
    /// Whether the rows are those of an earlier run, so that their ways go on without a trace.
    is_again: bool,
    /// `None` if no trace is kept.
    tracing: Option<Arc<Tracing>>,
}

impl Shared {
    /// Whether rows note the stages that they come through.
    fn notes_ways(&self) -> bool {
        self.is_again || self.tracing.is_some()
    }
}

/// Where the traces of the bots go.
struct Tracing {
    /// The folder that `.rado` is in.
    folder: PathBuf,
    /// The folder of the flow.
    bots: PathBuf,
}

impl<'f> FlowPlan<'f> {
    /// Checks `inputs` against what the flow declares, and opens the files that it reads. Reports
    /// everything that is wrong with them. Its bots run in the browser that `session` describes, as
    /// `options` say. The stages `store` keep their rows in the file `store`, which no other run can
    /// use until this is dropped.
    pub fn new(
        checked: &'f Checked,
        inputs: &Map<String, Value>,
        session: SessionOptions,
        options: Options,
        store: Option<&Path>,
    ) -> std::result::Result<Self, Vec<Error>> {
        Self::plan(checked, inputs, session, options, store, None)
    }

    /// The same for a trial, which takes the first `most` rows of each source. It compares with the
    /// file `store`, and changes nothing in it.
    pub fn trial(
        checked: &'f Checked,
        inputs: &Map<String, Value>,
        session: SessionOptions,
        options: Options,
        store: Option<&Path>,
        most: NonZeroU32,
    ) -> std::result::Result<Self, Vec<Error>> {
        Self::plan(checked, inputs, session, options, store, Some(most))
    }

    fn plan(
        checked: &'f Checked,
        inputs: &Map<String, Value>,
        session: SessionOptions,
        options: Options,
        store: Option<&Path>,
        most: Option<NonZeroU32>,
    ) -> std::result::Result<Self, Vec<Error>> {
        let flow = &checked.flow;
        let inputs = convert::inputs(&flow.inputs, inputs)?;
        let secrets = Secrets::new(&flow.inputs, &inputs);
        let (id, time) = new_id();
        let values = Values { inputs, id, time };
        let mut shares = shares(&flow.stages);
        let mut warnings = Vec::new();
        let is_own = session.connect.is_some() || session.profile.is_some();
        if is_own && shares.values().any(|share| *share > 1) {
            shares.values_mut().for_each(|share| *share = 1);
            let message = "with --connect or --profile, bots share one set of logins, so each \
                           stage runs its bot one by one, whatever \"parallel\" says";
            warnings.push(message.to_owned());
        }
        let invalid = |message: String| vec![Error::new(Code::InvalidArguments, message)];
        let store = match (store, has_store(&flow.stages)) {
            (Some(path), true) => {
                let open = match most {
                    Some(_) => StoreFile::compare,
                    None => StoreFile::open,
                };
                let store = open(path, secrets.clone(), values.time.clone());
                Some(Arc::new(store.map_err(invalid)?))
            }
            (Some(_), false) => {
                let message =
                    "the flow has no stage `store`, so there is nothing to keep in a file";
                return Err(invalid(message.to_owned()));
            }
            (None, true) => {
                let message = "no file is named for the stage `store` (with --store, or \
                               `store_file` for agents), so it keeps no rows, and all are new";
                warnings.push(message.to_owned());
                None
            }
            (None, false) => None,
        };
        let building = Building {
            store: store.as_ref(),
            checked,
            values: &values,
            shares,
            most: most.map(|most| most.get().into()),
            kept: HashMap::new(),
        };
        let chain = building.chain(&flow.stages)?;
        let mut open_inputs = values.inputs.clone();
        open_inputs.retain(|name, _| !flow.inputs.get(name).is_some_and(|input| input.secret));
        // Not in a person's profile, and without a window that shows nothing.
        let is_apart = session.profile.is_some() || session.headed;
        let own = SessionOptions {
            args: session.args.clone(),
            ..Default::default()
        };
        let browser = Arc::new(SharedBrowser::new(session));
        let scripts = match is_apart {
            true => Arc::new(SharedBrowser::new(own)),
            false => browser.clone(),
        };
        Ok(Self {
            flow,
            shared: Shared {
                values,
                browser,
                scripts,
                open_inputs,
                options,
                tells_all_rows: false,
                is_again: false,
                tracing: None,
            },
            secrets,
            chain,
            store,
            warnings,
        })
    }

    /// Tells of rows after each stage too, not only of those that come to the end.
    pub fn tell_all_rows(&mut self) {
        self.shared.tells_all_rows = true;
    }

    /// The run's id.
    pub fn id(&self) -> &str {
        &self.shared.values.id
    }

    /// The name of the flow.
    pub fn name(&self) -> &str {
        &self.flow.name
    }

    /// When it was planned, in ISO 8601.
    pub(crate) fn time(&self) -> &str {
        &self.shared.values.time
    }

    pub(crate) fn masked_inputs(&self) -> Map<String, Value> {
        let mut inputs = self.shared.values.inputs.clone();
        self.secrets.mask_all(&mut inputs);
        inputs
    }

    /// Starts a trace in `folder`/`.rado/runs`, and one for each run of a bot, which keeps pages as
    /// `capture` says. `source` is the text of the flow, `file` where it came from, if that is a
    /// file, and `bots` the folder of its bots. Give the trace what [`run`](Self::run) tells.
    pub fn trace(
        &mut self,
        folder: &Path,
        source: &str,
        file: Option<&Path>,
        bots: &Path,
        capture: Capture,
    ) -> io::Result<Trace> {
        let trace = Trace::of_flow(folder, self, source, file)?;
        if let (true, Some(store)) = (self.shared.tells_all_rows, &self.store) {
            // This run changes the file, and what a changed stage does is compared with it as it was.
            trace.keep_store(store.path())?;
        }
        self.shared.options.capture = capture;
        self.shared.tracing = Some(Arc::new(Tracing {
            folder: folder.to_owned(),
            bots: bots.to_owned(),
        }));
        Ok(trace)
    }

    /// How many rows each stage had so far.
    pub fn counts(&self) -> Vec<StageCount> {
        let mut counts = Vec::new();
        self.chain.counts(&mut counts);
        counts
    }

    /// Puts the rows that went through in the file of the stages `store`. Do this after
    /// [`run`](Self::run), also if that failed or was dropped.
    pub fn save(&mut self) -> std::result::Result<(), Error> {
        self.store.as_ref().map_or(Ok(()), |store| store.save())
    }

    /// Ends what still runs, and closes the browser. Needed after [`run`](Self::run), also if that
    /// was dropped.
    pub async fn close(&mut self) {
        self.chain.end();
        self.chain.close().await;
        self.shared.browser.close().await;
        self.shared.scripts.close().await;
    }

    /// Runs the flow, reporting to `on_event` as it goes. What it did stays if it is dropped.
    pub async fn run(
        &mut self,
        on_event: &mut (dyn FnMut(FlowEvent<'_>) -> Next + Send),
    ) -> Summary {
        let mut summary = Summary {
            id: self.shared.values.id.clone(),
            error: None,
            message: None,
            rows: 0,
            absorbed: 0,
        };
        let mut tell = Tell {
            secrets: &self.secrets,
            on_event,
            absorbed: 0,
            warned: HashSet::new(),
            saved: HashSet::new(),
        };
        let mut pause = tokio::time::interval(PAUSE);
        pause.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            // The stages keep all that they have if they are asked again.
            let next = tokio::select! {
                biased;
                _ = pause.tick() => None,
                next = self.chain.next(&self.shared, &mut tell) => Some(next),
            };
            let Some(next) = next else {
                let mut counts = Vec::new();
                self.chain.counts(&mut counts);
                if (tell.on_event)(FlowEvent::Progress(&counts)).is_break() {
                    break;
                }
                continue;
            };
            let row = match next {
                Ok(Some(row)) => self.output(row, summary.rows),
                Ok(None) => break,
                Err(e) => Err(e),
            };
            match row {
                Ok(row) => {
                    summary.rows += 1;
                    let event = FlowEvent::Row {
                        row: &row.fields,
                        number: summary.rows,
                        way: &row.way,
                    };
                    let next = (tell.on_event)(event);
                    row.tickets.done();
                    if next.is_break() {
                        break;
                    }
                }
                Err(e) => {
                    summary.error = Some(self.secrets.mask_error(e));
                    break;
                }
            }
        }
        summary.absorbed = tell.absorbed;
        summary
    }

    /// A row as the flow declares it (FLW-5).
    fn output(&self, mut row: Row, number: usize) -> Result<Row> {
        let fields = &self.flow.output;
        leave_out(&mut row, fields);
        let converted = convert::row(&row, fields)
            .map_err(mismatch)
            .map_err(|e| e.at("output", || format!("row {number}")));
        row.fields = match converted {
            Ok(fields) => fields,
            Err(e) => {
                row.tickets.lose();
                return Err(e);
            }
        };
        self.secrets.mask_all(&mut row.fields);
        Ok(row)
    }
}

/// Whether a flow has a stage `store`, for which it needs a file.
pub fn needs_store(flow: &Flow) -> bool {
    has_store(&flow.stages)
}

/// Whether a stage `store` is among these, or in one of them.
fn has_store(stages: &[Stage]) -> bool {
    stages.iter().any(|stage| match &stage.work {
        Defined::Store(_) => true,
        Defined::Merge(merge) => merge.sources.iter().any(|source| has_store(source)),
        Defined::Join(join) => has_store(&join.stages),
        _ => false,
    })
}

/// Drops what `fields` do not declare, in lists and objects too.
fn leave_out(values: &mut Map<String, Value>, fields: &IndexMap<String, Field>) {
    fn inside(value: &mut Value, field: &Field) {
        match value {
            Value::Object(values) => leave_out(values, &field.fields),
            Value::Array(items) => {
                if let Some(field) = &field.items {
                    items.iter_mut().for_each(|item| inside(item, field));
                }
            }
            _ => {}
        }
    }
    values.retain(|name, _| fields.contains_key(name));
    for (name, value) in values {
        inside(value, &fields[name]);
    }
}

/// The error for a value that does not have its type.
fn mismatch(e: Mismatch) -> Error {
    Error::invalid_value(format!("{}: {}", e.path, e.message))
        .fact("field", e.path)
        .fact("value", e.value)
}

/// Tells of what happens.
struct Tell<'t> {
    secrets: &'t Secrets,
    on_event: &'t mut (dyn FnMut(FlowEvent<'_>) -> Next + Send),
    absorbed: usize,
    /// The warnings that were given.
    warned: HashSet<String>,
    /// The files that bots of this flow saved, by their paths from the folder of all.
    saved: HashSet<String>,
}

/// Stages that rows go through, from one that makes them.
struct Chain<'f> {
    source: Source<'f>,
    /// How many rows of the source are taken, if it is one that makes rows from nothing.
    most: Option<u64>,
    /// How many were taken.
    taken: u64,
    /// Those after the source.
    stages: Vec<Running<'f>>,
}

/// What makes the rows of a chain.
enum Source<'f> {
    File(FileSource<'f>),
    /// A bot, with the chain that gives the rows to run it for. So all stages before it are in there.
    Bot(BotSource<'f>),
    /// A stage with scripts, with the chain before it for the same reason.
    Script(ScriptSource<'f>),
    /// Several chains, one after the other.
    Merge(MergeSource<'f>),
    /// The chain before it, and that of the other source.
    Join(JoinSource<'f>),
    /// Rows of an earlier run.
    Kept(KeptSource),
}

/// The rows that came out of a stage in an earlier run.
struct KeptSource {
    /// The stage's id.
    id: Arc<str>,
    ready: VecDeque<Row>,
}

/// The stage `read`.
struct FileSource<'f> {
    stage: &'f Stage,
    /// The stage's id.
    id: Arc<str>,
    read: &'f Read,
    /// `None` once there are no more rows, or nobody needs them.
    rows: Option<FileRows>,
    /// How many rows it read.
    number: u64,
    went: u64,
    dropped: u64,
    time: Duration,
    ready: VecDeque<Row>,
}

/// A stage at work.
struct Running<'f> {
    stage: &'f Stage,
    /// The stage's id.
    id: Arc<str>,
    work: Work<'f>,
    came: u64,
    went: u64,
    dropped: u64,
    time: Duration,
    /// Rows that the next stage has not taken yet.
    ready: VecDeque<Row>,
    /// Whether no more rows will come out of it.
    is_over: bool,
}

/// What is needed to put stages to work.
struct Building<'f, 'v> {
    checked: &'f Checked,
    values: &'v Values,
    store: Option<&'v Arc<StoreFile>>,
    /// How many runs of a bot go at the same time, by stage.
    shares: HashMap<&'f str, usize>,
    /// How many rows of each source are taken, for a trial.
    most: Option<u64>,
    /// The rows after some stages, by their ids, which are taken instead of what makes them.
    kept: HashMap<String, Vec<Row>>,
}

impl<'f> Building<'f, '_> {
    fn chain(&self, stages: &'f [Stage]) -> std::result::Result<Chain<'f>, Vec<Error>> {
        let mut errors = Vec::new();
        // `None` once something is wrong. The stages after that are still looked at.
        let mut chain = None;
        let kept = |stage: &Stage| self.kept.get(&stage.common.id.0);
        let start = stages.iter().rposition(|stage| kept(stage).is_some());
        if let Some(stage) = start.map(|at| &stages[at]) {
            chain = Some(Chain {
                source: Source::Kept(KeptSource {
                    id: stage.common.id.0.as_str().into(),
                    ready: kept(stage).into_iter().flatten().cloned().collect(),
                }),
                most: None,
                taken: 0,
                stages: Vec::new(),
            });
        }
        let first = start.map_or(0, |at| at + 1);
        for (i, stage) in stages.iter().enumerate().skip(first) {
            match self.add(stage, chain.take(), i == 0) {
                Ok(longer) => chain = longer,
                Err(found) => {
                    let id = &stage.common.id.0;
                    errors.extend(found.into_iter().map(|e| e.at(id, String::new)));
                }
            }
        }
        match chain {
            Some(chain) if errors.is_empty() => Ok(chain),
            _ => Err(errors),
        }
    }

    /// Adds a stage to the end of a chain.
    fn add(
        &self,
        stage: &'f Stage,
        chain: Option<Chain<'f>>,
        is_first: bool,
    ) -> std::result::Result<Option<Chain<'f>>, Vec<Error>> {
        let invalid = |message: String| vec![Error::new(Code::InvalidArguments, message)];
        let mut most = None;
        let source = match &stage.work {
            Defined::Read(read) => {
                let name = &read.file.0;
                let path = self.values.inputs.get(name).and_then(Value::as_str);
                let path = path.ok_or_else(|| {
                    invalid(format!(
                        "it needs a file; give one with --input {name}=FILE"
                    ))
                })?;
                most = self.most;
                Source::File(FileSource {
                    stage,
                    id: stage.common.id.0.as_str().into(),
                    read,
                    rows: Some(FileRows::open(Path::new(path), &read.fields).map_err(invalid)?),
                    number: 0,
                    went: 0,
                    dropped: 0,
                    time: Duration::ZERO,
                    ready: VecDeque::new(),
                })
            }
            Defined::RunBot(run) => {
                if chain.is_none() && !is_first {
                    return Ok(None);
                }
                if is_first {
                    most = self.most;
                }
                let (bot, source) = &self.checked.bots[&run.bot.0];
                let share = self.shares[&*stage.common.id.0];
                Source::Bot(BotSource::new(stage, run, bot, source, chain, share))
            }
            Defined::Merge(merge) => {
                let (mut chains, mut errors) = (Vec::new(), Vec::new());
                for stages in &merge.sources {
                    match self.chain(stages) {
                        Ok(chain) => chains.push(chain),
                        Err(found) => errors.extend(found),
                    }
                }
                if !errors.is_empty() {
                    return Err(errors);
                }
                let id = &stage.common.id.0;
                Source::Merge(MergeSource::new(id, &self.checked.gives[id], chains))
            }
            other => {
                let work = Work::new(stage, self.values, self.store, &self.checked.gives);
                let work = work.map_err(|e| vec![e])?;
                let joined = match other {
                    Defined::Join(join) => Some(self.chain(&join.stages)?),
                    _ => None,
                };
                return Ok(chain.map(|mut chain| {
                    let running = Running {
                        stage,
                        id: stage.common.id.0.as_str().into(),
                        work,
                        came: 0,
                        went: 0,
                        dropped: 0,
                        time: Duration::ZERO,
                        ready: VecDeque::new(),
                        is_over: false,
                    };
                    if let Some(other) = joined {
                        return Chain {
                            source: Source::Join(JoinSource::new(running, chain, other)),
                            most: None,
                            taken: 0,
                            stages: Vec::new(),
                        };
                    }
                    if !scripts_of(&stage.work).is_empty() {
                        return Chain {
                            source: Source::Script(ScriptSource::new(running, stage, chain)),
                            most: None,
                            taken: 0,
                            stages: Vec::new(),
                        };
                    }
                    chain.stages.push(running);
                    chain
                }));
            }
        };
        Ok(Some(Chain {
            source,
            most,
            taken: 0,
            stages: Vec::new(),
        }))
    }
}

impl Source<'_> {
    fn id(&self) -> &str {
        match self {
            Self::File(file) => &file.id,
            Self::Bot(bot) => &bot.stage.common.id.0,
            Self::Script(script) => &script.running.id,
            Self::Merge(merge) => &merge.id,
            Self::Join(join) => &join.running.id,
            Self::Kept(kept) => &kept.id,
        }
    }

    fn state(&mut self) -> (&mut VecDeque<Row>, bool) {
        match self {
            Self::File(file) => (&mut file.ready, file.rows.is_none()),
            Self::Bot(bot) => (&mut bot.ready, bot.is_over),
            Self::Script(script) => (&mut script.running.ready, script.running.is_over),
            Self::Merge(merge) => {
                let is_over = merge.is_over();
                (&mut merge.ready, is_over)
            }
            Self::Join(join) => (&mut join.running.ready, join.running.is_over),
            Self::Kept(kept) => (&mut kept.ready, true),
        }
    }

    async fn pull(&mut self, shared: &Shared, tell: &mut Tell<'_>) -> Result<()> {
        match self {
            Self::File(file) => file.pull(shared, tell).await,
            Self::Bot(bot) => bot.pull(shared, tell).await,
            Self::Script(script) => script.pull(shared, tell).await,
            Self::Merge(merge) => merge.pull(shared, tell).await,
            Self::Join(join) => join.pull(shared, tell).await,
            Self::Kept(_) => Ok(()),
        }
    }

    fn end(&mut self) {
        match self {
            Self::File(file) => {
                file.rows = None;
                file.ready.clear();
            }
            Self::Bot(bot) => bot.end(),
            Self::Script(script) => script.end(),
            Self::Merge(merge) => merge.end(),
            Self::Join(join) => join.end(),
            Self::Kept(kept) => kept.ready.clear(),
        }
    }
}

impl Chain<'_> {
    /// Adds how many rows each stage had.
    fn counts(&self, counts: &mut Vec<StageCount>) {
        match &self.source {
            Source::File(file) => counts.push(StageCount {
                stage: file.stage.common.id.0.clone(),
                came: None,
                went: file.went,
                dropped: file.dropped,
                time: file.time,
                state: StageState::of(file.rows.is_none(), file.number > 0),
            }),
            Source::Bot(bot) => bot.counts(counts),
            Source::Script(script) => script.counts(counts),
            Source::Merge(merge) => merge.counts(counts),
            Source::Join(join) => join.counts(counts),
            // It was counted in its own run.
            Source::Kept(_) => {}
        }
        // It may have been quicker than the stages after it.
        if let (Some(most), Some(source)) = (self.most, counts.last_mut()) {
            source.went = source.went.min(most);
        }
        counts.extend(self.stages.iter().map(Running::count));
    }

    /// Ends all stages.
    fn end(&mut self) {
        self.end_before(self.stages.len() + 1);
    }

    /// Waits until the bots have closed their pages.
    async fn close(&mut self) {
        match &mut self.source {
            Source::File(_) | Source::Kept(_) => {}
            Source::Bot(bot) => bot.close().await,
            Source::Script(script) => script.close().await,
            Source::Merge(merge) => merge.close().await,
            Source::Join(join) => join.close().await,
        }
    }

    /// The next row that comes to the end. Nothing is lost if this is dropped while it waits.
    async fn next(&mut self, shared: &Shared, tell: &mut Tell<'_>) -> Result<Option<Row>> {
        // Looks from the end for a stage that has a row ready, and takes it one stage further.
        let mut at = self.stages.len();
        loop {
            let (ready, is_over) = match at {
                0 => self.source.state(),
                _ => {
                    let stage = &mut self.stages[at - 1];
                    (&mut stage.ready, stage.is_over)
                }
            };
            if let Some(row) = ready.pop_front() {
                if at == 0 && self.most.is_some() {
                    self.taken += 1;
                    if Some(self.taken) == self.most {
                        self.source.end();
                    }
                }
                if shared.tells_all_rows {
                    let stage = match at {
                        0 => self.source.id(),
                        _ => &self.stages[at - 1].id,
                    };
                    tell.passed(stage, &row);
                }
                if at == self.stages.len() {
                    return Ok(Some(row));
                }
                at += 1;
                self.stages[at - 1].take(row, Answers::default(), shared, tell)?;
                if self.stages[at - 1].work.is_full() {
                    self.end_before(at);
                }
            } else if is_over {
                if at == self.stages.len() {
                    return Ok(None);
                }
                at += 1;
                self.stages[at - 1].finish();
            } else if at > 0 {
                at -= 1;
            } else {
                self.source.pull(shared, tell).await?;
            }
        }
    }

    /// Ends all before a stage that needs no more rows.
    fn end_before(&mut self, at: usize) {
        self.source.end();
        for stage in &mut self.stages[..at - 1] {
            stage.ready.clear();
            stage.is_over = true;
        }
    }
}

impl FileSource<'_> {
    /// Gets a row ready, or finds that there are no more.
    async fn pull(&mut self, shared: &Shared, tell: &mut Tell<'_>) -> Result<()> {
        let started = Instant::now();
        let Some(rows) = &mut self.rows else {
            return Ok(());
        };
        let id = &self.stage.common.id.0;
        let given = rows.next().await;
        self.time += started.elapsed();
        let Given { line, row } = match given {
            None => {
                self.rows = None;
                return Ok(());
            }
            Some(Ok(given)) => given,
            Some(Err(e)) => return Err(Error::invalid_value(e).at(id, String::new)),
        };
        let number = self.number;
        self.number += 1;
        let mut row = Row::from(row);
        if shared.notes_ways() {
            row.way.pass(&self.id, Place::Row(number));
        }
        let (mut out, mut errors) = (Vec::with_capacity(1), Vec::new());
        let mut took = Took {
            out: &mut out,
            errors: &mut errors,
            on_error: self.stage.common.on_error,
        };
        let result = convert_all(self.read, &mut row, &mut took);
        let place = |mut e: Error| {
            if let Some(line) = line {
                e = e.fact("line", line);
            }
            e.at(id, || format!("row {number}"))
        };
        let goes_on = result.map_err(place)?;
        tell.absorb(errors.into_iter().map(place));
        match goes_on {
            true => {
                self.went += 1;
                self.ready.push_back(row);
            }
            false => self.dropped += 1,
        }
        Ok(())
    }
}

/// Converts the fields of a row to what `read` declares. Returns whether the row goes on.
fn convert_all(read: &Read, row: &mut Row, took: &mut Took<'_>) -> Result<bool> {
    for (name, value) in row.iter_mut() {
        let field = &read.fields[name];
        // In CSV they are written as JSON.
        if let (Type::List | Type::Object, Value::String(text)) = (field.r#type, &*value)
            && let Ok(json) = serde_json::from_str(text)
        {
            *value = json;
        }
        match convert(value, field, name).map_err(mismatch) {
            Ok(converted) => *value = converted,
            Err(e) => match took.pass(e)? {
                true => *value = Value::Null,
                false => return Ok(false),
            },
        }
    }
    Ok(true)
}

impl Running<'_> {
    fn count(&self) -> StageCount {
        StageCount {
            stage: self.stage.common.id.0.clone(),
            came: Some(self.came),
            went: self.went,
            dropped: self.dropped,
            time: self.time,
            state: StageState::of(self.is_over, self.came > 0),
        }
    }

    fn take(
        &mut self,
        mut row: Row,
        answers: Answers<'_>,
        shared: &Shared,
        tell: &mut Tell<'_>,
    ) -> Result<()> {
        let started = Instant::now();
        let (id, number) = (&self.stage.common.id.0, self.came);
        self.came += 1;
        if shared.notes_ways() {
            row.way.pass(&self.id, Place::Row(number));
        }
        let (mut out, mut errors) = (Vec::with_capacity(1), Vec::new());
        let on_error = self.stage.common.on_error;
        let mut took = Took {
            out: &mut out,
            errors: &mut errors,
            on_error,
        };
        let place = |e: Error| e.at(id, || format!("row {number}"));
        let tickets = row.tickets.clone();
        let taken = self.work.take(row, answers, &shared.values, &mut took);
        self.time += started.elapsed();
        if let Err(e) = taken {
            tickets.lose();
            return Err(place(e));
        }
        tickets.done();
        if on_error == OnRowError::Skip && !errors.is_empty() {
            self.dropped += 1;
        }
        tell.absorb(errors.into_iter().map(place));
        if let Some(message) = self.work.warning() {
            tell.warn(&message);
        }
        self.went += out.len() as u64;
        self.ready.extend(out);
        Ok(())
    }

    /// No more rows come in.
    fn finish(&mut self) {
        let started = Instant::now();
        let mut out = Vec::new();
        self.work.finish(&mut out);
        self.time += started.elapsed();
        self.went += out.len() as u64;
        self.ready.extend(out);
        self.is_over = true;
    }
}

impl Tell<'_> {
    fn passed(&mut self, stage: &str, row: &Row) {
        let mut fields = row.fields.clone();
        self.secrets.mask_all(&mut fields);
        let _ = (self.on_event)(FlowEvent::Passed {
            stage,
            row: &fields,
            way: &row.way,
        });
    }

    fn warn(&mut self, message: &str) {
        let message = self.secrets.mask(message);
        if self.warned.insert(message.clone()) {
            let _ = (self.on_event)(FlowEvent::Warning(&message));
        }
    }

    fn absorb(&mut self, errors: impl Iterator<Item = Error>) {
        for error in errors {
            self.absorbed += 1;
            let error = self.secrets.mask_error(error);
            // It ends at the next row if nobody wants to hear more.
            let _ = (self.on_event)(FlowEvent::Absorbed(&error));
        }
    }
}
