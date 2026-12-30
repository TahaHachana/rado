//! Shows what happened in runs, from their traces (TRC-4).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::event::is_at;
use crate::trace::{REQUESTS, RUNS};

/// How many iterations of a loop are shown whatever happened in them.
const FIRST: usize = 3;
/// How many more are shown because of errors.
pub(crate) const FAILED: usize = 10;
/// How long a line can be, before the indent.
const LINE: usize = 160;

/// Which steps to show. Together, they mean the steps that fit all.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// The steps with this id.
    pub step: Option<String>,
    /// The steps at a loop position, such as `books[4]` or `pages[1].books[4]`.
    pub at: Option<String>,
    /// The steps that failed.
    pub failed: bool,
    /// The steps that filled this row, counting from 1.
    pub row: Option<u64>,
}

/// The runs that were started in `folder`, newest first, with their summaries.
pub fn runs(folder: &Path) -> Vec<(PathBuf, Value)> {
    let folders = std::fs::read_dir(folder.join(RUNS))
        .into_iter()
        .flatten()
        .flatten();
    let mut runs: Vec<_> = folders
        .filter_map(|entry| Some((entry.path(), summary(&entry.path())?)))
        .collect();
    // Ids start with the time.
    runs.sort_by(|a, b| b.0.cmp(&a.0));
    runs
}

