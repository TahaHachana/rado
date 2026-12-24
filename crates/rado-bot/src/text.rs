//! The canonical layout of a bot's file (BOT-5).

use serde_json::Value;

const WIDTH: usize = 100;

/// Lays `json` out, with each step on its own line and other values on one line if they fit.
pub fn write(json: &Value) -> String {
    let mut out = String::new();
    break_up(json, 0, &mut out);
    out.push('\n');
    out
}

/// Writes `json`, `used` columns into its line, on one line if it may be and fits.
fn place(json: &Value, indent: usize, used: usize, out: &mut String) {
    let line = one_line(json);
    // One column more, for the comma that may follow.
    if !holds_step(json) && used + line.chars().count() < WIDTH {
        out.push_str(&line);
    } else {
        break_up(json, indent, out);
    }
}

/// Writes `json` with each of its parts on a line of its own.
fn break_up(json: &Value, indent: usize, out: &mut String) {
    let inner = indent + 2;
    let part = |out: &mut String, index: usize, key: &str, value: &Value| {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str(&" ".repeat(inner));
        out.push_str(key);
        place(value, inner, inner + key.chars().count(), out);
    };
    match json {
        Value::Array(items) if !items.is_empty() => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                part(out, i, "", item);
            }
            out.push_str(&format!("\n{}]", " ".repeat(indent)));
        }
        Value::Object(object) if !object.is_empty() => {
            out.push('{');
            for (i, (key, value)) in object.iter().enumerate() {
                part(out, i, &format!("{}: ", Value::from(key.as_str())), value);
            }
            out.push_str(&format!("\n{}}}", " ".repeat(indent)));
        }
        plain => out.push_str(&one_line(plain)),
    }
}

fn one_line(json: &Value) -> String {
    match json {
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(one_line).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(object) if !object.is_empty() => {
            let entries: Vec<_> = object
                .iter()
                .map(|(key, value)| format!("{}: {}", Value::from(key.as_str()), one_line(value)))
                .collect();
            format!("{{ {} }}", entries.join(", "))
        }
        plain => plain.to_string(),
    }
}

/// Whether `json` holds a list with a step in it, at any depth.
fn holds_step(json: &Value) -> bool {
    match json {
        Value::Array(items) => items
            .iter()
            .any(|item| (item.get("id").is_some() && item.get("do").is_some()) || holds_step(item)),
        Value::Object(object) => object.values().any(holds_step),
        _ => false,
    }
}
