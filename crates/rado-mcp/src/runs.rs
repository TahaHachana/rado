//! Runs bots in the background, and tells what came of them (AGT-5, AGT-8).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use rado_bot::{Bot, Flow, Input, Type};
use rado_run::history::{self, Filter, History};
use rado_run::{
    Capture, Debugger, Error, Event, FILES, FlowHistory, Next, Options, PASSED_ROWS, Plan,
    SessionOptions, Summary, Trace, read_secrets, secret_variable,
};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::folder::Folder;
use crate::sessions::Session;
use crate::tools::Failure;

/// How many bots can run at a time.
const AT_ONCE: usize = 4;
/// How many runs of a bot are kept.
pub const KEEP: usize = 20;
/// How much of a result is for rows, of the 8,000 characters that there are at most (AGT-5).
pub const ROWS: usize = 6000;
/// How much of one that tells of several things is for each of them.
pub const FEW: usize = 2000;
/// How many rows are shown right after a run.
const FIRST: usize = 5;
/// How long texts in a row that is too long for a result can be.
const TEXT: usize = 200;
/// How long the browsers have to close when the server ends.
const CLOSING: Duration = Duration::from_secs(10);

/// The runs in a folder.
pub struct Runs {
    folder: PathBuf,
    /// How long a session can go unused.
    idle: Duration,
    /// Those that this server started, by their ids. Sessions stay after their end, since they
    /// may have edits.
    active: Mutex<HashMap<String, Active>>,
}

#[derive(Clone)]
pub struct Active {
    /// Ends the run.
    pub stop: CancellationToken,
    /// Tells that it has ended.
    pub done: CancellationToken,
    session: Option<Arc<Session>>,
}

/// The id of a run, and its session if it is one; or why it did not start.
pub type Started = Result<(String, Option<Arc<Session>>), Failure>;

/// A bot or flow to run.
pub struct Job {
    pub source: String,
    /// Where it came from, if that is a file.
    pub file: Option<PathBuf>,
    pub inputs: Map<String, Value>,
    /// The file for its logins.
    pub session: Option<PathBuf>,
    /// The folder that a flow has its bots in.
    pub folder: PathBuf,
    /// The file for the rows that a flow keeps.
    pub store: Option<PathBuf>,
    pub max_rows: Option<usize>,
    /// Whether to pause it, as a session.
    pub debug: bool,
}

/// Which part of the rows or the trace to show.
#[derive(Default)]
pub struct Part {
    pub trace: bool,
    pub filter: Filter,
    pub event: Option<u64>,
    /// Show the rows after this stage of a flow.
    pub stage: Option<String>,
    /// The first row or line, from 1.
    pub from: usize,
}

/// What is kept of a run.
enum Kept {
    Bot(History),
    Flow(FlowHistory),
}

impl Kept {
    fn read(folder: PathBuf) -> Result<Self, String> {
        match FlowHistory::is_in(&folder) {
            true => FlowHistory::read(folder).map(Self::Flow),
            false => History::read(folder).map(Self::Bot),
        }
    }

    fn summary(&self) -> &Value {
        match self {
            Self::Bot(run) => run.summary(),
            Self::Flow(run) => run.summary(),
        }
    }

    fn rows(&self, from: usize) -> Vec<Value> {
        match self {
            Self::Bot(run) => run.rows(from),
            Self::Flow(run) => run.rows(from),
        }
    }

    /// The part of the trace that is asked for, or `None` if that is rows.
    fn text(&self, part: &Part) -> Result<Option<String>, String> {
        Ok(match (self, part.event) {
            (Self::Bot(run), Some(n)) => Some(run.event_text(n)?),
            (Self::Flow(_), Some(_)) => {
                return Err(
                    "this is the run of a flow, whose events have no numbers; its bots \
                            have runs of their own"
                        .into(),
                );
            }
            (_, None) if !part.trace => None,
            (Self::Bot(run), None) => Some(run.tree(&part.filter)?),
            (Self::Flow(run), None) => Some(run.text(&part.filter)?),
        })
    }
}

impl Runs {
    pub fn new(folder: &Path, idle: Duration) -> Self {
        Self {
            folder: folder.to_owned(),
            idle,
            active: Mutex::default(),
        }
    }

