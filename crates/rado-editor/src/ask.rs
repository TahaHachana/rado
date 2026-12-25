//! What Chrome draws outside of the page, and so is in no picture (EDT-11): dialogs, pickers and
//! choices of files, which the editor shows itself, and what it cannot show.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rado_cdp::{BrowserContext, Dialog, FileChooser, FilePayload, OpenPicker, Page};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::state::{Failure, State};

/// How long a page may take to say whether it has a picker open.
const LONG: Duration = Duration::from_secs(2);
/// How much may be uploaded at once.
pub const MOST: usize = 100 * 1024 * 1024;

/// What the pages ask, the oldest first. Only that one shows.
#[derive(Debug, Default)]
pub struct Questions {
    asked: Mutex<Vec<Question>>,
    count: AtomicUsize,
    /// What a page wanted to show and the editor cannot.
    unshown: Mutex<Option<&'static str>>,
    changed: Notify,
    /// How many steps the person runs while the run is paused.
    running: AtomicUsize,
    /// How many pickers are being closed.
    closing: Arc<AtomicUsize>,
    /// How many questions were answered so far.
    answered: AtomicUsize,
}

/// Counts a picker as being closed, until this is dropped.
struct Closing(Arc<AtomicUsize>);

impl Closing {
    fn new(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count.clone())
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Debug)]
struct Question {
    id: usize,
    page: String,
    about: Value,
    by: By,
}

/// What asks, and takes the answer.
#[derive(Debug)]
enum By {
    Dialog(Dialog),
    Files(FileChooser),
    Picker(OpenPicker),
}

impl Questions {
    fn add(&self, page: &Page, by: By, about: Value) {
        let id = self.count.fetch_add(1, Ordering::Relaxed);
        let page = page.target_id().to_owned();
        let question = Question {
            id,
            page,
            about,
            by,
        };
        let mut asked = self.asked.lock().unwrap();
        // Both the press and the release of a button lead to a picker, and it is one.
        let is_same = |q: &Question| q.page == question.page && q.by.name() == "picker";
        if question.by.name() != "picker" || !asked.iter().any(is_same) {
            asked.push(question);
        }
        drop(asked);
        self.changed.notify_one();
    }

    /// The question that shows, with its texts masked.
    pub fn first(&self, mask: impl Fn(&str) -> String) -> Value {
        let asked = self.asked.lock().unwrap();
        let Some(first) = asked.first() else {
            return Value::Null;
        };
        let mut about = first.about.clone();
        about["id"] = first.id.into();
        for key in ["message", "value", "host"] {
            if let Some(text) = about[key].as_str().map(&mask) {
                about[key] = text.into();
            }
        }
        about
    }

    pub fn unshown(&self) -> Option<&'static str> {
        *self.unshown.lock().unwrap()
    }

    /// Drops the questions of a page for which there is no answer any more.
    pub fn forget(&self, page: &str, is_over: impl Fn(&str) -> bool) {
        let is_over = |q: &Question| q.page == page && is_over(q.by.name());
        self.asked.lock().unwrap().retain(|q| !is_over(q));
        self.changed.notify_one();
    }

    pub fn clear(&self) {
        self.asked.lock().unwrap().clear();
        self.note_unshown(None);
    }

    fn note_unshown(&self, what: Option<&'static str>) {
        *self.unshown.lock().unwrap() = what;
        self.changed.notify_one();
    }

    /// Returns once something changed.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    /// Answers all as a run does, which goes on and cannot wait for a person.
    pub fn give_up(&self) {
        self.answered.fetch_add(1, Ordering::SeqCst);
        let asked = std::mem::take(&mut *self.asked.lock().unwrap());
        self.changed.notify_one();
        for question in asked {
            let closing = Closing::new(&self.closing);
            tokio::spawn(async move {
                question.by.dismiss().await;
                drop(closing);
            });
        }
    }

    /// Counts a step that the person runs, until the result is dropped. Dialogs are its own.
    pub fn while_running(&self) -> impl Drop + '_ {
        struct Running<'q>(&'q Questions);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                self.0.running.fetch_sub(1, Ordering::Relaxed);
            }
        }
        self.running.fetch_add(1, Ordering::Relaxed);
        Running(self)
    }

    /// Gives the person's answer to the page.
    pub async fn answer(
        &self,
        params: &Value,
        files: Result<Vec<FilePayload>, String>,
    ) -> Result<Value, Failure> {
        let _closing;
        let question = {
            let mut asked = self.asked.lock().unwrap();
            let at = asked
                .iter()
                .position(|q| params["id"].as_u64() == Some(q.id as u64));
            // Another tab was quicker, or the page is gone.
            let Some(at) = at else { return Ok(json!({})) };
            _closing = Closing::new(&self.closing);
            self.answered.fetch_add(1, Ordering::SeqCst);
            asked.remove(at)
        };
        self.changed.notify_one();
        if params["ok"] != true {
            question.by.dismiss().await;
            return Ok(json!({}));
        }
        let value = &params["value"];
        let done = match &question.by {
            By::Dialog(dialog) => dialog.accept(value.as_str()).await,
            By::Picker(picker) => picker.close(Some(value)).await,
            By::Files(chooser) => chooser.set_files(files?).await,
        };
        done.map_err(|e| Failure::Other(e.to_string()))?;
        Ok(json!({}))
    }
}

