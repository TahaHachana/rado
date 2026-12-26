//! Reads CSV files (RFC 4180) line by line.

use std::io::BufRead;

/// A line: its number, from 1, and its cells.
pub type Line = (usize, Vec<String>);

/// A CSV file whose first line names the columns.
pub struct Table<R> {
    /// The names of the columns.
    pub names: Vec<String>,
    records: Records<R>,
}

impl<R: BufRead> Table<R> {
    /// Reads the first line. A file without any has no columns.
    pub fn open(source: R) -> Result<Self, String> {
        let mut records = Records::new(source)?;
        let names = match records.next()? {
            Some((_, names)) => names,
            None => Vec::new(),
        };
        let names: Vec<_> = names.iter().map(|name| name.trim().to_owned()).collect();
        for (i, name) in names.iter().enumerate() {
            if name.is_empty() {
                return Err(format!("column {} has no name in the first line", i + 1));
            }
            if names[..i].contains(name) {
                return Err(format!("there are two columns {name:?}"));
            }
        }
        Ok(Self { names, records })
    }

    /// The next line that is not empty, with a cell for each column.
    pub fn line(&mut self) -> Result<Option<Line>, String> {
        let Some((line, cells)) = self.records.next()? else {
            return Ok(None);
        };
        if cells.len() != self.names.len() {
            let (is, are) = (cells.len(), self.names.len());
            return Err(format!(
                "line {line} has {is} cells, and the first line {are}"
            ));
        }
        Ok(Some((line, cells)))
    }
}

/// The lines that are not empty.
struct Records<R> {
    source: R,
    /// The line that is read next, from 1.
    line: usize,
}

impl<R: BufRead> Records<R> {
    fn new(mut source: R) -> Result<Self, String> {
        // What some programs put at the start of UTF-8.
        const MARK: &[u8] = "\u{feff}".as_bytes();
        let start = source.fill_buf().map_err(|e| e.to_string())?;
        if start.starts_with(MARK) {
            source.consume(MARK.len());
        }
        Ok(Self { source, line: 1 })
    }

    fn peek(&mut self) -> Result<Option<u8>, String> {
        let next = self.source.fill_buf().map_err(|e| e.to_string())?;
        Ok(next.first().copied())
    }

    /// Adds what comes before one of `ends` to the cell. Returns which it was, still unread.
    fn until(&mut self, ends: &[u8], cell: &mut Vec<u8>) -> Result<Option<u8>, String> {
        loop {
            let next = self.source.fill_buf().map_err(|e| e.to_string())?;
            if next.is_empty() {
                return Ok(None);
            }
            let end = next.iter().position(|byte| ends.contains(byte));
            let part = end.unwrap_or(next.len());
            cell.extend_from_slice(&next[..part]);
            let found = end.map(|end| next[end]);
            self.source.consume(part);
            if found.is_some() {
                return Ok(found);
            }
        }
    }

    fn next(&mut self) -> Result<Option<Line>, String> {
        loop {
            let start = self.line;
            let mut cells = Vec::new();
            loop {
                let (cell, was_quoted) = self.cell(start)?;
                let is_empty = cells.is_empty() && cell.is_empty() && !was_quoted;
                let end = self.peek()?;
                if end == Some(b',') {
                    self.source.consume(1);
                    cells.push(cell);
                    continue;
                }
                if end == Some(b'\r') {
                    self.source.consume(1);
                }
                if self.peek()? == Some(b'\n') {
                    self.source.consume(1);
                }
                self.line += 1;
                if !is_empty {
                    cells.push(cell);
                    return Ok(Some((start, cells)));
                }
                if end.is_none() {
                    return Ok(None);
                }
                break;
            }
        }
    }

    /// Reads a cell of the record that starts on line `start`, up to the comma or line end after
    /// it, and whether it has quotes.
    fn cell(&mut self, start: usize) -> Result<(String, bool), String> {
        let mut cell = Vec::new();
        let was_quoted = self.peek()? == Some(b'"');
        if was_quoted {
            self.source.consume(1);
            loop {
                if self.until(b"\"", &mut cell)?.is_none() {
                    return Err(format!("line {start} has a quote without its end"));
                }
                self.source.consume(1);
                // Two stand for one.
                if self.peek()? != Some(b'"') {
                    break;
                }
                self.source.consume(1);
                cell.push(b'"');
            }
            self.line += cell.iter().filter(|byte| **byte == b'\n').count();
            if !matches!(self.peek()?, None | Some(b',' | b'\r' | b'\n')) {
                return Err(format!(
                    "line {} goes on after the end of a quote",
                    self.line
                ));
            }
        } else {
            self.until(b",\r\n", &mut cell)?;
        }
        let cell = String::from_utf8(cell);
        let cell = cell.map_err(|_| format!("line {start} is not valid UTF-8"))?;
        Ok((cell, was_quoted))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor};

    use super::*;

    /// Reads with as few bytes at a time as possible.
    fn read(source: &str) -> Result<Vec<Line>, String> {
        let mut table = Table::open(BufReader::with_capacity(3, Cursor::new(source)))?;
        let mut found = vec![(1, table.names.clone())];
        while let Some(record) = table.line()? {
            found.push(record);
        }
        Ok(found)
    }

    #[test]
    fn flw_7_csv_is_read_in_parts_of_any_size() {
        let source = "\u{feff}a, é \r\n\"x, \"\"y\"\"\nz\",\"\"\r\r\n\nü,1\n\"\",";
        let cells = |line: usize, a: &str, b: &str| (line, vec![a.to_owned(), b.to_owned()]);
        assert_eq!(
            read(source).unwrap(),
            [
                cells(1, "a", "é"),
                cells(2, "x, \"y\"\nz", ""),
                cells(6, "ü", "1"),
                cells(7, "", ""),
            ]
        );
        assert_eq!(read("").unwrap(), [(1, Vec::new())]);
        assert!(
            read("a\n\"x\n\n")
                .unwrap_err()
                .contains("line 2 has a quote")
        );
    }
}
