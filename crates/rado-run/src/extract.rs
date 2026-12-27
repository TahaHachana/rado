//! The `extract` step: reads values from the page into the row (STP-3).

use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;
use std::time::Duration;

use indexmap::IndexMap;
use rado_bot::selector::Query;
use rado_bot::{Action, Field, Get, Read, Reference, Selector, Step, Type};
use rado_cdp::Frame;
use serde_json::{Map, Value, json};

use crate::clean;
use crate::error::{Code, Error};
use crate::run::{Result, Run, Wait, written};
use crate::select::{self, Element, Scope, to_json, with_query};

static READ: LazyLock<String> = LazyLock::new(|| {
    with_query(include_str!("read.js")).replace("/* TEXTS */", include_str!("texts.js"))
});

/// Reads the fields of several steps from several elements: a list per element of lists per step.
static READ_MANY: LazyLock<String> = LazyLock::new(|| {
    let read = &*READ;
    format!(
        "function(steps, ...elements) {{
            const read = {read};
            return elements.map((el) => steps.map((fields) => read.call(el, fields)));
        }}"
    )
});

/// What the page gave for a field.
#[derive(Debug, Default)]
pub(crate) struct Reading {
    /// Which of the selectors matched.
    selector: usize,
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
        id: &str,
        fields: &IndexMap<String, Read>,
        timeout: Duration,
    ) -> Result<()> {
        if let Some(readings) = self.take_read(id, fields) {
            return self.keep(fields, readings);
        }
        let mut selectors = Vec::new();
        for read in fields.values() {
            let queries = |at: &Option<Selector>| {
                let at = at.as_ref();
                at.map(|at| self.queries(at)).transpose()
            };
            selectors.push(Selectors {
                at: queries(&read.at)?,
                until: queries(&read.until)?,
            });
        }
        let mut wait = Wait::new(timeout);
        let readings = loop {
            let mut absent = None;
            let error = match read_all(&self.scope, fields, &selectors).await {
                Ok(readings) => match missing(fields, &readings) {
                    None => break readings,
                    Some(((name, read), reading)) => {
                        absent = read.at.as_ref().filter(|_| reading.total == 0);
                        not_found(name, read, reading, timeout)
                    }
                },
                Err(e) => self.passing(e)?,
            };
            if !wait.again().await {
                let error = match absent {
                    Some(selector) => self.explain(error, selector).await,
                    None => error,
                };
                return Err(error.fact("url", self.scope.frame.url()));
            }
        };

        self.keep(fields, readings)
    }

    /// Puts what was read in the row.
    fn keep(&mut self, fields: &IndexMap<String, Read>, readings: Vec<Reading>) -> Result<()> {
        let mut row = Vec::new();
        let mut facts = Map::new();
        let mut result = Ok(());
        for ((name, read), reading) in fields.iter().zip(readings) {
            let mut fact = Map::new();
            if let Some(selector) = read.at.as_ref().and_then(|at| at.0.get(reading.selector)) {
                fact.insert("selector".into(), selector.to_string().into());
                fact.insert("matched".into(), reading.total.into());
            }
            let value = self.cleaned(name, read, reading);
            if let Ok(value) = &value {
                fact.insert("value".into(), self.short(value));
            }
            facts.insert(name.clone(), fact.into());
            match value {
                Ok(value) => row.push((name, value)),
                Err(mut e) => {
                    if e.code == Code::InvalidValue {
                        e = e.map(|message| format!("{name}: {message}"), |_| ());
                    }
                    result = Err(e.fact("field", name.as_str()));
                    break;
                }
            }
        }
        self.facts.insert("fields".into(), facts.into());
        if result.is_ok() {
            for (name, value) in row {
                self.row.set(name, value, self.current);
            }
        }
        result
    }

    /// What was read ahead for a step, unless something was missing: that is looked for again,
    /// and waited for.
    fn take_read(&mut self, id: &str, fields: &IndexMap<String, Read>) -> Option<Vec<Reading>> {
        let ahead = self.ahead.as_mut()?;
        let readings = ahead.remove(id);
        let readings = readings.filter(|readings| missing(fields, readings).is_none());
        if readings.is_none() {
            self.missed = true;
        }
        readings
    }

    /// How to read many elements in one call for the `steps` of a loop (PERF-2). `None` if they do
    /// anything that could change the page, or that depends on what they did before.
    pub(crate) fn read_ahead<'s>(&self, steps: &'s [Step], frame: &Frame) -> Option<ReadAhead<'s>> {
        let mut ahead = ReadAhead::default();
        for step in steps {
            let fields = match &step.action {
                Action::Extract(extract) => &extract.fields,
                Action::Set(_) | Action::Emit(_) | Action::Stop(_) | Action::Fail(_) => continue,
                _ => return None,
            };
            let mut calls = Vec::new();
            for read in fields.values() {
                let (at, until) = (read.at.as_ref(), read.until.as_ref());
                let [queries, until] = [at, until].map(|selector| match selector {
                    Some(selector) => self.constant_queries(selector).map(Some),
                    None => Some(None),
                });
                let (queries, until) = (queries?, until?);
                let stays = |query: &Query| stays(query, frame);
                if !queries.iter().chain(&until).flatten().all(stays) {
                    return None;
                }
                calls.push(call(read, queries.as_deref(), until.as_deref()));
            }
            ahead.steps.push(&step.common.id.0);
            ahead.calls.push(calls.into());
        }
        (!ahead.steps.is_empty()).then_some(ahead)
    }

    /// The selectors, if they stay the same all through a loop.
    fn constant_queries(&self, selector: &Selector) -> Option<Vec<Query>> {
        let value = |reference: &Reference| match reference {
            Reference::Row(_) | Reference::Var(_) | Reference::LoopIndex => Err(String::new()),
            _ => self.value_text(reference),
        };
        let selectors = selector.0.iter();
        selectors.map(|s| Query::fill(s, value).ok()).collect()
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
    read.get == Get::TextNodes || (read.all && !matches!(read.get, Get::Count | Get::Exists))
}

