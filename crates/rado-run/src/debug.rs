//! Pausing a run, going through it step by step, and looking around while it is paused (ARC-3,
//! DBG-1 to DBG-4).

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rado_bot::selector::Query;
use rado_bot::{Action, Bot, Selector, Step};
use rado_cdp::{Picked, Picker};
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, oneshot};
use tokio::time::{Instant, timeout};

use crate::edit::{Draft, Versions, all_steps, list_in, step_of};
use crate::error::{Code, Error};
use crate::event::{Event, is_at};
use crate::look::Tree;
use crate::run::{Run, written};
use crate::select::{self, Element};

/// How many of the elements that a selector finds are described.
const SHOWN: usize = 5;
/// How much of an element is shown.
const TEXT: usize = 200;
/// How long the elements that were found are outlined, in milliseconds.
const OUTLINE: u32 = 3000;
/// How long a page has to answer a question.
const LIMIT: Duration = Duration::from_secs(5);

/// Lets a [`Control`] pause a run. For [`Options::debugger`](crate::Options::debugger) of one run.
#[derive(Debug, Clone)]
pub struct Debugger(Arc<Shared>);

/// Controls a run, from any task. Only what is `async` waits for the run.
///
/// A run ends when all clones of its `Control` are gone, since nothing could make it go on.
#[derive(Debug, Clone)]
pub struct Control(Arc<Owner>);

/// How a paused run goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resume {
    /// To the next breakpoint, error or the end.
    Continue,
    /// To the next step, also when it is in this one.
    Step,
    /// To the next step after this one and all in it.
    Over,
    /// To the next step after the one that this one is in.
    Out,
    /// Until the step with this id is next.
    To(String),
    /// Runs the step that failed again, with the row and variables as they were before it, and
    /// pauses after it. Only at an error.
    Retry,
    /// Goes on after the step that failed, and pauses there. Only at an error.
    Skip,
}

/// What to do with a step that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Redo {
    Retry,
    Skip,
}

/// A question for a paused run.
#[derive(Debug)]
enum Ask {
    Row,
    Vars,
    Where,
    Find(Value),
    Look(Option<Value>, usize),
    Pick(bool),
    Run(Value),
}

type Answer = Result<Value, Error>;

/// A step to pause before.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Breakpoint {
    /// The step's id.
    pub step: String,
    /// Only at this loop position, such as `books[4]`. Outer loops can be left out.
    pub at: Option<String>,
}

/// Why a run paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// It is about to start.
    Start,
    /// It got to where [`Resume`] told it to go.
    Step,
    /// The next step has a breakpoint.
    Breakpoint,
    /// [`Control::pause`] was called.
    Pause,
    /// The step failed. The page is as it left it.
    Error,
    /// The step was the last. See [`Control::pause_at_end`].
    End,
    /// It is in this step, which holds none yet. See [`Control::pause_at_end`].
    Inside,
}

/// What became of a new version of the bot.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub enum Replaced {
    /// The run goes on with it.
    GoesOn,
    /// It does not fit where the run is, for this reason, and the run still has the old one.
    StartAgain(String),
}

impl Reason {
    /// The name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Step => "step",
            Self::Breakpoint => "breakpoint",
            Self::Pause => "pause",
            Self::Error => "error",
            Self::End => "end",
            Self::Inside => "inside",
        }
    }
}

/// Where a run paused.
#[derive(Debug)]
#[non_exhaustive]
pub struct Pause<'e> {
    pub reason: Reason,
    /// The id of the next step, or of the one that failed, was the last or holds none.
    pub step: &'e str,
    /// Which of the lists of steps in it is the one it is in, if that is the reason.
    pub list: Option<usize>,
    /// Its type, such as `click`.
    pub action: &'static str,
    /// Where the loops around it are.
    pub position: &'e str,
    /// The page's address.
    pub url: &'e str,
    /// The page.
    pub page: &'e rado_cdp::Page,
    /// What went wrong, if that is the reason.
    pub error: Option<&'e Error>,
}

