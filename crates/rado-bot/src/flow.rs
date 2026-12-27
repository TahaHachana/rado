//! Flows: bots, and work on their rows (spec section 11).
//!
//! What a row has is known at every stage, since bots declare their output. So after a flow is
//! read, its stages are gone through once more in order, with the fields that a row has there.

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::bot::{Bot, Field, Input, Type, open};
use crate::format::Format;
use crate::reader::{Problem, Reader, closest};
use crate::scope::Use;
use crate::stage::{
    InputFile, Join, Matched, Names, Read, RunBot, SetField, Split, Stage, Store, Summary, Work,
};
use crate::step::Clean;
use crate::value::{Data, Reference};

object! {
    /// A flow: what it takes, what it outputs, and the stages that rows go through.
    pub struct Flow {
        /// The version of the bot format.
        rado: u32,
        /// The flow's name.
        name: String,
        /// Values given to the flow when it runs, by name.
        inputs: IndexMap<String, Input> = IndexMap::new(),
        /// The fields of the rows the flow outputs, by name.
        output: IndexMap<String, Field> = IndexMap::new(),
        /// What rows go through, in order.
        stages: Vec<Stage>,
    }
}

/// A flow that is valid together with its bots.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    /// The flow.
    pub flow: Flow,
    /// Its bots with their sources, by the path that the flow has for them.
    pub bots: IndexMap<String, (Bot, String)>,
    /// The fields that rows have after each stage, by its id.
    pub gives: Gives,
    /// What it does for nothing in all likelihood (VAL-4).
    pub warnings: Vec<Problem>,
}

/// The fields that rows have after each stage of a flow, by its id.
pub type Gives = IndexMap<String, IndexMap<String, Field>>;

/// What a file can hold.
#[derive(Debug, Clone, PartialEq)]
pub enum Document {
    /// A bot.
    Bot(Bot),
    /// A flow, checked together with its bots.
    Flow(Checked),
}

impl Flow {
    /// Whether this is the source of a flow and not of a bot.
    pub fn is_in(source: &str) -> bool {
        serde_json::from_str::<Value>(source)
            .is_ok_and(|json| json.get("stages").is_some() && json.get("steps").is_none())
    }

    /// Reads a flow, or reports everything wrong with it, in the order of the file. `load` gives
    /// the source of a bot by its path from the flow's file, or says why it cannot.
    pub fn parse(
        source: &str,
        load: &mut dyn FnMut(&str) -> Result<String, String>,
    ) -> Result<Checked, Vec<Problem>> {
        let (json, mut reader) = open(source)?;
        let flow = Self::read(&json, &mut reader);
        let mut check = Check {
            inputs: inputs(&json),
            load,
            bots: IndexMap::new(),
            gives: IndexMap::new(),
        };
        if let Some(stages) = json.get("stages") {
            let row = reader.key("stages", |r| check.stages(stages, r));
            check_output(&json, &row, &mut reader);
        }
        let warnings = reader.take_warnings();
        let problems = reader.finish();
        match flow {
            Some(flow) if problems.is_empty() => Ok(Checked {
                flow,
                bots: check
                    .bots
                    .into_iter()
                    .filter_map(|(path, bot)| Some((path, bot.ok()?)))
                    .collect(),
                gives: check.gives,
                warnings,
            }),
            _ => Err(problems),
        }
    }

    /// The fields that rows have after each stage, by its id, as far as that is known
    /// of a flow that may not be valid.
    pub fn gives(source: &str, load: &mut dyn FnMut(&str) -> Result<String, String>) -> Gives {
        let Ok((json, mut reader)) = open(source) else {
            return IndexMap::new();
        };
        let mut check = Check {
            inputs: inputs(&json),
            load,
            bots: IndexMap::new(),
            gives: IndexMap::new(),
        };
        if let Some(stages) = json.get("stages") {
            check.stages(stages, &mut reader);
        }
        check.gives
    }

    /// The flow's file in canonical form.
    pub fn to_text(&self) -> String {
        crate::text::write(&self.to_json())
    }

    /// The flow as JSON, with everything at its default left out.
    pub fn to_json(&self) -> Value {
        self.write()
    }
}

