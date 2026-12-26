//! The Chrome window for the site, and the runs in it.

use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rado_bot::{Bot, Checked};
use rado_run::{
    Capture, Debugger, Error, Event, FILES, FlowEvent, FlowPlan, Kept, Next, Options, Plan,
    Session, SessionOptions, StageCount, Trace,
};
use serde_json::{Map, Value, json};
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::live::Live;
use crate::run::{Start, Wanted};
use crate::state::{State, Window, folder_of, notification};

/// How long noting the logins, or going on with them, may take.
const LONG: Duration = Duration::from_secs(20);
/// How many runs of a bot are kept, as `rado run` does.
const KEEP: usize = 20;

/// Does what tabs want of the window, until `over` is ready. Then closes it, and returns what
/// `over` did. Runs are kept in `folder`.
pub async fn serve<T>(
    state: &Arc<State>,
    wanted: &mut UnboundedReceiver<Wanted>,
    options: &SessionOptions,
    folder: &Path,
    over: impl Future<Output = T>,
) -> T {
    // Told rather than dropped, so that the run and the browser end properly.
    let ending = Arc::new(Notify::new());
    let mut windows = Windows {
        state,
        options: options.clone(),
        kept: None,
        folder,
        ending: &ending,
        session: None,
        live: None,
        is_over: false,
    };
    let over = async {
        let result = over.await;
        ending.notify_one();
        result
    };
    tokio::join!(over, windows.serve(wanted)).0
}

/// An error before a flow runs, in words for people who have no command line.
fn in_editor(error: &Error) -> Value {
    let mut json = error.to_json();
    if let Some((what, option)) = error.message.split_once("; give one with --input ") {
        let name = option.trim_end_matches("=FILE");
        json["message"] = format!("{what}; choose one for {name} under Values").into();
    }
    json
}

struct Windows<'s> {
    state: &'s Arc<State>,
    options: SessionOptions,
    /// What the browser before had, until the next goes on with it.
    kept: Option<Kept>,
    folder: &'s Path,
    ending: &'s Notify,
    session: Option<Session>,
    live: Option<Live>,
    is_over: bool,
}