#[derive(Debug)]
struct Shared {
    state: Mutex<State>,
    /// Wakes a paused run.
    resumed: Notify,
    /// Cuts the current step short.
    stopped: Notify,
    /// The bots that edits made.
    versions: Versions,
}

#[derive(Debug)]
struct State {
    status: Status,
    until: Until,
    stop: bool,
    breakpoints: BTreeSet<Breakpoint>,
    at_errors: bool,
    at_end: bool,
    /// The step it is paused at, and the lists of steps around that.
    place: (String, Vec<(String, &'static str, usize)>),
    /// Whether it is paused at an error.
    failed: bool,
    /// Whether it is paused after the last step.
    is_over: bool,
    /// The empty list of steps it is paused in, as those around the place.
    inside: Option<(String, &'static str, usize)>,
    /// The last step that was run there already. See [`Control::passed`].
    tried: Option<String>,
    redo: Option<Redo>,
    asked: VecDeque<(Ask, oneshot::Sender<Answer>)>,
    /// The fields that the row has, unless it is one of a list in the output.
    filled: BTreeSet<String>,
    draft: Draft,
    /// The ids of all steps, and of the loops among them.
    steps: BTreeSet<String>,
    loops: BTreeSet<String>,
    /// Which version of the bot has all edits, if there are any.
    latest: Option<usize>,
    /// Which version says what steps there are, if the bot was replaced.
    layout: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Running,
    Paused,
    Ended,
}

/// Before which step to pause, besides breakpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Until {
    /// The next, for this reason.
    Any(Reason),
    /// The next that is in at most this many others.
    Depth(usize),
    Id(String),
    Never,
}

/// Ends the run when it is dropped.
#[derive(Debug)]
struct Owner(Arc<Shared>);

impl Drop for Owner {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl Debugger {
    /// A debugger for one run of `bot`. It pauses before the first step.
    pub fn new(bot: &Bot) -> (Control, Self) {
        Self::of(bot, None)
    }

    /// The same for a bot that was read from `file`, where [`Control::save`] can write it.
    pub fn with_file(bot: &Bot, file: &Path, source: &str) -> (Control, Self) {
        Self::of(bot, Some((file, source)))
    }

    fn of(bot: &Bot, file: Option<(&Path, &str)>) -> (Control, Self) {
        let mut state = State {
            status: Status::Running,
            until: Until::Any(Reason::Start),
            stop: false,
            breakpoints: BTreeSet::new(),
            at_errors: false,
            at_end: false,
            place: Default::default(),
            failed: false,
            is_over: false,
            inside: None,
            tried: None,
            filled: BTreeSet::new(),
            redo: None,
            asked: VecDeque::new(),
            draft: Draft::new(bot, file),
            steps: BTreeSet::new(),
            loops: BTreeSet::new(),
            latest: None,
            layout: None,
        };
        state.learn(bot);
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            resumed: Notify::new(),
            stopped: Notify::new(),
            versions: Versions::default(),
        });
        let control = Control(Arc::new(Owner(shared.clone())));
        (control, Self(shared))
    }

    /// Returns once the run is to stop.
    pub(crate) async fn stopped(&self) {
        while !self.0.state().stop {
            self.0.stopped.notified().await;
        }
    }

    /// The step as it was last edited.
    pub(crate) fn latest<'d>(&'d self, step: &'d Step) -> &'d Step {
        let latest = self.0.state().latest;
        let bot = latest.and_then(|number| self.0.versions.get(number));
        // A loop goes on with the steps it had when it started.
        bot.and_then(|bot| step_of(bot, &step.common.id.0))
            .unwrap_or(step)
    }

    /// A version of the bot.
    pub(crate) fn version(&self, number: usize) -> Option<&Bot> {
        self.0.versions.get(number)
    }

    /// The step that it is paused at.
    pub(crate) fn place(&self) -> String {
        self.0.state().place.0.clone()
    }

    /// The last step that was run already in the list it is paused in.
    pub(crate) fn tried(&self) -> Option<String> {
        self.0.state().tried.clone()
    }

    /// Whether to pause in a step without steps, where they would be in `depth` others.
    pub(crate) fn pauses_inside(&self, depth: usize) -> bool {
        let state = self.0.state();
        let is_next = match &state.until {
            Until::Any(_) => true,
            Until::Depth(most) => depth <= *most,
            Until::Id(_) | Until::Never => false,
        };
        state.stop || (state.at_end && is_next)
    }

    pub(crate) fn pauses_at_end(&self) -> bool {
        self.0.state().at_end
    }
}

/// Tells a debugger that its run is over, also when that was dropped.
pub(crate) struct Ends<'d>(pub Option<&'d Debugger>);

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        if let Some(Debugger(shared)) = self.0 {
            let mut state = shared.state();
            state.status = Status::Ended;
            state.asked.clear();
        }
    }
}

