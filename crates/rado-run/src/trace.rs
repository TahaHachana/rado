//! Keeps what happened in a run in a folder of its own (TRC-1).

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use rado_cdp::network::Loads;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::capture::PageFiles;
use crate::event::{Event, key, write as write_json};
use crate::flow::{FlowEvent, FlowPlan};
use crate::run::Plan;
use crate::secret::Secrets;

/// Where runs are kept, from the folder rado runs in.
pub const RUNS: &str = ".rado/runs";
/// The file with the inputs of a run, for `--inputs`.
pub const INPUTS: &str = "inputs.json";
/// The file with what the pages of a run loaded.
pub(crate) const REQUESTS: &str = "requests.json";
/// The file with rows after each stage of a flow.
pub(crate) const PASSED: &str = "stages.jsonl";
/// The file of the stages `store` as it was before the run.
pub(crate) const STORE: &str = "store.jsonl";
/// How many rows are kept after each stage, so that the trace of a large file stays small.
pub const PASSED_ROWS: usize = 1000;
/// How long events may wait to be written.
const PAUSE: Duration = Duration::from_millis(100);
/// How long a run that did not end is left alone, since it may still be going.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

/// The trace of a run under way.
#[derive(Debug)]
pub struct Trace {
    folder: PathBuf,
    /// What `summary.json` says from the start.
    about: Map<String, Value>,
    shared: Arc<Mutex<Shared>>,
    writer: JoinHandle<io::Result<()>>,
    secrets: Secrets,
}

/// What the run and the writer share.
#[derive(Debug, Default)]
struct Shared {
    pending: Pending,
    /// How many rows were kept after each stage.
    passed: BTreeMap<String, usize>,
    /// What the pages load.
    loads: Option<Loads>,
    /// Whether nothing more will come.
    is_over: bool,
}

/// What is still to be written.
#[derive(Debug, Default)]
struct Pending {
    /// Lines of the files.
    events: Vec<u8>,
    rows: Vec<u8>,
    passed: Vec<u8>,
    /// Pages after steps, with the numbers of those.
    pages: Vec<(usize, Arc<PageFiles>)>,
}

impl Trace {
    /// Starts a trace in `folder`/`.rado/runs`. `source` is the text of the bot, and `file` where
    /// it came from, if that is a file.
    pub fn create(
        folder: &Path,
        plan: &Plan<'_>,
        source: &str,
        file: Option<&Path>,
    ) -> io::Result<Self> {
        let mut inputs = plan.inputs().clone();
        plan.secrets.mask_all(&mut inputs);
        let about = json!({
            "run": plan.id(),
            "bot": plan.bot().name,
            "file": file.map(whole),
            "inputs": inputs,
            "started": plan.time(),
        });
        let Value::Object(mut about) = about else {
            unreachable!("it is an object");
        };
        if let Some((batch, entry)) = &plan.entry {
            about.insert("batch".into(), batch.as_str().into());
            about.insert("entry".into(), (*entry).into());
        }
        if let Some(flow) = &plan.flow {
            about.insert("flow".into(), flow.run.as_str().into());
            about.insert("stage".into(), flow.stage.as_str().into());
            about.extend(flow.row.map(|row| ("row".to_owned(), row.into())));
        }
        let mut trace = Self::start(folder, plan.id(), about, "bot.json", source)?;
        trace.secrets = plan.secrets.clone();
        if plan.flow.is_some() {
            // To run it again on its own. A secret comes from the environment then too.
            let declared = &plan.bot().inputs;
            let given = trace.about["inputs"].as_object().into_iter().flatten();
            let given = given.filter(|(name, value)| {
                !value.is_null() && !declared.get(*name).is_some_and(|input| input.secret)
            });
            let given: Map<_, _> = given.map(|(k, v)| (k.clone(), v.clone())).collect();
            let given = format!("{:#}\n", Value::from(given));
            fs::write(trace.folder.join(INPUTS), given)?;
        }
        Ok(trace)
    }

