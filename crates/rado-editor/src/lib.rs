//! The editor of rado (section 8 of the spec): a local web page for a bot, and the Chrome window
//! for the site that it scrapes.

mod ask;
mod bots;
mod did;
mod format;
mod live;
mod past;
mod run;
mod server;
mod state;
mod window;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rado_bot::Document;
use rado_run::SessionOptions;
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::run::Wanted;
use crate::server::Access;
use crate::state::State;

/// An editor for one bot or flow, listening on this computer only (SAF-4).
#[derive(Debug)]
pub struct Editor {
    listener: TcpListener,
    access: Access,
    state: Arc<State>,
    wanted: UnboundedReceiver<Wanted>,
}

impl Editor {
    /// Starts to listen. `document` is what is in `file`, read and as text. Without it, the
    /// editor asks for what it needs to write one, and `file` must not exist.
    pub async fn new(file: PathBuf, document: Option<(Document, String)>) -> Result<Self, String> {
        let error = |e: std::io::Error| format!("cannot listen on this computer: {e}");
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(error)?;
        let (state, wanted) = State::new(file, document);
        let port = listener.local_addr().map_err(error)?.port();
        Ok(Self {
            listener,
            access: Access::new(port)?,
            state: Arc::new(state),
            wanted,
        })
    }

    /// The address to open in a browser. Whoever has it can use the editor.
    pub fn address(&self) -> String {
        self.access.address()
    }

    /// Serves the editor, with the site in a browser of its own, until `stop` is ready or no tab
    /// had the editor open for `idle` after one did. The site shows in the editor's page, unless the
    /// browser has a window (EDT-11). Runs are kept in `folder` (TRC-1).
    pub async fn serve(
        mut self,
        folder: &Path,
        browser: &SessionOptions,
        idle: Duration,
        stop: impl Future<Output = ()>,
    ) -> Result<(), String> {
        // Another window is there already if the browser has one.
        let has_window = browser.headed || browser.connect.is_some();
        self.state.site.set_live(!has_window);
        let has_logins = browser.connect.is_some() || browser.profile.is_some();
        self.state.now().kept.has_logins = has_logins;
        let served = async {
            let router = server::router(self.access, self.state.clone(), folder, browser);
            let served = axum::serve(self.listener, router).await;
            served.map_err(|e| format!("the editor cannot be served: {e}"))
        };
        let over = async {
            let over = tokio::select! {
                () = stop => Ok(()),
                () = self.state.unused_for(idle) => Ok(()),
                served = served => served,
                () = self.state.watch() => Ok(()),
                () = self.state.show_rows() => Ok(()),
            };
            self.state.end();
            over
        };
        window::serve(&self.state, &mut self.wanted, browser, folder, over).await
    }
}
