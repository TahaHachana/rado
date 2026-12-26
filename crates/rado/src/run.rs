//! `rado run`: runs a bot, or a flow (see `flow.rs`).

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use rado_bot::{Bot, Field, Input};
use rado_run::history::clean;
use rado_run::{
    Capture, Error, Event, FILES, FlowPlan, Next, Options, Plan, Session, SessionOptions,
    StageCount, Summary, Trace,
};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::file::{self, Document};
use crate::inputs::{self, Given};
use crate::output::Output;

/// The exit code for a run that failed.
pub const FAILED: u8 = 1;
/// The exit code for an interrupted run, as shells have it.
pub const INTERRUPTED: u8 = 130;

#[derive(clap::Args)]
pub struct Args {
    #[command(flatten)]
    pub common: Common,
    /// How many runs go at the same time, for --inputs with a list. Each has logins of its own.
    #[arg(long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=16), conflicts_with_all = ["connect", "profile"])]
    pub parallel: u8,
    /// Write rows to a .jsonl, .json or .csv file, replacing it, and not to standard output.
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
    /// Show the browser.
    #[arg(long, conflicts_with = "connect")]
    pub headed: bool,
    /// Stop after this many rows.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    pub max_rows: Option<u64>,
    /// Keep the rows of the stages `store` of a flow in this file, to tell in the next run what is
    /// new. The first run makes it.
    #[arg(long, value_name = "FILE")]
    pub store: Option<PathBuf>,
    /// Fail if any step failed, even if its onError let the run go on.
    #[arg(long)]
    pub strict: bool,
}

/// What `rado run` and `rado debug` have in common.
#[derive(clap::Args)]
pub struct Common {
    #[command(flatten)]
    pub bot: file::Args,
    /// An input of the bot. Lists and objects are given as JSON.
    #[arg(long, value_name = "NAME=VALUE", value_parser = name_and_value)]
    input: Vec<(String, String)>,
    /// A JSON file with an object of inputs. With a list of such objects, or a .csv file whose
    /// first line names the inputs, `rado run` runs the bot once for each. Inputs given with
    /// --input win.
    #[arg(long, value_name = "FILE")]
    inputs: Option<PathBuf>,
    /// Join a running browser, such as http://127.0.0.1:9222, and share its logins.
    #[arg(long, value_name = "URL", conflicts_with = "profile")]
    connect: Option<String>,
    /// Use this Chrome profile directory, and keep its logins.
    #[arg(long, value_name = "DIR")]
    profile: Option<PathBuf>,
    /// Keep the logins of the bot's `session` steps in this file. Whoever has it is signed in too.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["connect", "profile"])]
    session: Option<PathBuf>,
    /// What to keep of the run in .rado/runs: off; basic, for all events, and the page at errors;
    /// or full, for the page after every step.
    #[arg(long, value_name = "LEVEL", default_value = "basic")]
    trace: Level,
    /// How many runs of this bot to keep in .rado/runs.
    #[arg(long, value_name = "N", default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..))]
    keep: u32,
    /// Where files that the bot saves go, each run in a folder of its own.
    #[arg(long, value_name = "DIR", default_value = FILES)]
    pub files: PathBuf,
    /// Let the bot open file: URLs.
    #[arg(long)]
    allow_file: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Level {
    Off,
    Basic,
    Full,
}

fn name_and_value(text: &str) -> Result<(String, String), String> {
    let (name, value) = text.split_once('=').ok_or("expected NAME=VALUE")?;
    Ok((name.to_owned(), value.to_owned()))
}

pub fn run(mut args: Args) -> Result<ExitCode, ExitCode> {
    // Standard output is for rows.
    args.common.bot.errors_to_stderr = true;
    let (bot, source) = match args.common.bot.read_any()? {
        (Document::Bot(bot), source) => (bot, source),
        (Document::Flow(flow), source) => return crate::flow::run(&args, &flow, &source),
    };
    if args.store.is_some() {
        let message = "--store is for a flow with a stage `store`, and this is a bot";
        return Err(args.common.invalid(message));
    }
    let mut entries = match args.common.given(&bot.inputs)? {
        Given::Many(entries) => Some(entries),
        Given::One(_) if args.parallel > 1 => {
            let message = "--parallel is for --inputs with a list";
            return Err(args.common.invalid(message));
        }
        Given::One(_) => None,
    };
    if let Some(entries) = &mut entries {
        crate::batch::check(&args, &bot, entries)?;
    }
    let plan = match entries {
        Some(_) => None,
        None => Some(args.common.plan(&bot)?),
    };
    let output = args.output(&bot.output, &[]);
    let mut output = output.map_err(|message| args.common.invalid(&message))?;
    let Some(plan) = plan else {
        let entries = entries.unwrap_or_default();
        let run = crate::batch::execute(&args, &bot, &source, entries, &mut output);
        return args.common.block_on(run);
    };
    args.common
        .block_on(execute(&args, &plan, &source, &mut output))
}

impl Common {
    /// Prints what is wrong with the arguments, and returns the exit code.
    pub fn invalid(&self, message: &str) -> ExitCode {
        self.bot.fail("invalid_arguments", message)
    }

