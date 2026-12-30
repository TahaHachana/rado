//! What a run reports as it goes (TRC-2).

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use rado_cdp::network::Loads;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::capture::PageFiles;
use crate::debug::Pause;
use crate::error::Error;
use crate::pages::LoopEnd;
use crate::run::Run;

/// How much of a text events show.
const TEXT: usize = 200;
/// How much of a list events show.
const LIST: usize = 20;

/// Something that happened in a run.
#[derive(Debug)]
#[non_exhaustive]
pub enum Event<'e> {
    /// The run starts, and adds up what its pages load here, if it keeps pages at all (TRC-6).
    Loads(&'e Loads),
    /// A step that holds others starts.
    Started(&'e StepStart<'e>),
    /// A step that holds no others starts. Traces leave it out, since its end says the same.
    Reached(&'e StepStart<'e>),
    /// A step ended.
    Ended(&'e StepEnd<'e>),
    /// A row was output.
    #[non_exhaustive]
    Row {
        row: &'e Map<String, Value>,
        /// Which row it is, from 1.
        number: usize,
        /// The number of the `emit` step.
        step: usize,
        /// For each field that was set, the numbers of the steps that set it. A list can have several.
        from: &'e HashMap<String, Vec<usize>>,
    },
    /// A file was saved.
    Saved {
        /// Its path from the folder of all files.
        path: &'e str,
        bytes: u64,
    },
    /// A step failed, and its `onError` let the run go on.
    Absorbed(&'e Error),
    /// Something that people should know, and that does not stop the run.
    Warning(&'e str),
    /// A `paginate`, `load_more`, `scroll` or `while` step came to its end.
    LoopEnded {
        /// The step's id.
        step: &'e str,
        /// Where the loops around it are.
        position: &'e str,
        reason: LoopEnd,
        /// How many pages, clicks, scrolls or times it took.
        times: usize,
    },
    /// A debugger paused the run.
    Paused(&'e Pause<'e>),
    /// A person chose an element while the run was paused: what it is, and selectors for it.
    Picked(&'e Value),
    /// The run goes on after a pause, or ends.
    Resumed,
}

/// Whether a step at `position`, such as `pages[1].books[4]`, is in the iteration `at`, which can
/// leave out the loops around it: `books[4]`.
pub fn is_at(position: &str, at: &str) -> bool {
    let position: Vec<_> = position.split('.').collect();
    let at: Vec<_> = at.split('.').collect();
    position.windows(at.len()).any(|part| part == at)
}

/// A step that started.
#[derive(Debug)]
#[non_exhaustive]
pub struct StepStart<'e> {
    /// Its number, from 1, in the order that steps start.
    pub n: usize,
    /// The number of the step it is in.
    pub parent: Option<usize>,
    /// Its id.
    pub step: &'e str,
    /// Its type, as `do` has it.
    pub action: &'static str,
    /// Where the loops around it are, such as `pages[1].books[4]`.
    pub position: String,
    /// When it started, from the start of the run.
    pub at: Duration,
}

/// A step that ended.
#[derive(Debug)]
#[non_exhaustive]
pub struct StepEnd<'e> {
    pub start: &'e StepStart<'e>,
    pub time: Duration,
    pub outcome: Outcome,
    /// How often it was tried.
    pub attempts: u32,
    /// What it did, by name, such as `selector`, `matched` and `url`.
    pub facts: &'e Map<String, Value>,
    /// Why it failed.
    pub error: Option<&'e Error>,
    /// What the page showed, if that was to be kept.
    pub files: Option<&'e Arc<PageFiles>>,
}

/// How a step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    Ok,
    /// It failed, and so did the step it is in, unless that is a `try` with another alternative.
    Failed,
    /// It failed, and its `onError` let the run go on.
    Absorbed,
    /// It ended the run without failing.
    Stopped,
    /// A step in it ended the iteration of the loop around both.
    Skipped,
}

impl Outcome {
    /// The name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
            Self::Absorbed => "absorbed",
            Self::Stopped => "stopped",
            Self::Skipped => "skipped",
        }
    }
}

impl StepStart<'_> {
    /// The event as a trace has it.
    pub fn to_json(&self) -> Value {
        parsed(|out| self.write(out))
    }

    /// Writes the event as a trace has it. Runs have many, so nothing is copied for it.
    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        self.write_keys("start", out);
        out.push(b'}');
    }

    fn write_keys(&self, event: &str, out: &mut Vec<u8>) {
        out.extend(b"{\"event\":");
        write(out, event);
        key(out, "n", &self.n);
        if let Some(parent) = &self.parent {
            key(out, "parent", parent);
        }
        key(out, "step", self.step);
        key(out, "do", self.action);
        if !self.position.is_empty() {
            key(out, "position", &self.position);
        }
        key(out, "at", &milliseconds(self.at));
    }
}

impl StepEnd<'_> {
    /// The event as a trace has it.
    pub fn to_json(&self) -> Value {
        parsed(|out| self.write(out))
    }

    /// Writes the event as a trace has it.
    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        self.start.write_keys("step", out);
        key(out, "ms", &milliseconds(self.time));
        key(out, "outcome", self.outcome.name());
        if self.attempts > 1 {
            key(out, "attempts", &self.attempts);
        }
        if !self.facts.is_empty() {
            key(out, "facts", self.facts);
        }
        if let Some(error) = self.error {
            key(out, "error", &error.to_json());
        }
        if let Some(files) = self.files {
            let name = |kind: &str| Value::from(format!("files/{}.{kind}", self.start.n));
            let mut names = json!({ "log": name("json") });
            if files.html.is_some() {
                names["html"] = name("html");
            }
            match &files.screenshot {
                Ok(_) => names["screenshot"] = name("png"),
                Err(why) => key(out, "noScreenshot", why),
            }
            key(out, "files", &names);
        }
        out.push(b'}');
    }
}

