//! The Chrome window for the site.

use std::sync::Arc;

use rado_bot::Bot;
use rado_run::{Error, Plan, Session, SessionOptions};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::state::{State, Window};

/// Opens the window whenever that is asked for, until `over` is ready. Then closes it, and returns
/// what `over` did.
pub async fn run<T>(state: &State, options: &SessionOptions, over: impl Future<Output = T>) -> T {
    // Told rather than dropped, so that the browser is closed properly.
    let ending = Arc::new(Notify::new());
    let windows = async {
        loop {
            tokio::select! {
                () = ending.notified() => return,
                () = state.open.notified() => {}
            }
            let Some(bot) = state.bot() else { continue };
            state.set_window(Window::Opening);
            let opened = tokio::select! {
                () = ending.notified() => return,
                opened = open(&bot, options) => opened,
            };
            let session = match opened {
                Ok(session) => session,
                Err(errors) => {
                    state.set_window(Window::Failed(errors));
                    continue;
                }
            };
            state.set_window(Window::Open {
                ignored: session.ignored_settings.clone(),
            });
            let is_over = tokio::select! {
                () = ending.notified() => true,
                () = session.closed() => false,
            };
            session.close().await;
            if is_over {
                return;
            }
            state.set_window(Window::Closed);
        }
    };
    let over = async {
        let result = over.await;
        ending.notify_one();
        result
    };
    tokio::join!(over, windows).0
}

async fn open(bot: &Bot, options: &SessionOptions) -> Result<Session, Vec<Value>> {
    let secrets = rado_run::read_secrets(bot, |_| false, |name| std::env::var(name).ok());
    let secrets = secrets
        .map_err(|message| vec![json!({ "code": "invalid_arguments", "message": message })])?;
    let plan = Plan::new(bot, &secrets)
        .map_err(|errors| errors.iter().map(Error::to_json).collect::<Vec<_>>())?;
    let session = Session::open(&plan, options).await;
    session.map_err(|e| vec![e.to_json()])
}