    /// Starts a run, and returns its id.
    pub async fn start(&self, job: Job) -> Result<String, Failure> {
        let mut active = Active {
            stop: CancellationToken::new(),
            done: CancellationToken::new(),
            session: None,
        };
        // It takes a place before its id is known.
        let place = format!("starting {:p}", &active);
        {
            let mut all = self.active.lock().unwrap();
            all.retain(|_, run| !run.done.is_cancelled() || run.session.is_some());
            let running = all.iter().filter(|(_, run)| !run.done.is_cancelled());
            let mut ids: Vec<_> = running.map(|(id, _)| id.as_str()).collect();
            if ids.len() >= AT_ONCE {
                ids.sort_unstable();
                let ids = ids.join(", ");
                return Err(format!("{AT_ONCE} bots run already: {ids}; `close` ends one").into());
            }
            all.insert(place.clone(), active.clone());
        }
        let (sender, started) = oneshot::channel();
        let folder = self.folder.clone();
        match Flow::is_in(&job.source) {
            true => tokio::spawn(crate::flows::execute(job, folder, active.clone(), sender)),
            false => tokio::spawn(execute(job, folder, self.idle, active.clone(), sender)),
        };
        let started = started.await;
        let mut all = self.active.lock().unwrap();
        all.remove(&place);
        let (id, session) =
            started.unwrap_or_else(|_| Err("the run did not start".to_owned().into()))?;
        active.session = session;
        all.insert(id.clone(), active);
        Ok(id)
    }

    /// Waits for a run to end, and returns whether it has.
    pub async fn wait(&self, id: &str, limit: Duration) -> bool {
        let done = self
            .active
            .lock()
            .unwrap()
            .get(id)
            .map(|run| run.done.clone());
        match done {
            Some(done) => tokio::time::timeout(limit, done.cancelled()).await.is_ok(),
            None => true,
        }
    }

    /// The session with this id, or the start of it. Without one, the only open session, or else
    /// the latest.
    pub fn session(&self, id: Option<&str>) -> Result<(String, Arc<Session>), Failure> {
        let all = self.active.lock().unwrap();
        let sessions = all
            .iter()
            .filter_map(|(id, run)| Some((id, run.done.is_cancelled(), run.session.clone()?)));
        let fits = |known: &str| id.is_none_or(|id| known.starts_with(id));
        let mut found: Vec<_> = sessions.filter(|(known, ..)| fits(known)).collect();
        found.sort_by_key(|(id, ..)| *id);
        if id.is_none() {
            let open = found.iter().filter(|(_, ended, _)| !ended).count();
            match open {
                0 => drop(found.drain(..found.len().saturating_sub(1))),
                _ => found.retain(|(_, ended, _)| !ended),
            }
        }
        let ids: Vec<_> = found.iter().map(|(id, ..)| id.as_str()).collect();
        match (&found[..], id) {
            ([(id, _, session)], _) => Ok(((*id).clone(), session.clone())),
            ([], Some(id)) => Err(format!("there is no session {id:?}; `open` starts one").into()),
            ([], None) => Err("there is no session; `open` starts one".to_owned().into()),
            _ => Err(format!("give the `session`: {}", ids.join(" or ")).into()),
        }
    }

    /// Waits until a session is done with its last command, and tells what happened.
    pub async fn settle(
        &self,
        id: &str,
        session: &Session,
        limit: Duration,
    ) -> Result<Value, Failure> {
        let settled = async {
            tokio::select! {
                () = session.paused() => {}
                _ = self.wait(id, limit) => {}
            }
        };
        let _ = tokio::time::timeout(limit, settled).await;
        session.touch();
        let mut said = session.news();
        if said.get("paused").is_none() {
            if self.wait(id, Duration::ZERO).await {
                let mut ended = self.summary(id)?;
                ended["ended"] = true.into();
                if let Some(did) = said.get("did") {
                    ended["did"] = did.clone();
                }
                session.add_edits(&mut ended);
                said = ended;
            } else {
                said["running"] = true.into();
                said["wait"] = "`debug` without a command waits for it to pause".into();
            }
        }
        said["session"] = id.into();
        Ok(said)
    }

    /// Ends a run or session, and tells how it went.
    pub async fn close(&self, id: &str) -> Result<Value, Failure> {
        let was_running = self.stop(id).await;
        let session = self
            .active
            .lock()
            .unwrap()
            .get(id)
            .and_then(|run| run.session.clone());
        let edited = session.filter(|session| session.control.has_edits());
        if !was_running && edited.is_none() {
            return Err(format!("the run {id} has ended already").into());
        }
        let mut said = self.summary(id)?;
        if let Some(session) = edited {
            session.add_edits(&mut said);
        }
        Ok(said)
    }

    /// Ends a run, and waits until its browser is gone. Returns whether it was running.
    pub async fn stop(&self, id: &str) -> bool {
        let run = self.active.lock().unwrap().get(id).cloned();
        let Some(run) = run.filter(|run| !run.done.is_cancelled()) else {
            return false;
        };
        run.stop.cancel();
        let _ = tokio::time::timeout(CLOSING, run.done.cancelled()).await;
        true
    }

