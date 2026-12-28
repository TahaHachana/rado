//! The editor's page in Chrome (section 8 of the spec).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::expect;
use open::Open;
use rado_bot::Bot;
use serde_json::json;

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
    open.has_chrome().await;
    let rows = [
        "goto open https://example.com",
        "▾each items li",
        "▾if check b exists",
        // The graph has a word for each branch.
        if open::is_graph() {
            "thenstop a"
        } else {
            "stop a"
        },
        "elsereload b",
    ];
    for (i, row) in rows.iter().enumerate() {
        let item = format!("#tree > :nth-child({})", i + 1);
        open.has(&item, row).await;
    }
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
    let stem = open.file.file_stem().unwrap().to_str().unwrap();
    expect(&name).to_have_value(stem).await.unwrap();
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
    open.has_chrome().await;
    let written = std::fs::read_to_string(&open.file).unwrap();
    let bot = Bot::parse(&written).unwrap();
    assert_eq!(written, bot.to_text());
    let step = json!({ "id": "open", "do": "goto", "url": "https://example.com/shop" });
    assert_eq!(bot.to_json()["steps"], json!([step]));
    open.stop.notify_one();
    open.ended().await;
}

/// A server on this computer seldom has https. An address that is missing is said before the run (BOT-4).
#[tokio::test(flavor = "multi_thread")]
async fn edt_1_a_page_on_this_computer_is_opened() {
    let site = common::serve(&[("/", 200, "<title>here</title>")]).await;
    let port = site.rsplit(':').next().unwrap();
    let open = Open::new("new-here", None, IDLE).await;
    let fill = async |name: &str, text: &str| {
        let field = open.tab.locator(&format!("#create [name={name}]"));
        field.fill(text).await.unwrap();
    };
    fill("name", "here").await;
    fill("url", &format!("localhost:{port}/")).await;
    open.tab.locator("#create button").click().await.unwrap();
    open.has("#name", "here").await;
    let bot = open.saved().await;
    let url = format!("http://localhost:{port}/");
    assert_eq!(bot["steps"][0]["url"], url);
    open.start("").await;
    let state = open.tab.locator("#run-state");
    let state = expect(&state).with_timeout(Duration::from_secs(20));
    state.to_contain_text("All steps ran").await.unwrap();

    open.set("in:steps[0].url", "").await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.has(
        "#form [data-path='steps[0].url'] .wrong-here",
        "an address cannot be empty",
    )
    .await;
    open.set("in:steps[0].url", &url).await;
    open.saved().await;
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