impl By {
    fn name(&self) -> &'static str {
        match self {
            Self::Dialog(_) => "dialog",
            Self::Files(_) => "files",
            Self::Picker(_) => "picker",
        }
    }

    async fn dismiss(&self) {
        // Mostly an error says that the page is gone.
        let _ = match self {
            Self::Dialog(dialog) => dialog.dismiss().await,
            Self::Picker(picker) => picker.close(None).await,
            Self::Files(_) => Ok(()),
        };
    }
}

impl State {
    /// Whether a person is there to answer: not while steps run, which must go as in `rado run`.
    fn is_person_asked(&self) -> bool {
        let is_running = self.site.questions.running.load(Ordering::Relaxed) > 0;
        !is_running && !self.now().run.is_under_way()
    }
}

fn host(page: &Page) -> String {
    let url = url::Url::parse(&page.url()).ok();
    let host = url.as_ref().and_then(|url| url.host_str());
    host.unwrap_or("The page").to_owned()
}

/// Hears what a page asks.
pub fn listen(state: &Arc<State>, page: &Page) {
    // The page must not hold itself.
    let context = page.context().clone();
    let id = page.target_id().to_owned();
    let find = move || context.pages().into_iter().find(|p| p.target_id() == id);

    let (asked, page_of) = (state.clone(), find.clone());
    page.on_dialog(move |dialog| {
        let (state, page) = (asked.clone(), page_of());
        async move {
            match page {
                Some(page) if state.is_person_asked() => {
                    let about = json!({
                        "kind": dialog.kind,
                        "message": dialog.message,
                        "value": dialog.default_prompt,
                        "host": host(&page),
                    });
                    state.site.questions.add(&page, By::Dialog(dialog), about);
                    state.site.choose(&page);
                }
                _ => {
                    let _ = dialog.dismiss().await;
                }
            }
        }
    });
    let closed = (state.clone(), page.target_id().to_owned());
    page.on_dialog_closed(move |_| {
        let (state, id) = &closed;
        state.site.questions.forget(id, |by| by == "dialog");
    });

    let asked = state.clone();
    page.on_file_chooser(move |chooser| {
        let state = asked.clone();
        async move {
            if !state.is_person_asked() {
                return;
            }
            let page = chooser.page().clone();
            let script = "function() { return [this.accept, this.webkitdirectory]; }";
            let element = chooser.element().await;
            let Ok(element) = element else { return };
            let (accept, is_folder): (String, bool) =
                element.evaluate(script, &[]).await.unwrap_or_default();
            if is_folder {
                return state
                    .site
                    .questions
                    .note_unshown(Some("a choice of a folder"));
            }
            let about = json!({
                "kind": "files",
                "many": chooser.is_multiple(),
                "accept": accept,
                "host": host(&page),
            });
            state.site.questions.add(&page, By::Files(chooser), about);
        }
    });

    let gone = state.clone();
    let of = page.target_id().to_owned();
    page.on_frame_navigated(move |frame| {
        let questions = &gone.site.questions;
        if frame.parent_frame().is_none() {
            questions.forget(&of, |by| by != "dialog");
            if gone.site.chosen().is_ok_and(|page| page.target_id() == of) {
                questions.note_unshown(None);
            }
        }
    });
}

/// Asks for what is in a picker, if the page has one open now.
pub fn look_for_picker(state: &Arc<State>, page: &Page) {
    let (state, page) = (state.clone(), page.clone());
    tokio::spawn(async move {
        let questions = &state.site.questions;
        let mut found = None;
        // Chrome can open it a moment after it had the key.
        for wait in [0, 50, 200] {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            // One that was answered is still open for a moment, and is not asked about again.
            let answered = questions.answered.load(Ordering::SeqCst);
            if questions.closing.load(Ordering::SeqCst) > 0 {
                continue;
            }
            // A dialog can hold up the page.
            let looked = tokio::time::timeout(LONG, page.open_picker()).await;
            let Ok(Ok(picker)) = looked else { return };
            if questions.answered.load(Ordering::SeqCst) != answered {
                continue;
            }
            found = picker;
            if found.is_some() {
                break;
            }
        }
        let Some(picker) = found else { return };
        let mut about = picker.about.clone();
        about["isInMain"] = picker.is_in_main.into();
        questions.add(&page, By::Picker(picker), about);
    });
}

/// The name of the function that `unshown.js` calls and removes.
const TELL: &str = "__rado_unshown__";

/// Notices what the editor cannot show, in all pages of a browser.
pub async fn notice_unshown(state: Arc<State>, context: &BrowserContext) {
    let told = move |args: Vec<Value>| {
        // Said by a page, so it is only chosen from what there is.
        let what = match args.first().and_then(Value::as_str) {
            Some("passkey") => Some("a passkey"),
            Some("files") => Some("a choice of files that it can change"),
            _ => None,
        };
        if what.is_some() && state.is_person_asked() {
            state.site.questions.note_unshown(what);
        }
        async { Ok(Value::Null) }
    };
    // Without it, only the notice is missing.
    if context.expose_function(TELL, told).await.is_ok() {
        let _ = context.add_init_script(include_str!("unshown.js")).await;
    }
}
