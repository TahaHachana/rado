//! What all tabs of the editor show.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rado_bot::{Bot, Problem};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{broadcast, watch};

use crate::live::Site;
use crate::run::{Kept, Run, Wanted};

/// How many messages a slow tab may be behind before it gets everything anew.
const BEHIND: usize = 256;
/// How often to look whether the file was changed.
const WATCH: Duration = Duration::from_millis(300);

/// How often to try to save when somebody else writes the file each time.
const TRIES: usize = 20;

#[derive(Debug)]
pub struct State {
    file: PathBuf,
    now: Mutex<Now>,
    told: broadcast::Sender<Told>,
    tabs: watch::Sender<usize>,
    /// How many tabs there were so far.
    counted: AtomicUsize,
    is_over: watch::Sender<bool>,
    wanted: UnboundedSender<Wanted>,
    pub site: Arc<Site>,
}

/// A message for all tabs but one, which knows already.
#[derive(Debug, Clone)]
pub struct Told {
    pub but: Option<usize>,
    pub message: Arc<str>,
}

#[derive(Debug)]
pub(crate) struct Now {
    pub bot: Option<Arc<Bot>>,
    /// What is in the file.
    source: String,
    /// Counts the changes.
    version: u64,
    /// What is wrong with the file, if somebody left no bot in it.
    outside: Option<String>,
    window: Window,
    pub run: Run,
    pub kept: Kept,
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
        /// Whether it is one that the site can be moved out of.
        is_own: bool,
    },
    /// It did not open.
    Failed(Vec<Value>),
}

impl Window {
    fn to_json(&self) -> Value {
        match self {
            Self::Closed => json!({ "state": "closed" }),
            Self::Opening => json!({ "state": "opening" }),
            Self::Open { ignored, is_own } => {
                json!({ "state": "open", "ignoredSettings": ignored, "isOwn": is_own })
            }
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
    pub fn new(file: PathBuf, bot: Option<(Bot, String)>) -> (Self, UnboundedReceiver<Wanted>) {
        let (wanted, receiver) = unbounded_channel();
        let (bot, source) = bot.unzip();
        let state = Self {
            file,
            now: Mutex::new(Now {
                bot: bot.map(Arc::new),
                source: source.unwrap_or_default(),
                version: 0,
                outside: None,
                window: Window::Closed,
                run: Run::default(),
                kept: Kept::default(),
            }),
            told: broadcast::Sender::new(BEHIND),
            tabs: watch::Sender::new(0),
            counted: AtomicUsize::new(0),
            is_over: watch::Sender::new(false),
            wanted,
            site: Arc::default(),
        };
        if state.bot().is_some() {
            state.want(Wanted::Window);
        }
        (state, receiver)
    }

    pub(crate) fn want(&self, wanted: Wanted) {
        // Nobody listens any more when the editor ends.
        let _ = self.wanted.send(wanted);
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The bot and the text of its file.
    pub fn bot_and_source(&self) -> Option<(Arc<Bot>, String)> {
        let now = self.now();
        Some((now.bot.clone()?, now.source.clone()))
    }

    pub(crate) fn now(&self) -> MutexGuard<'_, Now> {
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
            "warnings": now.warnings(),
            "version": now.version,
            "outside": now.outside,
            "format": crate::format::describe(),
            "window": now.window.to_json(),
            "site": self.site.to_json(),
            "run": now.run.to_json(),
            "rows": now.run.all_rows(),
            "files": now.run.all_files(),
            "session": now.bot.as_ref().map_or_else(|| json!({}), |bot| now.kept.session(bot)),
            "did": now.run.did.to_json(),
            "breakpoints": now.kept.breakpoints(),
            "values": now.bot.as_ref().map(|bot| now.kept.values(bot)),
        });
        notification("state", &state)
    }

    pub fn set_window(&self, window: Window) {
        let message = notification("window", &window.to_json());
        self.now().window = window;
        self.tell(None, message);
    }

