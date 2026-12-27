//! Running the bot from the editor (EDT-7 to EDT-9): what tabs show of it, and what they ask for.

use std::collections::{BTreeSet, VecDeque};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use indexmap::IndexMap;
use rado_bot::{Bot, Input, Type};
use rado_run::history::{Filter, History, describe, fit};
use rado_run::{
    Breakpoint, CommandError, Control, Debugger, Error, Event, FlowEvent, Pause, Plan, Reason,
    Replaced, Resume, StageCount,
};
use serde_json::{Map, Value, json};

use crate::did::Did;
use crate::state::{Failure, Now, State, Target, notification};

/// How many rows are shown (EDT-9).
pub const ROWS: usize = 1000;
/// How large a picture may be to be shown.
const PICTURE: u64 = 20 << 20;
/// How often new rows, and what steps did, are shown. Fast bots output thousands in a second.
const OFTEN: Duration = Duration::from_millis(100);

/// What a tab wants from the window.
#[derive(Debug, Clone)]
pub enum Wanted {
    /// That it is open.
    Window,
    /// A run from the start, after ending one that is under way. Whether to keep the page after
    /// every step.
    Run(Start, bool),
    /// A run of the flow from the start (EDT-22): all of it, or a trial with so many rows of each
    /// source.
    Flow(Option<NonZeroU32>),
    /// The end of the flow that runs.
    Stop,
    /// The site in a window of its own, or in the editor (EDT-11).
    Move { to_window: bool },
    /// A bot of the flow instead of it, after ending a run that is under way (EDT-20).
    Open(Target),
    /// The flow that the bot was opened from.
    Back,
}

/// How a run starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// Paused before the first step.
    Paused,
    Running,
    /// Running until this step is next.
    To(String),
    /// Running to where this step failed in another run (EDT-24): in this round of its loops, if it
    /// is in one.
    Failed(String, Option<String>),
}

/// How far a run is that goes to where another one failed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Seeking {
    #[default]
    Nothing,
    /// It is before the step.
    Step,
    /// The step runs, and should fail.
    Failure,
}