    /// Starts the trace of a flow, whose text is `source`.
    pub(crate) fn of_flow(
        folder: &Path,
        plan: &FlowPlan<'_>,
        source: &str,
        file: Option<&Path>,
    ) -> io::Result<Self> {
        let about = [
            ("run", plan.id().into()),
            ("name", plan.name().into()),
            ("file", file.map(whole).into()),
            ("inputs", plan.masked_inputs().into()),
            ("started", plan.time().into()),
        ];
        let about = about.map(|(key, value): (_, Value)| (key.to_owned(), value));
        Self::start(
            folder,
            plan.id(),
            about.into_iter().collect(),
            "flow.json",
            source,
        )
    }

    /// Makes the folder of a run, with its `source` under this name.
    fn start(
        folder: &Path,
        id: &str,
        about: Map<String, Value>,
        name: &str,
        source: &str,
    ) -> io::Result<Self> {
        let runs = folder.join(RUNS);
        fs::create_dir_all(&runs)?;
        let ignore = folder.join(".rado/.gitignore");
        if !ignore.exists() {
            // Traces hold data from pages, and grow.
            fs::write(ignore, "*\n")?;
        }
        let folder = runs.join(id);
        fs::create_dir(&folder)?;
        fs::write(folder.join(name), source)?;
        write_summary(&folder, &about)?;

        let events = File::create_new(folder.join("events.jsonl"))?;
        let rows = File::create_new(folder.join("rows.jsonl"))?;
        let shared = Arc::<Mutex<Shared>>::default();
        let writer = std::thread::Builder::new()
            .name("rado-trace".into())
            .spawn({
                let folder = folder.clone();
                // The writer ends when the trace is gone, even if nobody ended it.
                let shared = Arc::downgrade(&shared);
                move || write(&shared, events, rows, &folder)
            })?;
        Ok(Self {
            folder,
            about,
            shared,
            writer,
            secrets: Secrets::default(),
        })
    }

    /// The folder of the run.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keeps a copy of the file of the stages `store`, if there is one. Those of earlier runs of the
    /// flow go, since only the last run is worked on and these can be large.
    pub(crate) fn keep_store(&self, store: &Path) -> io::Result<()> {
        if store.exists() {
            fs::copy(store, self.folder.join(STORE))?;
        }
        let runs = self.folder.parent().map(fs::read_dir).transpose()?;
        for entry in runs.into_iter().flatten().flatten() {
            let (path, is_folder) = (entry.path(), entry.file_type().is_ok_and(|t| t.is_dir()));
            let copy = path.join(STORE);
            if is_folder
                && path != self.folder
                && copy.is_file()
                && summary(&path).is_some_and(|summary| is_run_of(&path, &summary, &self.about))
            {
                let _ = fs::remove_file(copy);
            }
        }
        Ok(())
    }

    /// Keeps an event. It is written in the background; [`Trace::end`] tells if that failed.
    pub fn event(&self, event: &Event<'_>) {
        if self.writer.is_finished() {
            // It could not write, and what nobody takes would only pile up.
            return;
        }
        let mut shared = self.shared.lock().unwrap();
        if let Event::Loads(loads) = event {
            shared.loads = Some((*loads).clone());
            return;
        }
        let Pending {
            events,
            rows,
            pages,
            ..
        } = &mut shared.pending;
        match event {
            Event::Started(start) => start.write(events),
            Event::Ended(end) => {
                if let Some(files) = end.files {
                    pages.push((end.start.n, files.clone()));
                }
                end.write(events);
            }
            Event::Row {
                row,
                number,
                step,
                from,
            } => {
                write_json(rows, row);
                rows.push(b'\n');
                events.extend(b"{\"event\":\"row\"");
                key(events, "n", step);
                key(events, "row", number);
                let from: Vec<_> = row.keys().filter_map(|k| from.get_key_value(k)).collect();
                key(events, "from", &InOrder(from));
                events.push(b'}');
            }
            Event::Loads(_) => return,
            // The events of their steps say the same.
            Event::Reached(_) | Event::Absorbed(_) | Event::LoopEnded { .. } => return,
            Event::Saved { .. } | Event::Warning(_) => return,
            Event::Paused(_) | Event::Picked(_) | Event::Resumed => return,
        }
        events.push(b'\n');
    }