pub(crate) fn summary(folder: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(folder.join("summary.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whether a run was started by somebody, and not by a flow.
fn is_own((_, summary): &(PathBuf, Value)) -> bool {
    summary["flow"].is_null()
}

/// Finds a run in `folder` by the start of its id, and the latest without one.
pub fn find(folder: &Path, run: Option<&str>) -> Result<PathBuf, String> {
    let Some(run) = run else {
        let latest = runs(folder).into_iter().find(is_own);
        return latest.map(|(folder, _)| folder).ok_or_else(|| {
            format!("there are no runs in {RUNS}; `rado run` leaves them where it is started")
        });
    };
    let mut found = runs(folder);
    found.retain(|(_, summary)| text(summary, "run").starts_with(run));
    // The bots of a flow often start in the same second as it.
    if found.len() > 1 && found.iter().filter(|run| is_own(run)).count() == 1 {
        found.retain(is_own);
    }
    match &found[..] {
        [(folder, _)] => Ok(folder.clone()),
        [] => Err(format!("no run {run:?}; `rado trace --list` lists them")),
        several => {
            let ids: Vec<_> = several.iter().map(|(_, s)| text(s, "run")).collect();
            Err(format!("{run:?} can be {}", ids.join(" or ")))
        }
    }
}

/// A list of the runs in `folder`, as text or as JSON Lines. Those of the bots of a flow are left
/// out, since the flow shows them.
pub fn list(folder: &Path, json: bool) -> String {
    let mut out = String::new();
    let mut runs = runs(folder);
    runs.retain(is_own);
    if runs.is_empty() && !json {
        return format!("no runs in {RUNS}\n");
    }
    for (_, summary) in runs {
        if json {
            let _ = writeln!(out, "{summary}");
            continue;
        }
        let (id, bot) = (text(&summary, "run"), name(&summary));
        let error = summary["error"]["message"].as_str().unwrap_or_default();
        let entry = match (summary["entry"].as_u64(), summary["batch"].as_str()) {
            (Some(entry), Some(batch)) => format!("  entry {entry} of {batch}"),
            _ => String::new(),
        };
        let line = format!("{id}  {bot}: {}{entry}  {error}", ending(&summary));
        let _ = writeln!(out, "{}", fit(line.trim_end()));
    }
    out
}

/// The name of the bot or the flow.
fn name(summary: &Value) -> &str {
    summary["bot"].as_str().unwrap_or(text(summary, "name"))
}

/// The first lines about a run: how it went, and with what inputs.
pub(crate) fn head(summary: &Value) -> String {
    let (id, name) = (text(summary, "run"), clean(name(summary)));
    let mut out = format!("{id}  {name}: {}\n", ending(summary));
    if let Some(inputs) = summary["inputs"].as_object().filter(|i| !i.is_empty()) {
        let inputs: Vec<_> = inputs.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let _ = writeln!(out, "{}", fit(&format!("inputs: {}", inputs.join(", "))));
    }
    out
}

/// The JSON in each line of a file.
pub(crate) fn lines_of(file: &Path) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    // The last line may be cut, in a run that was killed.
    let lines = text.lines();
    Ok(lines
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}

/// The rows of the run in `folder` from number `from`, counting from 1.
pub fn rows_of(folder: &Path, from: usize) -> Vec<Value> {
    let rows = std::fs::read_to_string(folder.join("rows.jsonl")).unwrap_or_default();
    let lines = rows.lines().skip(from.saturating_sub(1));
    lines
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// How a run went, in a few words.
fn ending(summary: &Value) -> String {
    let how = match summary.get("ok") {
        None => return "did not end".into(),
        _ if summary["interrupted"] == true => "interrupted",
        Some(ok) if ok == true => "ok",
        _ => "failed",
    };
    let rows = summary["rows"].as_u64().unwrap_or_default();
    let seconds = summary["seconds"].as_f64().unwrap_or_default();
    let absorbed = match summary["absorbed"].as_u64() {
        Some(0) | None => String::new(),
        Some(1) => ", 1 error passed over".into(),
        Some(n) => format!(", {n} errors passed over"),
    };
    let s = if rows == 1 { "" } else { "s" };
    format!("{how}, {rows} row{s}{absorbed}, {seconds:.1} s")
}

/// What the pages of the run in `folder` loaded, by host and kind (TRC-6).
pub fn requests(folder: &Path) -> Result<Vec<Value>, String> {
    let Ok(text) = std::fs::read_to_string(folder.join(REQUESTS)) else {
        let folder = folder.display();
        return Err(format!(
            "{folder} does not say what its pages loaded: the run has not ended, or an older rado made it"
        ));
    };
    serde_json::from_str(&text).map_err(|e| format!("{REQUESTS} in {}: {e}", folder.display()))
}

/// The same as a table for people, with a total.
pub fn requests_text(loads: &[Value]) -> String {
    if loads.is_empty() {
        return "The run loaded nothing from the web.\n".into();
    }
    let number = |load: &Value, key: &str| load[key].as_u64().unwrap_or_default();
    let sum = |key| loads.iter().map(|load| number(load, key)).sum::<u64>();
    let heads = [
        "host", "kind", "requests", "blocked", "failed", "size", "time",
    ];
    let mut lines = vec![heads.map(str::to_owned)];
    for load in loads {
        let text = |key: &str| clean(load[key].as_str().unwrap_or_default());
        lines.push([
            text("host"),
            text("kind"),
            number(load, "requests").to_string(),
            number(load, "blocked").to_string(),
            number(load, "failed").to_string(),
            size(number(load, "bytes")),
            match number(load, "ms") {
                ms @ 0..1000 => format!("{ms} ms"),
                ms => format!("{:.1} s", ms as f64 / 1000.0),
            },
        ]);
    }
    // Times are not added up, since much loads at the same time.
    lines.push([
        "all".into(),
        String::new(),
        sum("requests").to_string(),
        sum("blocked").to_string(),
        sum("failed").to_string(),
        size(sum("bytes")),
        String::new(),
    ]);
    let width = |i: usize| lines.iter().map(|line| line[i].chars().count()).max();
    let widths: Vec<_> = (0..heads.len()).filter_map(width).collect();
    let mut out = String::from(
        "The time is how long something loaded, not how much sooner the run ends without it.\n\n",
    );
    for line in &lines {
        let cells = line.iter().zip(&widths).enumerate();
        let cells = cells.map(|(i, (cell, width))| match i {
            0 | 1 => format!("{cell:<width$}"),
            _ => format!("{cell:>width$}"),
        });
        let line = cells.collect::<Vec<_>>().join("  ");
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.1} kB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// What happened in one run.
#[derive(Debug)]
pub struct History {
    folder: PathBuf,
    summary: Value,
    /// In the order they were written.
    events: Vec<Value>,
    steps: BTreeMap<u64, Step>,
}

/// A step that ran.
#[derive(Debug, Default)]
struct Step {
    /// Its last event: the end if it has one.
    event: Value,
    parent: Option<u64>,
    children: Vec<u64>,
    /// Whether it or a step in it failed.
    has_error: bool,
}

impl History {
    /// Reads the trace in the folder of a run. One that did not end can be read too.
    pub fn read(folder: PathBuf) -> Result<Self, String> {
        let events = lines_of(&folder.join("events.jsonl"))?;
        let mut steps = BTreeMap::<u64, Step>::new();
        for event in events.iter().filter(|event| event["event"] != "row") {
            let Some(n) = event["n"].as_u64() else {
                continue;
            };
            let step = steps.entry(n).or_default();
            step.event = event.clone();
            step.parent = event["parent"].as_u64();
            step.has_error |= event["error"].is_object();
        }
        // From the last to the first, so that errors go up from step to step.
        let numbers: Vec<_> = steps.keys().copied().rev().collect();
        for n in numbers {
            let Some(parent) = steps[&n].parent else {
                continue;
            };
            let has_error = steps[&n].has_error;
            let parent = steps.entry(parent).or_default();
            parent.children.insert(0, n);
            parent.has_error |= has_error;
        }
        Ok(Self {
            summary: summary(&folder).unwrap_or_default(),
            folder,
            events,
            steps,
        })
    }

    /// The events of the steps that `filter` names.
    pub fn events(&self, filter: &Filter) -> Result<Vec<&Value>, String> {
        let chosen = self.chosen(filter)?;
        let is_chosen = |event: &&Value| match (&chosen, event["n"].as_u64()) {
            (Some(chosen), Some(n)) => {
                let other_row = event["row"].as_u64().is_some_and(|row| {
                    event["event"] == "row" && filter.row.is_some_and(|wanted| wanted != row)
                });
                chosen.contains(&n) && !other_row
            }
            _ => true,
        };
        Ok(self.events.iter().filter(is_chosen).collect())
    }

    /// The run as a tree of the steps that `filter` names, and those around them.
    pub fn tree(&self, filter: &Filter) -> Result<String, String> {
        let chosen = self.chosen(filter)?;
        let mut out = head(&self.summary);
        // With the steps around those that were chosen.
        let visible = chosen.as_ref().map(|chosen| {
            let mut visible = chosen.clone();
            for n in chosen {
                let mut parent = self.steps[n].parent;
                while let Some(n) = parent.filter(|n| visible.insert(*n)) {
                    parent = self.steps[&n].parent;
                }
            }
            visible
        });
        let roots = self.steps.iter().filter(|(_, step)| step.parent.is_none());
        let roots: Vec<_> = roots.map(|(n, _)| *n).collect();
        self.steps_text(&roots, 0, visible.as_ref(), &mut out);
        if chosen.is_some_and(|chosen| chosen.is_empty()) {
            out.push_str("no step is like that\n");
        }
        if let Some(row) = filter.row {
            self.row(row, &mut out);
        }
        Ok(out)
    }

    /// The steps that were asked for; `None` for all.
    fn chosen(&self, filter: &Filter) -> Result<Option<BTreeSet<u64>>, String> {
        if filter.step.is_none() && filter.at.is_none() && !filter.failed && filter.row.is_none() {
            return Ok(None);
        }
        let filled = filter.row.map(|row| self.filled(row)).transpose()?;
        let is_chosen = |n: &u64, step: &Step| {
            let event = &step.event;
            filter.step.as_deref().is_none_or(|id| event["step"] == id)
                && filter
                    .at
                    .as_deref()
                    .is_none_or(|at| is_at(text(event, "position"), at))
                && (!filter.failed || event["error"].is_object())
                && filled.as_ref().is_none_or(|filled| filled.contains(n))
        };
        let chosen = self.steps.iter().filter(|(n, step)| is_chosen(n, step));
        Ok(Some(chosen.map(|(n, _)| *n).collect()))
    }

    fn row_event(&self, row: u64) -> Result<&Value, String> {
        let mut rows = self.events.iter().filter(|event| event["event"] == "row");
        let count = rows.clone().count();
        rows.find(|event| event["row"] == row)
            .ok_or_else(|| format!("there is no row {row}: the run gave {count}"))
    }

    /// The steps that filled a row, and the one that output it.
    fn filled(&self, row: u64) -> Result<BTreeSet<u64>, String> {
        let event = self.row_event(row)?;
        let mut left: Vec<_> = event["n"].as_u64().into_iter().collect();
        for steps in event["from"]
            .as_object()
            .into_iter()
            .flat_map(|f| f.values())
        {
            left.extend(numbers(steps));
        }
        let mut filled = BTreeSet::new();
        // A loop that filled a list did so with the steps in it.
        while let Some(n) = left.pop() {
            if let Some(step) = self.steps.get(&n)
                && filled.insert(n)
            {
                left.extend(&step.children);
            }
        }
        Ok(filled)
    }

    /// Shows a row, and for each field the step that set it and with what selector.
    fn row(&self, row: u64, out: &mut String) {
        let Ok(event) = self.row_event(row) else {
            return;
        };
        let values = self.rows(row as usize).into_iter().next();
        let values = values.unwrap_or_default();
        let _ = writeln!(out, "\nrow {row}");
        for (name, value) in values.as_object().into_iter().flatten() {
            let from = match self.set_by(event, name) {
                from if from.is_empty() => "not set".into(),
                from => format!("from {from}"),
            };
            let value = cut(&value.to_string(), 80);
            let _ = writeln!(out, "  {}", fit(&format!("{name}: {value}  {from}")));
        }
    }

    /// The steps that set a field of the row that `event` is about, with their selectors.
    fn set_by(&self, event: &Value, name: &str) -> String {
        let steps = numbers(&event["from"][name]);
        let steps = steps.filter_map(|n| Some((n, &self.steps.get(&n)?.event)));
        let steps = steps.map(|(n, event)| {
            let read = &event["facts"]["fields"][name];
            let selector = match read["selector"].as_str() {
                Some(selector) => format!(", {selector}"),
                None => String::new(),
            };
            format!("{} #{n}{selector}", text(event, "step"))
        });
        steps.collect::<Vec<_>>().join(" and ")
    }

    /// The steps that set a field of a row, in a few words.
    pub(crate) fn source(&self, row: u64, name: &str) -> String {
        let steps = self.row_event(row).map(|event| self.set_by(event, name));
        match steps.unwrap_or_default() {
            steps if steps.is_empty() => "not set".into(),
            steps => steps,
        }
    }

    /// Whether a row has a field, if only null.
    pub(crate) fn has_field(&self, row: u64, name: &str) -> bool {
        let row = self.rows(row as usize).into_iter().next();
        row.is_some_and(|row| row.get(name).is_some())
    }

    /// Whether the bot has this field in its `output`.
    pub(crate) fn declares(&self, name: &str) -> bool {
        let bot = std::fs::read_to_string(self.folder.join("bot.json")).unwrap_or_default();
        let bot: Value = serde_json::from_str(&bot).unwrap_or_default();
        !bot["output"][name].is_null()
    }

    /// Shows steps that are in the same step, or in none.
    fn steps_text(
        &self,
        steps: &[u64],
        depth: usize,
        visible: Option<&BTreeSet<u64>>,
        out: &mut String,
    ) {
        let is_visible = |n: &&u64| visible.is_none_or(|visible| visible.contains(n));
        for n in steps.iter().filter(is_visible) {
            let step = &self.steps[n];
            let indent = "  ".repeat(depth);
            let _ = writeln!(out, "{indent}{}", fit(&describe(&step.event)));
            let mut iterations: Vec<(&str, Vec<u64>)> = Vec::new();
            for child in step.children.iter().filter(is_visible) {
                let position = text(&self.steps[child].event, "position");
                match iterations.last_mut() {
                    Some((last, children)) if *last == position => children.push(*child),
                    _ => iterations.push((position, vec![*child])),
                }
            }
            if !is_loop(step) {
                self.steps_text(&step.children, depth + 1, visible, out);
                continue;
            }
            let mut failed = 0;
            let mut left_out = 0;
            let count = iterations.len();
            for (i, (position, children)) in iterations.iter().enumerate() {
                let has_error = children.iter().any(|child| self.steps[child].has_error);
                let because_of_error = has_error && failed < FAILED;
                // A line that says that one is left out is as long as that one.
                let shown = visible.is_some() || count <= FIRST + 1 || i < FIRST;
                if !shown && !because_of_error {
                    left_out += 1;
                    continue;
                }
                failed += usize::from(has_error);
                skipped(&mut left_out, &indent, out);
                let index = position.rfind('[').map_or("", |at| &position[at..]);
                let _ = writeln!(out, "{indent}  {index}");
                self.steps_text(children, depth + 2, visible, out);
            }
            skipped(&mut left_out, &indent, out);
        }
    }

    /// The steps in the step with number `parent`, or those in none, from the one with index `from`,
    /// and how many there are. With `failed`, only those that failed or have one in them that did.
    pub fn children(
        &self,
        parent: Option<u64>,
        failed: bool,
        from: usize,
        count: usize,
    ) -> (Vec<Value>, usize) {
        let numbers: Vec<u64> = match parent {
            Some(n) => self.steps.get(&n).map(|step| step.children.clone()),
            None => {
                let roots = self.steps.iter().filter(|(_, step)| step.parent.is_none());
                Some(roots.map(|(n, _)| *n).collect())
            }
        }
        .unwrap_or_default();
        let shown = |n: &u64| !failed || self.steps[n].has_error;
        let numbers: Vec<_> = numbers.into_iter().filter(shown).collect();
        let steps = numbers.iter().skip(from).take(count).map(|n| {
            let step = &self.steps[n];
            json!({
                "n": n,
                "text": fit(&describe(&step.event)),
                "position": step.event["position"],
                "holds": !step.children.is_empty(),
                "hasError": step.has_error,
                "outcome": step.event["outcome"],
            })
        });
        (steps.collect(), numbers.len())
    }

    /// The folder of the run.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// All the events of the step with number `n`.
    pub fn events_of(&self, n: u64) -> Result<Vec<&Value>, String> {
        let events: Vec<_> = self.events.iter().filter(|e| e["n"] == n).collect();
        match events.is_empty() {
            true => Err(format!("there is no event {n}")),
            false => Ok(events),
        }
    }

    /// All about the step with number `n`, and where its files are.
    pub fn event_text(&self, n: u64) -> Result<String, String> {
        let events = self.events_of(n)?;
        let mut out = String::new();
        // The start says nothing that the end does not.
        for event in &events {
            if event["event"] != "start" || events.len() == 1 {
                let event = format!("{event:#}");
                let lines: Vec<_> = event.lines().map(clean).collect();
                let _ = writeln!(out, "{}", lines.join("\n"));
            }
        }
        let files = events.iter().filter_map(|event| event["files"].as_object());
        for name in files.flat_map(|files| files.values()) {
            let path = self.folder.join(name.as_str().unwrap_or_default());
            let _ = writeln!(out, "{}", clean(&path.display().to_string()));
        }
        Ok(out)
    }

    /// The rows from number `from`, counting from 1.
    pub fn rows(&self, from: usize) -> Vec<Value> {
        rows_of(&self.folder, from)
    }

    /// How the run went. Without `ok` if it did not end.
    pub fn summary(&self) -> &Value {
        &self.summary
    }
}

/// A text without control characters. Those of a web page could otherwise reach the terminal, and
/// change what it shows.
pub fn clean(text: &str) -> String {
    text.replace(char::is_control, " ")
}

fn skipped(left_out: &mut usize, indent: &str, out: &mut String) {
    if *left_out > 0 {
        let _ = writeln!(out, "{indent}  ... {left_out} more");
        *left_out = 0;
    }
}

fn is_loop(step: &Step) -> bool {
    matches!(
        text(&step.event, "do"),
        "each" | "paginate" | "while" | "each_option"
    )
}

/// A step in one line.
pub fn describe(event: &Value) -> String {
    let n = &event["n"];
    let mut line = format!("{} ({}) #{n}", text(event, "step"), text(event, "do"));
    let Some(ms) = event["ms"].as_f64() else {
        return format!("{line}  did not end");
    };
    let _ = write!(line, "  {}", time(ms));
    if let Some(attempts) = event["attempts"].as_u64() {
        let _ = write!(line, ", {attempts} attempts");
    }
    let outcome = text(event, "outcome");
    if outcome != "ok" {
        let _ = write!(line, "  {}", outcome.to_uppercase());
    }
    let error = &event["error"];
    if error.is_object() {
        // The steps around the one that failed only pass the error on.
        return match error["step"] == event["step"] && error["position"] == event["position"] {
            true => format!("{line}: {}", text(error, "message")),
            false => format!("{line} by {}", text(error, "step")),
        };
    }
    let facts = facts(&event["facts"]);
    if !facts.is_empty() {
        let _ = write!(line, "  {facts}");
    }
    line
}

/// What a step did, in a few words.
fn facts(facts: &Value) -> String {
    let mut said = Vec::new();
    for (name, fact) in facts.as_object().into_iter().flatten() {
        said.push(match (name.as_str(), fact) {
            ("fields", Value::Object(fields)) => {
                let fields = fields.iter().map(|(k, f)| format!("{k}={}", f["value"]));
                fields.collect::<Vec<_>>().join(" ")
            }
            ("row" | "vars", Value::Object(values)) => {
                let values = values.iter().map(|(k, v)| format!("{k}={v}"));
                values.collect::<Vec<_>>().join(" ")
            }
            ("matched", fact) if fact == 1 => continue,
            ("matched", n) => format!("matched {n}"),
            ("number", n) => format!("row {n}"),
            ("times", n) if n == 1 => "1 time".into(),
            ("times", n) => format!("{n} times"),
            ("selector" | "url" | "message", Value::String(text)) => text.clone(),
            (name, fact) => format!("{name}={fact}"),
        });
    }
    said.join("  ")
}

pub(crate) fn time(ms: f64) -> String {
    match ms {
        ..10.0 => format!("{ms:.1} ms"),
        ..10_000.0 => format!("{ms:.0} ms"),
        _ => format!("{:.1} s", ms / 1000.0),
    }
}

/// A text from a trace as one line that is not too long.
pub fn fit(line: &str) -> String {
    cut(&clean(line), LINE)
}

pub(crate) fn cut(text: &str, length: usize) -> String {
    match text.char_indices().nth(length) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

fn numbers(list: &Value) -> impl Iterator<Item = u64> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
}

pub(crate) fn text<'j>(json: &'j Value, key: &str) -> &'j str {
    json[key].as_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn trc_4_steps_are_described_in_one_line() {
        let read = json!({
            "n": 4, "step": "read", "do": "extract", "ms": 1.25, "outcome": "ok",
            "facts": { "fields": { "a": { "selector": "h1", "matched": 1, "value": "x\u{1b}[31m\n" } } },
        });
        assert_eq!(
            fit(&describe(&read)),
            "read (extract) #4  1.2 ms  a=\"x\\u001b[31m\\n\""
        );
        let open = json!({ "n": 1, "step": "open", "do": "goto", "ms": 12345, "outcome": "absorbed",
            "attempts": 2, "error": { "message": "no \u{1b}[31m\u{9b}answer", "step": "open" } });
        assert_eq!(
            fit(&describe(&open)),
            "open (goto) #1  12.3 s, 2 attempts  ABSORBED: no  [31m answer"
        );
        let start = json!({ "n": 2, "step": "a", "do": "each" });
        assert_eq!(describe(&start), "a (each) #2  did not end");
    }
}
