//! `rado debug`: goes through a bot step by step (DBG-1 to DBG-6).

use std::collections::VecDeque;
use std::fmt::Write;
use std::io::{BufRead, IsTerminal};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use rado_run::history::{clean, describe, fit};
use rado_run::{Breakpoint, Control, Debugger, Error, Event, Next, Plan, Resume, Session};
use serde_json::{Map, Value, json};
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::output::print;
use crate::run::{Common, Interruption, Outcome, Report, interruptions};

#[derive(clap::Args)]
pub struct Args {
    #[command(flatten)]
    common: Common,
    /// Hide the browser.
    #[arg(long, conflicts_with = "connect")]
    headless: bool,
}

/// A command, and a method with `--json`.
struct Command {
    name: &'static str,
    /// What people write after it.
    usage: &'static str,
    help: &'static str,
    /// The names of its parameters, as a method.
    params: &'static [&'static str],
    /// Whether it works while the bot runs too.
    any_time: bool,
}

const fn command(
    name: &'static str,
    usage: &'static str,
    help: &'static str,
    params: &'static [&'static str],
    any_time: bool,
) -> Command {
    Command {
        name,
        usage,
        help,
        params,
        any_time,
    }
}

const COMMANDS: &[Command] = &[
    command(
        "continue",
        "",
        "run to the next breakpoint, error or the end",
        &[],
        false,
    ),
    command(
        "step",
        "",
        "run to the next step, going into loops and conditions",
        &[],
        false,
    ),
    command(
        "over",
        "",
        "run this step with everything in it",
        &[],
        false,
    ),
    command(
        "out",
        "",
        "run to the end of the steps this one is in",
        &[],
        false,
    ),
    command(
        "to",
        "<step>",
        "run until that step is next",
        &["id"],
        false,
    ),
    command("retry", "", "run the failed step again", &[], false),
    command("skip", "", "go on after the failed step", &[], false),
    command(
        "pause",
        "",
        "pause before the next step, as Ctrl-C does",
        &[],
        true,
    ),
    command("stop", "", "end the run", &[], true),
    command(
        "where",
        "",
        "show the step, page and current element",
        &[],
        false,
    ),
    command("row", "", "show the row so far", &[], false),
    command("vars", "", "show the variables and inputs", &[], false),
    command(
        "find",
        "<selector>",
        "show what a selector matches here",
        &["selector"],
        false,
    ),
    command(
        "run",
        "<json>",
        "run a step that is not in the bot",
        &["step"],
        false,
    ),
    command(
        "edit",
        "<step> [json]",
        "show a step, or replace it",
        &["id", "step"],
        false,
    ),
    command("save", "", "write the edited bot to its file", &[], false),
    command(
        "break",
        "[<step> [position] | errors]",
        "pause before a step, such as `break title books[4]`, or at all errors; or list these",
        &["id", "at", "errors"],
        true,
    ),
    command(
        "clear",
        "<step> [position] | errors",
        "remove a breakpoint",
        &["id", "at", "errors"],
        true,
    ),
];

