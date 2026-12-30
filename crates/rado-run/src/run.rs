//! Runs the steps of a bot.

use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU32;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use indexmap::IndexMap;
use rado_bot as bot;
use rado_bot::selector::Query;
use rado_bot::{Action, Bot, Data, Field, OnError, Reference, Selector, Step, Templated, Text};
use rado_cdp::network::Loads;
use rado_cdp::{NavigateOptions, Page, Response, WaitUntil};
use serde_json::{Map, Value, json};
use tokio::time::Instant;
use url::Url;

use crate::action::OnElement;
use crate::branch::Tabs;
use crate::browser::prepare;
use crate::capture::{Capture, Log, PageFiles};
use crate::convert;
use crate::debug::{Debugger, Ends, Reason, Redo};
use crate::edit::{Around, list_in, step_of};
use crate::error::{Code, Error};
use crate::event::{Event, Outcome, Row, StepEnd, StepStart};
use crate::extract::Ahead;
use crate::files::Files;
use crate::manners::Manners;
use crate::place::{List, Place, Trail};
use crate::repeat::Choice;
use crate::robots::Sites;
use crate::secret::Secrets;
use crate::select::{self, Element, Found, Scope};

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// One run of a bot, ready to start.
#[derive(Debug)]
pub struct Plan<'b> {
    pub(crate) bot: &'b Bot,
    pub(crate) settings: Settings,
    inputs: Map<String, Value>,
    pub(crate) secrets: Secrets,
    id: String,
    time: String,
    /// The id of the runs that this is one of, and which one it is.
    pub(crate) entry: Option<(String, usize)>,
    /// The flow that this is a part of.
    pub(crate) flow: Option<InFlow>,
}

/// Where in a flow a run is.
#[derive(Debug, Clone)]
pub(crate) struct InFlow {
    /// The id of the flow's run.
    pub run: String,
    pub stage: String,
    /// The number of the row that it is for, from 0. The first stage has none.
    pub row: Option<u64>,
}

/// An id for a run or several, with the time in it, and that time in ISO 8601. Each is another
/// one, and later ones sort after those before.
pub fn new_id() -> (String, String) {
    /// In parts of a second.
    static LAST: AtomicI64 = AtomicI64::new(0);
    const PARTS: i64 = 0x10000;
    let now = jiff::Timestamp::now();
    let part = i64::from(now.subsec_nanosecond()) * PARTS / 1_000_000_000;
    let now = now.as_second() * PARTS + part;
    let last = LAST.fetch_max(now, Ordering::Relaxed);
    let now = match last < now {
        true => now,
        // Another began in the same moment.
        false => LAST.fetch_add(1, Ordering::Relaxed) + 1,
    };
    let time = jiff::Timestamp::from_second(now / PARTS).unwrap_or_default();
    let id = format!("{}-{:04x}", time.strftime("%Y%m%d-%H%M%S"), now % PARTS);
    (id, format!("{time:.0}"))
}

/// The settings of a bot that can refer to inputs, worked out.
#[derive(Debug, Default)]
pub(crate) struct Settings {
    pub user_agent: Option<String>,
    pub locale: Option<String>,
    pub headers: HashMap<String, String>,
    pub proxy: Option<String>,
}

/// How to run a bot.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Lets the bot open `file:` URLs (SAF-3).
    pub allow_file: bool,
    /// Runs every step on its own, instead of reading ahead (PERF-2). The results are the same.
    pub one_by_one: bool,
    /// Where files that the bot saves go, in a folder with the id of the run (RUN-8):
    /// [`FILES`](crate::FILES) if nothing is given.
    pub files: Option<PathBuf>,
    /// The file that keeps logins from one run to the next (STP-14). Without it, the bot's
    /// `session` steps load and save nothing. Not for a browser that was joined or has a profile.
    pub session: Option<PathBuf>,
    /// When to keep what the page shows, for [`StepEnd::files`].
    pub capture: Capture,
    /// What is known of the sites. Runs that share it are as polite together as one alone.
    pub manners: Manners,
    /// Pauses the run where its [`Control`](crate::Control) says. It is then never read ahead.
    pub debugger: Option<Debugger>,
}

/// How a run went.
#[derive(Debug)]
pub struct Summary {
    /// The run's id.
    pub id: String,
    /// Why the run failed, if it did.
    pub error: Option<Error>,
    /// The message of the `stop` step that ended the run.
    pub message: Option<String>,
    /// How many rows were output.
    pub rows: usize,
    /// How many errors `onError` absorbed.
    pub absorbed: usize,
}

/// What to do after an event: `Break` ends the run, as a `stop` step does.
pub type Next = ControlFlow<()>;

impl<'b> Plan<'b> {
    /// Checks `inputs` against what the bot declares, and reports everything wrong with them.
    pub fn new(bot: &'b Bot, inputs: &Map<String, Value>) -> std::result::Result<Self, Vec<Error>> {
        let mut errors = Vec::new();
        let (id, time) = new_id();
        let mut plan = Self {
            bot,
            settings: Settings::default(),
            inputs: Map::new(),
            secrets: Secrets::default(),
            id,
            time,
            entry: None,
            flow: None,
        };
        match convert::inputs(&bot.inputs, inputs) {
            Ok(inputs) => {
                plan.secrets = Secrets::new(&bot.inputs, &inputs);
                plan.inputs = inputs;
                match plan.settings() {
                    Ok(settings) => plan.settings = settings,
                    Err(e) => errors.push(Error::new(Code::InvalidArguments, e)),
                }
            }
            Err(inputs) => errors.extend(inputs),
        }
        if errors.is_empty() {
            Ok(plan)
        } else {
            Err(errors)
        }
    }

    /// The run is one of several, `batch`: the one for the inputs with this number, from 0.
    pub fn in_batch(self, batch: &str, number: usize) -> Self {
        Self {
            entry: Some((batch.to_owned(), number)),
            ..self
        }
    }

    /// The run is for a stage of a flow. It saves files in the folder of that.
    pub(crate) fn in_flow(self, flow: InFlow) -> Self {
        Self {
            flow: Some(flow),
            ..self
        }
    }

    /// The name of the folder for the files that it saves (RUN-8).
    fn files(&self) -> &str {
        self.flow.as_ref().map_or(&self.id, |flow| &flow.run)
    }

