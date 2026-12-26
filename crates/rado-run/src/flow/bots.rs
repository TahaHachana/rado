//! Runs a bot for each row (FLW-6, FLW-15, FLW-16).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use rado_bot::stage::{Names, OnRowError, RunBot, Stage, Work as Defined};
use rado_bot::{Bot, Data, Input, Reference, Type};
use serde_json::{Map, Value};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use super::work::Row;
use super::{Chain, FlowEvent, Shared, StageCount, Tell};
use crate::browser::SharedBrowser;
use crate::error::{Code, Error};
use crate::event::Event;
use crate::run::{Next, Options, Plan, Result, fill};

/// How many rows may wait before a stage, or in it for one that takes long.
const AHEAD: usize = 100;
/// How many bots run at the same time in a flow.
const MOST: usize = 16;

/// How many runs of each bot stage go at the same time. All together have [`MOST`], but each has
/// one: stages that waited for each other could all stand still.
pub fn shares(stages: &[Stage]) -> HashMap<&str, usize> {
    fn collect<'f>(stages: &'f [Stage], shares: &mut Vec<(&'f str, usize)>) {
        for stage in stages {
            match &stage.work {
                Defined::RunBot(run) => {
                    let parallel = run.parallel.map_or(1, |parallel| parallel.get() as usize);
                    shares.push((&stage.common.id.0, parallel));
                }
                Defined::Merge(merge) => {
                    for source in &merge.sources {
                        collect(source, shares);
                    }
                }
                Defined::Join(join) => collect(&join.stages, shares),
                _ => {}
            }
        }
    }
    let mut shares = Vec::new();
    collect(stages, &mut shares);
    while shares.iter().map(|(_, share)| share).sum::<usize>() > MOST {
        match shares.iter_mut().max_by_key(|(_, share)| *share) {
            Some((_, share)) if *share > 1 => *share -= 1,
            _ => break,
        }
    }
    shares.into_iter().collect()
}

/// What a run tells the stage, with the number of the row that it is for.
type Told = (u64, Tale);

enum Tale {
    Row(Row),
    Absorbed(Error),
    Warning(String),
    Saved(String),
    /// It failed and starts again, so its rows so far do not count.
    Again,
    Ended(Option<Error>),
}

/// A row that came in, and what its run gave so far.
struct Slot {
    number: u64,
    row: Row,
    found: Vec<Row>,
    /// Set when the run is over, with why it failed.
    ended: Option<Option<Error>>,
}

pub struct BotSource<'f> {
    pub stage: &'f Stage,
    run: &'f RunBot,
    bot: &'f Bot,
    /// The fields to take: their new names, and those that the bot has.
    fields: Vec<(&'f str, &'f str)>,
    /// What gives the rows to run for. The first stage has none, and runs once.
    before: Option<Box<Chain<'f>>>,
    /// Why no more rows come from there.
    failed: Option<Error>,
    is_before_over: bool,
    parallel: usize,
    waiting: VecDeque<Row>,
    /// Those that have a run, in the order in which they came.
    slots: VecDeque<Slot>,
    runs: FuturesUnordered<Pin<Box<dyn Future<Output = ()> + Send + 'f>>>,
    tell: UnboundedSender<Told>,
    told: UnboundedReceiver<Told>,
    /// Ends all runs once it is true.
    stop: watch::Sender<bool>,
    pub ready: VecDeque<Row>,
    pub is_over: bool,
    came: u64,
    went: u64,
    dropped: u64,
}

