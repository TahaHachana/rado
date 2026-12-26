//! Reads a bot while collecting every problem in it.

use std::collections::HashMap;
use std::fmt;

use serde_json::{Map, Value};

use crate::position::{self, Positions};
use crate::scope::{Scope, Use, UseIn};

/// Something wrong in a bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where, such as `steps[0].fields.title.at`. Empty for the file as a whole.
    pub path: String,
    /// What is wrong.
    pub message: String,
    /// What was probably meant.
    pub suggestion: Option<String>,
    /// The line and column in the file, from 1.
    pub position: Option<(usize, usize)>,
}

impl Problem {
    /// The same for what is only a warning, which has no code.
    pub fn to_warning(&self) -> Value {
        let mut warning = self.to_json();
        if let Some(warning) = warning.as_object_mut() {
            warning.remove("code");
        }
        warning
    }

    /// The problem in the form all errors have (ERR-1).
    pub fn to_json(&self) -> Value {
        let mut error = serde_json::json!({
            "code": "invalid_bot",
            "message": self.message,
            "path": self.path,
        });
        if let Some((line, column)) = self.position {
            error["line"] = line.into();
            error["column"] = column.into();
        }
        if let Some(suggestion) = &self.suggestion {
            error["suggestion"] = suggestion.as_str().into();
        }
        error
    }
}

/// The path, the message and the suggestion, without the position.
impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.path.is_empty() {
            write!(f, "{}: ", self.path)?;
        }
        f.write_str(&self.message)?;
        if let Some(suggestion) = &self.suggestion {
            write!(f, "; did you mean {suggestion:?}?")?;
        }
        Ok(())
    }
}

/// Collects problems while a bot is read, and knows where in the file reading has got to.
pub struct Reader {
    path: String,
    positions: Positions,
    problems: Vec<Problem>,
    /// What is wrong in all likelihood, though valid.
    warnings: Vec<Problem>,
    /// Where each step id was first used.
    ids: HashMap<String, String>,
    /// What the part being read can refer to.
    scope: Scope,
    /// The same for the steps nested in it.
    nested: Scope,
    pub(crate) uses: Vec<UseIn>,
}

impl Reader {
    /// A reader for `source`, which must be valid JSON.
    pub(crate) fn new(source: &str) -> Self {
        let (positions, repeated) = position::scan(source);
        let mut reader = Self {
            path: String::new(),
            positions,
            problems: Vec::new(),
            warnings: Vec::new(),
            ids: HashMap::new(),
            scope: Scope::settings(),
            nested: Scope::steps(),
            uses: Vec::new(),
        };
        for (path, position) in repeated {
            reader.problems.push(Problem {
                path,
                message: "the key is given twice".into(),
                suggestion: None,
                position: Some(position),
            });
        }
        reader
    }

    /// Reports a problem where reading has got to.
    pub fn problem(&mut self, message: impl Into<String>) {
        self.report(message.into(), None);
    }

    pub(crate) fn report(&mut self, message: String, suggestion: Option<String>) {
        let problem = self.here(message, suggestion);
        self.problems.push(problem);
    }

    /// Warns of something where reading has got to.
    pub(crate) fn warn(&mut self, message: String) {
        let warning = self.here(message, None);
        self.warnings.push(warning);
    }

    fn here(&self, message: String, suggestion: Option<String>) -> Problem {
        Problem {
            path: self.path.clone(),
            message,
            suggestion,
            position: self.positions.get(&self.path).copied(),
        }
    }

    /// Reports that `json` is not `expected`.
    pub fn wrong_type(&mut self, expected: &str, json: &Value) {
        self.problem(format!("expected {expected}, found {}", describe(json)));
    }

    /// Reports that `found` is not one of `known`, and suggests the closest. `what` says what it
    /// should name, such as `step type`.
    pub fn unknown(&mut self, what: &str, found: &Value, known: &[impl AsRef<str>]) {
        let known: Vec<_> = known.iter().map(AsRef::as_ref).collect();
        let suggestion = found.as_str().and_then(|found| closest(found, &known));
        let space = if what.is_empty() { "" } else { " " };
        // A long list does not help someone who made a typing mistake.
        let expected = match &suggestion {
            Some(_) => String::new(),
            None if known.is_empty() => "; there are none".into(),
            // Those that are there already may be right.
            None if what == "key" => format!("; the other keys are {}", known.join(", ")),
            None => format!("; expected {}", known.join(", ")),
        };
        self.report(
            format!("unknown {what}{space}{}{expected}", describe(found)),
            suggestion,
        );
    }

    /// Runs `read` with reading moved to `key` of the current object.
    pub fn key<T>(&mut self, key: &str, read: impl FnOnce(&mut Self) -> T) -> T {
        self.at(|path| position::push_key(path, key), read)
    }

    /// Runs `read` with reading moved to an item of the current list.
    pub fn item<T>(&mut self, index: usize, read: impl FnOnce(&mut Self) -> T) -> T {
        self.at(|path| position::push_index(path, index), read)
    }

