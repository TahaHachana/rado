//! What every part of the format can do: describe itself, be read from JSON and be written back.

use std::num::NonZeroU32;

use indexmap::IndexMap;
use serde_json::Value;

use crate::reader::Reader;

/// A part of the bot format.
pub trait Format: Sized {
    /// What JSON it accepts.
    fn shape() -> Shape;

    /// Reads it, telling `reader` about every problem. `None` when there was one.
    fn read(json: &Value, reader: &mut Reader) -> Option<Self>;

    /// Writes it in canonical form: keys at their default are left out.
    fn write(&self) -> Value;
}

/// The JSON that part of the format accepts.
#[derive(Debug, Clone)]
pub enum Shape {
    /// Any JSON value, taken as written.
    Json,
    /// Any JSON value. Strings in it may contain `${...}`.
    Data,
    /// A string that may contain `${...}`.
    Text,
    /// An address, which is such a string and not empty.
    Address,
    /// A string taken as written.
    String(StringKind),
    /// A whole number from `min` to `max`.
    Integer { min: u32, max: u32 },
    /// `true` or `false`.
    Boolean,
    /// The shape inside, or a string that is one `${...}` reference to such a value.
    Templated(Box<Shape>),
    /// A string that may contain `${...}`, or a list of them.
    Selector,
    /// A string that is one `${...}` reference to a file, or a list of them.
    Files,
    /// One of these words.
    Words(Vec<WordDef>),
    /// A list.
    List(Box<Shape>),
    /// A list of exactly two.
    Pair(Box<Shape>, Box<Shape>),
    /// An object whose keys are names the bot chooses.
    Map(Box<Shape>),
    /// An object with these keys. A function, since objects can contain themselves.
    Object(fn() -> ObjectDef),
    /// A word, or an object with exactly one of these keys. A function, as for `Object`.
    Tagged(&'static str, fn() -> Vec<VariantDef>),
    /// A step: an object with the keys of [`StepCommon`](crate::StepCommon) and those of the
    /// step type that `do` names, as listed by [`Action::defs`](crate::Action::defs).
    Step,
    /// A stage of a flow: the same with [`StageCommon`](crate::stage::StageCommon) and
    /// [`Work::defs`](crate::stage::Work::defs).
    Stage,
    /// One of two shapes that look different.
    Either(Box<Shape>, Box<Shape>),
}

/// What a [`Shape::String`] holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringKind {
    /// Anything.
    Any,
    /// JavaScript.
    JavaScript,
    /// A regular expression.
    Regex,
    /// A string that matches this regular expression, described by the text.
    Matching(&'static str, &'static str),
}

/// The definition of an object.
#[derive(Debug, Clone)]
pub struct ObjectDef {
    /// Its name: a step type as in `do`, or the Rust type.
    pub name: &'static str,
    /// What it is, in a sentence or two.
    pub help: String,
    /// Its keys, in canonical order.
    pub keys: Vec<KeyDef>,
    /// Exactly one of these keys must be given, unless empty.
    pub one_of: Vec<String>,
}

/// The definition of a key of an object.
#[derive(Debug, Clone)]
pub struct KeyDef {
    /// The key.
    pub name: String,
    /// What it means.
    pub help: String,
    /// What it accepts.
    pub shape: Shape,
    /// Whether it must be given.
    pub required: bool,
    /// What it is when left out; `None` when it is required or then has no value.
    pub default: Option<Value>,
}

/// One form of a [`Shape::Tagged`].
#[derive(Debug, Clone)]
pub struct VariantDef {
    /// The word, or the object's only key.
    pub name: &'static str,
    /// What it means.
    pub help: String,
    /// The value of the key; `None` for a form written as just the word.
    pub shape: Option<Shape>,
}

/// One of the words a [`Shape::Words`] accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordDef {
    /// The word.
    pub name: &'static str,
    /// What it means.
    pub help: String,
}

/// The key a Rust field stands for: `skip_last` is `skipLast`, `r#for` is `for`.
pub(crate) fn key_name(field: &str) -> String {
    let mut name = String::new();
    let mut upper = false;
    for c in field.trim_start_matches("r#").chars() {
        if c == '_' {
            upper = true;
        } else if std::mem::take(&mut upper) {
            name.push(c.to_ascii_uppercase());
        } else {
            name.push(c);
        }
    }
    name
}

