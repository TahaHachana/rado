//! The bot itself: its settings, inputs and output.

use std::num::NonZeroU32;

use indexmap::IndexMap;
use serde_json::Value;

use crate::format::Format;
use crate::reader::{Problem, Reader};
use crate::step::Step;
use crate::value::{JavaScript, Text};

/// The version of the format this crate reads and writes.
pub const FORMAT_VERSION: u32 = 1;

object! {
    /// A bot: what it takes, what it outputs, and the steps it runs.
    pub struct Bot {
        /// The version of the bot format.
        rado: u32,
        /// The bot's name.
        name: String,
        /// Values given to the bot when it runs, by name.
        inputs: IndexMap<String, Input> = IndexMap::new(),
        /// The fields of the rows the bot outputs, by name.
        output: IndexMap<String, Field> = IndexMap::new(),
        /// How the bot's browser behaves.
        settings: Settings = Settings::default(),
        /// What the bot does, in order.
        steps: Vec<Step>,
    }
}

impl Bot {
    /// Reads a bot, or reports everything wrong with it, in the order of the file.
    pub fn parse(source: &str) -> Result<Self, Vec<Problem>> {
        let (json, mut reader) = open(source)?;
        let bot = Self::read(&json, &mut reader);
        reader.check_uses(&json);
        let problems = reader.finish();
        match bot {
            Some(bot) if problems.is_empty() => Ok(bot),
            _ => Err(problems),
        }
    }

    /// What this bot does for nothing in all likelihood, though it is valid (VAL-4). `source` is
    /// what it was read from, for the positions.
    pub fn warnings(&self, source: &str) -> Vec<Problem> {
        crate::advice::warnings(&self.to_json(), source)
    }

    /// The bot's file in canonical form.
    pub fn to_text(&self) -> String {
        crate::text::write(&self.to_json())
    }

    /// The bot as JSON, with everything at its default left out.
    pub fn to_json(&self) -> Value {
        self.write()
    }
}

/// Reads the JSON of a bot or flow, and looks at the version of the format.
pub(crate) fn open(source: &str) -> Result<(Value, Reader), Vec<Problem>> {
    let json: Value = serde_json::from_str(source).map_err(|e| {
        vec![Problem {
            path: String::new(),
            message: format!("not valid JSON: {e}"),
            suggestion: None,
            position: Some((e.line(), e.column())),
        }]
    })?;
    let mut reader = Reader::new(source);
    // Another version may differ in any way, so nothing else in the file is judged by the
    // rules of this one.
    if let Some(version) = json.get("rado")
        && version.as_u64() != Some(FORMAT_VERSION.into())
    {
        reader.key("rado", |r| {
            r.problem(format!(
                "format version {version} is not supported; expected {FORMAT_VERSION}"
            ))
        });
        return Err(reader.finish());
    }
    Ok((json, reader))
}

words! {
    /// The type of an input or output field.
    pub enum Type {
        /// Text.
        String = "string",
        /// A whole number.
        Integer = "integer",
        /// A number.
        Number = "number",
        /// true or false.
        Boolean = "boolean",
        /// A date and time.
        Datetime = "datetime",
        /// An absolute URL.
        Url = "url",
        /// A file.
        File = "file",
        /// A list. `items` says of what.
        List = "list",
        /// An object. `fields` says with which fields.
        Object = "object",
    }
}

object! {
    /// A value given to the bot when it runs.
    pub struct Input {
        /// Its type.
        r#type: Type,
        /// What a list holds.
        items: Option<Box<Field>> = None,
        /// The fields of an object, by name.
        fields: IndexMap<String, Field> = IndexMap::new(),
        /// The value when none is given.
        default: Option<Value> = None,
        /// Refuse to run without it.
        required: bool = false,
        /// Hide the value in output, errors and traces.
        secret: bool = false,
    }
    check Input::check
}

impl Input {
    fn check(&self, reader: &mut Reader) {
        check_type(self.r#type, self.items.as_deref(), &self.fields, reader);
        if let Some(default) = &self.default {
            let field = Field {
                r#type: self.r#type,
                items: self.items.clone(),
                fields: self.fields.clone(),
                required: false,
            };
            reader.key("default", |r| field.check_value(default, r));
            if self.secret {
                let message = "a secret cannot have a default, since the bot's file is not secret";
                reader.key("default", |r| r.problem(message));
            }
        }
    }
}

object! {
    /// A field of an output row, or of a list or object.
    pub struct Field {
        /// Its type.
        r#type: Type,
        /// What a list holds.
        items: Option<Box<Field>> = None,
        /// The fields of an object, by name.
        fields: IndexMap<String, Field> = IndexMap::new(),
        /// Refuse to output a row without it.
        required: bool = false,
    }
    check Field::check
}

impl Field {
    /// A field of a type that needs nothing more.
    pub(crate) fn of(r#type: Type) -> Self {
        Self {
            r#type,
            items: None,
            fields: IndexMap::new(),
            required: false,
        }
    }

