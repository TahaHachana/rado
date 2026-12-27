//! Finds what a valid bot does for nothing (VAL-4).

use serde_json::{Map, Value};

use crate::position;
use crate::reader::Problem;

/// A step that puts fields in the row which no later step outputs.
struct Lost {
    path: String,
    id: String,
    names: Vec<String>,
}

struct Advice {
    /// All of the bot, to find what reads the row.
    text: String,
    /// Whether scripts read the row, in which case any field may be used.
    scripts_read: bool,
    found: Vec<Problem>,
}

/// What is wrong with a valid bot in all likelihood. `source` is what it was read from.
pub(crate) fn warnings(bot: &Value, source: &str) -> Vec<Problem> {
    let mut advice = Advice {
        text: bot.to_string(),
        scripts_read: scripts_read(bot),
        found: Vec::new(),
    };
    if let Some(steps) = bot["steps"].as_array() {
        advice.steps(steps, "steps", false);
        advice.output(&bot["output"], steps);
    }
    let (positions, _) = position::scan(source);
    for problem in &mut advice.found {
        problem.position = positions.get(&problem.path).copied();
    }
    advice.found
}

impl Advice {
    /// Looks for fields of the output that no step fills. A bot that fills none is only begun.
    fn output(&mut self, output: &Value, steps: &[Value]) {
        let mut names = Vec::new();
        all_filled(steps, &mut names);
        if names.is_empty() {
            return;
        }
        for (name, field) in output.as_object().into_iter().flatten() {
            if !names.contains(name) && field.get("default").is_none() {
                let message = format!("no step fills {name:?}, so it is null in every row");
                let path = format!("output.{name}");
                self.found.push(problem(path, message));
            }
        }
    }

    /// Goes through steps that share a row. `is_output` says whether the row is output after them.
    fn steps(&mut self, steps: &[Value], path: &str, is_output: bool) {
        let mut lost: Vec<(usize, Lost)> = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            let Some(step) = step.as_object() else {
                continue;
            };
            let is_output = is_output || steps[i + 1..].iter().any(emits);
            let at = format!("{path}[{i}]");
            // An iteration has a row of its own, which ends with it. The items of `into` are
            // kept without being output.
            let inner = match step["do"].as_str() {
                Some("each" | "while" | "each_option") => step.contains_key("into"),
                Some("paginate") => false,
                _ => is_output,
            };
            for (key, list) in lists(step) {
                self.steps(list, &format!("{at}.{key}"), inner);
            }
            if step.contains_key("parallel") {
                self.parallel(step, &at);
            }
            let mut names = filled(step);
            names.retain(|name| !self.reads(name));
            if !is_output && !names.is_empty() {
                let id = step["id"].as_str().unwrap_or_default().to_owned();
                let path = at;
                lost.push((i, Lost { path, id, names }));
            }
        }
        // What was put in the row too late is for the step that output it to mend.
        let emit = steps.iter().rposition(|step| step["do"] == "emit");
        let (late, never): (Vec<_>, Vec<_>) = lost
            .into_iter()
            .partition(|(i, _)| emit.is_some_and(|emit| emit < *i));
        if let (Some(emit), Some((_, last))) = (emit, late.last()) {
            let names: Vec<_> = late.iter().flat_map(|(_, lost)| &lost.names).collect();
            let message = format!(
                "the row is output before {} in it; move this step after {:?}",
                are_put(&names),
                last.id
            );
            self.found.push(problem(format!("{path}[{emit}]"), message));
        }
        for (_, lost) in never {
            let names: Vec<_> = lost.names.iter().collect();
            let message = format!(
                "{} in the row, but no \"emit\" outputs the row after that",
                are_put(&names)
            );
            self.found.push(problem(lost.path, message));
        }
    }

    /// Looks at a loop that runs for several elements at the same time.
    fn parallel(&mut self, each: &Map<String, Value>, path: &str) {
        let steps = &each["steps"];
        let mut set = Vec::new();
        let visits = visits(steps, &format!("{path}.steps"), &mut set);
        if !visits {
            let message = "\"parallel\" does nothing here, since no step visits a page";
            self.found.push(problem(path.to_owned(), message.into()));
        }
        let own = steps.to_string();
        for (path, name) in set {
            let reference = format!("${{var.{name}}}");
            let count = |text: &str| text.matches(&reference).count();
            if count(&self.text) > count(&own) {
                let message = format!(
                    "the variable {name:?} keeps this value only until the element is done, since \
                     the loop has \"parallel\"; steps after the loop read the one from before it"
                );
                self.found.push(problem(path, message));
            }
        }
    }

    fn reads(&self, name: &str) -> bool {
        self.scripts_read || self.text.contains(&format!("${{row.{name}}}"))
    }
}