/// Help text from doc comments.
pub(crate) fn help(lines: &[&str]) -> String {
    let lines: Vec<_> = lines.iter().map(|l| l.trim()).collect();
    lines.join(" ")
}

impl Format for Value {
    fn shape() -> Shape {
        Shape::Json
    }
    fn read(json: &Value, _reader: &mut Reader) -> Option<Self> {
        Some(json.clone())
    }
    fn write(&self) -> Value {
        self.clone()
    }
}

impl Format for bool {
    fn shape() -> Shape {
        Shape::Boolean
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let value = json.as_bool();
        if value.is_none() {
            reader.wrong_type("true or false", json);
        }
        value
    }
    fn write(&self) -> Value {
        Value::Bool(*self)
    }
}

impl Format for u32 {
    fn shape() -> Shape {
        Shape::Integer {
            min: 0,
            max: u32::MAX,
        }
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let value = json.as_u64().and_then(|n| n.try_into().ok());
        if value.is_none() {
            reader.wrong_type("a whole number, 0 or more", json);
        }
        value
    }
    fn write(&self) -> Value {
        Value::from(*self)
    }
}

impl Format for NonZeroU32 {
    fn shape() -> Shape {
        Shape::Integer {
            min: 1,
            max: u32::MAX,
        }
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let value = json
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .and_then(NonZeroU32::new);
        if value.is_none() {
            reader.wrong_type("a whole number, 1 or more", json);
        }
        value
    }
    fn write(&self) -> Value {
        Value::from(self.get())
    }
}

impl Format for String {
    fn shape() -> Shape {
        Shape::String(StringKind::Any)
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let value = json.as_str().map(str::to_owned);
        if value.is_none() {
            reader.wrong_type("a string", json);
        }
        value
    }
    fn write(&self) -> Value {
        Value::from(self.as_str())
    }
}

/// A key that can be left out. It cannot be `null`.
impl<T: Format> Format for Option<T> {
    fn shape() -> Shape {
        T::shape()
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        T::read(json, reader).map(Some)
    }
    fn write(&self) -> Value {
        self.as_ref().map_or(Value::Null, T::write)
    }
}

impl<T: Format> Format for Box<T> {
    fn shape() -> Shape {
        T::shape()
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        T::read(json, reader).map(Box::new)
    }
    fn write(&self) -> Value {
        T::write(self)
    }
}

impl<T: Format> Format for Vec<T> {
    fn shape() -> Shape {
        Shape::List(Box::new(T::shape()))
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let Some(items) = json.as_array() else {
            reader.wrong_type("a list", json);
            return None;
        };
        // Read every item before giving up, so each one's problems are reported.
        let items: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(i, item)| reader.item(i, |r| T::read(item, r)))
            .collect();
        items.into_iter().collect()
    }
    fn write(&self) -> Value {
        self.iter().map(T::write).collect()
    }
}

impl<A: Format, B: Format> Format for (A, B) {
    fn shape() -> Shape {
        Shape::Pair(Box::new(A::shape()), Box::new(B::shape()))
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let Some([a, b]) = json.as_array().map(Vec::as_slice) else {
            reader.wrong_type("a list of two", json);
            return None;
        };
        let a = reader.item(0, |r| A::read(a, r));
        let b = reader.item(1, |r| B::read(b, r));
        Some((a?, b?))
    }
    fn write(&self) -> Value {
        Value::Array(vec![self.0.write(), self.1.write()])
    }
}

impl<T: Format> Format for IndexMap<String, T> {
    fn shape() -> Shape {
        Shape::Map(Box::new(T::shape()))
    }
    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let entries: Vec<_> = reader
            .object(json)?
            .iter()
            .map(|(key, value)| Some((key.clone(), reader.key(key, |r| T::read(value, r))?)))
            .collect();
        entries.into_iter().collect()
    }
    fn write(&self) -> Value {
        Value::Object(self.iter().map(|(k, v)| (k.clone(), v.write())).collect())
    }
}