    /// Ends all runs.
    pub async fn stop_all(&self) {
        let all: Vec<_> = self.active.lock().unwrap().values().cloned().collect();
        all.iter().for_each(|run| run.stop.cancel());
        let ends = async {
            for run in &all {
                run.done.cancelled().await;
            }
        };
        let _ = tokio::time::timeout(CLOSING, ends).await;
    }

    /// The whole id of a run, from the start of it, or of the latest.
    pub fn id(&self, run: Option<&str>) -> Result<String, Failure> {
        let folder = history::find(&self.folder, run).map_err(|_| self.unknown(run))?;
        let name = folder.file_name().unwrap_or_default();
        Ok(name.to_string_lossy().into_owned())
    }

    fn unknown(&self, run: Option<&str>) -> Failure {
        let runs = history::runs(&self.folder);
        let ids = runs
            .iter()
            .filter_map(|(_, summary)| summary["run"].as_str());
        let ids: Vec<_> = ids
            .filter(|id| run.is_none_or(|run| id.starts_with(run)))
            .collect();
        match (run, &ids[..]) {
            (Some(run), []) => format!("there is no run {run:?}"),
            (None, _) => "there are no runs yet".to_owned(),
            (Some(run), ids) => format!("{run:?} can be {}", ids[..ids.len().min(10)].join(" or ")),
        }
        .into()
    }

    /// How a run went, or goes, with its first rows.
    pub fn summary(&self, id: &str) -> Result<Value, Failure> {
        let run = Kept::read(self.folder.join(rado_run::RUNS).join(id))?;
        let mut said = self.about(id, &run);
        let rows = run.rows(1);
        let (shown, _) = page(&rows[..rows.len().min(FIRST)], FEW);
        if shown.len() < rows.len() {
            said["next"] = format!("`results` with \"from\": {}", shown.len() + 1).into();
        }
        said["first"] = shown.into();
        if said["ok"] == false && said["interrupted"] != true {
            let what = match run {
                Kept::Bot(_) => "steps",
                Kept::Flow(_) => "stages",
            };
            let how = format!("`results` with \"failed\": true shows the {what} that failed");
            said["trace"] = how.into();
        }
        Ok(said)
    }

    /// What is known of a run besides its rows.
    fn about(&self, id: &str, run: &Kept) -> Value {
        let mut said = json!({ "run": id });
        let summary = run.summary();
        for key in [
            "ok",
            "rows",
            "absorbed",
            "stages",
            "seconds",
            "interrupted",
            "closed",
            "files",
            "login",
            "warnings",
            "message",
            "error",
        ] {
            if let Some(value) = summary.get(key) {
                said[key] = fit(value.clone(), FEW);
            }
        }
        if summary.get("ok").is_none() {
            said["rows"] = run.rows(1).len().into();
            let active = self.active.lock().unwrap();
            match active.get(id).is_some_and(|run| !run.done.is_cancelled()) {
                true => {
                    said["running"] = true.into();
                    said["wait"] = "`results` with \"wait\": true; `close` ends it".into();
                }
                false => said["running"] = "it did not end properly".into(),
            }
        }
        said
    }

    /// A part of the rows or the trace of a run.
    pub fn results(&self, id: &str, part: &Part) -> Result<Value, Failure> {
        let run = Kept::read(self.folder.join(rado_run::RUNS).join(id))?;
        let mut said = self.about(id, &run);
        let from = part.from.max(1);
        let text = match run.text(part)? {
            Some(text) => text,
            None => {
                let rows = match (&part.stage, &run) {
                    (None, _) => run.rows(from),
                    (Some(_), Kept::Bot(_)) => {
                        return Err("this is the run of a bot, which has no stages"
                            .to_owned()
                            .into());
                    }
                    (Some(stage), Kept::Flow(run)) => {
                        said["stage"] = stage.as_str().into();
                        let mut rows = run.rows_after(stage)?;
                        if rows.len() == PASSED_ROWS {
                            let note = "only the first 1,000 rows after a stage are kept";
                            said["note"] = note.into();
                        }
                        rows.drain(..rows.len().min(from - 1));
                        rows
                    }
                };
                let (shown, shortened) = page(&rows, ROWS);
                if shown.len() < rows.len() {
                    said["next"] = format!("\"from\": {}", from + shown.len()).into();
                }
                if shortened {
                    said["shortened"] = "long texts of this row were cut".into();
                }
                said["from"] = from.into();
                said["page"] = shown.into();
                return Ok(said);
            }
        };
        let mut shown = String::new();
        let mut lines = text.lines().enumerate().skip(from - 1);
        for (i, line) in &mut lines {
            if !shown.is_empty() && shown.len() + line.len() > ROWS {
                said["next"] = format!("\"from\": {}", i + 1).into();
                break;
            }
            shown.push_str(&cut(line, ROWS));
            shown.push('\n');
        }
        said["text"] = shown.into();
        Ok(said)
    }
}

