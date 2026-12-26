//! The runs of the bot that are over, step by step (EDT-7).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use rado_run::history::{History, describe, fit, runs};
use serde_json::{Value, json};

use crate::did::Did;
use crate::state::Failure;

/// How many runs are listed. No more of a bot are kept anyway.
const RUNS: usize = 50;
/// How many steps are sent at a time.
const STEPS: usize = 200;
/// How much of a page's HTML is sent.
const HTML: usize = 1 << 20;

/// The run that was looked at last, since reading one takes time.
#[derive(Debug, Clone, Default)]
pub struct Past(Arc<Mutex<Option<Opened>>>);

#[derive(Debug)]
struct Opened {
    id: String,
    /// How long its events were. A run that goes on has more.
    length: u64,
    history: Arc<History>,
}

impl Past {
    /// Does what a tab asks for, if that is about runs.
    pub fn answer(
        &self,
        folder: &Path,
        file: &Path,
        method: &str,
        params: &Value,
    ) -> Result<Value, Failure> {
        let number = |name: &str| params[name].as_u64();
        if method == "runs" {
            return Ok(list(folder, file));
        }
        let id = params["run"].as_str().unwrap_or_default();
        let history = self.open(folder, id)?;
        match method {
            "steps" => {
                let from = number("from").unwrap_or_default() as usize;
                let failed = params["failed"] == true;
                let (steps, total) = history.children(number("parent"), failed, from, STEPS);
                Ok(json!({ "steps": steps, "total": total }))
            }
            "rows" => {
                let rows = history.rows(1);
                let total = rows.len();
                let last = rows.into_iter().enumerate();
                let last = last.skip(total.saturating_sub(crate::run::ROWS));
                let rows: Vec<_> = last
                    .map(|(i, row)| json!({ "number": i + 1, "row": row }))
                    .collect();
                Ok(json!({ "total": total, "rows": rows }))
            }
            "did" => Ok(Did::of(&history)?.to_json()),
            "event" => event(&history, number("n").unwrap_or_default()),
            _ => Err(Failure::Other(format!("there is no method {method:?}"))),
        }
    }

    /// The folder of a run.
    pub fn folder_of(folder: &Path, id: &str) -> Result<PathBuf, Failure> {
        // Only what is a run there, whatever the id looks like.
        let is_name = !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
        let folder = folder.join(rado_run::RUNS).join(id);
        if !is_name || !folder.is_dir() {
            return Err(Failure::Other("that run is not kept any more".into()));
        }
        Ok(folder)
    }

    pub fn open(&self, folder: &Path, id: &str) -> Result<Arc<History>, Failure> {
        let folder = Self::folder_of(folder, id)?;
        let length = std::fs::metadata(folder.join("events.jsonl")).map_or(0, |file| file.len());
        let mut opened = self.0.lock().unwrap();
        if let Some(opened) = &*opened
            && opened.id == id
            && opened.length == length
        {
            return Ok(opened.history.clone());
        }
        let history = Arc::new(History::read(folder)?);
        *opened = Some(Opened {
            id: id.to_owned(),
            length,
            history: history.clone(),
        });
        Ok(history)
    }
}

/// The runs of the bot in `file`, newest first.
fn list(folder: &Path, file: &Path) -> Value {
    let file = file.canonicalize().unwrap_or_else(|_| file.to_owned());
    let file = file.to_string_lossy();
    let runs = runs(folder).into_iter().map(|(_, summary)| summary);
    runs.filter(|summary| summary["file"] == *file)
        .take(RUNS)
        .collect()
}

/// All about a step that ran, with the page as it was.
fn event(history: &History, n: u64) -> Result<Value, Failure> {
    let events = history.events_of(n)?;
    let is_step = |event: &&&Value| event["event"] != "row";
    let Some(event) = events.iter().rev().find(is_step) else {
        return Err(Failure::Other(format!("there is no step {n}")));
    };
    let files = history.folder().join("files");
    let read = |kind: &str| match event["files"].is_object() {
        true => std::fs::read(files.join(format!("{n}.{kind}"))).ok(),
        false => None,
    };
    let text = |kind: &str| {
        let mut bytes = read(kind)?;
        bytes.truncate(HTML);
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    Ok(json!({
        "event": event,
        "text": fit(&describe(event)),
        "screenshot": read("png").map(|png| BASE64_STANDARD.encode(png)),
        "html": text("html"),
        "log": text("json").and_then(|log| serde_json::from_str::<Value>(&log).ok()),
    }))
}
