//! Secret inputs: where they come from, and keeping them out of what a run reports (SAF-1).

use std::borrow::Cow;

use indexmap::IndexMap;
use rado_bot::Input;
use serde_json::{Map, Value};

use crate::error::Error;

/// What is shown instead of a secret.
const MASK: &str = "***";

/// The environment variable for a secret input: `RADO_SECRET_API_KEY` for `apiKey`.
pub fn variable(name: &str) -> String {
    let mut variable = String::from("RADO_SECRET_");
    let mut after_lower = false;
    for c in name.chars() {
        if c.is_uppercase() && after_lower {
            variable.push('_');
        }
        after_lower = c.is_lowercase() || c.is_ascii_digit();
        match c.is_alphanumeric() {
            true => variable.extend(c.to_uppercase()),
            false => variable.push('_'),
        }
    }
    variable
}

/// Reads the secret ones of the inputs `declared` that were not `given` from environment variables, or from
/// the files that variables name. `get` looks up a variable.
pub fn read_secrets(
    declared: &IndexMap<String, Input>,
    given: impl Fn(&str) -> bool,
    get: impl Fn(&str) -> Option<String>,
) -> Result<Map<String, Value>, String> {
    use rado_bot::Type;

    let mut secrets = Map::new();
    for (name, input) in declared {
        if !input.secret || given(name) {
            continue;
        }
        let variable = variable(name);
        let file = format!("{variable}_FILE");
        let text = match (get(&variable), get(&file)) {
            (Some(text), _) => text,
            (None, Some(path)) => {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("cannot read {path}, from {file}: {e}"))?;
                let line = text.strip_suffix('\n').unwrap_or(&text);
                line.strip_suffix('\r').unwrap_or(line).to_owned()
            }
            (None, None) => continue,
        };
        let value = match input.r#type {
            // The parser's message would show a part of the text.
            Type::List | Type::Object => serde_json::from_str(&text)
                .map_err(|_| format!("the secret {name} is not valid JSON"))?,
            _ => Value::from(text),
        };
        secrets.insert(name.clone(), value);
    }
    Ok(secrets)
}

/// The secrets of a run, in all the ways they may be written.
#[derive(Clone, Default)]
pub struct Secrets(Vec<String>);

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secrets").finish_non_exhaustive()
    }
}

impl Secrets {
    pub(crate) fn new(declared: &IndexMap<String, Input>, inputs: &Map<String, Value>) -> Self {
        let mut found = Vec::new();
        for (name, input) in declared {
            if let (true, Some(value)) = (input.secret, inputs.get(name)) {
                collect(value, &mut found);
            }
        }
        let mut forms: Vec<_> = found.iter().flat_map(|text| forms(text)).collect();
        sort(&mut forms);
        Self(forms)
    }

    /// Keeps those of another run too.
    pub fn add(&mut self, others: Self) {
        self.0.extend(others.0);
        sort(&mut self.0);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether a secret is in `text`.
    pub(crate) fn are_in(&self, text: &str) -> bool {
        self.0.iter().any(|secret| text.contains(secret.as_str()))
    }

    /// Writes `***` for each secret in a text.
    pub fn mask(&self, text: &str) -> String {
        let mut text = Cow::from(text);
        for secret in &self.0 {
            if text.contains(secret.as_str()) {
                text = text.replace(secret.as_str(), MASK).into();
            }
        }
        self.mask_cut(text.into_owned())
    }

    /// Masks the start of a secret where a long text was cut, as in `"my passw...`.
    fn mask_cut(&self, mut text: String) -> String {
        const CUT: &str = "...";
        let mut from = 0;
        while let Some(at) = text[from..].find(CUT).map(|at| from + at) {
            let starts = self.0.iter().filter_map(|secret| {
                let ends = secret.char_indices().map(|(i, _)| i).skip(1);
                let mut ends: Vec<_> = ends.collect();
                ends.reverse();
                ends.into_iter()
                    .find(|&end| text[from..at].ends_with(&secret[..end]))
            });
            let length = starts.max().unwrap_or(0);
            // One or two letters say little, and would match by chance.
            let end = if length > 2 {
                text.replace_range(at - length..at, MASK);
                at - length + MASK.len()
            } else {
                at
            };
            from = end + CUT.len();
        }
        text
    }

    pub(crate) fn mask_value(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.mask(text),
            Value::Number(number) => {
                let text = number.to_string();
                if self.0.contains(&text) {
                    *value = MASK.into();
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.mask_value(item)),
            Value::Object(object) => self.mask_all(object),
            Value::Null | Value::Bool(_) => {}
        }
    }

    pub(crate) fn mask_all(&self, values: &mut Map<String, Value>) {
        if !self.0.is_empty() {
            values.values_mut().for_each(|value| self.mask_value(value));
        }
    }

    pub(crate) fn mask_error(&self, error: Error) -> Error {
        error.map(|message| self.mask(message), |facts| self.mask_all(facts))
    }
}

fn sort(forms: &mut Vec<String>) {
    // A secret may be a part of another.
    forms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    forms.dedup();
}

/// The texts and numbers in a value.
fn collect(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) if !text.trim().is_empty() => found.push(text.clone()),
        Value::Number(number) => found.push(number.to_string()),
        Value::Array(items) => items.iter().for_each(|item| collect(item, found)),
        Value::Object(object) => object.values().for_each(|value| collect(value, found)),
        _ => {}
    }
}

