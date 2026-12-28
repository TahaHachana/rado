//! The bots of a flow (EDT-20): which there are, new ones, and rows to try them with.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rado_bot::{Bot, Checked, Reference, Text};
use rado_run::history::{History, fit, runs};
use rado_run::{Again, FlowHistory, INPUTS, SessionOptions};
use serde_json::{Map, Value, json};

use crate::state::Failure;

/// How many files are looked at. A flow can be in a folder that is full of other things.
const FILES: usize = 1000;
/// How large the file of a bot may be to be offered.
const SIZE: u64 = 1 << 20;
/// How much of a file is read to see what it is.
const HEAD: u64 = 1 << 10;
/// How much of a value is shown beside its field.
const SAMPLE: usize = 40;
/// How many rows can be chosen from.
const ROWS: usize = 100;
/// How many times rows that were worked out are kept. Each tab shows one at a time.
const MADE: usize = 8;

/// Values for the inputs of a bot, from a row that came to its stage.
#[derive(Debug, Clone)]
pub struct Given {
    /// What people know it by.
    pub text: String,
    /// The number of the row, from 0. A first stage has none.
    pub row: Option<u64>,
    pub inputs: Map<String, Value>,
}

/// The bots in the folder of a flow and those right below, by their paths.
pub fn list(folder: &Path) -> Value {
    let found = files_in(folder).into_iter().filter_map(|(path, file)| {
        let source = path.ends_with(".json").then(|| read(&file))??;
        let bot = Bot::parse(&source).ok()?.to_json();
        Some(json!({
            "bot": path,
            "fields": bot["output"],
            "inputs": bot["inputs"],
        }))
    });
    found.collect()
}

/// The files that an input can have, from the same folders: all but those of rado. They are named
/// so that they are found from where the editor runs.
pub fn files(folder: &Path) -> Value {
    let found = files_in(folder).into_iter().filter(|(_, file)| {
        // Bots, flows, stores and logins say what they are at their beginning.
        let mut head = Vec::new();
        let opened = std::fs::File::open(file);
        let is_read = opened.and_then(|open| open.take(HEAD).read_to_end(&mut head));
        let head = String::from_utf8_lossy(&head);
        let is_ours = head.trim_start().starts_with('{')
            && (head.contains("\"rado\"")
                || read(file).is_some_and(|text| rado_run::is_session(&text)));
        is_read.is_ok() && !is_ours
    });
    let found = found.map(|(_, file)| file.to_string_lossy().into_owned());
    found.collect()
}

fn read(file: &Path) -> Option<String> {
    let is_small = file.metadata().ok()?.len() <= SIZE;
    is_small.then(|| std::fs::read_to_string(file).ok())?
}

/// The files in a folder and in those right below, by their paths from it.
fn files_in(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    let mut left = FILES;
    let mut below = Vec::new();
    look_in(folder, "", &mut left, &mut found, &mut below);
    for (path, name) in below {
        let before = format!("{name}/");
        look_in(&path, &before, &mut left, &mut found, &mut Vec::new());
    }
    found.sort();
    found
}

fn look_in(
    folder: &Path,
    before: &str,
    left: &mut usize,
    found: &mut Vec<(String, PathBuf)>,
    below: &mut Vec<(PathBuf, String)>,
) {
    // The folder of `flow.json` has an empty path.
    let there = match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    };
    for entry in std::fs::read_dir(there).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // A link could lead out of the folder (FLW-4).
        let Ok(about) = entry.metadata() else {
            continue;
        };
        if name.starts_with('.') || *left == 0 {
            continue;
        }
        *left -= 1;
        let path = folder.join(&name);
        if about.is_dir() {
            below.push((path, name));
        } else if about.is_file() {
            found.push((format!("{before}{name}"), path));
        }
    }
}

