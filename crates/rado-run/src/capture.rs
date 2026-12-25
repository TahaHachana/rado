//! Keeps what a page shows when a step fails (TRC-3).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rado_bot::Step;
use rado_cdp::{ErrorKind, Page, ScreenshotOptions};
use serde_json::{Value, json};
use tokio::time::{Instant, timeout};

use crate::error::Error;
use crate::run::Run;

/// How many errors of one step have the page kept.
pub(crate) const ERRORS: u32 = 10;
/// How many requests and messages are kept.
const LOG: usize = 50;
/// How long texts in the log can be.
const TEXT: usize = 2000;
/// How long a page may take to give each part. One that hangs must not hold the run.
const LIMIT: Duration = Duration::from_secs(3);

/// When to keep what the page shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Capture {
    #[default]
    Never,
    /// When a step fails: its first 10 errors, and the one that ends the run.
    Errors,
    /// After every step.
    Always,
}

/// What a page showed, without secrets.
#[derive(Debug)]
#[non_exhaustive]
pub struct PageFiles {
    /// A PNG, or why there is none.
    pub screenshot: Result<Vec<u8>, String>,
    /// Without what is in iframes and shadow roots.
    pub html: Option<String>,
    /// The page's `url`, and its last `requests` and `console` messages.
    pub log: Value,
}

/// The last requests and messages of a page.
#[derive(Debug, Clone, Default)]
pub(crate) struct Log(Arc<Mutex<Entries>>);

#[derive(Debug, Default)]
struct Entries {
    /// With the ids of the requests.
    requests: VecDeque<(String, Value)>,
    console: VecDeque<Value>,
}

impl Log {
    /// Listens to `page` from now on.
    pub fn of(page: &Page) -> Self {
        let log = Self::default();
        let entries = log.0.clone();
        page.on_request(move |request| {
            let entry = json!({
                "method": request.method(),
                "url": request.url(),
                "type": request.resource_type(),
            });
            let requests = &mut entries.lock().unwrap().requests;
            push(requests, (request.id().to_owned(), entry));
        });
        let entries = log.0.clone();
        page.on_response(move |response| {
            if let Some(request) = response.request() {
                let status = response.status().into();
                entries.lock().unwrap().add(request.id(), "status", status);
            }
        });
        let entries = log.0.clone();
        page.on_request_failed(move |request| {
            let why = request.failure().into();
            entries.lock().unwrap().add(request.id(), "failed", why);
        });
        let entries = log.0.clone();
        page.on_console(move |message| {
            let entry = json!({ "kind": message.kind, "text": message.text });
            push(&mut entries.lock().unwrap().console, entry);
        });
        let entries = log.0.clone();
        page.on_page_error(move |message| {
            let entry = json!({ "kind": "exception", "text": message });
            push(&mut entries.lock().unwrap().console, entry);
        });
        log
    }

    fn to_json(&self, url: &str) -> Value {
        let entries = self.0.lock().unwrap();
        let requests: Vec<_> = entries.requests.iter().map(|(_, entry)| entry).collect();
        json!({ "url": url, "requests": requests, "console": entries.console })
    }
}

impl Entries {
    /// Says more of a request.
    fn add(&mut self, id: &str, name: &str, value: Value) {
        // The last one: redirects have the same id.
        let entry = self.requests.iter_mut().rev().find(|(i, _)| i == id);
        if let Some((_, entry)) = entry {
            entry[name] = value;
        }
    }
}

fn push<T>(list: &mut VecDeque<T>, item: T) {
    if list.len() == LOG {
        list.pop_front();
    }
    list.push_back(item);
}

/// What a document holds.
#[derive(Debug, Default)]
struct Content {
    html: String,
    /// What the HTML does not have: the values of fields, and shadow roots.
    rest: Vec<String>,
}

