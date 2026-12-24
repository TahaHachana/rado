//! Where each part of a JSON file is, so problems can name a line.

use std::collections::HashMap;

/// A line and column, from 1.
pub type Position = (usize, usize);

/// The position of each path in the file: of the key for a value in an object,
/// and of the value itself elsewhere.
pub type Positions = HashMap<String, Position>;

/// Adds an object's key to a path.
pub fn push_key(path: &mut String, key: &str) {
    let plain = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if !plain {
        path.push_str(&format!("[{key:?}]"));
        return;
    }
    if !path.is_empty() {
        path.push('.');
    }
    path.push_str(key);
}

/// Adds a list's index to a path.
pub fn push_index(path: &mut String, index: usize) {
    path.push_str(&format!("[{index}]"));
}

/// Finds the positions in `source`, which must be valid JSON, and the keys that are given twice
/// in an object. A JSON parser drops the first of those without a word.
pub fn scan(source: &str) -> (Positions, Vec<(String, Position)>) {
    let mut scanner = Scanner {
        source,
        at: 0,
        line: 1,
        line_start: 0,
        path: String::new(),
        positions: HashMap::new(),
        repeated: Vec::new(),
    };
    scanner.space();
    let start = scanner.position();
    scanner.positions.insert(String::new(), start);
    scanner.value();
    (scanner.positions, scanner.repeated)
}

struct Scanner<'s> {
    source: &'s str,
    at: usize,
    line: usize,
    line_start: usize,
    path: String,
    positions: Positions,
    repeated: Vec<(String, Position)>,
}

impl Scanner<'_> {
    fn peek(&self) -> u8 {
        self.source.as_bytes().get(self.at).copied().unwrap_or(0)
    }

    fn position(&self) -> Position {
        let column = self.source[self.line_start..self.at].chars().count();
        (self.line, column + 1)
    }

    /// Skips whitespace, and the commas and colons between values.
    fn space(&mut self) {
        while matches!(self.peek(), b' ' | b'\t' | b'\r' | b'\n' | b',' | b':') {
            self.at += 1;
            if self.source.as_bytes()[self.at - 1] == b'\n' {
                self.line += 1;
                self.line_start = self.at;
            }
        }
    }

    /// Skips a string, and returns it with its quotes.
    fn string(&mut self) -> &str {
        let start = self.at;
        self.at += 1;
        while !matches!(self.peek(), b'"' | 0) {
            self.at += if self.peek() == b'\\' { 2 } else { 1 };
        }
        self.at += 1;
        self.source.get(start..self.at).unwrap_or_default()
    }

    fn value(&mut self) {
        match self.peek() {
            b'"' => {
                self.string();
            }
            open @ (b'{' | b'[') => {
                self.at += 1;
                self.space();
                let mut index = 0;
                while !matches!(self.peek(), b'}' | b']' | 0) {
                    let length = self.path.len();
                    let position = self.position();
                    if open == b'{' {
                        let key = serde_json::from_str::<String>(self.string());
                        push_key(&mut self.path, &key.unwrap_or_default());
                        self.space();
                    } else {
                        push_index(&mut self.path, index);
                        index += 1;
                    }
                    let path = self.path.clone();
                    if self.positions.insert(path.clone(), position).is_some() {
                        self.repeated.push((path, position));
                    }
                    self.value();
                    self.path.truncate(length);
                    self.space();
                }
                self.at += 1;
            }
            _ => {
                while !matches!(
                    self.peek(),
                    b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n' | 0
                ) {
                    self.at += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_part() {
        let source =
            "{\n  \"é\\\"}\": 1, \"b\": [true,\r\n    {\"c\": \"]\\\\\"}, []],\n  \"d\": {}}";
        let (positions, repeated) = scan(source);
        assert!(repeated.is_empty());
        assert_eq!(positions[""], (1, 1));
        assert_eq!(positions["[\"é\\\"}\"]"], (2, 3));
        assert_eq!(positions["b"], (2, 14));
        assert_eq!(positions["b[0]"], (2, 20));
        assert_eq!(positions["b[1]"], (3, 5));
        assert_eq!(positions["b[1].c"], (3, 6));
        assert_eq!(positions["b[2]"], (3, 19));
        assert_eq!(positions["d"], (4, 3));
        assert_eq!(positions.len(), 8);
    }

    #[test]
    fn finds_repeated_keys() {
        let (_, repeated) = scan("{\"a\": {\"x\": 1},\n \"b\": {\"x\": 1, \"x\": 2}}");
        assert_eq!(repeated, [("b.x".to_owned(), (2, 16))]);
    }
}
