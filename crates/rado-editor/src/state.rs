//! What all tabs of the editor show.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use indexmap::IndexMap;
use rado_bot::{Bot, Checked, Document, Field, Flow, Format, Gives, Input, Problem};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{broadcast, watch};

use crate::bots::{self, Given};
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
    file: PathBuf,
    open: Option<Open>,
    /// What is in the file. Nothing if a flow was started that is not written yet.
    source: String,
    /// The bots that a flow named last, valid or not, as they were read.
    bots: Vec<(String, Result<String, String>)>,
    /// The flow to go back to, if this is a bot that was opened from it (EDT-20).
    back: Option<Back>,
    /// Which row was chosen last for a stage, by its id.
    chosen: HashMap<String, usize>,
    /// What is kept for the runs of the other files that were open.
    others: HashMap<PathBuf, Kept>,
    /// Counts the changes.
    version: u64,
    /// What is wrong with the file, if somebody left no bot in it.
    outside: Option<String>,
    window: Window,
    pub run: Run,
    pub kept: Kept,
}

/// A flow while one of its bots is open.
#[derive(Debug)]
struct Back {
    file: PathBuf,
    open: Open,
    source: String,
    /// The stage that the bot was opened from, with the rows that it can be tried with.
    stage: String,
    given: Vec<Given>,
    /// The last run of the flow, which still shows after going back.
    run: Run,
}

/// A bot of a flow that is to be opened.
#[derive(Debug, Clone)]
pub struct Target {
    file: PathBuf,
    stage: String,
    given: Vec<Given>,
    /// The row to try it with, if not the one that was chosen last.
    row: Option<usize>,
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
        let mut load = rado_run::bots_in(folder_of(file));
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

