//! The editor's page in Chrome (section 8 of the spec).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::expect;
use rado_bot::Bot;
use rado_cdp::Page;
use rado_editor::Editor;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// The editor open in a tab.
struct Open {
    tab: Page,
    address: String,
    file: PathBuf,
    stop: Arc<Notify>,
    served: JoinHandle<Result<(), String>>,
}

impl Open {
    async fn new(name: &str, bot: Option<Value>, idle: Duration) -> Self {
        let file = format!("rado-editor-{name}-{}.json", std::process::id());
        let file = std::env::temp_dir().join(file);
        let _ = std::fs::remove_file(&file);
        let bot = bot.map(|bot| Bot::parse(&bot.to_string()).unwrap());
        let editor = Editor::new(file.clone(), bot).await.unwrap();
        let address = editor.address();
        let stop = Arc::new(Notify::new());
        let stopped = stop.clone();
        let served = tokio::spawn(async move {
            let stop = async move { stopped.notified().await };
            editor.serve(&Default::default(), idle, stop).await
        });
        let tab = common::page().await.unwrap();
        tab.goto(&address).await.unwrap();
        Self {
            tab,
            address,
            file,
            stop,
            served,
        }
    }

    async fn has(&self, selector: &str, text: &str) {
        let shown = self.tab.locator(selector);
        let shown = expect(&shown).with_timeout(Duration::from_secs(20));
        shown.to_have_text(text).await.unwrap();
    }

    async fn ended(self) {
        let served = tokio::time::timeout(Duration::from_secs(10), self.served).await;
        served.expect("the editor ends").unwrap().unwrap();
        let _ = std::fs::remove_file(self.file);
    }
}

const IDLE: Duration = Duration::from_secs(60);

#[tokio::test(flavor = "multi_thread")]
async fn edt_1_the_editor_shows_the_bot() {
    let evil = "<img src=x onerror=\"document.title='evil'\">";
    let bot = json!({
        "rado": 1, "name": evil, "steps": [
            { "id": "open", "do": "goto", "url": "https://example.com" },
            { "id": "items", "do": "each", "at": "li", "steps": [
                { "id": "check", "do": "if", "when": { "exists": "b" },
                  "steps": [{ "id": "a", "do": "stop" }], "else": [{ "id": "b", "do": "reload" }] } ] },
        ],
    });
    let open = Open::new("shows", Some(bot), IDLE).await;
    open.has("#name", evil).await;
    open.has("#window", "Chrome is open").await;
    open.has("#steps > ol > li:nth-child(1) .step", "goto open")
        .await;
    let nested = "#steps > ol > li:nth-child(2) > ol > li > ol";
    open.has(&format!("{nested}:nth-of-type(1)"), "stop a")
        .await;
    open.has(&format!("{nested}:nth-of-type(2)"), "reload b")
        .await;
    assert_eq!(open.tab.title().await.unwrap(), format!("{evil} - rado"));
    let file = open.file.display().to_string();
    open.has("#file", &file).await;

    // An address without the token shows nothing of it.
    let (without, _) = open.address.split_once('#').unwrap();
    for address in [without.to_owned(), format!("{without}#{}", "0".repeat(32))] {
        let tab = common::page().await.unwrap();
        tab.goto(&address).await.unwrap();
        let problem = tab.locator("#problem");
        expect(&problem).to_be_visible().await.unwrap();
        expect(&tab.locator("#bot")).to_be_hidden().await.unwrap();
        expect(&tab.locator("#name"))
            .to_have_text("rado")
            .await
            .unwrap();
    }

    open.stop.notify_one();
    let problem = "Not connected: rado edit has ended, or this address is of an earlier one.";
    open.has("#problem", problem).await;
    open.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_1_a_new_bot_is_started() {
    let open = Open::new("new", None, IDLE).await;
    let name = open.tab.locator("[name=name]");
    name.fill("shop").await.unwrap();
    let url = open.tab.locator("[name=url]");
    url.fill("not a page").await.unwrap();
    open.tab.locator("#create button").click().await.unwrap();
    expect(&open.tab.locator("#problem"))
        .to_have_text("\"https://not a page\" is not the address of a page")
        .await
        .unwrap();
    assert!(!open.file.exists());

    url.fill("example.com/shop").await.unwrap();
    open.tab.locator("#create button").click().await.unwrap();
    open.has("#name", "shop").await;
    expect(&open.tab.locator("#create"))
        .to_be_hidden()
        .await
        .unwrap();
    open.has("#window", "Chrome is open").await;
    let written = std::fs::read_to_string(&open.file).unwrap();
    let bot = Bot::parse(&written).unwrap();
    assert_eq!(written, bot.to_text());
    let step = json!({ "id": "open", "do": "goto", "url": "https://example.com/shop" });
    assert_eq!(bot.to_json()["steps"], json!([step]));
    open.stop.notify_one();
    open.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_1_a_file_that_appears_meanwhile_is_not_replaced() {
    let open = Open::new("meanwhile", None, IDLE).await;
    std::fs::write(&open.file, "mine").unwrap();
    open.tab.locator("[name=name]").fill("a").await.unwrap();
    open.tab
        .locator("[name=url]")
        .fill("example.com")
        .await
        .unwrap();
    open.tab.locator("#create button").click().await.unwrap();
    expect(&open.tab.locator("#problem"))
        .to_contain_text("cannot write")
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&open.file).unwrap(), "mine");
    open.stop.notify_one();
    open.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_1_it_ends_after_its_last_tab() {
    let bot = json!({
        "rado": 1, "name": "a", "steps": [],
        "inputs": { "city": { "type": "string", "required": true } },
        "settings": { "userAgent": "{{city}}" },
    });
    let open = Open::new("ends", Some(bot), Duration::from_secs(2)).await;
    // The window needs a value.
    open.has("#window", "Chrome is not open").await;
    expect(&open.tab.locator("#problem"))
        .to_contain_text("city")
        .await
        .unwrap();
    expect(&open.tab.locator("#open-window"))
        .to_be_visible()
        .await
        .unwrap();
    // Loading it again closes it for a moment only.
    open.tab.reload().await.unwrap();
    open.has("#name", "a").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!open.served.is_finished());
    open.tab.close().await.unwrap();
    open.ended().await;
}