    /// Plans a run with the inputs.
    pub fn plan<'b>(&self, bot: &'b Bot) -> Result<Plan<'b>, ExitCode> {
        let inputs = match self.given(&bot.inputs)? {
            Given::One(inputs) => inputs,
            Given::Many(_) => {
                let message = "a list of inputs is for `rado run`; this takes those of one run";
                return Err(self.invalid(message));
            }
        };
        let inputs = self.complete(&bot.inputs, inputs);
        let inputs = inputs.map_err(|message| self.invalid(&message))?;
        Plan::new(bot, &inputs).map_err(|errors| self.cannot_run(&errors))
    }

    /// Prints why a run cannot start, and returns the exit code.
    pub fn cannot_run(&self, errors: &[Error]) -> ExitCode {
        let json: Vec<_> = errors.iter().map(Error::to_json).collect();
        self.bot.print_errors(&json, || {
            for error in errors {
                eprintln!("error: {error}");
            }
        });
        ExitCode::from(crate::INVALID)
    }

    /// The inputs in the file.
    pub fn given(&self, declared: &IndexMap<String, Input>) -> Result<Given, ExitCode> {
        // Better now than once the bot has signed in.
        if let Some(session) = &self.session {
            rado_run::read_session(session).map_err(|message| self.invalid(&message))?;
        }
        match &self.inputs {
            None => Ok(Given::One(Map::new())),
            Some(path) => inputs::read(path, declared).map_err(|message| self.invalid(&message)),
        }
    }

    /// Whether a bot keeps a login, but no file for it was named.
    pub fn lacks_session<'b>(&self, bots: impl IntoIterator<Item = &'b Bot>) -> bool {
        self.session.is_none() && bots.into_iter().any(rado_run::needs_session)
    }

    /// How many runs to keep.
    pub fn keep(&self) -> usize {
        self.keep as usize
    }

    pub fn block_on(&self, run: impl Future<Output = u8>) -> Result<ExitCode, ExitCode> {
        let runtime = tokio::runtime::Runtime::new()
            .map_err(|e| self.invalid(&format!("cannot start the runtime: {e}")))?;
        let code = runtime.block_on(run);
        // Nothing that is left is worth waiting for.
        runtime.shutdown_background();
        Ok(ExitCode::from(code))
    }

    /// Which browser to run in.
    pub fn session(&self, headed: bool) -> SessionOptions {
        SessionOptions {
            headed: headed && self.connect.is_none(),
            connect: self.connect.clone(),
            profile: self.profile.clone(),
            ..Default::default()
        }
    }

    /// When to keep what the page shows.
    fn capture(&self) -> Capture {
        match self.trace {
            Level::Off => Capture::Never,
            Level::Basic => Capture::Errors,
            Level::Full => Capture::Always,
        }
    }

    /// How to run, once the trace was started.
    pub fn options(&self, report: &Report) -> Options {
        Options {
            allow_file: self.allow_file,
            files: Some(self.files.clone()),
            session: self.session.clone(),
            capture: match report.trace {
                Some(_) => self.capture(),
                None => Capture::Never,
            },
            ..Default::default()
        }
    }

    /// Adds the inputs from the command line and secrets from the environment to those of a file.
    pub fn complete(
        &self,
        declared: &IndexMap<String, Input>,
        mut inputs: Map<String, Value>,
    ) -> Result<Map<String, Value>, String> {
        let given =
            |name: &str| inputs.contains_key(name) || self.input.iter().any(|(n, _)| n == name);
        let secrets = rado_run::read_secrets(declared, given, |name| std::env::var(name).ok())?;
        inputs.extend(secrets);
        for (name, value) in &self.input {
            let value = inputs::value(declared, name, value)?;
            inputs.insert(name.clone(), value);
        }
        Ok(inputs)
    }

    /// The secrets given in the command line.
    fn exposed_secrets<'a>(
        &'a self,
        declared: &'a IndexMap<String, Input>,
    ) -> impl Iterator<Item = &'a str> {
        let names = self.input.iter().map(|(name, _)| name.as_str());
        names.filter(move |name| declared.get(*name).is_some_and(|input| input.secret))
    }
}