impl<'f> BotSource<'f> {
    pub fn new(
        stage: &'f Stage,
        run: &'f RunBot,
        bot: &'f Bot,
        before: Option<Chain<'f>>,
        parallel: usize,
    ) -> Self {
        let fields = match &run.fields {
            Some(Names(names)) => names
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect(),
            None => bot
                .output
                .keys()
                .map(|n| (n.as_str(), n.as_str()))
                .collect(),
        };
        let (tell, told) = unbounded_channel();
        let is_first = before.is_none();
        Self {
            stage,
            run,
            bot,
            fields,
            before: before.map(Box::new),
            failed: None,
            is_before_over: is_first,
            parallel,
            // The first stage runs for a row without fields.
            waiting: is_first.then(Row::new).into_iter().collect(),
            slots: VecDeque::new(),
            runs: FuturesUnordered::new(),
            tell,
            told,
            stop: watch::Sender::new(false),
            ready: VecDeque::new(),
            is_over: false,
            came: 0,
            went: 0,
            dropped: 0,
        }
    }

    fn is_first(&self) -> bool {
        self.before.is_none()
    }

    /// Whether the rows of a run wait for its end, since they do not count if it fails.
    fn holds(&self) -> bool {
        let common = &self.stage.common;
        let may_drop = common.on_error != OnRowError::Fail && !self.is_first();
        self.run.into.is_some() || common.retry > 0 || may_drop
    }

    pub fn counts(&self, counts: &mut Vec<StageCount>) {
        if let Some(before) = &self.before {
            before.counts(counts);
        }
        counts.push(StageCount {
            stage: self.stage.common.id.0.clone(),
            came: (!self.is_first()).then_some(self.came),
            went: self.went,
            dropped: self.dropped,
        });
    }

    /// Ends all runs, since nobody needs more rows. [`close`](Self::close) waits for them.
    pub fn end(&mut self) {
        self.stop.send_replace(true);
        self.waiting.clear();
        self.slots.clear();
        self.ready.clear();
        self.is_over = true;
        if let Some(before) = &mut self.before {
            before.end();
        }
    }

    /// Lets the runs close their pages.
    pub async fn close(&mut self) {
        while self.runs.next().await.is_some() {}
        if let Some(before) = &mut self.before {
            Box::pin(before.close()).await;
        }
    }

