//! The `extract` step: reads values from the page into the row (STP-3).

use std::sync::LazyLock;
use std::time::Duration;

use indexmap::IndexMap;
use rado_bot::selector::Query;
use rado_bot::{Field, Get, Read, Type};
use serde_json::{Map, Value, json};

use crate::clean;
use crate::error::{Code, Error};
use crate::run::{Result, Run, Wait, written};
use crate::select::{self, Scope, to_json, with_query};

static READ: LazyLock<String> = LazyLock::new(|| with_query(include_str!("read.js")));

/// What the page gave for a field.
#[derive(Debug, Default)]
struct Reading {
    /// How many elements match.
    total: usize,
    /// What was read; null where an element has no such thing.
    values: Vec<Value>,
    /// What relative URLs are relative to.
    base: String,
}

impl Run<'_> {
    pub(crate) async fn extract(
        &mut self,
        fields: &IndexMap<String, Read>,
        timeout: Duration,
    ) -> Result<()> {
        let mut selectors = Vec::new();
        for read in fields.values() {
            selectors.push(read.at.as_ref().map(|at| self.queries(at)).transpose()?);
        }
        let mut wait = Wait::new(timeout);
        let readings = loop {
            let error = match read_all(&self.scope, fields, &selectors).await {
                Ok(readings) => {
                    let mut missing = fields
                        .iter()
                        .zip(&readings)
                        .filter(|((_, read), reading)| !read.optional && is_missing(read, reading));
                    match missing.next() {
                        None => break readings,
                        Some(((name, read), reading)) => not_found(name, read, reading, timeout),
                    }
                }
                Err(e) => self.passing(e)?,
            };
            if !wait.again().await {
                return Err(error.fact("url", self.scope.frame.url()));
            }
        };

        let mut row = Map::new();
        for ((name, read), reading) in fields.iter().zip(readings) {
            let value = self
                .cleaned(name, read, reading)
                .map_err(|e| e.fact("field", name.as_str()))?;
            row.insert(name.clone(), value);
        }
        self.row.extend(row);
        Ok(())
    }

    /// The value of a field, given what was read.
    fn cleaned(&self, name: &str, read: &Read, reading: Reading) -> Result<Value> {
        let base = url::Url::parse(&reading.base).ok();
        let field = self.fields.get(name);
        let mut values = Vec::new();
        for value in value_list(read, reading) {
            let value = clean::apply(value, &read.clean, read.optional, |text| self.text(text))?;
            values.push(match &base {
                Some(base) => absolute(value, field, base),
                None => value,
            });
        }
        Ok(if is_list(read) {
            values.into()
        } else {
            values.into_iter().next().unwrap_or_default()
        })
    }
}

/// Whether the field gets a list.
fn is_list(read: &Read) -> bool {
    read.all && !matches!(read.get, Get::Count | Get::Exists)
}

fn value_list(read: &Read, reading: Reading) -> Vec<Value> {
    match read.get {
        Get::Count => vec![reading.total.into()],
        Get::Exists => vec![(reading.total > 0).into()],
        _ => reading.values,
    }
}

/// Whether there is no value where there should be one.
fn is_missing(read: &Read, reading: &Reading) -> bool {
    !matches!(read.get, Get::Count | Get::Exists)
        && (reading.total == 0 || reading.values.iter().any(Value::is_null))
}

fn not_found(name: &str, read: &Read, reading: &Reading, timeout: Duration) -> Error {
    let selectors = read.at.as_ref().map(written);
    let element = match &selectors {
        Some(selectors) => selectors.join(" or "),
        None => "the current element".into(),
    };
    let message = if reading.total == 0 {
        format!("nothing matched {element}")
    } else {
        let get = rado_bot::Format::write(&read.get);
        format!("{element} has no {}", get.as_str().unwrap_or_default())
    };
    let message = format!("{name}: {message} within {} ms", timeout.as_millis());
    let error = Error::new(Code::NotFound, message).fact("field", name);
    match selectors {
        Some(selectors) => error.fact("selector", selectors),
        None => error,
    }
}

