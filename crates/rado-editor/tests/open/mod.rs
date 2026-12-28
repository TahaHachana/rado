//! Helpers shared by the tests that use the editor's page.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rado_bot::{Bot, Document, Flow};
use rado_cdp::{Cookie, Page};
use rado_editor::Editor;
use rado_run::SessionOptions;
use serde_json::Value;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::common::{self, expect};

/// Whether the steps are to show as a graph: in the program that has the tests of the list for it.
pub fn is_graph() -> bool {
    let program = std::env::current_exe().unwrap();
    let name = program.file_name().unwrap().to_string_lossy();
    name.starts_with("in_graph")
}

/// The editor open in a tab.
pub struct Open {
    pub tab: Page,
    pub address: String,
    pub file: PathBuf,
    pub folder: PathBuf,
    pub stop: Arc<Notify>,
    pub served: JoinHandle<Result<(), String>>,
}

impl Open {
    pub async fn new(name: &str, bot: Option<Value>, idle: Duration) -> Self {
        Self::with(name, bot, idle, SessionOptions::default()).await
    }

    /// With the window for the site opened as `options` say.
    pub async fn with(
        name: &str,
        bot: Option<Value>,
        idle: Duration,
        options: SessionOptions,
    ) -> Self {
        let file = format!("rado-editor-{name}-{}.json", std::process::id());
        let file = std::env::temp_dir().join(file);
        let _ = std::fs::remove_file(&file);
        let bot = bot.map(|bot| {
            let bot = Bot::parse(&bot.to_string()).unwrap();
            let source = bot.to_text();
            std::fs::write(&file, &source).unwrap();
            (Document::Bot(bot), source)
        });
        Self::serve(file, bot, idle, options).await
    }

    /// With a flow, or none yet, in a folder of its own with these files beside it.
    pub async fn flow(name: &str, flow: Option<Value>, files: &[(&str, Value)]) -> Self {
        let folder = format!("rado-editor-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        for (name, json) in files {
            std::fs::write(folder.join(name), json.to_string()).unwrap();
        }
        let file = folder.join("flow.json");
        let flow = flow.map(|flow| {
            let flow = Flow::parse(&flow.to_string(), &mut rado_run::bots_in(&folder)).unwrap();
            let source = flow.flow.to_text();
            std::fs::write(&file, &source).unwrap();
            (Document::Flow(flow), source)
        });
        Self::serve(
            file,
            flow,
            Duration::from_secs(60),
            SessionOptions::default(),
        )
        .await
    }

    async fn serve(
        file: PathBuf,
        document: Option<(Document, String)>,
        idle: Duration,
        options: SessionOptions,
    ) -> Self {
        let has_document = document.is_some();
        // Where runs are kept.
        let folder = file.with_extension("runs");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let runs = folder.clone();
        let editor = Editor::new(file.clone(), document).await.unwrap();
        let address = editor.address();
        let stop = Arc::new(Notify::new());
        let stopped = stop.clone();
        let served = tokio::spawn(async move {
            let stop = async move { stopped.notified().await };
            editor.serve(&runs, &options, idle, stop).await
        });
        let tab = common::page().await.unwrap();
        if is_graph() {
            // As after the person chose it before.
            let cookie = Cookie::new("rado-view", "graph", &*address);
            tab.context().add_cookies(&[cookie]).await.unwrap();
        }
        tab.goto(&address).await.unwrap();
        if has_document {
            let first = tab.locator("#tree > :first-child");
            let first = expect(&first).with_timeout(Duration::from_secs(20));
            first.to_be_visible().await.unwrap();
        }
        Self {
            tab,
            address,
            file,
            folder,
            stop,
            served,
        }
    }

    pub async fn has(&self, selector: &str, text: &str) {
        let shown = self.tab.locator(selector);
        let shown = expect(&shown).with_timeout(Duration::from_secs(20));
        shown.to_have_text(text).await.unwrap();
    }

