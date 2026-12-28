//! Values: text with `${...}` references, and the small types built on it.

use std::fmt;

use indexmap::IndexMap;
use regex::Regex;
use serde_json::Value;

use crate::format::{Format, Shape, StringKind};
use crate::reader::Reader;
use crate::scope::Use;
use crate::selector::Query;

/// A `${...}` reference (VAL-1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Reference {
    /// `input.NAME`: an input.
    Input(String),
    /// `row.NAME`: a field of the current row.
    Row(String),
    /// `var.NAME`: a variable.
    Var(String),
    /// `loop.index`: the innermost loop's position, from 0.
    LoopIndex,
    /// `loop.option`: the text of the option that the innermost `each_option` chose.
    LoopOption,
    /// `loop.value`: the value of that option.
    LoopValue,
    /// `run.id`: the run's id.
    RunId,
    /// `run.time`: when the run started.
    RunTime,
}

impl Reference {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "loop.index" => return Ok(Self::LoopIndex),
            "loop.option" => return Ok(Self::LoopOption),
            "loop.value" => return Ok(Self::LoopValue),
            "run.id" => return Ok(Self::RunId),
            "run.time" => return Ok(Self::RunTime),
            _ => {}
        }
        let kind: Option<fn(String) -> Self> = match text.split_once('.') {
            Some(("input", _)) => Some(Self::Input),
            Some(("row", _)) => Some(Self::Row),
            Some(("var", _)) => Some(Self::Var),
            _ => None,
        };
        match (kind, text.split_once('.')) {
            (Some(kind), Some((_, name))) if is_name(name) => Ok(kind(name.to_owned())),
            _ => Err(format!(
                "unknown reference ${{{text}}}; expected input.NAME, row.NAME, var.NAME, \
                 loop.index, loop.option, loop.value, run.id or run.time"
            )),
        }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(name) => write!(f, "input.{name}"),
            Self::Row(name) => write!(f, "row.{name}"),
            Self::Var(name) => write!(f, "var.{name}"),
            Self::LoopIndex => f.write_str("loop.index"),
            Self::LoopOption => f.write_str("loop.option"),
            Self::LoopValue => f.write_str("loop.value"),
            Self::RunId => f.write_str("run.id"),
            Self::RunTime => f.write_str("run.time"),
        }
    }
}

/// Whether `name` can name an input, field or variable in a reference.
fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || "${}.".contains(c))
}

/// A piece of [`Text`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Part {
    /// Text as it is.
    Literal(String),
    /// The value of a reference.
    Reference(Reference),
}

/// Text that may contain `${...}` references. `$${` stands for a literal `${`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Text {
    /// The pieces, in order. No two literals are next to each other, and none is empty.
    pub parts: Vec<Part>,
}

impl Text {
    /// Parses text, or says what is wrong with it.
    pub fn parse(source: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut rest = source;
        while let Some(at) = rest.find("${") {
            if rest[..at].ends_with('$') {
                literal.push_str(&rest[..at - 1]);
                literal.push_str("${");
                rest = &rest[at + 2..];
                continue;
            }
            literal.push_str(&rest[..at]);
            let inside = &rest[at + 2..];
            let end = inside
                .find('}')
                .ok_or("a ${ has no closing }; write $${ for a literal ${")?;
            if !literal.is_empty() {
                parts.push(Part::Literal(std::mem::take(&mut literal)));
            }
            parts.push(Part::Reference(Reference::parse(&inside[..end])?));
            rest = &inside[end + 1..];
        }
        literal.push_str(rest);
        if !literal.is_empty() {
            parts.push(Part::Literal(literal));
        }
        Ok(Self { parts })
    }

    /// The reference, when the text is one reference and nothing else. Such text keeps the
    /// type of the value it refers to.
    pub fn as_reference(&self) -> Option<&Reference> {
        match self.parts.as_slice() {
            [Part::Reference(reference)] => Some(reference),
            _ => None,
        }
    }