/// Why a command did not work.
enum Failure {
    /// It was not written as it should be.
    Params(String),
    Failed(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

pub fn run(mut args: Args) -> Result<ExitCode, ExitCode> {
    // Standard output is for messages.
    args.common.bot.errors_to_stderr = true;
    if args.common.bot.file == "-" {
        return Err(args
            .common
            .invalid("standard input is for commands, so the bot must be in a file"));
    }
    let (bot, source) = args.common.bot.read()?;
    let plan = args.common.plan(&bot)?;
    args.common.block_on(debug(&args, &plan, &source))
}

/// Runs the bot as it is told to, and returns the exit code.
async fn debug(args: &Args, plan: &Plan<'_>, source: &str) -> u8 {
    let common = &args.common;
    let json = common.bot.json;
    let started = Instant::now();
    let mut report = Report::new(common);
    report.start_trace(common, plan, source);
    let mut interruptions = interruptions();
    let session = common.session(!args.headless);
    let session = tokio::select! {
        biased;
        _ = interruptions.recv() => return report.end(plan, started, Outcome::Interrupted),
        session = Session::open(plan, &session) => match session {
            Ok(session) => session,
            Err(error) => return report.end(plan, started, Outcome::Failed(error)),
        },
    };
    report.warn_of(common, plan, &session);

    let (control, debugger) = Debugger::with_file(plan.bot(), Path::new(&common.bot.file), source);
    let mut options = common.options(&report);
    options.debugger = Some(debugger);
    let mut talk = Talk::new(control, json, interruptions);
    let paused = Notify::new();
    // The step that was paused at.
    let mut at = (String::new(), String::new());
    let mut on_event = |event: Event<'_>| {
        if let Some(trace) = &report.trace {
            trace.event(&event);
        }
        match event {
            Event::Paused(pause) => {
                at = (pause.step.to_owned(), pause.position.to_owned());
                let mut place = json!({
                    "step": pause.step,
                    "do": pause.action,
                    "reason": pause.reason.name(),
                    "position": pause.position,
                    "url": pause.url,
                });
                if let Some(error) = pause.error {
                    place["error"] = error.to_json();
                }
                match json {
                    true => notify("paused", &place),
                    false => print(format_args!("{}", place_text(&place))),
                }
                paused.notify_one();
            }
            Event::Resumed if json => notify("resumed", &json!({})),
            Event::Row { row, number, .. } => {
                report.row();
                match json {
                    true => notify("row", &json!({ "number": number, "row": row })),
                    false => {
                        let row = Value::from(row.clone());
                        print(format_args!("{}\n", fit(&format!("row {number}: {row}"))));
                    }
                }
            }
            // What came of the step that was paused at. Errors are told already.
            Event::Ended(end)
                if !json
                    && end.error.is_none()
                    && end.start.step == at.0
                    && end.start.position == at.1 =>
            {
                print(format_args!("{}\n", fit(&describe(&end.to_json()))));
            }
            Event::Absorbed(error) if json => {
                report.absorbed += 1;
                notify("error", &json!({ "error": error.to_json() }));
            }
            Event::Absorbed(error) => report.absorbed(error),
            _ => {}
        }
        Next::Continue(())
    };
    let outcome = tokio::select! {
        biased;
        // It was asked to end again and again.
        () = talk.listen(&paused) => Outcome::Interrupted,
        summary = plan.run(session.page(), &options, &mut on_event) => match talk.interrupted {
            true => Outcome::Interrupted,
            false => Outcome::Ended(summary),
        },
    };
    tokio::select! {
        biased;
        _ = talk.interruptions.recv() => {}
        () = session.close() => {}
    }
    let code = if json {
        let (mut summary, _, code) = report.close(plan, started, &outcome);
        summary.insert("unsaved".into(), talk.control.has_edits().into());
        notify("ended", &summary.into());
        code
    } else {
        report.end(plan, started, outcome)
    };
    talk.offer_to_save().await;
    code
}

/// Takes commands, from people or programs.
struct Talk {
    control: Control,
    json: bool,
    /// Whether someone sits there: it is asked for commands, and obeyed at once. The commands of
    /// a script wait for the bot to pause.
    terminal: bool,
    lines: UnboundedReceiver<String>,
    /// Commands that wait for the bot to pause.
    waiting: VecDeque<String>,
    /// Whether there will be no more commands.
    closed: bool,
    interruptions: UnboundedReceiver<Interruption>,
    /// Whether Ctrl-C asked the bot to pause, and it has not yet.
    pausing: bool,
    stopping: bool,
    interrupted: bool,
}

impl Talk {
    fn new(control: Control, json: bool, interruptions: UnboundedReceiver<Interruption>) -> Self {
        let (sender, lines) = unbounded_channel();
        // A thread, since reading cannot be given up.
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().split(b'\n') {
                let Ok(line) = line else { break };
                if sender
                    .send(String::from_utf8_lossy(&line).into_owned())
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            control,
            json,
            terminal: !json && std::io::stdin().is_terminal(),
            lines,
            waiting: VecDeque::new(),
            closed: false,
            interruptions,
            pausing: false,
            stopping: false,
            interrupted: false,
        }
    }

