//! The site in the editor's page (EDT-11): pictures of the page that shows, and what the person does
//! in it. What Chrome draws outside of the page is in `ask.rs`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use rado_cdp::{Act, NavigateOptions, Page, Taken, WaitUntil};
use rado_run::{Secrets, Session};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use crate::ask::{self, Questions};
use crate::state::{Failure, State, notification};

/// How often to look at the pages' titles and addresses.
const OFTEN: Duration = Duration::from_millis(250);
/// How long to wait before asking for pictures again.
const SOON: Duration = Duration::from_millis(50);
/// How long that may take for a page.
const LONG: Duration = Duration::from_secs(1);

/// The pages that a person can see.
#[derive(Debug, Default)]
pub struct Site {
    /// Whether they show in the editor, rather than in a window of their own.
    is_live: std::sync::atomic::AtomicBool,
    /// Those that are open, the one opened last at the end.
    pages: Mutex<Vec<Page>>,
    /// Where the run was paused last.
    paused_in: Mutex<Option<Page>>,
    pub(crate) chosen: watch::Sender<Option<Page>>,
    /// What the pages ask the person.
    pub(crate) questions: Questions,
    /// The latest picture. Nothing else keeps them.
    picture: watch::Sender<Option<Bytes>>,
    acts: Mutex<Option<UnboundedSender<Act>>>,
    /// What was given to the bot so far that must not be shown as text (SAF-1).
    secrets: Mutex<Secrets>,
    /// What tabs were told of them.
    about: Mutex<Value>,
}

impl Site {
    pub fn set_live(&self, is_live: bool) {
        let relaxed = std::sync::atomic::Ordering::Relaxed;
        self.is_live.store(is_live, relaxed);
        *self.about.lock().unwrap() = nothing();
    }

    pub fn keep_secret(&self, secrets: &Secrets) {
        self.secrets.lock().unwrap().add(secrets.clone());
    }

    pub(crate) fn mask(&self, text: &str) -> String {
        self.secrets.lock().unwrap().mask(text)
    }

