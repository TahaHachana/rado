//! Scripts in stages (FLW-10). They run in Chrome, many rows at a time, since asking it for each
//! row would take longer than most scripts.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rado_bot::stage::{Set, Stage, Test, Work as Defined};
use rado_cdp::{BrowserContext, Page};
use serde_json::{Map, Value, json};

use super::work::Row;
use super::{Chain, Running, Shared, StageCount, Tell};
use crate::browser::SharedBrowser;
use crate::error::{Code, Error};
use crate::run::Result;
use crate::script::{NAME, body, expression, is_expression, with_line};

/// How many rows go to Chrome at once, at most. As many may wait.
const MOST: usize = 100;
/// How long a script may take for a row, as steps have it by default.
const LIMIT: Duration = Duration::from_secs(10);
/// How long to wait for a page to close. One whose script never ends takes its time.
const CLOSING: Duration = Duration::from_secs(2);

/// The scripts of a stage, without those that are there twice.
pub fn scripts_of(stage: &Defined) -> Vec<&str> {
    fn in_test<'f>(test: &'f Test, codes: &mut Vec<&'f str>) {
        match test {
            Test::Js(code) => codes.push(&code.0),
            Test::All(tests) | Test::Any(tests) => {
                tests.iter().for_each(|test| in_test(test, codes));
            }
            Test::Not(test) => in_test(test, codes),
            _ => {}
        }
    }
    fn in_set(set: &Set) -> impl Iterator<Item = &str> {
        let scripts = set.fields.values().filter_map(|field| field.0.js.as_ref());
        scripts.map(|code| code.0.as_str())
    }
    let mut codes = Vec::new();
    match stage {
        Defined::Set(set) => codes.extend(in_set(set)),
        Defined::Filter(filter) => in_test(&filter.when, &mut codes),
        _ => {}
    }
    let mut once: Vec<&str> = Vec::new();
    for code in codes {
        if !once.contains(&code) {
            once.push(code);
        }
    }
    once
}

/// What the scripts of a stage gave for a row. An error only counts once the value is used.
#[derive(Clone, Copy, Default)]
pub struct Answers<'a> {
    codes: &'a [&'a str],
    values: &'a [Result<Value>],
}

impl Answers<'_> {
    pub fn of(&self, code: &str) -> Result<Value> {
        let at = self.codes.iter().position(|known| *known == code);
        match at.and_then(|at| self.values.get(at)) {
            Some(value) => value.clone(),
            None => Err(Error::new(Code::ScriptError, "the script did not run")),
        }
    }
}

/// A page to run scripts in, and what they need there.
struct Scripts<'f> {
    browser: Arc<SharedBrowser>,
    codes: Vec<&'f str>,
    /// Whether to tell only if the result is something true.
    is_test: bool,
    input: Map<String, Value>,
    /// Opened by the first rows.
    place: Option<Blank>,
    /// How many rows to take at a time.
    size: usize,
}

struct Blank {
    context: BrowserContext,
    page: Page,
    /// A function for each script, which takes the input and the rows.
    functions: Vec<String>,
    is_used: bool,
}

/// For each row, what each script gave.
type Given = Vec<Vec<Result<Value>>>;

