//! `rado run`: runs a bot.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use rado_bot::{Bot, Type};
use rado_run::history::clean;
use rado_run::{
    Capture, Error, Event, FILES, Next, Options, Plan, Session, SessionOptions, Summary, Trace,
};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::file;
use crate::output::Output;

/// The exit code for a run that failed.
const FAILED: u8 = 1;
/// The exit code for an interrupted run, as shells have it.
const INTERRUPTED: u8 = 130;

#[derive(clap::Args)]
pub struct Args {
    #[command(flatten)]
    common: Common,
    /// Write rows to a .jsonl, .json or .csv file, replacing it, and not to standard output.
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
    /// Show the browser.
    #[arg(long, conflicts_with = "connect")]
    headed: bool,
    /// Stop after this many rows.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    max_rows: Option<u64>,
    /// Fail if any step failed, even if its onError let the run go on.
    #[arg(long)]
    strict: bool,
}

/// What `rado run` and `rado debug` have in common.
#[derive(clap::Args)]
pub struct Common {
    #[command(flatten)]
    pub bot: file::Args,
    /// An input of the bot. Lists and objects are given as JSON.
    #[arg(long, value_name = "NAME=VALUE", value_parser = name_and_value)]
    input: Vec<(String, String)>,
    /// A JSON file with an object of inputs. Those given with --input win.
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
    let (bot, source) = args.common.bot.read()?;
    let plan = args.common.plan(&bot)?;
    let output = args.output(&bot);
    let mut output = output.map_err(|message| args.common.invalid(&message))?;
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
        let inputs = self.inputs(bot).map_err(|message| self.invalid(&message))?;
        // Better now than once the bot has signed in.
        if let Some(session) = &self.session {
            rado_run::read_session(session).map_err(|message| self.invalid(&message))?;
        }
        Plan::new(bot, &inputs).map_err(|errors| {
            let json: Vec<_> = errors.iter().map(Error::to_json).collect();
            self.bot.print_errors(&json, || {
                for error in &errors {
                    eprintln!("error: {error}");
                }
            });
            ExitCode::from(crate::INVALID)
        })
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

    /// How to run, once the trace was started.
    pub fn options(&self, report: &Report) -> Options {
        Options {
            allow_file: self.allow_file,
            files: Some(self.files.clone()),
            session: self.session.clone(),
            capture: match self.trace {
                _ if report.trace.is_none() => Capture::Never,
                Level::Off => Capture::Never,
                Level::Basic => Capture::Errors,
                Level::Full => Capture::Always,
            },
            ..Default::default()
        }
    }

    /// The inputs from the file and the command line.
    fn inputs(&self, bot: &Bot) -> Result<Map<String, Value>, String> {
        let mut inputs = match &self.inputs {
            None => Map::new(),
            Some(path) => {
                let shown = path.display();
                let source = std::fs::read_to_string(path)
                    .map_err(|e| format!("cannot read {shown}: {e}"))?;
                match serde_json::from_str(&source) {
                    Ok(Value::Object(inputs)) => inputs,
                    Ok(_) => return Err(format!("{shown} must have an object with the inputs")),
                    Err(e) => return Err(format!("{shown} is not valid JSON: {e}")),
                }
            }
        };
        let given =
            |name: &str| inputs.contains_key(name) || self.input.iter().any(|(n, _)| n == name);
        let secrets = rado_run::read_secrets(bot, given, |name| std::env::var(name).ok())?;
        inputs.extend(secrets);
        for (name, value) in &self.input {
            let kind = bot.inputs.get(name).map(|input| input.r#type);
            let value = match kind {
                Some(Type::List | Type::Object) => serde_json::from_str(value)
                    .map_err(|e| format!("input {name} is not valid JSON: {e}"))?,
                _ => Value::from(value.as_str()),
            };
            inputs.insert(name.clone(), value);
        }
        Ok(inputs)
    }

    /// The secrets given in the command line.
    fn exposed_secrets<'a>(&'a self, plan: &Plan<'a>) -> impl Iterator<Item = &'a str> {
        let inputs = &plan.bot().inputs;
        let names = self.input.iter().map(|(name, _)| name.as_str());
        names.filter(move |name| inputs.get(*name).is_some_and(|input| input.secret))
    }
}

impl Args {
    fn output(&self, bot: &Bot) -> Result<Output, String> {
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
            let read = [
                Some(PathBuf::from(&self.common.bot.file)),
                self.common.inputs.clone(),
                self.common.session.clone(),
            ];
            let mut read = read.iter().flatten();
            if read.any(|read| read.canonicalize().is_ok_and(|read| read == out)) {
                return Err(format!("--out would replace {shown}, which this run reads"));
            }
        }
        let fields: Vec<_> = bot.output.keys().map(String::as_str).collect();
        Output::create(path, &fields).map_err(|e| format!("cannot write {shown}: {e}"))
    }
}

