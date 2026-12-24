//! What all tabs of the editor show.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rado_bot::{Bot, Problem};
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast, watch};

/// How many messages a slow tab may be behind before it gets everything anew.
const BEHIND: usize = 256;

#[derive(Debug)]
pub struct State {
    file: PathBuf,
    now: Mutex<Now>,
    told: broadcast::Sender<Told>,
    tabs: watch::Sender<usize>,
    /// How many tabs there were so far.
    counted: AtomicUsize,
    is_over: watch::Sender<bool>,
    /// Asks for the window to be opened.
    pub open: Notify,
}

/// A message for all tabs but one, which knows already.
#[derive(Debug, Clone)]
pub struct Told {
    pub but: Option<usize>,
    pub message: Arc<str>,
}

#[derive(Debug)]
struct Now {
    bot: Option<Arc<Bot>>,
    /// What is in the file.
    source: String,
    /// Counts the changes.
    version: u64,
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
pub struct Tab<'s> {
    state: &'s State,
    pub id: usize,
}

impl Drop for Tab<'_> {
    fn drop(&mut self) {
        self.state.tabs.send_modify(|tabs| *tabs -= 1);
    }
}

impl State {
    pub fn new(file: PathBuf, bot: Option<(Bot, String)>) -> Self {
        let (bot, source) = bot.unzip();
        let state = Self {
            file,
            now: Mutex::new(Now {
                bot: bot.map(Arc::new),
                source: source.unwrap_or_default(),
                version: 0,
                window: Window::Closed,
            }),
            told: broadcast::Sender::new(BEHIND),
            tabs: watch::Sender::new(0),
            counted: AtomicUsize::new(0),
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
            "version": now.version,
            "format": crate::format::describe(),
            "window": now.window.to_json(),
        });
        notification("state", &state)
    }

    pub fn set_window(&self, window: Window) {
        let message = notification("window", &window.to_json());
        self.now().window = window;
        self.tell(None, message);
    }

    fn tell(&self, but: Option<usize>, message: String) {
        let message = message.into();
        // Without tabs there is nobody to tell.
        let _ = self.told.send(Told { but, message });
    }

    /// The messages from now on.
    pub fn listen(&self) -> broadcast::Receiver<Told> {
        self.told.subscribe()
    }

    /// Counts a tab until the result is dropped.
    pub fn tab(&self) -> Tab<'_> {
        self.tabs.send_modify(|tabs| *tabs += 1);
        let id = self.counted.fetch_add(1, Ordering::Relaxed);
        Tab { state: self, id }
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
        let text = bot.to_text();
        file.and_then(|mut file| file.write_all(text.as_bytes()))
            .map_err(|e| format!("cannot write {}: {e}", self.file.display()))?;
        now.bot = Some(Arc::new(bot));
        now.source = text;
        now.version += 1;
        drop(now);
        self.tell(None, self.message());
        self.open.notify_one();
        Ok(())
    }

    /// Writes a changed bot to its file, if it is valid. Returns what is wrong with it otherwise.
    /// `version` is the one that was changed.
    pub fn change(&self, tab: &Tab<'_>, bot: &Value, version: u64) -> Result<Value, String> {
        let mut now = self.now();
        if version != now.version {
            return Err("the bot was changed elsewhere".into());
        }
        let bot = match Bot::parse(&bot.to_string()) {
            Ok(bot) => bot,
            Err(problems) => {
                let problems: Vec<_> = problems.iter().map(problem).collect();
                return Ok(json!({ "version": now.version, "problems": problems }));
            }
        };
        let shown = self.file.display();
        let text = bot.to_text();
        if text != now.source {
            let there = std::fs::read_to_string(&self.file)
                .map_err(|e| format!("cannot read {shown}: {e}"))?;
            if there != now.source {
                return Err(format!(
                    "{shown} has changed since it was read; nothing was written"
                ));
            }
            // A file that only had another form is left as it is.
            if now.bot.as_deref() != Some(&bot) {
                std::fs::write(&self.file, &text)
                    .map_err(|e| format!("cannot write {shown}: {e}"))?;
                now.source = text;
                now.version += 1;
                let news = json!({ "bot": bot.to_json(), "version": now.version });
                now.bot = Some(Arc::new(bot));
                self.tell(Some(tab.id), notification("bot", &news));
            }
        }
        Ok(json!({ "version": now.version, "problems": [] }))
    }
}

/// What is wrong and where, without the position, since the page has no lines.
fn problem(problem: &Problem) -> Value {
    json!({ "path": problem.path, "message": problem.message, "suggestion": problem.suggestion })
}

fn notification(method: &str, params: &Value) -> String {
    json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string()
}
