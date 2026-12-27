//! The stages of a flow (spec section 11).

use std::num::NonZeroU32;

use indexmap::IndexMap;
use serde_json::{Value, json};

use crate::bot::{Field, Type, check_type};
use crate::format::{Format, Shape, StringKind};
use crate::reader::Reader;
use crate::step::{Clean, write_step};
use crate::value::{Data, JavaScript, Parallel, Pattern, Reference, StepId, Templated, Text};

object! {
    /// The keys every stage has.
    pub struct StageCommon {
        /// The stage's name in logs and errors. Unique in the flow.
        id: StepId,
        /// A comment. It has no effect.
        note: Option<String> = None,
        /// What happens when the stage fails for a row.
        on_error: OnRowError = OnRowError::Fail,
        /// Extra attempts before `onError` applies.
        retry: u32 = 0,
    }
}

words! {
    /// What happens when a stage fails for a row.
    pub enum OnRowError {
        /// End the flow.
        Fail = "fail",
        /// Drop the row.
        Skip = "skip",
        /// Go on with null in the fields that the stage gives.
        Continue = "continue",
    }
}

/// A stage: the keys every stage has, and what it does.
#[derive(Debug, Clone, PartialEq)]
pub struct Stage {
    /// The keys every stage has.
    pub common: StageCommon,
    /// What it does.
    pub work: Work,
}

impl Format for Stage {
    fn shape() -> Shape {
        Shape::Stage
    }

    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let stage = reader.object(json)?;
        let common = StageCommon::read_keys(stage, reader);
        if let Some(common) = &common {
            reader.step_id(&common.id.0);
        }
        let Some(name) = stage.get("do") else {
            reader.problem("missing key \"do\"");
            return None;
        };
        let defs = Work::defs();
        let Some(def) = defs.iter().find(|def| name.as_str() == Some(def.name)) else {
            let known: Vec<_> = defs.iter().map(|d| d.name).collect();
            reader.key("do", |r| r.unknown("stage type", name, &known));
            return None;
        };
        let mut known = vec!["do".to_owned()];
        known.extend(def.keys.iter().map(|k| k.name.clone()));
        known.extend(StageCommon::def().keys.into_iter().map(|k| k.name));
        reader.unknown_keys(stage, &known);
        let work = Work::read_keys(def.name, stage, reader);
        Some(Self {
            common: common?,
            work: work?,
        })
    }

    fn write(&self) -> Value {
        let (work, common) = (&self.work, self.common.write());
        write_step(common, work.def(), work.write_keys())
    }
}

steps! {
    /// What a stage does: the stage type that `do` names, with its keys.
    pub enum Work;

    /// Run a bot for each row, or once if it is the first stage. The bot's fields are added to the row, and there is a row for each that the bot outputs.
    RunBot = "bot" {
        /// The bot's file, by its path from the flow's own file.
        bot: BotPath,
        /// Values for the bot's inputs, by name.
        with: IndexMap<String, Data> = IndexMap::new(),
        /// The fields of the bot to take; all when left out. An object gives them other names: `{ "detailUrl": "url" }` takes `url` as `detailUrl`.
        fields: Option<Names> = None,
        /// Put all of the bot's rows in one list field with this name, so that there is one row for each that came in.
        into: Option<String> = None,
        /// How many runs of the bot go at the same time.
        parallel: Option<Parallel> = None,
    },

    /// Give the rows of a `.csv`, `.json` or `.jsonl` file. Only as a first stage.
    Read = "read" {
        /// The input of the type `file` that names the file, as `${input.NAME}`.
        file: InputFile,
        /// What to take from the file, by name.
        fields: IndexMap<String, Field>,
    },

    /// Set or change fields. All values are worked out from the row as it came in.
    Set = "set" {
        /// The values, by the name of the field.
        fields: IndexMap<String, Setting>,
    },

    /// Let only the rows through for which a condition holds.
    Filter = "filter" {
        /// The condition.
        when: Test,
    },

    /// Let only the first of the rows through that have the same values in some fields.
    Unique = "unique" {
        /// The fields to compare.
        by: Vec<String>,
    },

    /// Make a row for each item of a list field, which is gone afterwards. An empty list gives none. The fields of items that are objects are added to the row.
    Split = "split" {
        /// The list field.
        field: String,
        /// The field to put the item in; the list's own name when left out, or with objects, their fields.
        to: Option<String> = None,
    },

    /// Put the rows in order. It waits for all of them.
    Sort = "sort" {
        /// The fields to compare: the first, then the second if that is equal, and so on. Null comes last. The largest is first with `{ "price": "desc" }` in place of the name.
        by: Vec<SortBy>,
    },

    /// Make one row of all that have the same values in some fields. It waits for all of them.
    Group = "group" {
        /// The fields to compare, which the new row keeps. All rows make one group when left out.
        by: Vec<String> = Vec::new(),
        /// What to work out from the rows of a group, by the name of the new field.
        fields: IndexMap<String, Summary>,
    },

    /// Let the first rows through, and end what comes before.
    Limit = "limit" {
        /// How many.
        max: Templated<NonZeroU32>,
    },

    /// Give the rows of several sources, one after the other. Only as a first stage.
    Merge = "merge" {
        /// The sources, each a list of stages.
        sources: Vec<Vec<Stage>>,
    },

    /// Add fields of the rows of another source that match. It waits for all rows of that source.
    Join = "join" {
        /// The fields that must be equal. An object if they have other names there: `{ "sku": "code" }` compares `sku` here with `code` there.
        by: Names,
        /// The fields to take; all but those of `by` when left out. An object gives them other names, as for `bot`.
        fields: Option<Names> = None,
        /// Put all matching rows in one list field with this name. Without it, the first is taken.
        into: Option<String> = None,
        /// Let only these rows through; all when left out.
        only: Option<Matched> = None,
        /// The stages of the other source.
        stages: Vec<Stage>,
    },

    /// Keep rows from one run to the next, and say what is new. The editor has a file for them, and `rado run` takes one with `--store`.
    Store = "store" {
        /// The fields that tell which row it is.
        by: Vec<String>,
        /// Let only these rows through; all when left out.
        only: Vec<Change> = Vec::new(),
        /// The field that gets `new`, `changed` or `same`.
        to: Option<String> = None,
        /// Fields that may differ without the row being `changed`, such as the path of a saved file,
        /// which is another in every run.
        ignore: Vec<String> = Vec::new(),
    },
}