    pub fn is_live(&self) -> bool {
        self.is_live.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// What tabs show of the pages, or null when these are in a window.
    pub fn to_json(&self) -> Value {
        match self.is_live() {
            true => self.about.lock().unwrap().clone(),
            false => Value::Null,
        }
    }

    /// The pictures from the latest on.
    pub fn pictures(&self) -> watch::Receiver<Option<Bytes>> {
        let mut pictures = self.picture.subscribe();
        pictures.mark_changed();
        pictures
    }

    /// Notes the page that the run is paused in.
    pub fn run_is_in(&self, page: &Page) {
        *self.paused_in.lock().unwrap() = Some(page.clone());
    }

    /// Shows the page that the run is paused in.
    pub fn show_run(&self) {
        let page = self.paused_in.lock().unwrap().clone();
        if let Some(page) = page {
            self.choose(&page);
        }
    }

    /// Shows a page, if it is still open.
    pub fn choose(&self, page: &Page) {
        let id = page.target_id();
        let is_there = |pages: &[Page]| pages.iter().any(|page| page.target_id() == id);
        if is_there(&self.pages.lock().unwrap()) {
            self.set_chosen(Some(page.clone()));
        }
    }

    fn set_chosen(&self, page: Option<Page>) {
        self.chosen.send_if_modified(|chosen| {
            let id = |page: &Option<Page>| page.as_ref().map(|page| page.target_id().to_owned());
            let is_other = id(chosen) != id(&page);
            *chosen = page;
            is_other
        });
    }

    pub(crate) fn chosen(&self) -> Result<Page, Failure> {
        let chosen = self.chosen.borrow().clone();
        chosen.ok_or_else(|| Failure::Other("Chrome is not open".into()))
    }

    /// Takes up a page until it is closed, and shows it.
    fn add(self: &Arc<Self>, page: &Page) {
        self.pages.lock().unwrap().push(page.clone());
        let (site, id) = (self.clone(), page.target_id().to_owned());
        page.on_close(move || site.remove(&id));
        if page.is_closed() {
            self.remove(page.target_id());
        }
        self.choose(page);
    }

    fn remove(&self, id: &str) {
        let last = {
            let mut pages = self.pages.lock().unwrap();
            pages.retain(|page| page.target_id() != id);
            pages.last().cloned()
        };
        self.questions.forget(id, |_| true);
        let is_chosen = |page: &Page| page.target_id() == id;
        if self.chosen.borrow().as_ref().is_some_and(is_chosen) {
            self.set_chosen(last);
        }
    }

    /// Does what the person does in the page that shows.
    pub fn act(&self, act: &Value) {
        if let Ok(act) = serde_json::from_value(act.clone())
            && let Some(acts) = &*self.acts.lock().unwrap()
        {
            // The page may be on its way out.
            let _ = acts.send(act);
        }
    }

    /// The place of copying or pasting among what the person does. It must be asked for in that order.
    pub fn take_turn(&self) -> Taken {
        let (turn, taken) = Act::turn();
        if let Some(acts) = &*self.acts.lock().unwrap() {
            let _ = acts.send(turn);
        }
        taken
    }

    /// Goes to an address, back, forward or to another tab, or loads the page again.
    pub async fn browse(&self, params: &Value) -> Result<Value, Failure> {
        let failed = |e: rado_cdp::Error| Failure::Other(self.mask(&e.to_string()));
        let options = NavigateOptions {
            wait_until: WaitUntil::DomContentLoaded,
            ..Default::default()
        };
        if let Some(id) = params["tab"].as_str() {
            let pages = self.pages.lock().unwrap().clone();
            let page = pages.iter().find(|page| page.target_id() == id);
            let page = page.ok_or_else(|| Failure::Other("the tab was closed".into()))?;
            self.choose(page);
            return Ok(json!({}));
        }
        let page = self.chosen()?;
        if let Some(address) = params["address"].as_str() {
            let address = address_of(address)?;
            page.goto_with(&address, options).await.map_err(failed)?;
            return Ok(json!({}));
        }
        match params["go"].as_str().unwrap_or_default() {
            "back" => page.go_back_with(options).await,
            "forward" => page.go_forward().await,
            "reload" => page.reload_with(options).await,
            other => return Err(Failure::Other(format!("cannot go {other:?}"))),
        }
        .map_err(failed)?;
        Ok(json!({}))
    }

    /// Gives what is selected in the page, and takes it away there if it is cut.
    pub async fn copy(&self, params: &Value) -> Result<Value, Failure> {
        let taken = self.chosen()?.take_selected(params["cut"] == true).await;
        let text = taken.map_err(|e| Failure::Other(e.to_string()))?;
        Ok(json!({ "text": text }))
    }

    pub async fn paste(&self, params: &Value) -> Result<Value, Failure> {
        let text = params["text"].as_str().unwrap_or_default();
        let pasted = self.chosen()?.paste(text).await;
        pasted.map_err(|e| Failure::Other(e.to_string()))?;
        Ok(json!({}))
    }

    /// Makes pictures of the page that is chosen, for ever.
    async fn show(self: Arc<Self>, state: Arc<State>) {
        let mut chosen = self.chosen.subscribe();
        chosen.mark_changed();
        while chosen.changed().await.is_ok() {
            let page = chosen.borrow_and_update().clone();
            let Some(page) = page else {
                self.picture.send_replace(None);
                continue;
            };
            // What is done before the first picture waits for the page.
            let (sender, mut acts) = unbounded_channel();
            *self.acts.lock().unwrap() = Some(sender);
            // Chrome draws only that.
            let _ = page.bring_to_front().await;
            let pictures = loop {
                match page.pictures().await {
                    Ok(pictures) => break Some(pictures),
                    // Chrome refuses while the page changes to another site, for a moment.
                    Err(_) if !page.is_closed() && !chosen.has_changed().unwrap_or(true) => {
                        tokio::time::sleep(SOON).await;
                    }
                    Err(_) => break None,
                }
            };
            let Some(mut pictures) = pictures else {
                *self.acts.lock().unwrap() = None;
                continue;
            };
            let shown = async {
                while let Some(picture) = pictures.next().await {
                    self.picture.send_replace(Some(picture.into()));
                }
            };
            let is_other = async {
                let _ = chosen.changed().await;
            };
            tokio::select! {
                () = shown => {}
                () = page.follow(&mut acts, || ask::look_for_picker(&state, &page)) => {}
                () = is_other => chosen.mark_changed(),
            }
            *self.acts.lock().unwrap() = None;
            pictures.stop().await;
        }
    }

    /// What tabs show of the pages now.
    async fn look(&self) -> Value {
        // In this order, or one that was just opened could be missing from the pages.
        let chosen = self.chosen.borrow().clone();
        let pages = self.pages.lock().unwrap().clone();
        let Some(chosen) = chosen else {
            return nothing();
        };
        let mut about = nothing();
        about["ask"] = self.questions.first(|text| self.mask(text));
        about["unshown"] = self.questions.unshown().into();
        let mut tabs = Vec::new();
        for page in &pages {
            let looked = tokio::time::timeout(LONG, page.place()).await;
            let Ok(Ok(place)) = looked else { continue };
            if page.target_id() == chosen.target_id() {
                about["shown"] = page.target_id().into();
                about["back"] = place.can_go_back.into();
                about["forward"] = place.can_go_forward.into();
            }
            let (url, title) = (self.mask(&place.url), self.mask(&place.title));
            tabs.push(json!({ "id": page.target_id(), "url": url, "title": title }));
        }
        about["tabs"] = tabs.into();
        about
    }
}

fn nothing() -> Value {
    json!({ "tabs": [], "shown": null, "back": false, "forward": false, "ask": null, "unshown": null })
}

/// The address that a person typed, if it may be opened (SAF-3).
fn address_of(typed: &str) -> Result<String, Failure> {
    let typed = typed.trim();
    let address = crate::bots::with_scheme(typed);
    let wrong = || Failure::Other(format!("{typed:?} is not the address of a page"));
    let address = url::Url::parse(&address).map_err(|_| wrong())?;
    match address.scheme() {
        "http" | "https" => Ok(address.into()),
        scheme => Err(Failure::Other(format!(
            "only http and https URLs are opened, not {scheme}:"
        ))),
    }
}

/// Shows the pages of a browser until this is dropped.
#[derive(Debug)]
pub struct Live {
    state: Arc<State>,
    tasks: [tokio::task::JoinHandle<()>; 2],
}

impl Live {
    pub async fn new(state: &Arc<State>, session: &Session) -> Self {
        let site = state.site.clone();
        let adding = state.clone();
        let add = move |page: &Page| {
            // Before the page shows, so that nothing it asks is missed.
            ask::listen(&adding, page);
            adding.site.add(page);
        };
        add(session.page());
        session.on_page(add);
        // Before anything is opened, since pages that are there already would not have it.
        let noticing = ask::notice_unshown(state.clone(), session.context());
        let _ = tokio::time::timeout(LONG, noticing).await;
        let showing = tokio::spawn(site.show(state.clone()));
        let telling = state.clone();
        let telling = tokio::spawn(async move {
            let mut chosen = telling.site.chosen.subscribe();
            loop {
                if telling.has_tabs() {
                    let about = telling.site.look().await;
                    telling.tell_site(about);
                }
                tokio::select! {
                    _ = chosen.changed() => {}
                    () = telling.site.questions.changed() => {}
                    () = tokio::time::sleep(OFTEN) => {}
                }
            }
        });
        Self {
            state: state.clone(),
            tasks: [showing, telling],
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        let site = &self.state.site;
        site.pages.lock().unwrap().clear();
        *site.paused_in.lock().unwrap() = None;
        site.questions.clear();
        site.set_chosen(None);
        site.picture.send_replace(None);
        *site.acts.lock().unwrap() = None;
        self.state.tell_site(nothing());
    }
}

impl State {
    fn tell_site(&self, about: Value) {
        let mut told = self.site.about.lock().unwrap();
        if *told != about {
            self.tell(None, notification("site", &about));
            *told = about;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edt_11_only_web_addresses_are_opened() {
        let open = |typed: &str| address_of(typed).ok();
        assert_eq!(
            open(" example.com/a ").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(
            open("http://localhost:8000").as_deref(),
            Some("http://localhost:8000/")
        );
        assert_eq!(
            open("localhost:8000/a").as_deref(),
            Some("http://localhost:8000/a")
        );
        for typed in [
            "file:///etc/passwd",
            "chrome://settings",
            "javascript:alert(1)",
            "",
        ] {
            assert_eq!(open(typed), None, "{typed}");
        }
    }
}
