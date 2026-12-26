//! Reads the rows of a file while they are needed (FLW-7).

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use indexmap::IndexMap;
use rado_bot::Field;
use serde::Deserializer;
use serde::de::{SeqAccess, Visitor};
use serde_json::{Map, Value};
use tokio::sync::mpsc::{Receiver, Sender, channel};

/// How many rows may wait.
const AHEAD: usize = 100;

/// A row of a file, as it is there, or why there are no more.
pub type Read = Result<Given, String>;

pub struct Given {
    /// Its line, if the file has one for each row.
    pub line: Option<usize>,
    /// Those of its fields that are declared.
    pub row: Map<String, Value>,
}

/// Reads a file, and sends its rows.
type Reading = Box<dyn FnOnce(&Sender<Read>) + Send>;

/// The rows of a file. It is read in a thread of its own, once the first row is asked for, and
/// not to its end if this is dropped before.
pub enum FileRows {
    Waiting(Reading),
    Going(Receiver<Read>),
    Over,
}

impl FileRows {
    /// Opens the file. It must have a column for each field, if it has columns.
    pub fn open(path: &Path, fields: &IndexMap<String, Field>) -> Result<Self, String> {
        let shown = path.display().to_string();
        let ending = path.extension().unwrap_or_default().to_string_lossy();
        let ending = ending.to_ascii_lowercase();
        if !matches!(ending.as_str(), "csv" | "json" | "jsonl") {
            return Err(format!("{shown} is not a .csv, .json or .jsonl file"));
        }
        let file = File::open(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
        if file.metadata().is_ok_and(|file| file.is_dir()) {
            return Err(format!("cannot read {shown}: it is a folder"));
        }
        let file = BufReader::with_capacity(1 << 16, file);
        let names: Vec<_> = fields.keys().cloned().collect();
        Ok(Self::Waiting(match ending.as_str() {
            "csv" => {
                let table = crate::table::Table::open(file).map_err(|e| format!("{shown}: {e}"))?;
                // Where each field is.
                let columns = names.into_iter().map(|name| {
                    match table.names.iter().position(|column| *column == name) {
                        Some(column) => Ok((name, column)),
                        None => Err(format!(
                            "{shown} has no column {name:?}; it has {}",
                            table.names.join(", ")
                        )),
                    }
                });
                let columns = columns.collect::<Result<Vec<_>, _>>()?;
                Box::new(move |to| csv(table, &columns, &shown, to))
            }
            "json" => Box::new(move |to| json(file, &names, &shown, to)),
            _ => Box::new(move |to| lines(file, &names, &shown, to)),
        }))
    }

    pub async fn next(&mut self) -> Option<Read> {
        if matches!(self, Self::Waiting(_)) {
            let (to, rows) = channel(AHEAD);
            if let Self::Waiting(read) = std::mem::replace(self, Self::Going(rows)) {
                let name = "rado-read".to_owned();
                let thread = std::thread::Builder::new().name(name);
                if let Err(e) = thread.spawn(move || read(&to)) {
                    *self = Self::Over;
                    return Some(Err(format!("cannot start a thread: {e}")));
                }
            }
        }
        match self {
            Self::Going(rows) => rows.recv().await,
            _ => None,
        }
    }
}

fn csv(
    mut table: crate::table::Table<impl BufRead>,
    columns: &[(String, usize)],
    shown: &str,
    to: &Sender<Read>,
) {
    loop {
        let read = match table.line() {
            Ok(None) => return,
            Ok(Some((line, mut cells))) => {
                let cell = |(name, column): &(String, usize)| {
                    // An empty cell is null.
                    let value = match std::mem::take(&mut cells[*column]) {
                        cell if cell.is_empty() => Value::Null,
                        cell => cell.into(),
                    };
                    (name.clone(), value)
                };
                let row = columns.iter().map(cell).collect();
                Ok(Given {
                    line: Some(line),
                    row,
                })
            }
            Err(e) => Err(format!("{shown}: {e}")),
        };
        let is_over = read.is_err();
        if to.blocking_send(read).is_err() || is_over {
            return;
        }
    }
}

fn lines(file: impl BufRead, names: &[String], shown: &str, to: &Sender<Read>) {
    for (i, line) in file.lines().enumerate() {
        let number = i + 1;
        let read = line.map_err(|e| format!("{shown}: line {number}: {e}"));
        let read = read.and_then(|line| {
            if line.trim().is_empty() {
                return Ok(None);
            }
            let row = serde_json::from_str(&line);
            let row = row.map_err(|e| format!("{shown}: line {number} is not valid JSON: {e}"))?;
            match declared(row, names) {
                Some(row) => Ok(Some(Given {
                    line: Some(number),
                    row,
                })),
                None => Err(format!("{shown}: line {number} is not an object")),
            }
        });
        let Some(read) = read.transpose() else {
            continue;
        };
        let is_over = read.is_err();
        if to.blocking_send(read).is_err() || is_over {
            return;
        }
    }
}

fn json(file: impl BufRead, names: &[String], shown: &str, to: &Sender<Read>) {
    /// Sends the items of a list one by one. A list in memory would be there only at its end.
    struct Items<'t> {
        names: &'t [String],
        to: &'t Sender<Read>,
    }

    impl<'de> Visitor<'de> for Items<'_> {
        type Value = ();

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a list of objects")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
            let mut count = 0;
            while let Some(item) = items.next_element()? {
                let Some(row) = declared(item, self.names) else {
                    let message = format!("item {count} of the list is not an object");
                    return Err(serde::de::Error::custom(message));
                };
                count += 1;
                if self
                    .to
                    .blocking_send(Ok(Given { line: None, row }))
                    .is_err()
                {
                    return Err(serde::de::Error::custom("nobody reads on"));
                }
            }
            Ok(())
        }
    }

    let mut file = serde_json::Deserializer::from_reader(file);
    let read = file.deserialize_seq(Items { names, to });
    if let Err(e) = read.and_then(|()| file.end()) {
        let _ = to.blocking_send(Err(format!("{shown}: {e}")));
    }
}

/// The declared fields of an object, in the order in which they are declared.
fn declared(item: Value, names: &[String]) -> Option<Map<String, Value>> {
    let Value::Object(mut item) = item else {
        return None;
    };
    let take = |name: &String| {
        let value = item.swap_remove(name).unwrap_or_default();
        (name.clone(), value)
    };
    Some(names.iter().map(take).collect())
}