impl Scripts<'_> {
    /// Runs all scripts for some rows. An error is one that has nothing to do with the rows.
    async fn run(&mut self, rows: &[Value]) -> Result<Given> {
        let mut given: Given = rows.iter().map(|_| Vec::new()).collect();
        for i in 0..self.codes.len() {
            let answers = match self.call(i, rows).await? {
                Ok(answers) => {
                    self.size = (self.size * 2).min(MOST);
                    answers
                }
                Err(error) if rows.len() == 1 => vec![Err(error)],
                // One of them is to blame, so each has to show for itself.
                Err(_) => {
                    self.size = 1;
                    let mut answers = Vec::new();
                    for row in rows {
                        match self.call(i, std::slice::from_ref(row)).await? {
                            Ok(answer) => answers.extend(answer),
                            Err(error) => answers.push(Err(error)),
                        }
                    }
                    answers
                }
            };
            for (given, answer) in given.iter_mut().zip(answers) {
                given.push(answer);
            }
        }
        Ok(given)
    }

    /// Runs a script for some rows. The inner error is one of the rows, and says not which.
    async fn call(
        &mut self,
        i: usize,
        rows: &[Value],
    ) -> Result<std::result::Result<Vec<Result<Value>>, Error>> {
        loop {
            let place = match self.place.take() {
                Some(place) => place,
                None => self.open().await?,
            };
            let place = self.place.insert(place);
            let was_used = std::mem::replace(&mut place.is_used, true);
            let args = json!([self.input, rows]);
            let frame = place.page.main_frame();
            let call = frame.evaluate_with::<Vec<(bool, Value)>, _>(&place.functions[i], &args);
            let error = match tokio::time::timeout(LIMIT, call).await {
                Ok(Ok(answers)) if answers.len() == rows.len() => {
                    let answers = answers.into_iter().map(|(is_ok, value)| match is_ok {
                        true => Ok(value),
                        false => {
                            let message = value.as_str().unwrap_or_default();
                            Err(with_line(Error::new(Code::ScriptError, message)))
                        }
                    });
                    return Ok(Ok(answers.collect()));
                }
                Ok(Ok(_)) => Error::new(Code::ScriptError, "the script changed how rado runs it"),
                Ok(Err(error)) => with_line(error.into()),
                Err(_) => {
                    let message = format!("the script did not end within {} ms", LIMIT.as_millis());
                    Error::new(Code::Timeout, message)
                }
            };
            self.close().await;
            // A script for a row before may have led the page elsewhere.
            if !was_used || error.code == Code::Timeout {
                return Ok(Err(error));
            }
        }
    }

    async fn open(&self) -> Result<Blank> {
        let (context, page) = self.browser.blank().await?;
        let mut functions = Vec::new();
        for code in &self.codes {
            let inner = match is_expression(&page.main_frame(), code).await? {
                true => expression(code),
                false => body(code),
            };
            let value = match self.is_test {
                true => "!!(await $run(structuredClone($input), $row))",
                false => "(await $run(structuredClone($input), $row)) ?? null",
            };
            // The code starts on the second line, as `NAME` in stack traces has it.
            functions.push(format!(
                "async ([$input, $rows]) => {{ const $run = async (input, row) => {{ const code = {inner}; return await code(); }}; \
                 const $out = []; for (const $row of $rows) {{ \
                 try {{ $out.push([true, {value}]); }} \
                 catch (e) {{ $out.push([false, String(e?.stack ?? e)]); }} }} return $out;\n//# sourceURL={NAME}\n}}"
            ));
        }
        Ok(Blank {
            context,
            page,
            functions,
            is_used: false,
        })
    }

    async fn close(&mut self) {
        if let Some(place) = self.place.take() {
            let _ = tokio::time::timeout(CLOSING, place.context.close()).await;
        }
    }
}

/// Rows at Chrome.
type Working<'f> = Pin<Box<dyn Future<Output = (Scripts<'f>, Result<Given>)> + Send + 'f>>;

/// A stage with scripts, and the chain that gives its rows.
pub struct ScriptSource<'f> {
    pub running: Running<'f>,
    before: Box<Chain<'f>>,
    is_before_over: bool,
    /// Why no more rows come.
    failed: Option<Error>,
    codes: Vec<&'f str>,
    /// Not here while they run.
    scripts: Option<Scripts<'f>>,
    waiting: VecDeque<Row>,
    /// The rows that are at Chrome.
    away: Vec<Row>,
    working: Option<Working<'f>>,
    since: Instant,
}