    /// The text with each reference replaced by what `value` gives for it.
    pub fn fill<E>(
        &self,
        mut value: impl FnMut(&Reference) -> Result<String, E>,
    ) -> Result<String, E> {
        let mut filled = String::new();
        for part in &self.parts {
            match part {
                Part::Literal(text) => filled.push_str(text),
                Part::Reference(reference) => filled.push_str(&value(reference)?),
            }
        }
        Ok(filled)
    }

    /// The references in the text.
    pub fn references(&self) -> impl Iterator<Item = &Reference> {
        self.parts.iter().filter_map(|part| match part {
            Part::Reference(reference) => Some(reference),
            Part::Literal(_) => None,
        })
    }
}

/// The text as it is written in a bot.
impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for part in &self.parts {
            match part {
                Part::Literal(text) => f.write_str(&text.replace("${", "$${"))?,
                Part::Reference(reference) => write!(f, "${{{reference}}}")?,
            }
        }
        Ok(())
    }
}

impl Format for Text {
    fn shape() -> Shape {
        Shape::Text
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let source = String::read(json, reader)?;
        let text = Self::parse(&source).map_err(|e| reader.problem(e)).ok()?;
        for reference in text.references() {
            reader.uses(Use::Reads(reference.clone()));
        }
        Some(text)
    }
    fn write(&self) -> Value {
        Value::from(self.to_string())
    }
}

/// The address of a page or file, which cannot be empty (BOT-4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(pub Text);

impl std::ops::Deref for Address {
    type Target = Text;
    fn deref(&self) -> &Text {
        &self.0
    }
}

impl Format for Address {
    fn shape() -> Shape {
        Shape::Address
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let text = Text::read(json, reader)?;
        if text.to_string().trim().is_empty() {
            reader.problem("an address cannot be empty");
            return None;
        }
        Some(Self(text))
    }
    fn write(&self) -> Value {
        self.0.write()
    }
}

/// A value given as it is, or as one `${...}` reference to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Templated<T> {
    /// The value.
    Is(T),
    /// Where to find the value when the step runs.
    From(Reference),
}

impl<T: Format + Clone> Templated<T> {
    /// The value, asking `value` for what a reference refers to.
    pub fn fill(
        &self,
        value: impl FnOnce(&Reference) -> Result<Value, String>,
    ) -> Result<T, String> {
        let reference = match self {
            Self::Is(value) => return Ok(value.clone()),
            Self::From(reference) => reference,
        };
        let mut reader = Reader::new("null");
        let read = T::read(&value(reference)?, &mut reader);
        read.ok_or_else(|| {
            let problems = reader.finish();
            let problem = problems.first().map_or("invalid", |p| &p.message);
            format!("${{{reference}}}: {problem}")
        })
    }
}

impl<T: Format> Format for Templated<T> {
    fn shape() -> Shape {
        Shape::Templated(Box::new(T::shape()))
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let Value::String(source) = json else {
            return T::read(json, reader).map(Self::Is);
        };
        match Text::parse(source) {
            Ok(text) => match text.as_reference() {
                Some(reference) => {
                    reader.uses(Use::Reads(reference.clone()));
                    Some(Self::From(reference.clone()))
                }
                // Not a reference at all: say what the value itself should have been.
                None => T::read(json, reader).map(Self::Is),
            },
            Err(e) => {
                reader.problem(e);
                None
            }
        }
    }
    fn write(&self) -> Value {
        match self {
            Self::Is(value) => value.write(),
            Self::From(reference) => Value::from(format!("${{{reference}}}")),
        }
    }
}

/// Any JSON value, whose strings may contain `${...}`.
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    /// `null`, `true`, `false` or a number.
    Plain(Value),
    /// A string.
    Text(Text),
    /// A list.
    List(Vec<Data>),
    /// An object.
    Object(IndexMap<String, Data>),
}

impl Format for Data {
    fn shape() -> Shape {
        Shape::Data
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        match json {
            Value::String(_) => Text::read(json, reader).map(Self::Text),
            Value::Array(_) => Vec::read(json, reader).map(Self::List),
            Value::Object(_) => IndexMap::read(json, reader).map(Self::Object),
            plain => Some(Self::Plain(plain.clone())),
        }
    }
    fn write(&self) -> Value {
        match self {
            Self::Plain(value) => value.clone(),
            Self::Text(text) => text.write(),
            Self::List(items) => items.write(),
            Self::Object(entries) => entries.write(),
        }
    }
}