/// Writes a new bot into `folder`, which opens `url`, or the address in the field `from` of each
/// row. Returns what the stage has for it.
pub fn create(folder: &Path, name: &str, url: &str, from: &str) -> Result<Value, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a bot needs a name".into());
    }
    let (url, inputs, with) = if from.is_empty() {
        (address(url)?, json!({}), json!({}))
    } else {
        let input = json!({ "url": { "type": "url", "required": true } });
        let with = json!({ "url": format!("${{row.{from}}}") });
        ("${input.url}".to_owned(), input, with)
    };
    let bot = start(name, &url, &inputs)?;
    let words = name.to_lowercase();
    let words = words.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let stem = match words.is_empty() {
        true => "bot".to_owned(),
        false => words.join("-"),
    };
    for n in 1..100 {
        let file = match n {
            1 => format!("{stem}.json"),
            _ => format!("{stem}-{n}.json"),
        };
        let path = folder.join(&file);
        let written = std::fs::File::create_new(&path)
            .and_then(|mut new| new.write_all(bot.to_text().as_bytes()));
        match written {
            Ok(()) => return Ok(json!({ "bot": file, "with": with })),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("cannot write {}: {e}", path.display())),
        }
    }
    Err(format!(
        "there are many bots called {stem} already; choose another name"
    ))
}

/// The address of a page, as people type it.
pub fn address(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("a bot needs the address of a page".into());
    }
    let url = with_scheme(url);
    url::Url::parse(&url).map_err(|_| format!("{url:?} is not the address of a page"))?;
    Ok(url)
}

/// An address as people type it, with `http` for this computer and `https` for others where it has no
/// scheme (EDT-1).
pub fn with_scheme(typed: &str) -> String {
    let typed = typed.trim();
    let is_scheme = |text: &str| {
        text.chars()
            .all(|c| c.is_alphanumeric() || "+-.".contains(c))
    };
    if typed
        .split_once("://")
        .is_some_and(|(first, _)| is_scheme(first))
    {
        return typed.to_owned();
    }
    let local = format!("http://{typed}");
    let is_here = url::Url::parse(&local).is_ok_and(|url| match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    });
    match is_here {
        true => local,
        false => format!("https://{typed}"),
    }
}

/// A bot that only opens a page.
pub fn start(name: &str, url: &str, inputs: &Value) -> Result<Bot, String> {
    let bot = json!({
        "rado": rado_bot::FORMAT_VERSION,
        "name": name,
        "inputs": inputs,
        "steps": [{ "id": "open", "do": "goto", "url": url }],
    });
    Bot::parse(&bot.to_string()).map_err(|problems| {
        let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
        problems.join("; ")
    })
}

/// The last run of the flow in `file`, if it is kept.
fn last_run(runs_in: &Path, file: &Path) -> Option<PathBuf> {
    let whole = file.canonicalize().unwrap_or_else(|_| file.to_owned());
    let mut all = runs(runs_in).into_iter();
    let last = all.find(|(folder, summary)| {
        FlowHistory::is_in(folder)
            && summary["flow"].is_null()
            && summary["file"] == *whole.to_string_lossy()
    });
    last.map(|(folder, _)| folder)
}

/// The rows after stages that were worked out last, each with a number, so that it can be asked
/// where their values came from.
#[derive(Debug, Clone, Default)]
pub struct MadeLast(Arc<Mutex<MadeRows>>);

#[derive(Debug, Default)]
struct MadeRows {
    count: u64,
    last: VecDeque<(u64, Value, Arc<Again>)>,
}

impl MadeLast {
    /// Keeps some. The same rows have the same number, or tabs would show them anew.
    fn keep(&self, found: &Value, again: Again) -> u64 {
        let mut made = self.0.lock().unwrap();
        let known = made.last.iter().position(|(_, known, _)| known == found);
        let number = match known.and_then(|at| made.last.remove(at)) {
            Some((number, ..)) => number,
            None => {
                made.count += 1;
                made.count
            }
        };
        made.last
            .push_back((number, found.clone(), Arc::new(again)));
        if made.last.len() > MADE {
            made.last.pop_front();
        }
        number
    }

