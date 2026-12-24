//! `rado trace`: shows what happened in a run (TRC-4).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rado_run::RUNS;
use serde_json::Value;

use crate::file;
use crate::output::{clean, print};

/// How many iterations of a loop are shown whatever happened in them.
const FIRST: usize = 3;
/// How many more are shown because of errors.
const FAILED: usize = 10;
/// How long a line can be, before the indent.
const LINE: usize = 160;

#[derive(clap::Args)]
pub struct Args {
    /// The run: its id, the start of it, or its folder. The latest when left out.
    run: Option<String>,
    /// Show the steps with this id.
    #[arg(long, value_name = "ID")]
    step: Option<String>,
    /// Show the steps at a loop position, such as `books[4]` or `pages[1].books[4]`.
    #[arg(long, value_name = "POSITION")]
    at: Option<String>,
    /// Show the steps that failed.
    #[arg(long)]
    failed: bool,
    /// Show the steps that filled this row, counting from 1.
    #[arg(long, value_name = "N")]
    row: Option<u64>,
    /// Show all about the event with this number, and where its files are.
    #[arg(long, value_name = "N", conflicts_with_all = ["step", "at", "failed", "row"])]
    event: Option<u64>,
    /// List the runs, newest first.
    #[arg(long, conflicts_with_all = ["run", "step", "at", "failed", "row", "event"])]
    list: bool,
    /// Print the events as JSON, one per line; with --list, the runs.
    #[arg(long)]
    json: bool,
}

pub fn run(args: &Args) -> ExitCode {
    let shown = if args.list {
        Ok(list(args.json))
    } else {
        find(args.run.as_deref()).and_then(|folder| Trace::read(folder)?.show(args))
    };
    match shown {
        Ok(text) => {
            print(format_args!("{text}"));
            ExitCode::SUCCESS
        }
        Err(message) => file::fail(args.json, "invalid_arguments", &message),
    }
}

/// The runs in this folder, newest first, with their summaries.
fn runs() -> Vec<(PathBuf, Value)> {
    let folders = std::fs::read_dir(RUNS).into_iter().flatten().flatten();
    let mut runs: Vec<_> = folders
        .filter_map(|entry| Some((entry.path(), summary(&entry.path())?)))
        .collect();
    // Ids start with the time.
    runs.sort_by(|a, b| b.0.cmp(&a.0));
    runs
}

