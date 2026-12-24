//! The editor of rado (section 8 of the spec): a local web page for a bot, and the Chrome window
//! for the site that it scrapes.

mod format;
mod server;
mod state;
mod window;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rado_bot::Bot;
use rado_run::SessionOptions;
use tokio::net::TcpListener;

use crate::server::Access;
use crate::state::State;

/// An editor for one bot, listening on this computer only (SAF-4).
#[derive(Debug)]
pub struct Editor {
    listener: TcpListener,
    access: Access,
    state: Arc<State>,
}

impl Editor {
    /// Starts to listen. `bot` is what is in `file`, read and as text. Without it, the editor asks
    /// for what it needs to write one, and `file` must not exist.
    pub async fn new(file: PathBuf, bot: Option<(Bot, String)>) -> Result<Self, String> {
        let error = |e: std::io::Error| format!("cannot listen on this computer: {e}");
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(error)?;
        let port = listener.local_addr().map_err(error)?.port();
        Ok(Self {
            listener,
            access: Access::new(port)?,
            state: Arc::new(State::new(file, bot)),
        })
    }

    /// The address to open in a browser. Whoever has it can use the editor.
    pub fn address(&self) -> String {
        self.access.address()
    }

    /// Serves the editor, with the site in a browser of its own, until `stop` is ready or no tab
    /// had the editor open for `idle` after one did.
    pub async fn serve(
        self,
        browser: &SessionOptions,
        idle: Duration,
        stop: impl Future<Output = ()>,
    ) -> Result<(), String> {
        let served = async {
            let router = server::router(self.access, self.state.clone());
            let served = axum::serve(self.listener, router).await;
            served.map_err(|e| format!("the editor cannot be served: {e}"))
        };
        let over = async {
            let over = tokio::select! {
                () = stop => Ok(()),
                () = self.state.unused_for(idle) => Ok(()),
                served = served => served,
                () = self.state.watch() => Ok(()),
            };
            self.state.end();
            over
        };
        window::run(&self.state, browser, over).await
    }
}