/// Runs the bot, and returns the exit code.
async fn execute(args: &Args, plan: &Plan<'_>, source: &str, output: &mut Output) -> u8 {
    let started = Instant::now();
    let screen_has_rows = args.out.is_none() && std::io::stdout().is_terminal();
    let mut report = Report::new(&args.common);
    report.strict = args.strict;
    report.counts = !args.common.bot.json && !screen_has_rows && std::io::stderr().is_terminal();
    report.start_trace(&args.common, plan, source);
    let mut interruptions = interruptions();
    let session = args.common.session(args.headed);
    let session = tokio::select! {
        biased;
        _ = interruptions.recv() => return report.end(plan, started, Outcome::Interrupted),
        session = Session::open(plan, &session) => match session {
            Ok(session) => session,
            Err(error) => return report.end(plan, started, Outcome::Failed(error)),
        },
    };
    report.warn_of(&args.common, plan, &session);

    let mut write_error = None;
    let options = args.common.options(&report);
    let mut on_event = |event: Event<'_>| {
        if let Some(trace) = &report.trace {
            trace.event(&event);
        }
        match event {
            Event::Row { row, .. } => {
                if let Err(e) = output.row(row) {
                    write_error = Some(e);
                    return Next::Break(());
                }
                report.row();
                if args.max_rows.is_some_and(|max| report.rows >= max) {
                    return Next::Break(());
                }
            }
            Event::Saved { .. } => report.saved += 1,
            Event::Absorbed(error) => report.absorbed(error),
            Event::Warning(message) => report.warning(message),
            Event::LoopEnded {
                step,
                position,
                reason,
                times,
            } => report.loop_ended(step, position, reason.name(), times),
            _ => {}
        }
        Next::Continue(())
    };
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
    match write_error {
        Some(e) => report.end(plan, started, Outcome::NotWritten(e.to_string())),
        None => report.end(plan, started, outcome),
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
    /// The bot ran to its end, or failed.
    Ended(Summary),
    /// The browser could not be opened.
    Failed(Error),
    /// A row could not be written.
    NotWritten(String),
    Interrupted,
}

/// Tells people, or with `--json` programs, how the run goes.
pub struct Report {
    json: bool,
    strict: bool,
    pub rows: u64,
    pub absorbed: usize,
    pub warnings: Vec<Value>,
    /// How many files were saved, and where they go.
    pub saved: usize,
    files: PathBuf,
    /// Whether to keep a line with the number of rows on the screen.
    counts: bool,
    counted: Option<Instant>,
    pub trace: Option<Trace>,
    keep: usize,
}

impl Report {
    pub fn new(args: &Common) -> Self {
        Self {
            json: args.bot.json,
            strict: false,
            rows: 0,
            absorbed: 0,
            warnings: Vec::new(),
            saved: 0,
            files: args.files.clone(),
            counts: false,
            counted: None,
            trace: None,
            keep: args.keep as usize,
        }
    }

