//! The Chrome window for the site, and the runs in it.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use rado_bot::Bot;
use rado_run::{
    Capture, Debugger, Error, Event, Next, Options, Plan, Session, SessionOptions, Trace,
};
use serde_json::{Map, Value, json};
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::live::Live;
use crate::run::{Start, Wanted};
use crate::state::{State, Window};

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
        options,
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

struct Windows<'s> {
    state: &'s Arc<State>,
    options: &'s SessionOptions,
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
        let values = self.state.values_for(bot);
        let values = values
            .map_err(|message| vec![json!({ "code": "invalid_arguments", "message": message })])?;
        let plan = Plan::new(bot, &values)
            .map_err(|errors| errors.iter().map(Error::to_json).collect::<Vec<_>>())?;
        self.state.site.keep_secret(plan.secrets());
        Ok(plan)
    }

    /// Opens the window.
    async fn open(&mut self, bot: &Bot) -> Result<(), Vec<Value>> {
        self.state.set_window(Window::Opening);
        let opened = async {
            let plan = self.plan(bot)?;
            let session = Session::open(&plan, self.options).await;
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
                self.state.set_window(Window::Open {
                    ignored: session.ignored_settings.clone(),
                });
                if self.state.site.is_live() {
                    self.live = Some(Live::new(self.state, &session));
                }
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
                Ok(()) => state.set_window(Window::Open {
                    ignored: session.ignored_settings.clone(),
                }),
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
        let trace = Trace::create(self.folder, &plan, source, Some(state.file()));
        let trace = match trace {
            Ok(trace) => trace,
            Err(e) => {
                let message = format!("cannot keep the run: {e}");
                state.run_failed(vec![json!({ "message": message })]);
                return None;
            }
        };

        let (control, debugger) = Debugger::with_file(bot, state.file(), source);
        state.run_started(&plan, bot.clone(), &control);
        let options = Options {
            capture,
            debugger: Some(debugger),
            ..Default::default()
        };
        let since = Instant::now();
        let mut on_event = |event: Event<'_>| {
            trace.event(&event);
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