    pub fn get(&self, number: u64) -> Result<Arc<Again>, Failure> {
        let made = self.0.lock().unwrap();
        let found = made.last.iter().find(|(known, ..)| *known == number);
        let found = found.map(|(.., again)| again.clone());
        found.ok_or_else(|| Failure::Other("select the stage again to see where it is from".into()))
    }
}

/// The rows after a stage of `flow`, which is in `file`, with what the stage did to them (EDT-23),
/// or why there are none. They are those of the last run, or made from them if the flow was changed
/// since. `given` are the inputs for the next run.
pub async fn after(
    runs_in: &Path,
    file: &Path,
    flow: Option<&Checked>,
    given: &Map<String, Value>,
    stage: &str,
    browser: &SessionOptions,
    made: &MadeLast,
) -> Value {
    let Some((folder, flow)) = last_run(runs_in, file).zip(flow) else {
        return json!({ "message": "The flow has not run yet." });
    };
    let run = folder.file_name().unwrap_or_default().to_string_lossy();
    let again = Again::new(folder.clone(), flow, given, stage, browser).await;
    let found = again.and_then(|again| Ok((again.compared()?, again)));
    match found {
        Ok((mut found, again)) => {
            found["run"] = run.into();
            if again.is_made() {
                found["made"] = made.keep(&found, again).into();
            }
            found
        }
        Err(message) => {
            json!({ "message": format!("The last run of the flow has nothing here: {message}.") })
        }
    }
}

/// Where a value in the run of a flow came from: in a row after `stage`, or without one, in a row
/// that came to the end. `open` opens the run of a bot.
pub fn origins(
    run: &FlowHistory,
    stage: Option<&str>,
    row: u64,
    field: &str,
    open: impl Fn(&str, u64, &str) -> Result<Value, Failure>,
) -> Result<Value, Failure> {
    let origins = run.origins(stage, row, field)?;
    let origins = origins.into_iter().map(|origin| {
        let mut steps = Vec::new();
        for read in &origin.reads {
            let found = open(&read.run, read.out, &read.field)?;
            for step in found.as_array().into_iter().flatten() {
                steps.push(json!({
                    "stage": read.stage,
                    "row": read.row,
                    "bot": read.bot,
                    "step": step["step"],
                }));
            }
        }
        Ok(json!({ "text": fit(&origin.text), "steps": steps }))
    });
    origins.collect()
}

/// A value of each field after each stage of the flow in `file`, from its last run (EDT-21): the
/// first that is there, in one line.
pub fn samples(runs_in: &Path, file: &Path) -> Value {
    let last = last_run(runs_in, file);
    let rows = last.and_then(|folder| FlowHistory::read_stages(folder).ok()?.passed().ok());
    let mut samples = Map::new();
    for (stage, row) in rows.unwrap_or_default() {
        let seen = samples.entry(stage).or_insert_with(|| json!({}));
        for (name, value) in row.as_object().into_iter().flatten() {
            if value.is_null() || !seen[name].is_null() {
                continue;
            }
            let text = match value {
                Value::String(text) => fit(text),
                // As people write it.
                Value::Number(number) => number.to_string().trim_end_matches(".0").to_owned(),
                value => fit(&value.to_string()),
            };
            seen[name] = text.chars().take(SAMPLE).collect::<String>().into();
        }
    }
    samples.into()
}

/// Puts what the bot got in the run in `folder` among the others, and returns its place. That run
/// may be of a flow that is not over, or of a row far down.
pub fn take(given: &mut Vec<Given>, folder: &Path) -> Result<usize, String> {
    let gone = || "that run is not kept any more".to_owned();
    let summary = std::fs::read_to_string(folder.join("summary.json")).map_err(|_| gone())?;
    let summary = serde_json::from_str(&summary).map_err(|_| gone())?;
    let taken = Given::of(folder, &summary).ok_or_else(gone)?;
    let known = given.iter().position(|given| given.row == taken.row);
    match known {
        Some(at) => given[at] = taken,
        None => given.push(taken),
    }
    Ok(known.unwrap_or(given.len() - 1))
}