    /// Warns of what is not as it should be before the run starts.
    pub fn warn_of(&mut self, args: &Common, plan: &Plan<'_>, session: &Session) {
        for name in args.exposed_secrets(plan) {
            self.warn(&format!(
                "other programs can see the secret {name} in the command line; use {} instead",
                rado_run::secret_variable(name)
            ));
        }
        if args.session.is_none() && rado_run::needs_session(plan.bot()) {
            self.warn("the bot keeps a login with `session`, but only if --session names a file");
        }
        if !session.ignored_settings.is_empty() {
            let names = session.ignored_settings.join(", ");
            self.warn(&format!(
                "settings that do not apply to a browser joined with --connect: {names}"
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

    /// Finishes the trace, and returns its folder.
    fn end_trace(&mut self, summary: &Map<String, Value>) -> Option<PathBuf> {
        let trace = self.trace.take()?;
        let folder = trace.folder().to_owned();
        match trace.end(summary, self.keep) {
            Ok(()) => Some(folder),
            Err(e) => {
                self.warn(&format!("the trace of this run is not complete: {e}"));
                None
            }
        }
    }

    pub fn row(&mut self) {
        self.rows += 1;
        let due = |last: Instant| last.elapsed() > Duration::from_millis(100);
        if self.counts && self.counted.is_none_or(due) {
            self.counted = Some(Instant::now());
            eprint!("\r{}", rows(self.rows));
            let _ = std::io::stderr().flush();
        }
    }

    /// Prints a line where the count was.
    fn line(&mut self, line: &str) {
        let clear = if self.counted.take().is_some() {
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
            true => self.line(&json!({ "event": "warning", "message": message }).to_string()),
            false => self.line(&format!("warning: {message}")),
        }
    }

    pub fn absorbed(&mut self, error: &Error) {
        self.absorbed += 1;
        match self.json {
            true => self.line(&json!({ "event": "error", "error": error.to_json() }).to_string()),
            false => self.line(&format!("went on after: {error}")),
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
            self.line(&event.to_string());
        }
    }

    /// Finishes the trace. Returns the summary, the trace's folder and the exit code.
    pub fn close(
        &mut self,
        plan: &Plan<'_>,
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
            Outcome::Interrupted => (None, None),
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
        summary.insert("run".into(), plan.id().into());
        summary.insert("rows".into(), self.rows.into());
        summary.insert("absorbed".into(), self.absorbed.into());
        let seconds = started.elapsed().as_millis() as f64 / 1000.0;
        summary.insert("seconds".into(), seconds.into());
        if self.saved > 0 {
            let folder = self.files.join(plan.id());
            let files = json!({ "saved": self.saved, "folder": folder.to_string_lossy() });
            summary.insert("files".into(), files);
        }
        if !self.warnings.is_empty() {
            let warnings = std::mem::take(&mut self.warnings);
            summary.insert("warnings".into(), warnings.into());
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
    pub fn end(&mut self, plan: &Plan<'_>, started: Instant, outcome: Outcome) -> u8 {
        let (summary, trace, code) = self.close(plan, started, &outcome);
        if self.json {
            let mut event = Map::new();
            event.insert("event".into(), "summary".into());
            event.extend(summary);
            self.line(&Value::from(event).to_string());
            return code;
        }
        let interrupted = matches!(outcome, Outcome::Interrupted);
        let (error, message) = match outcome {
            Outcome::Ended(summary) => (
                summary.error.map(|error| error.to_string()),
                summary.message,
            ),
            Outcome::Failed(error) => (Some(error.to_string()), None),
            Outcome::NotWritten(error) => (Some(format!("cannot write rows: {error}")), None),
            Outcome::Interrupted => (None, None),
        };
        let failed = error.is_some() || self.absorbed > 0;
        if let Some(error) = error {
            self.line(&format!("error: {error}"));
        }
        if let Some(message) = message {
            self.line(&format!("stopped: {message}"));
        }
        let how = if interrupted {
            "interrupted after "
        } else {
            ""
        };
        let absorbed = match self.absorbed {
            0 => String::new(),
            1 => ", 1 error passed over".into(),
            n => format!(", {n} errors passed over"),
        };
        let seconds = started.elapsed().as_secs_f64();
        self.line(&format!(
            "{how}{}{absorbed} in {seconds:.1} s",
            rows(self.rows)
        ));
        if self.saved > 0 {
            let files = match self.saved {
                1 => "1 file".into(),
                n => format!("{n} files"),
            };
            let folder = self.files.join(plan.id());
            self.line(&format!("{files} in {}", folder.display()));
        }
        if let (true, Some(trace)) = (failed, trace) {
            self.line(&format!("trace: {}", trace.display()));
        }
        code
    }
}

fn rows(count: u64) -> String {
    match count {
        1 => "1 row".into(),
        n => format!("{n} rows"),
    }
}