    /// The bot to run.
    pub fn bot(&self) -> &'b Bot {
        self.bot
    }

    pub(crate) fn inputs(&self) -> &Map<String, Value> {
        &self.inputs
    }

    /// When the run was planned, in ISO 8601.
    pub(crate) fn time(&self) -> &str {
        &self.time
    }

    /// The bot's secrets, to keep them out of what is shown.
    pub fn secrets(&self) -> &Secrets {
        &self.secrets
    }

    /// The run's id.
    pub fn id(&self) -> &str {
        &self.id
    }

    fn settings(&self) -> std::result::Result<Settings, String> {
        let settings = &self.bot.settings;
        let text = |name: &str, text: &Text| {
            let filled = text.fill(|r| in_text(r, self.value(r).unwrap_or_default()));
            filled.map_err(|e| format!("settings.{name}: {e}"))
        };
        let optional =
            |name, value: &Option<Text>| value.as_ref().map(|t| text(name, t)).transpose();
        let headers = settings.headers.iter();
        Ok(Settings {
            user_agent: optional("userAgent", &settings.user_agent)?,
            locale: optional("locale", &settings.locale)?,
            headers: headers
                .map(|(name, value)| Ok((name.clone(), text("headers", value)?)))
                .collect::<std::result::Result<_, String>>()?,
            proxy: optional("proxy", &settings.proxy)?,
        })
    }

    /// The value of a reference that is the same all through the run.
    fn value(&self, reference: &Reference) -> Option<Value> {
        match reference {
            Reference::Input(name) => self.inputs.get(name).cloned(),
            Reference::RunId => Some(self.id.as_str().into()),
            Reference::RunTime => Some(self.time.as_str().into()),
            Reference::Row(_)
            | Reference::Var(_)
            | Reference::LoopIndex
            | Reference::LoopOption
            | Reference::LoopValue => None,
        }
    }

    /// Runs the bot in `page`, reporting to `on_event` as it goes.
    pub async fn run(
        &self,
        page: &Page,
        options: &Options,
        on_event: &mut (dyn FnMut(Event<'_>) -> Next + Send),
    ) -> Summary {
        let log = match options.capture {
            Capture::Never => Log::default(),
            _ => Log::of(page),
        };
        let loads = (options.capture != Capture::Never).then(Loads::default);
        if let Some(loads) = &loads {
            page.count_loads(loads);
            // Nothing ran that this could end.
            let _ = on_event(Event::Loads(loads));
        }
        let mut run = Run::begin(self, options, page, log, on_event);
        run.loads = loads;
        let _ends = Ends(options.debugger.as_ref());
        let result = run.steps(&self.bot.steps).await;
        run.finish_robots().await;
        Summary {
            id: self.id.clone(),
            error: result.err().map(|e| self.secrets.mask_error(e)),
            message: run.message.map(|message| self.secrets.mask(&message)),
            rows: run.rows,
            absorbed: run.absorbed,
        }
    }
}

/// Puts values in a text.
pub(crate) fn fill_text(text: &Text, value: &dyn Fn(&Reference) -> Value) -> Result<String> {
    text.fill(|r| in_text(r, value(r)))
        .map_err(Error::invalid_value)
}

/// Puts values in all texts of `data`. One that is only a reference becomes what it refers to.
pub(crate) fn fill(data: &Data, value: &dyn Fn(&Reference) -> Value) -> Result<Value> {
    Ok(match data {
        Data::Plain(value) => value.clone(),
        Data::Text(text) => match text.as_reference() {
            Some(reference) => value(reference),
            None => fill_text(text, value)?.into(),
        },
        Data::List(items) => {
            let items = items.iter().map(|item| fill(item, value));
            Value::Array(items.collect::<Result<_>>()?)
        }
        Data::Object(entries) => {
            let entries = entries.iter();
            let entries = entries.map(|(name, data)| Ok((name.clone(), fill(data, value)?)));
            Value::Object(entries.collect::<Result<_>>()?)
        }
    })
}

/// The value of `reference` inside a text.
fn in_text(reference: &Reference, value: Value) -> std::result::Result<String, String> {
    match value {
        Value::Null => Err(format!("{reference} has no value")),
        Value::String(text) => Ok(text),
        other => Ok(other.to_string()),
    }
}

/// What to do after a step that did not fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// Go to the next step.
    Next,
    /// End this iteration of the loop.
    Skip,
    /// End the run.
    Stop,
}

/// How many elements are read in one call.
const AHEAD: usize = 100;

/// Where a loop is.
#[derive(Debug, Clone)]
pub(crate) struct Turn<'r> {
    /// The id of its step.
    pub id: &'r str,
    /// How many times came before.
    pub index: usize,
    /// What `each_option` chose.
    pub choice: Option<Choice>,
}

impl<'r> Turn<'r> {
    pub fn new(step: &'r Step, index: usize) -> Self {
        Self {
            id: &step.common.id.0,
            index,
            choice: None,
        }
    }
}

/// What an `each` step does.
pub(crate) struct Loop<'r> {
    pub(crate) list: List,
    /// The positions in the list to go through.
    pub(crate) picked: Vec<usize>,
    pub(crate) into: Option<&'r str>,
    /// Whether to go back to a page that an iteration left.
    back: bool,
    timeout: Duration,
    pub(crate) step: &'r Step,
    /// How many iterations may run at the same time, if the bot says so.
    parallel: Option<usize>,
}