fn problem(path: String, message: String) -> Problem {
    Problem {
        path,
        message,
        suggestion: None,
        position: None,
    }
}

fn are_put(names: &[&String]) -> String {
    let quoted: Vec<_> = names.iter().map(|name| format!("{name:?}")).collect();
    match &quoted[..] {
        [one] => format!("{one} is put"),
        [all @ .., last] => format!("{} and {last} are put", all.join(", ")),
        [] => String::new(),
    }
}

/// The lists of steps in a step, with their paths.
fn lists(step: &Map<String, Value>) -> Vec<(String, &[Value])> {
    let mut lists = Vec::new();
    for key in ["steps", "else"] {
        if let Some(steps) = step.get(key).and_then(Value::as_array) {
            lists.push((key.to_owned(), &steps[..]));
        }
    }
    let any = step.get("any").and_then(Value::as_array);
    for (i, steps) in any.into_iter().flatten().enumerate() {
        if let Some(steps) = steps.as_array() {
            lists.push((format!("any[{i}]"), &steps[..]));
        }
    }
    lists
}

/// Whether one of the steps is a `visit`. Adds the variables they set, each with the step's path.
fn visits(steps: &Value, path: &str, set: &mut Vec<(String, String)>) -> bool {
    let mut found = false;
    for (i, step) in steps.as_array().into_iter().flatten().enumerate() {
        let Some(step) = step.as_object() else {
            continue;
        };
        let at = format!("{path}[{i}]");
        let vars = step.get("vars").and_then(Value::as_object);
        let to = step.get("to").and_then(Value::as_str);
        let to = to.and_then(|to| to.strip_prefix("var."));
        let names = vars.into_iter().flat_map(Map::keys).cloned();
        set.extend(names.chain(to.map(str::to_owned)).map(|n| (at.clone(), n)));
        found |= step["do"] == "visit";
        for (key, list) in lists(step) {
            found |= visits(&list.into(), &format!("{at}.{key}"), set);
        }
    }
    found
}

/// Whether a step or one in it outputs a row.
fn emits(step: &Value) -> bool {
    let Some(step) = step.as_object() else {
        return false;
    };
    step["do"] == "emit" || lists(step).iter().any(|(_, list)| list.iter().any(emits))
}

/// The fields that steps and those in them put in a row, whichever it is.
fn all_filled(steps: &[Value], names: &mut Vec<String>) {
    for step in steps.iter().filter_map(Value::as_object) {
        names.extend(filled(step));
        for (_, list) in lists(step) {
            all_filled(list, names);
        }
    }
}

/// The fields that a step puts in the row itself.
fn filled(step: &Map<String, Value>) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(fields) = step.get("fields").and_then(Value::as_object) {
        names.extend(fields.keys().cloned());
    }
    let to = step.get("to").and_then(Value::as_str);
    names.extend(to.and_then(|to| to.strip_prefix("row.")).map(str::to_owned));
    let into = step.get("into").and_then(Value::as_str);
    names.extend(into.map(str::to_owned));
    names
}

/// Whether the code of a step or condition mentions the row.
fn scripts_read(json: &Value) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let reads = |code: &str| code.split(|c| !is_word(c)).any(|word| word == "row");
    match json {
        Value::Object(object) => object.iter().any(|(key, value)| match value {
            Value::String(code) => (key == "code" || key == "js") && reads(code),
            _ => scripts_read(value),
        }),
        Value::Array(list) => list.iter().any(scripts_read),
        _ => false,
    }
}