    /// Gets rows ready, or finds that there are no more. Nothing is lost if it is dropped while
    /// it waits.
    pub async fn pull(&mut self, shared: &Shared, tell: &mut Tell<'_>) -> Result<()> {
        loop {
            self.settle(tell)?;
            if !self.ready.is_empty() {
                return Ok(());
            }
            while self.runs.len() < self.parallel
                && self.slots.len() < AHEAD
                && let Some(row) = self.waiting.pop_front()
            {
                self.start(row, shared, tell);
            }
            // One that could not start is over already.
            if self.slots.front().is_some_and(|slot| slot.ended.is_some()) {
                continue;
            }
            if self.slots.is_empty() && self.waiting.is_empty() && self.is_before_over {
                self.is_over = true;
                return match self.failed.take() {
                    Some(error) => Err(error),
                    None => Ok(()),
                };
            }
            let wants_more = !self.is_before_over && self.waiting.len() < AHEAD;
            let before = async {
                match &mut self.before {
                    Some(before) if wants_more => Box::pin(before.next(shared, tell)).await,
                    _ => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                Some(told) = self.told.recv() => {
                    self.hear(told, tell);
                    while let Ok(told) = self.told.try_recv() {
                        self.hear(told, tell);
                    }
                }
                Some(()) = self.runs.next() => {}
                row = before => match row {
                    Ok(Some(row)) => self.waiting.push_back(row),
                    Ok(None) => self.is_before_over = true,
                    // The rows that came before it are still worth their runs.
                    Err(error) => {
                        self.failed = Some(error);
                        self.is_before_over = true;
                    }
                },
            }
        }
    }

    fn hear(&mut self, (number, tale): Told, tell: &mut Tell<'_>) {
        let place = |error: Error| self.place(error, number);
        match tale {
            Tale::Absorbed(error) => return tell.absorb(std::iter::once(place(error))),
            Tale::Warning(message) => {
                return tell.warn(&format!("{}: {message}", self.stage.common.id.0));
            }
            Tale::Saved(path) => {
                tell.saved.insert(path);
                let _ = (tell.on_event)(FlowEvent::Saved);
                return;
            }
            _ => {}
        }
        let first = self.slots.front().map_or(0, |slot| slot.number);
        let slot = number.checked_sub(first).map(|at| at as usize);
        let Some(slot) = slot.and_then(|at| self.slots.get_mut(at)) else {
            return;
        };
        match tale {
            Tale::Row(row) => slot.found.push(row),
            Tale::Again => slot.found.clear(),
            Tale::Ended(error) => slot.ended = Some(error),
            _ => {}
        }
    }

    /// Says which row of which stage an error belongs to.
    fn place(&self, error: Error, number: u64) -> Error {
        let position = match self.is_first() {
            true => String::new(),
            false => format!("row {number}"),
        };
        error.at(&self.stage.common.id.0, || position)
    }

    /// Makes rows ready, as far as the runs before are over.
    fn settle(&mut self, tell: &mut Tell<'_>) -> Result<()> {
        while let Some(mut slot) = self.slots.pop_front() {
            if !self.holds() {
                for found in std::mem::take(&mut slot.found) {
                    let row = self.with_fields(slot.row.clone(), found);
                    self.give(row);
                }
            }
            let Some(error) = slot.ended.take() else {
                self.slots.push_front(slot);
                return Ok(());
            };
            if let Some(error) = error {
                let error = self.place(error, slot.number);
                let on_error = self.stage.common.on_error;
                if on_error == OnRowError::Fail {
                    // Those before it were given, so this is told after them.
                    self.failed = Some(error);
                    self.is_before_over = true;
                    self.waiting.clear();
                    self.slots.clear();
                    self.stop.send_replace(true);
                    return Ok(());
                }
                tell.absorb(std::iter::once(error));
                if !self.is_first() {
                    match on_error {
                        OnRowError::Continue => self.give_null(slot.row),
                        _ => self.dropped += 1,
                    }
                    continue;
                }
                // What the first stage found until then is all there is.
            }
            if let Some(into) = &self.run.into {
                let items = slot.found.into_iter();
                let items = items.map(|found| self.with_fields(Row::new(), found).into());
                let items = Value::Array(items.collect());
                slot.row.insert(into.clone(), items);
                self.give(slot.row);
            } else {
                for found in slot.found {
                    let row = self.with_fields(slot.row.clone(), found);
                    self.give(row);
                }
            }
        }
        Ok(())
    }

    fn give(&mut self, row: Row) {
        self.went += 1;
        self.ready.push_back(row);
    }

    fn with_fields(&self, mut row: Row, mut found: Row) -> Row {
        // Two may take the same field.
        let is_each_once = self.run.fields.is_none();
        for (name, there) in &self.fields {
            let value = match is_each_once {
                true => found.get_mut(*there).map(Value::take),
                false => found.get(*there).cloned(),
            };
            row.insert((*name).to_owned(), value.unwrap_or_default());
        }
        row
    }

    fn give_null(&mut self, mut row: Row) {
        match &self.run.into {
            Some(into) => {
                row.insert(into.clone(), Value::Null);
            }
            None => {
                let names = self.fields.iter();
                row.extend(names.map(|(name, _)| ((*name).to_owned(), Value::Null)));
            }
        }
        self.give(row);
    }

    /// Starts the run for a row.
    fn start(&mut self, row: Row, shared: &Shared, tell: &Tell<'_>) {
        let number = self.came;
        self.came += 1;
        let inputs = self.inputs(&row, shared, &tell.saved);
        let ended = match inputs {
            Ok(inputs) => {
                let run = OneRun {
                    bot: self.bot,
                    path: &self.run.bot.0,
                    inputs,
                    number,
                    flow: shared.values.id.clone(),
                    stage: &self.stage.common.id.0,
                    retry: self.stage.common.retry,
                    browser: shared.browser.clone(),
                    options: shared.options.clone(),
                    tell: self.tell.clone(),
                };
                self.runs.push(Box::pin(run.go(self.stop.subscribe())));
                None
            }
            Err(error) => Some(Some(in_bot(&error, &self.run.bot.0, None))),
        };
        self.slots.push_back(Slot {
            number,
            row,
            found: Vec::new(),
            ended,
        });
    }

    /// The inputs of the bot for a row.
    fn inputs(
        &self,
        row: &Row,
        shared: &Shared,
        saved: &HashSet<String>,
    ) -> Result<Map<String, Value>> {
        let value_of = |reference: &Reference| shared.values.of(reference, row);
        let mut inputs = Map::new();
        for (name, data) in &self.run.with {
            let value = match self.bot.inputs.get(name) {
                Some(input) if holds_file(input) => {
                    let folder = shared.options.files.as_deref();
                    let folder = folder.unwrap_or(Path::new(crate::files::FILES));
                    files(data, &value_of, folder, saved)
                }
                _ => fill(data, &value_of),
            };
            let value =
                value.map_err(|e| e.map(|message| format!("input {name}: {message}"), |_| {}))?;
            inputs.insert(name.clone(), value);
        }
        // Reported like any other error of the row, by the first.
        let plan = Plan::new(self.bot, &inputs);
        match plan.err().and_then(|errors| errors.into_iter().next()) {
            Some(error) => Err(Error::invalid_value(error.message.clone())),
            None => Ok(inputs),
        }
    }
}

fn holds_file(input: &Input) -> bool {
    input.r#type == Type::File || input.items.as_ref().is_some_and(|i| i.r#type == Type::File)
}

/// The files for an input. One in a row must be one that a bot of this flow saved (SAF-8).
fn files(
    data: &Data,
    value_of: &dyn Fn(&Reference) -> Value,
    folder: &Path,
    saved: &HashSet<String>,
) -> Result<Value> {
    let find = |path: Value| match path {
        Value::String(path) if saved.contains(&path) => {
            Ok(folder.join(path).to_string_lossy().into_owned().into())
        }
        Value::Null => Ok(Value::Null),
        other => Err(Error::invalid_value(format!(
            "{other} is no file that a bot of this flow saved"
        ))),
    };
    match data {
        Data::List(items) => {
            let items = items
                .iter()
                .map(|item| files(item, value_of, folder, saved));
            Ok(Value::Array(items.collect::<Result<_>>()?))
        }
        Data::Text(text) => match text.as_reference() {
            Some(reference @ Reference::Row(_)) => match value_of(reference) {
                Value::Array(paths) => {
                    let paths = paths.into_iter().map(find);
                    Ok(Value::Array(paths.collect::<Result<_>>()?))
                }
                path => find(path),
            },
            Some(reference) => Ok(value_of(reference)),
            // Checked when the flow was read.
            None => Ok(Value::Null),
        },
        _ => Ok(Value::Null),
    }
}

/// An error of a bot, as one of the stage that ran it.
fn in_bot(error: &Error, path: &str, run: Option<&str>) -> Error {
    let mut place = String::new();
    if let Some(step) = &error.step {
        place = match error.position.as_str() {
            "" => format!("{step}: "),
            position => format!("{step} in {position}: "),
        };
    }
    let mut outer = Error::new(error.code, format!("{path}: {place}{}", error.message));
    for (name, value) in &error.facts {
        outer = outer.fact(name, value.clone());
    }
    outer = outer.fact("bot", path);
    if let Some(run) = run {
        outer = outer.fact("run", run);
    }
    if let Some(step) = &error.step {
        outer = outer.fact("botStep", step.as_str());
    }
    if !error.position.is_empty() {
        outer = outer.fact("botPosition", error.position.as_str());
    }
    outer
}

/// A run of a bot for one row.
struct OneRun<'f> {
    bot: &'f Bot,
    path: &'f str,
    inputs: Map<String, Value>,
    number: u64,
    /// The id of the flow's run.
    flow: String,
    stage: &'f str,
    retry: u32,
    browser: Arc<SharedBrowser>,
    options: Options,
    tell: UnboundedSender<Told>,
}