/// The inputs that are declared, `None` for one that is wrong. `None` when that cannot be known.
type Inputs = Option<IndexMap<String, Option<Input>>>;

fn inputs(flow: &Value) -> Inputs {
    let Some(inputs) = flow.get("inputs") else {
        return Some(IndexMap::new());
    };
    let read = |(name, json): (&String, &Value)| {
        (name.clone(), Input::read(json, &mut Reader::new("null")))
    };
    Some(inputs.as_object()?.iter().map(read).collect())
}

/// Every field that `output` declares must come from somewhere.
fn check_output(flow: &Value, row: &Row, reader: &mut Reader) {
    let output = flow.get("output").and_then(Value::as_object);
    for name in output.into_iter().flat_map(Map::keys) {
        reader.key("output", |r| r.key(name, |r| row.has(name, r)));
    }
}

/// What a row has at some place in a flow.
#[derive(Debug, Clone, Default)]
struct Row {
    fields: IndexMap<String, Field>,
    /// Whether it may have others, since something before is wrong.
    more: bool,
}

impl Row {
    fn unknown() -> Self {
        Self {
            more: true,
            ..Self::default()
        }
    }

    /// The field, reported if there is none.
    fn has(&self, name: &str, reader: &mut Reader) -> Option<&Field> {
        let field = self.fields.get(name);
        if field.is_none() && !self.more {
            let known: Vec<_> = self.fields.keys().map(String::as_str).collect();
            let suggestion = closest(name, &known);
            let others = match &suggestion {
                Some(_) => String::new(),
                None if known.is_empty() => "; there are none".into(),
                None => format!("; there are {}", known.join(", ")),
            };
            reader.report(
                format!("no stage before gives the field {name:?}{others}"),
                suggestion,
            );
        }
        field
    }

    /// The same for the names in a list.
    fn has_all(&self, names: &[String], key: &str, reader: &mut Reader) {
        for (i, name) in names.iter().enumerate() {
            reader.key(key, |r| r.item(i, |r| self.has(name, r)));
        }
    }

    /// Adds a field that a stage gives, which no other may have given.
    fn add(&mut self, name: &str, field: Field, hint: &str, reader: &mut Reader) {
        if self.fields.contains_key(name) {
            reader.problem(format!(
                "a stage before gives the field {name:?} already; {hint}"
            ));
        }
        self.fields.insert(name.to_owned(), field);
    }
}

const RENAME: &str = "give it another name with \"fields\"";
const ANOTHER: &str = "choose another name";

struct Check<'l> {
    inputs: Inputs,
    load: &'l mut dyn FnMut(&str) -> Result<String, String>,
    /// The bots read so far, or why one cannot be used.
    bots: IndexMap<String, Result<(Bot, String), String>>,
    /// See [`Checked`].
    gives: Gives,
}

