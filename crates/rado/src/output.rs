//! Writes rows as they come (RUN-3).

use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

use serde_json::{Map, Value};

/// Prints to standard output. It is fine if nobody reads it any more, as in `rado schema | head`,
/// where `println!` would panic: the command goes on, and ends with its own exit code.
pub fn print(text: std::fmt::Arguments<'_>) {
    let mut out = io::stdout().lock();
    match out.write_fmt(text).and_then(|()| out.flush()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            eprintln!("error: could not write the output: {error}");
            std::process::exit(1);
        }
        _ => {}
    }
}

/// A text without control characters. Those of a web page could otherwise reach the terminal, and
/// change what it shows.
pub fn clean(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// Where rows go, and in which format.
pub enum Output {
    /// JSON Lines.
    Lines(Box<dyn Write + Send>),
    /// One JSON list. The file is a complete one after every row.
    Json {
        file: File,
        rows: usize,
    },
    Csv(File),
}

/// What follows the last row of a JSON list.
const JSON_END: &str = "\n]\n";

impl Output {
    pub fn stdout() -> Self {
        Self::Lines(Box::new(io::stdout()))
    }

    /// Whether the format of a file is known, by its name.
    pub fn is_known(path: &Path) -> bool {
        matches!(extension(path).as_str(), "jsonl" | "json" | "csv")
    }

    /// Creates the file, or empties it. CSV files start with the names of `fields`.
    pub fn create(path: &Path, fields: &[&str]) -> io::Result<Self> {
        let mut file = File::create(path)?;
        Ok(match extension(path).as_str() {
            "csv" => {
                let names: Vec<_> = fields.iter().map(|field| csv(field)).collect();
                file.write_all(format!("{}\r\n", names.join(",")).as_bytes())?;
                Self::Csv(file)
            }
            "json" => {
                file.write_all(b"[]\n")?;
                Self::Json { file, rows: 0 }
            }
            _ => Self::Lines(Box::new(file)),
        })
    }

    pub fn row(&mut self, row: &Map<String, Value>) -> io::Result<()> {
        match self {
            Self::Lines(out) => {
                let row = serde_json::to_string(row)?;
                out.write_all(format!("{row}\n").as_bytes())?;
                out.flush()
            }
            Self::Json { file, rows } => {
                let row = serde_json::to_string(row)?;
                let start = if *rows == 0 {
                    file.seek(SeekFrom::Start(0))?;
                    "[\n"
                } else {
                    file.seek(SeekFrom::End(-(JSON_END.len() as i64)))?;
                    ",\n"
                };
                *rows += 1;
                file.write_all(format!("{start}{row}{JSON_END}").as_bytes())
            }
            Self::Csv(file) => {
                let cells: Vec<_> = row.values().map(cell).collect();
                file.write_all(format!("{}\r\n", cells.join(",")).as_bytes())
            }
        }
    }
}

fn extension(path: &Path) -> String {
    let extension = path.extension().unwrap_or_default();
    extension.to_string_lossy().to_ascii_lowercase()
}

fn cell(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => csv(text),
        other => csv(&other.to_string()),
    }
}

/// A CSV cell, quoted if it has to be (RFC 4180).
fn csv(text: &str) -> String {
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

    /// The file after each of `rows`, and before the first.
    fn written(name: &str, rows: &[Value]) -> Vec<String> {
        let name = format!("rado-output-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(
            &path,
            "something old and much longer than what is written first",
        )
        .unwrap();
        let mut output = Output::create(&path, &["a", "b"]).unwrap();
        let read = || std::fs::read_to_string(&path).unwrap();
        let mut states = vec![read()];
        for row in rows {
            output.row(row.as_object().unwrap()).unwrap();
            states.push(read());
        }
        drop(output);
        std::fs::remove_file(&path).unwrap();
        states
    }

    #[test]
    fn run_3_files_are_complete_after_every_row() {
        let rows = [json!({ "a": 1, "b": null }), json!({ "a": 2, "b": ["é"] })];
        for (i, state) in written("a.json", &rows).iter().enumerate() {
            let list: Value = serde_json::from_str(state).unwrap();
            assert_eq!(list, json!(rows[..i]));
        }
        assert_eq!(
            written("a.jsonl", &rows).last().unwrap(),
            "{\"a\":1,\"b\":null}\n{\"a\":2,\"b\":[\"é\"]}\n"
        );
    }

    #[test]
    fn run_2_csv_is_quoted_where_needed() {
        let rows = [
            json!({ "a": "x, \"y\"\nz", "b": null }),
            json!({ "a": true, "b": [1, "c"] }),
        ];
        assert_eq!(
            written("a.csv", &rows).last().unwrap(),
            "a,b\r\n\"x, \"\"y\"\"\nz\",\r\ntrue,\"[1,\"\"c\"\"]\"\r\n"
        );
    }
}