    /// Obeys commands. Returns only when the run should be given up.
    async fn listen(&mut self, paused: &Notify) {
        loop {
            while let Some(line) = self.next_line() {
                self.obey(&line).await;
                self.prompt();
            }
            let is_done = self.waiting.is_empty() && self.control.is_paused();
            if self.closed && !self.stopping && (self.json || self.terminal || is_done) {
                self.stop();
            }
            tokio::select! {
                line = self.lines.recv(), if !self.closed => match line {
                    Some(line) => self.waiting.push_back(line),
                    None => self.closed = true,
                },
                Some(interruption) = self.interruptions.recv() => {
                    if self.stopping && self.interrupted {
                        return;
                    }
                    let is_key = interruption == Interruption::Key && !self.json;
                    if is_key && !self.pausing && !self.control.is_paused() {
                        self.pausing = true;
                        self.control.pause();
                        print(format_args!("pausing before the next step; Ctrl-C again ends the run\n"));
                    } else {
                        self.interrupted = true;
                        self.stop();
                    }
                }
                () = paused.notified() => {
                    self.pausing = false;
                    if self.waiting.is_empty() {
                        self.prompt();
                    }
                }
            }
        }
    }

    /// The next command that can be obeyed now.
    fn next_line(&mut self) -> Option<String> {
        if self.json || self.control.is_paused() {
            return self.waiting.pop_front();
        }
        if !self.terminal {
            return None;
        }
        let any_time = |line: &String| {
            let name = line.split_whitespace().next().unwrap_or_default();
            // Mistakes are told at once too.
            named(name).map_or(true, |command| command.any_time)
        };
        let at = self.waiting.iter().position(any_time)?;
        self.waiting.remove(at)
    }

    fn prompt(&self) {
        if self.terminal && !self.stopping && self.control.is_paused() {
            print(format_args!("> "));
        }
    }

    fn stop(&mut self) {
        self.stopping = true;
        self.control.stop();
    }

    /// Once the run has ended, takes commands until the edits are saved or given up.
    async fn offer_to_save(&mut self) {
        if !self.control.has_edits() {
            return;
        }
        if !self.json {
            print(format_args!(
                "the edited bot is not saved: `save` or `stop`\n"
            ));
        }
        self.stopping = false;
        while self.control.has_edits() && !self.stopping {
            if self.terminal {
                print(format_args!("> "));
            }
            let line = match self.waiting.pop_front() {
                Some(line) => Some(line),
                None => tokio::select! {
                    line = self.lines.recv() => line,
                    _ = self.interruptions.recv() => None,
                },
            };
            match line {
                Some(line) => self.obey(&line).await,
                None => return,
            }
        }
    }

    async fn obey(&mut self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        if self.json {
            if let Some(answer) = self.answer(line).await {
                print(format_args!("{answer}\n"));
            }
            return;
        }
        let line = line.trim();
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if "help".starts_with(word) || word == "?" {
            print(format_args!("{}", help()));
            return;
        }
        let done = match named(word) {
            Ok(command) => match params_of(command, rest.trim()) {
                Ok(params) => (self.call(command.name, &params).await)
                    .map(|answer| answer_text(command.name, &answer)),
                Err(message) => Err(Failure::Params(message)),
            },
            Err(message) => Err(Failure::Params(message)),
        };
        match done {
            Ok(text) => print(format_args!("{text}")),
            Err(Failure::Params(message)) => print(format_args!("error: {}\n", clean(&message))),
            Err(Failure::Failed(e)) => print(format_args!("error: {}\n", clean(&e.to_string()))),
        }
    }