/// The run under way, or the last one.
#[derive(Debug, Default)]
pub struct Run {
    id: String,
    state: Status,
    /// Where it is paused.
    place: Value,
    /// Why it does not have the latest bot.
    stale: Option<String>,
    /// Why it did not start.
    errors: Vec<Value>,
    summary: Value,
    /// The last rows, with their numbers.
    rows: VecDeque<Value>,
    total: usize,
    /// How many of them tabs know of.
    shown: usize,
    /// The last files that it saved, how many there are, and how many of them tabs know of.
    files: VecDeque<Value>,
    saved: usize,
    files_shown: usize,
    control: Option<Control>,
    /// Whether a person chooses elements in the page.
    picking: bool,
    /// Why it was ended before its end.
    cut: Option<&'static str>,
    /// The bot it has.
    has: Option<Arc<Bot>>,
    /// The step it was paused at last.
    last: Option<String>,
    /// How many rows of each source it takes, if it is a trial of a flow.
    tried: Option<NonZeroU32>,
    seeking: Seeking,
    /// What its steps did.
    pub did: Did,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Status {
    #[default]
    None,
    Starting,
    Running,
    Paused,
    Ended,
    /// It did not start.
    Failed,
}

/// What is kept from one run to the next.
#[derive(Debug, Default)]
pub struct Kept {
    pub breakpoints: BTreeSet<Breakpoint>,
    pub at_errors: bool,
    /// The inputs that were typed. Secrets among them are never told to anyone (EDT-8).
    pub values: Map<String, Value>,
    /// The file that keeps the bot's logins (STP-14).
    pub session: Option<PathBuf>,
    /// Whether the browser keeps logins of its own.
    pub has_logins: bool,
    /// The file for the stages `store` of a flow, if it is not the one beside it (FLW-13).
    pub store: Option<PathBuf>,
}

impl Run {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "state": match self.state {
                Status::None => "none",
                Status::Starting => "starting",
                Status::Running => "running",
                Status::Paused => "paused",
                Status::Ended => "ended",
                Status::Failed => "failed",
            },
            "place": self.place,
            "stale": self.stale,
            "picking": self.picking,
            "tried": self.tried,
            "errors": self.errors,
            "summary": self.summary,
            "total": self.total,
            "next": self.next(),
        })
    }

    /// The step that was added after the last one, if the run is at its end and has not run it.
    fn next(&self) -> Option<&str> {
        if self.state != Status::Paused || self.place["reason"] != Reason::End.name() {
            return None;
        }
        let steps = &self.has.as_ref()?.steps;
        let last = steps
            .iter()
            .position(|s| self.place["step"] == *s.common.id.0)?;
        steps.get(last + 1).map(|step| &*step.common.id.0)
    }

    /// Whether steps run, rather than wait for a person.
    pub fn is_under_way(&self) -> bool {
        matches!(self.state, Status::Starting | Status::Running)
    }

    /// All rows that are kept.
    pub fn all_rows(&self) -> Value {
        json!({ "total": self.total, "rows": self.rows })
    }

    /// All files that are kept in mind.
    pub fn all_files(&self) -> Value {
        json!({ "total": self.saved, "files": self.files })
    }

    /// Whether this is the path of a file that it saved.
    pub fn has_saved(&self, path: &str) -> bool {
        self.files.iter().any(|file| file["path"] == path)
    }

    /// Goes to where the step `id` failed `at` in another run. Returns whether it goes on from this
    /// pause, or else what there is to say about it.
    fn seek(
        &mut self,
        id: &str,
        at: Option<&str>,
        pause: &Pause<'_>,
        kept: &Kept,
    ) -> Result<(), Option<String>> {
        let control = self.control.clone().ok_or(None)?;
        let there = Breakpoint {
            step: id.to_owned(),
            at: at.map(str::to_owned),
        };
        let is_there = pause.step == id && pause.position == at.unwrap_or_default();
        let place = at.map_or_else(|| id.to_owned(), |at| format!("{id} in {at}"));
        let was = std::mem::take(&mut self.seeking);
        let is_new = pause.reason == Reason::Start;
        if is_new && !is_there {
            // Without its step, the bot only runs.
            let _ = control.add_breakpoint(there);
            control.resume(Resume::Continue).map_err(|_| None)?;
            self.seeking = Seeking::Step;
            return Ok(());
        }
        if !kept.breakpoints.contains(&there) {
            control.remove_breakpoint(&there);
        }
        if is_there && (is_new || (was == Seeking::Step && pause.reason == Reason::Breakpoint)) {
            // Also at an error that the bot goes on after.
            control.break_at_errors(true);
            control.resume(Resume::Over).map_err(|_| None)?;
            self.seeking = Seeking::Failure;
            return Ok(());
        }
        control.break_at_errors(kept.at_errors);
        Err(match (was, pause.reason) {
            (Seeking::Step, Reason::End) => {
                Some(format!("The run did not come to {place} this time"))
            }
            (Seeking::Failure, Reason::Step | Reason::End) => {
                Some(format!("{place} did not fail this time"))
            }
            _ => None,
        })
    }

    fn add_row(&mut self, row: &Map<String, Value>, number: usize) {
        self.total = number;
        if self.rows.len() == ROWS {
            self.rows.pop_front();
        }
        self.rows.push_back(json!({ "number": number, "row": row }));
    }

    /// Gives the run the latest bot, if it is paused.
    fn renew(&mut self, bot: &Arc<Bot>) {
        let Some(control) = &self.control else { return };
        if self.has.as_ref().is_some_and(|has| has == bot) {
            self.stale = None;
            return;
        }
        match control.replace(bot) {
            Ok(Replaced::GoesOn) => {
                self.has = Some(bot.clone());
                self.stale = None;
            }
            Ok(Replaced::StartAgain(why)) => self.stale = Some(why),
            // It runs, so this comes again when it pauses.
            Err(_) => {}
        }
    }
}