    fn name(&self) -> &str {
        match self {
            Self::Bot(bot) => &bot.name,
            Self::Flow(checked) => &checked.flow.name,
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
            now: Mutex::new(Now {
                file,
                open: open.map(Open::from),
                source: source.unwrap_or_default(),
                bots: Vec::new(),
                back: None,
                chosen: HashMap::new(),
                others: HashMap::new(),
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

    pub fn file(&self) -> PathBuf {
        self.now().file.clone()
    }

    /// The bot and the text of its file.
    pub fn bot_and_source(&self) -> Option<(Arc<Bot>, String)> {
        let now = self.now();
        Some((now.bot().cloned()?, now.source.clone()))
    }

    /// The flow and the text of its file, once it is written.
    pub(crate) fn flow_and_source(&self) -> Option<(Arc<Checked>, String)> {
        let now = self.now();
        let flow = now.flow().filter(|_| !now.source.is_empty())?;
        Some((flow.clone(), now.source.clone()))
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
            "file": now.file.display().to_string(),
            "bot": now.open.as_ref().map(Open::to_json),
            "warnings": now.warnings(),
            "gives": now.gives(),
            "back": now.back.as_ref().map(|back| back.open.name()),
            "from": now.from(),
            "version": now.version,
            "outside": now.outside,
            "format": format,
            "window": now.window.to_json(),
            "site": self.site.to_json(),
            "run": now.run.to_json(),
            "rows": now.run.all_rows(),
            "files": now.run.all_files(),
            "session": now.session(),
            "store": now.store(),
            "did": now.run.did.to_json(),
            "breakpoints": now.kept.breakpoints(),
            "values": now.values(),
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
        let bot = bots::start(name, &bots::address(url)?, &json!({}))?;
        // Somebody else may have made one meanwhile.
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&now.file);
        let text = bot.to_text();
        file.and_then(|mut file| file.write_all(text.as_bytes()))
            .map_err(|e| format!("cannot write {}: {e}", now.file.display()))?;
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
        if now.file.exists() {
            return Err(format!("there is a file {} already", now.file.display()));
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
        let file = now.file.clone();
        let mut tries = 1;
        loop {
            // What the file has now is replaced, and nothing that is written to it meanwhile.
            let there = std::fs::read_to_string(&file);
            let wrong = self.look(&mut now);
            if version != now.version {
                return Err(Failure::Outdated);
            }
            let Some(open) = now.open.clone() else {
                return Err(Failure::Other("there is nothing to change yet".into()));
            };
            let read = open.read(&bot.to_string(), &file, &mut now.bots);
            let bot = match read {
                Ok(bot) => bot,
                Err(problems) => {
                    let problems: Vec<_> = problems.iter().map(problem).collect();
                    let gives = match open {
                        Open::Flow(_) => {
                            let mut load = rado_run::bots_in(folder_of(&file));
                            gives_json(&Flow::gives(&bot.to_string(), &mut load))
                        }
                        Open::Bot(_) => Value::Null,
                    };
                    return Ok(
                        json!({ "version": now.version, "problems": problems, "gives": gives }),
                    );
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
                Ok(there) => rado_run::replace_same(&file, &there, &text),
                // It is gone, which the person knows then.
                Err(e) if e.kind() == ErrorKind::NotFound => create(&file, &text),
                Err(e) => Err(e),
            };
            let written = match written {
                // It went away just now.
                Err(e) if e.kind() == ErrorKind::NotFound && tries < TRIES => false,
                written => written
                    .map_err(|e| Failure::Other(format!("cannot write {}: {e}", file.display())))?,
            };
            if !written && tries == TRIES {
                let message = format!("{} changes all the time", file.display());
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
        let gives = now.gives();
        Ok(
            json!({ "version": now.version, "problems": [], "warnings": warnings, "bot": bot, "gives": gives }),
        )
    }

    /// The files that an input can have.
    pub fn files(&self) -> Value {
        bots::files(folder_of(&self.file()))
    }

    /// The bots that a stage of the flow can have.
    pub fn bots(&self) -> Value {
        bots::list(folder_of(&self.file()))
    }

    /// Writes a new bot beside the flow. `from` is the field of a row with its address, if it is
    /// another for each.
    pub fn create_bot(&self, name: &str, url: &str, from: &str) -> Result<Value, String> {
        if !matches!(self.now().open, Some(Open::Flow(_))) {
            return Err("there is no flow that it could be for".into());
        }
        bots::create(folder_of(&self.file()), name, url, from)
    }

    /// Asks for the bot of a stage to be opened instead of the flow, once a run is over. `flow` is
    /// what the person has of it, and `runs` the folder with runs. It is tried with what it got for
    /// the `row`, or in `run`, the folder of one of its runs.
    pub fn open_bot(
        &self,
        runs: &Path,
        flow: &Value,
        id: &str,
        bot: &str,
        row: Option<u64>,
        run: Option<&Path>,
    ) -> Result<(), String> {
        if !matches!(self.now().open, Some(Open::Flow(_))) {
            return Err("there is no flow whose bot could be opened".into());
        }
        let file = self.file();
        let folder = folder_of(&file);
        let cannot = |why: String| format!("cannot open {bot}: {why}");
        // It says also when that is outside of the folder.
        let source = rado_run::bots_in(folder)(bot).map_err(cannot)?;
        if let Err(problems) = Bot::parse(&source) {
            let first = problems.first().map(ToString::to_string);
            return Err(cannot(first.unwrap_or_default()));
        }
        let mut given = bots::given(runs, &file, flow, id);
        let is_it = |given: &Given| row.is_some() && given.row == row;
        let row = match run {
            Some(run) => Some(bots::take(&mut given, run)?),
            None => given.iter().position(is_it),
        };
        self.want(Wanted::Open(Target {
            row,
            given,
            file: folder.join(bot),
            stage: id.to_owned(),
        }));
        Ok(())
    }

    /// Shows a bot of the flow instead of it. Returns whether it did.
    pub(crate) fn go_to(&self, target: Target) -> bool {
        let mut now = self.now();
        let read = std::fs::read_to_string(&target.file).map_err(|e| e.to_string());
        let read = read.and_then(|source| match Bot::parse(&source) {
            Ok(bot) => Ok((Open::Bot(Arc::new(bot)), source)),
            Err(problems) => Err(problems
                .first()
                .map(ToString::to_string)
                .unwrap_or_default()),
        });
        let (bot, source) = match read {
            Ok(read) => read,
            Err(why) => {
                let message = format!("cannot open {}: {why}", target.file.display());
                self.tell(None, notification("complaint", &message.into()));
                return false;
            }
        };
        // It may have been asked for twice.
        if now.back.is_some() {
            return false;
        }
        let Some(flow) = now.open.replace(bot) else {
            return false;
        };
        let file = std::mem::replace(&mut now.file, target.file);
        let back = Back {
            source: std::mem::replace(&mut now.source, source),
            open: flow,
            stage: target.stage,
            given: target.given,
            file: file.clone(),
            run: std::mem::take(&mut now.run),
        };
        let row = target.row.or_else(|| now.chosen.get(&back.stage).copied());
        let row = row.unwrap_or_default();
        now.back = Some(back);
        now.turn_from(file);
        now.take_row(row);
        drop(now);
        self.tell(None, self.message());
        true
    }

    /// Asks for the flow that the bot was opened from.
    pub fn leave_bot(&self) -> Result<(), String> {
        if self.now().back.is_none() {
            return Err("this bot was not opened from a flow".into());
        }
        self.want(Wanted::Back);
        Ok(())
    }

    /// Shows the flow again that a bot was opened from.
    pub(crate) fn go_back(&self) {
        let mut now = self.now();
        let Some(back) = now.back.take() else {
            return;
        };
        let file = std::mem::replace(&mut now.file, back.file);
        now.open = Some(back.open);
        now.source = back.source;
        now.turn_from(file);
        now.run = back.run;
        drop(now);
        self.tell(None, self.message());
    }

    /// Takes the values for the next run from another row.
    pub fn choose_row(&self, row: usize) -> Result<Value, Failure> {
        let mut now = self.now();
        now.take_row(row);
        self.tell(None, notification("from", &now.from()));
        self.tell(None, notification("values", &now.values()));
        Ok(json!({}))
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
        let mut load = rado_run::bots_in(folder_of(&now.file));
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
        let file = now.file.clone();
        let shown = file.display();
        let there = match std::fs::read_to_string(&file) {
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
            let read = open.read(&there, &file, &mut now.bots);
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

    /// The flow, unless it is a bot.
    pub fn flow(&self) -> Option<&Arc<Checked>> {
        match &self.open {
            Some(Open::Flow(flow)) => Some(flow),
            _ => None,
        }
    }

    pub fn inputs(&self) -> Option<&IndexMap<String, Input>> {
        self.open.as_ref().map(|open| match open {
            Open::Bot(bot) => &bot.inputs,
            Open::Flow(checked) => &checked.flow.inputs,
        })
    }

    /// The inputs that have a value for the next run.
    pub fn values(&self) -> Value {
        self.inputs()
            .map_or(Value::Null, |inputs| self.kept.values(inputs))
    }

    /// The file for logins, if one is needed.
    pub fn session(&self) -> Value {
        match &self.open {
            Some(Open::Bot(bot)) => self.kept.session([&**bot]),
            Some(Open::Flow(flow)) => self.kept.session(flow.bots.values().map(|(bot, _)| bot)),
            None => json!({}),
        }
    }

    /// The file for the stages `store`: the one beside the flow, unless the person named another.
    pub fn store_file(&self) -> PathBuf {
        let given = self.kept.store.clone();
        given.unwrap_or_else(|| self.file.with_extension("store.jsonl"))
    }

    /// That file, and how many rows are in it (EDT-22).
    pub fn store(&self) -> Value {
        if !self
            .flow()
            .is_some_and(|flow| rado_run::needs_store(&flow.flow))
        {
            return json!({ "isNeeded": false });
        }
        let file = self.store_file();
        let rows = rado_run::store_rows(&file);
        json!({
            "isNeeded": true,
            "file": file.to_string_lossy(),
            "rows": rows.as_ref().ok(),
            "error": rows.as_ref().err(),
        })
    }

    /// Whether something new can be started here.
    fn can_start(&self) -> Result<(), String> {
        match &self.open {
            Some(open) => Err(format!("there is a {} already", open.word())),
            None => Ok(()),
        }
    }

    /// Starts anew after another file was open.
    fn turn_from(&mut self, file: PathBuf) {
        self.version += 1;
        self.outside = None;
        self.bots.clear();
        self.run = Run::default();
        let fresh = Kept {
            has_logins: self.kept.has_logins,
            ..Default::default()
        };
        let kept = self.others.remove(&self.file).unwrap_or(fresh);
        self.others
            .insert(file, std::mem::replace(&mut self.kept, kept));
    }

    /// Gives the bot the inputs of a row of its flow.
    fn take_row(&mut self, row: usize) {
        let Some(back) = &self.back else { return };
        let row = row.min(back.given.len().saturating_sub(1));
        let Some(given) = back.given.get(row) else {
            return;
        };
        let (stage, inputs) = (back.stage.clone(), given.inputs.clone());
        // What another row had and this one has not.
        for name in back.given.iter().flat_map(|given| given.inputs.keys()) {
            self.kept.values.remove(name);
        }
        self.chosen.insert(stage, row);
        let Some(bot) = self.bot().cloned() else {
            return;
        };
        for (name, value) in inputs {
            // Those that are secret were masked in the trace.
            if bot.inputs.get(&name).is_some_and(|input| !input.secret) {
                self.kept.values.insert(name, value);
            }
        }
    }

    /// The rows that the bot can be tried with, and which is chosen.
    fn from(&self) -> Value {
        let Some(back) = &self.back else {
            return Value::Null;
        };
        let rows =
            back.given.iter().zip(0..).map(
                |(given, i)| json!({ "number": given.row.unwrap_or(i) + 1, "text": given.text }),
            );
        let rows: Vec<_> = rows.collect();
        json!({ "stage": back.stage, "rows": rows, "row": self.chosen.get(&back.stage) })
    }

    /// The fields that rows have after each stage of a flow.
    fn gives(&self) -> Value {
        match &self.open {
            Some(Open::Flow(checked)) => gives_json(&checked.gives),
            _ => Value::Null,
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
            &json!({ "bot": bot, "version": self.version, "warnings": self.warnings(), "gives": self.gives() }),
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

/// The fields by stage, each as the output of the flow would declare it.
fn gives_json(gives: &Gives) -> Value {
    let field = |(name, field): (&String, &Field)| {
        let field = Field {
            required: false,
            ..field.clone()
        };
        (name.clone(), field.write())
    };
    let gives = gives
        .into_iter()
        .map(|(id, fields)| (id.clone(), fields.iter().map(field).collect::<Value>()));
    gives.collect::<serde_json::Map<_, _>>().into()
}

/// The folder of a file.
pub(crate) fn folder_of(file: &Path) -> &Path {
    file.parent().unwrap_or(Path::new(""))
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
