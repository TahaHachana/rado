//! Keeps what happened in a run in a folder of its own (TRC-1).

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::event::Event;
use crate::run::Plan;

/// Where runs are kept, from the folder rado runs in.
pub const RUNS: &str = ".rado/runs";
/// How long a run that did not end is left alone, since it may still be going.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

/// The trace of a run under way.
#[derive(Debug)]
pub struct Trace {
    folder: PathBuf,
    /// What `summary.json` says from the start.
    about: Map<String, Value>,
    lines: Sender<Line>,
    writer: JoinHandle<io::Result<()>>,
}

/// A line to write.
#[derive(Debug)]
enum Line {
    Event(Value),
    Row(Map<String, Value>),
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
        let Value::Object(about) = about else {
            unreachable!("it is an object");
        };
        write_summary(&folder, &about)?;

        let events = File::create_new(folder.join("events.jsonl"))?;
        let rows = File::create_new(folder.join("rows.jsonl"))?;
        let (lines, received) = channel();
        let writer = std::thread::Builder::new()
            .name("rado-trace".into())
            .spawn(move || write(&received, events, rows))?;
        Ok(Self {
            folder,
            about,
            lines,
            writer,
        })
    }

    /// The folder of the run.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keeps an event. It is written in the background; [`Trace::end`] tells if that failed.
    pub fn event(&self, event: &Event<'_>) {
        let line = match event {
            Event::Started(start) => start.to_json(),
            Event::Ended(end) => end.to_json(),
            Event::Row {
                row,
                number,
                step,
                from,
            } => {
                let from = row.keys().filter_map(|name| from.get_key_value(name));
                let from: Map<_, _> = from
                    .map(|(name, steps)| (name.clone(), steps.as_slice().into()))
                    .collect();
                let _ = self.lines.send(Line::Row((*row).clone()));
                json!({ "event": "row", "n": step, "row": number, "from": from })
            }
            // The events of their steps say the same.
            Event::Absorbed(_) | Event::LoopEnded { .. } => return,
        };
        let _ = self.lines.send(Line::Event(line));
    }

    /// Finishes the trace with how the run went, and deletes older runs of the same bot but for
    /// the last `keep`, this one included (TRC-5).
    pub fn end(self, summary: &Map<String, Value>, keep: usize) -> io::Result<()> {
        drop(self.lines);
        let written = self.writer.join();
        let mut about = self.about;
        for (key, value) in summary {
            about.insert(key.clone(), value.clone());
        }
        write_summary(&self.folder, &about)?;
        written.unwrap_or_else(|_| Err(io::Error::other("the writer stopped")))?;
        if let Some(runs) = self.folder.parent() {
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

/// Writes lines until there are no more to come. Nothing stays in memory while it waits, so a run
/// that is killed leaves all but its last moment.
fn write(lines: &Receiver<Line>, events: File, rows: File) -> io::Result<()> {
    let mut events = BufWriter::new(events);
    let mut rows = BufWriter::new(rows);
    while let Ok(first) = lines.recv() {
        // Rows are few enough to go with the events that came before them.
        for line in std::iter::once(first).chain(lines.try_iter().take(1000)) {
            let file = match line {
                Line::Event(_) => &mut events,
                Line::Row(_) => &mut rows,
            };
            match line {
                Line::Event(event) => serde_json::to_writer(&mut *file, &event)?,
                Line::Row(row) => serde_json::to_writer(&mut *file, &row)?,
            }
            file.write_all(b"\n")?;
        }
        events.flush()?;
        rows.flush()?;
    }
    Ok(())
}

/// Deletes the oldest runs of the bot that `about` tells of. What cannot be deleted stays.
fn delete_old(runs: &Path, about: &Map<String, Value>, keep: usize) {
    let Ok(folders) = fs::read_dir(runs) else {
        return;
    };
    let mut same: Vec<_> = folders
        .flatten()
        // Not a link to a folder elsewhere.
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| is_run_of(&entry.path(), about))
        .collect();
    // Ids start with the time.
    same.sort_by_key(|entry| std::cmp::Reverse(entry.file_name()));
    for old in same.into_iter().skip(keep) {
        let old = old.path();
        if Some(old.as_path()) != about["run"].as_str().map(|id| runs.join(id)).as_deref()
            && has_ended(&old)
        {
            let _ = fs::remove_dir_all(old);
        }
    }
}

fn summary(folder: &Path) -> Option<Value> {
    let summary = fs::read_to_string(folder.join("summary.json")).ok()?;
    serde_json::from_str(&summary).ok()
}

/// Whether rado made `folder` for a run of the bot that `about` tells of. Bots without a file go
/// by their name.
fn is_run_of(folder: &Path, about: &Map<String, Value>) -> bool {
    let Some(summary) = summary(folder) else {
        return false;
    };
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
