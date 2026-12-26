//! What all tabs of the editor show.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rado_bot::{Bot, Checked, Document, Flow, Problem};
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
    open: Option<Open>,
    /// What is in the file. Nothing if a flow was started that is not written yet.
    source: String,
    /// The bots that a flow named last, valid or not, as they were read.
    bots: Vec<(String, Result<String, String>)>,
    /// Counts the changes.
    version: u64,
    /// What is wrong with the file, if somebody left no bot in it.
    outside: Option<String>,
    window: Window,
    pub run: Run,
    pub kept: Kept,
}

/// What is edited.
#[derive(Debug, Clone)]
enum Open {
    Bot(Arc<Bot>),
    Flow(Arc<Checked>),
}

impl From<Document> for Open {
    fn from(document: Document) -> Self {
        match document {
            Document::Bot(bot) => Self::Bot(Arc::new(bot)),
            Document::Flow(flow) => Self::Flow(Arc::new(flow)),
        }
    }
}

impl Open {
    /// Reads another version of the same kind. The bots of a flow are read again, into `bots`.
    fn read(
        &self,
        source: &str,
        file: &Path,
        bots: &mut Vec<(String, Result<String, String>)>,
    ) -> Result<Self, Vec<Problem>> {
        if let Self::Bot(_) = self {
            return Bot::parse(source).map(|bot| Self::Bot(Arc::new(bot)));
        }
        bots.clear();
        let mut load = rado_run::bots_in(file.parent().unwrap_or(Path::new("")));
        let checked = Flow::parse(source, &mut |path| {
            let bot = load(path);
            bots.push((path.to_owned(), bot.clone()));
            bot
        });
        checked.map(|flow| Self::Flow(Arc::new(flow)))
    }