/// A run under way.
pub(crate) struct Run<'r> {
    pub(crate) plan: &'r Plan<'r>,
    pub(crate) options: &'r Options,
    /// The tab that steps act in.
    pub(crate) page: Page,
    /// The tab that the run started in.
    pub(crate) first: Page,
    /// Where to open tabs, for an iteration that runs beside others.
    pub(crate) tabs: Option<Tabs>,
    pub(crate) on_event: &'r mut (dyn FnMut(Event<'_>) -> Next + Send),
    pub(crate) row: Row,
    /// The declared fields of the row.
    pub(crate) fields: &'r IndexMap<String, Field>,
    pub(crate) vars: Map<String, Value>,
    /// What sites ask of bots.
    pub(crate) sites: Sites,
    /// The loops around the current step, outermost first.
    pub(crate) loops: Vec<Turn<'r>>,
    /// The lists of steps around the current step, outermost first.
    pub(crate) around: Vec<Around<'r>>,
    /// The list fields that the loops around the current step fill.
    pub(crate) lists: Vec<&'r str>,
    /// Which version of the bot says what steps there are, if a debugger replaced it.
    layout: Option<usize>,
    /// The same when the current step began.
    begun: Option<usize>,
    /// Where selectors search.
    pub(crate) scope: Scope,
    /// How the current element was found.
    pub(crate) trail: Trail,
    /// Whether a step changed the page in place, so that going back may not bring it back.
    pub(crate) drawn: bool,
    /// What was read ahead from the current element of a loop.
    pub(crate) ahead: Option<Ahead>,
    /// Whether a step had to read for itself after all.
    pub(crate) missed: bool,
    /// The scripts that ran, by their code: whether they are expressions.
    pub(crate) scripts: HashMap<String, bool>,
    pub(crate) message: Option<String>,
    pub(crate) since: Instant,
    /// How many steps started.
    pub(crate) started: usize,
    /// The number of the current step; 0 outside of all.
    pub(crate) current: usize,
    /// What the event of the current step will say.
    pub(crate) facts: Map<String, Value>,
    /// The requests and messages of the page.
    pub(crate) log: Log,
    /// What all pages of the run load.
    pub(crate) loads: Option<Loads>,
    /// What the page showed when the current step failed.
    pub(crate) files: Option<Arc<PageFiles>>,
    /// Where files that the bot saves go.
    pub(crate) files_folder: Files,
    /// How many errors had the page kept, by the id of the step.
    pub(crate) kept: HashMap<String, u32>,
    /// How long keeping pages and pauses took.
    pub(crate) uncounted: Duration,
    /// How many steps the current one is in.
    pub(crate) depth: usize,
    /// The number of the last step whose error was paused at.
    pub(crate) failed_at: usize,
    /// What to do with the step that failed, if a debugger said.
    pub(crate) redo: Option<Redo>,
    /// Whether a debugger let the run go on after the error of the current step.
    skipped: bool,
    /// Whether the current step is one that a debugger asked to run.
    pub(crate) asked: bool,
    /// The event of the last such step.
    pub(crate) ended: Option<Value>,
    /// How many of the steps around may let the run go on after an error, the current included.
    pub(crate) absorbers: usize,
    /// Whether the current step will not be tried again.
    pub(crate) last_attempt: bool,
    pub(crate) rows: usize,
    pub(crate) absorbed: usize,
}