impl Args {
    /// Where rows with these fields go. The run reads the files `read`, besides those that the
    /// arguments name.
    pub fn output(
        &self,
        fields: &IndexMap<String, Field>,
        read: &[PathBuf],
    ) -> Result<Output, String> {
        let Some(path) = &self.out else {
            return Ok(Output::stdout());
        };
        let shown = path.display();
        if !Output::is_known(path) {
            return Err(format!(
                "--out needs a .jsonl, .json or .csv file, not {shown}"
            ));
        }
        // Writing rows must not destroy what the run reads.
        if let Ok(out) = path.canonicalize() {
            let named = [
                Some(PathBuf::from(&self.common.bot.file)),
                self.common.inputs.clone(),
                self.common.session.clone(),
            ];
            let mut read = named.iter().flatten().chain(read);
            if read.any(|read| read.canonicalize().is_ok_and(|read| read == out)) {
                return Err(format!("--out would replace {shown}, which this run reads"));
            }
        }
        let fields: Vec<_> = fields.keys().map(String::as_str).collect();
        Output::create(path, &fields).map_err(|e| format!("cannot write {shown}: {e}"))
    }
}

/// Runs the bot, and returns the exit code.
async fn execute(args: &Args, plan: &Plan<'_>, source: &str, output: &mut Output) -> u8 {
    let started = Instant::now();
    let mut report = Report::new(&args.common, Counter::new(args));
    report.strict = args.strict;
    report.start_trace(&args.common, plan, source);
    let mut interruptions = interruptions();
    let session = args.common.session(args.headed);
    let session = tokio::select! {
        biased;
        _ = interruptions.recv() => return report.end(plan.id(), started, Outcome::Interrupted),
        session = Session::open(plan, &session) => match session {
            Ok(session) => session,
            Err(error) => return report.end(plan.id(), started, Outcome::Failed(error)),
        },
    };
    report.warn_of(&args.common, plan, &session);

    let options = args.common.options(&report);
    let rows = Mutex::new(Rows::new(output, args.max_rows));
    let mut on_event = |event: Event<'_>| report.hear(&event, &rows);
    let outcome = tokio::select! {
        biased;
        _ = interruptions.recv() => Outcome::Interrupted,
        summary = plan.run(session.page(), &options, &mut on_event) => Outcome::Ended(summary),
    };
    tokio::select! {
        biased;
        // Asked again, it does not wait for the browser.
        _ = interruptions.recv() => {}
        () = session.close() => {}
    }
    match report.write_error.take() {
        Some(error) => report.end(plan.id(), started, Outcome::NotWritten(error)),
        None => report.end(plan.id(), started, outcome),
    }
}

/// Where the rows of a command go, from one run or several.
pub struct Rows<'o> {
    output: &'o mut Output,
    max: Option<u64>,
    count: u64,
    is_broken: bool,
}

impl<'o> Rows<'o> {
    pub fn new(output: &'o mut Output, max: Option<u64>) -> Self {
        Self {
            output,
            max,
            count: 0,
            is_broken: false,
        }
    }

    /// Whether it takes no more rows.
    pub fn is_full(&self) -> bool {
        self.is_broken || self.max.is_some_and(|max| self.count >= max)
    }
}

/// How many rows there are, on a line of the screen if nothing else shows them.
#[derive(Clone)]
pub struct Counter(Arc<Mutex<Count>>);

struct Count {
    rows: u64,
    shows: bool,
    shown: Option<Instant>,
}

impl Count {
    fn show(&mut self, text: &str) {
        self.shown = Some(Instant::now());
        eprint!("\r{text}\x1b[K");
        let _ = std::io::stderr().flush();
    }
}

impl Counter {
    pub fn new(args: &Args) -> Self {
        let screen_has_rows = args.out.is_none() && std::io::stdout().is_terminal();
        let shows = !args.common.bot.json && !screen_has_rows && std::io::stderr().is_terminal();
        Self::with(shows)
    }

    /// One that shows nothing.
    pub fn hidden() -> Self {
        Self::with(false)
    }