    /// Waits until Chrome is open for the site, which the editor says nothing of.
    pub async fn has_chrome(&self) {
        let shown = self.tab.locator("#window[data-state=open]");
        let shown = expect(&shown).with_timeout(Duration::from_secs(20));
        shown.to_have_text("").await.unwrap();
    }

    pub async fn ended(self) {
        let served = tokio::time::timeout(Duration::from_secs(10), self.served).await;
        served.expect("the editor ends").unwrap().unwrap();
        let _ = std::fs::remove_file(self.file);
        let _ = std::fs::remove_dir_all(self.folder);
    }

    /// Presses keys, one after the other. In the graph, the arrows are those that do the same there.
    pub async fn press(&self, keys: &[&str]) {
        let is_in_graph = "document.activeElement.closest('.graph #tree') !== null";
        for key in keys {
            let mut key = (*key).to_owned();
            if is_graph()
                && key.contains("Arrow")
                && self.tab.evaluate::<bool>(is_in_graph).await.unwrap()
            {
                let turned = [
                    ("Down", "Right"),
                    ("Up", "Left"),
                    ("Right", "Down"),
                    ("Left", "Up"),
                ];
                let (from, to) = turned.iter().find(|(from, _)| key.ends_with(from)).unwrap();
                key = key.replace(from, to);
            }
            let key = &key;
            self.tab.keyboard().press(key).await.unwrap();
        }
    }

    /// Saves the rows, and returns the name of the file and what is in it.
    pub async fn saves(&self, format: &str) -> (String, String) {
        let download = self.tab.wait_for_download(None);
        let button = format!("#save-rows [data-format={format}]");
        self.tab.locator(&button).click().await.unwrap();
        let download = download.await.unwrap();
        let text = std::fs::read_to_string(download.path().await.unwrap()).unwrap();
        (download.suggested_filename().to_owned(), text)
    }

    /// Starts a run, from the menu if there is one already: `""`, `to` or `paused`.
    pub async fn start(&self, how: &str) {
        let again = self.tab.locator("#again");
        let is_again = again.is_visible().await.unwrap();
        if is_again {
            // The run before looks the same as this one at its end, and the buttons move in between.
            let watch = "(() => { const state = document.querySelector('#run-state'); globalThis.starts = new Promise((go) => new MutationObserver(() => state.textContent === 'Starting' && go(true)).observe(state, { childList: true })); })()";
            self.tab.evaluate::<Value>(watch).await.unwrap();
            if !how.is_empty() {
                again.click().await.unwrap();
            }
        }
        let start = match is_again && how.is_empty() {
            true => "#rerun".to_owned(),
            false => format!("#starts [data-start='{how}']"),
        };
        let start = self.tab.locator(&start);
        start.click().await.unwrap();
        if is_again {
            let starts =
                "Promise.race([starts, new Promise((go) => setTimeout(go, 20000, false))])";
            let has_started: bool = self.tab.evaluate(starts).await.unwrap();
            assert!(has_started, "the new run did not start");
        }
    }

    /// Opens "More" where that is in the form, as it is folded at first (EDT-15).
    pub async fn unfold(&self) {
        let script = "document.querySelectorAll('#form .more').forEach((more) => more.open || more.firstElementChild.click())";
        self.tab.evaluate::<Value>(script).await.unwrap();
    }

    /// Types where the focus is.
    pub async fn write(&self, text: &str) {
        self.tab.keyboard().insert_text(text).await.unwrap();
    }

    /// Chooses something in the menu of the selected step (EDT-17).
    pub async fn act(&self, name: &str) {
        let dots = self.tab.locator("#tree [tabindex='0'] > .menu");
        dots.click().await.unwrap();
        let item = self.tab.locator(&format!("#step-menu [data-act={name}]"));
        item.click().await.unwrap();
    }

