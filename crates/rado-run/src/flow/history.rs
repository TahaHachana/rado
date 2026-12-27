//! Shows what happened in the run of a flow, from its trace (FLW-18).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Map, Value, json};

use crate::history::{
    FAILED, Filter, History, clean, cut, fit, head, lines_of, rows_of, summary, text, time,
};
use crate::trace::{PASSED, PASSED_ROWS};

/// How many rows of a group are followed back.
const MEMBERS: usize = 3;

/// What happened in one run of a flow.
pub struct FlowHistory {
    folder: PathBuf,
    summary: Value,
    events: Vec<Value>,
    /// All stages as the flow has them, those in other stages too.
    stages: Vec<Value>,
    /// The stage whose rows come to a stage, by its id. A first one has none.
    before: HashMap<String, String>,
    /// The runs of bots that were read so far; `None` for those that are not kept.
    runs: RefCell<HashMap<String, Option<Rc<History>>>>,
    /// The rows after the stages, if they are not those of the trace.
    passed: Option<Vec<Value>>,
}

/// Where a value came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Origin {
    /// For people, with the stages on the way.
    pub text: String,
    /// The rows of bots that had it.
    pub reads: Vec<ReadBy>,
}

/// A field in a row that a bot gave.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadBy {
    /// The stage that ran the bot, and the row that it was for, from 0. The first stage has none.
    pub stage: String,
    pub row: Option<u64>,
    /// The bot's file, as the flow names it.
    pub bot: String,
    /// The run of the bot, and the number of the row in it, from 1.
    pub run: String,
    pub out: u64,
    pub field: String,
}

impl From<String> for Origin {
    fn from(text: String) -> Self {
        Self {
            text,
            reads: Vec::new(),
        }
    }
}

/// The stages of a flow, those in other stages too.
#[derive(Debug, Clone, Default)]
pub(super) struct Stages {
    pub all: Vec<Value>,
    /// The stage whose rows come to a stage, by its id. A first one has none.
    pub before: HashMap<String, String>,
}

impl Stages {
    pub fn of(flow: &Value) -> Self {
        let mut stages = Self::default();
        flatten(&flow["stages"], &mut stages.all, &mut stages.before);
        stages
    }

    pub fn get(&self, id: &str) -> Option<&Value> {
        self.all.iter().find(|stage| stage["id"] == id)
    }
}

/// Which item of a list to follow back, and which field in it.
#[derive(Clone, Copy)]
struct Item<'i> {
    number: usize,
    field: Option<&'i str>,
}

impl FlowHistory {
    /// Whether the run in `folder` is one of a flow.
    pub fn is_in(folder: &Path) -> bool {
        folder.join("flow.json").is_file()
    }

    /// Reads the trace in the folder of a run. One that did not end can be read too.
    pub fn read(folder: PathBuf) -> Result<Self, String> {
        let events = lines_of(&folder.join("events.jsonl"))?;
        Ok(Self {
            events,
            ..Self::read_stages(folder)?
        })
    }

    /// The same without its events, which can be many. It knows the rows after the stages, but not
    /// what became of those at the end.
    pub fn read_stages(folder: PathBuf) -> Result<Self, String> {
        let flow = folder.join("flow.json");
        let failed = |e: &dyn std::fmt::Display| format!("cannot read {}: {e}", flow.display());
        let flow = std::fs::read_to_string(&flow).map_err(|e| failed(&e))?;
        let flow: Value = serde_json::from_str(&flow).map_err(|e| failed(&e))?;
        let Stages {
            all: stages,
            before,
        } = Stages::of(&flow);
        Ok(Self {
            summary: summary(&folder).unwrap_or_default(),
            events: Vec::new(),
            folder,
            stages,
            before,
            runs: RefCell::default(),
            passed: None,
        })
    }

    /// The same run with other rows after the stages, and with `summary` for how it went.
    pub(super) fn with(self, stages: Stages, passed: Vec<Value>, summary: Value) -> Self {
        Self {
            stages: stages.all,
            before: stages.before,
            passed: Some(passed),
            summary,
            ..self
        }
    }

