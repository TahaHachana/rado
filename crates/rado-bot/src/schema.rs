//! The JSON Schema of the format, made from its definitions (BOT-6).

use serde_json::{Map, Value, json};

use crate::bot::{Bot, FORMAT_VERSION};
use crate::format::{KeyDef, ObjectDef, Shape, StringKind};
use crate::step::{Action, StepCommon};

/// A string that is one `${...}` reference.
const REFERENCE: &str = r"^\$\{[^{}]+\}$";

/// The JSON Schema (draft 2020-12) of a bot. It cannot say everything
/// [`Bot::parse`](crate::Bot::parse) checks, such as that ids are unique.
pub fn schema() -> Value {
    let mut defs = Map::new();
    let mut schema = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "rado bot",
    });
    let bot = object(Bot::def(), &mut defs);
    schema.as_object_mut().unwrap().extend(bot);
    schema["properties"]["rado"] = json!({
        "description": schema["properties"]["rado"]["description"],
        "const": FORMAT_VERSION,
    });
    schema["$defs"] = Value::Object(defs);
    schema
}

fn object(def: ObjectDef, defs: &mut Map<String, Value>) -> Map<String, Value> {
    let required: Vec<_> = def.keys.iter().filter(|k| k.required).collect();
    let required: Vec<_> = required.iter().map(|k| k.name.clone()).collect();
    let mut schema = Map::new();
    schema.insert("description".into(), def.help.into());
    schema.insert("type".into(), "object".into());
    schema.insert("required".into(), required.into());
    let mut properties = Map::new();
    for key in def.keys {
        properties.insert(key.name.clone(), property(key, defs));
    }
    schema.insert("properties".into(), properties.into());
    schema.insert("additionalProperties".into(), false.into());
    if !def.one_of.is_empty() {
        let one_of: Vec<_> = def
            .one_of
            .iter()
            .map(|key| json!({ "required": [key] }))
            .collect();
        schema.insert("oneOf".into(), one_of.into());
    }
    schema
}

fn property(key: KeyDef, defs: &mut Map<String, Value>) -> Value {
    let mut schema = shape(&key.shape, defs);
    schema["description"] = key.help.into();
    if let Some(default) = key.default {
        schema["default"] = default;
    }
    schema
}

fn shape(shape_of: &Shape, defs: &mut Map<String, Value>) -> Value {
    match shape_of {
        Shape::Json | Shape::Data => json!({}),
        Shape::Text => json!({ "type": "string" }),
        Shape::String(StringKind::Matching(pattern, _)) => {
            json!({ "type": "string", "pattern": pattern })
        }
        Shape::String(StringKind::Regex) => json!({ "type": "string", "format": "regex" }),
        Shape::String(_) => json!({ "type": "string" }),
        Shape::Integer { min, max } => {
            json!({ "type": "integer", "minimum": min, "maximum": max })
        }
        Shape::Boolean => json!({ "type": "boolean" }),
        Shape::Templated(inner) => json!({
            "anyOf": [shape(inner, defs), { "type": "string", "pattern": REFERENCE }],
        }),
        Shape::Selector => {
            let selector = json!({ "type": "string", "pattern": r"\S" });
            json!({ "anyOf": [selector, { "type": "array", "items": selector, "minItems": 1 }] })
        }
        Shape::Files => {
            let file =
                json!({ "type": "string", "pattern": r"^\$\{(input|row|var)\.[^\s${}.]+\}$" });
            json!({ "anyOf": [file, { "type": "array", "items": file, "minItems": 1 }] })
        }
        Shape::Words(words) => {
            let words: Vec<_> = words
                .iter()
                .map(|w| json!({ "const": w.name, "description": w.help }))
                .collect();
            json!({ "oneOf": words })
        }
        Shape::List(item) => json!({ "type": "array", "items": shape(item, defs) }),
        Shape::Pair(a, b) => json!({
            "type": "array",
            "prefixItems": [shape(a, defs), shape(b, defs)],
            "minItems": 2,
            "maxItems": 2,
        }),
        Shape::Map(value) => {
            json!({ "type": "object", "additionalProperties": shape(value, defs) })
        }
        Shape::Object(def) => {
            let def = def();
            define(def.name, defs, |defs| object(def, defs).into())
        }
        Shape::Tagged(name, variants) => define(name, defs, |defs| {
            let forms: Vec<_> = variants()
                .into_iter()
                .map(|variant| match variant.shape {
                    None => json!({ "const": variant.name, "description": variant.help }),
                    Some(value) => json!({
                        "description": variant.help,
                        "type": "object",
                        "required": [variant.name],
                        "properties": { variant.name: shape(&value, defs) },
                        "additionalProperties": false,
                    }),
                })
                .collect();
            json!({ "oneOf": forms })
        }),
        Shape::Step => define("Step", defs, |defs| {
            let steps: Vec<_> = Action::defs().into_iter().map(|d| step(d, defs)).collect();
            json!({
                "type": "object",
                "required": ["id", "do"],
                "properties": { "do": { "enum": Action::defs().iter().map(|d| d.name).collect::<Vec<_>>() } },
                "oneOf": steps,
            })
        }),
    }
}

/// The schema of one step type, with the keys every step has.
fn step(def: ObjectDef, defs: &mut Map<String, Value>) -> Value {
    let name = def.name;
    let mut common = StepCommon::def().keys;
    let mut keys = vec![common.remove(0)];
    keys.extend(def.keys);
    keys.extend(common);
    let mut schema = object(ObjectDef { keys, ..def }, defs);
    schema["properties"]["do"] = json!({ "const": name });
    schema["required"].as_array_mut().unwrap().push("do".into());
    define(&format!("step.{name}"), defs, |_| schema.into())
}

/// Puts a schema in `$defs`, once, and returns a reference to it.
fn define(
    name: &str,
    defs: &mut Map<String, Value>,
    schema: impl FnOnce(&mut Map<String, Value>) -> Value,
) -> Value {
    if !defs.contains_key(name) {
        // Taken before the schema is made, since it may refer to itself.
        defs.insert(name.to_owned(), Value::Null);
        let schema = schema(defs);
        defs.insert(name.to_owned(), schema);
    }
    json!({ "$ref": format!("#/$defs/{name}") })
}