impl<'r> Run<'r> {
    /// A run that is about to start in `page`.
    pub(crate) fn begin(
        plan: &'r Plan<'r>,
        options: &'r Options,
        page: &Page,
        log: Log,
        on_event: &'r mut (dyn FnMut(Event<'_>) -> Next + Send),
    ) -> Self {
        Self {
            plan,
            options,
            page: page.clone(),
            first: page.clone(),
            tabs: None,
            on_event,
            row: Row::default(),
            fields: &plan.bot.output,
            vars: Map::new(),
            sites: Sites::default(),
            loops: Vec::new(),
            around: Vec::new(),
            lists: Vec::new(),
            layout: None,
            begun: None,
            scope: Scope::page(page),
            trail: Trail {
                frame: page.main_frame(),
                places: Vec::new(),
            },
            drawn: false,
            ahead: None,
            missed: false,
            scripts: HashMap::new(),
            message: None,
            since: Instant::now(),
            started: 0,
            current: 0,
            facts: Map::new(),
            log,
            loads: None,
            files: None,
            files_folder: Files::new(options.files.as_deref(), plan.files()),
            kept: HashMap::new(),
            uncounted: Duration::ZERO,
            depth: 0,
            failed_at: 0,
            redo: None,
            skipped: false,
            asked: false,
            ended: None,
            absorbers: 0,
            last_attempt: false,
            rows: 0,
            absorbed: 0,
        }
    }

    /// Runs steps in order. Boxed, since steps hold steps.
    pub(crate) fn steps<'f>(
        &'f mut self,
        steps: &'r [Step],
    ) -> Pin<Box<dyn Future<Output = Result<Flow>> + Send + 'f>>
    where
        'r: 'f,
    {
        Box::pin(async move {
            let (mut steps, mut next) = (steps, 0);
            if steps.is_empty() {
                match self.pause_inside().await {
                    Some(added) => (steps, next) = added,
                    None => return Ok(Flow::Stop),
                }
            }
            let mut layout = self.layout;
            loop {
                let mut passed = None;
                let last = match steps.get(next) {
                    Some(step) => {
                        match self.step(step).await? {
                            Flow::Next => {}
                            flow => return Ok(flow),
                        }
                        step
                    }
                    None => {
                        let pauses = self.around.is_empty() && !self.asked;
                        let debugger = self.options.debugger.as_ref();
                        let pauses = pauses && debugger.is_some_and(Debugger::pauses_at_end);
                        let Some(last) = steps.last().filter(|_| pauses) else {
                            return Ok(Flow::Next);
                        };
                        if !self.pause(last, Reason::End, None).await {
                            return Ok(Flow::Stop);
                        }
                        if self.layout == layout {
                            return Ok(Flow::Next);
                        }
                        // It was counted already.
                        next -= 1;
                        // Some after it may have been run since.
                        passed = debugger.map(Debugger::place);
                        last
                    }
                };
                next += 1;
                if self.layout != layout {
                    layout = self.layout;
                    // Go on after the same step in the new version.
                    let now = list_in(self.bot(), self.around.iter().copied());
                    let last = passed.as_ref().unwrap_or(&last.common.id.0);
                    let at = |steps: &&[Step]| {
                        let mut ids = steps.iter().map(|step| &step.common.id);
                        ids.position(|id| id.0 == *last)
                    };
                    if let Some((now, at)) = now.and_then(|now| Some((now, at(&now)?))) {
                        (steps, next) = (now, at + 1);
                        // It paused at the end already, and nothing was added.
                        if passed.is_some() && next == steps.len() {
                            return Ok(Flow::Next);
                        }
                    }
                }
            }
        })
    }

    /// Pauses in a step that holds none, if that was asked for. Returns the steps that were added
    /// meanwhile and which is next, or nothing if the run is to stop.
    async fn pause_inside(&mut self) -> Option<(&'r [Step], usize)> {
        let none = Some((&[][..], 0));
        let Some(debugger) = self.options.debugger.as_ref() else {
            return none;
        };
        if self.asked || !debugger.pauses_inside(self.depth) {
            return none;
        }
        // An `if` seldom needs an `else`, so that is no place to stop at.
        let holder = self.around.last().filter(|(_, _, list)| *list == 0);
        let Some(holder) = holder.and_then(|(id, ..)| step_of(self.bot(), id)) else {
            return none;
        };
        if !self.pause(holder, Reason::Inside, None).await {
            return None;
        }
        let steps = list_in(self.bot(), self.around.iter().copied()).unwrap_or_default();
        let tried = debugger.tried();
        let at = steps
            .iter()
            .position(|step| Some(&step.common.id.0) == tried.as_ref());
        Some((steps, at.map_or(0, |at| at + 1)))
    }

    /// Runs one of the lists of steps that `step` holds, as the newest version of the bot has it.
    pub(crate) async fn inside(&mut self, step: &'r Step, list: usize) -> Result<Flow> {
        let Some(steps) = self.list_of(step, list) else {
            return Ok(Flow::Next);
        };
        let around = (&*step.common.id.0, step.action.name(), list);
        self.around.push(around);
        let result = self.steps(steps).await;
        self.around.pop();
        result
    }

    fn list_of(&self, step: &'r Step, list: usize) -> Option<&'r [Step]> {
        let newer = match self.begun == self.layout {
            true => None,
            false => step_of(self.bot(), &step.common.id.0),
        };
        let step = newer.unwrap_or(step);
        step.action.children().get(list).copied()
    }

    /// The bot, as a debugger last replaced it.
    fn bot(&self) -> &'r Bot {
        let debugger = self.options.debugger.as_ref();
        let version = debugger.zip(self.layout);
        version
            .and_then(|(debugger, number)| debugger.version(number))
            .unwrap_or(self.plan.bot)
    }

    /// Goes on with this version of the bot.
    pub(crate) fn adopt(&mut self, layout: Option<usize>) {
        if self.layout != layout {
            self.layout = layout;
            self.fields = self.fields_here();
        }
    }

    /// The declared fields of the row that the current step works on.
    pub(crate) fn fields_here(&self) -> &'r IndexMap<String, Field> {
        let mut fields = &self.bot().output;
        for list in &self.lists {
            let items = fields.get(*list).and_then(|field| field.items.as_ref());
            fields = items.map_or(fields, |items| &items.fields);
        }
        fields
    }

    /// Runs a step, and reports it (TRC-2).
    async fn step(&mut self, step: &'r Step) -> Result<Flow> {
        if !self.before(step).await {
            return Ok(Flow::Stop);
        }
        let mut step = self.latest(step);
        let begun = std::mem::replace(&mut self.begun, self.layout);
        self.started += 1;
        let start = StepStart {
            n: self.started,
            parent: (self.current > 0).then_some(self.current),
            step: &step.common.id.0,
            action: step.action.name(),
            position: self.position(),
            at: self.since.elapsed(),
        };
        let outer = std::mem::replace(&mut self.current, start.n);
        let outer_facts = std::mem::take(&mut self.facts);
        let captured = self.uncounted;
        let go_on = match step.action {
            Action::Each(_)
            | Action::Visit(_)
            | Action::Within(_)
            | Action::Paginate(_)
            | Action::While(_)
            | Action::EachOption(_)
            | Action::If(_)
            | Action::Try(_) => (self.on_event)(Event::Started(&start)),
            _ => (self.on_event)(Event::Reached(&start)),
        };
        self.depth += 1;
        let (result, attempts) = match go_on {
            Next::Continue(()) => self.attempts(&mut step).await,
            Next::Break(()) => (Ok(Flow::Stop), 1),
        };
        self.depth -= 1;
        self.current = outer;
        self.begun = begun;
        let facts = std::mem::replace(&mut self.facts, outer_facts);

        let absorbed = match (&result, step.common.on_error) {
            (Err(_), _) if std::mem::take(&mut self.skipped) => Some(Flow::Next),
            (Err(error), _) if error.is_final() => None,
            (Ok(_), _) | (_, OnError::Fail) => None,
            (_, OnError::Continue) => Some(Flow::Next),
            (_, OnError::Skip) => Some(Flow::Skip),
        };
        let time = self.since.elapsed().saturating_sub(start.at);
        let time = time.saturating_sub(self.uncounted.saturating_sub(captured));
        if self.options.capture == Capture::Always && self.files.is_none() {
            self.capture().await;
        }
        let files = self.files.take();
        let error = result.as_ref().err();
        let error = error.map(|error| self.plan.secrets.mask_error(error.clone()));
        let end = StepEnd {
            time,
            start: &start,
            outcome: match (&result, absorbed) {
                (_, Some(_)) => Outcome::Absorbed,
                (Err(_), None) => Outcome::Failed,
                (Ok(Flow::Next), None) => Outcome::Ok,
                (Ok(Flow::Skip), None) => Outcome::Skipped,
                (Ok(Flow::Stop), None) => Outcome::Stopped,
            },
            attempts,
            facts: &facts,
            error: error.as_ref(),
            files: files.as_ref(),
        };
        if self.asked {
            self.ended = Some(end.to_json());
        }
        let mut go_on = (self.on_event)(Event::Ended(&end));
        self.tell_robots();
        let flow = match absorbed {
            Some(flow) => flow,
            None => result?,
        };
        if let (Some(_), Some(error)) = (absorbed, &error) {
            self.absorbed += 1;
            if go_on.is_continue() {
                go_on = (self.on_event)(Event::Absorbed(error));
            }
        }
        Ok(match go_on {
            Next::Continue(()) => flow,
            Next::Break(()) => Flow::Stop,
        })
    }

    /// The step as a debugger last edited it.
    fn latest(&self, step: &'r Step) -> &'r Step {
        match &self.options.debugger {
            Some(debugger) if !self.asked => debugger.latest(step),
            _ => step,
        }
    }

    /// Runs a step until it succeeds or has no attempts left (STP-1). Says how many it took.
    async fn attempts(&mut self, current: &mut &'r Step) -> (Result<Flow>, u32) {
        let mut step = *current;
        let mut common = &step.common;
        let depth = self.loops.len();
        let here = self.here();
        let before = (common.retry > 0 || self.options.debugger.is_some())
            .then(|| (self.row.clone(), self.vars.clone()));
        let mut attempt = 1;
        loop {
            let absorbers = self.absorbers;
            self.last_attempt = attempt > common.retry;
            if !self.last_attempt || common.on_error != OnError::Fail {
                self.absorbers += 1;
            }
            let result = match &self.options.debugger {
                Some(debugger) if step.action.children().is_empty() => tokio::select! {
                    result = self.act(step) => result,
                    () = debugger.stopped() => Ok(Flow::Stop),
                },
                _ => self.act(step).await,
            };
            let error = match result {
                Ok(flow) => {
                    self.absorbers = absorbers;
                    return (Ok(flow), attempt);
                }
                Err(error) if error.step.is_some() => error,
                Err(error) => {
                    self.last_attempt = attempt > common.retry;
                    self.failed(step, &error).await;
                    error.at(&common.id.0, || self.position())
                }
            };
            self.absorbers = absorbers;
            self.loops.truncate(depth);
            self.put_back(&here);
            let redo = self.redo.take();
            self.skipped = redo == Some(Redo::Skip);
            let again = redo == Some(Redo::Retry);
            if !again && (self.skipped || error.is_final() || attempt > common.retry) {
                let error = match attempt {
                    1 => error,
                    attempts => error.fact("attempts", attempts),
                };
                return (Err(error), attempt);
            }
            if let Some((row, vars)) = &before {
                self.row.clone_from(row);
                self.vars.clone_from(vars);
            }
            if again {
                step = self.latest(step);
                *current = step;
                self.begun = self.layout;
                common = &step.common;
                self.failed_at = 0;
                self.files = None;
            }
            self.facts.clear();
            attempt += 1;
        }
    }

    /// Does what a step says. Steps in steps need this much of the stack each time, so those that
    /// hold others are apart from the rest, which need more.
    fn act<'f>(
        &'f mut self,
        step: &'r Step,
    ) -> Pin<Box<dyn Future<Output = Result<Flow>> + Send + 'f>>
    where
        'r: 'f,
    {
        match step.action {
            Action::Each(_)
            | Action::Visit(_)
            | Action::Within(_)
            | Action::Paginate(_)
            | Action::While(_)
            | Action::EachOption(_)
            | Action::If(_)
            | Action::Try(_) => Box::pin(self.act_around(step)),
            _ => Box::pin(self.act_alone(step)),
        }
    }

    async fn act_around(&mut self, step: &'r Step) -> Result<Flow> {
        let settings = &self.plan.bot.settings;
        let timeout =
            |default: u32| Duration::from_millis(step.common.timeout.unwrap_or(default).into());
        match &step.action {
            Action::Each(bot::Each {
                at,
                skip,
                skip_last,
                every,
                max,
                into,
                restore,
                parallel,
                ..
            }) => {
                let parallel = parallel.as_ref().map(|n| self.setting(n)).transpose()?;
                let skip = self.setting(skip)? as usize;
                let skip_last = self.setting(skip_last)? as usize;
                let every = self.setting(every)?.get() as usize;
                let max = self.max(max)?;
                let limit = timeout(settings.timeout);
                let found = self.find(at, usize::MAX, limit).await?;
                let end = found.elements.len().saturating_sub(skip_last);
                let picked = (skip..end).step_by(every).take(max).collect();
                let each = Loop {
                    list: self.list(at, &found)?,
                    picked,
                    into: into.as_deref(),
                    back: *restore == bot::Restore::Back,
                    timeout: limit,
                    step,
                    parallel: parallel.map(|n| n.get() as usize),
                };
                return Box::pin(self.each(each, found.elements)).await;
            }
            Action::Visit(bot::Visit { url, at, .. }) => {
                let url = match (url, at) {
                    (Some(url), _) => self.text(url)?,
                    (None, Some(at)) => self.link(at, timeout(settings.timeout)).await?,
                    (None, None) => String::new(),
                };
                let url = self.address(&url)?;
                let limit = timeout(settings.navigation_timeout);
                return Box::pin(self.visit(url, limit, step)).await;
            }
            Action::Within(bot::Within { at, .. }) => {
                let found = self.find(at, 1, timeout(settings.timeout)).await?;
                let here = self.here();
                let list = self.list(at, &found)?;
                self.trail.places.push(Place { list, index: 0 });
                self.scope = found.elements[0].scope();
                let result = self.inside(step, 0).await;
                self.put_back(&here);
                return result;
            }
            Action::Paginate(bot::Paginate { next, max, .. }) => {
                let max = self.max(max)?;
                return Box::pin(self.paginate(step, next, max)).await;
            }
            Action::While(repeat) => {
                let max = repeat.max.as_ref().map(|n| self.setting(n)).transpose()?;
                let max = max.map(|n| n.get() as usize);
                return Box::pin(self.repeat(step, repeat, max)).await;
            }
            Action::EachOption(each) => {
                let skip = self.setting(&each.skip)? as usize;
                let max = self.max(&each.max)?;
                return Box::pin(self.each_option(step, each, skip, max)).await;
            }
            Action::If(bot::If { when, .. }) => {
                let holds = self.holds(when).await?;
                self.note("holds", holds);
                return self.inside(step, usize::from(!holds)).await;
            }
            Action::Try(_) => return Box::pin(self.first_of(step)).await,
            _ => {}
        }
        Ok(Flow::Next)
    }

    async fn act_alone(&mut self, step: &'r Step) -> Result<Flow> {
        let settings = &self.plan.bot.settings;
        let timeout =
            |default: u32| Duration::from_millis(step.common.timeout.unwrap_or(default).into());
        match &step.action {
            Action::Goto(bot::Goto { url }) => {
                let url = self.text(url)?;
                let url = self.address(&url)?;
                self.goto(url, None, timeout(settings.navigation_timeout))
                    .await?;
            }
            Action::Set(bot::Set { fields, vars }) => {
                // All are worked out first, so `set` can swap two.
                let fields = self.data_map(fields)?;
                let vars = self.data_map(vars)?;
                self.note_values("row", &fields);
                self.note_values("vars", &vars);
                for (name, value) in fields {
                    self.row.set(&name, value, self.current);
                }
                self.vars.extend(vars);
            }
            Action::Emit(_) => return self.emit(),
            Action::Extract(bot::Extract { fields }) => {
                let id = &step.common.id.0;
                self.extract(id, fields, timeout(settings.timeout)).await?;
            }
            Action::Click(bot::Click { at, button, js }) => {
                let act = OnElement::Click {
                    button: *button,
                    js: *js,
                };
                self.on_element(at, act, step).await?;
            }
            Action::Hover(bot::Hover { at }) => {
                self.on_element(at, OnElement::Hover, step).await?;
            }
            Action::Remove(bot::Remove { at, optional }) => {
                self.remove(at, *optional, timeout(settings.timeout))
                    .await?;
            }
            Action::Style(bot::Style { at, set, optional }) => {
                self.style(at, set, *optional, timeout(settings.timeout))
                    .await?;
            }
            Action::Fill(bot::Fill { at, value }) => {
                let value = self.text(value)?;
                self.note("value", self.short(&value.as_str().into()));
                let act = OnElement::Fill(value);
                self.on_element(at, act, step).await?;
            }
            Action::Upload(bot::Upload { at, files }) => self.upload(at, files, step).await?,
            Action::Select(bot::Select {
                at,
                option,
                closest,
            }) => {
                let option = self.text(option)?;
                self.note("option", option.as_str());
                let act = OnElement::Select {
                    option,
                    closest: *closest,
                };
                self.on_element(at, act, step).await?;
            }
            Action::Check(bot::Check { at, checked }) => {
                let checked = self.setting(checked)?;
                self.note("checked", checked);
                let act = OnElement::Check(checked);
                self.on_element(at, act, step).await?;
            }
            Action::Press(bot::Press { key, at }) => {
                let key = self.text(key)?;
                self.note("key", key.as_str());
                match at {
                    Some(at) => self.on_element(at, OnElement::Press(key), step).await?,
                    None => self.press(&key, step).await?,
                }
            }
            Action::Scroll(bot::Scroll { at: Some(at), .. }) => {
                self.on_element(at, OnElement::Scroll, step).await?;
            }
            Action::Scroll(bot::Scroll { max, pause, .. }) => {
                let max = self.max(max)?;
                let pause = Duration::from_millis(self.setting(pause)?.into());
                return self.scroll_to_end(step, max, pause).await;
            }
            Action::LoadMore(bot::LoadMore { at, max, pause }) => {
                let max = self.max(max)?;
                let pause = Duration::from_millis(self.setting(pause)?.into());
                return self.load_more(step, at, max, pause).await;
            }
            Action::Js(bot::Js { code, at, to }) => {
                let limit = timeout(settings.timeout);
                let value = self.js(&code.0, at.as_ref(), to.is_some(), limit, step);
                let value = value.await?;
                self.give(to.as_ref(), value);
            }
            Action::Screenshot(screenshot) => {
                let next = self.screenshot(step, screenshot, timeout(settings.timeout));
                if next.await?.is_break() {
                    return Ok(Flow::Stop);
                }
            }
            Action::Pdf(pdf) => {
                let next = self.pdf(step, pdf, timeout(settings.timeout));
                if next.await?.is_break() {
                    return Ok(Flow::Stop);
                }
            }
            Action::Session(session) => {
                self.session(session.action, timeout(settings.timeout))
                    .await?;
            }
            Action::Cookies(cookies) => self.cookies(cookies).await?,
            Action::Download(download) => {
                let next = self.download(step, download, timeout(settings.timeout));
                if next.await?.is_break() {
                    return Ok(Flow::Stop);
                }
            }
            Action::Back(_) => self.back(timeout(settings.navigation_timeout)).await?,
            Action::Forward(_) => self.forward(timeout(settings.navigation_timeout)).await?,
            Action::Reload(_) => self.reload(timeout(settings.navigation_timeout)).await?,
            Action::Wait(bot::Wait { r#for, ms }) => {
                if let Some(condition) = r#for {
                    self.wait_for(condition, timeout(settings.timeout)).await?;
                }
                if let Some(ms) = ms {
                    let ms = self.setting(ms)?.into();
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                }
            }
            Action::Stop(bot::Stop { message }) => {
                self.message = message.as_ref().map(|m| self.text(m)).transpose()?;
                if let Some(message) = self.message.clone() {
                    self.note("message", message);
                }
                return Ok(Flow::Stop);
            }
            Action::Fail(bot::Fail { message }) => {
                let message = match message {
                    Some(message) => self.text(message)?,
                    None => "the bot ended the run as failed".into(),
                };
                return Err(Error::new(Code::BotFailed, message));
            }
            // These hold steps.
            Action::Each(_)
            | Action::Visit(_)
            | Action::Within(_)
            | Action::Paginate(_)
            | Action::While(_)
            | Action::EachOption(_)
            | Action::If(_)
            | Action::Try(_) => {}
        }
        Ok(Flow::Next)
    }

    /// Puts a value in the field or variable that a step names.
    pub(crate) fn give(&mut self, to: Option<&bot::Target>, value: Value) {
        match to {
            Some(bot::Target::Row(name)) => {
                self.note("row", json!({ name: self.short(&value) }));
                self.row.set(name, value, self.current);
            }
            Some(bot::Target::Var(name)) => {
                self.note("vars", json!({ name: self.short(&value) }));
                self.vars.insert(name.clone(), value);
            }
            None => {}
        }
    }

    /// Runs the alternatives of `try` until one succeeds (STP-9).
    async fn first_of(&mut self, step: &'r Step) -> Result<Flow> {
        let here = self.here();
        let before = (self.row.clone(), self.vars.clone());
        let depth = self.loops.len();
        let mut errors = Vec::new();
        let mut i = 0;
        while self.list_of(step, i).is_some() {
            self.absorbers += 1;
            let result = self.inside(step, i).await;
            self.absorbers -= 1;
            let error = match result {
                Ok(flow) => {
                    self.note("alternative", i);
                    return Ok(flow);
                }
                Err(error) if error.is_final() => return Err(error),
                Err(error) => error,
            };
            errors.push(error);
            i += 1;
            self.loops.truncate(depth);
            self.put_back(&here);
            self.row.clone_from(&before.0);
            self.vars.clone_from(&before.1);
        }
        let messages: Vec<_> = errors.iter().map(ToString::to_string).collect();
        let message = format!("no alternative worked: {}", messages.join("; "));
        let errors: Vec<_> = errors.iter().map(Error::to_json).collect();
        Err(Error::new(Code::AllFailed, message).fact("errors", errors))
    }

    /// The elements `at` found, to find them again.
    fn list(&self, at: &Selector, found: &Found) -> Result<List> {
        Ok(List {
            written: written(at).swap_remove(found.selector),
            query: self.queries(at)?.swap_remove(found.selector),
            total: found.total,
        })
    }

    /// Runs the steps of `each` for its `elements`, with the row rules of ROW-2 and ROW-4.
    async fn each(&mut self, each: Loop<'r>, mut elements: Vec<Element>) -> Result<Flow> {
        let Loop { list, into, .. } = &each;
        let mut start = self.start(&elements, each.back).await?;
        let mut here = self.here();
        let mut rows = self.begin_rows(*into);
        let mut result = Ok(Flow::Next);
        let mut plan = match elements.first() {
            Some(element) if !self.options.one_by_one && self.options.debugger.is_none() => self
                .read_ahead(
                    self.list_of(each.step, 0).unwrap_or_default(),
                    &element.frame,
                ),
            _ => None,
        };
        // One in another goes one by one, so that no run has more tabs than the most.
        let most = each.parallel.filter(|most| {
            *most > 1 && plan.is_none() && self.tabs.is_none() && !self.options.one_by_one
        });
        let most = most.filter(|_| self.options.debugger.is_none());
        let picked = match most {
            Some(most) => {
                self.row = rows.outer.clone();
                let all = self.side_by_side(&each, &elements, &here, most, &mut rows.items);
                result = Box::pin(all).await;
                if each.back && matches!(result, Ok(Flow::Next)) {
                    let back =
                        self.come_back(&mut start, &mut here, None, &mut elements, each.timeout);
                    result = back.await.map(|()| Flow::Next);
                }
                &[]
            }
            None => &each.picked[..],
        };
        // What such iterations do to variables is for themselves, one by one too.
        let vars = each.parallel.map(|_| self.vars.clone());
        let mut read = VecDeque::new();
        let mut document = None;
        for (n, &index) in picked.iter().enumerate() {
            if let Some(vars) = &vars {
                self.vars.clone_from(vars);
            }
            if let Some(reads) = &plan {
                let frame = &elements[index].frame;
                if read.is_empty() || frame.document_id() != document {
                    document = frame.document_id();
                    let next = each.picked[n..].iter().map(|&index| &elements[index]);
                    let next = next.take_while(|element| element.frame == *frame);
                    match reads.read(&next.take(AHEAD).collect::<Vec<_>>()).await {
                        Ok(some) => read = some,
                        // The steps meet the same error, if it is still there.
                        Err(_) => plan = None,
                    }
                }
                self.ahead = read.pop_front();
            }
            self.scope = elements[index].scope();
            self.trail = here.trail.clone();
            self.trail.places.push(Place {
                list: list.clone(),
                index,
            });
            result = self
                .turn(each.step, Turn::new(each.step, n), &mut rows)
                .await;
            self.ahead = None;
            if std::mem::take(&mut self.missed) {
                // It may have waited, and the page changed meanwhile.
                read.clear();
            }
            if !matches!(result, Ok(Flow::Next)) {
                break;
            }
            let last = n + 1 == each.picked.len();
            if last && !each.back {
                break;
            }
            // Steps after the loop go on in its page too.
            let list = (!last).then_some(list);
            let back = self.come_back(&mut start, &mut here, list, &mut elements, each.timeout);
            if let Err(e) = back.await {
                result = Err(e);
                break;
            }
        }
        self.put_back(&here);
        if let Some(vars) = vars {
            self.vars = vars;
        }
        self.end_rows(rows, result.is_ok());
        result
    }

    /// The URL that a link opens.
    async fn link(&mut self, at: &Selector, timeout: Duration) -> Result<String> {
        let found = self.find(at, 1, timeout).await?;
        let script = "function() { return this.closest('a[href], area[href]')?.href ?? null; }";
        let link: Option<String> = found.elements[0].handle.evaluate(script, &[]).await?;
        link.ok_or_else(|| {
            let written = written(at);
            let message = format!("{} is not a link", written[found.selector]);
            Error::invalid_value(message)
                .fact("selector", written)
                .fact("url", self.page.url())
        })
    }

    /// Runs `steps` with `url` open in a tab of its own (NAV-1).
    async fn visit(&mut self, url: Url, timeout: Duration, step: &'r Step) -> Result<Flow> {
        let from = Url::parse(&self.page.url()).ok();
        let referer = from.filter(|from| from.scheme().starts_with("http"));
        let context = self.page.context();
        let page = match &self.tabs {
            Some(tabs) => tabs.open(context.clone()).await?,
            None => context.new_page().await?,
        };
        let here = self.here();
        let outer = std::mem::replace(&mut self.page, page.clone());
        let drawn = self.drawn;
        let outer_log = self.log.clone();
        if self.options.capture != Capture::Never {
            self.log = Log::of(&page);
        }
        if let Some(loads) = &self.loads {
            page.count_loads(loads);
        }
        let result = async {
            prepare(self.plan, &page).await?;
            let opened = self.goto(url, referer.map(String::from), timeout).await;
            if let Err(error) = opened {
                // Soon the page is gone.
                self.failed(step, &error).await;
                return Err(error);
            }
            self.inside(step, 0).await
        };
        let result = result.await;
        let _ = page.close().await;
        self.page = outer;
        self.log = outer_log;
        self.drawn = drawn;
        self.put_back(&here);
        result
    }

    /// The URL to open for one written in a bot, if it may be opened (SAF-3).
    pub(crate) fn address(&self, url: &str) -> Result<Url> {
        let from = self.page.url();
        // Links are often relative to the page they are on.
        let url = Url::parse(url)
            .or_else(|_| Url::parse(&from)?.join(url))
            .map_err(|_| Error::invalid_value(format!("{url:?} is not a URL")).fact("url", url))?;
        let error = |code, message: String| Error::new(code, message).fact("url", url.as_str());
        match url.scheme() {
            "http" | "https" => {}
            "file" if self.options.allow_file => {}
            "file" => {
                let message = "file: URLs are not opened unless --allow-file is given";
                return Err(error(Code::InvalidValue, message.into()));
            }
            scheme => {
                let message = format!("only http and https URLs are opened, not {scheme}:");
                return Err(error(Code::InvalidValue, message));
            }
        }
        Ok(url)
    }

    async fn goto(&mut self, url: Url, referer: Option<String>, timeout: Duration) -> Result<()> {
        let options = NavigateOptions {
            wait_until: WaitUntil::DomContentLoaded,
            timeout: Some(timeout),
            referer,
        };
        self.may_open(&url).await?;
        self.pace(&url).await;
        let response = self
            .page
            .goto_with(url.as_str(), options)
            .await
            .map_err(|e| Error::from(e).fact("url", url.as_str()))?;
        self.opened(response).await
    }

    /// Waits until the site may be asked again, as the setting `delay` says.
    pub(crate) async fn pace(&mut self, url: &Url) {
        let delay = Duration::from_millis(self.plan.bot.settings.delay.into());
        self.options.manners.wait(url, delay).await;
    }

    /// Goes on in a page that was just opened, unless its server answered with an error.
    pub(crate) async fn opened(&mut self, response: Option<Response>) -> Result<()> {
        // The current element went away with its page.
        self.drawn = false;
        self.start_in(self.page.main_frame());
        self.note("url", self.page.url());
        if let Ok(url) = Url::parse(&self.page.url()) {
            self.options.manners.was_asked(&url);
        }
        self.may_stay().await?;
        check_status(response)
    }

    fn emit(&mut self) -> Result<Flow> {
        let mut row = convert::row(&self.row, &self.bot().output).map_err(|e| {
            Error::invalid_value(format!("{}: {}", e.path, e.message))
                .fact("field", e.path)
                .fact("value", e.value)
        })?;
        self.plan.secrets.mask_all(&mut row);
        self.rows += 1;
        self.note("number", self.rows);
        let event = Event::Row {
            row: &row,
            number: self.rows,
            step: self.current,
            from: self.row.from(),
        };
        Ok(match (self.on_event)(event) {
            Next::Continue(()) => Flow::Next,
            Next::Break(()) => Flow::Stop,
        })
    }

    /// Waits until `selector` matches something (STP-2).
    pub(crate) async fn find(
        &mut self,
        selector: &Selector,
        limit: usize,
        timeout: Duration,
    ) -> Result<Found> {
        let queries = self.queries(selector)?;
        let mut wait = Wait::new(timeout);
        loop {
            let error = match select::find(&self.scope, &queries, limit).await {
                Ok(found) if found.total > 0 => {
                    self.note("selector", written(selector).swap_remove(found.selector));
                    self.note("matched", found.total);
                    return Ok(found);
                }
                Ok(_) => None,
                Err(e) => Some(self.passing(e.into())?),
            };
            if !wait.again().await {
                let written = written(selector);
                let error = error.unwrap_or_else(|| {
                    let message = format!(
                        "nothing matched {} within {} ms",
                        written.join(" or "),
                        timeout.as_millis()
                    );
                    Error::new(Code::NotFound, message)
                });
                let error = self.explain(error, selector).await;
                return Err(error
                    .fact("selector", written)
                    .fact("url", self.scope.frame.url()));
            }
        }
    }

    /// Gives back an error that may pass if tried again: one of a page that is loading. Others,
    /// such as those of an element that is gone, fail at once.
    pub(crate) fn passing(&self, error: Error) -> Result<Error> {
        let may_pass =
            !error.is_final() && error.code != Code::InvalidValue && self.scope.element.is_none();
        if may_pass { Ok(error) } else { Err(error) }
    }

    /// Where the loops are, such as `pages[1].books[4]`.
    pub(crate) fn position(&self) -> String {
        let loops: Vec<_> = self
            .loops
            .iter()
            .map(|turn| format!("{}[{}]", turn.id, turn.index))
            .collect();
        loops.join(".")
    }

    /// The value of a reference; null when it has none.
    fn value(&self, reference: &Reference) -> Value {
        let named = |values: &Map<String, Value>, name: &str| values.get(name).cloned();
        match reference {
            Reference::Row(name) => named(&self.row, name),
            Reference::Var(name) => named(&self.vars, name),
            Reference::LoopIndex => self.loops.last().map(|turn| turn.index.into()),
            Reference::LoopOption => self.choice().map(|choice| choice.text.as_str().into()),
            Reference::LoopValue => self.choice().map(|choice| choice.value.as_str().into()),
            other => self.plan.value(other),
        }
        .unwrap_or_default()
    }

    /// The option that the nearest `each_option` around chose.
    fn choice(&self) -> Option<&Choice> {
        self.loops
            .iter()
            .rev()
            .find_map(|turn| turn.choice.as_ref())
    }

    /// The value of a reference, inside a text.
    pub(crate) fn value_text(&self, reference: &Reference) -> std::result::Result<String, String> {
        in_text(reference, self.value(reference))
    }

    /// Reads the selectors of `selector`, with the values they refer to.
    pub(crate) fn queries(&self, selector: &Selector) -> Result<Vec<Query>> {
        let selectors = selector.0.iter();
        selectors
            .map(|s| Query::fill(s, |r| self.value_text(r)))
            .collect::<std::result::Result<_, _>>()
            .map_err(Error::invalid_value)
    }

    pub(crate) fn text(&self, text: &Text) -> Result<String> {
        fill_text(text, &|r| self.value(r))
    }

    pub(crate) fn setting<T: rado_bot::Format + Clone>(&self, setting: &Templated<T>) -> Result<T> {
        setting
            .fill(|r| Ok(self.value(r)))
            .map_err(Error::invalid_value)
    }

    fn max(&self, max: &Option<Templated<NonZeroU32>>) -> Result<usize> {
        Ok(match max {
            Some(max) => self.setting(max)?.get() as usize,
            None => usize::MAX,
        })
    }

    pub(crate) fn data(&self, data: &Data) -> Result<Value> {
        fill(data, &|r| self.value(r))
    }

    fn data_map(&self, entries: &IndexMap<String, Data>) -> Result<Map<String, Value>> {
        let entries = entries.iter();
        entries
            .map(|(name, data)| Ok((name.clone(), self.data(data)?)))
            .collect()
    }
}