    pub(crate) fn tell(&self, but: Option<usize>, message: String) {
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

    pub fn has_tabs(&self) -> bool {
        *self.tabs.borrow() > 0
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
        self.want(Wanted::Window);
        Ok(())
    }

    /// Writes a changed bot to its file, if it is valid. Returns what is wrong with it otherwise.
    /// `version` is the one that was changed. With `replaces`, it is written also when the file is
    /// no bot any more.
    pub fn change(
        &self,
        tab: &Tab<'_>,
        bot: &Value,
        version: u64,
        replaces: bool,
    ) -> Result<Value, Failure> {
        let mut now = self.now();
        let mut tries = 1;
        loop {
            // What the file has now is replaced, and nothing that is written to it meanwhile.
            let there = std::fs::read_to_string(&self.file);
            let wrong = self.look(&mut now);
            if version != now.version {
                return Err(Failure::Outdated);
            }
            let bot = match Bot::parse(&bot.to_string()) {
                Ok(bot) => bot,
                Err(problems) => {
                    let problems: Vec<_> = problems.iter().map(problem).collect();
                    return Ok(json!({ "version": now.version, "problems": problems }));
                }
            };
            if let (Some(wrong), false) = (&wrong, replaces) {
                now.outside = Some(wrong.clone());
                self.tell(None, notification("outside", &json!(wrong)));
                return Err(Failure::Other(wrong.clone()));
            }
            // A file that only has another form is left as it is.
            if wrong.is_none() && now.bot.as_deref() == Some(&bot) {
                break;
            }
            let text = bot.to_text();
            let written = match there {
                Ok(there) => rado_run::replace_same(&self.file, &there, &text),
                // It is gone, which the person knows then.
                Err(e) if e.kind() == ErrorKind::NotFound => create(&self.file, &text),
                Err(e) => Err(e),
            };
            let written = match written {
                // It went away just now.
                Err(e) if e.kind() == ErrorKind::NotFound && tries < TRIES => false,
                written => written.map_err(|e| {
                    Failure::Other(format!("cannot write {}: {e}", self.file.display()))
                })?,
            };
            if !written && tries == TRIES {
                let message = format!("{} changes all the time", self.file.display());
                return Err(Failure::Other(message));
            }
            tries += 1;
            if !written {
                // Somebody was quicker. This looks at what they wrote.
                continue;
            }
            now.source = text;
            now.version += 1;
            now.bot = Some(Arc::new(bot));
            self.tell(Some(tab.id), now.news());
            self.renewed(&mut now);
            if now.outside.take().is_some() {
                self.tell(None, notification("outside", &Value::Null));
            }
            break;
        }
        let bot = now.bot.as_ref().map(|bot| bot.to_json());
        let warnings = now.warnings();
        Ok(json!({ "version": now.version, "problems": [], "warnings": warnings, "bot": bot }))
    }

    /// Tells all tabs when the file was changed elsewhere, for ever.
    pub async fn watch(&self) {
        // Somebody may still be writing it, so what is wrong with it counts the second time.
        let mut before = None;
        loop {
            tokio::time::sleep(WATCH).await;
            let mut now = self.now();
            if now.bot.is_none() {
                continue;
            }
            let wrong = self.look(&mut now);
            if wrong.is_some() && wrong == before && now.outside != wrong {
                self.tell(None, notification("outside", &json!(wrong)));
                now.outside.clone_from(&wrong);
            }
            before = wrong;
        }
    }

    /// Takes over what is in the file, if somebody changed it. Returns what is wrong if that is no
    /// bot.
    fn look(&self, now: &mut Now) -> Option<String> {
        let shown = self.file.display();
        let there = match std::fs::read_to_string(&self.file) {
            Ok(there) => there,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Some(format!("{shown} is gone"));
            }
            Err(e) => return Some(format!("cannot read {shown}: {e}")),
        };
        if there != now.source {
            let bot = match Bot::parse(&there) {
                Ok(bot) => bot,
                Err(problems) => {
                    let first = problems.first().map(ToString::to_string);
                    return Some(format!(
                        "{shown} was changed elsewhere, and is no valid bot now: {}",
                        first.unwrap_or_default()
                    ));
                }
            };
            now.source = there;
            if now.bot.as_deref() != Some(&bot) {
                now.version += 1;
                now.bot = Some(Arc::new(bot));
                self.tell(None, now.news());
                self.renewed(now);
            }
        }
        if now.outside.take().is_some() {
            self.tell(None, notification("outside", &Value::Null));
        }
        None
    }
}

impl Now {
    /// What the bot does for nothing.
    fn warnings(&self) -> Vec<Value> {
        let warnings = self.bot.as_ref().map(|bot| bot.warnings(&self.source));
        warnings.iter().flatten().map(problem).collect()
    }

    /// Tells tabs of another bot.
    fn news(&self) -> String {
        let bot = self.bot.as_ref().map(|bot| bot.to_json());
        notification(
            "bot",
            &json!({ "bot": bot, "version": self.version, "warnings": self.warnings() }),
        )
    }
}

/// Why something was not done.
#[derive(Debug)]
pub enum Failure {
    /// The bot was changed elsewhere, which the tab is told apart from this.
    Outdated,
    Other(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

/// Writes a file unless there is one. Returns whether there was none.
fn create(file: &Path, text: &str) -> std::io::Result<bool> {
    match File::create_new(file) {
        Ok(mut file) => file.write_all(text.as_bytes()).map(|()| true),
        // A link to a file that is gone stays one.
        Err(e) if e.kind() == ErrorKind::AlreadyExists && !file.exists() => {
            std::fs::write(file, text).map(|()| true)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// What is wrong and where, without the position, since the page has no lines.
fn problem(problem: &Problem) -> Value {
    json!({ "path": problem.path, "message": problem.message, "suggestion": problem.suggestion })
}

pub(crate) fn notification(method: &str, params: &Value) -> String {
    json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string()
}

// Elsewhere two files cannot change places.
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;

    /// Another program writes the file at any moment of a save. Its change is there afterwards.
    #[test]
    fn edt_2_a_change_made_while_the_editor_saves_is_not_lost() {
        let file = std::env::temp_dir().join(format!("rado-meanwhile-{}.json", std::process::id()));
        let bot = |name: &str, at: &str| {
            let steps = json!([{ "id": "a", "do": "click", "at": at }]);
            json!({ "rado": 1, "name": name, "steps": steps })
        };
        let text = |bot: &Value| Bot::parse(&bot.to_string()).unwrap().to_text();
        let first = text(&bot("first", "a"));
        let (mut lost, mut met) = (0, 0);
        for round in 0..100_u32 {
            std::fs::write(&file, &first).unwrap();
            let read = (Bot::parse(&first).unwrap(), first.clone());
            let (state, _wanted) = State::new(file.clone(), Some(read));
            let tab = state.tab();
            let theirs = text(&bot("theirs", "a"));
            let start = std::sync::Barrier::new(2);
            let changed = std::thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    // At another moment each time.
                    let since = std::time::Instant::now();
                    while since.elapsed() < Duration::from_micros(round.into()) {}
                    std::fs::write(&file, &theirs).unwrap();
                });
                start.wait();
                state.change(&tab, &bot("first", "mine"), 0, false)
            });
            met += u32::from(changed.is_err());
            lost += u32::from(std::fs::read_to_string(&file).unwrap() != theirs);
        }
        let _ = std::fs::remove_file(&file);
        assert_eq!(lost, 0, "changes lost, and {met} met");
    }
}