    /// The events that `filter` names, where a step is a stage.
    pub fn events(&self, filter: &Filter) -> Result<Vec<&Value>, String> {
        if let Some(row) = filter.row {
            self.row_event(row)?;
        }
        let is_chosen = |event: &&Value| {
            let error = &event["error"];
            let is_row = event["event"] == "row";
            let (stage, position) = place_of(event);
            filter
                .row
                .is_none_or(|row| is_row && event["row"].as_u64() == Some(row))
                && filter.step.as_deref().is_none_or(|id| id == stage)
                && filter.at.as_deref().is_none_or(|at| at == position)
                && (!filter.failed || error.is_object())
        };
        Ok(self.events.iter().filter(is_chosen).collect())
    }

    /// The stages with their rows, time and errors, or where a row came from.
    pub fn text(&self, filter: &Filter) -> Result<String, String> {
        let mut out = head(&self.summary);
        if let Some(row) = filter.row {
            self.row(row, &mut out)?;
            return Ok(out);
        }
        let end = json!({ "event": "error", "error": self.summary["error"] });
        let chosen = self.events(&Filter {
            step: None,
            ..filter.clone()
        })?;
        let has_all = filter.step.is_some() || filter.at.is_some() || filter.failed;
        let is_narrow = filter.at.is_some() || filter.failed;
        let mut is_empty = true;
        let ids = self.stages.iter().map(|stage| text(stage, "id"));
        for id in ids.chain(["output"]) {
            if filter.step.as_deref().is_some_and(|step| step != id) {
                continue;
            }
            let here = |event: &&&Value| place_of(event).0 == id;
            let is_end_here = end["error"].is_object()
                && place_of(&end).0 == id
                && filter.at.as_deref().is_none_or(|at| place_of(&end).1 == at);
            let mut errors: Vec<_> = chosen
                .iter()
                .filter(here)
                .filter(|event| event["event"] == "error")
                .map(|event| &event["error"])
                .collect();
            errors.extend(is_end_here.then_some(&end["error"]));
            let runs = chosen.iter().filter(here);
            let runs: Vec<_> = runs.filter(|event| event["event"] == "run").collect();
            let is_quiet = errors.is_empty() && runs.is_empty();
            if is_quiet && (is_narrow || id == "output") {
                continue;
            }
            is_empty = false;
            let _ = writeln!(out, "{}", fit(&self.stage_line(id)));
            if has_all {
                for run in runs {
                    let _ = writeln!(out, "  {}", fit(&run_line(run)));
                }
            }
            let shown = if has_all { errors.len() } else { FAILED };
            for error in errors.iter().take(shown) {
                error_lines(error, &mut out);
            }
            if errors.len() > shown {
                let _ = writeln!(out, "  ... {} more errors", errors.len() - shown);
            }
        }
        if is_empty {
            out.push_str("no stage is like that\n");
        }
        Ok(out)
    }

    /// How the run went. Without `ok` if it did not end.
    pub fn summary(&self) -> &Value {
        &self.summary
    }

    /// The rows from number `from`, counting from 1.
    pub fn rows(&self, from: usize) -> Vec<Value> {
        rows_of(&self.folder, from)
    }

    /// The first rows after a stage, if the run kept them.
    pub fn rows_after(&self, stage: &str) -> Result<Vec<Value>, String> {
        let rows = self.lines_after(stage)?.into_iter();
        Ok(rows.map(|mut line| line["row"].take()).collect())
    }

    /// The first rows after a stage with their ways.
    fn lines_after(&self, stage: &str) -> Result<Vec<Value>, String> {
        if self.stage(stage).is_none() {
            let ids: Vec<_> = self.stages.iter().map(|stage| text(stage, "id")).collect();
            return Err(format!(
                "there is no stage {stage:?}; there are {}",
                ids.join(", ")
            ));
        }
        let mut lines = self.lines()?;
        lines.retain(|line| line["stage"] == stage);
        Ok(lines)
    }

    /// The first rows after each stage with its id, if the run kept them.
    pub fn passed(&self) -> Result<Vec<(String, Value)>, String> {
        let rows = self.lines()?.into_iter();
        let rows = rows.map(|mut line| (text(&line, "stage").to_owned(), line["row"].take()));
        Ok(rows.collect())
    }

    pub(super) fn lines(&self) -> Result<Vec<Value>, String> {
        if let Some(lines) = &self.passed {
            return Ok(lines.clone());
        }
        let path = self.folder.join(PASSED);
        if !path.is_file() {
            return Err("this run kept no rows after its stages".into());
        }
        lines_of(&path)
    }