    /// Keeps an event of a flow: the way of each row that came to the end, each run of a bot, and
    /// each error that was passed over (FLW-18).
    pub fn flow_event(&self, event: &FlowEvent<'_>) {
        if self.writer.is_finished() {
            return;
        }
        let mut shared = self.shared.lock().unwrap();
        let Shared {
            pending, passed, ..
        } = &mut *shared;
        let Pending { events, rows, .. } = pending;
        match event {
            FlowEvent::Row { row, number, way } => {
                write_json(rows, row);
                rows.push(b'\n');
                events.extend(b"{\"event\":\"row\"");
                key(events, "row", number);
                key(events, "way", way);
                events.push(b'}');
            }
            FlowEvent::Ran(run) => write_json(events, &run.to_json()),
            FlowEvent::Absorbed(error) => {
                write_json(
                    events,
                    &json!({ "event": "error", "error": error.to_json() }),
                );
            }
            FlowEvent::Passed { stage, row, way } => {
                if !passed.contains_key(*stage) {
                    passed.insert((*stage).to_owned(), 0);
                }
                let count = passed.get_mut(*stage).expect("it was just put there");
                if *count < PASSED_ROWS {
                    *count += 1;
                    write_json(
                        &mut pending.passed,
                        &json!({ "stage": stage, "row": row, "way": way }),
                    );
                    pending.passed.push(b'\n');
                }
                return;
            }
            FlowEvent::Warning(_) | FlowEvent::Saved | FlowEvent::Progress(_) => return,
        }
        events.push(b'\n');
    }

    /// Finishes the trace with how the run went, and deletes older runs of the same bot but for
    /// the last `keep`, this one included (TRC-5). With 0, none is deleted.
    pub fn end(self, summary: &Map<String, Value>, keep: usize) -> io::Result<()> {
        let loads = {
            let mut shared = self.shared.lock().unwrap();
            shared.is_over = true;
            shared.loads.take()
        };
        self.writer.thread().unpark();
        let written = self.writer.join();
        let mut about = self.about;
        for (key, value) in summary {
            about.insert(key.clone(), value.clone());
        }
        if let Some(loads) = loads {
            let loads = loads.list().into_iter().map(|mut load| {
                load.host = self.secrets.mask(&load.host);
                serde_json::to_string(&load).expect("it is JSON")
            });
            let loads = loads.collect::<Vec<_>>().join(",\n");
            fs::write(self.folder.join(REQUESTS), format!("[{loads}]\n"))?;
        }
        write_summary(&self.folder, &about)?;
        written.unwrap_or_else(|_| Err(io::Error::other("the writer stopped")))?;
        if keep > 0
            && let Some(runs) = self.folder.parent()
        {
            delete_old(runs, &about, keep);
        }
        Ok(())
    }
}

/// The whole path of a file.
fn whole(file: &Path) -> String {
    let file = file.canonicalize().unwrap_or_else(|_| file.to_owned());
    file.to_string_lossy().into_owned()
}

/// Replaces `summary.json` in one go, so that it is never half written.
fn write_summary(folder: &Path, about: &Map<String, Value>) -> io::Result<()> {
    let new = folder.join("summary.json.new");
    fs::write(&new, format!("{:#}\n", Value::from(about.clone())))?;
    fs::rename(new, folder.join("summary.json"))
}

/// Writes what comes until the trace is over. It looks now and then, since waking it for each of
/// many events would slow the run down. A run that is killed leaves all but its last moment.
fn write(
    shared: &Weak<Mutex<Shared>>,
    mut events: File,
    mut rows: File,
    folder: &Path,
) -> io::Result<()> {
    loop {
        std::thread::park_timeout(PAUSE);
        let Some(shared) = shared.upgrade() else {
            return Ok(());
        };
        let (pending, is_over) = {
            let mut shared = shared.lock().unwrap();
            (std::mem::take(&mut shared.pending), shared.is_over)
        };
        drop(shared);
        // An event comes last, so that what it tells of is there.
        for (n, page) in pending.pages {
            write_files(&folder.join("files"), n, &page)?;
        }
        rows.write_all(&pending.rows)?;
        if !pending.passed.is_empty() {
            let mut file = File::options();
            let mut file = file.append(true).create(true).open(folder.join(PASSED))?;
            file.write_all(&pending.passed)?;
        }
        events.write_all(&pending.events)?;
        if is_over {
            return Ok(());
        }
    }
}