    /// Answers a JSON-RPC 2.0 message. Those without an `id` get no answer.
    async fn answer(&mut self, line: &str) -> Option<Value> {
        let fail = |id: &Value, code: i32, message: &str| {
            let error = json!({ "code": code, "message": message });
            Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }))
        };
        let request: Value = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(e) => return fail(&Value::Null, -32700, &format!("not JSON: {e}")),
        };
        let id = request.get("id").cloned();
        let given = id.clone().unwrap_or_default();
        let is_id = given.is_null() || given.is_string() || given.is_number();
        let (true, "2.0", Some(method)) = (
            is_id,
            request["jsonrpc"].as_str().unwrap_or_default(),
            request["method"].as_str(),
        ) else {
            let message = "a request is one object with `jsonrpc`: \"2.0\", `id` and `method`";
            return fail(&Value::Null, -32600, message);
        };
        let Some(command) = COMMANDS.iter().find(|command| command.name == method) else {
            let names: Vec<_> = COMMANDS.iter().map(|command| command.name).collect();
            let message = format!("no method {method:?}; there are {}", names.join(", "));
            return id.and_then(|id| fail(&id, -32601, &message));
        };
        let params = match request.get("params") {
            None => Ok(Map::new()),
            Some(Value::Object(params)) => Ok(params.clone()),
            Some(_) => Err("`params` must be an object".to_owned()),
        };
        let params = params.and_then(|params| {
            let unknown = params
                .keys()
                .find(|key| !command.params.contains(&key.as_str()));
            match unknown {
                Some(key) => Err(format!("{method} has no parameter {key:?}")),
                None => Ok(params),
            }
        });
        let done = match params {
            Ok(params) => self.call(command.name, &params).await,
            Err(message) => Err(Failure::Params(message)),
        };
        let id = id?;
        match done {
            Ok(result) => Some(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
            Err(Failure::Params(message)) => fail(&id, -32602, &message),
            Err(Failure::Failed(e)) => {
                let error = json!({ "code": 1, "message": e.to_string(), "data": e.to_json() });
                Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }))
            }
        }
    }

    /// Does what a command says.
    async fn call(&mut self, name: &str, params: &Map<String, Value>) -> Result<Value, Failure> {
        let control = self.control.clone();
        let needed = |key: &str| {
            let missing = || Failure::Params(format!("{name} needs {key:?}"));
            params.get(key).cloned().ok_or_else(missing)
        };
        let text = |key: &str| match needed(key)? {
            Value::String(text) => Ok(text),
            _ => Err(Failure::Params(format!("{key:?} must be a string"))),
        };
        match name {
            "continue" => control.resume(Resume::Continue)?,
            "step" => control.resume(Resume::Step)?,
            "over" => control.resume(Resume::Over)?,
            "out" => control.resume(Resume::Out)?,
            "to" => control.resume(Resume::To(text("id")?))?,
            "retry" => control.resume(Resume::Retry)?,
            "skip" => control.resume(Resume::Skip)?,
            "pause" => control.pause(),
            "stop" => self.stop(),
            "where" => return Ok(control.location().await?),
            "row" => return Ok(control.row().await?),
            "vars" => return Ok(control.vars().await?),
            "find" => return Ok(control.find(needed("selector")?).await?),
            "run" => return Ok(control.run(needed("step")?).await?),
            "edit" => {
                let id = text("id")?;
                match params.get("step") {
                    None => return Ok(control.step(&id)?),
                    Some(step) => control.edit(&id, step)?,
                }
            }
            "save" => return Ok(json!({ "saved": control.save()? })),
            "break" | "clear" => {
                let adds = name == "break";
                if let Some(errors) = params.get("errors") {
                    if *errors != true {
                        return Err(Failure::Params("\"errors\" can only be true".into()));
                    }
                    control.break_at_errors(adds);
                } else if !adds || !params.is_empty() {
                    let breakpoint = Breakpoint {
                        step: text("id")?,
                        at: params.get("at").map(|_| text("at")).transpose()?,
                    };
                    if adds {
                        control.add_breakpoint(breakpoint)?;
                    } else if !control.remove_breakpoint(&breakpoint) {
                        return Err(Failure::Params("there is no such breakpoint".into()));
                    }
                }
                let breakpoints = control.breakpoints();
                let list = breakpoints
                    .iter()
                    .map(|b| json!({ "id": b.step, "at": b.at }));
                return Ok(json!({
                    "breakpoints": list.collect::<Vec<_>>(),
                    "errors": control.breaks_at_errors(),
                }));
            }
            _ => return Err(Failure::Params(format!("no command {name:?}"))),
        }
        Ok(json!({}))
    }
}

