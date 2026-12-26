//! Compares values, for conditions and stages (FLW-9, FLW-11).

use std::cmp::Ordering;
use std::fmt::Write;

use serde_json::Value;

use crate::convert::{number, short, whole};
use crate::error::Error;
use crate::run::Result;

/// A value that can be put in order with any other. Those of one kind come together.
#[derive(Debug, Clone, PartialEq)]
pub enum Rank {
    Boolean(bool),
    /// The number, and its whole part, which is exact if it is large.
    Number(f64, i64),
    /// In nanoseconds.
    Date(i128),
    Text(String),
}

impl Rank {
    /// `None` for null.
    pub fn of(value: &Value) -> Option<Self> {
        Some(match value {
            Value::Null => return None,
            Value::Bool(boolean) => Self::Boolean(*boolean),
            Value::Number(number) => {
                let float = number.as_f64().unwrap_or_default();
                Self::Number(float, number.as_i64().unwrap_or(float as i64))
            }
            Value::String(text) => match date(text) {
                Some(date) => Self::Date(date),
                None => Self::Text(text.clone()),
            },
            other => Self::Text(other.to_string()),
        })
    }

    fn kind(&self) -> u8 {
        match self {
            Self::Boolean(_) => 0,
            Self::Number(..) => 1,
            Self::Date(_) => 2,
            Self::Text(_) => 3,
        }
    }

    pub fn order(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Boolean(a), Self::Boolean(b)) => a.cmp(b),
            (Self::Number(a, whole_a), Self::Number(b, whole_b)) => {
                a.total_cmp(b).then(whole_a.cmp(whole_b))
            }
            (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (a, b) => a.kind().cmp(&b.kind()),
        }
    }
}

/// The time of a date in ISO 8601. One without an offset counts as UTC.
fn date(text: &str) -> Option<i128> {
    let text = text.trim();
    // Quick for all that is no date. It also keeps out `20260131`, which may be anything.
    let is_like = text.len() >= 10
        && text.as_bytes()[..5]
            .iter()
            .enumerate()
            .all(|(i, byte)| match i {
                4 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            });
    if !is_like {
        return None;
    }
    if let Ok(time) = text.parse::<jiff::Timestamp>() {
        return Some(time.as_nanosecond());
    }
    let time = text.parse::<jiff::civil::DateTime>().ok()?;
    let time = jiff::tz::Offset::UTC.to_timestamp(time).ok()?;
    Some(time.as_nanosecond())
}

/// Compares two values as numbers, dates or texts. `None` if one is null.
pub fn compare(a: &Value, b: &Value) -> Result<Option<Ordering>> {
    if a.is_null() || b.is_null() {
        return Ok(None);
    }
    let incomparable = |a: &Value, b: &Value| {
        let message = format!("cannot compare {} with {}", short(a), short(b));
        Error::invalid_value(message)
    };
    // A text next to a number should be one.
    let read = |value: &Value, other: &Value| match (value, other) {
        (Value::String(text), Value::Number(_)) => number(text.trim())
            .map(Value::Number)
            .ok_or_else(|| incomparable(a, b)),
        _ => Ok(value.clone()),
    };
    let (a, b) = (read(a, b)?, read(b, a)?);
    let (rank_a, rank_b) = match (&a, &b) {
        (Value::Number(_), Value::Number(_)) => (Rank::of(&a), Rank::of(&b)),
        (Value::String(text_a), Value::String(text_b)) => match (Rank::of(&a), Rank::of(&b)) {
            dates @ (Some(Rank::Date(_)), Some(Rank::Date(_))) => dates,
            _ => (
                Some(Rank::Text(text_a.clone())),
                Some(Rank::Text(text_b.clone())),
            ),
        },
        _ => return Err(incomparable(&a, &b)),
    };
    Ok(rank_a.zip(rank_b).map(|(a, b)| a.order(&b)))
}

/// A text that is the same for equal values, such as 3 and 3.0, and for no others.
pub fn key<'v>(values: impl IntoIterator<Item = &'v Value>) -> String {
    let mut key = String::new();
    for value in values {
        let whole = value.as_number().filter(|n| n.is_f64()).and_then(whole);
        let _ = match whole {
            Some(whole) => write!(key, "{whole},"),
            None => write!(key, "{value},"),
        };
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn flw_9_values_are_compared_as_what_they_are() {
        use Ordering::{Equal, Greater, Less};
        for (a, b, order) in [
            (json!(9), json!(10.5), Some(Less)),
            (json!("9"), json!(10), Some(Less)),
            (json!(10), json!(" 9 "), Some(Greater)),
            (json!("9"), json!("10"), Some(Greater)),
            (
                json!(9007199254740993_i64),
                json!(9007199254740992_i64),
                Some(Greater),
            ),
            (json!(3), json!(3.0), Some(Equal)),
            (
                json!("2026-01-31"),
                json!("2026-01-31T00:00:00Z"),
                Some(Equal),
            ),
            (
                json!("2026-01-31T01:00:00+02:00"),
                json!("2026-01-31T00:00:00Z"),
                Some(Less),
            ),
            (json!("2026-01-31"), json!("x"), Some(Less)),
            (json!(null), json!(1), None),
            (json!(1), json!(null), None),
        ] {
            assert_eq!(compare(&a, &b).unwrap(), order, "{a} {b}");
        }
        for (a, b) in [
            (json!("x"), json!(1)),
            (json!(true), json!(1)),
            (json!([1]), json!([1])),
        ] {
            let error = compare(&a, &b).unwrap_err().message.clone();
            assert!(error.starts_with("cannot compare"), "{error}");
        }
    }

    #[test]
    fn flw_11_keys_are_the_same_for_equal_values_only() {
        let same = |a: Value, b: Value| key([&a]) == key([&b]);
        assert!(same(json!(3), json!(3.0)));
        assert!(same(json!(null), json!(null)));
        assert!(!same(json!(3), json!("3")));
        assert!(!same(json!(null), json!("null")));
        assert_ne!(
            key([&json!("a,"), &json!("b")]),
            key([&json!("a"), &json!(",b")])
        );
    }
}