impl Check<'_> {
    /// Checks a list of stages, and returns what the rows at its end have. What is not even a
    /// stage was reported when it was read.
    fn stages(&mut self, json: &Value, reader: &mut Reader) -> Row {
        let Some(stages) = json.as_array() else {
            return Row::unknown();
        };
        if stages.is_empty() {
            reader.problem("there must be a stage");
            return Row::unknown();
        }
        let mut row = Row::default();
        for (i, stage) in stages.iter().enumerate() {
            reader.item(i, |r| self.stage(stage, i == 0, &mut row, r));
        }
        row
    }

    fn stage(&mut self, json: &Value, is_first: bool, row: &mut Row, reader: &mut Reader) {
        let Some(json) = json.as_object() else {
            row.more = true;
            return;
        };
        let kind = json.get("do").and_then(Value::as_str).unwrap_or_default();
        let is_source = Work::must_be_first(kind);
        if is_first && !Work::can_be_first(kind) && Work::defs().iter().any(|d| d.name == kind) {
            reader.key("do", |r| {
                r.problem("the first stage must make rows; expected bot, read or merge")
            });
            row.more = true;
        } else if !is_first && is_source {
            let hint = match kind {
                "read" => "; \"join\" adds the fields of a file's rows",
                _ => "",
            };
            reader.key("do", |r| {
                r.problem(format!(
                    "{kind:?} can only be the first of its stages{hint}"
                ))
            });
        }

        let id = json.get("id").and_then(Value::as_str).map(str::to_owned);
        // The stages inside have rows of their own, so they are left out here.
        let mut json = json.clone();
        let names: Vec<_> = json
            .get("sources")
            .and_then(Value::as_array)
            .map_or(vec![], |all| all.iter().map(source_name).collect());
        let sources = match (kind, json.get_mut("sources")) {
            ("merge", Some(sources)) => reader.key("sources", |r| {
                let Value::Array(sources) = sources.take() else {
                    return Vec::new();
                };
                if sources.len() < 2 {
                    r.problem("there must be two sources or more");
                }
                let each = sources.iter().enumerate();
                each.map(|(i, stages)| {
                    r.item(i, |r| {
                        if stages.as_array().is_some_and(Vec::is_empty) {
                            r.problem(format!("source {} has no stage yet", i + 1));
                            return Row::unknown();
                        }
                        self.stages(stages, r)
                    })
                })
                .collect()
            }),
            _ => Vec::new(),
        };
        let other = match (kind, json.get("stages")) {
            ("join", Some(stages)) => reader.key("stages", |r| {
                if stages.as_array().is_some_and(Vec::is_empty) {
                    r.problem(
                        "the other source has no stage yet, such as the bot that makes its rows",
                    );
                    return Row::unknown();
                }
                self.stages(stages, r)
            }),
            _ => Row::unknown(),
        };
        for inside in ["sources", "stages"] {
            if let Some(stages) = json.get_mut(inside) {
                *stages = Value::Array(Vec::new());
            }
        }

        // Its problems are known, but what it refers to is not checked yet.
        let mut parts = Reader::new("null");
        let stage = Stage::read(&Value::Object(json), &mut parts);
        for used in &parts.uses {
            if let Use::Reads(reference) = &used.what {
                // Whether a bot may have a secret depends on its input.
                let hides = kind == "bot" && used.path.starts_with("with");
                reader.inside(&used.path, |r| {
                    self.reference(reference, hides, kind, row, r)
                });
            }
        }
        let Some(stage) = stage else {
            row.more = true;
            // The stages after it can still use what came to it.
            if let Some(id) = id {
                self.gives.insert(id, row.fields.clone());
            }
            return;
        };
        match &stage.work {
            Work::RunBot(run) => self.run_bot(run, row, reader),
            Work::Read(read) => self.read(read, row, reader),
            Work::Set(set) => {
                let came = row.clone();
                for (name, setting) in &set.fields {
                    let set = |r: &mut Reader| self.setting(&setting.0, &came, r);
                    match reader.key("fields", |r| r.key(name, set)) {
                        Some(field) => {
                            let before = came.fields.get(name).map(|field| field.r#type);
                            let is_number = matches!(before, Some(Type::Number | Type::Integer));
                            let is_changed =
                                setting.0.r#type.is_none() && !setting.0.clean.is_empty();
                            if is_number && is_changed && field.r#type == Type::String {
                                reader.key("fields", |r| {
                                    r.key(name, |r| {
                                        r.warn(format!(
                                            "{name:?} was a number, and is a text after `clean`; set `type` to \
                                             \"number\" to keep it one, or to \"string\" if it is to be a text"
                                        ))
                                    })
                                });
                            }
                            row.fields.insert(name.clone(), field);
                        }
                        // It is there, but nobody knows as what.
                        None => {
                            row.fields.shift_remove(name);
                            row.more = true;
                        }
                    }
                }
            }
            Work::Filter(_) | Work::Limit(_) => {}
            Work::Unique(unique) => {
                needs_name(&unique.by, reader);
                row.has_all(&unique.by, "by", reader);
            }
            Work::Split(split) => split_row(split, row, reader),
            Work::Sort(sort) => {
                needs_name(&sort.by, reader);
                for (i, by) in sort.by.iter().enumerate() {
                    reader.key("by", |r| r.item(i, |r| row.has(&by.field, r)));
                }
            }
            Work::Group(group) => {
                row.has_all(&group.by, "by", reader);
                let mut grouped = Row {
                    fields: IndexMap::new(),
                    more: row.more,
                };
                for name in &group.by {
                    if let Some(field) = row.fields.get(name) {
                        grouped.fields.insert(name.clone(), field.clone());
                    }
                }
                for (name, summary) in &group.fields {
                    reader.key("fields", |r| {
                        r.key(name, |r| match summarize(summary, row, r) {
                            Some(field) => grouped.add(name, field, ANOTHER, r),
                            None => grouped.more = true,
                        })
                    });
                }
                *row = grouped;
            }
            Work::Merge(_) => *row = merge(&sources, &names, reader),
            Work::Join(join) => join_row(join, row, &other, reader),
            Work::Store(store) => store_row(store, row, reader),
        }
        self.gives
            .insert(stage.common.id.0.clone(), row.fields.clone());
    }

    /// Checks one `${...}` in a stage.
    fn reference(
        &self,
        reference: &Reference,
        hides: bool,
        kind: &str,
        row: &Row,
        reader: &mut Reader,
    ) {
        match reference {
            Reference::RunId | Reference::RunTime => {}
            Reference::Input(name) => {
                let Some(inputs) = &self.inputs else { return };
                match inputs.get(name) {
                    None => {
                        let known: Vec<_> = inputs.keys().collect();
                        reader.unknown("input", &name.as_str().into(), &known);
                    }
                    Some(Some(input)) if input.secret && !hides => reader.problem(format!(
                        "the input {name:?} is secret, so it can only go to a secret input of a bot"
                    )),
                    Some(_) => {}
                }
            }
            Reference::Row(_) if kind == "limit" => {
                reader.problem("this is the same for all rows, so it cannot use one");
            }
            Reference::Row(name) => {
                row.has(name, reader);
            }
            Reference::Var(_)
            | Reference::LoopIndex
            | Reference::LoopOption
            | Reference::LoopValue => reader.problem(format!(
                "${{{reference}}} is only for bots; a flow can use input.NAME, row.NAME, run.id \
                 and run.time"
            )),
        }
    }

    fn input(&self, name: &str) -> Option<&Input> {
        self.inputs.as_ref()?.get(name)?.as_ref()
    }

    fn run_bot(&mut self, run: &RunBot, row: &mut Row, reader: &mut Reader) {
        let path = &run.bot.0;
        if !self.bots.contains_key(path) {
            let bot = load_bot(path, self.load);
            self.bots.insert(path.clone(), bot);
        }
        let bot = match &self.bots[path] {
            Ok((bot, _)) => bot,
            Err(why) => {
                reader.key("bot", |r| r.problem(why));
                row.more = true;
                return;
            }
        };
        for (name, value) in &run.with {
            reader.key("with", |r| {
                r.key(name, |r| match bot.inputs.get(name) {
                    Some(input) => self.given(input, value, row, r),
                    None => {
                        let known: Vec<_> = bot.inputs.keys().collect();
                        r.unknown("input of the bot", &name.as_str().into(), &known);
                    }
                })
            });
        }
        for (name, input) in &bot.inputs {
            if input.required && input.default.is_none() && !run.with.contains_key(name) {
                reader.problem(format!(
                    "the bot needs a value for its input {name:?}; give it in \"with\""
                ));
            }
        }
        let output = Row {
            fields: bot.output.clone(),
            more: false,
        };
        let what = "output field of the bot";
        let taken = take(run.fields.as_ref(), &[], &output, what, reader);
        add_taken(taken, run.into.as_deref(), row, reader);
    }

    /// Checks a value for an input of a bot.
    fn given(&self, input: &Input, value: &Data, row: &Row, reader: &mut Reader) {
        let mut references = Vec::new();
        collect(value, &mut references);
        for reference in references {
            if let Reference::Input(name) = reference
                && !input.secret
                && self.input(name).is_some_and(|given| given.secret)
            {
                reader.problem(format!(
                    "the input {name:?} is secret, but this one of the bot is not, so its value \
                     would be shown"
                ));
            }
        }
        let holds_file = |r#type: Type, items: Option<&Field>| {
            r#type == Type::File || items.is_some_and(|items| items.r#type == Type::File)
        };
        if !holds_file(input.r#type, input.items.as_deref()) {
            return;
        }
        // A flow, like a bot, cannot name a file itself (SAF-8).
        let values = match value {
            Data::List(values) => values.as_slice(),
            value => std::slice::from_ref(value),
        };
        for value in values {
            let reference = match value {
                Data::Text(text) => text.as_reference(),
                _ => None,
            };
            let is_file = match reference {
                Some(Reference::Input(name)) => self.input(name).is_none_or(|given| {
                    given.default.is_none() && holds_file(given.r#type, given.items.as_deref())
                }),
                Some(Reference::Row(name)) => row
                    .fields
                    .get(name)
                    .is_none_or(|field| holds_file(field.r#type, field.items.as_deref())),
                _ => false,
            };
            if !is_file {
                reader.problem(
                    "this input of the bot takes a file, so it needs one ${input.NAME} or \
                     ${row.NAME} of the type \"file\", without a default; a flow cannot name a \
                     file itself",
                );
            }
        }
    }

    fn read(&self, read: &Read, row: &mut Row, reader: &mut Reader) {
        let InputFile(name) = &read.file;
        if let Some(input) = self.input(name) {
            reader.key("file", |r| {
                if input.r#type != Type::File {
                    r.problem(format!("the input {name:?} must have the type \"file\""));
                } else if input.default.is_some() {
                    r.problem(format!(
                        "the input {name:?} cannot have a default, since the flow would then \
                         choose the file"
                    ));
                }
            });
        }
        for (name, field) in &read.fields {
            reader.key("fields", |r| r.key(name, |r| no_file(field, r)));
        }
        row.fields.clone_from(&read.fields);
    }

    /// The type of what `set` puts in a field. `None` when it is not known.
    fn setting(&self, set: &SetField, row: &Row, reader: &mut Reader) -> Option<Field> {
        if let Some(field) = set.declared() {
            no_file(&field, reader);
            return Some(field);
        }
        let of = |r#type| Some(Field::of(r#type));
        let field = match set.value.as_ref()? {
            Data::Text(text) => match text.as_reference() {
                None | Some(Reference::RunId) => of(Type::String),
                Some(Reference::RunTime) => of(Type::Datetime),
                Some(Reference::Row(name)) => row.fields.get(name).cloned(),
                Some(Reference::Input(name)) => self.input(name).map(|input| Field {
                    r#type: input.r#type,
                    items: input.items.clone(),
                    fields: input.fields.clone(),
                    required: false,
                }),
                Some(_) => None,
            },
            Data::Plain(Value::Bool(_)) => of(Type::Boolean),
            Data::Plain(Value::Number(n)) if n.is_f64() => of(Type::Number),
            Data::Plain(Value::Number(_)) => of(Type::Integer),
            Data::Plain(_) | Data::List(_) | Data::Object(_) => {
                reader.problem("this needs a type; write { \"value\": ..., \"type\": ... }");
                None
            }
        };
        let changed = set.clean.iter().rev().map(|clean| match clean {
            Clean::Number(_) | Clean::Round(_) | Clean::Floor | Clean::Ceil => Type::Number,
            Clean::Date(_) => Type::Datetime,
            _ => Type::String,
        });
        match (field, changed.into_iter().next()) {
            (field, None) => field,
            // Each item of a list is changed.
            (Some(field), Some(r#type)) if field.r#type == Type::List => Some(Field {
                items: Some(Box::new(Field::of(r#type))),
                ..field
            }),
            (Some(_), Some(r#type)) => of(r#type),
            (None, Some(_)) => None,
        }
    }
}

/// Reads a bot, or says why it cannot be used.
fn load_bot(
    path: &str,
    load: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<(Bot, String), String> {
    let source = load(path).map_err(|why| format!("cannot read {path}: {why}"))?;
    if Flow::is_in(&source) {
        return Err(format!("{path} is a flow, and this stage runs a bot"));
    }
    match Bot::parse(&source) {
        Ok(bot) => Ok((bot, source)),
        Err(problems) => {
            let first = &problems[0];
            let (line, column) = first.position.unwrap_or((1, 1));
            let more = match problems.len() - 1 {
                0 => String::new(),
                more => format!(" ({more} more)"),
            };
            Err(format!(
                "{path} is not valid: {line}:{column}: {first}{more}"
            ))
        }
    }
}

/// The references in a value.
fn collect<'d>(value: &'d Data, found: &mut Vec<&'d Reference>) {
    match value {
        Data::Plain(_) => {}
        Data::Text(text) => found.extend(text.references()),
        Data::List(values) => values.iter().for_each(|v| collect(v, found)),
        Data::Object(values) => values.values().for_each(|v| collect(v, found)),
    }
}

/// Reports a type that would make a file of any text (SAF-8).
fn no_file(field: &Field, reader: &mut Reader) {
    let inside = field.items.as_deref().into_iter();
    if field.r#type == Type::File {
        reader.problem("only an input or a bot can give a file; use the type \"string\"");
    }
    for field in inside.chain(field.fields.values()) {
        no_file(field, reader);
    }
}

fn needs_name<T>(by: &[T], reader: &mut Reader) {
    if by.is_empty() {
        reader.key("by", |r| r.problem("there must be a field"));
    }
}

/// The fields of `from` that `names` takes, by their new names; all but `keys` without `names`.
fn take(
    names: Option<&Names>,
    keys: &[&String],
    from: &Row,
    what: &str,
    reader: &mut Reader,
) -> Row {
    let Some(Names(names)) = names else {
        let mut all = from.clone();
        all.fields.retain(|name, _| !keys.contains(&name));
        return all;
    };
    let mut taken = Row::default();
    for (i, (name, there)) in names.iter().enumerate() {
        match from.fields.get(there) {
            Some(field) => {
                taken.fields.insert(name.clone(), field.clone());
            }
            None => {
                taken.more = true;
                if !from.more {
                    let known: Vec<_> = from.fields.keys().collect();
                    at_name(names, i, "fields", reader, |r| {
                        r.unknown(what, &there.as_str().into(), &known)
                    });
                }
            }
        }
    }
    taken
}

/// Runs `report` at a name of [`Names`], which are an object if any has another name there.
fn at_name(
    names: &IndexMap<String, String>,
    index: usize,
    key: &str,
    reader: &mut Reader,
    report: impl FnOnce(&mut Reader),
) {
    let Some((name, _)) = names.get_index(index) else {
        return;
    };
    let is_list = names.iter().all(|(name, there)| name == there);
    reader.key(key, |r| match is_list {
        true => r.item(index, report),
        false => r.key(name, report),
    });
}

/// Adds the fields of another row, or a list of such rows.
fn add_taken(taken: Row, into: Option<&str>, row: &mut Row, reader: &mut Reader) {
    let Some(into) = into else {
        for (name, field) in taken.fields {
            row.add(&name, field, RENAME, reader);
        }
        row.more |= taken.more;
        return;
    };
    let item = Field {
        fields: taken.fields,
        ..Field::of(Type::Object)
    };
    let list = Field {
        items: Some(Box::new(item)),
        ..Field::of(Type::List)
    };
    reader.key("into", |r| row.add(into, list, ANOTHER, r));
}

fn split_row(split: &Split, row: &mut Row, reader: &mut Reader) {
    let Some(field) = reader.key("field", |r| row.has(&split.field, r).cloned()) else {
        row.more = true;
        return;
    };
    let Some(item) = field.items else {
        reader.key("field", |r| {
            r.problem(format!("{:?} is not a list", split.field));
        });
        row.more = true;
        return;
    };
    row.fields.shift_remove(&split.field);
    match &split.to {
        Some(to) => reader.key("to", |r| row.add(to, *item, ANOTHER, r)),
        None if item.r#type == Type::Object => {
            for (name, field) in item.fields {
                let hint = "put the whole item in one field with \"to\"";
                row.add(&name, field, hint, reader);
            }
        }
        None => {
            row.fields.insert(split.field.clone(), *item);
        }
    }
}

/// The type of a value worked out from a group. `None` when it is not known.
fn summarize(summary: &Summary, row: &Row, reader: &mut Reader) -> Option<Field> {
    let (key, name) = match summary {
        Summary::Count => return Some(Field::of(Type::Integer)),
        Summary::Sum(name) => ("sum", name),
        Summary::Min(name) => ("min", name),
        Summary::Max(name) => ("max", name),
        Summary::Average(name) => ("average", name),
        Summary::First(name) => ("first", name),
        Summary::List(name) => ("list", name),
    };
    reader.key(key, |r| {
        let field = row.has(name, r)?.clone();
        let is_number = matches!(field.r#type, Type::Integer | Type::Number);
        let is_whole = matches!(field.r#type, Type::List | Type::Object);
        if matches!(key, "sum" | "average") && !is_number {
            r.problem(format!(
                "{name:?} is not a number; make it one with \"set\""
            ));
            return None;
        }
        if matches!(key, "min" | "max") && is_whole {
            r.problem(format!(
                "{name:?} is a list or an object, which have no order"
            ));
            return None;
        }
        Some(match key {
            "average" => Field::of(Type::Number),
            "list" => Field {
                items: Some(Box::new(field)),
                ..Field::of(Type::List)
            },
            _ => field,
        })
    })
}

/// What a person knows a source of `merge` by: its bot or file, or else its first stage.
fn source_name(stages: &Value) -> String {
    let first = &stages[0];
    let name = ["bot", "file", "id"]
        .iter()
        .find_map(|key| first[key].as_str());
    name.map_or("this".to_owned(), |name| format!("{name:?}"))
}

/// What the rows of several sources have together.
/// `names` say which is which.
fn merge(sources: &[Row], names: &[String], reader: &mut Reader) -> Row {
    let mut merged = Row::default();
    for (i, source) in sources.iter().enumerate() {
        merged.more |= source.more;
        for (name, field) in &source.fields {
            match merged.fields.get(name) {
                Some(known) if !is_same(known, field) => reader.key("sources", |r| {
                    r.item(i, |r| {
                        r.problem(format!(
                            "the field {name:?} has another type in {} than in a source before; \
                             give both the same with \"set\"",
                            names[i]
                        ))
                    })
                }),
                Some(_) => {}
                None => {
                    merged.fields.insert(name.clone(), field.clone());
                }
            }
        }
    }
    for (i, source) in sources
        .iter()
        .enumerate()
        .filter(|(_, source)| !source.more)
    {
        let missing = |name: &&String| !source.fields.contains_key(*name);
        let missing: Vec<_> = merged.fields.keys().filter(missing).collect();
        if !missing.is_empty() {
            let missing: Vec<_> = missing.iter().map(|name| format!("{name:?}")).collect();
            reader.key("sources", |r| {
                r.item(i, |r| {
                    r.warn(format!(
                        "{} gives no {}, unlike another source, so its rows will have null there",
                        names[i],
                        missing.join(", ")
                    ))
                })
            });
        }
    }
    merged
}

/// Whether two fields have the same type, all the way down.
fn is_same(a: &Field, b: &Field) -> bool {
    let items = match (&a.items, &b.items) {
        (Some(a), Some(b)) => is_same(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    let fields = a.fields.len() == b.fields.len()
        && a.fields
            .iter()
            .all(|(name, a)| b.fields.get(name).is_some_and(|b| is_same(a, b)));
    a.r#type == b.r#type && items && fields
}

fn join_row(join: &Join, row: &mut Row, other: &Row, reader: &mut Reader) {
    let Names(by) = &join.by;
    if by.is_empty() {
        reader.key("by", |r| r.problem("there must be a field"));
    }
    for (i, (here, there)) in by.iter().enumerate() {
        at_name(by, i, "by", reader, |r| {
            row.has(here, r);
            if !other.more && !other.fields.contains_key(there) {
                let known: Vec<_> = other.fields.keys().collect();
                r.unknown("field of the other source", &there.as_str().into(), &known);
            }
        });
    }
    if join.only == Some(Matched::Unmatched) {
        for (key, given) in [
            ("fields", join.fields.is_some()),
            ("into", join.into.is_some()),
        ] {
            if given {
                reader.key(key, |r| {
                    r.problem("rows without a match get no fields; leave this out")
                });
            }
        }
        return;
    }
    let keys: Vec<_> = by.values().collect();
    let what = "field of the other source";
    let taken = take(join.fields.as_ref(), &keys, other, what, reader);
    add_taken(taken, join.into.as_deref(), row, reader);
}

fn store_row(store: &Store, row: &mut Row, reader: &mut Reader) {
    needs_name(&store.by, reader);
    row.has_all(&store.by, "by", reader);
    row.has_all(&store.ignore, "ignore", reader);
    if let Some(to) = &store.to {
        reader.key("to", |r| row.add(to, Field::of(Type::String), ANOTHER, r));
    }
}
