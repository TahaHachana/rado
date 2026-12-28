//! Describes the bot format to the page, which makes its forms from this (ARC-2, EDT-3).

use rado_bot::stage::{StageCommon, Work};
use rado_bot::{Action, Bot, Flow, KeyDef, ObjectDef, Shape, StepCommon, StringKind};
use serde_json::{Map, Value, json};

/// The keys of a flow and its stages, in the same form as those of a bot.
pub fn describe_flow() -> Value {
    let mut named = Map::new();
    let flow = keys(Flow::def().keys, &mut named);
    let common = keys(StageCommon::def().keys, &mut named);
    let stages = Work::defs().into_iter().map(|def| {
        let name = def.name;
        let mut stage = object(def, &mut named);
        stage["canBeFirst"] = Work::can_be_first(name).into();
        stage["mustBeFirst"] = Work::must_be_first(name).into();
        stage
    });
    let stages: Vec<_> = stages.collect();
    json!({ "list": "stages", "bot": flow, "common": common, "steps": stages, "named": named })
}

/// The keys of a bot and its steps, with the objects in them by name.
pub fn describe() -> Value {
    let mut named = Map::new();
    let bot = keys(Bot::def().keys, &mut named);
    let common = keys(StepCommon::def().keys, &mut named);
    let steps: Vec<_> = Action::defs()
        .into_iter()
        .map(|def| object(def, &mut named))
        .collect();
    json!({ "list": "steps", "bot": bot, "common": common, "steps": steps, "named": named })
}

fn object(def: ObjectDef, named: &mut Map<String, Value>) -> Value {
    json!({
        "name": def.name,
        "help": def.help,
        "keys": keys(def.keys, named),
        "oneOf": def.one_of,
    })
}

fn keys(keys: Vec<KeyDef>, named: &mut Map<String, Value>) -> Value {
    let keys = keys.into_iter().map(|key| {
        json!({
            "name": key.name,
            "help": key.help,
            "shape": shape(&key.shape, named),
            "required": key.required,
            "default": key.default,
        })
    });
    keys.collect()
}

fn shape(of: &Shape, named: &mut Map<String, Value>) -> Value {
    let word = |name: &str, help: &str| json!({ "name": name, "help": help });
    match of {
        Shape::Json => json!({ "is": "json" }),
        Shape::Data => json!({ "is": "data" }),
        Shape::Text | Shape::Address | Shape::String(StringKind::Any) => json!({ "is": "text" }),
        Shape::String(StringKind::JavaScript) => json!({ "is": "code" }),
        Shape::String(StringKind::Regex) => {
            json!({ "is": "text", "hint": "A regular expression." })
        }
        Shape::String(StringKind::Matching(_, hint)) => {
            json!({ "is": "text", "hint": format!("Written as {hint}.") })
        }
        Shape::Integer { min, max } => json!({ "is": "integer", "min": min, "max": max }),
        Shape::Boolean => json!({ "is": "boolean" }),
        Shape::Templated(inner) => json!({ "is": "templated", "of": shape(inner, named) }),
        Shape::Selector => json!({ "is": "selector" }),
        Shape::Files => json!({ "is": "files" }),
        Shape::Words(words) => {
            let words: Vec<_> = words.iter().map(|w| word(w.name, &w.help)).collect();
            json!({ "is": "words", "words": words })
        }
        Shape::List(item) => json!({ "is": "list", "of": shape(item, named) }),
        Shape::Pair(a, b) => json!({ "is": "pair", "of": [shape(a, named), shape(b, named)] }),
        Shape::Map(value) => json!({ "is": "map", "of": shape(value, named) }),
        Shape::Object(def) => {
            let def = def();
            let name = def.name;
            name_it(name, named, |named| object(def, named));
            json!({ "is": "object", "name": name })
        }
        Shape::Tagged(name, variants) => {
            name_it(name, named, |named| {
                let variants = variants().into_iter().map(|variant| {
                    let mut described = word(variant.name, &variant.help);
                    if let Some(value) = &variant.shape {
                        described["shape"] = shape(value, named);
                    }
                    described
                });
                json!({ "variants": variants.collect::<Vec<_>>() })
            });
            json!({ "is": "tagged", "name": name })
        }
        Shape::Step => json!({ "is": "step" }),
        Shape::Stage => json!({ "is": "stage" }),
        Shape::Either(a, b) => {
            json!({ "is": "either", "of": [shape(a, named), shape(b, named)] })
        }
    }
}

/// Describes something under its name, once.
fn name_it(
    name: &str,
    named: &mut Map<String, Value>,
    describe: impl FnOnce(&mut Map<String, Value>) -> Value,
) {
    if !named.contains_key(name) {
        // Taken before it is described, since it may contain itself.
        named.insert(name.to_owned(), Value::Null);
        let described = describe(named);
        named.insert(name.to_owned(), described);
    }
}