impl State {
    /// Learns the ids of the steps of `bot`.
    fn learn(&mut self, bot: &Bot) {
        self.steps.clear();
        self.loops.clear();
        for step in all_steps(bot) {
            let id = &step.common.id.0;
            if matches!(
                step.action,
                Action::Each(_) | Action::Paginate(_) | Action::While(_) | Action::EachOption(_)
            ) {
                self.loops.insert(id.clone());
            }
            self.steps.insert(id.clone());
        }
    }

    fn check_paused(&self) -> Result<(), Error> {
        match self.status {
            Status::Paused => Ok(()),
            Status::Running => Err(invalid("the bot is running; `pause` it first")),
            Status::Ended => Err(invalid("the run has ended")),
        }
    }

    fn check_step(&self, id: &str) -> Result<(), Error> {
        match self.steps.contains(id) {
            true => Ok(()),
            false => Err(invalid(&format!("the bot has no step {id:?}"))),
        }
    }

    fn check_loop(&self, id: &str) -> Result<(), Error> {
        self.check_step(id)?;
        match self.loops.contains(id) {
            true => Ok(()),
            false => Err(invalid(&format!("the step {id:?} is not a loop"))),
        }
    }
}

impl Control {
    /// Lets a paused run go on.
    pub fn resume(&self, how: Resume) -> Result<(), Error> {
        let mut state = self.0.0.state();
        state.check_paused()?;
        if let Resume::To(id) = &how {
            state.check_step(id)?;
        }
        state.redo = match how {
            Resume::Retry => Some(Redo::Retry),
            Resume::Skip => Some(Redo::Skip),
            _ => None,
        };
        if state.redo.is_some() && !state.failed {
            return Err(invalid("no step has failed here"));
        }
        state.until = match how {
            Resume::Continue => Until::Never,
            Resume::Step => Until::Any(Reason::Step),
            // The run knows where it is.
            Resume::Over | Resume::Retry | Resume::Skip => Until::Depth(0),
            Resume::Out => Until::Depth(1),
            Resume::To(id) => Until::Id(id),
        };
        state.status = Status::Running;
        drop(state);
        self.0.0.resumed.notify_one();
        Ok(())
    }

    /// Pauses a running bot before its next step.
    pub fn pause(&self) {
        let mut state = self.0.0.state();
        if state.status == Status::Running && state.until != Until::Any(Reason::Start) {
            state.until = Until::Any(Reason::Pause);
        }
    }

    /// Ends the run, as a `stop` step does.
    pub fn stop(&self) {
        self.0.0.stop();
    }

    /// Whether the run is paused.
    pub fn is_paused(&self) -> bool {
        self.0.0.state().status == Status::Paused
    }

    /// Adds a breakpoint. The same one twice is one.
    pub fn add_breakpoint(&self, breakpoint: Breakpoint) -> Result<(), Error> {
        let mut state = self.0.0.state();
        state.check_step(&breakpoint.step)?;
        if let Some(at) = &breakpoint.at {
            for part in at.split('.') {
                let index = part.strip_suffix(']').and_then(|part| part.split_once('['));
                match index {
                    Some((id, n)) if n.parse::<usize>().is_ok() => state.check_loop(id)?,
                    _ => {
                        let message = format!("{at:?} is not a position, such as `books[4]`");
                        return Err(invalid(&message));
                    }
                }
            }
        }
        state.breakpoints.insert(breakpoint);
        Ok(())
    }