    /// Whether both would be the same file.
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bot(a), Self::Bot(b)) => a == b,
            (Self::Flow(a), Self::Flow(b)) => a.flow == b.flow,
            _ => false,
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Bot(bot) => bot.to_json(),
            Self::Flow(checked) => checked.flow.to_json(),
        }
    }

    fn to_text(&self) -> String {
        match self {
            Self::Bot(bot) => bot.to_text(),
            Self::Flow(checked) => checked.flow.to_text(),
        }
    }

    fn word(&self) -> &'static str {
        match self {
            Self::Bot(_) => "bot",
            Self::Flow(_) => "flow",
        }
    }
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
    pub fn new(
        file: PathBuf,
        document: Option<(Document, String)>,
    ) -> (Self, UnboundedReceiver<Wanted>) {
        let (wanted, receiver) = unbounded_channel();
        let (open, source) = document.unzip();
        let state = Self {
            file,
            now: Mutex::new(Now {
                open: open.map(Open::from),
                source: source.unwrap_or_default(),
                bots: Vec::new(),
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
        Some((now.bot().cloned()?, now.source.clone()))
    }

    pub(crate) fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap()
    }

    pub fn bot(&self) -> Option<Arc<Bot>> {
        self.now().bot().cloned()
    }

    /// Everything a tab shows, as a message.
    pub fn message(&self) -> String {
        let now = self.now();
        let format = match now.open {
            Some(Open::Flow(_)) => crate::format::describe_flow(),
            _ => crate::format::describe(),
        };
        let state = json!({
            "file": self.file.display().to_string(),
            "bot": now.open.as_ref().map(Open::to_json),
            "warnings": now.warnings(),
            "version": now.version,
            "outside": now.outside,
            "format": format,
            "window": now.window.to_json(),
            "site": self.site.to_json(),
            "run": now.run.to_json(),
            "rows": now.run.all_rows(),
            "files": now.run.all_files(),
            "session": now.bot().map_or_else(|| json!({}), |bot| now.kept.session(bot)),
            "did": now.run.did.to_json(),
            "breakpoints": now.kept.breakpoints(),
            "values": now.bot().map(|bot| now.kept.values(bot)),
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
        now.can_start()?;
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
        now.open = Some(Document::Bot(bot).into());
        now.source = text;
        now.version += 1;
        drop(now);
        self.tell(None, self.message());
        self.want(Wanted::Window);
        Ok(())
    }

    /// Starts a new flow. It is written with the first change that makes it valid, since a flow
    /// without stages is not.
    pub fn create_flow(&self, name: &str) -> Result<(), String> {
        let mut now = self.now();
        now.can_start()?;
        let name = name.trim();
        if name.is_empty() {
            return Err("a flow needs a name".into());
        }
        if self.file.exists() {
            return Err(format!("there is a file {} already", self.file.display()));
        }
        let flow = Flow {
            rado: rado_bot::FORMAT_VERSION,
            name: name.to_owned(),
            inputs: Default::default(),
            output: Default::default(),
            stages: Vec::new(),
        };
        now.open = Some(Open::Flow(Arc::new(Checked {
            flow,
            bots: Default::default(),
            gives: Default::default(),
            warnings: Vec::new(),
        })));
        now.version += 1;
        drop(now);
        self.tell(None, self.message());
        Ok(())
    }

    /// Writes a changed bot or flow to its file, if it is valid. Returns what is wrong with it otherwise.
    /// `version` is the one that was changed. With `replaces`, it is written also when the file is
    /// none any more.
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
            let Some(open) = now.open.clone() else {
                return Err(Failure::Other("there is nothing to change yet".into()));
            };
            let read = open.read(&bot.to_string(), &self.file, &mut now.bots);
            let bot = match read {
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
            if wrong.is_none() && open.is_same(&bot) {
                // The bots of a flow may be others.
                now.open = Some(bot);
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
            now.open = Some(bot);
            self.tell(Some(tab.id), now.news());
            self.renewed(&mut now);
            if now.outside.take().is_some() {
                self.tell(None, notification("outside", &Value::Null));
            }
            break;
        }
        let bot = now.open.as_ref().map(Open::to_json);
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
            if now.open.is_none() {
                continue;
            }
            let wrong = self.look(&mut now);
            self.look_at_bots(&mut now);
            if wrong.is_some() && wrong == before && now.outside != wrong {
                self.tell(None, notification("outside", &json!(wrong)));
                now.outside.clone_from(&wrong);
            }
            before = wrong;
        }
    }

    /// Tells all tabs when a bot of the flow was changed. They send the flow again, and hear what
    /// that makes of it.
    fn look_at_bots(&self, now: &mut Now) {
        let mut load = rado_run::bots_in(self.file.parent().unwrap_or(Path::new("")));
        let mut is_changed = false;
        for (path, was) in &mut now.bots {
            let bot = load(path);
            is_changed |= bot != *was;
            *was = bot;
        }
        if is_changed {
            self.tell(None, notification("bots", &Value::Null));
        }
    }

    /// Takes over what is in the file, if somebody changed it. Returns what is wrong if that is not
    /// what it was any more.
    fn look(&self, now: &mut Now) -> Option<String> {
        let shown = self.file.display();
        let there = match std::fs::read_to_string(&self.file) {
            Ok(there) => there,
            // A new flow is not written yet.
            Err(e) if e.kind() == ErrorKind::NotFound && now.source.is_empty() => return None,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Some(format!("{shown} is gone"));
            }
            Err(e) => return Some(format!("cannot read {shown}: {e}")),
        };
        if there != now.source {
            let open = now.open.clone()?;
            let read = open.read(&there, &self.file, &mut now.bots);
            let bot = match read {
                Ok(bot) => bot,
                Err(problems) => {
                    let first = problems.first().map(ToString::to_string);
                    return Some(format!(
                        "{shown} was changed elsewhere, and is no valid {} now: {}",
                        open.word(),
                        first.unwrap_or_default()
                    ));
                }
            };
            now.source = there;
            if !open.is_same(&bot) {
                now.version += 1;
                now.open = Some(bot);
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
    /// The bot, unless it is a flow.
    pub fn bot(&self) -> Option<&Arc<Bot>> {
        match &self.open {
            Some(Open::Bot(bot)) => Some(bot),
            _ => None,
        }
    }

    /// Whether something new can be started here.
    fn can_start(&self) -> Result<(), String> {
        match &self.open {
            Some(open) => Err(format!("there is a {} already", open.word())),
            None => Ok(()),
        }
    }

    /// What the bot or flow does for nothing.
    fn warnings(&self) -> Vec<Value> {
        match &self.open {
            Some(Open::Bot(bot)) => bot.warnings(&self.source).iter().map(problem).collect(),
            Some(Open::Flow(checked)) => checked.warnings.iter().map(problem).collect(),
            None => Vec::new(),
        }
    }

    /// Tells tabs of another version.
    fn news(&self) -> String {
        let bot = self.open.as_ref().map(Open::to_json);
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
            let read = (Document::Bot(Bot::parse(&first).unwrap()), first.clone());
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