    fn with(shows: bool) -> Self {
        Self(Arc::new(Mutex::new(Count {
            rows: 0,
            shows,
            shown: None,
        })))
    }

    pub fn rows(&self) -> u64 {
        self.0.lock().unwrap().rows
    }

    fn add(&self) {
        let mut count = self.0.lock().unwrap();
        count.rows += 1;
        let due = |last: Instant| last.elapsed() > Duration::from_millis(100);
        if count.shows && count.shown.is_none_or(due) {
            let rows = rows(count.rows);
            count.show(&rows);
        }
    }

    /// Shows how far it is in the place of the count.
    pub fn show(&self, progress: &str) {
        let mut count = self.0.lock().unwrap();
        if count.shows {
            count.show(progress);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    /// Someone pressed Ctrl-C.
    Key,
    /// Another program asks rado to end.
    Terminate,
}

/// Gets a message for each interruption.
pub fn interruptions() -> UnboundedReceiver<Interruption> {
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    #[cfg(unix)]
    if let Ok(mut terminate) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        let sender = sender.clone();
        tokio::spawn(async move {
            while terminate.recv().await.is_some() && sender.send(Interruption::Terminate).is_ok() {
            }
        });
    }
    tokio::spawn(async move {
        while tokio::signal::ctrl_c().await.is_ok() && sender.send(Interruption::Key).is_ok() {}
        // Without a way to be interrupted, the channel must not close: that would look like it.
        std::future::pending::<()>().await;
    });
    receiver
}

/// How the command ended.
pub enum Outcome {
    /// The bot or flow ran to its end, or failed.
    Ended(Summary),
    /// The browser could not be opened.
    Failed(Error),
    /// A row could not be written.
    NotWritten(String),
    /// Other entries had as many rows as were wanted.
    Enough,
    Interrupted,
}

/// Tells people, or with `--json` programs, how the run goes.
pub struct Report {
    json: bool,
    pub strict: bool,
    pub rows: u64,
    pub absorbed: usize,
    pub warnings: Vec<Value>,
    /// How many files were saved, and where they go.
    pub saved: usize,
    files: PathBuf,
    counter: Counter,
    /// Which entry of a list of inputs it is about.
    pub entry: Option<usize>,
    /// Why a row could not be written.
    pub write_error: Option<String>,
    pub trace: Option<Trace>,
    /// How many rows the stages of a flow had.
    pub stages: Vec<StageCount>,
    keep: usize,
}

impl Report {
    pub fn new(args: &Common, counter: Counter) -> Self {
        Self {
            json: args.bot.json,
            strict: false,
            rows: 0,
            absorbed: 0,
            warnings: Vec::new(),
            saved: 0,
            files: args.files.clone(),
            counter,
            entry: None,
            write_error: None,
            trace: None,
            stages: Vec::new(),
            keep: args.keep as usize,
        }
    }

    /// Warns of what is not as it should be before the run starts.
    pub fn warn_of(&mut self, args: &Common, plan: &Plan<'_>, session: &Session) {
        self.warn_of_secrets(args, &plan.bot().inputs);
        if args.lacks_session([plan.bot()]) {
            self.warn_of_session();
        }
        if !session.ignored_settings.is_empty() {
            let names = session.ignored_settings.join(", ");
            self.warn(&format!(
                "settings that do not apply to a browser joined with --connect: {names}"
            ));
        }
    }

    pub fn warn_of_session(&mut self) {
        self.warn("the bot keeps a login with `session`, but only if --session names a file");
    }

    pub fn warn_of_secrets(&mut self, args: &Common, declared: &IndexMap<String, Input>) {
        for name in args.exposed_secrets(declared) {
            self.warn(&format!(
                "other programs can see the secret {name} in the command line; use {} instead",
                rado_run::secret_variable(name)
            ));
        }
    }

    pub fn start_trace(&mut self, args: &Common, plan: &Plan<'_>, source: &str) {
        if args.trace == Level::Off {
            return;
        }
        let file = (args.bot.file != "-").then(|| Path::new(&args.bot.file));
        match Trace::create(Path::new(""), plan, source, file) {
            Ok(trace) => self.trace = Some(trace),
            Err(e) => self.warn(&format!("cannot keep a trace of this run: {e}")),
        }
    }