    /// Removes a breakpoint. Returns whether there was one.
    pub fn remove_breakpoint(&self, breakpoint: &Breakpoint) -> bool {
        self.0.0.state().breakpoints.remove(breakpoint)
    }

    /// The breakpoints on steps.
    pub fn breakpoints(&self) -> Vec<Breakpoint> {
        self.0.0.state().breakpoints.iter().cloned().collect()
    }

    /// Whether to pause also at errors that `onError` or `try` would absorb.
    pub fn break_at_errors(&self, yes: bool) {
        self.0.0.state().at_errors = yes;
    }

    /// Whether it pauses at all errors.
    pub fn breaks_at_errors(&self) -> bool {
        self.0.0.state().at_errors
    }

    /// Whether to pause also after the last step, and when stepping into one that holds none, where
    /// more can be added with [`Control::replace`].
    pub fn pause_at_end(&self, yes: bool) {
        self.0.0.state().at_end = yes;
    }

    /// Lets a person choose elements in the page, or no more. Each is told as [`Event::Picked`]
    /// until the run goes on.
    pub async fn pick(&self, on: bool) -> Result<Value, Error> {
        self.ask(Ask::Pick(on)).await
    }

    /// The fields of the row so far.
    pub async fn row(&self) -> Result<Value, Error> {
        self.ask(Ask::Row).await
    }

    /// The variables and inputs.
    pub async fn vars(&self) -> Result<Value, Error> {
        self.ask(Ask::Vars).await
    }

    /// The step, position, address and current element.
    pub async fn location(&self) -> Result<Value, Error> {
        self.ask(Ask::Where).await
    }

    /// What a selector, or the first of a list that finds something, matches from the current
    /// element. Outlines the first few in the page.
    pub async fn find(&self, selector: Value) -> Result<Value, Error> {
        self.ask(Ask::Find(selector)).await
    }

    /// The current element as a compact tree with selectors, or the page when there is none. With
    /// a selector, the first element that it matches. Starts at line `from`, counting from 1.
    pub async fn look(&self, selector: Option<Value>, from: usize) -> Result<Value, Error> {
        self.ask(Ask::Look(selector, from)).await
    }

    /// Runs a step that is not in the bot. Returns its event.
    pub async fn run(&self, step: Value) -> Result<Value, Error> {
        self.ask(Ask::Run(step)).await
    }

    async fn ask(&self, ask: Ask) -> Result<Value, Error> {
        let shared = &self.0.0;
        let (sender, answer) = oneshot::channel();
        {
            let mut state = shared.state();
            state.check_paused()?;
            state.asked.push_back((ask, sender));
        }
        shared.resumed.notify_one();
        let answer = answer.await;
        answer.unwrap_or_else(|_| Err(invalid("the run has ended")))
    }

    /// Replaces the step `id`, if the bot is valid with the new one. It applies the next time
    /// that the step starts.
    pub fn edit(&self, id: &str, step: &Value) -> Result<(), Error> {
        let mut state = self.0.0.state();
        let bot = state.draft.edit(id, step)?;
        state.learn(&bot);
        state.latest = Some(self.0.0.versions.add(bot));
        Ok(())
    }