fn notify(method: &str, params: &Value) {
    let message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
    print(format_args!("{message}\n"));
}

/// The command that `word` is or starts.
fn named(word: &str) -> Result<&'static Command, String> {
    let short = match word {
        "s" => "step",
        "o" => "over",
        "c" => "continue",
        word => word,
    };
    if let Some(command) = COMMANDS.iter().find(|command| command.name == short) {
        return Ok(command);
    }
    let starts = COMMANDS
        .iter()
        .filter(|command| command.name.starts_with(short));
    match starts.collect::<Vec<_>>()[..] {
        [command] => Ok(command),
        [] => Err(format!("no command {word:?}; `help` lists them")),
        ref several => {
            let names: Vec<_> = several.iter().map(|command| command.name).collect();
            Err(format!("{word:?} can be {}", names.join(" or ")))
        }
    }
}

/// The parameters in what follows a command.
fn params_of(command: &Command, rest: &str) -> Result<Map<String, Value>, String> {
    let mut params = Map::new();
    let usage = || format!("usage: {} {}", command.name, command.usage);
    let json = |text: &str| {
        serde_json::from_str::<Value>(text).map_err(|e| format!("the step is not valid JSON: {e}"))
    };
    let (word, more) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let more = more.trim();
    match (command.name, word, more) {
        ("break", "", _) => {}
        ("to" | "find" | "run" | "edit" | "clear", "", _) => return Err(usage()),
        ("find", ..) => {
            // Several are written as in a bot.
            let list = serde_json::from_str(rest).ok().filter(Value::is_array);
            params.insert("selector".into(), list.unwrap_or_else(|| rest.into()));
        }
        ("run", ..) => {
            params.insert("step".into(), json(rest)?);
        }
        ("edit", ..) => {
            params.insert("id".into(), word.into());
            if !more.is_empty() {
                params.insert("step".into(), json(more)?);
            }
        }
        ("break" | "clear", "errors", "") => {
            params.insert("errors".into(), true.into());
        }
        ("break" | "clear", ..) => {
            params.insert("id".into(), word.into());
            if !more.is_empty() {
                params.insert("at".into(), more.into());
            }
        }
        ("to", _, "") => {
            params.insert("id".into(), word.into());
        }
        (_, "", _) => {}
        _ => return Err(usage()),
    }
    Ok(params)
}

fn help() -> String {
    let mut out = String::new();
    for command in COMMANDS {
        let written = format!("{} {}", command.name, command.usage);
        let _ = writeln!(out, "{written:<36} {}", command.help);
    }
    out.push_str("The start of a command is enough; s, o and c are step, over and continue.\n");
    out
}