impl Work {
    /// Whether a stage of this type makes rows, so that it can be the first of its stages.
    pub fn can_be_first(name: &str) -> bool {
        name == "bot" || Self::must_be_first(name)
    }

    /// Whether it takes no rows, so that it can be nowhere else.
    pub fn must_be_first(name: &str) -> bool {
        matches!(name, "read" | "merge")
    }
}

words! {
    /// Which rows `join` lets through.
    pub enum Matched {
        /// Those with a match.
        Matched = "matched",
        /// Those without one.
        Unmatched = "unmatched",
    }
}

words! {
    /// What `store` says of a row.
    pub enum Change {
        /// It was not there before.
        New = "new",
        /// It was there with other values.
        Changed = "changed",
        /// It was there like this.
        Same = "same",
    }
}

words! {
    /// Which way to sort.
    pub enum Direction {
        /// The smallest first.
        Asc = "asc",
        /// The largest first.
        Desc = "desc",
    }
}

tagged! {
    /// A value worked out from the rows of a group. Null is not counted, but in `count`.
    pub enum Summary {
        /// How many rows there are.
        Count = "count",
        /// The sum of a field.
        Sum(String) = "sum",
        /// The smallest value of a field.
        Min(String) = "min",
        /// The largest value of a field.
        Max(String) = "max",
        /// The average of a field.
        Average(String) = "average",
        /// The first value of a field.
        First(String) = "first",
        /// All values of a field, in a list.
        List(String) = "list",
    }
}

tagged! {
    /// A condition on a row.
    pub enum Test {
        /// Two values are equal.
        Equals((Data, Data)) = "equals",
        /// The first value is as much as the second, or less. Numbers and dates are compared as such, others as texts. It does not hold for null.
        AtMost((Data, Data)) = "at_most",
        /// The first value is as much as the second, or more, compared as in `at_most`.
        AtLeast((Data, Data)) = "at_least",
        /// A text matches a regular expression.
        Matches((Text, Pattern)) = "matches",
        /// JavaScript gives something true: an expression, or a function body with `return`.
        Js(JavaScript) = "js",
        /// All of these hold.
        All(Vec<Test>) = "all",
        /// At least one of these holds.
        Any(Vec<Test>) = "any",
        /// This does not hold.
        Not(Box<Test>) = "not",
    }
}

object! {
    /// How to work out a field.
    pub struct SetField {
        /// The value.
        value: Option<Data> = None,
        /// JavaScript that gives the value: an expression, or a function body with `return`. It needs `type`.
        js: Option<JavaScript> = None,
        /// Changes to the value, applied in order. Null is left as it is.
        clean: Vec<Clean> = Vec::new(),
        /// The type to convert it to. When left out, that of the value, or a text if `clean` changed it as one.
        r#type: Option<Type> = None,
        /// What a list holds.
        items: Option<Box<Field>> = None,
        /// The fields of an object, by name.
        fields: IndexMap<String, Field> = IndexMap::new(),
    }
    one_of [value, js]
    check SetField::check
}

impl SetField {
    fn check(&self, reader: &mut Reader) {
        match self.r#type {
            Some(r#type) => check_type(r#type, self.items.as_deref(), &self.fields, reader),
            None if self.js.is_some() => {
                reader.problem("what a script gives needs a \"type\"");
            }
            None if self.items.is_some() || !self.fields.is_empty() => {
                reader.problem("\"items\" and \"fields\" need a \"type\"");
            }
            None => {}
        }
    }