/// What the bot of a stage got in the last run of the flow, for each row. If it did not run then,
/// this is worked out from the rows that came to it, or without any, from what is always the same.
/// Runs are in `runs_in`.
pub fn given(runs_in: &Path, file: &Path, flow: &Value, id: &str) -> Vec<Given> {
    let Some((stage, before)) = find(&flow["stages"], id) else {
        return Vec::new();
    };
    let whole = |file: &Path| file.canonicalize().unwrap_or_else(|_| file.to_owned());
    let is_of = |summary: &Value, file: &Path| summary["file"] == *whole(file).to_string_lossy();
    let all = runs(runs_in);
    let last = all.iter().find(|(folder, summary)| {
        FlowHistory::is_in(folder) && summary["flow"].is_null() && is_of(summary, file)
    });
    let bot_of = |stage: &Value| {
        let path = stage["bot"].as_str()?;
        Some(file.parent()?.join(path))
    };

    if let Some((_, last)) = last {
        let bot = bot_of(stage);
        let is_here = |summary: &&Value| {
            summary["flow"] == last["run"]
                && summary["stage"] == id
                // The stage may have had another bot then.
                && bot.as_deref().is_some_and(|bot| is_of(summary, bot))
        };
        let mut here: Vec<_> = all.iter().filter(|(_, run)| is_here(&run)).collect();
        // The newest is first, and counts if a row was tried again.
        here.sort_by_key(|(_, run)| run["row"].as_u64());
        here.dedup_by_key(|(_, run)| run["row"].as_u64());
        let given = here.into_iter().take(ROWS);
        let given = given.filter_map(|(folder, run)| Given::of(folder, run));
        let given: Vec<_> = given.collect();
        if !given.is_empty() {
            return given;
        }
    }

    let rows = before.and_then(|before| {
        let id = before["id"].as_str()?;
        let of_flow = last.and_then(|(folder, _)| FlowHistory::read(folder.clone()).ok());
        let rows = of_flow.and_then(|history| history.rows_after(id).ok());
        if let Some(rows) = rows.filter(|rows| !rows.is_empty()) {
            return Some(rows);
        }
        // The rows of a first bot are known from its own runs too.
        let is_first = find(&flow["stages"], id)?.1.is_none();
        let bot = bot_of(before).filter(|_| is_first)?;
        let run = all.iter().find(|(_, summary)| is_of(summary, &bot))?;
        let rows = History::read(run.0.clone()).ok()?.rows(1);
        Some(rows.iter().map(|row| renamed(row, before)).collect())
    });
    let with = stage["with"].as_object().cloned().unwrap_or_default();
    let resolve = |number: Option<u64>, row: &Value| {
        let values = with.iter().filter_map(|(name, value)| {
            Some((
                name.clone(),
                resolved(value, row, flow).filter(|v| !v.is_null())?,
            ))
        });
        Given::new(number, values.collect())
    };
    let rows = rows.unwrap_or_default();
    if rows.is_empty() {
        return vec![resolve(None, &Value::Null)];
    }
    let rows = (0..).zip(rows.iter().take(ROWS));
    rows.map(|(number, row)| resolve(Some(number), row))
        .collect()
}

impl Given {
    /// What a run of the bot got. A secret is not in it.
    fn of(folder: &Path, summary: &Value) -> Option<Self> {
        let inputs = std::fs::read_to_string(folder.join(INPUTS)).ok()?;
        let inputs = serde_json::from_str(&inputs).ok()?;
        Some(Self::new(summary["row"].as_u64(), inputs))
    }

    fn new(row: Option<u64>, inputs: Map<String, Value>) -> Self {
        let text = inputs.values().map(|value| match value {
            Value::String(text) => text.clone(),
            value => value.to_string(),
        });
        let text = fit(&text.collect::<Vec<_>>().join(", "));
        Self { text, row, inputs }
    }
}