    /// Starts the trace of a flow, whose bots are in the folder `bots`.
    pub fn start_flow_trace(
        &mut self,
        args: &Common,
        plan: &mut FlowPlan<'_>,
        source: &str,
        bots: &Path,
    ) {
        if args.trace == Level::Off {
            return;
        }
        let file = (args.bot.file != "-").then(|| Path::new(&args.bot.file));
        match plan.trace(Path::new(""), source, file, bots, args.capture()) {
            Ok(trace) => self.trace = Some(trace),
            Err(e) => self.warn(&format!("cannot keep a trace of this run: {e}")),
        }
    }

    /// Finishes the trace, and returns its folder.
    fn end_trace(&mut self, summary: &Map<String, Value>) -> Option<PathBuf> {
        let trace = self.trace.take()?;
        let folder = trace.folder().to_owned();
        // Those of several entries are deleted together.
        let keep = match self.entry {
            Some(_) => 0,
            None => self.keep,
        };
        match trace.end(summary, keep) {
            Ok(()) => Some(folder),
            Err(e) => {
                self.warn(&format!("the trace of this run is not complete: {e}"));
                None
            }
        }
    }

    /// Tells of an event if need be, and writes rows.
    pub fn hear(&mut self, event: &Event<'_>, rows: &Mutex<Rows<'_>>) -> Next {
        if let Some(trace) = &self.trace {
            trace.event(event);
        }
        match event {
            Event::Row { row, .. } => return self.write(row, &mut rows.lock().unwrap()),
            Event::Saved { .. } => self.saved += 1,
            Event::Absorbed(error) => self.absorbed(error),
            Event::Warning(message) => self.warning(message),
            Event::LoopEnded {
                step,
                position,
                reason,
                times,
            } => self.loop_ended(step, position, reason.name(), *times),
            _ => {}
        }
        Next::Continue(())
    }

    /// Writes a row, unless there are enough.
    pub fn write(&mut self, row: &Map<String, Value>, rows: &mut Rows<'_>) -> Next {
        if rows.is_full() {
            return Next::Break(());
        }
        if let Err(e) = rows.output.row(row) {
            rows.is_broken = true;
            self.write_error = Some(e.to_string());
            return Next::Break(());
        }
        rows.count += 1;
        self.row();
        match rows.is_full() {
            true => Next::Break(()),
            false => Next::Continue(()),
        }
    }

    pub fn has_trace(&self) -> bool {
        self.trace.is_some()
    }

    pub fn row(&mut self) {
        self.rows += 1;
        self.counter.add();
    }

    /// Prints an event for programs.
    fn tell(&mut self, mut event: Value) {
        if let Some(entry) = self.entry {
            event["entry"] = entry.into();
        }
        self.line(&event.to_string());
    }

    /// Prints a line for people.
    fn say(&mut self, line: &str) {
        match self.entry {
            Some(entry) => self.line(&format!("entry {entry}: {line}")),
            None => self.line(line),
        }
    }

    /// Prints a line where the count was.
    pub fn line(&mut self, line: &str) {
        let clear = if self.counter.0.lock().unwrap().shown.take().is_some() {
            "\r\x1b[K"
        } else {
            ""
        };
        eprintln!("{clear}{}", clean(line));
    }

    /// A warning of the run, which its summary has too.
    pub fn warning(&mut self, message: &str) {
        self.warnings.push(message.into());
        self.warn(message);
    }

    fn warn(&mut self, message: &str) {
        match self.json {
            true => self.tell(json!({ "event": "warning", "message": message })),
            false => self.say(&format!("warning: {message}")),
        }
    }

    pub fn absorbed(&mut self, error: &Error) {
        self.absorbed += 1;
        match self.json {
            true => self.tell(json!({ "event": "error", "error": error.to_json() })),
            false => self.say(&format!("went on after: {error}")),
        }
    }

    fn loop_ended(&mut self, step: &str, position: &str, reason: &str, times: usize) {
        // People see what came of it in the rows.
        if self.json {
            let event = json!({
                "event": "loop_end",
                "step": step,
                "position": position,
                "reason": reason,
                "times": times,
            });
            self.tell(event);
        }
    }