    /// The first rows after a stage, compared with those that came to it (EDT-23): `rows`, each
    /// with the row it is `from`, the fields that are `new` and what others `was`; and those that
    /// were `dropped`. All numbers are from 0. `came` is the stage before, if there is one, and
    /// `in` and `out` are how many rows there were in all.
    pub fn compared(&self, stage: &str) -> Result<Value, String> {
        let after = self.lines_after(stage)?;
        let kind = self.stage(stage).map_or("", |stage| text(stage, "do"));
        let before = self.before.get(stage);
        let came = match before {
            Some(before) => self.lines_after(before)?,
            None => Vec::new(),
        };
        let mut goes_on = vec![false; came.len()];
        let mut last = 0;
        let rows: Vec<_> = after
            .iter()
            .map(|line| {
                let row = &line["row"];
                let mut json = json!({ "row": row });
                let mark = line["way"].as_array().and_then(|way| way.last());
                // A group is compared with its first row.
                let mark = mark.and_then(|mark| match mark["from"][0].as_array() {
                    Some(first) => first.last(),
                    None => Some(mark),
                });
                let from = mark.and_then(|mark| mark["row"].as_u64());
                let Some(from) = from.filter(|_| before.is_some()) else {
                    return json;
                };
                json["from"] = from.into();
                last = last.max(from as usize);
                let Some(came) = came.get(from as usize) else {
                    return json;
                };
                goes_on[from as usize] = true;
                let (mut new, mut was) = (Vec::new(), Map::new());
                for (name, value) in row.as_object().into_iter().flatten() {
                    match came["row"].get(name) {
                        None => new.push(name.as_str()),
                        Some(old) if old != value => {
                            was.insert(name.clone(), old.clone());
                        }
                        Some(_) => {}
                    }
                }
                json["new"] = new.into();
                json["was"] = was.into();
                json
            })
            .collect();

        // What came later may still be on its way, or was not needed any more.
        let is_over = self.summary["ok"] == true && self.summary["interrupted"] != true;
        let is_limited = kind == "bot" && self.stages.iter().any(|stage| stage["do"] == "limit");
        let is_known =
            |number: usize| (is_over && !is_limited && after.len() < PASSED_ROWS) || number < last;
        let dropped = came.iter().enumerate().filter(|(number, _)| {
            // These keep all of them.
            !matches!(kind, "sort" | "group") && !goes_on[*number] && is_known(*number)
        });
        let dropped = dropped.map(|(number, line)| json!({ "number": number, "row": line["row"] }));
        let dropped: Vec<_> = dropped.collect();
        let counts = self.summary["stages"].as_array().into_iter().flatten();
        let count = counts.into_iter().find(|count| count["stage"] == stage);
        let count = |name: &str, kept: usize| match count.and_then(|count| count[name].as_u64()) {
            Some(count) => count,
            None => kept as u64,
        };
        Ok(json!({
            "in": count("in", came.len()),
            "out": count("out", after.len()),
            "came": before,
            "do": kind,
            "rows": rows,
            "dropped": dropped,
        }))
    }

    /// Where a field came from, in a row that came to the end, counting from 1. With a stage, in
    /// one of the first after that, counting from 0.
    pub fn origins(
        &self,
        stage: Option<&str>,
        row: u64,
        name: &str,
    ) -> Result<Vec<Origin>, String> {
        let line = match stage {
            None => self.row_event(row)?.clone(),
            Some(stage) => {
                let line = self.lines_after(stage)?.into_iter().nth(row as usize);
                line.ok_or("this run did not keep that row")?
            }
        };
        let way = line["way"].as_array().map(Vec::as_slice);
        let origins = self.origin(name, way.unwrap_or_default(), None, &mut Vec::new());
        Ok(origins.unwrap_or_default())
    }

    /// A stage in one line.
    fn stage_line(&self, id: &str) -> String {
        let Some(stage) = self.stage(id) else {
            return id.to_owned();
        };
        let mut line = format!("{id} ({}", text(stage, "do"));
        if stage["do"] == "bot" {
            let _ = write!(line, " {}", text(stage, "bot"));
        }
        line.push(')');
        let counts = self.summary["stages"].as_array().into_iter().flatten();
        let Some(count) = counts.into_iter().find(|count| count["stage"] == id) else {
            return line;
        };
        match count["in"].as_u64() {
            Some(came) => {
                let _ = write!(line, "  {came} -> {}", count["out"]);
            }
            None => {
                let _ = write!(line, "  -> {}", count["out"]);
            }
        }
        if count["dropped"].as_u64() > Some(0) {
            let _ = write!(line, ", {} dropped after errors", count["dropped"]);
        }
        if stage["do"] == "bot" {
            let runs = self.events.iter().filter(|event| event["event"] == "run");
            let runs = runs.filter(|event| event["stage"] == id).count();
            let s = if runs == 1 { "" } else { "s" };
            let _ = write!(line, ", {runs} run{s}");
        }
        let ms = count["ms"].as_f64().unwrap_or_default();
        let _ = write!(line, ", {}", time(ms));
        line
    }