impl OneRun<'_> {
    /// Runs the bot, again if it failed and may, until `stop`.
    async fn go(self, mut stop: watch::Receiver<bool>) {
        for left in (0..=self.retry).rev() {
            let Some(result) = self.once(&mut stop).await else {
                return;
            };
            match result {
                Err(_) if left > 0 => self.tell(Tale::Again),
                result => return self.tell(Tale::Ended(result.err())),
            }
        }
    }

    fn tell(&self, tale: Tale) {
        let _ = self.tell.send((self.number, tale));
    }

    /// Runs the bot once. `None` if it was stopped.
    async fn once(&self, stop: &mut watch::Receiver<bool>) -> Option<Result<()>> {
        let plan = match Plan::new(self.bot, &self.inputs) {
            Ok(plan) => plan.in_flow(&self.flow, self.stage),
            Err(errors) => {
                let error = errors.into_iter().next();
                let unknown = || Error::new(Code::InvalidArguments, "invalid inputs");
                return Some(Err(error.unwrap_or_else(unknown)));
            }
        };
        let failed = |error: &Error| Err(in_bot(error, self.path, Some(plan.id())));
        let session = tokio::select! {
            biased;
            _ = stop.wait_for(|stop| *stop) => return None,
            session = self.browser.session(&plan) => match session {
                Ok(session) => session,
                Err(error) => return Some(failed(&error)),
            },
        };
        if !session.ignored_settings.is_empty() {
            let names = session.ignored_settings.join(", ");
            self.tell(Tale::Warning(format!(
                "settings that do not apply to a browser joined with --connect: {names}"
            )));
        }
        let mut on_event = |event: Event<'_>| {
            match event {
                Event::Row { row, .. } => self.tell(Tale::Row(row.clone())),
                Event::Absorbed(error) => {
                    self.tell(Tale::Absorbed(in_bot(error, self.path, Some(plan.id()))));
                }
                Event::Warning(message) => self.tell(Tale::Warning(message.to_owned())),
                Event::Saved { path, .. } => self.tell(Tale::Saved(path.to_owned())),
                _ => {}
            }
            Next::Continue(())
        };
        let result = tokio::select! {
            biased;
            _ = stop.wait_for(|stop| *stop) => None,
            summary = plan.run(session.page(), &self.options, &mut on_event) => {
                Some(match &summary.error {
                    Some(error) => failed(error),
                    None => Ok(()),
                })
            }
        };
        session.close().await;
        result
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn flw_15_a_flow_has_16_runs_at_most() {
        let shares = |parallel: &[u32]| {
            let stages = parallel.iter().enumerate().map(|(i, n)| {
                json!({ "id": format!("s{i}"), "do": "bot", "bot": "a.json", "parallel": n,
                        "into": format!("f{i}") })
            });
            let flow = json!({ "rado": 1, "name": "x", "stages": stages.collect::<Vec<_>>() });
            let bot = r#"{ "rado": 1, "name": "a", "steps": [] }"#;
            let load = &mut |_: &str| Ok(bot.to_owned());
            let checked = rado_bot::Flow::parse(&flow.to_string(), load).unwrap();
            let shares = shares(&checked.flow.stages);
            (0..parallel.len())
                .map(|i| shares[&*format!("s{i}")])
                .collect::<Vec<_>>()
        };
        assert_eq!(shares(&[1, 8, 7]), [1, 8, 7]);
        assert_eq!(shares(&[1, 16]), [1, 15]);
        assert_eq!(shares(&[1, 16, 16]).iter().sum::<usize>(), 16);
        assert_eq!(shares(&[1; 20]), [1; 20]);
    }
}