impl Run<'_> {
    /// Keeps the page of a step that failed, if it has no attempts left. Must be called while the
    /// page is as the step left it.
    pub(crate) async fn keep_page(&mut self, step: &Step, error: &Error) {
        if self.options.capture == Capture::Never || self.files.is_some() {
            return;
        }
        let ends_run = error.is_final() || (self.last_attempt && self.absorbers == 0);
        let kept = self.kept.entry(step.common.id.0.clone()).or_default();
        if ends_run || (self.last_attempt && *kept < ERRORS) {
            *kept += 1;
            self.capture().await;
        }
    }

    /// Keeps the page as it is now.
    pub(crate) async fn capture(&mut self) {
        let started = Instant::now();
        let page = self.page.clone();
        if !page.is_closed() {
            self.files = self.files_of(&page).await.map(Arc::new);
        }
        // It is no part of the time that the step took.
        self.uncounted += started.elapsed();
    }

    async fn files_of(&mut self, page: &Page) -> Option<PageFiles> {
        let plan = self.plan;
        let secrets = &plan.secrets;
        let (html, has_secret) = self.contents(page).await;
        let screenshot = if has_secret {
            Err(SECRET.to_owned())
        } else {
            match timeout(LIMIT, page.screenshot(ScreenshotOptions::default())).await {
                Ok(Ok(image)) => Ok(image),
                Ok(Err(e)) if matches!(e.kind(), ErrorKind::TargetClosed { .. }) => return None,
                Ok(Err(e)) => Err(secrets.mask(&e.to_string())),
                Err(_) => Err("the page did not answer in time".to_owned()),
            }
        };
        // It may have got one while the picture was taken.
        let screenshot = match screenshot {
            Ok(_) if !secrets.is_empty() && self.contents(page).await.1 => Err(SECRET.to_owned()),
            other => other,
        };
        let mut log = self.log.to_json(&page.url());
        secrets.mask_value(&mut log);
        shorten(&mut log);
        Some(PageFiles {
            screenshot,
            html: html.map(|html| secrets.mask(&html)),
            log,
        })
    }

    /// Whether a secret is on the page, or may be.
    pub(crate) async fn shows_secret(&mut self, page: &Page) -> bool {
        self.contents(page).await.1
    }

    /// The HTML of the page, and whether a secret is anywhere in it. The page is not asked about
    /// the secret, since that would tell it.
    async fn contents(&mut self, page: &Page) -> (Option<String>, bool) {
        let plan = self.plan;
        let secrets = &plan.secrets;
        let main = page.main_frame();
        let mut html = None;
        let mut has_secret = false;
        for frame in page.frames() {
            let is_main = frame == main;
            if !is_main && secrets.is_empty() {
                continue;
            }
            let content = timeout(LIMIT, frame.call(include_str!("content.js"), &[])).await;
            let content: Option<Value> = content.ok().and_then(Result::ok);
            let Some(content) = content.map(Content::from) else {
                // What cannot be looked at may have one.
                has_secret |= !secrets.is_empty() && !frame.is_detached();
                continue;
            };
            has_secret |= secrets.are_in(&content.html);
            has_secret |= content.rest.iter().any(|text| secrets.are_in(text));
            if is_main {
                html = Some(content.html);
            }
        }
        (html, has_secret)
    }
}

/// Why there is no screenshot.
const SECRET: &str = "a secret is on the page";

impl From<Value> for Content {
    fn from(mut json: Value) -> Self {
        let text = |value: &mut Value| match value.take() {
            Value::String(text) => text,
            _ => String::new(),
        };
        let html = text(&mut json["html"]);
        let rest = match json["rest"].as_array_mut() {
            Some(rest) => rest.iter_mut().map(text).collect(),
            None => Vec::new(),
        };
        Self { html, rest }
    }
}

/// Cuts long texts in the log, such as `data:` URLs.
fn shorten(value: &mut Value) {
    match value {
        Value::String(text) => {
            if let Some((end, _)) = text.char_indices().nth(TEXT) {
                text.truncate(end);
                text.push_str("...");
            }
        }
        Value::Array(items) => items.iter_mut().for_each(shorten),
        Value::Object(object) => object.values_mut().for_each(shorten),
        _ => {}
    }
}