/// An object from pairs, in their order.
struct InOrder<'a>(Vec<(&'a String, &'a Vec<usize>)>);

impl Serialize for InOrder<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().copied())
    }
}

/// Writes what a page showed, under the names that the step's event has.
fn write_files(folder: &Path, n: usize, page: &PageFiles) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    if let Ok(image) = &page.screenshot {
        fs::write(folder.join(format!("{n}.png")), image)?;
    }
    if let Some(html) = &page.html {
        fs::write(folder.join(format!("{n}.html")), html)?;
    }
    let log = format!("{:#}\n", page.log);
    fs::write(folder.join(format!("{n}.json")), log)
}

/// Deletes older runs of the same bot as the run `id` in `folder`, but for the last `keep`. Those
/// of one batch count as one.
pub fn delete_old_runs(folder: &Path, id: &str, keep: usize) {
    let runs = folder.join(RUNS);
    if let Some(Value::Object(about)) = summary(&runs.join(id)) {
        delete_old(&runs, &about, keep);
    }
}

/// The same for the run that `about` tells of. What cannot be deleted stays.
fn delete_old(runs: &Path, about: &Map<String, Value>, keep: usize) {
    let Ok(folders) = fs::read_dir(runs) else {
        return;
    };
    let same = folders
        .flatten()
        // Not a link to a folder elsewhere.
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path());
    // By what they count as. Ids start with the time.
    let mut groups = BTreeMap::<String, Vec<PathBuf>>::new();
    // The runs of bots, by the run of the flow that they are a part of.
    let mut parts = BTreeMap::<String, Vec<PathBuf>>::new();
    for path in same {
        let Some(summary) = summary(&path) else {
            continue;
        };
        if let Some(flow) = summary["flow"].as_str() {
            if is_folder_of(&path, &summary) {
                parts.entry(flow.to_owned()).or_default().push(path);
            }
        } else if is_run_of(&path, &summary, about) {
            groups.entry(group(&summary)).or_default().push(path);
        }
    }
    let own = group(&Value::from(about.clone()));
    let old = groups.into_iter().rev().skip(keep);
    for (id, runs) in old.filter(|(id, _)| *id != own) {
        // Once a flow is over, so are its bots.
        let is_whole = runs.iter().all(|path| has_ended(path));
        let parts = parts.remove(&id).filter(|_| is_whole).unwrap_or_default();
        // The flow goes last, so that nothing is left without it if this is cut short.
        for path in parts.into_iter().chain(runs) {
            if is_whole || has_ended(&path) {
                let _ = fs::remove_dir_all(path);
            }
        }
    }
}

/// The batch that a run is one of, or else the run.
fn group(summary: &Value) -> String {
    let id = summary["batch"].as_str().or(summary["run"].as_str());
    id.unwrap_or_default().to_owned()
}

fn summary(folder: &Path) -> Option<Value> {
    let summary = fs::read_to_string(folder.join("summary.json")).ok()?;
    serde_json::from_str(&summary).ok()
}

/// Whether rado made `folder` for the run that `summary` tells of.
fn is_folder_of(folder: &Path, summary: &Value) -> bool {
    let id = folder.file_name().and_then(|name| name.to_str());
    id.is_some() && summary["run"].as_str() == id
}

/// Whether rado made `folder` for a run of the bot or flow that `about` tells of. Those without a
/// file go by their name.
fn is_run_of(folder: &Path, summary: &Value, about: &Map<String, Value>) -> bool {
    let is_same = |key: &str| summary.get(key) == about.get(key);
    is_folder_of(folder, summary)
        && is_same("file")
        && (!summary["file"].is_null() || is_same("bot") && is_same("name"))
}

