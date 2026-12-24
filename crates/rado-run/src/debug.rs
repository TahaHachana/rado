//! Pausing a run, and going through it step by step (ARC-3, DBG-1, DBG-2).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};

use rado_bot::{Action, Bot, Step};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::error::{Code, Error};
use crate::event::{Event, is_at};
use crate::run::Run;

/// Lets a [`Control`] pause a run. For [`Options::debugger`](crate::Options::debugger) of one run.
#[derive(Debug, Clone)]
pub struct Debugger(Arc<Shared>);

/// Controls a run, from any task. It works right away: nothing here waits for the run.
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
}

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
}

/// Where a run paused.
#[derive(Debug)]
#[non_exhaustive]
pub struct Pause<'e> {
    pub reason: Reason,
    /// The id of the next step, or of the one that failed.
    pub step: &'e str,
    /// Its type, such as `click`.
    pub action: &'static str,
    /// Where the loops around it are.
    pub position: &'e str,
    /// The page's address.
    pub url: &'e str,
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
    /// The ids of all steps, and of the loops among them.
    steps: BTreeSet<String>,
    loops: BTreeSet<String>,
}

#[derive(Debug)]
struct State {
    status: Status,
    until: Until,
    stop: bool,
    breakpoints: BTreeSet<Breakpoint>,
    at_errors: bool,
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
        let mut steps = BTreeSet::new();
        let mut loops = BTreeSet::new();
        let mut left: Vec<&Step> = bot.steps.iter().collect();
        while let Some(step) = left.pop() {
            let id = step.common.id.0.clone();
            if matches!(step.action, Action::Each(_) | Action::Paginate(_)) {
                loops.insert(id.clone());
            }
            steps.insert(id);
            left.extend(step.action.children().into_iter().flatten());
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                status: Status::Running,
                until: Until::Any(Reason::Start),
                stop: false,
                breakpoints: BTreeSet::new(),
                at_errors: false,
            }),
            resumed: Notify::new(),
            stopped: Notify::new(),
            steps,
            loops,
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

    /// No command has an effect after this.
    pub(crate) fn end(&self) {
        self.0.state().status = Status::Ended;
    }
}

impl Control {
    /// Lets a paused run go on.
    pub fn resume(&self, how: Resume) -> Result<(), Error> {
        if let Resume::To(id) = &how {
            self.0.0.check_step(id)?;
        }
        let mut state = self.0.0.state();
        match state.status {
            Status::Paused => {}
            Status::Running => return Err(invalid("the bot is running; `pause` it first")),
            Status::Ended => return Err(invalid("the run has ended")),
        }
        state.until = match how {
            Resume::Continue => Until::Never,
            Resume::Step => Until::Any(Reason::Step),
            // The run knows where it is.
            Resume::Over => Until::Depth(0),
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
        let shared = &self.0.0;
        shared.check_step(&breakpoint.step)?;
        if let Some(at) = &breakpoint.at {
            for part in at.split('.') {
                let index = part.strip_suffix(']').and_then(|part| part.split_once('['));
                match index {
                    Some((id, n)) if n.parse::<usize>().is_ok() => shared.check_loop(id)?,
                    _ => {
                        let message = format!("{at:?} is not a position, such as `books[4]`");
                        return Err(invalid(&message));
                    }
                }
            }
        }
        shared.state().breakpoints.insert(breakpoint);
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

fn invalid(message: &str) -> Error {
    Error::new(Code::InvalidArguments, message)
}

impl Run<'_> {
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
        if pauses && self.failed_at != self.current {
            self.failed_at = self.current;
            let error = error.clone().at(&step.common.id.0, || self.position());
            let error = self.plan.secrets.mask_error(error);
            self.pause(step, Reason::Error, Some(&error)).await;
        }
    }

    /// Waits to be told how to go on. Returns whether the run does.
    async fn pause(&mut self, step: &Step, reason: Reason, error: Option<&Error>) -> bool {
        let Some(Debugger(shared)) = self.options.debugger.clone() else {
            return true;
        };
        let since = Instant::now();
        // A step that failed is still counted as around itself.
        let depth = self.depth - usize::from(error.is_some());
        {
            let mut state = shared.state();
            if state.stop {
                return false;
            }
            state.status = Status::Paused;
        }
        let url = self.plan.secrets.mask(&self.page.url());
        let position = self.position();
        let paused = (self.on_event)(Event::Paused(&Pause {
            reason,
            step: &step.common.id.0,
            action: step.action.name(),
            position: &position,
            url: &url,
            error,
        }));
        if paused.is_break() {
            shared.stop();
        }
        let goes_on = loop {
            {
                let mut state = shared.state();
                if state.stop {
                    state.status = Status::Running;
                    break false;
                }
                if state.status == Status::Running {
                    if let Until::Depth(up) = state.until {
                        // Out of the outermost steps there is only the end.
                        let depth = depth.checked_sub(up);
                        state.until = depth.map_or(Until::Never, Until::Depth);
                    }
                    break true;
                }
            }
            shared.resumed.notified().await;
        };
        // It is no part of the time that a step took.
        self.uncounted += since.elapsed();
        if (self.on_event)(Event::Resumed).is_break() {
            shared.stop();
            return false;
        }
        goes_on
    }
}