    /// Runs `read` with reading moved to `path`, which starts from where it has got to.
    pub(crate) fn inside<T>(&mut self, path: &str, read: impl FnOnce(&mut Self) -> T) -> T {
        let go = |to: &mut String| {
            if !(to.is_empty() || path.is_empty() || path.starts_with('[')) {
                to.push('.');
            }
            to.push_str(path);
        };
        self.at(go, read)
    }

    fn at<T>(&mut self, go: impl FnOnce(&mut String), read: impl FnOnce(&mut Self) -> T) -> T {
        let length = self.path.len();
        go(&mut self.path);
        let result = read(self);
        self.path.truncate(length);
        result
    }

    /// Runs `read` in the scope of a step nested in the part being read.
    pub(crate) fn step<T>(
        &mut self,
        step: &Map<String, Value>,
        read: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let nested = self.nested.inside(step);
        let outer_scope = std::mem::replace(&mut self.scope, self.nested.clone());
        let outer_nested = std::mem::replace(&mut self.nested, nested);
        let result = read(self);
        self.scope = outer_scope;
        self.nested = outer_nested;
        result
    }

    /// Notes that the part being read uses something, for [`Self::check_uses`].
    pub(crate) fn uses(&mut self, what: Use) {
        self.uses.push(UseIn {
            path: self.path.clone(),
            scope: self.scope.clone(),
            what,
        });
    }

    /// Reports the uses of things `bot` does not have (VAL-2).
    pub(crate) fn check_uses(&mut self, bot: &Value) {
        let uses = std::mem::take(&mut self.uses);
        let path = std::mem::take(&mut self.path);
        for used in &uses {
            self.path.clone_from(&used.path);
            used.check(bot, &uses, self);
        }
        self.path = path;
    }

    /// Notes a step's id, reporting one already used.
    pub(crate) fn step_id(&mut self, id: &str) {
        match self.ids.get(id) {
            Some(first) => {
                let message = format!("the id {id:?} is already used by {first}");
                self.key("id", |r| r.problem(message));
            }
            None => {
                self.ids.insert(id.to_owned(), self.path.clone());
            }
        }
    }

    /// The warnings, in the order of the file.
    pub(crate) fn take_warnings(&mut self) -> Vec<Problem> {
        let mut warnings = std::mem::take(&mut self.warnings);
        warnings.sort_by_key(|p| p.position);
        warnings
    }

    /// The problems found, in the order of the file.
    pub(crate) fn finish(mut self) -> Vec<Problem> {
        self.problems.sort_by_key(|p| p.position);
        self.problems
    }

    /// The object `json` is, or a problem.
    pub(crate) fn object<'j>(&mut self, json: &'j Value) -> Option<&'j Map<String, Value>> {
        let object = json.as_object();
        if object.is_none() {
            self.wrong_type("an object", json);
        }
        object
    }

    /// Reports the keys of `object` that are not in `known`.
    pub(crate) fn unknown_keys(&mut self, object: &Map<String, Value>, known: &[String]) {
        for key in object.keys().filter(|k| !known.contains(k)) {
            // Suggest a key that is still free.
            let free: Vec<_> = known.iter().filter(|k| !object.contains_key(*k)).collect();
            self.key(key, |r| r.unknown("key", &key[..].into(), &free));
        }
    }

    /// Reports unless exactly one of `keys` is in `object`.
    pub(crate) fn one_of(&mut self, object: &Map<String, Value>, keys: &[String]) {
        if !keys.is_empty() && keys.iter().filter(|k| object.contains_key(*k)).count() != 1 {
            self.problem(format!("needs exactly one of {}", keys.join(", ")));
        }
    }
}

fn describe(json: &Value) -> String {
    match json {
        Value::Array(_) => "a list".to_owned(),
        Value::Object(_) => "an object".to_owned(),
        plain => plain.to_string(),
    }
}

/// The word in `known` that `found` was probably meant to be.
pub(crate) fn closest(found: &str, known: &[&str]) -> Option<String> {
    let plain = |s: &str| s.to_lowercase().replace(['_', '-'], "");
    let found = plain(found);
    known
        .iter()
        .map(|k| (distance(&found, &plain(k)), k))
        .filter(|(distance, k)| {
            let length = k.chars().count();
            // A third of the word may be wrong, but never all of it.
            *distance <= length.max(3) / 3 && *distance < length
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, k)| (*k).to_owned())
}

/// How many letters to add, remove, change or swap with their neighbour to get from `a` to `b`.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<_>, Vec<_>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    rows[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let change = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = change.min(rows[i - 1][j] + 1).min(rows[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_are_close() {
        let known = ["goto", "click", "load_more", "fill", "url", "at", "n"];
        for (found, meant) in [
            ("clik", "click"),
            ("Click", "click"),
            ("loadMore", "load_more"),
            ("ulr", "url"),
            ("go_to", "goto"),
        ] {
            assert_eq!(closest(found, &known).as_deref(), Some(meant), "{found}");
        }
        for found in ["", "banana", "x", "m", "selector"] {
            assert_eq!(closest(found, &known), None, "{found}");
        }
    }
}