    /// Clicks a step while keys are held: 2 for Ctrl, 8 for Shift.
    pub async fn click_with(&self, id: &str, modifiers: u32) {
        let script = "(id) => { const e = [...document.querySelectorAll('#tree > *')].find((e) => e.querySelector('.id').textContent === id); e.scrollIntoView({ block: 'nearest', inline: 'nearest' }); const b = e.getBoundingClientRect(); return [b.left + 90, b.top + b.height / 2]; }";
        let script = format!("({script})('{id}')");
        let (x, y): (f64, f64) = self.tab.evaluate(&script).await.unwrap();
        let options = rado_cdp::ClickOptions {
            modifiers,
            ..Default::default()
        };
        self.tab.mouse().click(x, y, options).await.unwrap();
    }

    /// The ids of all selected steps.
    pub async fn chosen(&self) -> String {
        let script = "[...document.querySelectorAll('#tree [aria-selected=true] .id')].map((e) => e.textContent).join(' ')";
        self.tab.evaluate(script).await.unwrap()
    }

    /// Selects a step by its id, or chooses the tab of a part of the bot.
    pub async fn select(&self, id: &str) {
        if ["Inputs", "Output", "Settings"].contains(&id) {
            let tab = format!("#forms [data-form='/{}']", id.to_lowercase());
            return self.tab.locator(&tab).click().await.unwrap();
        }
        let script = "id => [...document.querySelectorAll('#tree .id')].find(e => e.textContent === id).click()";
        let script = format!("({script})({})", Value::from(id));
        self.tab.evaluate::<Value>(&script).await.unwrap();
    }

    /// Chooses an option in a list once it is there. At once, as the form may be shown anew.
    pub async fn choose(&self, list: &str, option: &str) {
        let script = "(list, option) => { const e = document.querySelector(list); if (![...(e?.options ?? [])].some(({ value }) => value === option)) return false; e.focus(); e.value = option; e.dispatchEvent(new Event('change', { bubbles: true })); return true; }";
        let script = format!("({script})({}, {})", Value::from(list), Value::from(option));
        let start = std::time::Instant::now();
        while !self.tab.evaluate::<bool>(&script).await.unwrap() {
            assert!(start.elapsed().as_secs() < 10, "no {option} in {list}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Sets a control as a person does who types and leaves it.
    pub async fn set(&self, id: &str, value: &str) {
        let script = "(id, value) => { const e = document.getElementById(id); if (!e) throw new Error('no ' + id); e.value = value; e.dispatchEvent(new Event('change')); }";
        let script = format!("({script})({}, {})", Value::from(id), Value::from(value));
        self.tab.evaluate::<Value>(&script).await.unwrap();
    }

    /// The bot in the file, once all changes are saved.
    pub async fn saved(&self) -> Value {
        let saved = self.tab.locator("#saved");
        let is_saved = expect(&saved).with_timeout(Duration::from_secs(20));
        if let Err(error) = is_saved.to_have_text("Saved").await {
            let said = "[...document.querySelectorAll('#problems, #form .wrong-here')].map((e) => e.textContent).join('; ')";
            let said: String = self.tab.evaluate(said).await.unwrap();
            panic!("{error}: {said}");
        }
        // What was changed last may still be on its way.
        tokio::time::sleep(Duration::from_millis(150)).await;
        let written = self.tab.locator("#saved:not([aria-busy])");
        let written = expect(&written).with_timeout(Duration::from_secs(20));
        written.to_have_text("Saved").await.unwrap();
        self.file()
    }

    /// The bot in the file, once the tab of `other`, which has this editor open, saved it.
    pub async fn saved_by(&self, other: &Self) -> Value {
        other.saved().await;
        self.file()
    }

    fn file(&self) -> Value {
        let source = std::fs::read_to_string(&self.file).unwrap();
        let text = match Flow::is_in(&source) {
            true => {
                let folder = self.file.parent().unwrap();
                let flow = Flow::parse(&source, &mut rado_run::bots_in(folder));
                flow.unwrap().flow.to_text()
            }
            false => Bot::parse(&source).unwrap().to_text(),
        };
        assert_eq!(source, text);
        serde_json::from_str(&source).unwrap()
    }
}
