//! Converts values to the types a bot declares (ROW-5).

use indexmap::IndexMap;
use rado_bot::{Field, Input, Type};
use serde_json::{Map, Number, Value};

use crate::error::{Code, Error};
use crate::secret;

/// A value that does not have its declared type.
#[derive(Debug, PartialEq)]
pub struct Mismatch {
    /// Which value, such as `sizes[2].price`.
    pub path: String,
    pub message: String,
    pub value: Value,
}

/// Converts the fields of a row. The result has all of `fields`, in their order.
pub fn row(
    values: &Map<String, Value>,
    fields: &IndexMap<String, Field>,
) -> Result<Map<String, Value>, Mismatch> {
    object(values, fields, "")
}

/// The inputs of a run: those `given`, with defaults for the others that are `declared`.
pub fn inputs(
    declared: &IndexMap<String, Input>,
    given: &Map<String, Value>,
) -> Result<Map<String, Value>, Vec<Error>> {
    let mut inputs = Map::new();
    let mut errors = Vec::new();
    let error = |name: &str, message: String| {
        Error::new(Code::InvalidArguments, message).fact("input", name)
    };
    for name in given.keys().filter(|name| !declared.contains_key(*name)) {
        errors.push(error(name, format!("there is no input {name:?}")));
    }
    for (name, input) in declared {
        let value = given.get(name).filter(|value| !value.is_null());
        let value = value.or(input.default.as_ref()).unwrap_or(&Value::Null);
        let field = Field {
            r#type: input.r#type,
            items: input.items.clone(),
            fields: input.fields.clone(),
            required: input.required,
        };
        match convert(value, &field, name) {
            Ok(value) => {
                inputs.insert(name.clone(), value);
            }
            // The message may show the value, or a part of it.
            Err(_) if input.secret && !value.is_null() => {
                let expected = rado_bot::Format::write(&input.r#type);
                let expected = expected.as_str().unwrap_or_default();
                errors.push(error(name, format!("input {name}: not a valid {expected}")));
            }
            Err(e) if input.secret => {
                let variable = secret::variable(name);
                let message = format!(
                    "input {}: {}; it can be given as {variable}",
                    e.path, e.message
                );
                errors.push(error(name, message));
            }
            Err(e) => errors.push(error(name, format!("input {}: {}", e.path, e.message))),
        }
    }
    if errors.is_empty() {
        Ok(inputs)
    } else {
        Err(errors)
    }
}

fn object(
    values: &Map<String, Value>,
    fields: &IndexMap<String, Field>,
    path: &str,
) -> Result<Map<String, Value>, Mismatch> {
    let inner = |name: &str| match path {
        "" => name.to_owned(),
        path => format!("{path}.{name}"),
    };
    if let Some((name, value)) = values.iter().find(|(name, _)| !fields.contains_key(*name)) {
        return Err(Mismatch {
            path: inner(name),
            message: "not a declared field".into(),
            value: value.clone(),
        });
    }
    fields
        .iter()
        .map(|(name, field)| {
            let value = values.get(name).unwrap_or(&Value::Null);
            Ok((name.clone(), convert(value, field, &inner(name))?))
        })
        .collect()
}

/// Converts a value. `path` says which it is.
pub fn convert(value: &Value, field: &Field, path: &str) -> Result<Value, Mismatch> {
    let mismatch = |message: String| Mismatch {
        path: path.to_owned(),
        message,
        value: value.clone(),
    };
    if value.is_null() {
        return match field.required {
            true => Err(mismatch("required, but has no value".into())),
            false => Ok(Value::Null),
        };
    }
    let text = value.as_str().map(str::trim);
    let (converted, expected) = match field.r#type {
        Type::String => {
            let text = match value {
                Value::Number(_) | Value::Bool(_) => Some(value.to_string().into()),
                other => other.is_string().then(|| other.clone()),
            };
            (text, "a string")
        }
        Type::Integer => {
            let number = match text {
                Some(text) => text.parse::<i64>().ok().map(Number::from),
                None => value.as_number().and_then(whole),
            };
            (number.map(Value::Number), "a whole number")
        }
        Type::Number => {
            let number = match text {
                Some(text) => number(text),
                None => value.as_number().cloned(),
            };
            (number.map(Value::Number), "a number")
        }
        Type::Boolean => {
            let boolean = match text {
                Some(text) => text.parse().ok(),
                None => value.as_bool(),
            };
            (boolean.map(Value::Bool), "true or false")
        }
        Type::Datetime => {
            let datetime = text.filter(|text| {
                text.parse::<jiff::Timestamp>().is_ok()
                    || text.parse::<jiff::civil::DateTime>().is_ok()
            });
            (
                datetime.map(Value::from),
                "a date and time in ISO 8601, such as 2026-01-31T12:00:00Z",
            )
        }
        Type::Url => {
            let url = text.filter(|text| url::Url::parse(text).is_ok());
            (url.map(Value::from), "an absolute URL")
        }
        Type::File => (value.as_str().map(Value::from), "a file path"),
        Type::List => {
            let list = match (value, &field.items) {
                (Value::Array(values), Some(items)) => {
                    let values = values.iter().enumerate();
                    let values = values.map(|(i, v)| convert(v, items, &format!("{path}[{i}]")));
                    Some(Value::Array(values.collect::<Result<_, _>>()?))
                }
                _ => None,
            };
            (list, "a list")
        }
        Type::Object => {
            let fields = match value {
                Value::Object(values) => Some(object(values, &field.fields, path)?.into()),
                _ => None,
            };
            (fields, "an object")
        }
    };
    converted.ok_or_else(|| mismatch(format!("expected {expected}, found {}", short(value))))
}