    /// Gives the paused run a new version of its bot, which is taken to be in its file already. The
    /// run stays at the same step, and goes on with what follows that in the new version. Loops
    /// around it keep their elements.
    pub fn replace(&self, bot: &Bot) -> Result<Replaced, Error> {
        let mut state = self.0.0.state();
        state.check_paused()?;
        for key in ["inputs", "settings"] {
            if !state.draft.has_same(bot, key) {
                let why = format!("the bot's {key} changed");
                return Ok(Replaced::StartAgain(why));
            }
        }
        let mut filled = state.filled.iter();
        if let Some(name) = filled.find(|name| state.draft.loses(name, bot)) {
            return Ok(Replaced::StartAgain(format!("the field {name:?} is gone")));
        }
        let (id, around) = &state.place;
        let around = around.iter().map(|(id, name, list)| (&**id, *name, *list));
        let is_there =
            list_in(bot, around).is_some_and(|steps| steps.iter().any(|s| s.common.id.0 == *id));
        if !is_there {
            let why = match step_of(bot, id) {
                Some(_) => format!("the step {id:?}, where the run is, is in other steps now"),
                None => format!("the step {id:?}, where the run is, is gone"),
            };
            return Ok(Replaced::StartAgain(why));
        }
        state.draft.replace(bot);
        state.learn(bot);
        let State {
            breakpoints, steps, ..
        } = &mut *state;
        breakpoints.retain(|breakpoint| steps.contains(&breakpoint.step));
        let number = self.0.0.versions.add(bot.clone());
        state.latest = Some(number);
        state.layout = Some(number);
        Ok(Replaced::GoesOn)
    }

    /// Says that the step `id` was run already, with [`Control::run`]: a run that is paused after its
    /// last step, or in one that held none, goes on after that one. Returns whether it is there and next.
    pub fn passed(&self, id: &str) -> Result<bool, Error> {
        let mut state = self.0.0.state();
        state.check_paused()?;
        if !state.is_over && state.inside.is_none() {
            return Ok(false);
        }
        let bot = state.layout.and_then(|n| self.0.0.versions.get(n));
        let around = state.place.1.iter().chain(&state.inside);
        let around = around.map(|(id, name, list)| (&**id, *name, *list));
        let steps = bot.and_then(|bot| list_in(bot, around)).unwrap_or_default();
        let last = match state.inside {
            Some(_) => state.tried.as_ref(),
            None => Some(&state.place.0),
        };
        let at = |last: &String| steps.iter().position(|step| step.common.id.0 == *last);
        let next = match last {
            Some(last) => at(last).and_then(|at| steps.get(at + 1)),
            None => steps.first(),
        };
        if next.is_none_or(|step| step.common.id.0 != id) {
            return Ok(false);
        }
        match state.inside {
            Some(_) => state.tried = Some(id.to_owned()),
            None => state.place.0 = id.to_owned(),
        }
        Ok(true)
    }

    /// The step `id` as JSON, with its edits.
    pub fn step(&self, id: &str) -> Result<Value, Error> {
        self.0.0.state().draft.step(id)
    }

    /// Whether there are edits that were not saved.
    pub fn has_edits(&self) -> bool {
        self.0.0.state().draft.is_changed()
    }

    /// The steps with edits that were not saved, by id.
    pub fn edits(&self) -> Map<String, Value> {
        self.0.0.state().draft.changes()
    }

    /// Writes the edited bot to its file, unless that has changed since it was read. Returns
    /// whether there was something to write.
    pub fn save(&self) -> Result<bool, Error> {
        self.0.0.state().draft.save()
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn stop(&self) {
        self.state().stop = true;
        self.resumed.notify_one();
        self.stopped.notify_one();
    }
}

pub(crate) fn invalid(message: &str) -> Error {
    Error::new(Code::InvalidArguments, message)
}

/// What is picked next, if picking is on.
async fn next(picker: &mut Option<Picker>) -> Picked {
    match picker {
        Some(picker) => picker.next().await,
        None => std::future::pending().await,
    }
}

impl<'r> Run<'r> {
    /// Pauses before a step if that was asked for. Returns whether to run it.
    pub(crate) async fn before(&mut self, step: &Step) -> bool {
        let Some(debugger) = &self.options.debugger else {
            return true;
        };
        let id = &step.common.id.0;
        let reason = {
            let state = debugger.0.state();
            if state.stop {
                return false;
            }
            if self.asked {
                return true;
            }
            let has_breakpoint = |b: &Breakpoint| {
                let at = b.at.as_ref();
                b.step == *id && at.is_none_or(|at| is_at(&self.position(), at))
            };
            match &state.until {
                Until::Any(reason) => Some(*reason),
                _ if state.breakpoints.iter().any(has_breakpoint) => Some(Reason::Breakpoint),
                Until::Depth(depth) if self.depth <= *depth => Some(Reason::Step),
                Until::Id(to) if to == id => Some(Reason::Step),
                _ => None,
            }
        };
        match reason {
            Some(reason) => self.pause(step, reason, None).await,
            None => true,
        }
    }