fn value_list(read: &Read, reading: Reading) -> Vec<Value> {
    match read.get {
        Get::Count => vec![reading.total.into()],
        Get::Exists => vec![(reading.total > 0).into()],
        _ => reading.values,
    }
}

/// The first field that has no value where it should have one.
fn missing<'f, 'g>(
    fields: &'f IndexMap<String, Read>,
    readings: &'g [Reading],
) -> Option<((&'f String, &'f Read), &'g Reading)> {
    let mut fields = fields.iter().zip(readings);
    fields.find(|((_, read), reading)| !read.optional && is_missing(read, reading))
}

/// Whether a selector finds elements only in the document it starts from.
fn stays(query: &Query, frame: &Frame) -> bool {
    query.segments.len() == 1 && (!query.page || frame.is_main())
}

/// The selectors of a field, with their references filled in.
struct Selectors {
    at: Option<Vec<Query>>,
    until: Option<Vec<Query>>,
}

/// What the `extract` steps of a loop read from each element.
#[derive(Debug, Default)]
pub(crate) struct ReadAhead<'s> {
    /// The ids of the steps.
    steps: Vec<&'s str>,
    /// For each step, its fields as `read.js` takes them.
    calls: Vec<Value>,
}

/// What was read from one element, by the id of the step.
pub(crate) type Ahead = HashMap<String, Vec<Reading>>;