/// How to find elements: a CSS or `xpath=` selector, or several to try in order (SEL-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector(pub Vec<Text>);

impl Format for Selector {
    fn shape() -> Shape {
        Shape::Selector
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let selectors = match json {
            Value::String(_) => vec![Text::read(json, reader)?],
            Value::Array(_) => Vec::<Text>::read(json, reader)?,
            _ => {
                reader.wrong_type("a selector or a list of them", json);
                return None;
            }
        };
        if selectors.is_empty() || selectors.iter().any(|s| s.to_string().trim().is_empty()) {
            reader.problem("a selector cannot be empty");
            return None;
        }
        for (i, selector) in selectors.iter().enumerate() {
            // One with references is only known when the bot runs.
            if selector.references().next().is_none()
                && let Err(e) = Query::parse(&selector.to_string())
            {
                match json {
                    Value::Array(_) => reader.item(i, |r| r.problem(e)),
                    _ => reader.problem(e),
                }
            }
        }
        Some(Self(selectors))
    }
    fn write(&self) -> Value {
        match self.0.as_slice() {
            [one] => one.write(),
            several => several.iter().map(Text::write).collect(),
        }
    }
}

/// Files that the bot was given or has saved (STP-13). It cannot name others, so each is a
/// reference and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files(pub Vec<Reference>);

impl Files {
    fn read_one(json: &Value, reader: &mut Reader) -> Option<Reference> {
        let text = Text::read(json, reader)?;
        match text.as_reference() {
            Some(reference @ (Reference::Input(_) | Reference::Row(_) | Reference::Var(_))) => {
                if let Reference::Input(name) = reference {
                    reader.uses(Use::Uploads(name.clone()));
                }
                Some(reference.clone())
            }
            _ => {
                reader.problem(
                    "expected one ${input.NAME}, ${row.NAME} or ${var.NAME} and nothing else, \
                     since a bot cannot name a file itself",
                );
                None
            }
        }
    }
}

impl Format for Files {
    fn shape() -> Shape {
        Shape::Files
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let Value::Array(items) = json else {
            return Self::read_one(json, reader).map(|file| Self(vec![file]));
        };
        if items.is_empty() {
            reader.problem("there must be a file");
            return None;
        }
        // Read every item before giving up, so each one's problems are reported.
        let files: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(i, item)| reader.item(i, |r| Self::read_one(item, r)))
            .collect();
        files.into_iter().collect::<Option<_>>().map(Self)
    }
    fn write(&self) -> Value {
        let write = |file: &Reference| Value::from(format!("${{{file}}}"));
        match self.0.as_slice() {
            [one] => write(one),
            several => several.iter().map(write).collect(),
        }
    }
}

/// JavaScript, taken as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaScript(pub String);

impl Format for JavaScript {
    fn shape() -> Shape {
        Shape::String(StringKind::JavaScript)
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        String::read(json, reader).map(Self)
    }
    fn write(&self) -> Value {
        Value::from(self.0.as_str())
    }
}

/// A regular expression, taken as written.
#[derive(Debug, Clone)]
pub struct Pattern(pub Regex);

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_str() == other.0.as_str()
    }
}

impl Format for Pattern {
    fn shape() -> Shape {
        Shape::String(StringKind::Regex)
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let source = String::read(json, reader)?;
        Regex::new(&source)
            .map(Self)
            .map_err(|e| reader.problem(format!("not a regular expression: {e}")))
            .ok()
    }
    fn write(&self) -> Value {
        Value::from(self.0.as_str())
    }
}

/// A step's name in logs, breakpoints and errors (BOT-3).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StepId(pub String);

impl Format for StepId {
    fn shape() -> Shape {
        Shape::String(StringKind::Matching(
            "^[a-z][a-z0-9_-]*$",
            "a lowercase letter, then lowercase letters, digits, _ or -",
        ))
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let id = String::read(json, reader)?;
        let valid = id.starts_with(|c: char| c.is_ascii_lowercase())
            && id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        if !valid {
            reader.wrong_type(
                "a lowercase letter, then lowercase letters, digits, _ or -",
                json,
            );
            return None;
        }
        Some(Self(id))
    }
    fn write(&self) -> Value {
        Value::from(self.0.as_str())
    }
}

