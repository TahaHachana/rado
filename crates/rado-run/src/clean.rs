//! Changes to extracted values (STP-4).

use std::sync::LazyLock;

use rado_bot::{Clean, DecimalMark, Text};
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
            Clean::Number(mark) => match first_number(&text, *mark) {
                Ok(Some(number)) => number.into(),
                Ok(None) if optional => Value::Null,
                Ok(None) => return failed(format!("there is no number in {}", short(&value))),
                Err(digits) => {
                    let mark = match mark {
                        DecimalMark::Point => ".",
                        DecimalMark::Comma => ",",
                    };
                    let message =
                        format!("{digits:?} is not a number with the decimal mark {mark:?}");
                    return failed(message);
                }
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

/// The first number in `text`, or the digits that should be one but are not grouped as such.
fn first_number(text: &str, mark: DecimalMark) -> std::result::Result<Option<Number>, String> {
    // A hyphen after a letter or digit is no minus, as in `AB-12`. Spaces only group when three
    // digits follow, since they stand between numbers too.
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?x) (?: (?:^|[^\w)]) (?P<minus>[-\u{2212}]) \s? \p{Sc}? \s? )?
            (?P<digits> [0-9]+ (?: [.,'\u{2019}][0-9]+ | [\ \u{a0}\u{2009}\u{202f}][0-9]{3}\b )* | [.,][0-9]+ )",
        )
        .unwrap()
    });
    let Some(found) = NUMBER.captures(text) else {
        return Ok(None);
    };
    let digits = &found["digits"];
    let mark = match mark {
        DecimalMark::Point => '.',
        DecimalMark::Comma => ',',
    };
    let (whole, decimals) = digits.split_once(mark).unwrap_or((digits, ""));
    let groups: Vec<_> = whole.split(|c: char| !c.is_ascii_digit()).collect();
    let is_grouped = match &groups[..] {
        [_] => true,
        [first, between @ .., last] => {
            (1..=3).contains(&first.len())
                // Two in India.
                && between.iter().all(|group| (2..=3).contains(&group.len()))
                && last.len() == 3
        }
        [] => false,
    };
    // After the decimals, another number may follow, as in `1.2.3`.
    let decimals = decimals.split(|c: char| !c.is_ascii_digit()).next();
    if !is_grouped {
        return Err(digits.to_owned());
    }
    let minus = if found.name("minus").is_some() {
        "-"
    } else {
        ""
    };
    let number = match decimals.unwrap_or_default() {
        "" => format!("{minus}{}", groups.concat()),
        decimals => format!("{minus}{}.{decimals}", groups.concat()),
    };
    if let Ok(whole) = number.parse::<i64>() {
        return Ok(Some(whole.into()));
    }
    let number = number.parse().ok().and_then(Number::from_f64);
    number.map(Some).ok_or_else(|| digits.to_owned())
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

    #[test]
    fn stp_10_numbers_are_read_as_they_are_written() {
        for (text, mark, expected) in [
            ("1.136,75 €", ",", json!(1136.75)),
            ("$1,136.75", ".", json!(1136.75)),
            ("1 136,75", ",", json!(1136.75)),
            ("1\u{a0}136\u{202f}200,5", ",", json!(1136200.5)),
            ("1'136.75", ".", json!(1136.75)),
            ("1\u{2019}136\u{2019}000", ".", json!(1136000)),
            ("Rs 1,00,000.50", ".", json!(100000.5)),
            ("11 in stock", ".", json!(11)),
            ("4,3 kg", ",", json!(4.3)),
            ("Now 5,- (was 7,-)", ",", json!(5)),
            ("2.50.", ".", json!(2.5)),
            ("$.99", ".", json!(0.99)),
            ("1.2.3", ".", json!(1.2)),
            ("-3.5 °C", ".", json!(-3.5)),
            ("\u{2212}£5.00", ".", json!(-5.0)),
            ("(- 5)", ".", json!(-5)),
            ("HX-4999", ".", json!(4999)),
            ("10-20", ".", json!(10)),
            ("2 for 5", ".", json!(2)),
            ("Size 5 20", ".", json!(5)),
            ("0", ",", json!(0)),
        ] {
            let read = clean(json!(text), json!([{ "number": mark }]), false);
            assert_eq!(read.unwrap(), expected, "{text}");
        }
        assert_eq!(
            clean(json!(4.5), json!([{ "number": "." }]), false).unwrap(),
            4.5
        );
        for (text, mark, message) in [
            (
                "51.77",
                ",",
                r#""51.77" is not a number with the decimal mark ",""#,
            ),
            (
                "1,5",
                ".",
                r#""1,5" is not a number with the decimal mark ".""#,
            ),
            ("Sold out", ".", r#"there is no number in "Sold out""#),
            ("", ".", r#"there is no number in """#),
        ] {
            let error = clean(json!(text), json!([{ "number": mark }]), false).unwrap_err();
            assert_eq!(error.message, message);
        }
        // What is written wrongly is not the same as nothing.
        let optional = |text: &str| clean(json!(text), json!([{ "number": "," }]), true);
        assert_eq!(optional("Sold out").unwrap(), json!(null));
        assert!(optional("51.77").is_err());
    }
}