impl ReadAhead<'_> {
    /// Reads `elements`, which are in one frame, in one call.
    pub async fn read(&self, elements: &[&Element]) -> Result<VecDeque<Ahead>> {
        let Some(first) = elements.first() else {
            return Ok(VecDeque::new());
        };
        let handles: Vec<_> = elements.iter().map(|e| &e.handle).collect();
        let calls = [Value::from(self.calls.clone())];
        let results = first.handle.evaluate_with(&READ_MANY, &calls, &handles);
        let results: Vec<Vec<Vec<Value>>> = results.await?;
        let element = |steps: Vec<Vec<Value>>| {
            let steps = self.steps.iter().zip(steps);
            steps
                .map(|(id, fields)| {
                    let readings = fields.into_iter().map(reading).collect::<Result<_>>()?;
                    Ok(((*id).to_owned(), readings))
                })
                .collect()
        };
        results.into_iter().map(element).collect()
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
    } else if let Some(until) = &read.until {
        format!(
            "nothing matched {} after {element}",
            written(until).join(" or ")
        )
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
    selectors: &[Selectors],
) -> Result<Vec<Reading>> {
    let mut readings: Vec<_> = fields.iter().map(|_| Reading::default()).collect();
    let mut together = Vec::new();
    let mut calls = Vec::new();
    for (i, (read, selectors)) in fields.values().zip(selectors).enumerate() {
        let stays = |query: &Query| stays(query, &scope.frame);
        let Selectors { at, until } = selectors;
        if at.iter().chain(until).flatten().all(stays) {
            together.push(i);
            calls.push(call(read, at.as_deref(), until.as_deref()));
        } else {
            readings[i] = read_across(scope, read, selectors).await?;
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
fn call(read: &Read, at: Option<&[Query]>, until: Option<&[Query]>) -> Value {
    let (get, name) = match &read.get {
        Get::Text => ("text", ""),
        Get::Html => ("html", ""),
        Get::Value => ("value", ""),
        Get::Attr(name) => ("attr", name.as_str()),
        Get::Css(name) => ("css", name.as_str()),
        Get::Count => ("count", ""),
        Get::Exists => ("exists", ""),
        Get::TextNodes => ("text_nodes", ""),
        Get::Range => ("range", ""),
    };
    let written = |queries: &[Query]| {
        let queries = queries.iter();
        queries
            .map(|q| json!({ "page": q.page, "segment": to_json(&q.segments[0]) }))
            .collect::<Value>()
    };
    json!({ "selectors": at.map(written), "until": until.map(written), "get": get, "name": name, "all": read.all })
}

async fn read_here(scope: &Scope, calls: Vec<Value>) -> Result<Vec<Reading>> {
    let args = [Value::Array(calls)];
    let results: Vec<Value> = match &scope.element {
        Some(element) => element.evaluate(&READ, &args).await?,
        None => scope.frame.call(&READ, &args).await?,
    };
    results.into_iter().map(reading).collect()
}

/// What `read.js` returned for a field.
fn reading(mut result: Value) -> Result<Reading> {
    if let Some(problem) = result["problem"].as_str() {
        return Err(Error::invalid_value(format!("invalid selector: {problem}")));
    }
    let values = match result["values"].take() {
        Value::Array(values) => values,
        _ => Vec::new(),
    };
    Ok(Reading {
        selector: result["selector"].as_u64().unwrap_or_default() as usize,
        total: result["total"].as_u64().unwrap_or_default() as usize,
        values,
        base: result["base"].as_str().unwrap_or_default().to_owned(),
    })
}

/// Reads a field whose selectors enter iframes or shadow roots, or leave one.
async fn read_across(scope: &Scope, read: &Read, selectors: &Selectors) -> Result<Reading> {
    let limit = match read.get {
        Get::Count | Get::Exists => 0,
        _ if read.all => usize::MAX,
        _ => 1,
    };
    let mut reading = Reading::default();
    let found = match (&selectors.at, &scope.element) {
        (Some(queries), _) => {
            let found = select::find(scope, queries, limit).await?;
            (reading.selector, reading.total) = (found.selector, found.total);
            found.elements
        }
        (None, element) => {
            reading.total = 1;
            let handle = element.clone();
            let element = handle.map(|handle| Element {
                frame: scope.frame.clone(),
                handle,
            });
            if element.is_none() {
                // Nothing comes after a whole document.
                reading.values.push(Value::Null);
            }
            element.into_iter().collect()
        }
    };
    // For each selector of `until`, what it finds.
    let mut ends = Vec::new();
    for query in selectors.until.iter().flatten() {
        let query = std::slice::from_ref(query);
        ends.push(select::find(scope, query, usize::MAX).await?.elements);
    }
    let itself = [Value::from(vec![call(read, None, None)])];
    for element in found {
        let mut one = Reading::default();
        for ends in ends.iter().map(Some).chain(ends.is_empty().then_some(None)) {
            // An element of another document does not come after this one.
            let near = ends.into_iter().flatten();
            let near = near.filter(|end| end.frame == element.frame);
            let near: Vec<_> = near.map(|end| &end.handle).collect();
            let read = element.handle.evaluate_with(&READ, &itself, &near).await?;
            let read: Vec<Value> = read;
            one = read
                .into_iter()
                .map(self::reading)
                .next()
                .transpose()?
                .unwrap_or_default();
            if !one.values.iter().any(Value::is_null) {
                break;
            }
        }
        reading.values.extend(one.values);
        reading.base = one.base;
        if selectors.at.is_some() {
            let _ = element.handle.dispose().await;
        }
    }
    for end in ends.into_iter().flatten() {
        let _ = end.handle.dispose().await;
    }
    Ok(reading)
}