    /// Keeps the page of a step that failed, and pauses there if the error would end the run or
    /// all errors are to. Must be called while the page is as the step left it.
    pub(crate) async fn failed(&mut self, step: &Step, error: &Error) {
        self.keep_page(step, error).await;
        let Some(debugger) = &self.options.debugger else {
            return;
        };
        let ends_run = error.is_final() || (self.last_attempt && self.absorbers == 0);
        let pauses = ends_run || (self.last_attempt && debugger.0.state().at_errors);
        if pauses && !self.asked && self.failed_at != self.current {
            self.failed_at = self.current;
            let error = error.clone().at(&step.common.id.0, || self.position());
            let error = self.plan.secrets.mask_error(error);
            self.pause(step, Reason::Error, Some(&error)).await;
        }
    }

    /// Waits to be told how to go on. Returns whether the run does.
    pub(crate) async fn pause(
        &mut self,
        step: &Step,
        reason: Reason,
        error: Option<&Error>,
    ) -> bool {
        let Some(Debugger(shared)) = self.options.debugger.clone() else {
            return true;
        };
        let since = Instant::now();
        let uncounted = self.uncounted;
        // A step that failed is still counted as around itself.
        let depth = self.depth - usize::from(error.is_some());
        {
            let mut state = shared.state();
            if state.stop {
                return false;
            }
            state.status = Status::Paused;
            state.failed = error.is_some();
            state.is_over = reason == Reason::End;
            let around = self.around.iter();
            let around = around.map(|(id, name, list)| ((*id).to_owned(), *name, *list));
            let mut around: Vec<_> = around.collect();
            // The place is the step that it is in then.
            state.inside = (reason == Reason::Inside).then(|| around.pop()).flatten();
            state.tried = None;
            state.filled = self.filled();
            state.place = (step.common.id.0.clone(), around);
        }
        let url = self.plan.secrets.mask(&self.page.url());
        let position = self.position();
        let paused = (self.on_event)(Event::Paused(&Pause {
            reason,
            step: &step.common.id.0,
            list: self
                .around
                .last()
                .filter(|_| reason == Reason::Inside)
                .map(|(_, _, list)| *list),
            action: step.action.name(),
            position: &position,
            url: &url,
            page: &self.page,
            error,
        }));
        if paused.is_break() {
            shared.stop();
        }
        let mut picker: Option<Picker> = None;
        let goes_on = loop {
            let (asked, layout) = {
                let mut state = shared.state();
                (state.asked.pop_front(), state.layout)
            };
            self.adopt(layout);
            if let Some((ask, answer)) = asked {
                let mut said = match ask {
                    Ask::Pick(on) => {
                        let done = self.pick(&mut picker, on).await;
                        done.map(|()| json!({ "picking": on }))
                    }
                    // The mouse is the step's then.
                    Ask::Run(_) if picker.is_some() => {
                        let _ = self.pick(&mut picker, false).await;
                        let said = self.answer(ask, step, reason, error).await;
                        let _ = self.pick(&mut picker, true).await;
                        said
                    }
                    ask => self.answer(ask, step, reason, error).await,
                };
                shared.state().filled = self.filled();
                if let Ok(said) = &mut said {
                    self.plan.secrets.mask_value(said);
                }
                let said = said.map_err(|error| self.plan.secrets.mask_error(error));
                let _ = answer.send(said);
                continue;
            }
            {
                let mut state = shared.state();
                if state.stop {
                    state.status = Status::Running;
                    state.asked.clear();
                    break false;
                }
                if state.status == Status::Running {
                    if let Until::Depth(up) = state.until {
                        // Out of the outermost steps there is only the end.
                        let depth = depth.checked_sub(up);
                        state.until = depth.map_or(Until::Never, Until::Depth);
                    }
                    self.redo = state.redo.take();
                    self.adopt(state.layout);
                    break true;
                }
            }
            tokio::select! {
                () = shared.resumed.notified() => {}
                picked = next(&mut picker) => self.picked(picked).await,
            }
        };
        if let Some(picker) = picker {
            picker.stop().await;
        }
        // It is no part of the time that a step took.
        self.uncounted = uncounted + since.elapsed();
        if (self.on_event)(Event::Resumed).is_break() {
            shared.stop();
            return false;
        }
        goes_on
    }