    fn check(&self, reader: &mut Reader) {
        check_type(self.r#type, self.items.as_deref(), &self.fields, reader);
    }

    /// Reports unless `value`, written in the bot, has this type.
    fn check_value(&self, value: &Value, reader: &mut Reader) {
        let (fits, expected) = match self.r#type {
            Type::String => (value.is_string(), "a string"),
            Type::Integer => (value.is_i64() || value.is_u64(), "a whole number"),
            Type::Number => (value.is_number(), "a number"),
            Type::Boolean => (value.is_boolean(), "true or false"),
            Type::Datetime => (value.is_string(), "a date and time, as a string"),
            Type::Url => (value.is_string(), "a URL, as a string"),
            Type::File => (value.is_string(), "a file path, as a string"),
            Type::List => (value.is_array(), "a list"),
            Type::Object => (value.is_object(), "an object"),
        };
        if !fits {
            reader.wrong_type(expected, value);
        }
        if let (Value::Array(values), Some(items)) = (value, &self.items) {
            for (i, value) in values.iter().enumerate() {
                reader.item(i, |r| items.check_value(value, r));
            }
        }
        if let Value::Object(values) = value {
            let known: Vec<_> = self.fields.keys().cloned().collect();
            for (name, value) in values {
                match self.fields.get(name) {
                    Some(field) => reader.key(name, |r| field.check_value(value, r)),
                    None => reader.key(name, |r| r.unknown("field", &name[..].into(), &known)),
                }
            }
        }
    }
}

/// Reports a list without `items`, an object without `fields`, and either on another type.
pub(crate) fn check_type(
    r#type: Type,
    items: Option<&Field>,
    fields: &IndexMap<String, Field>,
    reader: &mut Reader,
) {
    let has = [
        ("items", Type::List, "list", items.is_some()),
        ("fields", Type::Object, "object", !fields.is_empty()),
    ];
    for (key, needs, name, given) in has {
        if r#type == needs && !given {
            reader.problem(format!("type {name:?} needs {key:?}"));
        }
        if r#type != needs && given {
            reader.key(key, |r| r.problem(format!("only for type {name:?}")));
        }
    }
}

object! {
    /// How the bot's browser behaves.
    pub struct Settings {
        /// The size of the page.
        viewport: Viewport = Viewport::default(),
        /// The browser's user agent; Chrome's own when left out.
        user_agent: Option<Text> = None,
        /// The language, such as `fr-FR`; the system's when left out.
        locale: Option<Text> = None,
        /// Headers added to every request.
        headers: IndexMap<String, Text> = IndexMap::new(),
        /// Milliseconds a step waits for what it needs.
        timeout: u32 = 10_000,
        /// Milliseconds a navigation may take.
        navigation_timeout: u32 = 30_000,
        /// Milliseconds between two navigations or downloads from the same site.
        delay: u32 = 0,
        /// What it means to the bot if the `robots.txt` of a site asks bots not to open a page.
        robots: Robots = Robots::Warn,
        /// Requests not to make.
        block: Block = Block::default(),
        /// JavaScript to run in every page before its own scripts.
        init_script: Option<JavaScript> = None,
        /// A proxy for all requests, such as `http://proxy:3128`.
        proxy: Option<Text> = None,
    }
}

words! {
    /// What the `robots.txt` of a site means to a bot.
    pub enum Robots {
        /// Tell once for each site, and go on.
        Warn = "warn",
        /// Fail instead of opening such a page.
        Obey = "obey",
        /// Do not read it.
        Ignore = "ignore",
    }
}

impl Default for Settings {
    fn default() -> Self {
        all_defaults(Self::read_keys)
    }
}

object! {
    /// The size of the page, in CSS pixels.
    pub struct Viewport {
        /// The width.
        width: NonZeroU32 = NonZeroU32::new(1280).unwrap(),
        /// The height.
        height: NonZeroU32 = NonZeroU32::new(720).unwrap(),
    }
}

impl Default for Viewport {
    fn default() -> Self {
        all_defaults(Self::read_keys)
    }
}

object! {
    /// Requests not to make, to save time and traffic.
    pub struct Block {
        /// URLs. `*` stands for anything within a path segment, `**` for anything.
        urls: Vec<String> = Vec::new(),
        /// Kinds of resource.
        types: Vec<ResourceType> = Vec::new(),
    }
}

impl Default for Block {
    fn default() -> Self {
        all_defaults(Self::read_keys)
    }
}

/// An object none of whose keys is required, with none given.
fn all_defaults<T>(read_keys: fn(&serde_json::Map<String, Value>, &mut Reader) -> Option<T>) -> T {
    read_keys(&serde_json::Map::new(), &mut Reader::new("{}")).expect("every key has a default")
}

words! {
    /// A kind of resource a page loads.
    pub enum ResourceType {
        /// Images.
        Image = "image",
        /// Audio and video.
        Media = "media",
        /// Fonts.
        Font = "font",
        /// CSS files.
        Stylesheet = "stylesheet",
        /// JavaScript files.
        Script = "script",
    }
}
