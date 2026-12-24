//! `rado steps`: documents the step types.

use std::fmt::Write;
use std::process::ExitCode;

use rado_bot::{step_docs, step_list};
use serde_json::Value;

use crate::file;

#[derive(clap::Args)]
pub struct Args {
    /// A step type to describe in full, such as `each`. All are listed when left out.
    name: Option<String>,
    /// Print the documentation as JSON.
    #[arg(long)]
    json: bool,
}

pub fn run(args: &Args) -> ExitCode {
    let (docs, text) = match &args.name {
        None => {
            let list = step_list();
            let text = list_text(&list);
            (list, text)
        }
        Some(name) => match step_docs(name) {
            Some(docs) => {
                let text = step_text(&docs);
                (docs, text)
            }
            None => {
                let message = format!("no step type {name:?}; `rado steps` lists them");
                return file::fail(args.json, "invalid_arguments", &message);
            }
        },
    };
    if args.json {
        crate::output::print(format_args!("{docs}\n"));
    } else {
        crate::output::print(format_args!("{text}"));
    }
    ExitCode::SUCCESS
}

fn list_text(list: &Value) -> String {
    let mut out = String::new();
    for step in items(list) {
        let _ = writeln!(out, "{:<10} {}", text(step, "name"), text(step, "help"));
    }
    out.push_str("\n`rado steps NAME` describes one. `rado schema` has the rest of the format.\n");
    out
}

fn step_text(docs: &Value) -> String {
    let mut out = format!("{}: {}\n", text(docs, "name"), text(docs, "help"));
    keys_text(&docs["keys"], &mut out);
    if let Some(keys) = docs.get("exactlyOneOf") {
        let keys: Vec<_> = items(keys).filter_map(Value::as_str).collect();
        let _ = writeln!(out, "\nNeeds exactly one of {}.", keys.join(", "));
    }
    out.push_str("\nEvery step also has:\n");
    keys_text(&docs["commonKeys"], &mut out);
    for kind in items(&docs["types"]) {
        let _ = write!(out, "\n{}", text(kind, "name"));
        if kind.get("forms").is_none() {
            let _ = writeln!(out, ": {}", text(kind, "help"));
            keys_text(&kind["keys"], &mut out);
            continue;
        }
        out.push_str(", one of:\n");
        for form in items(&kind["forms"]) {
            let name = text(form, "name");
            let written = match form.get("type").and_then(Value::as_str) {
                Some(kind) => format!("{{ \"{name}\": {kind} }}"),
                None => format!("\"{name}\""),
            };
            let _ = writeln!(out, "  {written}\n      {}", text(form, "help"));
        }
    }
    out
}

fn keys_text(keys: &Value, out: &mut String) {
    for key in items(keys) {
        let needed = match (key["required"] == true, key.get("default")) {
            (true, _) => "required".to_owned(),
            (false, Some(default)) => format!("default {default}"),
            (false, None) => "optional".to_owned(),
        };
        let (name, kind) = (text(key, "name"), text(key, "type"));
        let _ = writeln!(
            out,
            "  {name}: {kind} ({needed})\n      {}",
            text(key, "help")
        );
        for value in items(&key["values"]) {
            let _ = writeln!(
                out,
                "      {:?}: {}",
                text(value, "name"),
                text(value, "help")
            );
        }
    }
}

fn items(json: &Value) -> impl Iterator<Item = &Value> {
    json.as_array().into_iter().flatten()
}

fn text<'j>(json: &'j Value, key: &str) -> &'j str {
    json[key].as_str().unwrap_or_default()
}