    fn filled(&self) -> BTreeSet<String> {
        match self.lists.is_empty() {
            true => self.row.names().cloned().collect(),
            false => BTreeSet::new(),
        }
    }

    async fn answer(
        &mut self,
        ask: Ask,
        step: &Step,
        reason: Reason,
        error: Option<&Error>,
    ) -> Answer {
        let id = &step.common.id.0;
        match ask {
            Ask::Pick(_) => Err(invalid("that is not asked here")),
            Ask::Row => Ok(self.row.clone().into_value()),
            Ask::Vars => Ok(json!({ "vars": self.vars, "inputs": self.plan.inputs() })),
            Ask::Where => {
                let mut place = json!({
                    "step": id,
                    "do": step.action.name(),
                    "reason": reason.name(),
                    "position": self.position(),
                    "url": self.page.url(),
                });
                if let Some(error) = error {
                    place["error"] = error.to_json();
                }
                if let Some(handle) = &self.scope.element {
                    let element = Element {
                        frame: self.scope.frame.clone(),
                        handle: handle.clone(),
                    };
                    place["element"] = self.describe(&element, None).await;
                }
                Ok(place)
            }
            Ask::Find(selector) => {
                let selector = self.selector_beside(id, &selector)?;
                self.look_for(selector).await
            }
            Ask::Look(selector, from) => {
                let selector = match selector {
                    Some(selector) => Some(self.selector_beside(id, &selector)?),
                    None => None,
                };
                let looked = timeout(LIMIT, self.look_at(selector, from)).await;
                looked.map_err(|_| Error::new(Code::Timeout, "the page did not answer"))?
            }
            Ask::Run(step) => {
                let step = self.beside(id, &step)?;
                let before = (self.last_attempt, self.absorbers, self.files.take());
                self.asked = true;
                // It reports its own error.
                let _ = self.steps(std::slice::from_ref(step)).await;
                self.asked = false;
                (self.last_attempt, self.absorbers, self.files) = before;
                self.ended
                    .take()
                    .ok_or_else(|| invalid("the run is stopping"))
            }
        }
    }

    /// A selector checked as if it were in the bot before the step `id`.
    fn selector_beside(&self, id: &str, selector: &Value) -> Result<&'r Selector, Error> {
        let within = json!({ "do": "within", "at": selector, "steps": [] });
        match &self.beside(id, &within)?.action {
            Action::Within(within) => Ok(&within.at),
            _ => Err(invalid("that is not a selector")),
        }
    }