impl Kept {
    pub fn breakpoints(&self) -> Value {
        let list = self.breakpoints.iter();
        let list = list.map(|b| json!({ "id": b.step, "at": b.at }));
        json!({ "breakpoints": list.collect::<Vec<_>>(), "errors": self.at_errors })
    }

    /// The file for logins, and whether one of these bots needs one (EDT-18).
    pub fn session<'b>(&self, bots: impl IntoIterator<Item = &'b Bot>) -> Value {
        let why = "The browser that was joined, or its profile, keeps the logins.";
        json!({
            "isNeeded": bots.into_iter().any(rado_run::needs_session),
            "file": self.session.as_ref().map(|file| file.to_string_lossy()),
            "why": self.has_logins.then_some(why),
        })
    }

    /// The inputs that have a value for the next run. A secret one is not shown.
    pub fn values(&self, inputs: &IndexMap<String, Input>) -> Value {
        let inputs = inputs.iter().map(|(name, input)| {
            let value = self.values.get(name);
            let there = std::env::var_os(rado_run::secret_variable(name)).is_some();
            json!({
                "name": name,
                "type": rado_bot::Format::write(&input.r#type),
                "secret": input.secret,
                "given": value.is_some(),
                "fromEnvironment": input.secret && there,
                "value": value.filter(|_| !input.secret),
            })
        });
        inputs.collect()
    }
}

/// An error of a flow, with its row counted from 1, as the tables of the editor do.
fn said_of_row(error: &Error) -> String {
    let number = error.position.strip_prefix("row ");
    match (&error.step, number.and_then(|n| n.parse::<u64>().ok())) {
        (Some(stage), Some(n)) => format!(
            "{stage} in row {}: {} ({})",
            n + 1,
            error.message,
            error.code
        ),
        _ => error.to_string(),
    }
}

impl State {
    /// Tells tabs, and the run, of another bot.
    pub(crate) fn renewed(&self, now: &mut Now) {
        self.tell(None, notification("values", &now.values()));
        self.tell(None, notification("session", &now.session()));
        self.tell(None, notification("store", &now.store()));
        let Some(bot) = now.bot().cloned() else {
            return;
        };
        now.run.renew(&bot);
        self.tell_run(now);
        // Without its step, a breakpoint would only confuse.
        let known: BTreeSet<_> = steps_of(&bot);
        let count = now.kept.breakpoints.len();
        now.kept.breakpoints.retain(|b| known.contains(&b.step));
        if now.kept.breakpoints.len() != count {
            self.tell(None, notification("breakpoints", &now.kept.breakpoints()));
        }
    }

    fn tell_run(&self, now: &Now) {
        self.tell(None, notification("run", &now.run.to_json()));
    }

    /// Shows new rows and what steps did now and then, for ever.
    pub async fn show_rows(&self) {
        loop {
            tokio::time::sleep(OFTEN).await;
            self.tell_new(&mut self.now());
        }
    }

    fn tell_new(&self, now: &mut Now) {
        let run = &mut now.run;
        let new = run.total.saturating_sub(run.shown).min(run.rows.len());
        if new > 0 {
            let rows: Vec<_> = run.rows.iter().skip(run.rows.len() - new).collect();
            let rows = json!({ "total": run.total, "rows": rows });
            self.tell(None, notification("rows", &rows));
        }
        run.shown = run.total;
        let new = run.saved.saturating_sub(run.files_shown);
        if new > 0 {
            let files: Vec<_> = (run.files.iter())
                .skip(run.files.len().saturating_sub(new))
                .collect();
            let files = json!({ "total": run.saved, "files": files });
            self.tell(None, notification("files", &files));
        }
        run.files_shown = run.saved;
        if std::mem::take(&mut run.did.is_new) {
            self.tell(None, notification("did", &run.did.to_json()));
        }
    }

    /// The values for a run: those that were typed, and secrets from the environment.
    pub(crate) fn values_for(
        &self,
        inputs: &IndexMap<String, Input>,
    ) -> Result<Map<String, Value>, String> {
        let mut values = self.now().kept.values.clone();
        values.retain(|name, _| inputs.contains_key(name));
        let secrets = rado_run::read_secrets(
            inputs,
            |name| values.contains_key(name),
            |name| std::env::var(name).ok(),
        )?;
        values.extend(secrets);
        Ok(values)
    }