/// `number` as an integer, if it is one, such as 3.0.
pub fn whole(number: &Number) -> Option<Number> {
    if number.is_i64() || number.is_u64() {
        return Some(number.clone());
    }
    // Above 2^53 not every integer has a float of its own.
    let float = number
        .as_f64()
        .filter(|f| f.fract() == 0.0 && f.abs() < 9e15)?;
    Some(Number::from(float as i64))
}

/// The number that a text is.
pub fn number(text: &str) -> Option<Number> {
    if let Ok(integer) = text.parse::<i64>() {
        return Some(integer.into());
    }
    Number::from_f64(text.parse().ok()?)
}

/// `value` as JSON, cut when long.
pub fn short(value: &Value) -> String {
    let json = value.to_string();
    match json.char_indices().nth(100) {
        Some((at, _)) => format!("{}...", &json[..at]),
        None => json,
    }
}

#[cfg(test)]
mod tests {
    use rado_bot::Bot;

    use super::*;
    use serde_json::json;

    fn fields(json: Value) -> IndexMap<String, Field> {
        let bot = json!({ "rado": 1, "name": "a", "output": json, "steps": [] });
        Bot::parse(&bot.to_string()).unwrap().output
    }

    #[test]
    fn row_5_values_convert_to_their_types() {
        for (kind, value, expected) in [
            ("string", json!("a "), json!("a ")),
            ("string", json!(1.5), json!("1.5")),
            ("integer", json!(" 42 "), json!(42)),
            ("integer", json!(3.0), json!(3)),
            ("number", json!("1.50"), json!(1.5)),
            ("number", json!("7"), json!(7)),
            ("boolean", json!("true"), json!(true)),
            ("datetime", json!("2026-01-31"), json!("2026-01-31")),
            (
                "datetime",
                json!("2026-01-31T10:00:00+02:00"),
                json!("2026-01-31T10:00:00+02:00"),
            ),
            (
                "url",
                json!("https://a.test/b?c"),
                json!("https://a.test/b?c"),
            ),
            ("url", json!(null), json!(null)),
        ] {
            let fields = fields(json!({ "x": { "type": kind } }));
            let values = Map::from_iter([("x".to_owned(), value.clone())]);
            assert_eq!(
                row(&values, &fields).unwrap()["x"],
                expected,
                "{kind} {value}"
            );
        }
        for (kind, value) in [
            ("string", json!(["a"])),
            ("integer", json!("1.5")),
            ("integer", json!(1.5)),
            ("number", json!("£3")),
            ("number", json!("NaN")),
            ("boolean", json!("yes")),
            ("boolean", json!(1)),
            ("datetime", json!("31 January")),
            ("url", json!("/b")),
        ] {
            let fields = fields(json!({ "x": { "type": kind } }));
            let values = Map::from_iter([("x".to_owned(), value.clone())]);
            let error = row(&values, &fields).unwrap_err();
            assert_eq!((error.path.as_str(), &error.value), ("x", &value));
        }
    }

    #[test]
    fn row_5_rows_have_every_field_in_order() {
        let fields = fields(json!({
            "a": { "type": "string" },
            "b": { "type": "list", "items": { "type": "object", "fields": {
                "c": { "type": "number", "required": true }, "d": { "type": "string" } } } },
        }));
        let convert = |values: Value| row(values.as_object().unwrap(), &fields);
        assert_eq!(
            Value::Object(convert(json!({ "b": [{ "c": "1" }] })).unwrap()).to_string(),
            r#"{"a":null,"b":[{"c":1,"d":null}]}"#
        );
        let error = convert(json!({ "b": [{ "c": 1 }, { "d": "x" }] })).unwrap_err();
        assert_eq!(error.path, "b[1].c");
        let error = convert(json!({ "b": [{ "c": 1, "e": 2 }] })).unwrap_err();
        assert_eq!(error.path, "b[0].e");
    }

    #[test]
    fn bot_7_inputs_are_checked() {
        let bot = json!({ "rado": 1, "name": "a", "steps": [], "inputs": {
            "n": { "type": "integer", "default": 3 },
            "q": { "type": "string", "required": true },
            "o": { "type": "url" },
        } });
        let bot = Bot::parse(&bot.to_string()).unwrap();
        let inputs = |given: Value| inputs(&bot.inputs, given.as_object().unwrap());
        assert_eq!(
            Value::Object(inputs(json!({ "q": "x" })).unwrap()),
            json!({ "n": 3, "q": "x", "o": null })
        );
        let errors = inputs(json!({ "n": "x", "p": 1 })).unwrap_err();
        let errors: Vec<_> = errors.iter().map(|e| e.message.as_str()).collect();
        assert_eq!(
            errors,
            [
                "there is no input \"p\"",
                "input n: expected a whole number, found \"x\"",
                "input q: required, but has no value",
            ]
        );
    }
}