/// Where a step puts a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `row.NAME`: a field of the current row.
    Row(String),
    /// `var.NAME`: a variable.
    Var(String),
}

impl Format for Target {
    fn shape() -> Shape {
        Shape::String(StringKind::Matching(
            r"^(row|var)\.[^\s${}.]+$",
            "row.NAME or var.NAME",
        ))
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        match String::read(json, reader)?.split_once('.') {
            Some(("row", name)) if is_name(name) => {
                reader.uses(Use::FillsField(name.to_owned()));
                Some(Self::Row(name.to_owned()))
            }
            Some(("var", name)) if is_name(name) => {
                reader.uses(Use::SetsVariable(name.to_owned()));
                Some(Self::Var(name.to_owned()))
            }
            _ => {
                reader.wrong_type("row.NAME or var.NAME", json);
                None
            }
        }
    }
    fn write(&self) -> Value {
        Value::from(match self {
            Self::Row(name) => format!("row.{name}"),
            Self::Var(name) => format!("var.{name}"),
        })
    }
}

/// How many iterations of a loop may run at the same time (RUN-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parallel(u32);

impl Parallel {
    const MOST: u32 = 16;

    pub fn get(self) -> u32 {
        self.0
    }
}

impl Format for Parallel {
    fn shape() -> Shape {
        Shape::Integer {
            min: 1,
            max: Self::MOST,
        }
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let number = json.as_u64().and_then(|n| u32::try_from(n).ok());
        let number = number.filter(|n| (1..=Self::MOST).contains(n));
        if number.is_none() {
            reader.wrong_type(&format!("a whole number from 1 to {}", Self::MOST), json);
        }
        number.map(Self)
    }
    fn write(&self) -> Value {
        self.0.into()
    }
}

/// What to read from an element (STP-3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Get {
    /// The text a person sees, trimmed.
    Text,
    /// The HTML inside.
    Html,
    /// A form control's value.
    Value,
    /// `attr:NAME`: an attribute.
    Attr(String),
    /// `css:NAME`: a computed style property.
    Css(String),
    /// How many elements match.
    Count,
    /// Whether an element matches.
    Exists,
    /// The texts that stand directly in the element, as a list (STP-19).
    TextNodes,
    /// The text from the element up to another.
    Range,
}

impl Format for Get {
    fn shape() -> Shape {
        Shape::String(StringKind::Matching(
            r"^(text|html|value|count|exists|text_nodes|range|attr:\S+|css:\S+)$",
            "text, html, value, count, exists, text_nodes, range, attr:NAME or css:NAME",
        ))
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let source = String::read(json, reader)?;
        let named = |name: &str| !name.is_empty() && !name.contains(char::is_whitespace);
        match (source.as_str(), source.split_once(':')) {
            ("text", _) => Some(Self::Text),
            ("html", _) => Some(Self::Html),
            ("value", _) => Some(Self::Value),
            ("count", _) => Some(Self::Count),
            ("exists", _) => Some(Self::Exists),
            ("text_nodes", _) => Some(Self::TextNodes),
            ("range", _) => Some(Self::Range),
            (_, Some(("attr", name))) if named(name) => Some(Self::Attr(name.to_owned())),
            (_, Some(("css", name))) if named(name) => Some(Self::Css(name.to_owned())),
            _ => {
                reader.wrong_type(
                    "text, html, value, count, exists, text_nodes, range, attr:NAME or css:NAME",
                    json,
                );
                None
            }
        }
    }
    fn write(&self) -> Value {
        match self {
            Self::Text => "text".into(),
            Self::Html => "html".into(),
            Self::Value => "value".into(),
            Self::Count => "count".into(),
            Self::Exists => "exists".into(),
            Self::TextNodes => "text_nodes".into(),
            Self::Range => "range".into(),
            Self::Attr(name) => format!("attr:{name}").into(),
            Self::Css(name) => format!("css:{name}").into(),
        }
    }
}