    /// Finishes the trace. Returns the summary, the trace's folder and the exit code.
    pub fn close(
        &mut self,
        id: &str,
        started: Instant,
        outcome: &Outcome,
    ) -> (Map<String, Value>, Option<PathBuf>, u8) {
        let (error, message) = match outcome {
            Outcome::Ended(summary) => {
                let error = summary.error.as_ref().map(Error::to_json);
                (error, summary.message.as_deref())
            }
            Outcome::Failed(e) => (Some(e.to_json()), None),
            Outcome::NotWritten(e) => {
                let message = format!("cannot write rows: {e}");
                let json = json!({ "code": "output_failed", "message": message });
                (Some(json), None)
            }
            Outcome::Enough | Outcome::Interrupted => (None, None),
        };
        let interrupted = matches!(outcome, Outcome::Interrupted);
        let strict = self.strict && self.absorbed > 0;
        let code = match () {
            () if interrupted => INTERRUPTED,
            () if error.is_some() || strict => FAILED,
            () => 0,
        };

        let mut summary = Map::new();
        summary.insert("ok".into(), (code == 0).into());
        summary.insert("run".into(), id.into());
        summary.insert("rows".into(), self.rows.into());
        summary.insert("absorbed".into(), self.absorbed.into());
        if !self.stages.is_empty() {
            let stages = self.stages.iter().map(StageCount::to_json);
            summary.insert("stages".into(), stages.collect());
        }
        let seconds = started.elapsed().as_millis() as f64 / 1000.0;
        summary.insert("seconds".into(), seconds.into());
        if self.saved > 0 {
            let folder = self.files.join(id);
            let files = json!({ "saved": self.saved, "folder": folder.to_string_lossy() });
            summary.insert("files".into(), files);
        }
        if !self.warnings.is_empty() {
            summary.insert("warnings".into(), self.warnings.clone().into());
        }
        if interrupted {
            summary.insert("interrupted".into(), true.into());
        }
        if let Some(message) = message {
            summary.insert("message".into(), message.into());
        }
        if let Some(error) = error {
            summary.insert("error".into(), error);
        }
        let trace = self.end_trace(&summary);
        (summary, trace, code)
    }

    /// Prints the summary, and returns the exit code.
    pub fn end(&mut self, id: &str, started: Instant, outcome: Outcome) -> u8 {
        let (summary, trace, code) = self.close(id, started, &outcome);
        if self.json {
            let mut event = Map::new();
            let name = match self.entry {
                Some(_) => "entry",
                None => "summary",
            };
            event.insert("event".into(), name.into());
            event.extend(summary);
            self.tell(event.into());
            return code;
        }
        let interrupted = matches!(outcome, Outcome::Interrupted);
        let debug = |error: &Error| {
            let command = error.facts.get("debug").and_then(Value::as_str);
            command.map(str::to_owned)
        };
        let mut command = None;
        let (error, message) = match outcome {
            Outcome::Ended(summary) => {
                command = summary.error.as_ref().and_then(debug);
                (
                    summary.error.map(|error| error.to_string()),
                    summary.message,
                )
            }
            Outcome::Failed(error) => (Some(error.to_string()), None),
            Outcome::NotWritten(error) => (Some(format!("cannot write rows: {error}")), None),
            Outcome::Enough | Outcome::Interrupted => (None, None),
        };
        let failed = error.is_some() || self.absorbed > 0;
        if let Some(error) = error {
            self.say(&format!("error: {error}"));
        }
        if let Some(command) = command {
            self.say(&format!("to go through that run: {command}"));
        }
        if let Some(message) = message {
            self.say(&format!("stopped: {message}"));
        }
        for line in crate::flow::table(&self.stages) {
            self.line(&line);
        }
        // Those of several entries are told together.
        if self.entry.is_none() {
            let how = if interrupted {
                "interrupted after "
            } else {
                ""
            };
            let mut parts = vec![rows(self.rows)];
            parts.extend(passed_over(self.absorbed));
            let seconds = started.elapsed().as_secs_f64();
            self.line(&format!("{how}{} in {seconds:.1} s", parts.join(", ")));
            if self.saved > 0 {
                let folder = self.files.join(id);
                self.line(&files(self.saved, &folder));
            }
        }
        if let (true, Some(trace)) = (failed, trace) {
            self.say(&format!("trace: {}", trace.display()));
        }
        code
    }
}

pub fn files(count: usize, folder: &Path) -> String {
    let folder = folder.display();
    match count {
        1 => format!("1 file in {folder}"),
        n => format!("{n} files in {folder}"),
    }
}

pub fn passed_over(errors: usize) -> Option<String> {
    match errors {
        0 => None,
        1 => Some("1 error passed over".into()),
        n => Some(format!("{n} errors passed over")),
    }
}

pub fn rows(count: u64) -> String {
    match count {
        1 => "1 row".into(),
        n => format!("{n} rows"),
    }
}