    pub(crate) fn run_starts(&self) {
        let mut now = self.now();
        now.run = Run {
            state: Status::Starting,
            ..Default::default()
        };
        self.tell_run(&now);
        self.tell(None, notification("rows", &now.run.all_rows()));
        self.tell(None, notification("files", &now.run.all_files()));
        self.tell(None, notification("did", &now.run.did.to_json()));
    }

    /// Has a control for the run, which got as far as its first pause.
    pub(crate) fn run_started(&self, plan: &Plan<'_>, bot: Arc<Bot>, control: &Control) {
        let mut now = self.now();
        control.pause_at_end(true);
        control.break_at_errors(now.kept.at_errors);
        for breakpoint in &now.kept.breakpoints {
            // One for a step that is gone in this version was dropped already.
            let _ = control.add_breakpoint(breakpoint.clone());
        }
        now.run.id = plan.id().to_owned();
        now.run.control = Some(control.clone());
        now.run.has = Some(bot);
        self.tell_run(&now);
    }

    /// The flow runs now, and has these warnings before.
    pub(crate) fn flow_started(&self, id: &str, most: Option<NonZeroU32>, warnings: &[String]) {
        let mut now = self.now();
        now.run.tried = most;
        now.run.id = id.to_owned();
        now.run.state = Status::Running;
        self.tell_run(&now);
        warnings.iter().for_each(|warning| self.warn(warning));
    }

    /// Notes what the stages had. `is_over` is why it ended, once it did.
    pub(crate) fn flow_is_at(&self, stages: &[StageCount], is_over: bool, error: Option<&Error>) {
        self.now().run.did.count(stages, is_over, error);
    }

    /// Hears what happens in the run of a flow.
    pub(crate) fn hear_flow(&self, event: &FlowEvent<'_>) {
        match event {
            FlowEvent::Row { row, number, .. } => self.now().run.add_row(row, *number),
            FlowEvent::Progress(stages) => self.flow_is_at(stages, false, None),
            FlowEvent::Warning(message) => self.warn(message),
            FlowEvent::Absorbed(error) => {
                self.now().run.did.absorbed(error);
                self.say(&said_of_row(error));
            }
            _ => {}
        }
    }

    fn warn(&self, message: &str) {
        self.say(&format!("Warning: {message}"));
    }

    /// Adds something bad to the log.
    fn say(&self, text: &str) {
        let line = json!({ "text": fit(text), "bad": true });
        self.tell(None, notification("log", &line));
    }

    pub(crate) fn run_failed(&self, errors: Vec<Value>) {
        let mut now = self.now();
        now.run.state = Status::Failed;
        now.run.errors = errors;
        self.tell_run(&now);
    }

    /// Notes why the run ends now, unless it is at its end anyway.
    pub(crate) fn cut(&self, why: &'static str) {
        let run = &mut self.now().run;
        if run.place["reason"] != Reason::End.name() {
            run.cut.get_or_insert(why);
        }
    }