/// Writes a value as JSON.
pub(crate) fn write<T: Serialize + ?Sized>(out: &mut Vec<u8>, value: &T) {
    // Only a map without text keys or a failing writer could be an error.
    serde_json::to_writer(out, value).expect("plain values can be written");
}

/// Writes one more key of an object.
pub(crate) fn key<T: Serialize + ?Sized>(out: &mut Vec<u8>, name: &str, value: &T) {
    out.push(b',');
    write(out, name);
    out.push(b':');
    write(out, value);
}

fn parsed(write: impl FnOnce(&mut Vec<u8>)) -> Value {
    let mut out = Vec::new();
    write(&mut out);
    serde_json::from_slice(&out).expect("events are written as JSON")
}

/// Milliseconds, with two decimals: many steps take less than one.
fn milliseconds(time: Duration) -> f64 {
    (time.as_secs_f64() * 100_000.0).round() / 100.0
}

/// For each field that was set, the numbers of the steps that set it.
pub(crate) type From = HashMap<String, Vec<usize>>;

/// The current row, and which steps set its fields.
#[derive(Debug, Clone, Default)]
pub(crate) struct Row {
    values: Map<String, Value>,
    from: HashMap<String, Vec<usize>>,
}

impl Row {
    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.values.keys()
    }

    /// Sets a field, from the step with number `step`.
    pub fn set(&mut self, name: &str, value: Value, step: usize) {
        self.from.insert(name.to_owned(), vec![step]);
        self.values.insert(name.to_owned(), value);
    }

    /// Adds to a list field, or starts it.
    pub fn add(&mut self, name: &str, items: Vec<Value>, step: usize) {
        match self.values.get_mut(name) {
            Some(Value::Array(list)) => {
                list.extend(items);
                self.from.entry(name.to_owned()).or_default().push(step);
            }
            _ => self.set(name, items.into(), step),
        }
    }

    pub fn from(&self) -> &HashMap<String, Vec<usize>> {
        &self.from
    }

    pub fn into_value(self) -> Value {
        self.values.into()
    }
}

impl Deref for Row {
    type Target = Map<String, Value>;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl Run<'_> {
    /// Keeps a fact for the event of the current step.
    pub(crate) fn note(&mut self, name: &str, fact: impl Into<Value>) {
        let mut fact = fact.into();
        self.plan.secrets.mask_value(&mut fact);
        self.facts.insert(name.to_owned(), fact);
    }

    /// Notes values that were read or written, in short.
    pub(crate) fn note_values(&mut self, name: &str, values: &Map<String, Value>) {
        if !values.is_empty() {
            let values = values.iter();
            let values: Map<_, _> = values.map(|(k, v)| (k.clone(), self.short(v))).collect();
            self.facts.insert(name.to_owned(), values.into());
        }
    }

    /// A value as events show it: without secrets, and cut if it is long.
    pub(crate) fn short(&self, value: &Value) -> Value {
        if self.plan.secrets.is_empty() {
            return cut(value);
        }
        // A part of a secret would not be recognized, so it is masked before it is cut.
        let mut value = value.clone();
        self.plan.secrets.mask_value(&mut value);
        cut(&value)
    }
}

fn cut(value: &Value) -> Value {
    match value {
        Value::String(text) => match text.char_indices().nth(TEXT) {
            Some((end, _)) => format!("{}...", &text[..end]).into(),
            None => value.clone(),
        },
        Value::Array(items) => {
            let mut short: Vec<_> = items.iter().take(LIST).map(cut).collect();
            if items.len() > LIST {
                short.push(format!("... {} more", items.len() - LIST).into());
            }
            short.into()
        }
        Value::Object(object) => {
            let entries = object.iter().map(|(k, v)| (k.clone(), cut(v)));
            Value::Object(entries.collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trc_2_long_values_are_cut() {
        assert_eq!(cut(&json!("é".repeat(200))), json!("é".repeat(200)));
        let long = json!({ "a": ["é".repeat(201)], "b": 5 });
        let short = json!({ "a": [format!("{}...", "é".repeat(200))], "b": 5 });
        assert_eq!(cut(&long), short);
        let list: Vec<_> = (0..25).collect();
        let list = cut(&json!(list));
        assert_eq!(list.as_array().unwrap().len(), 21);
        assert_eq!(list[20], "... 5 more");
    }

    #[test]
    fn trc_4_a_list_remembers_every_step_that_added_to_it() {
        let mut row = Row::default();
        row.add("a", vec![1.into()], 3);
        row.add("a", vec![2.into()], 7);
        assert_eq!(row["a"], json!([1, 2]));
        assert_eq!(row.from()["a"], [3, 7]);
        row.set("a", 1.into(), 9);
        assert_eq!(row.from()["a"], [9]);
    }

    #[test]
    fn trc_4_positions_can_leave_out_the_loops_around() {
        for (at, expected) in [
            ("pages[1].books[4]", true),
            ("books[4]", true),
            ("pages[1]", true),
            ("books[40]", false),
            ("pages[1].tags[0]", false),
        ] {
            assert_eq!(is_at("pages[1].books[4].tags[2]", at), expected, "{at}");
        }
        assert!(!is_at("", "books[4]"));
    }
}