/// A text as it is, and as it is written in URLs, forms, JSON, messages and HTML.
fn forms(text: &str) -> Vec<String> {
    let form: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    let json = Value::from(text).to_string();
    let debug = format!("{text:?}");
    let inner = |quoted: &str| quoted[1..quoted.len() - 1].to_owned();
    let html = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    // Encoders differ in what they leave as it is.
    let percent = |keep: &str| -> String {
        let bytes = text.bytes().map(|b| match b {
            b if b.is_ascii_alphanumeric() || keep.as_bytes().contains(&b) => {
                char::from(b).to_string()
            }
            b => format!("%{b:02X}"),
        });
        bytes.collect()
    };
    vec![
        text.to_owned(),
        text.trim().to_owned(),
        form,
        percent("-_.~"),
        percent("-_.!~*'()"),
        percent("-_.!~*'();/?:@&=+$,"),
        percent("-_.!~*'();/?:@&=+$,#[]|"),
        inner(&json),
        inner(&debug),
        html.replace('"', "&quot;"),
        html,
    ]
}

#[cfg(test)]
mod tests {
    use rado_bot::Bot;
    use serde_json::json;

    use super::*;

    fn bot() -> Bot {
        let bot = json!({
            "rado": 1, "name": "a", "output": {}, "steps": [],
            "inputs": {
                "password": { "type": "string", "secret": true },
                "apiKeys": { "type": "list", "items": { "type": "string" }, "secret": true },
                "pin": { "type": "integer", "secret": true },
                "user": { "type": "string" },
            },
        });
        Bot::parse(&bot.to_string()).unwrap()
    }

    fn secrets(inputs: Value) -> Secrets {
        Secrets::new(&bot().inputs, inputs.as_object().unwrap())
    }

    #[test]
    fn saf_1_variables_are_named_after_inputs() {
        for (name, expected) in [
            ("password", "RADO_SECRET_PASSWORD"),
            ("apiKey", "RADO_SECRET_API_KEY"),
            ("api_key2", "RADO_SECRET_API_KEY2"),
            ("a-b", "RADO_SECRET_A_B"),
        ] {
            assert_eq!(variable(name), expected);
        }
    }

    #[test]
    fn saf_1_secrets_come_from_variables_and_files() {
        let file = std::env::temp_dir().join(format!("rado-secret-{}", std::process::id()));
        std::fs::write(&file, "from file \r\n").unwrap();
        let read = |given: &str, keys: &str| {
            read_secrets(
                &bot().inputs,
                |name| name == given,
                |variable| match variable {
                    "RADO_SECRET_PASSWORD_FILE" => Some(file.display().to_string()),
                    "RADO_SECRET_API_KEYS" => Some(keys.to_owned()),
                    "RADO_SECRET_USER" => Some("not a secret".into()),
                    _ => None,
                },
            )
        };
        let all = read("", r#"["k1"]"#).unwrap();
        assert_eq!(
            Value::from(all),
            json!({ "password": "from file ", "apiKeys": ["k1"] })
        );
        let some = read("password", "[]").unwrap();
        assert_eq!(Value::from(some), json!({ "apiKeys": [] }));
        let error = read("", "[k1secret").unwrap_err();
        assert!(!error.contains("k1"), "{error}");
        std::fs::remove_file(&file).unwrap();
        assert!(
            read("", "[]")
                .unwrap_err()
                .contains("RADO_SECRET_PASSWORD_FILE")
        );
    }

    #[test]
    fn saf_1_secrets_are_masked_however_they_are_written() {
        let secret = "p&s \"w<ö'/1";
        let secrets =
            secrets(json!({ "password": secret, "apiKeys": ["key", "key-2"], "pin": 1234 }));
        for text in [
            secret.to_owned(),
            json!({ "x": secret }).to_string(),
            format!("{secret:?}"),
            "p%26s+%22w%3C%C3%B6%27%2F1".into(),
            "p%26s%20%22w%3C%C3%B6'%2F1".into(),
            "p&amp;s \"w&lt;ö'/1".into(),
            "p&amp;s &quot;w&lt;ö'/1".into(),
        ] {
            let masked = secrets.mask(&format!("a {text} b"));
            assert!(
                masked.contains(MASK) && !masked.contains("s "),
                "{text} {masked}"
            );
            assert!(
                !masked.contains("%22") && !masked.contains("quot"),
                "{text} {masked}"
            );
        }
        assert_eq!(secrets.mask("key-2, key, 1234, 123"), "***, ***, ***, 123");
        assert_eq!(
            secrets.mask("cut: p&s \"w... and p... k..."),
            "cut: ***... and p... k..."
        );

        let mut value = json!({ "n": 1234, "m": 12345, "list": ["a key"], "yes": true });
        secrets.mask_value(&mut value);
        assert_eq!(
            value,
            json!({ "n": "***", "m": 12345, "list": ["a ***"], "yes": true })
        );
    }
}
