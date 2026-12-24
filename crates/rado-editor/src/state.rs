//! What all tabs of the editor show.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rado_bot::Bot;
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast, watch};

/// How many messages a slow tab may be behind before it gets everything anew.
const BEHIND: usize = 256;

#[derive(Debug)]
pub struct State {
    file: PathBuf,
    now: Mutex<Now>,
    told: broadcast::Sender<Arc<str>>,
    tabs: watch::Sender<usize>,
    is_over: watch::Sender<bool>,
    /// Asks for the window to be opened.
    pub open: Notify,
}

#[derive(Debug)]
struct Now {
    bot: Option<Arc<Bot>>,
    window: Window,
}

/// The state of the Chrome window for the site.
#[derive(Debug, Clone)]
pub enum Window {
    /// There is no bot yet, or the window was closed.
    Closed,
    Opening,
    Open {
        /// The settings of the bot that do not apply in it.
        ignored: Vec<&'static str>,
    },
    /// It did not open.
    Failed(Vec<Value>),
}

impl Window {
    fn to_json(&self) -> Value {
        match self {
            Self::Closed => json!({ "state": "closed" }),
            Self::Opening => json!({ "state": "opening" }),
            Self::Open { ignored } => json!({ "state": "open", "ignoredSettings": ignored }),
            Self::Failed(errors) => json!({ "state": "failed", "errors": errors }),
        }
    }
}

/// A tab that has the editor open.
pub struct Tab<'s>(&'s State);

impl Drop for Tab<'_> {
    fn drop(&mut self) {
        self.0.tabs.send_modify(|tabs| *tabs -= 1);
    }
}

impl State {
    pub fn new(file: PathBuf, bot: Option<Bot>) -> Self {
        let state = Self {
            file,
            now: Mutex::new(Now {
                bot: bot.map(Arc::new),
                window: Window::Closed,
            }),
            told: broadcast::Sender::new(BEHIND),
            tabs: watch::Sender::new(0),
            is_over: watch::Sender::new(false),
            open: Notify::new(),
        };
        if state.bot().is_some() {
            state.open.notify_one();
        }
        state
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap()
    }

    pub fn bot(&self) -> Option<Arc<Bot>> {
        self.now().bot.clone()
    }

    /// Everything a tab shows, as a message.
    pub fn message(&self) -> String {
        let now = self.now();
        let state = json!({
            "file": self.file.display().to_string(),
            "bot": now.bot.as_ref().map(|bot| bot.to_json()),
            "window": now.window.to_json(),
        });
        notification("state", &state)
    }

    pub fn set_window(&self, window: Window) {
        let message = notification("window", &window.to_json());
        self.now().window = window;
        self.tell(message);
    }

    fn tell(&self, message: String) {
        // Without tabs there is nobody to tell.
        let _ = self.told.send(message.into());
    }

    /// The messages from now on.
    pub fn listen(&self) -> broadcast::Receiver<Arc<str>> {
        self.told.subscribe()
    }

    /// Counts a tab until the result is dropped.
    pub fn tab(&self) -> Tab<'_> {
        self.tabs.send_modify(|tabs| *tabs += 1);
        Tab(self)
    }

    /// Returns once there was a tab, and then none for `idle`.
    pub async fn unused_for(&self, idle: Duration) {
        let mut tabs = self.tabs.subscribe();
        // The sender is in `self`, so these only fail when nobody waits any more.
        let _ = tabs.wait_for(|tabs| *tabs > 0).await;
        loop {
            let _ = tabs.wait_for(|tabs| *tabs == 0).await;
            let back = tabs.wait_for(|tabs| *tabs > 0);
            if tokio::time::timeout(idle, back).await.is_err() {
                return;
            }
        }
    }

    /// Lets go of all tabs.
    pub fn end(&self) {
        self.is_over.send_replace(true);
    }

    /// Returns once the editor ends.
    pub async fn ended(&self) {
        let _ = self.is_over.subscribe().wait_for(|is_over| *is_over).await;
    }

    /// Writes a new bot that opens `url`.
    pub fn create(&self, name: &str, url: &str) -> Result<(), String> {
        let mut now = self.now();
        if now.bot.is_some() {
            return Err("there is a bot already".into());
        }
        let (name, url) = (name.trim(), url.trim());
        if name.is_empty() || url.is_empty() {
            return Err("a bot needs a name and the address of a page".into());
        }
        let url = match url.contains("://") {
            true => url.to_owned(),
            false => format!("https://{url}"),
        };
        url::Url::parse(&url).map_err(|_| format!("{url:?} is not the address of a page"))?;
        let bot = json!({
            "rado": rado_bot::FORMAT_VERSION,
            "name": name,
            "steps": [{ "id": "open", "do": "goto", "url": url }],
        });
        let bot = Bot::parse(&bot.to_string()).map_err(|problems| {
            let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
            problems.join("; ")
        })?;
        // Somebody else may have made one meanwhile.
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.file);
        file.and_then(|mut file| file.write_all(bot.to_text().as_bytes()))
            .map_err(|e| format!("cannot write {}: {e}", self.file.display()))?;
        now.bot = Some(Arc::new(bot));
        drop(now);
        self.tell(self.message());
        self.open.notify_one();
        Ok(())
    }
}

fn notification(method: &str, params: &Value) -> String {
    json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string()
}