/// An error if the server answered with one.
pub(crate) fn check_status(response: Option<Response>) -> Result<()> {
    match response {
        Some(response) if response.status() >= 400 => {
            Err(status_error(response.url(), response.status()))
        }
        _ => Ok(()),
    }
}

pub(crate) fn status_error(url: &str, status: u16) -> Error {
    let message = format!("{url} answered with status {status}");
    Error::new(Code::HttpError, message)
        .fact("url", url)
        .fact("status", status)
}

/// The selectors as they are written in the bot.
pub(crate) fn written(selector: &Selector) -> Vec<String> {
    selector.0.iter().map(Text::to_string).collect()
}

/// Spaces out attempts until a time has passed.
pub(crate) struct Wait {
    pub(crate) deadline: Instant,
    pause: Duration,
}

impl Wait {
    pub(crate) fn new(timeout: Duration) -> Self {
        Self {
            deadline: Instant::now() + timeout,
            pause: Duration::from_millis(10),
        }
    }

    /// Pauses before the next attempt. False when there is no time for one.
    pub(crate) async fn again(&mut self) -> bool {
        if Instant::now() + self.pause > self.deadline {
            return false;
        }
        tokio::time::sleep(self.pause).await;
        self.pause = (self.pause * 2).min(Duration::from_millis(100));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trc_1_ids_sort_in_the_order_that_runs_start() {
        let bot = Bot::parse(r#"{ "rado": 1, "name": "x", "steps": [] }"#).unwrap();
        let ids: Vec<_> = (0..200)
            .map(|_| {
                std::thread::sleep(Duration::from_micros(100));
                Plan::new(&bot, &Map::new()).unwrap().id().to_owned()
            })
            .collect();
        assert!(ids.windows(2).all(|two| two[0] < two[1]), "{ids:?}");
    }
}