/// The stage with this id, and the one before it.
fn find<'f>(stages: &'f Value, id: &str) -> Option<(&'f Value, Option<&'f Value>)> {
    let stages = stages.as_array()?;
    for (i, stage) in stages.iter().enumerate() {
        if stage["id"] == id {
            return Some((stage, i.checked_sub(1).map(|i| &stages[i])));
        }
        let sources = stage["sources"].as_array().into_iter().flatten();
        let inner = sources.chain([&stage["stages"]]);
        if let Some(found) = inner.into_iter().find_map(|stages| find(stages, id)) {
            return Some(found);
        }
    }
    None
}

/// A row of a bot as its stage gives it on.
fn renamed(row: &Value, stage: &Value) -> Value {
    match stage["fields"].as_object() {
        Some(fields) => fields
            .iter()
            .map(|(name, there)| {
                let there = there.as_str().unwrap_or_default();
                (name.clone(), row[there].clone())
            })
            .collect::<Map<_, _>>()
            .into(),
        None => row.clone(),
    }
}

/// A value with what its references stand for. `None` if one is not known.
fn resolved(value: &Value, row: &Value, flow: &Value) -> Option<Value> {
    let of = |reference: &Reference| match reference {
        Reference::Row(name) => row.get(name).cloned(),
        Reference::Input(name) => flow["inputs"][name].get("default").cloned(),
        _ => None,
    };
    match value {
        Value::String(text) => {
            let text = Text::parse(text).ok()?;
            if let Some(reference) = text.as_reference() {
                return of(reference);
            }
            let filled = text.fill(|reference| match of(reference) {
                Some(Value::String(text)) => Ok(text),
                Some(Value::Null) => Ok(String::new()),
                Some(value) => Ok(value.to_string()),
                None => Err(()),
            });
            filled.ok().map(Value::from)
        }
        Value::Array(items) => items.iter().map(|item| resolved(item, row, flow)).collect(),
        value => Some(value.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edt_1_this_computer_is_opened_without_https() {
        for (typed, whole) in [
            ("localhost:8000/a.html", "http://localhost:8000/a.html"),
            (" LOCALHOST ", "http://LOCALHOST"),
            ("127.0.0.1:80", "http://127.0.0.1:80"),
            ("[::1]:8000/", "http://[::1]:8000/"),
            ("https://localhost", "https://localhost"),
            ("example.com/a", "https://example.com/a"),
            ("localhost.example.com", "https://localhost.example.com"),
            (
                "example.com/?to=http://localhost",
                "https://example.com/?to=http://localhost",
            ),
            ("file:///etc/passwd", "file:///etc/passwd"),
        ] {
            assert_eq!(with_scheme(typed), whole);
            assert!(address(typed).is_ok(), "{typed}");
        }
        assert!(address(" ").is_err());
    }

    #[test]
    fn edt_24_what_a_run_got_is_taken_among_the_rows() {
        let folder = std::env::temp_dir().join(format!("rado-taken-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, value: Value| {
            std::fs::write(folder.join(name), value.to_string()).unwrap();
        };
        let given = |row: u64, text: &str| {
            let inputs = json!({ "url": text });
            Given::new(Some(row), inputs.as_object().unwrap().clone())
        };
        let mut all = vec![given(0, "a"), given(1, "old")];
        // A secret is masked in the summary, and must not be typed like that.
        let summary = |row: u64| json!({ "row": row, "inputs": { "url": "new", "key": "***" } });
        write("inputs.json", json!({ "url": "new" }));
        for (row, expected) in [(1, 1), (250, 2)] {
            write("summary.json", summary(row));
            assert_eq!(take(&mut all, &folder), Ok(expected));
            assert_eq!(all[expected].row, Some(row));
            assert_eq!(
                Value::from(all[expected].inputs.clone()),
                json!({ "url": "new" })
            );
        }
        assert_eq!(all.len(), 3);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(take(&mut all, &folder).is_err());
    }
}
