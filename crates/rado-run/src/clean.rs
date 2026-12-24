//! Changes to extracted values (STP-4).

use std::sync::LazyLock;

use rado_bot::{Clean, Text};
use regex::{Captures, Regex};
use serde_json::{Number, Value};

use crate::convert::short;
use crate::error::Error;
use crate::run::Result;

/// Applies `changes` in order. A `match` that finds nothing gives null if `optional`. `fill` gives
/// the text of a template.
pub fn apply(
    mut value: Value,
    changes: &[Clean],
    optional: bool,
    fill: impl Fn(&Text) -> Result<String>,
) -> Result<Value> {
    for change in changes {
        if value.is_null() {
            break;
        }
        let text = match &value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        let failed =
            |message: String| Err(Error::invalid_value(message).fact("value", value.clone()));
        value = match change {
            Clean::Trim => text.trim().into(),
            Clean::StripHtml => strip_html(&text).into(),
            Clean::Replace((pattern, with)) => {
                pattern.0.replace_all(&text, group_names(with)).into()
            }
            Clean::Match(pattern) => match pattern.0.captures(&text) {
                // A group that took no part in the match gives an empty text.
                Some(groups) => {
                    let group = if groups.len() > 1 {
                        groups.get(1)
                    } else {
                        groups.get(0)
                    };
                    group.map_or("", |group| group.as_str()).into()
                }
                None if optional => Value::Null,
                None => {
                    let shown = short(&value);
                    return failed(format!("{shown} does not match {:?}", pattern.0.as_str()));
                }
            },
            Clean::Prefix(prefix) => format!("{}{text}", fill(prefix)?).into(),
            Clean::Suffix(suffix) => format!("{text}{}", fill(suffix)?).into(),
            Clean::Lower => text.to_lowercase().into(),
            Clean::Upper => text.to_uppercase().into(),
            Clean::CutBefore(at) => match text.split_once(&fill(at)?) {
                Some((_, after)) => after.into(),
                None => text.into(),
            },
            Clean::CutAfter(at) => match text.split_once(&fill(at)?) {
                Some((before, _)) => before.into(),
                None => text.into(),
            },
            Clean::Round(_) | Clean::Floor | Clean::Ceil => {
                let number = text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
                let Some(number) = number else {
                    return failed(format!("{} is not a number", short(&value)));
                };
                match change {
                    Clean::Round(decimals) => rounded(number, *decimals),
                    Clean::Floor => rounded(number.floor(), 0),
                    _ => rounded(number.ceil(), 0),
                }
            }
            Clean::Date(format) => match date(&text, format) {
                Ok(date) => date.into(),
                Err(e) => {
                    let shown = short(&value);
                    return failed(format!("{shown} is not a date like {format:?}: {e}"));
                }
            },
        };
    }
    Ok(value)
}

/// `$1x` means group `1x` to the regex crate, but the first group and an x to everyone else.
fn group_names(replacement: &str) -> String {
    static GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\$|\$(\d+)").unwrap());
    let named = GROUP.replace_all(replacement, |found: &Captures| match found.get(1) {
        Some(number) => format!("${{{}}}", number.as_str()),
        None => "$$".to_owned(),
    });
    named.into_owned()
}

/// `number` with at most `decimals` decimals; an integer when there are none.
fn rounded(number: f64, decimals: u32) -> Value {
    let decimals = decimals.min(15);
    let scale = 10f64.powi(decimals as i32);
    let rounded = (number * scale).round() / scale;
    if decimals == 0 && rounded.abs() < 9e15 {
        return Value::from(rounded as i64);
    }
    // Too large to scale: it has no decimals to round.
    let rounded = if rounded.is_finite() { rounded } else { number };
    Number::from_f64(rounded).map_or(Value::Null, Value::Number)
}

/// Reads a date, and writes it in ISO 8601 with as much as the format has.
fn date(text: &str, format: &str) -> std::result::Result<String, String> {
    let read = jiff::fmt::strtime::parse(format, text.trim()).map_err(|e| e.to_string())?;
    let written = match (read.offset(), read.hour()) {
        (Some(offset), _) => read
            .to_datetime()
            .and_then(|time| offset.to_timestamp(time))
            .map(|time| time.display_with_offset(offset).to_string()),
        (None, Some(_)) => read.to_datetime().map(|time| time.to_string()),
        (None, None) => read.to_date().map(|date| date.to_string()),
    };
    written.map_err(|e| e.to_string())
}