/// Makes a relative URL absolute if it is for a `url` field, or a list of them (ROW-6).
fn absolute(value: Value, field: Option<&Field>, base: &url::Url) -> Value {
    let kind = field.map(|field| match &field.items {
        Some(items) => items.r#type,
        None => field.r#type,
    });
    match (&value, kind) {
        (Value::String(url), Some(Type::Url)) => match base.join(url) {
            Ok(url) => String::from(url).into(),
            // `emit` reports it, unless another step changes it first.
            Err(_) => value,
        },
        _ => value,
    }
}

/// Reads every field once. Those that stay in one document are read in one call.
async fn read_all(
    scope: &Scope,
    fields: &IndexMap<String, Read>,
    selectors: &[Option<Vec<Query>>],
) -> Result<Vec<Reading>> {
    let mut readings: Vec<_> = fields.iter().map(|_| Reading::default()).collect();
    let mut together = Vec::new();
    let mut calls = Vec::new();
    for (i, (read, selectors)) in fields.values().zip(selectors).enumerate() {
        let stays =
            |query: &Query| query.segments.len() == 1 && (!query.page || scope.frame.is_main());
        match selectors {
            Some(queries) if !queries.iter().all(stays) => {
                readings[i] = read_across(scope, read, queries).await?;
            }
            _ => {
                together.push(i);
                calls.push(call(read, selectors.as_deref()));
            }
        }
    }
    if !calls.is_empty() {
        let read = read_here(scope, calls).await?;
        for (i, reading) in together.into_iter().zip(read) {
            readings[i] = reading;
        }
    }
    Ok(readings)
}

/// A field in the form `read.js` takes.
fn call(read: &Read, selectors: Option<&[Query]>) -> Value {
    let (get, name) = match &read.get {
        Get::Text => ("text", ""),
        Get::Html => ("html", ""),
        Get::Value => ("value", ""),
        Get::Attr(name) => ("attr", name.as_str()),
        Get::Css(name) => ("css", name.as_str()),
        Get::Count => ("count", ""),
        Get::Exists => ("exists", ""),
    };
    let selectors = selectors.map(|queries| {
        let queries = queries.iter();
        queries
            .map(|q| json!({ "page": q.page, "segment": to_json(&q.segments[0]) }))
            .collect::<Value>()
    });
    json!({ "selectors": selectors, "get": get, "name": name, "all": read.all })
}

async fn read_here(scope: &Scope, calls: Vec<Value>) -> Result<Vec<Reading>> {
    let args = [Value::Array(calls)];
    let results: Vec<Value> = match &scope.element {
        Some(element) => element.evaluate(&READ, &args).await?,
        None => scope.frame.call(&READ, &args).await?,
    };
    let reading = |mut result: Value| {
        if let Some(problem) = result["problem"].as_str() {
            return Err(Error::invalid_value(format!("invalid selector: {problem}")));
        }
        let values = match result["values"].take() {
            Value::Array(values) => values,
            _ => Vec::new(),
        };
        Ok(Reading {
            total: result["total"].as_u64().unwrap_or_default() as usize,
            values,
            base: result["base"].as_str().unwrap_or_default().to_owned(),
        })
    };
    results.into_iter().map(reading).collect()
}

/// Reads a field whose selectors enter iframes or shadow roots, or leave one.
async fn read_across(scope: &Scope, read: &Read, queries: &[Query]) -> Result<Reading> {
    let limit = match read.get {
        Get::Count | Get::Exists => 0,
        _ if read.all => usize::MAX,
        _ => 1,
    };
    let found = select::find(scope, queries, limit).await?;
    let mut reading = Reading {
        total: found.total,
        ..Default::default()
    };
    for element in found.elements {
        let itself = Read {
            all: false,
            ..read.clone()
        };
        let read = read_here(&element.scope(), vec![call(&itself, None)]).await?;
        for one in read {
            reading.values.extend(one.values);
            reading.base = one.base;
        }
        let _ = element.handle.dispose().await;
    }
    Ok(reading)
}