    /// The field that `type` and what belongs to it declare.
    pub fn declared(&self) -> Option<Field> {
        Some(Field {
            r#type: self.r#type?,
            items: self.items.clone(),
            fields: self.fields.clone(),
            required: false,
        })
    }
}

/// What `set` puts in a field: a value as it is, or an object that says how to work it out.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting(pub SetField);

impl Format for Setting {
    fn shape() -> Shape {
        // Any other value is written as it is.
        Shape::Either(Box::new(SetField::shape()), Box::new(Shape::Data))
    }

    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        if json.is_object() {
            return SetField::read(json, reader).map(Self);
        }
        Some(Self(SetField {
            value: Some(Data::read(json, reader)?),
            js: None,
            clean: Vec::new(),
            r#type: None,
            items: None,
            fields: IndexMap::new(),
        }))
    }

    fn write(&self) -> Value {
        let written = self.0.write();
        match written.as_object() {
            Some(object) if object.len() == 1 => match object.get("value") {
                Some(value) if !value.is_object() => value.clone(),
                _ => written,
            },
            _ => written,
        }
    }
}

/// Names of fields: a list, or an object that gives each another name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names(pub IndexMap<String, String>);

impl Format for Names {
    fn shape() -> Shape {
        let (list, map) = (Vec::<String>::shape(), IndexMap::<String, String>::shape());
        Shape::Either(Box::new(list), Box::new(map))
    }

    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let names = match json {
            Value::Array(_) => {
                let names = Vec::<String>::read(json, reader)?;
                names.into_iter().map(|n| (n.clone(), n)).collect()
            }
            Value::Object(_) => IndexMap::read(json, reader)?,
            _ => {
                reader.wrong_type("a list of names, or an object", json);
                return None;
            }
        };
        Some(Self(names))
    }

    fn write(&self) -> Value {
        if self.0.iter().all(|(name, there)| name == there) {
            return self.0.keys().map(String::as_str).collect();
        }
        self.0.write()
    }
}

/// A field to sort by, and which way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortBy {
    /// The field.
    pub field: String,
    /// Which way.
    pub direction: Direction,
}

impl Format for SortBy {
    fn shape() -> Shape {
        let map = IndexMap::<String, Direction>::shape();
        Shape::Either(Box::new(String::shape()), Box::new(map))
    }

    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let (field, direction) = match json {
            Value::String(name) => (name.clone(), Direction::Asc),
            Value::Object(object) if object.len() == 1 => {
                IndexMap::read(json, reader)?.into_iter().next()?
            }
            _ => {
                reader.wrong_type(
                    "a name, or an object with one, as { \"price\": \"desc\" }",
                    json,
                );
                return None;
            }
        };
        Some(Self { field, direction })
    }

    fn write(&self) -> Value {
        match self.direction {
            Direction::Asc => self.field.as_str().into(),
            direction => json!({ self.field.as_str(): direction.write() }),
        }
    }
}

/// A bot's file, by its path from the flow's (FLW-4).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BotPath(pub String);

impl Format for BotPath {
    fn shape() -> Shape {
        Shape::String(StringKind::Matching(
            r"^([^/\\:.][^/\\:]*|\.[^/\\:.][^/\\:]*)(/([^/\\:.][^/\\:]*|\.[^/\\:.][^/\\:]*))*$",
            "path of a file in the flow's folder or one below, with /",
        ))
    }

    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let path = String::read(json, reader)?;
        // `:` is for drives and streams on Windows, and `..` leaves the folder.
        let stays = |part: &str| {
            !part.is_empty()
                && part != "."
                && !part.starts_with("..")
                && !part.contains(['\\', ':'])
        };
        if path.is_empty() {
            reader.problem("choose a bot, or make a new one");
            return None;
        }
        if !path.split('/').all(stays) {
            reader.problem(format!(
                "{path:?} is not the path of a file in the flow's folder or one below, with /"
            ));
            return None;
        }
        Some(Self(path))
    }

    fn write(&self) -> Value {
        self.0.as_str().into()
    }
}

/// The name of the input that gives a file, written as `${input.NAME}`. A flow cannot name a file
/// to read itself (SAF-7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFile(pub String);

impl Format for InputFile {
    fn shape() -> Shape {
        Shape::String(StringKind::Matching(
            r"^\$\{input\.[^\s${}.]+\}$",
            "${input.NAME} with a file",
        ))
    }

    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        match Text::read(json, reader)?.as_reference() {
            Some(Reference::Input(name)) => Some(Self(name.clone())),
            _ => {
                reader.problem(
                    "expected one ${input.NAME} and nothing else, since a flow cannot name a file \
                     itself",
                );
                None
            }
        }
    }

    fn write(&self) -> Value {
        format!("${{input.{}}}", self.0).into()
    }
}