/// The first of `rows` that fit in a result, and whether something in them was cut. There is
/// always one, if there are any.
fn page(rows: &[Value], limit: usize) -> (Vec<Value>, bool) {
    let mut length = 0;
    let short = rows.iter().take_while(|row| {
        length += row.to_string().len() + 1;
        length <= limit
    });
    let shown: Vec<_> = short.cloned().collect();
    match (shown.is_empty(), rows.first()) {
        (true, Some(first)) => (vec![fit(first.clone(), limit)], true),
        _ => (shown, false),
    }
}

/// `value`, with long texts cut if it would not fit in a result. They say how much is missing.
pub fn fit(value: Value, limit: usize) -> Value {
    if value.to_string().len() <= limit {
        return value;
    }
    for length in [limit * 3 / 4, limit / 4, TEXT] {
        let mut short = value.clone();
        shorten(&mut short, length);
        if short.to_string().len() <= limit {
            return short;
        }
    }
    let mut short = value;
    shorten(&mut short, TEXT);
    cut(&short.to_string(), limit).into()
}

fn shorten(value: &mut Value, length: usize) {
    match value {
        Value::String(text) if text.len() > length => {
            let whole = text.chars().count();
            let start = cut(text, length);
            let start = start.trim_end_matches("...");
            let missing = whole - start.chars().count();
            *text = format!("{start}... ({missing} more characters)");
        }
        Value::Array(items) => items.iter_mut().for_each(|item| shorten(item, length)),
        Value::Object(fields) => fields.values_mut().for_each(|field| shorten(field, length)),
        _ => {}
    }
}

/// The start of a text, of at most `length` bytes.
fn cut(text: &str, length: usize) -> String {
    if text.len() <= length {
        return text.to_owned();
    }
    let end = (0..=length).rev().find(|&end| text.is_char_boundary(end));
    format!("{}...", &text[..end.unwrap_or_default()])
}