    /// A step checked as if it were in the bot before the step `id`.
    fn beside(&self, id: &str, step: &Value) -> Result<&'r Step, Error> {
        let Some(Debugger(shared)) = &self.options.debugger else {
            return Err(invalid("there is no debugger"));
        };
        let (bot, name) = shared.state().draft.with(id, step)?;
        let number = shared.versions.add(bot);
        let bot = shared.versions.get(number);
        let step = bot.and_then(|bot| step_of(bot, &name));
        step.ok_or_else(|| invalid("that is not a step"))
    }

    /// What `selector` finds right now.
    async fn look_for(&mut self, selector: &Selector) -> Answer {
        let queries = self.queries(selector)?;
        let looked = timeout(LIMIT, select::find(&self.scope, &queries, SHOWN)).await;
        let found = looked.map_err(|_| Error::new(Code::Timeout, "the page did not answer"))??;
        if found.total == 0 {
            let error = Error::new(Code::NotFound, "nothing matched");
            let error = self.explain(error, selector).await;
            let tried = error.facts.get("tried").cloned().unwrap_or_default();
            return Ok(json!({ "matched": 0, "message": error.message, "tried": tried }));
        }
        let mut elements = Vec::new();
        for element in &found.elements {
            elements.push(self.describe(element, Some(elements.is_empty())).await);
        }
        Ok(json!({
            "matched": found.total,
            "selector": written(selector)[found.selector],
            "elements": elements,
        }))
    }

    /// What there is to see in the first element that `selector` matches, the current one or the
    /// page.
    async fn look_at(&mut self, selector: Option<&Selector>, from: usize) -> Answer {
        let queries = match selector {
            Some(selector) => self.queries(selector)?,
            None => vec![Query::parse("body").map_err(Error::invalid_value)?],
        };
        let mut said = json!({ "url": self.page.url() });
        // What the selectors in the tree start with, and the element they start from.
        let mut prefix = String::new();
        let mut root = self.scope.element.clone();
        let shown = match (selector, &root) {
            (None, Some(element)) => element.clone(),
            _ => {
                let mut found = select::find(&self.scope, &queries, 1).await?;
                if found.elements.is_empty() {
                    let error = Error::new(Code::NotFound, "nothing matched");
                    return Err(match selector {
                        Some(selector) => self.explain(error, selector).await,
                        None => error,
                    });
                }
                if let Some(selector) = selector {
                    said["matched"] = found.total.into();
                    let query = &queries[found.selector];
                    if query.page || query.segments.len() > 1 {
                        root = None;
                    }
                    let text = &written(selector)[found.selector];
                    if let [crossings @ .., _] = &query.segments[..]
                        && !crossings.is_empty()
                    {
                        prefix = Query::before_last(text).unwrap_or_default();
                        let hosts = Query {
                            page: query.page,
                            segments: crossings.to_vec(),
                        };
                        let hosts = select::find(&self.scope, &[hosts], 0).await?.total;
                        if hosts > 1 {
                            said["note"] = format!(
                                "{prefix} enters {hosts} elements, so these selectors may match in all of them"
                            )
                            .into();
                        }
                    } else if query.page {
                        prefix = ":page ".into();
                    }
                }
                found.elements.remove(0).handle
            }
        };
        let mut tree = Tree::read(&shown, root.as_ref(), Tree::lines_for(from)).await?;
        for line in tree.lines.iter_mut().filter(|line| line.group.is_none()) {
            line.selector.insert_str(0, &prefix);
        }
        let mask = |text: &str| self.plan.secrets.mask(text);
        let (text, next) = tree.show(from, selector.is_some(), mask);
        said["tree"] = text.into();
        said["hidden"] = tree.hidden.into();
        if let Some(next) = next {
            said["next"] = next.into();
        }
        self.plan.secrets.mask_value(&mut said);
        Ok(said)
    }

    /// The HTML and text of an element, cut short. With `outline`, it is outlined; that says whether
    /// it is the first, which takes away the outlines from before.
    async fn describe(&mut self, element: &Element, outline: Option<bool>) -> Value {
        let show = if outline.is_some() { OUTLINE } else { 0 };
        let script = include_str!("describe.js").replace("/* TEXTS */", include_str!("texts.js"));
        let args = [show.into(), outline.unwrap_or_default().into()];
        let described = timeout(LIMIT, element.handle.evaluate::<Value>(&script, &args));
        let Ok(Ok(mut element)) = described.await else {
            return json!({ "gone": true });
        };
        for (_, text) in element.as_object_mut().into_iter().flatten() {
            // Before it is cut, since a part of a secret would not be recognized.
            let whole = self.plan.secrets.mask(text.as_str().unwrap_or_default());
            if let Some((end, _)) = whole.char_indices().nth(TEXT) {
                *text = format!("{}...", &whole[..end]).into();
            } else {
                *text = whole.into();
            }
        }
        element
    }
}