fn has_ended(folder: &Path) -> bool {
    let written = fs::metadata(folder.join("events.jsonl")).and_then(|m| m.modified());
    let is_abandoned =
        written.is_ok_and(|time| time.elapsed().is_ok_and(|since| since > ABANDONED));
    is_abandoned || summary(folder).is_some_and(|summary| summary.get("ok").is_some())
}

#[cfg(test)]
mod tests {
    use rado_bot::Bot;

    use super::*;

    /// A folder for one test, removed at its end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("rado-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const BOT: &str = r#"{ "rado": 1, "name": "a", "output": {}, "steps": [] }"#;

    /// Adds a run as an earlier rado left it.
    fn add(runs: &Path, id: &str, summary: Value) {
        let folder = runs.join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("events.jsonl"), "").unwrap();
        fs::write(folder.join("summary.json"), summary.to_string()).unwrap();
    }

    #[test]
    fn trc_5_only_old_runs_of_the_same_bot_are_deleted() {
        let folder = Folder::new("old-runs");
        let runs = folder.0.join(RUNS);
        let run = |id: &str, file: &str, ok: bool| {
            let mut summary = json!({ "run": id, "bot": "a", "file": file });
            if ok {
                summary["ok"] = false.into();
            }
            add(&runs, id, summary);
        };
        let bot_file = folder.0.join("bot.json");
        fs::write(&bot_file, BOT).unwrap();
        let file = bot_file.canonicalize().unwrap();
        let file = file.to_str().unwrap();
        run("20200101-000000-0001", file, true);
        run("20200102-000000-0001", file, true);
        run("20200103-000000-0001", file, true);
        // Another bot, one that may still be going, and things that rado did not make.
        run("20200101-000000-0002", "/other.json", true);
        run("20200101-000000-0003", file, false);
        add(
            &runs,
            "notes",
            json!({ "run": "x", "file": file, "ok": true }),
        );
        fs::create_dir_all(runs.join("empty")).unwrap();
        fs::write(runs.join("file.txt"), "").unwrap();

        let bot = Bot::parse(BOT).unwrap();
        let plan = Plan::new(&bot, &Map::new()).unwrap();
        let trace = Trace::create(&folder.0, &plan, BOT, Some(&bot_file)).unwrap();
        let mut ended = Map::new();
        ended.insert("ok".into(), true.into());
        trace.end(&ended, 2).unwrap();

        let mut left: Vec<_> = fs::read_dir(&runs)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let expected = [
            "20200101-000000-0002",
            "20200101-000000-0003",
            "20200103-000000-0001",
            plan.id(),
            "empty",
            "file.txt",
            "notes",
        ];
        assert_eq!(left, expected);
    }

    #[test]
    fn trc_1_a_trace_starts_with_the_bot_and_its_inputs() {
        let folder = Folder::new("trace-start");
        let source = r#"{ "rado": 1, "name": "a", "output": {}, "steps": [],
            "inputs": { "n": { "type": "integer", "default": 2 }, "p": { "type": "string", "secret": true } } }"#;
        let bot = Bot::parse(source).unwrap();
        let inputs = json!({ "p": "hunter22" });
        let plan = Plan::new(&bot, inputs.as_object().unwrap()).unwrap();
        let trace = Trace::create(&folder.0, &plan, source, None).unwrap();
        let read = |name: &str| fs::read_to_string(trace.folder().join(name)).unwrap();
        assert_eq!(read("bot.json"), source);
        let summary: Value = serde_json::from_str(&read("summary.json")).unwrap();
        assert_eq!(summary["run"], plan.id());
        assert_eq!(summary["inputs"], json!({ "n": 2, "p": "***" }));
        assert_eq!(summary["file"], Value::Null);
        assert_eq!(summary.get("ok"), None);
        let ignored = fs::read_to_string(folder.0.join(".rado/.gitignore")).unwrap();
        assert_eq!(ignored, "*\n");
    }
}