/// The inputs of a run: those an agent gave, with files from `folder` only, and secrets from the
/// environment.
pub fn inputs(
    declared: &IndexMap<String, Input>,
    given: &Map<String, Value>,
    folder: &Path,
) -> Result<Map<String, Value>, Failure> {
    let is_secret = |name: &&String| declared.get(*name).is_some_and(|input| input.secret);
    if let Some(name) = given.keys().find(is_secret) {
        let variable = secret_variable(name);
        let message = format!(
            "{name} is a secret, which tools do not take. Whoever runs this server can set the environment variable {variable} for it"
        );
        return Err(message.into());
    }
    let mut inputs = given.clone();
    for (name, value) in &mut inputs {
        let is_file = declared
            .get(name)
            .is_some_and(|input| input.r#type == Type::File);
        if let (true, Value::String(file)) = (is_file, &mut *value) {
            let path = Folder::new(folder)?.given(file);
            let path = path.map_err(|e| format!("input {name}: {e}"))?;
            *file = path.to_string_lossy().into_owned();
        }
    }
    inputs.extend(read_secrets(
        declared,
        |_| false,
        |name| std::env::var(name).ok(),
    )?);
    Ok(inputs)
}

/// Runs a bot to its end. Tells its id once it is sure to have a trace.
async fn execute(
    job: Job,
    folder: PathBuf,
    idle: Duration,
    active: Active,
    started: oneshot::Sender<Started>,
) {
    let _done = active.done.drop_guard();
    let bot = match Bot::parse(&job.source) {
        Ok(bot) => bot,
        Err(problems) => return drop(started.send(Err(problems.into()))),
    };
    let plan =
        inputs(&bot.inputs, &job.inputs, &folder).and_then(|inputs| Ok(Plan::new(&bot, &inputs)?));
    let plan = match plan {
        Ok(plan) => plan,
        Err(failure) => return drop(started.send(Err(failure))),
    };
    let trace = match Trace::create(&folder, &plan, &job.source, job.file.as_deref()) {
        Ok(trace) => trace,
        Err(e) => {
            let message = format!("cannot keep the run: {e}");
            return drop(started.send(Err(message.into())));
        }
    };
    let mut options = Options {
        capture: Capture::Errors,
        files: Some(folder.join(FILES)),
        session: job.session.clone(),
        ..Default::default()
    };
    let session = job.debug.then(|| {
        let (control, debugger) = match &job.file {
            Some(file) => Debugger::with_file(&bot, file, &job.source),
            None => Debugger::new(&bot),
        };
        options.debugger = Some(debugger);
        Arc::new(Session::new(control))
    });
    // Nobody may wait for it any more.
    let told = (plan.id().to_owned(), session.clone());
    if started.send(Ok(told)).is_err() {
        active.stop.cancel();
    }

    let since = Instant::now();
    let mut rows = 0;
    let mut absorbed = 0;
    let mut saved = 0;
    let mut warnings = Vec::new();
    let mut on_event = |event: Event<'_>| {
        trace.event(&event);
        if let Some(session) = &session {
            session.hear(&event);
        }
        match event {
            Event::Row { .. } => rows += 1,
            Event::Absorbed(_) => absorbed += 1,
            Event::Warning(message) => warnings.push(Value::from(message)),
            Event::Saved { .. } => saved += 1,
            _ => {}
        }
        match job.max_rows.is_some_and(|max| rows >= max) {
            true => Next::Break(()),
            false => Next::Continue(()),
        }
    };
    let mut unused = false;
    let is_idle = async {
        match &session {
            Some(session) => session.idle(idle).await,
            None => std::future::pending().await,
        }
    };
    let ended = tokio::select! {
        biased;
        () = active.stop.cancelled() => None,
        () = is_idle => {
            unused = true;
            None
        }
        ended = run(&plan, &options, &mut on_event) => Some(ended),
    };
    let mut summary = json!({ "ok": true, "run": plan.id(), "rows": rows, "absorbed": absorbed });
    summary["seconds"] = (since.elapsed().as_millis() as f64 / 1000.0).into();
    if saved > 0 {
        let folder = Path::new(FILES).join(plan.id());
        summary["files"] = json!({ "saved": saved, "folder": folder.to_string_lossy() });
    }
    if !warnings.is_empty() {
        summary["warnings"] = warnings.into();
    }
    if job.session.is_none() && rado_run::needs_session(&bot) {
        summary["login"] = "not kept, since there was no `session_file`".into();
    }
    let error = match ended {
        None => {
            summary["interrupted"] = true.into();
            summary["ok"] = false.into();
            if unused {
                let message = format!("it was not used for {} seconds", idle.as_secs());
                summary["closed"] = message.into();
            }
            None
        }
        Some(Ok(ended)) => {
            if let Some(message) = ended.message {
                summary["message"] = message.into();
            }
            ended.error
        }
        Some(Err(error)) => Some(error),
    };
    if let Some(error) = error {
        summary["ok"] = false.into();
        summary["error"] = error.to_json();
    }
    if let Value::Object(summary) = &summary {
        // Without its end it is told as a run that did not end properly.
        let _ = trace.end(summary, KEEP);
    }
}

async fn run(
    plan: &Plan<'_>,
    options: &Options,
    on_event: &mut (dyn FnMut(Event<'_>) -> Next + Send),
) -> Result<Summary, Error> {
    let session = rado_run::Session::open(plan, &SessionOptions::default()).await?;
    let summary = plan.run(session.page(), options, on_event).await;
    session.close().await;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agt_5_pages_of_rows_are_short() {
        let rows: Vec<_> = (0..1000)
            .map(|i| json!({ "i": i, "text": "x".repeat(90) }))
            .collect();
        let mut from = 0;
        let mut pages = 0;
        while from < rows.len() {
            let (shown, shortened) = page(&rows[from..], ROWS);
            assert!(!shortened && Value::from(shown.clone()).to_string().len() <= ROWS + 2);
            assert_eq!(shown[..], rows[from..from + shown.len()]);
            from += shown.len();
            pages += 1;
        }
        assert!((15..25).contains(&pages), "{pages}");
        assert_eq!(page(&[], ROWS), (vec![], false));

        let long = [json!({ "a": "é".repeat(9000), "b": 1 }), json!({})];
        let (shown, shortened) = page(&long, ROWS);
        assert!(shortened && shown.len() == 1);
        assert_eq!(shown[0]["b"], 1);
        assert!(
            shown[0]["a"]
                .as_str()
                .unwrap()
                .ends_with(" more characters)")
        );
        assert!(fit(json!("x".repeat(7000)), ROWS).as_str().unwrap().len() > ROWS / 2);
        let many = [json!({ "a": vec!["text"; 5000] })];
        let (shown, _) = page(&many, ROWS);
        assert!(shown[0].to_string().len() < 8000);
    }
}
