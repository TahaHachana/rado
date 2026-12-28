//! Documentation of the step types, made from their definitions (AGT-2).

use serde_json::{Value, json};

use crate::format::{KeyDef, ObjectDef, Shape, StringKind};
use crate::stage::{StageCommon, Work};
use crate::step::{Action, StepCommon};

/// Every step type's name and what it does.
pub fn step_list() -> Value {
    list(Action::defs())
}

/// The same for the stages of flows.
pub fn stage_list() -> Value {
    list(Work::defs())
}

fn list(defs: Vec<ObjectDef>) -> Value {
    let named = |def: ObjectDef| json!({ "name": def.name, "help": def.help });
    defs.into_iter().map(named).collect()
}

/// Everything about one step type: its keys, those every step has, and the `types` that these
/// mention, each with its own keys or forms. `None` when there is no such step type.
pub fn step_docs(name: &str) -> Option<Value> {
    docs(name, Action::defs(), StepCommon::def().keys)
}

/// The same for a stage of a flow.
pub fn stage_docs(name: &str) -> Option<Value> {
    docs(name, Work::defs(), StageCommon::def().keys)
}

fn docs(name: &str, defs: Vec<ObjectDef>, common: Vec<KeyDef>) -> Option<Value> {
    let def = defs.into_iter().find(|def| def.name == name)?;
    let mut types = Vec::new();
    for key in def.keys.iter().chain(&common) {
        add_types(&key.shape, &mut types);
    }
    let mut docs = json!({
        "name": def.name,
        "help": def.help,
        "keys": keys(&def.keys),
        "commonKeys": keys(&common),
        "types": types,
    });
    if !def.one_of.is_empty() {
        docs["exactlyOneOf"] = def.one_of.into();
    }
    Some(docs)
}

fn keys(keys: &[KeyDef]) -> Value {
    let key = |key: &KeyDef| {
        let mut docs = json!({
            "name": key.name,
            "type": type_name(&key.shape),
            "required": key.required,
            "help": key.help,
        });
        if let Some(default) = &key.default {
            docs["default"] = default.clone();
        }
        if let Shape::Words(words) = &key.shape {
            docs["values"] = words
                .iter()
                .map(|w| json!({ "name": w.name, "help": w.help }))
                .collect();
        }
        docs
    };
    keys.iter().map(key).collect()
}

/// A short name for a shape. Objects and choices go by the name they have in `types`.
fn type_name(shape: &Shape) -> String {
    match shape {
        Shape::Json => "any JSON value".into(),
        Shape::Data => "any JSON value; its strings may contain ${...}".into(),
        Shape::Text | Shape::Address => "text; may contain ${...}".into(),
        Shape::String(StringKind::Any) => "text".into(),
        Shape::String(StringKind::JavaScript) => "JavaScript".into(),
        Shape::String(StringKind::Regex) => "regular expression".into(),
        Shape::String(StringKind::Matching(_, what)) => (*what).into(),
        Shape::Integer { min, max: u32::MAX } => format!("whole number, {min} or more"),
        Shape::Integer { min, max } => format!("whole number from {min} to {max}"),
        Shape::Boolean => "true or false".into(),
        Shape::Templated(inner) => format!("{}; or one ${{...}} reference", type_name(inner)),
        Shape::Selector => "selector, or a list to try in order; may contain ${...}".into(),
        Shape::Files => {
            "${input.NAME}, ${row.NAME} or ${var.NAME} with a file, or a list of them".into()
        }
        Shape::Words(words) => {
            let words: Vec<_> = words.iter().map(|w| format!("{:?}", w.name)).collect();
            words.join(" or ")
        }
        Shape::List(item) => match &**item {
            // As a choice, it would seem to be one in place of the list.
            Shape::Either(a, b) => format!("list of either {} or {}", type_name(a), type_name(b)),
            item => format!("list of {}", type_name(item)),
        },
        Shape::Pair(a, b) => format!("[{}, {}]", type_name(a), type_name(b)),
        Shape::Map(value) => format!("object with, by name, {}", type_name(value)),
        Shape::Object(def) => def().name.into(),
        Shape::Tagged(name, _) => (*name).into(),
        Shape::Step => "step".into(),
        Shape::Stage => "stage".into(),
        Shape::Either(a, b) => format!("{}; or {}", type_name(a), type_name(b)),
    }
}

/// Adds the documentation of the objects and choices in `shape`, each once.
fn add_types(shape: &Shape, types: &mut Vec<Value>) {
    let known = |types: &[Value], name: &str| types.iter().any(|t| t["name"] == name);
    match shape {
        Shape::List(inner) | Shape::Map(inner) | Shape::Templated(inner) => {
            add_types(inner, types);
        }
        Shape::Pair(a, b) | Shape::Either(a, b) => {
            add_types(a, types);
            add_types(b, types);
        }
        Shape::Object(def) => {
            let def = def();
            if !known(types, def.name) {
                types.push(json!({ "name": def.name, "help": def.help, "keys": keys(&def.keys) }));
                for key in &def.keys {
                    add_types(&key.shape, types);
                }
            }
        }
        Shape::Tagged(name, variants) if !known(types, name) => {
            let variants = variants();
            let forms: Vec<_> = variants
                .iter()
                .map(|v| {
                    let mut form = json!({ "name": v.name, "help": v.help });
                    if let Some(shape) = &v.shape {
                        form["type"] = type_name(shape).into();
                    }
                    form
                })
                .collect();
            types.push(json!({ "name": name, "forms": forms }));
            for shape in variants.iter().filter_map(|v| v.shape.as_ref()) {
                add_types(shape, types);
            }
        }
        _ => {}
    }
}