    fn stage(&self, id: &str) -> Option<&Value> {
        self.stages.iter().find(|stage| stage["id"] == id)
    }

    fn row_event(&self, row: u64) -> Result<&Value, String> {
        let mut rows = self.events.iter().filter(|event| event["event"] == "row");
        let count = rows.clone().count();
        rows.find(|event| event["row"] == row)
            .ok_or_else(|| format!("there is no row {row}: the run gave {count}"))
    }

    /// Shows the way of a row, and for each field the stage, step and selector that filled it.
    fn row(&self, row: u64, out: &mut String) -> Result<(), String> {
        let way = self.row_event(row)?["way"].as_array();
        let way = way.map(Vec::as_slice).unwrap_or_default();
        let marks: Vec<_> = way.iter().map(mark_text).collect();
        let _ = writeln!(out, "\nrow {row}");
        let _ = writeln!(out, "  {}", fit(&format!("way: {}", marks.join(" > "))));
        let values = rows_of(&self.folder, row as usize).into_iter().next();
        let mut commands = Vec::new();
        for (name, value) in values.unwrap_or_default().as_object().into_iter().flatten() {
            let from = self.origin(name, way, None, &mut commands);
            let from = match from {
                Some(from) if !from.is_empty() => format!("from {}", texts(&from)),
                _ => "not set".to_owned(),
            };
            let value = cut(&value.to_string(), 80);
            let _ = writeln!(out, "  {}", fit(&format!("{name}: {value}  {from}")));
        }
        if !commands.is_empty() {
            out.push_str("the steps of the bots:\n");
            for command in commands {
                let _ = writeln!(out, "  {}", clean(&command));
            }
        }
        Ok(())
    }

