//! Reads inputs from files and the command line.

use std::path::Path;

use indexmap::IndexMap;
use rado_bot::{Input, Type};
use rado_run::Table;
use serde_json::{Map, Value};

/// What a file of inputs has.
pub enum Given {
    /// Inputs for one run.
    One(Map<String, Value>),
    /// Inputs for one run each (RUN-6).
    Many(Vec<Entry>),
}

pub struct Entry {
    pub inputs: Map<String, Value>,
    /// Where it is, for people: `entry 3`, or `line 5` of a CSV file.
    pub place: String,
}

/// Reads a JSON or CSV file.
pub fn read(path: &Path, declared: &IndexMap<String, Input>) -> Result<Given, String> {
    let shown = path.display();
    let source = std::fs::read_to_string(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let is_csv = path
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("csv"));
    let given = match is_csv {
        true => csv(&source, declared).map_err(|e| format!("{shown}: {e}"))?,
        false => json(&source).map_err(|e| format!("{shown} {e}"))?,
    };
    match &given {
        Given::Many(entries) if entries.is_empty() => Err(format!("{shown} has no entries")),
        _ => Ok(given),
    }
}

fn json(source: &str) -> Result<Given, String> {
    match serde_json::from_str(source) {
        Ok(Value::Object(inputs)) => Ok(Given::One(inputs)),
        Ok(Value::Array(entries)) => {
            let entries = entries.into_iter().enumerate();
            let entries = entries.map(|(i, entry)| match entry {
                Value::Object(inputs) => Ok(Entry {
                    inputs,
                    place: format!("entry {i}"),
                }),
                _ => Err(format!(
                    "must have objects with inputs, which entry {i} is not"
                )),
            });
            Ok(Given::Many(entries.collect::<Result<_, _>>()?))
        }
        Ok(_) => Err("must have an object with the inputs, or a list of such objects".into()),
        Err(e) => Err(format!("is not valid JSON: {e}")),
    }
}

fn csv(source: &str, declared: &IndexMap<String, Input>) -> Result<Given, String> {
    let mut table = Table::open(source.as_bytes())?;
    let mut entries = Vec::new();
    while let Some((line, cells)) = table.line()? {
        let place = format!("line {line}");
        let mut inputs = Map::new();
        for (name, cell) in table.names.iter().zip(cells) {
            // An empty cell is an input that is not given.
            if !cell.is_empty() {
                let value = value(declared, name, &cell).map_err(|e| format!("{place}: {e}"))?;
                inputs.insert(name.clone(), value);
            }
        }
        entries.push(Entry { inputs, place });
    }
    Ok(Given::Many(entries))
}

/// An input that was written as text. Lists and objects are JSON.
pub fn value(declared: &IndexMap<String, Input>, name: &str, text: &str) -> Result<Value, String> {
    let kind = declared.get(name).map(|input| input.r#type);
    match kind {
        Some(Type::List | Type::Object) => {
            serde_json::from_str(text).map_err(|e| format!("input {name} is not valid JSON: {e}"))
        }
        _ => Ok(text.into()),
    }
}

#[cfg(test)]
mod tests {
    use rado_bot::Bot;

    use super::*;
    use serde_json::json;

    fn entries(source: &str) -> Result<Vec<Value>, String> {
        let bot = r#"{ "rado": 1, "name": "x", "steps": [],
            "inputs": { "a": { "type": "string" }, "b": { "type": "list", "items": { "type": "string" } } } }"#;
        let bot = Bot::parse(bot).unwrap();
        let Given::Many(entries) = csv(source, &bot.inputs)? else {
            unreachable!("it is a list");
        };
        Ok(entries
            .into_iter()
            .map(|e| json!([e.place, e.inputs]))
            .collect())
    }

    #[test]
    fn run_6_csv_is_read_as_programs_write_it() {
        let source =
            "\u{feff}a, b \r\n\"x, \"\"y\"\"\nz\",\"[1, \"\"c\"\"]\"\r\n\r\n é ,\r\n\"\",[]";
        assert_eq!(
            entries(source).unwrap(),
            [
                json!(["line 2", { "a": "x, \"y\"\nz", "b": [1, "c"] }]),
                json!(["line 5", { "a": " é " }]),
                json!(["line 6", { "b": [] }]),
            ]
        );
        assert_eq!(entries("a\nx\n\ny\n").unwrap().len(), 2);
        assert_eq!(entries("").unwrap().len(), 0);
        for (source, why) in [
            ("a,b\nx\n", "line 2 has 1 cells, and the first line 2"),
            ("a,a\n", "two columns \"a\""),
            ("a,\n", "column 2 has no name"),
            ("a\n\"x\n\n", "line 2 has a quote without its end"),
            ("a\n\"x\"y\n", "line 2 goes on after"),
            ("a,b\nx,[\n", "line 2: input b is not valid JSON"),
        ] {
            let error = entries(source).unwrap_err();
            assert!(error.contains(why), "{source:?}: {error}");
        }
    }
}
