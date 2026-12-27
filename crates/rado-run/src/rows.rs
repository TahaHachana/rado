//! Rows as the text of a file, for `rado run --out` (RUN-2) and the editor (EDT-9).

use serde_json::{Map, Value};

/// The formats of files with rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowsFormat {
    /// JSON Lines.
    Lines,
    /// One JSON list.
    Json,
    Csv,
}

impl RowsFormat {
    /// The format of files with this extension, in small letters.
    pub fn of(extension: &str) -> Option<Self> {
        match extension {
            "jsonl" => Some(Self::Lines),
            "json" => Some(Self::Json),
            "csv" => Some(Self::Csv),
            _ => None,
        }
    }

    /// A file with all these rows. The columns of CSV are the fields that they have, in the order in which those come.
    pub fn text(self, rows: &[Map<String, Value>]) -> String {
        let json = rows.iter().map(|row| Value::from(row.clone()).to_string());
        match self {
            Self::Lines => json.map(|row| row + "\n").collect(),
            Self::Json if rows.is_empty() => "[]\n".into(),
            Self::Json => format!("[\n{}\n]\n", json.collect::<Vec<_>>().join(",\n")),
            Self::Csv => {
                // A bot that is changed while it is paused can have more fields from then on.
                let mut fields = Map::new();
                for name in rows.iter().flat_map(Map::keys) {
                    if !fields.contains_key(name) {
                        fields.insert(name.clone(), Value::Null);
                    }
                }
                let mut text = csv_head(fields.keys().map(String::as_str));
                for row in rows {
                    let cells = fields.keys().map(|name| row.get(name));
                    text += &csv_row(cells.map(|cell| cell.unwrap_or(&Value::Null)));
                }
                text
            }
        }
    }
}

/// The first line of a CSV file.
pub fn csv_head<'a>(names: impl Iterator<Item = &'a str>) -> String {
    line(names.map(quoted))
}

/// A line of a CSV file. Lists and objects are JSON.
pub fn csv_row<'a>(values: impl Iterator<Item = &'a Value>) -> String {
    line(values.map(|value| match value {
        Value::Null => String::new(),
        Value::String(text) => quoted(text),
        other => quoted(&other.to_string()),
    }))
}

fn line(cells: impl Iterator<Item = String>) -> String {
    format!("{}\r\n", cells.collect::<Vec<_>>().join(","))
}

/// A CSV cell, quoted if it has to be (RFC 4180).
fn quoted(text: &str) -> String {
    let plain = !text.contains(['"', ',', '\n', '\r']) && text.trim() == text;
    if plain {
        text.to_owned()
    } else {
        format!("\"{}\"", text.replace('"', "\"\""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn edt_9_fields_that_come_later_are_columns_too() {
        let rows = [json!({ "a": 1 }), json!({ "b": "x, y", "a": 2.0 })];
        let rows = rows.map(|row| row.as_object().unwrap().clone());
        let text = RowsFormat::Csv.text(&rows);
        assert_eq!(text, "a,b\r\n1,\r\n2.0,\"x, y\"\r\n");
    }
}