impl<'f> ScriptSource<'f> {
    pub fn new(running: Running<'f>, stage: &'f Stage, before: Chain<'f>) -> Self {
        Self {
            running,
            before: Box::new(before),
            is_before_over: false,
            failed: None,
            codes: scripts_of(&stage.work),
            scripts: None,
            waiting: VecDeque::new(),
            away: Vec::new(),
            working: None,
            since: Instant::now(),
        }
    }

    pub fn counts(&self, counts: &mut Vec<StageCount>) {
        self.before.counts(counts);
        let mut count = self.running.count();
        if self.working.is_some() {
            count.time += self.since.elapsed();
        }
        counts.push(count);
    }

    pub fn end(&mut self) {
        self.working = None;
        self.waiting.clear();
        self.away.clear();
        self.running.ready.clear();
        self.running.is_over = true;
        self.before.end();
    }

    pub async fn close(&mut self) {
        if let Some(scripts) = &mut self.scripts {
            scripts.close().await;
        }
        Box::pin(self.before.close()).await;
    }

    /// Gets rows ready, or finds that there are no more. Nothing is lost if it is dropped while
    /// it waits.
    pub async fn pull(&mut self, shared: &Shared, tell: &mut Tell<'_>) -> Result<()> {
        loop {
            if !self.running.ready.is_empty() {
                return Ok(());
            }
            // All that are there already go together.
            while self.working.is_none() && self.wants_more() {
                let row = tokio::select! {
                    biased;
                    row = Box::pin(self.before.next(shared, tell)) => row,
                    () = std::future::ready(()) => break,
                };
                self.came(row);
            }
            if self.working.is_none() {
                if !self.waiting.is_empty() {
                    self.start(shared);
                } else if self.is_before_over {
                    self.running.is_over = true;
                    return self.failed.take().map_or(Ok(()), Err);
                }
            }
            let wants_more = self.wants_more();
            let working = async {
                match &mut self.working {
                    Some(working) => working.await,
                    None => std::future::pending().await,
                }
            };
            let before = async {
                match wants_more {
                    true => Box::pin(self.before.next(shared, tell)).await,
                    false => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                (scripts, given) = working => {
                    self.working = None;
                    self.running.time += self.since.elapsed();
                    let codes = &self.codes;
                    let id = &self.running.id;
                    let result = given.map_err(|e| e.at(id, String::new)).and_then(|given| {
                        for (row, values) in std::mem::take(&mut self.away).into_iter().zip(&given) {
                            let answers = Answers { codes, values };
                            self.running.take(row, answers, shared, tell)?;
                        }
                        Ok(())
                    });
                    self.scripts = Some(scripts);
                    if let Err(error) = result {
                        // Told after the rows before it.
                        self.failed = Some(error);
                        self.is_before_over = true;
                        self.waiting.clear();
                    }
                }
                row = before => self.came(row),
            }
        }
    }

    fn wants_more(&self) -> bool {
        !self.is_before_over && self.waiting.len() < MOST
    }

    fn came(&mut self, row: Result<Option<Row>>) {
        match row {
            Ok(Some(row)) => self.waiting.push_back(row),
            Ok(None) => self.is_before_over = true,
            Err(error) => {
                self.failed = Some(error);
                self.is_before_over = true;
            }
        }
    }

    /// Sends the rows that wait to Chrome.
    fn start(&mut self, shared: &Shared) {
        let mut scripts = self.scripts.take().unwrap_or_else(|| Scripts {
            browser: shared.scripts.clone(),
            codes: self.codes.clone(),
            is_test: matches!(self.running.stage.work, Defined::Filter(_)),
            input: shared.open_inputs.clone(),
            place: None,
            size: MOST,
        });
        let count = self.waiting.len().min(scripts.size);
        self.away = self.waiting.drain(..count).collect();
        let rows = self
            .away
            .iter()
            .map(|row| Value::Object(row.fields.clone()));
        let rows: Vec<_> = rows.collect();
        self.since = Instant::now();
        self.working = Some(Box::pin(async move {
            let given = scripts.run(&rows).await;
            (scripts, given)
        }));
    }
}