    /// Where a field was filled on `way`; `None` if nowhere. Adds the commands that show more.
    fn origin(
        &self,
        name: &str,
        way: &[Value],
        item: Option<Item<'_>>,
        commands: &mut Vec<String>,
    ) -> Option<Vec<Origin>> {
        // What is known of a bot whose run is not kept, unless another stage has the field.
        let mut unsure = None;
        for (i, mark) in way.iter().enumerate().rev() {
            let (id, before) = (text(mark, "stage"), &way[..i]);
            let Some(stage) = self.stage(id) else {
                continue;
            };
            let place = mark_text(mark);
            match text(stage, "do") {
                "read" if !stage["fields"][name].is_null() => return Some(vec![place.into()]),
                "set" => {
                    let value = &stage["fields"][name];
                    if value.is_null() {
                        continue;
                    }
                    let mut refers = Vec::new();
                    references(value, &mut refers);
                    let mut from = Vec::new();
                    for name in refers {
                        for origin in self
                            .origin(name, before, None, commands)
                            .into_iter()
                            .flatten()
                        {
                            from.push(Origin {
                                text: format!("{id}, from {}", origin.text),
                                ..origin
                            });
                        }
                    }
                    if from.is_empty() {
                        from.push(place.into());
                    }
                    return Some(from);
                }
                "split" => {
                    let list = text(stage, "field");
                    let to = stage["to"].as_str();
                    let number = mark["item"].as_u64().unwrap_or_default() as usize;
                    let is_item = name == to.unwrap_or(list);
                    if !is_item && to.is_some() {
                        continue;
                    }
                    let field = (!is_item).then_some(name);
                    let item = Item { number, field };
                    let from = self.origin(list, before, Some(item), commands);
                    if from.is_some() {
                        return from;
                    }
                }
                "join" => {
                    let by = stage["by"].as_object();
                    let list = stage["by"].as_array().into_iter().flatten();
                    let mut keys = by.into_iter().flat_map(|by| by.values()).chain(list);
                    let (name, number) = match (stage["into"].as_str(), item) {
                        (Some(into), _) if into != name => continue,
                        (Some(_), Some(Item { number, field })) => match field {
                            Some(field) => (field, number),
                            None => return Some(vec![format!("a match of {place}").into()]),
                        },
                        (Some(_), None) => {
                            return Some(vec![format!("the matches of {place}").into()]);
                        }
                        (None, _) => (name, 0),
                    };
                    let theirs = match stage["fields"].as_object() {
                        Some(fields) => match fields.get(name).and_then(Value::as_str) {
                            Some(theirs) => theirs,
                            None => continue,
                        },
                        None => {
                            let fields = stage["fields"].as_array();
                            let is_listed =
                                fields.is_none_or(|list| list.iter().any(|f| f == name));
                            if !is_listed || fields.is_none() && keys.any(|key| key == name) {
                                continue;
                            }
                            name
                        }
                    };
                    let Some(way) = mark["with"][number].as_array() else {
                        unsure =
                            unsure.or(Some(vec![format!("{place}, which has no match").into()]));
                        continue;
                    };
                    if let Some(from) = self.origin(theirs, way, None, commands) {
                        return Some(from);
                    }
                }
                "store" if stage["to"] == name => return Some(vec![place.into()]),
                "group" => {
                    let members = mark["from"].as_array().map(Vec::as_slice);
                    let members = members.unwrap_or_default().iter();
                    // Their own ways end in this stage too.
                    let mut members =
                        members.filter_map(|way| Some(way.as_array()?.split_last()?.1));
                    let is_by = stage["by"].as_array().into_iter().flatten();
                    if is_by.into_iter().any(|by| by == name) {
                        return self.origin(name, members.next()?, None, commands);
                    }
                    let summary = &stage["fields"][name];
                    let of = summary.as_object().and_then(|of| of.values().next());
                    let mut from: Vec<Origin> = Vec::new();
                    if let Some(of) = of.and_then(Value::as_str) {
                        for way in members.take(MEMBERS) {
                            let origins = self.origin(of, way, None, commands);
                            for origin in origins.into_iter().flatten() {
                                if !from.iter().any(|known| known.text == origin.text) {
                                    from.push(origin);
                                }
                            }
                        }
                    }
                    let more = mark["rows"].as_u64() > Some(MEMBERS as u64) && !from.is_empty();
                    if more {
                        from.push("more".to_owned().into());
                    }
                    return (!summary.is_null()).then(|| match from.is_empty() {
                        true => vec![place.into()],
                        false => vec![Origin {
                            text: format!("{place}: {}", texts(&from)),
                            reads: from.into_iter().flat_map(|from| from.reads).collect(),
                        }],
                    });
                }
                "bot" => {
                    let (name, out) = match (stage["into"].as_str(), item) {
                        (Some(into), _) if into != name => continue,
                        (Some(_), Some(item)) => (item.field, Some(item.number as u64)),
                        (Some(_), None) => (None, None),
                        (None, _) => (Some(name), mark["out"].as_u64()),
                    };
                    // A list has the names as they are there.
                    let listed = stage["fields"].as_array();
                    if let (Some(list), Some(name)) = (listed, name)
                        && !list.iter().any(|field| field == name)
                    {
                        continue;
                    }
                    let theirs = match (stage["fields"].as_object(), name) {
                        (Some(fields), Some(name)) => match fields.get(name) {
                            Some(theirs) => theirs.as_str(),
                            None => continue,
                        },
                        (None, name) => name,
                        (_, None) => None,
                    };
                    let is_all = stage["fields"].is_null() && name.is_some();
                    let run = text(mark, "run");
                    let Some(kept) = self.run(run) else {
                        let how = match run {
                            "" => format!("{place}, which had no run"),
                            run => format!("{place}, whose run {run} is not kept"),
                        };
                        if is_all {
                            unsure = unsure.or(Some(vec![how.into()]));
                            continue;
                        }
                        return Some(vec![how.into()]);
                    };
                    let mut command = format!("rado trace {run}");
                    let mut from = place;
                    let mut reads = Vec::new();
                    if let Some(out) = out {
                        let row = out + 1;
                        let _ = write!(command, " --row {row}");
                        if let Some(theirs) = theirs {
                            if is_all && !kept.has_field(row, theirs) {
                                continue;
                            }
                            let _ = write!(from, ": {}", kept.source(row, theirs));
                            reads.push(ReadBy {
                                stage: id.to_owned(),
                                row: mark["row"].as_u64(),
                                bot: text(stage, "bot").to_owned(),
                                run: run.to_owned(),
                                out: row,
                                field: theirs.to_owned(),
                            });
                        }
                    } else if kept.summary()["ok"] != true {
                        if is_all && !kept.declares(name.unwrap_or_default()) {
                            continue;
                        }
                        from.push_str(", whose run failed");
                    }
                    if !commands.contains(&command) {
                        commands.push(command);
                    }
                    return Some(vec![Origin { text: from, reads }]);
                }
                _ => {}
            }
        }
        unsure
    }