/// The text of some HTML, without looking at its structure.
fn strip_html(html: &str) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<!--.*?-->|</?[a-zA-Z](?:"[^"]*"|'[^']*'|[^'">])*>|<![^>]*>"#).unwrap()
    });
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(?:#(\d+)|#[xX]([0-9a-fA-F]+)|(\w+));").unwrap());
    let text = TAG.replace_all(html, "");
    let text = ENTITY.replace_all(&text, |found: &Captures| {
        let number = |group, radix| {
            let digits = found.get(group)?;
            u32::from_str_radix(digits.as_str(), radix).ok()
        };
        let named = match found.get(3).map(|name| name.as_str()) {
            Some("amp") => Some('&'),
            Some("lt") => Some('<'),
            Some("gt") => Some('>'),
            Some("quot") => Some('"'),
            Some("apos") => Some('\''),
            Some("nbsp") => Some('\u{a0}'),
            _ => number(1, 10)
                .or_else(|| number(2, 16))
                .and_then(char::from_u32),
        };
        named.map_or_else(|| found[0].to_owned(), String::from)
    });
    text.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn clean(value: Value, changes: Value, optional: bool) -> Result<Value> {
        let bot = json!({
            "rado": 1, "name": "a", "output": { "x": { "type": "string" } },
            "steps": [{ "id": "a", "do": "extract", "fields": { "x": { "clean": changes } } }],
        });
        let bot = rado_bot::Bot::parse(&bot.to_string()).unwrap();
        let rado_bot::Action::Extract(extract) = &bot.steps[0].action else {
            panic!();
        };
        let fill = |text: &Text| Ok(text.to_string());
        apply(value, &extract.fields["x"].clean, optional, fill)
    }

    #[test]
    fn stp_4_every_operation() {
        for (value, change, expected) in [
            (json!(" a\n"), json!("trim"), json!("a")),
            (
                json!("<p class='a>b'>1 < 2 &amp; <b>x</b><!-- <i> -->&#233;&#xe9;&copy;</p>"),
                json!("strip_html"),
                json!("1 < 2 & xéé&copy;"),
            ),
            (
                json!("a-b-c"),
                json!({ "replace": ["-", ""] }),
                json!("abc"),
            ),
            (
                json!("5 kg"),
                json!({ "replace": [r"(\d+) (\w+)", "$2$1x$$"] }),
                json!("kg5x$"),
            ),
            (
                json!("£51.77 each"),
                json!({ "match": r"[\d.]+" }),
                json!("51.77"),
            ),
            (
                json!("id=42;"),
                json!({ "match": r"id=(\d+)" }),
                json!("42"),
            ),
            (json!("b"), json!({ "prefix": "a" }), json!("ab")),
            (
                json!(3),
                json!({ "suffix": " in stock" }),
                json!("3 in stock"),
            ),
            (json!("ÀB"), json!("lower"), json!("àb")),
            (json!("àb"), json!("upper"), json!("ÀB")),
            (
                json!("a: b: c"),
                json!({ "cut_before": ": " }),
                json!("b: c"),
            ),
            (json!("a: b: c"), json!({ "cut_after": ": " }), json!("a")),
            (json!("abc"), json!({ "cut_before": "x" }), json!("abc")),
            (json!(" 2.346 "), json!({ "round": 2 }), json!(2.35)),
            (json!("2.5"), json!({ "round": 0 }), json!(3)),
            (json!("-2.1"), json!("floor"), json!(-3)),
            (json!("2.1"), json!("ceil"), json!(3)),
            (
                json!("5 January 2026"),
                json!({ "date": "%d %B %Y" }),
                json!("2026-01-05"),
            ),
            (
                json!("01/02/26 3:04 PM"),
                json!({ "date": "%d/%m/%y %I:%M %p" }),
                json!("2026-02-01T15:04:00"),
            ),
            (
                json!("2026-01-05 10:00 +0200"),
                json!({ "date": "%Y-%m-%d %H:%M %z" }),
                json!("2026-01-05T10:00:00+02:00"),
            ),
            (json!(null), json!("trim"), json!(null)),
        ] {
            let cleaned = clean(value.clone(), json!([change]), false);
            assert_eq!(cleaned.unwrap(), expected, "{value} {change}");
        }
    }

    #[test]
    fn stp_4_operations_apply_in_order() {
        let changes = json!([{ "match": "[0-9,]+" }, { "replace": [",", ""] }, "floor"]);
        assert_eq!(clean(json!("$1,234 a"), changes, false).unwrap(), 1234);
    }

    #[test]
    fn stp_4_failures_name_the_value() {
        for (value, change, message) in [
            (
                "abc",
                json!({ "match": r"\d" }),
                r#""abc" does not match "\\d""#,
            ),
            ("abc", json!({ "round": 1 }), r#""abc" is not a number"#),
            (
                "abc",
                json!({ "date": "%d %B" }),
                r#""abc" is not a date like "%d %B""#,
            ),
        ] {
            let error = clean(json!(value), json!([change]), false).unwrap_err();
            assert!(error.message.starts_with(message), "{}", error.message);
            assert_eq!(error.facts["value"], value);
        }
        let changes = json!([{ "match": r"\d" }, "trim"]);
        assert_eq!(clean(json!("abc"), changes, true).unwrap(), json!(null));
    }
}