fn summary(folder: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(folder.join("summary.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn find(run: Option<&str>) -> Result<PathBuf, String> {
    let Some(run) = run else {
        let latest = runs().into_iter().next();
        return latest.map(|(folder, _)| folder).ok_or_else(|| {
            format!("there are no runs in {RUNS}; `rado run` leaves them where it is started")
        });
    };
    let folder = Path::new(run);
    if summary(folder).is_some() {
        return Ok(folder.to_owned());
    }
    let mut found = runs();
    found.retain(|(_, summary)| text(summary, "run").starts_with(run));
    match &found[..] {
        [(folder, _)] => Ok(folder.clone()),
        [] => Err(format!("no run {run:?}; `rado trace --list` lists them")),
        several => {
            let ids: Vec<_> = several.iter().map(|(_, s)| text(s, "run")).collect();
            Err(format!("{run:?} can be {}", ids.join(" or ")))
        }
    }
}

fn list(json: bool) -> String {
    let mut out = String::new();
    let runs = runs();
    if runs.is_empty() && !json {
        return format!("no runs in {RUNS}\n");
    }
    for (_, summary) in runs {
        if json {
            let _ = writeln!(out, "{summary}");
            continue;
        }
        let (id, bot) = (text(&summary, "run"), text(&summary, "bot"));
        let error = summary["error"]["message"].as_str().unwrap_or_default();
        let line = format!("{id}  {bot}: {}  {error}", ending(&summary));
        let _ = writeln!(out, "{}", fit(line.trim_end()));
    }
    out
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

/// The trace of one run.
struct Trace {
    folder: PathBuf,
    summary: Value,
    /// In the order they were written.
    events: Vec<Value>,
    steps: BTreeMap<u64, Step>,
}

/// A step that ran.
#[derive(Default)]
struct Step {
    /// Its last event: the end if it has one.
    event: Value,
    parent: Option<u64>,
    children: Vec<u64>,
    /// Whether it or a step in it failed.
    has_error: bool,
}

impl Trace {
    fn read(folder: PathBuf) -> Result<Self, String> {
        let file = folder.join("events.jsonl");
        let text = std::fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        // The last line may be cut, in a run that was killed.
        let events: Vec<Value> = text
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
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

    fn show(&self, args: &Args) -> Result<String, String> {
        if let Some(n) = args.event {
            return self.one_event(n, args.json);
        }
        let chosen = self.chosen(args)?;
        if args.json {
            let mut out = String::new();
            let is_chosen = |event: &Value| match (&chosen, event["n"].as_u64()) {
                (Some(chosen), Some(n)) => {
                    let other_row = event["row"].as_u64().is_some_and(|row| {
                        event["event"] == "row" && args.row.is_some_and(|wanted| wanted != row)
                    });
                    chosen.contains(&n) && !other_row
                }
                _ => true,
            };
            for event in self.events.iter().filter(|event| is_chosen(event)) {
                let _ = writeln!(out, "{event}");
            }
            return Ok(out);
        }

        let summary = &self.summary;
        let mut out = format!(
            "{}  {}: {}\n",
            text(summary, "run"),
            clean(text(summary, "bot")),
            ending(summary)
        );
        if let Some(inputs) = summary["inputs"].as_object().filter(|i| !i.is_empty()) {
            let inputs: Vec<_> = inputs.iter().map(|(k, v)| format!("{k}={v}")).collect();
            let _ = writeln!(out, "{}", fit(&format!("inputs: {}", inputs.join(", "))));
        }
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
        self.tree(&roots, 0, visible.as_ref(), &mut out);
        if chosen.is_some_and(|chosen| chosen.is_empty()) {
            out.push_str("no step is like that\n");
        }
        if let Some(row) = args.row {
            self.row(row, &mut out);
        }
        Ok(out)
    }

    /// The steps that were asked for; `None` for all.
    fn chosen(&self, args: &Args) -> Result<Option<BTreeSet<u64>>, String> {
        if args.step.is_none() && args.at.is_none() && !args.failed && args.row.is_none() {
            return Ok(None);
        }
        let filled = args.row.map(|row| self.filled(row)).transpose()?;
        let is_chosen = |n: &u64, step: &Step| {
            let event = &step.event;
            args.step.as_deref().is_none_or(|id| event["step"] == id)
                && args
                    .at
                    .as_deref()
                    .is_none_or(|at| is_at(text(event, "position"), at))
                && (!args.failed || event["error"].is_object())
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
        let rows = std::fs::read_to_string(self.folder.join("rows.jsonl")).unwrap_or_default();
        let values = rows.lines().nth(row.saturating_sub(1) as usize);
        let values: Value = values
            .and_then(|line| serde_json::from_str(line).ok())
            .unwrap_or_default();
        let _ = writeln!(out, "\nrow {row}");
        for (name, value) in values.as_object().into_iter().flatten() {
            let from: Vec<_> = numbers(&event["from"][name])
                .filter_map(|n| Some((n, &self.steps.get(&n)?.event)))
                .map(|(n, event)| {
                    let read = &event["facts"]["fields"][name];
                    let selector = match read["selector"].as_str() {
                        Some(selector) => format!(", {selector}"),
                        None => String::new(),
                    };
                    format!("{} #{n}{selector}", text(event, "step"))
                })
                .collect();
            let from = match from.is_empty() {
                true => "not set".into(),
                false => format!("from {}", from.join(" and ")),
            };
            let value = cut(&value.to_string(), 80);
            let _ = writeln!(out, "  {}", fit(&format!("{name}: {value}  {from}")));
        }
    }

    /// Shows steps that are in the same step, or in none.
    fn tree(&self, steps: &[u64], depth: usize, visible: Option<&BTreeSet<u64>>, out: &mut String) {
        let is_visible = |n: &&u64| visible.is_none_or(|visible| visible.contains(n));
        for n in steps.iter().filter(is_visible) {
            let step = &self.steps[n];
            let indent = "  ".repeat(depth);
            let _ = writeln!(out, "{indent}{}", fit(&describe(*n, step)));
            let mut iterations: Vec<(&str, Vec<u64>)> = Vec::new();
            for child in step.children.iter().filter(is_visible) {
                let position = text(&self.steps[child].event, "position");
                match iterations.last_mut() {
                    Some((last, children)) if *last == position => children.push(*child),
                    _ => iterations.push((position, vec![*child])),
                }
            }
            if !is_loop(step) {
                self.tree(&step.children, depth + 1, visible, out);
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
                self.tree(children, depth + 2, visible, out);
            }
            skipped(&mut left_out, &indent, out);
        }
    }

    fn one_event(&self, n: u64, json: bool) -> Result<String, String> {
        let events: Vec<_> = self.events.iter().filter(|e| e["n"] == n).collect();
        let Some(last) = events.last() else {
            return Err(format!("there is no event {n}"));
        };
        let mut out = String::new();
        if json {
            for event in &events {
                let _ = writeln!(out, "{event}");
            }
            return Ok(out);
        }
        // The start says nothing that the end does not.
        for event in &events {
            if event["event"] != "start" || events.len() == 1 {
                let event = format!("{event:#}");
                let lines: Vec<_> = event.lines().map(clean).collect();
                let _ = writeln!(out, "{}", lines.join("\n"));
            }
        }
        for name in last["files"]
            .as_object()
            .into_iter()
            .flat_map(|f| f.values())
        {
            let path = self.folder.join(name.as_str().unwrap_or_default());
            let _ = writeln!(out, "{}", clean(&path.display().to_string()));
        }
        Ok(out)
    }
}

fn skipped(left_out: &mut usize, indent: &str, out: &mut String) {
    if *left_out > 0 {
        let _ = writeln!(out, "{indent}  ... {left_out} more");
        *left_out = 0;
    }
}

fn is_loop(step: &Step) -> bool {
    matches!(text(&step.event, "do"), "each" | "paginate")
}

/// Whether a step at `position` is in the iteration `at`, which can leave out the loops around.
fn is_at(position: &str, at: &str) -> bool {
    let position: Vec<_> = position.split('.').collect();
    let at: Vec<_> = at.split('.').collect();
    position.windows(at.len()).any(|part| part == at)
}

/// A step in one line.
fn describe(n: u64, step: &Step) -> String {
    let event = &step.event;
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

fn time(ms: f64) -> String {
    match ms {
        ..10.0 => format!("{ms:.1} ms"),
        ..10_000.0 => format!("{ms:.0} ms"),
        _ => format!("{:.1} s", ms / 1000.0),
    }
}

/// A text from a trace as one line that is not too long.
fn fit(line: &str) -> String {
    cut(&clean(line), LINE)
}

fn cut(text: &str, length: usize) -> String {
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

fn text<'j>(json: &'j Value, key: &str) -> &'j str {
    json[key].as_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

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

    #[test]
    fn trc_4_steps_are_described_in_one_line() {
        let step = |event: Value| Step {
            event,
            ..Default::default()
        };
        let read = step(json!({
            "step": "read", "do": "extract", "ms": 1.25, "outcome": "ok",
            "facts": { "fields": { "a": { "selector": "h1", "matched": 1, "value": "x\u{1b}[31m\n" } } },
        }));
        assert_eq!(
            fit(&describe(4, &read)),
            "read (extract) #4  1.2 ms  a=\"x\\u001b[31m\\n\""
        );
        let open = step(
            json!({ "step": "open", "do": "goto", "ms": 12345, "outcome": "absorbed",
            "attempts": 2, "error": { "message": "no \u{1b}[31m\u{9b}answer", "step": "open" } }),
        );
        assert_eq!(
            fit(&describe(1, &open)),
            "open (goto) #1  12.3 s, 2 attempts  ABSORBED: no  [31m answer"
        );
        let start = step(json!({ "step": "a", "do": "each" }));
        assert_eq!(describe(2, &start), "a (each) #2  did not end");
    }
}