    pub(crate) fn why_cut(&self) -> Option<&'static str> {
        self.now().run.cut
    }

    pub(crate) fn run_ended(&self, summary: Value) {
        let mut now = self.now();
        self.tell_new(&mut now);
        now.run.state = Status::Ended;
        now.run.place = Value::Null;
        now.run.stale = None;
        now.run.control = None;
        now.run.summary = summary;
        self.tell_run(&now);
    }

    /// Hears what happens in the run. `start` says what to do at its first pause.
    pub(crate) fn hear(&self, event: &Event<'_>, start: &Start) {
        let mut now = self.now();
        now.run.did.hear(event);
        match event {
            Event::Paused(pause) => {
                if let Some(bot) = now.bot().cloned() {
                    now.run.renew(&bot);
                }
                let how = match start {
                    Start::Paused => None,
                    Start::Running => Some(Resume::Continue),
                    Start::To(id) => Some(Resume::To(id.clone())),
                    Start::Failed(..) => None,
                };
                if let Start::Failed(id, at) = start {
                    let now = &mut *now;
                    match now.run.seek(id, at.as_deref(), pause, &now.kept) {
                        Ok(()) => return,
                        Err(Some(said)) => {
                            self.tell(None, notification("complaint", &said.into()));
                        }
                        Err(None) => {}
                    }
                }
                if let (Reason::Start, Some(how), Some(control)) =
                    (pause.reason, how, &now.run.control)
                    && !control
                        .breakpoints()
                        .iter()
                        .any(|b| b.step == pause.step && b.at.is_none())
                    && control.resume(how).is_ok()
                {
                    return;
                }
                self.site.run_is_in(pause.page);
                self.site.show_run();
                self.tell_new(&mut now);
                now.run.last = Some(pause.step.to_owned());
                now.run.state = Status::Paused;
                now.run.place = json!({
                    "step": pause.step,
                    "list": pause.list,
                    "do": pause.action,
                    "reason": pause.reason.name(),
                    "position": pause.position,
                    "url": pause.url,
                    "error": pause.error.map(Error::to_json),
                });
                self.tell_run(&now);
            }
            Event::Picked(about) => self.tell(None, notification("picked", about)),
            Event::Resumed => {
                self.site.questions.give_up();
                now.run.state = Status::Running;
                now.run.picking = false;
                now.run.place = Value::Null;
                self.tell_run(&now);
            }
            Event::Row { row, number, .. } => now.run.add_row(row, *number),
            Event::Saved { path, bytes } => {
                let run = &mut now.run;
                run.saved += 1;
                if run.files.len() == ROWS {
                    run.files.pop_front();
                }
                run.files.push_back(json!({ "path": path, "bytes": bytes }));
            }
            Event::Warning(message) => self.warn(message),
            Event::Absorbed(error) => self.say(&error.to_string()),
            _ => {}
        }
        // Each step as a line would be too much while it runs, so only what was stepped over is
        // told; the rest is in the trace.
        if let Event::Ended(end) = event
            && now.run.last.as_deref() == Some(end.start.step)
        {
            // Only once, since it may be in a loop.
            now.run.last = None;
            let text = fit(&describe(&end.to_json()));
            let is_bad = end.error.is_some();
            self.tell(
                None,
                notification("log", &json!({ "text": text, "bad": is_bad })),
            );
        }
    }

    /// Asks for a run from the start.
    pub fn start(&self, params: &Value) -> Result<Value, Failure> {
        if self.now().flow().is_some() {
            if self.flow_and_source().is_none() {
                let message = "the flow is not saved yet, since something is wrong with it";
                return Err(Failure::Other(message.into()));
            }
            let most = params["try"].as_u64().map(|most| {
                let most = u32::try_from(most).ok().and_then(NonZeroU32::new);
                most.ok_or_else(|| Failure::Other("a trial needs at least one row".into()))
            });
            self.want(Wanted::Flow(most.transpose()?));
            return Ok(json!({}));
        }
        let start = match (params["to"].as_str(), params["paused"] == true) {
            (Some(id), _) if params["failed"] == true => {
                let at = params["at"].as_str().filter(|at| !at.is_empty());
                Start::Failed(id.to_owned(), at.map(str::to_owned))
            }
            (Some(id), _) => Start::To(id.to_owned()),
            (None, true) => Start::Paused,
            (None, false) => Start::Running,
        };
        if self.bot().is_none() {
            return Err(Failure::Other("there is no bot yet".into()));
        }
        self.want(Wanted::Run(start, params["full"] == true));
        Ok(json!({}))
    }

    /// Keeps a value for the next runs, or forgets it.
    pub fn set_value(&self, name: &str, value: &Value) -> Result<Value, Failure> {
        let mut now = self.now();
        let Some(input) = now.inputs().and_then(|inputs| inputs.get(name)) else {
            return Err(Failure::Other(format!("there is no input {name:?}")));
        };
        match (value, input.r#type) {
            (Value::String(text), Type::List | Type::Object) => {
                // The parser's message would show a part of a secret.
                let value = serde_json::from_str(text)
                    .map_err(|_| Failure::Other(format!("{name} must be JSON")))?;
                now.kept.values.insert(name.to_owned(), value);
            }
            (Value::String(_), _) => {
                now.kept.values.insert(name.to_owned(), value.clone());
            }
            _ => {
                now.kept.values.remove(name);
            }
        }
        self.tell(None, notification("values", &now.values()));
        Ok(json!({}))
    }

    /// Keeps logins in this file from the next run on, or in none (EDT-18).
    pub fn set_session(&self, file: &str) -> Result<Value, Failure> {
        let file = (!file.is_empty()).then(|| PathBuf::from(file));
        if let Some(file) = &file {
            // It must not be written over if it is something else.
            rado_run::read_session(file).map_err(Failure::Other)?;
        }
        let mut now = self.now();
        if now.kept.has_logins {
            let message = "a joined browser, or a profile, keeps the logins itself";
            return Err(Failure::Other(message.into()));
        }
        now.kept.session = file;
        self.tell(None, notification("session", &now.session()));
        Ok(json!({}))
    }

    /// Keeps the rows of the stages `store` in this file from the next run on, or in the one beside
    /// the flow (EDT-22).
    pub fn set_store(&self, file: &str) -> Result<Value, Failure> {
        let file = (!file.is_empty()).then(|| PathBuf::from(file));
        if let Some(file) = &file {
            // It must not be written over if it is something else.
            rado_run::store_rows(file).map_err(Failure::Other)?;
        }
        let mut now = self.now();
        now.kept.store = file;
        self.tell(None, notification("store", &now.store()));
        Ok(json!({}))
    }

    /// Forgets the rows of the stages `store`.
    pub fn empty_store(&self) -> Result<Value, Failure> {
        let now = self.now();
        let emptied = rado_run::empty_store(&now.store_file());
        self.tell(None, notification("store", &now.store()));
        emptied.map_err(Failure::Other)?;
        Ok(json!({}))
    }

    /// How many rows the run `id` gave so far, if it is the one that tabs show.
    pub fn rows_of(&self, id: &str) -> usize {
        let now = self.now();
        match now.run.id == id {
            true => now.run.total,
            false => 0,
        }
    }

    /// A picture that the run saved, or only where another file is (EDT-18).
    pub fn saved(&self, folder: &Path, path: &str) -> Result<Value, Failure> {
        if !self.now().run.has_saved(path) {
            return Err(Failure::Other("the last run saved no such file".into()));
        }
        let file = folder.join(rado_run::FILES).join(path);
        let length = std::fs::metadata(&file)
            .map_err(|_| Failure::Other(format!("{} is gone", file.display())))?
            .len();
        let kind = file.extension().and_then(|end| end.to_str());
        let kind = match kind.unwrap_or_default().to_lowercase().as_str() {
            "png" => Some("image/png"),
            "jpg" | "jpeg" => Some("image/jpeg"),
            "gif" => Some("image/gif"),
            "webp" => Some("image/webp"),
            "avif" => Some("image/avif"),
            "bmp" => Some("image/bmp"),
            // As a picture, it runs no scripts.
            "svg" => Some("image/svg+xml"),
            _ => None,
        };
        let bytes = kind.filter(|_| length <= PICTURE);
        let bytes = bytes.and_then(|_| std::fs::read(&file).ok());
        let at = std::path::absolute(&file).unwrap_or(file);
        Ok(json!({
            "at": at.to_string_lossy(),
            "type": kind,
            "data": bytes.map(|bytes| BASE64_STANDARD.encode(bytes)),
        }))
    }

    /// Does a command of the debugger (DBG-6). Breakpoints can be set without a run too.
    pub async fn command(&self, name: &str, params: &Value) -> Result<Value, Failure> {
        let empty = Map::new();
        let params = params.as_object().unwrap_or(&empty);
        if name == "edit" || name == "save" {
            let message = "the bot is changed in the editor, and saved at once";
            return Err(Failure::Other(message.into()));
        }
        if self.now().flow().is_some() {
            return match name {
                "stop" => {
                    self.want(Wanted::Stop);
                    Ok(json!({}))
                }
                _ => Err(Failure::Other("that is for bots, not for flows".into())),
            };
        }
        let control = self.now().run.control.clone();
        if name == "pick" {
            let control = control.ok_or_else(|| Failure::Other("the bot does not run".into()))?;
            let on = params.get("on") == Some(&Value::Bool(true));
            let done = control.pick(on).await.map_err(CommandError::from)?;
            if on {
                self.site.show_run();
            }
            let mut now = self.now();
            // It may have gone on meanwhile.
            now.run.picking = on && now.run.state == Status::Paused;
            self.tell_run(&now);
            return Ok(done);
        }
        if name == "passed" {
            let id = params.get("id").and_then(Value::as_str).unwrap_or_default();
            let mut now = self.now();
            let passed = match &now.run.control {
                Some(control) => control.passed(id).map_err(CommandError::from)?,
                None => false,
            };
            // In a step that held none, that stays the place.
            if passed && now.run.place["list"].is_null() {
                now.run.place["step"] = id.into();
                self.tell_run(&now);
            }
            return Ok(json!({ "passed": passed }));
        }
        if name != "break" && name != "clear" {
            let control = control.ok_or_else(|| Failure::Other("the bot does not run".into()))?;
            if name == "stop" {
                self.cut("stopped");
            }
            let _running = (name == "run").then(|| self.site.questions.while_running());
            return Ok(control.command(name, params).await?);
        }
        // A debugger of its own checks it, and knows all breakpoints afterwards.
        let answer = {
            let mut now = self.now();
            let bot = now.bot();
            let bot = bot.ok_or_else(|| Failure::Other("there is no bot yet".into()))?;
            let (checked, _) = Debugger::new(bot);
            checked.break_at_errors(now.kept.at_errors);
            for breakpoint in &now.kept.breakpoints {
                let _ = checked.add_breakpoint(breakpoint.clone());
            }
            let answer = checked.set_breakpoints(name, params)?;
            now.kept.breakpoints = checked.breakpoints().into_iter().collect();
            now.kept.at_errors = checked.breaks_at_errors();
            self.tell(None, notification("breakpoints", &now.kept.breakpoints()));
            answer
        };
        if let Some(control) = control {
            // The run may have an older bot without the step.
            let _ = control.set_breakpoints(name, params);
        }
        Ok(answer)
    }

    /// Which steps filled a field of a row, from the trace (TRC-4).
    pub fn origin(&self, history: &History, row: u64, field: &str) -> Result<Value, Failure> {
        let filter = Filter {
            row: Some(row),
            ..Default::default()
        };
        let events = history.events(&filter)?;
        let output = events
            .iter()
            .find(|event| event["event"] == "row" && event["row"] == row);
        let from = output.map(|event| &event["from"][field]);
        let mut origins = Vec::new();
        for n in from.and_then(Value::as_array).into_iter().flatten() {
            for event in history.events_of(n.as_u64().unwrap_or_default())? {
                if event["event"] == "step" {
                    let facts = &event["facts"];
                    let selector = [&facts["fields"][field]["selector"], &facts["selector"]];
                    origins.push(json!({
                        "n": n,
                        "step": event["step"],
                        "position": event["position"],
                        "selector": selector.into_iter().find(|selector| !selector.is_null()),
                        "text": fit(&describe(event)),
                    }));
                }
            }
        }
        Ok(origins.into())
    }
}

fn steps_of(bot: &Bot) -> BTreeSet<String> {
    let mut steps: Vec<_> = bot.steps.iter().collect();
    let mut ids = BTreeSet::new();
    while let Some(step) = steps.pop() {
        ids.insert(step.common.id.0.clone());
        steps.extend(step.action.children().into_iter().flatten());
    }
    ids
}

impl From<CommandError> for Failure {
    fn from(error: CommandError) -> Self {
        Self::Other(match error {
            CommandError::Params(message) => message,
            CommandError::Failed(error) => error.to_string(),
        })
    }
}