    /// The run of a bot, if it is kept.
    fn run(&self, id: &str) -> Option<Rc<History>> {
        if id.is_empty() {
            return None;
        }
        let mut runs = self.runs.borrow_mut();
        let run = runs.entry(id.to_owned()).or_insert_with(|| {
            let folder = self.folder.parent()?.join(id);
            History::read(folder).ok().map(Rc::new)
        });
        run.clone()
    }
}

fn texts(origins: &[Origin]) -> String {
    let texts: Vec<_> = origins.iter().map(|origin| &*origin.text).collect();
    texts.join(" and ")
}

/// Collects stages, with those that are in others, and the one before each.
fn flatten(stages: &Value, all: &mut Vec<Value>, before: &mut HashMap<String, String>) {
    let mut last = None;
    for stage in stages.as_array().into_iter().flatten() {
        for source in stage["sources"].as_array().into_iter().flatten() {
            flatten(source, all, before);
        }
        flatten(&stage["stages"], all, before);
        let id = text(stage, "id").to_owned();
        if let Some(last) = last.replace(id.clone()) {
            before.insert(id, last);
        }
        all.push(stage.clone());
    }
}

/// The names of the row's fields that are used in a value.
fn references<'v>(value: &'v Value, names: &mut Vec<&'v str>) {
    const START: &str = "${row.";
    match value {
        Value::String(text) => {
            for (at, _) in text.match_indices(START) {
                let rest = &text[at + START.len()..];
                // With two signs it is no reference.
                if !text[..at].ends_with('$')
                    && let Some(end) = rest.find('}')
                    && !names.contains(&&rest[..end])
                {
                    names.push(&rest[..end]);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| references(item, names)),
        Value::Object(fields) => fields.values().for_each(|field| references(field, names)),
        _ => {}
    }
}

/// The stage and the position that an event is about.
fn place_of(event: &Value) -> (&str, String) {
    let error = &event["error"];
    match event["event"].as_str() {
        Some("run") => {
            let row = event["row"].as_u64();
            let row = row.map_or(String::new(), |row| format!("row {row}"));
            (text(event, "stage"), row)
        }
        _ => (text(error, "step"), text(error, "position").to_owned()),
    }
}

/// A stage on the way of a row.
fn mark_text(mark: &Value) -> String {
    let mut place = text(mark, "stage").to_owned();
    if let Some(row) = mark["row"].as_u64() {
        let _ = write!(place, " row {row}");
    }
    if let Some(item) = mark["item"].as_u64() {
        let _ = write!(place, " item {item}");
    }
    if let Some(rows) = mark["rows"].as_u64() {
        let s = if rows == 1 { "" } else { "s" };
        let _ = write!(place, " of {rows} row{s}");
    }
    place
}

fn run_line(event: &Value) -> String {
    let (_, position) = place_of(event);
    let place = match position.as_str() {
        "" => String::new(),
        position => format!("{position}: "),
    };
    let how = if event["error"].is_object() {
        "failed"
    } else {
        "ok"
    };
    let rows = event["rows"].as_u64().unwrap_or_default();
    let s = if rows == 1 { "" } else { "s" };
    let ms = time(event["ms"].as_f64().unwrap_or_default());
    format!(
        "{place}run {}: {how}, {rows} row{s}, {ms}",
        text(event, "run")
    )
}

fn error_lines(error: &Value, out: &mut String) {
    let place = match text(error, "position") {
        "" => String::new(),
        position => format!("{position}: "),
    };
    let line = format!(
        "{place}{} ({})",
        text(error, "message"),
        text(error, "code")
    );
    let _ = writeln!(out, "  {}", fit(&line));
    let facts = &error["facts"];
    if let Some(run) = facts["run"].as_str() {
        let _ = writeln!(out, "    rado trace {}", clean(run));
    }
    if let Some(debug) = facts["debug"].as_str() {
        let _ = writeln!(out, "    {}", clean(debug));
    }
}