/// What a command answers, for people.
fn answer_text(name: &str, answer: &Value) -> String {
    let mut out = String::new();
    match name {
        "where" => {
            out.push_str(&place_text(answer));
            if let Some(html) = answer["element"]["html"].as_str() {
                let _ = writeln!(out, "current element: {}", clean(html));
            }
        }
        "row" if answer.as_object().is_some_and(Map::is_empty) => {
            out.push_str("the row is empty\n");
        }
        "row" => values(answer, &mut out),
        "vars" => {
            for kind in ["vars", "inputs"] {
                let _ = writeln!(out, "{kind}:");
                values(&answer[kind], &mut out);
            }
        }
        "find" => {
            if let Some(message) = answer["message"].as_str() {
                let _ = writeln!(out, "{}", clean(message));
            } else {
                let selector = answer["selector"].as_str().unwrap_or_default();
                let _ = writeln!(out, "{} matched {}", clean(selector), answer["matched"]);
            }
            for element in answer["elements"].as_array().into_iter().flatten() {
                let html = element["html"].as_str().unwrap_or("(gone)");
                let _ = writeln!(out, "  {}", clean(html));
            }
        }
        "run" => {
            let _ = writeln!(out, "{}", fit(&describe(answer)));
        }
        "edit" if answer.get("do").is_some() => {
            let _ = writeln!(out, "{answer}");
        }
        "edit" => out.push_str("it applies the next time the step runs; `save` keeps it\n"),
        "save" if answer["saved"] == true => out.push_str("saved\n"),
        "save" => out.push_str("there is nothing to save\n"),
        "break" | "clear" => {
            let list = answer["breakpoints"].as_array().into_iter().flatten();
            for breakpoint in list {
                let id = breakpoint["id"].as_str().unwrap_or_default();
                let at = breakpoint["at"].as_str().unwrap_or_default();
                let _ = writeln!(out, "{}", format!("break {id} {at}").trim_end());
            }
            if answer["errors"] == true {
                out.push_str("break errors\n");
            }
            if out.is_empty() {
                out.push_str("no breakpoints\n");
            }
        }
        _ => {}
    }
    out
}

fn values(object: &Value, out: &mut String) {
    for (name, value) in object.as_object().into_iter().flatten() {
        let _ = writeln!(out, "  {}", fit(&format!("{name} = {value}")));
    }
}

/// Where a run is paused.
fn place_text(place: &Value) -> String {
    let text = |key: &str| place[key].as_str().unwrap_or_default();
    let position = match text("position") {
        "" => String::new(),
        position => format!(" in {position}"),
    };
    let how = match text("reason") {
        "error" => "failed at",
        "breakpoint" => "breakpoint at",
        _ => "at",
    };
    let line = format!(
        "{how} {} ({}){position}  {}",
        text("step"),
        text("do"),
        text("url")
    );
    let mut out = format!("{}\n", fit(&line));
    if let Some(message) = place["error"]["message"].as_str() {
        let _ = writeln!(out, "{}", clean(message));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbg_1_commands_can_be_short() {
        for (word, expected) in [
            ("s", "step"),
            ("o", "over"),
            ("c", "continue"),
            ("ed", "edit"),
            ("ste", "step"),
            ("sto", "stop"),
        ] {
            assert_eq!(named(word).map(|command| command.name), Ok(expected));
        }
        assert_eq!(
            named("r").err().unwrap(),
            "\"r\" can be retry or row or run"
        );
        assert!(named("quit").is_err());
    }

    #[test]
    fn dbg_5_there_is_no_way_back() {
        assert!(named("back").is_err() && named("undo").is_err());
    }

    #[test]
    fn dbg_1_commands_and_methods_have_the_same_parameters() {
        for (line, expected) in [
            ("to a", json!({ "id": "a" })),
            ("break", json!({})),
            ("break a", json!({ "id": "a" })),
            ("break a books[4]", json!({ "id": "a", "at": "books[4]" })),
            ("clear errors", json!({ "errors": true })),
            ("find div > a", json!({ "selector": "div > a" })),
            ("find [title]", json!({ "selector": "[title]" })),
            (r#"find ["a", "b"]"#, json!({ "selector": ["a", "b"] })),
            (
                r#"run { "do": "back" }"#,
                json!({ "step": { "do": "back" } }),
            ),
            ("edit a", json!({ "id": "a" })),
            (
                r#"edit a {"do":"back"}"#,
                json!({ "id": "a", "step": { "do": "back" } }),
            ),
        ] {
            let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
            let command = named(word).ok().unwrap();
            let params = params_of(command, rest).unwrap();
            assert!(
                params
                    .keys()
                    .all(|key| command.params.contains(&key.as_str()))
            );
            assert_eq!(Value::from(params), expected, "{line}");
        }
        for line in ["to", "to a b", "step 5", "edit", "run {", "clear"] {
            let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
            assert!(
                params_of(named(word).ok().unwrap(), rest).is_err(),
                "{line}"
            );
        }
    }
}