impl Windows<'_> {
    async fn serve(&mut self, wanted: &mut UnboundedReceiver<Wanted>) {
        let mut next = None;
        while !self.is_over {
            let want = match next.take() {
                Some(want) => want,
                None => {
                    let closed = async {
                        match &self.session {
                            Some(session) => session.closed().await,
                            None => std::future::pending().await,
                        }
                    };
                    tokio::select! {
                        () = self.ending.notified() => break,
                        () = closed => {
                            self.close().await;
                            continue;
                        }
                        want = wanted.recv() => match want {
                            Some(want) => want,
                            None => break,
                        },
                    }
                }
            };
            // Each file has a browser of its own, as each bot of a flow has when that runs.
            let want = match want {
                Wanted::Open(target) => {
                    self.close().await;
                    self.kept = None;
                    match self.state.go_to(target) {
                        true => Wanted::Window,
                        false => continue,
                    }
                }
                Wanted::Back => {
                    self.close().await;
                    self.kept = None;
                    self.state.go_back();
                    continue;
                }
                Wanted::Flow(most) => {
                    next = self.run_flow(most, wanted).await;
                    continue;
                }
                want => want,
            };
            let Some((bot, source)) = self.state.bot_and_source() else {
                continue;
            };
            next = match want {
                Wanted::Window => {
                    if self.session.is_none() {
                        // Its errors are told with the window.
                        let _ = self.open(&bot).await;
                    }
                    None
                }
                Wanted::Run(start, full) => {
                    let capture = if full {
                        Capture::Always
                    } else {
                        Capture::Errors
                    };
                    self.run(&bot, &source, &start, capture, wanted).await
                }
                Wanted::Move { to_window } => {
                    self.move_site(&bot, to_window).await;
                    None
                }
                // These were done above, or are for a run that is over.
                Wanted::Open(_) | Wanted::Back | Wanted::Flow(_) | Wanted::Stop => None,
            };
        }
        self.close().await;
    }

    async fn close(&mut self) {
        self.live = None;
        if let Some(session) = self.session.take() {
            session.close().await;
            self.state.set_window(Window::Closed);
        }
    }

    fn plan<'b>(&self, bot: &'b Bot) -> Result<Plan<'b>, Vec<Value>> {
        let values = self.state.values_for(&bot.inputs);
        let values = values
            .map_err(|message| vec![json!({ "code": "invalid_arguments", "message": message })])?;
        let plan = Plan::new(bot, &values)
            .map_err(|errors| errors.iter().map(Error::to_json).collect::<Vec<_>>())?;
        self.state.site.keep_secret(plan.secrets());
        Ok(plan)
    }

    /// Runs the flow, or tries it with the first `most` rows of each source (EDT-22). Returns what
    /// was wanted meanwhile, which ended the run.
    async fn run_flow(
        &mut self,
        most: Option<NonZeroU32>,
        wanted: &mut UnboundedReceiver<Wanted>,
    ) -> Option<Wanted> {
        let state: &State = self.state;
        let (checked, source) = state.flow_and_source()?;
        state.run_starts();
        let mut plan = match self.plan_flow(&checked, most) {
            Ok(plan) => plan,
            Err(errors) => {
                state.run_failed(errors);
                return None;
            }
        };
        // For the values beside the fields in forms.
        plan.tell_all_rows();
        let file = state.file();
        let bots = folder_of(&file);
        let trace = plan.trace(self.folder, &source, Some(&file), bots, Capture::Errors);
        let trace = match trace {
            Ok(trace) => trace,
            Err(e) => {
                let message = format!("cannot keep the run: {e}");
                state.run_failed(vec![json!({ "message": message })]);
                return None;
            }
        };
        state.flow_started(plan.id(), most, &plan.warnings);
        let since = Instant::now();
        let (mut rows, mut absorbed) = (0, 0);
        let mut warnings: Vec<_> = plan.warnings.iter().cloned().map(Value::from).collect();
        let mut on_event = |event: FlowEvent<'_>| {
            trace.flow_event(&event);
            match event {
                FlowEvent::Row { .. } => rows += 1,
                FlowEvent::Absorbed(_) => absorbed += 1,
                FlowEvent::Warning(message) => warnings.push(message.into()),
                _ => {}
            }
            state.hear_flow(&event);
            Next::Continue(())
        };
        let mut next = None;
        let mut why = None;
        let summary = {
            let run = plan.run(&mut on_event);
            tokio::pin!(run);
            loop {
                tokio::select! {
                    biased;
                    summary = &mut run => break Some(summary),
                    () = self.ending.notified() => {
                        self.is_over = true;
                        why = Some("the editor ended");
                    }
                    want = wanted.recv() => match want {
                        Some(Wanted::Stop) => why = Some("stopped"),
                        Some(want @ Wanted::Flow(_)) => {
                            next = Some(want);
                            why = Some("started again");
                        }
                        Some(want @ (Wanted::Open(_) | Wanted::Back)) => {
                            next = Some(want);
                            why = Some("another file was opened");
                        }
                        _ => continue,
                    },
                }
                break None;
            }
        };
        let mut error = summary.and_then(|summary| summary.error);
        if let Err(e) = plan.save() {
            error.get_or_insert(e);
        }
        state.flow_is_at(&plan.counts(), true, error.as_ref());
        let stages: Vec<_> = plan.counts().iter().map(StageCount::to_json).collect();
        plan.close().await;
        let mut told = Map::new();
        told.insert("ok".into(), (error.is_none() && why.is_none()).into());
        told.insert("run".into(), plan.id().into());
        // Then the file of `store` is free for the next run.
        drop(plan);
        told.insert("rows".into(), rows.into());
        told.insert("absorbed".into(), absorbed.into());
        let seconds = since.elapsed().as_millis() as f64 / 1000.0;
        told.insert("seconds".into(), seconds.into());
        told.insert("stages".into(), stages.into());
        if let Some(most) = most {
            told.insert("tried".into(), most.get().into());
        }
        if !warnings.is_empty() {
            told.insert("warnings".into(), warnings.into());
        }
        if let Some(error) = error {
            told.insert("error".into(), error.to_json());
        }
        if let Some(why) = why {
            told.insert("interrupted".into(), true.into());
            told.insert("closed".into(), why.into());
        }
        if let Err(e) = trace.end(&told, KEEP) {
            told.insert("noTrace".into(), e.to_string().into());
        }
        state.run_ended(told.into());
        let store = state.now().store();
        state.tell(None, notification("store", &store));
        next
    }

    fn plan_flow<'c>(
        &self,
        checked: &'c Checked,
        most: Option<NonZeroU32>,
    ) -> Result<FlowPlan<'c>, Vec<Value>> {
        let state = self.state;
        let inputs = state.values_for(&checked.flow.inputs);
        let inputs = inputs
            .map_err(|message| vec![json!({ "code": "invalid_arguments", "message": message })])?;
        let session = SessionOptions {
            // Its bots come and go, so there is no window to look at.
            headed: false,
            ..self.options.clone()
        };
        let (login, store) = {
            let now = state.now();
            let is_needed = rado_run::needs_store(&checked.flow);
            (
                now.kept.session.clone(),
                is_needed.then(|| now.store_file()),
            )
        };
        let options = Options {
            files: Some(self.folder.join(FILES)),
            session: login,
            ..Default::default()
        };
        let store = store.as_deref();
        let plan = match most {
            Some(most) => FlowPlan::trial(checked, &inputs, session, options, store, most),
            None => FlowPlan::new(checked, &inputs, session, options, store),
        };
        plan.map_err(|errors| errors.iter().map(in_editor).collect())
    }

    fn window(&self, session: &Session) -> Window {
        Window::Open {
            ignored: session.ignored_settings.clone(),
            is_own: self.options.headed && self.options.connect.is_none(),
        }
    }

    /// Goes on in another browser, that has a window or has none.
    async fn move_site(&mut self, bot: &Bot, to_window: bool) {
        if self.options.connect.is_some() || self.options.headed == to_window {
            return;
        }
        if let Some(session) = &self.session {
            // A dialog would hold up its page.
            self.state.site.questions.give_up();
            let shown = self.state.site.chosen();
            let page = shown.unwrap_or_else(|_| session.page().clone());
            let kept = tokio::time::timeout(LONG, session.keep(&page)).await;
            self.kept = kept.ok().and_then(Result::ok);
        }
        let kept = self.kept.clone();
        self.close().await;
        self.show_in(to_window);
        let Err(errors) = self.open(bot).await else {
            return;
        };
        if self.is_over || !to_window {
            return;
        }
        // There may be no display.
        self.show_in(false);
        self.kept = kept;
        if self.open(bot).await.is_ok() {
            let why = errors.first().and_then(|error| error["message"].as_str());
            let message = format!("no window can be opened: {}", why.unwrap_or_default());
            let message = notification("complaint", &message.into());
            self.state.tell(None, message);
        }
    }

    fn show_in(&mut self, window: bool) {
        self.options.headed = window;
        self.state.site.set_live(!window);
        let site = notification("site", &self.state.site.to_json());
        self.state.tell(None, site);
    }

    /// Opens the window.
    async fn open(&mut self, bot: &Bot) -> Result<(), Vec<Value>> {
        self.state.set_window(Window::Opening);
        let opened = async {
            let plan = self.plan(bot)?;
            let session = Session::open(&plan, &self.options).await;
            session.map_err(|e| vec![e.to_json()])
        };
        let opened = tokio::select! {
            () = self.ending.notified() => {
                self.is_over = true;
                return Err(Vec::new());
            }
            opened = opened => opened,
        };
        match opened {
            Ok(session) => {
                if self.state.site.is_live() {
                    self.live = Some(Live::new(self.state, &session).await);
                }
                if let Some(kept) = self.kept.take() {
                    // The site may be slow, or gone. The rest is there all the same.
                    let _ = tokio::time::timeout(LONG, session.go_on(&kept)).await;
                }
                self.state.set_window(self.window(&session));
                self.session = Some(session);
                Ok(())
            }
            Err(errors) => {
                self.state.set_window(Window::Failed(errors.clone()));
                Err(errors)
            }
        }
    }

    /// Runs the bot from the start. Returns what was wanted meanwhile, which ended the run.
    async fn run(
        &mut self,
        bot: &Arc<Bot>,
        source: &str,
        start: &Start,
        capture: Capture,
        wanted: &mut UnboundedReceiver<Wanted>,
    ) -> Option<Wanted> {
        let state: &State = self.state;
        state.run_starts();
        let plan = match self.plan(bot) {
            Ok(plan) => plan,
            Err(errors) => {
                state.run_failed(errors);
                return None;
            }
        };
        if let Some(session) = &mut self.session {
            match session.start_again(&plan).await {
                Ok(()) => {
                    let window = self.window(self.session.as_ref()?);
                    state.set_window(window);
                }
                // It was closed a moment ago.
                Err(_) => self.close().await,
            }
        }
        if self.session.is_none()
            && let Err(errors) = self.open(bot).await
        {
            state.run_failed(errors);
            return None;
        }
        let session = self.session.as_ref()?;
        let trace = Trace::create(self.folder, &plan, source, Some(&state.file()));
        let trace = match trace {
            Ok(trace) => trace,
            Err(e) => {
                let message = format!("cannot keep the run: {e}");
                state.run_failed(vec![json!({ "message": message })]);
                return None;
            }
        };

        let (control, debugger) = Debugger::with_file(bot, &state.file(), source);
        state.run_started(&plan, bot.clone(), &control);
        let options = Options {
            capture,
            files: Some(self.folder.join(FILES)),
            session: state.now().kept.session.clone(),
            debugger: Some(debugger),
            ..Default::default()
        };
        let since = Instant::now();
        let mut saved = 0;
        let mut warnings = Vec::new();
        let mut on_event = |event: Event<'_>| {
            trace.event(&event);
            match event {
                Event::Saved { .. } => saved += 1,
                Event::Warning(message) => warnings.push(Value::from(message)),
                _ => {}
            }
            state.hear(&event, start);
            Next::Continue(())
        };
        let mut next = None;
        let summary = {
            let run = plan.run(session.page(), &options, &mut on_event);
            tokio::pin!(run);
            let mut is_closed = false;
            loop {
                tokio::select! {
                    biased;
                    summary = &mut run => break summary,
                    () = self.ending.notified() => {
                        self.is_over = true;
                        state.cut("the editor ended");
                    }
                    () = session.closed(), if !is_closed => {
                        is_closed = true;
                        state.cut("Chrome was closed");
                    }
                    want = wanted.recv() => match want {
                        Some(want @ Wanted::Run(..)) => {
                            next = Some(want);
                            state.cut("started again");
                        }
                        Some(want @ Wanted::Move { .. }) => {
                            next = Some(want);
                            state.cut("the site was moved");
                        }
                        Some(want @ (Wanted::Open(_) | Wanted::Back)) => {
                            next = Some(want);
                            state.cut("another file was opened");
                        }
                        // It is open.
                        _ => continue,
                    },
                }
                control.stop();
            }
        };
        let mut told = Map::new();
        told.insert("ok".into(), summary.error.is_none().into());
        told.insert("run".into(), summary.id.into());
        told.insert("rows".into(), summary.rows.into());
        told.insert("absorbed".into(), summary.absorbed.into());
        let seconds = since.elapsed().as_millis() as f64 / 1000.0;
        told.insert("seconds".into(), seconds.into());
        if saved > 0 {
            let folder = Path::new(FILES).join(plan.id());
            let files = json!({ "saved": saved, "folder": folder.to_string_lossy() });
            told.insert("files".into(), files);
        }
        if !warnings.is_empty() {
            told.insert("warnings".into(), warnings.into());
        }
        if let Some(message) = summary.message {
            told.insert("message".into(), message.into());
        }
        if let Some(error) = summary.error {
            told.insert("error".into(), error.to_json());
        }
        if let Some(why) = state.why_cut() {
            told.insert("ok".into(), false.into());
            told.insert("interrupted".into(), true.into());
            told.insert("closed".into(), why.into());
        }
        if let Err(e) = trace.end(&told, KEEP) {
            told.insert("noTrace".into(), e.to_string().into());
        }
        state.run_ended(told.into());
        next
    }
}
