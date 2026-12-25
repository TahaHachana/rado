//! Keeps what happened in a run in a folder of its own (TRC-1).

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::capture::PageFiles;
use crate::event::{Event, key, write as write_json};
use crate::run::Plan;

/// Where runs are kept, from the folder rado runs in.
pub const RUNS: &str = ".rado/runs";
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
}

/// What the run and the writer share.
#[derive(Debug, Default)]
struct Shared {
    pending: Pending,
    /// Whether nothing more will come.
    is_over: bool,
}

/// What is still to be written.
#[derive(Debug, Default)]
struct Pending {
    /// Lines of the files.
    events: Vec<u8>,
    rows: Vec<u8>,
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
        let runs = folder.join(RUNS);
        fs::create_dir_all(&runs)?;
        let ignore = folder.join(".rado/.gitignore");
        if !ignore.exists() {
            // Traces hold data from pages, and grow.
            fs::write(ignore, "*\n")?;
        }
        let folder = runs.join(plan.id());
        fs::create_dir(&folder)?;
        fs::write(folder.join("bot.json"), source)?;

        let file = file.map(|file| file.canonicalize().unwrap_or_else(|_| file.to_owned()));
        let mut inputs = plan.inputs().clone();
        plan.secrets.mask_all(&mut inputs);
        let about = json!({
            "run": plan.id(),
            "bot": plan.bot().name,
            "file": file.map(|file| file.to_string_lossy().into_owned()),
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
        write_summary(&folder, &about)?;

        let events = File::create_new(folder.join("events.jsonl"))?;
        let rows = File::create_new(folder.join("rows.jsonl"))?;
        let shared = Arc::<Mutex<Shared>>::default();
        let writer = std::thread::Builder::new()
            .name("rado-trace".into())
            .spawn({
                let files = folder.join("files");
                // The writer ends when the trace is gone, even if nobody ended it.
                let shared = Arc::downgrade(&shared);
                move || write(&shared, events, rows, &files)
            })?;
        Ok(Self {
            folder,
            about,
            shared,
            writer,
        })
    }

    /// The folder of the run.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keeps an event. It is written in the background; [`Trace::end`] tells if that failed.
    pub fn event(&self, event: &Event<'_>) {
        if self.writer.is_finished() {
            // It could not write, and what nobody takes would only pile up.
            return;
        }
        let mut shared = self.shared.lock().unwrap();
        let Pending {
            events,
            rows,
            pages,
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
            // The events of their steps say the same.
            Event::Reached(_) | Event::Absorbed(_) | Event::LoopEnded { .. } => return,
            Event::Saved { .. } | Event::Warning(_) => return,
            Event::Paused(_) | Event::Picked(_) | Event::Resumed => return,
        }
        events.push(b'\n');
    }

    /// Finishes the trace with how the run went, and deletes older runs of the same bot but for
    /// the last `keep`, this one included (TRC-5). With 0, none is deleted.
    pub fn end(self, summary: &Map<String, Value>, keep: usize) -> io::Result<()> {
        self.shared.lock().unwrap().is_over = true;
        self.writer.thread().unpark();
        let written = self.writer.join();
        let mut about = self.about;
        for (key, value) in summary {
            about.insert(key.clone(), value.clone());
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
            write_files(folder, n, &page)?;
        }
        rows.write_all(&pending.rows)?;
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

/// Deletes the oldest runs of the bot that `about` tells of. What cannot be deleted stays.
/// Deletes older runs of the same bot as the run `id` in `folder`, but for the last `keep`. Those
/// of one batch count as one.
pub fn delete_old_runs(folder: &Path, id: &str, keep: usize) {
    let runs = folder.join(RUNS);
    if let Some(Value::Object(about)) = summary(&runs.join(id)) {
        delete_old(&runs, &about, keep);
    }
}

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
    for path in same {
        if let Some(summary) = summary(&path).filter(|summary| is_run_of(&path, summary, about)) {
            groups.entry(group(&summary)).or_default().push(path);
        }
    }
    let own = group(&Value::from(about.clone()));
    let old = groups.into_iter().rev().skip(keep);
    for path in old.filter(|(id, _)| *id != own).flat_map(|(_, runs)| runs) {
        if has_ended(&path) {
            let _ = fs::remove_dir_all(path);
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

/// Whether rado made `folder` for a run of the bot that `about` tells of. Bots without a file go
/// by their name.
fn is_run_of(folder: &Path, summary: &Value, about: &Map<String, Value>) -> bool {
    let is_same = |key: &str| summary.get(key) == about.get(key);
    let id = folder.file_name().and_then(|name| name.to_str());
    id.is_some()
        && summary["run"].as_str() == id
        && is_same("file")
        && (!summary["file"].is_null() || is_same("bot"))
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
