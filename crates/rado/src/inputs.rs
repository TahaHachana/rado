//! Reads inputs from files and the command line.

use std::path::Path;

use rado_bot::{Bot, Type};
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
pub fn read(path: &Path, bot: &Bot) -> Result<Given, String> {
    let shown = path.display();
    let source = std::fs::read_to_string(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let is_csv = path
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("csv"));
    let given = match is_csv {
        true => csv(&source, bot).map_err(|e| format!("{shown}: {e}"))?,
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

fn csv(source: &str, bot: &Bot) -> Result<Given, String> {
    let mut lines = records(source)?.into_iter();
    let Some((_, names)) = lines.next() else {
        return Ok(Given::Many(Vec::new()));
    };
    let names: Vec<_> = names.iter().map(|name| name.trim()).collect();
    for (i, name) in names.iter().enumerate() {
        if name.is_empty() {
            return Err(format!("column {} has no name in the first line", i + 1));
        }
        if names[..i].contains(name) {
            return Err(format!("there are two columns {name:?}"));
        }
    }
    let entries = lines.map(|(line, cells)| {
        let place = format!("line {line}");
        if cells.len() != names.len() {
            let (is, are) = (cells.len(), names.len());
            return Err(format!("{place} has {is} cells, and the first line {are}"));
        }
        let mut inputs = Map::new();
        for (name, cell) in names.iter().zip(cells) {
            // An empty cell is an input that is not given.
            if !cell.is_empty() {
                let value = value(bot, name, &cell).map_err(|e| format!("{place}: {e}"))?;
                inputs.insert((*name).to_owned(), value);
            }
        }
        Ok(Entry { inputs, place })
    });
    Ok(Given::Many(entries.collect::<Result<_, _>>()?))
}

/// An input that was written as text. Lists and objects are JSON.
pub fn value(bot: &Bot, name: &str, text: &str) -> Result<Value, String> {
    let kind = bot.inputs.get(name).map(|input| input.r#type);
    match kind {
        Some(Type::List | Type::Object) => {
            serde_json::from_str(text).map_err(|e| format!("input {name} is not valid JSON: {e}"))
        }
        _ => Ok(text.into()),
    }
}

/// The lines of a CSV file (RFC 4180) that are not empty, each with its number, from 1.
fn records(source: &str) -> Result<Vec<(usize, Vec<String>)>, String> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut records = Vec::new();
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut was_quoted = false;
    let (mut line, mut start) = (1, 1);
    let mut chars = source.chars().peekable();
    loop {
        let next = chars.next();
        match next {
            Some('"') if cell.is_empty() && !was_quoted => {
                was_quoted = true;
                loop {
                    match chars.next() {
                        Some('"') if chars.peek() == Some(&'"') => {
                            chars.next();
                            cell.push('"');
                        }
                        Some('"') => break,
                        Some(c) => {
                            line += usize::from(c == '\n');
                            cell.push(c);
                        }
                        None => return Err(format!("line {start} has a quote without its end")),
                    }
                }
                if !matches!(chars.peek(), None | Some(',' | '\r' | '\n')) {
                    return Err(format!("line {line} goes on after the end of a quote"));
                }
            }
            Some('\r') if chars.peek() == Some(&'\n') => {}
            Some(',') => {
                cells.push(std::mem::take(&mut cell));
                was_quoted = false;
            }
            None | Some('\n' | '\r') => {
                let is_empty = cells.is_empty() && cell.is_empty() && !was_quoted;
                cells.push(std::mem::take(&mut cell));
                let cells = std::mem::take(&mut cells);
                if !is_empty {
                    records.push((start, cells));
                }
                if next.is_none() {
                    return Ok(records);
                }
                was_quoted = false;
                line += 1;
                start = line;
            }
            Some(c) => cell.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entries(source: &str) -> Result<Vec<Value>, String> {
        let bot = r#"{ "rado": 1, "name": "x", "steps": [],
            "inputs": { "a": { "type": "string" }, "b": { "type": "list", "items": { "type": "string" } } } }"#;
        let bot = Bot::parse(bot).unwrap();
        let Given::Many(entries) = csv(source, &bot)? else {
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
