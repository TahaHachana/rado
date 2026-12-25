//! The site in the editor's page (EDT-11).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::{expect, serve};
use open::Open;
use rado_run::SessionOptions;
use serde_json::{Value, json};

const IDLE: Duration = Duration::from_secs(60);

fn bot(url: &str) -> Value {
    json!({ "rado": 1, "name": "live", "steps": [{ "id": "open", "do": "goto", "url": url }] })
}

/// A page of which the look and the title tell what happened.
const PAGE: &str = "<!doctype html><title>start</title><body style='margin:0;height:9000px;font:20px monospace;background:linear-gradient(#fff,#8cf)'>
    <textarea id=t style='position:absolute;left:0;top:0;width:400px;height:100px'></textarea>
    <a href='/next' style='position:absolute;left:500px;top:0'>next page</a>
    <a href='/popup' target=_blank style='position:absolute;left:500px;top:50px'>new tab</a>
    <div id=from draggable=true style='position:absolute;top:200px;width:80px;height:80px;background:red'></div>
    <div id=to style='position:absolute;top:200px;left:300px;width:80px;height:80px;background:blue'></div>
    <script>
    const say = () => document.title = [t.value, scrollY, window.dropped].join('|');
    t.oninput = say; onscroll = say;
    from.ondragstart = (e) => e.dataTransfer.setData('text/plain', 'box');
    to.ondragover = (e) => e.preventDefault();
    to.ondrop = (e) => { e.preventDefault(); window.dropped = e.dataTransfer.getData('text/plain'); say(); };
    </script>";

impl Open {
    /// Where a place in the site is in the editor.
    async fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let script = format!(
            "(() => {{ const c = document.getElementById('picture'), b = c.getBoundingClientRect(), s = b.width / c.width;
                return [b.left + {x} * s, b.top + {y} * s]; }})()"
        );
        self.tab.evaluate(&script).await.unwrap()
    }

    async fn click_at(&self, x: f64, y: f64) {
        let (x, y) = self.at(x, y).await;
        let click = self.tab.mouse().click(x, y, Default::default());
        click.await.unwrap();
    }

    /// Waits until an expression in the editor's page is true.
    async fn until(&self, expression: &str) {
        for _ in 0..200 {
            if self.tab.evaluate::<bool>(expression).await.unwrap() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never true: {expression}");
    }

    async fn shows_address(&self, url: &str) {
        self.until(&format!(
            "document.getElementById('address').value === {url:?}"
        ))
        .await;
    }

    /// Waits for the title of the page that shows.
    async fn is_titled(&self, title: &str) {
        let title = Value::from(title);
        self.until(&format!(
            "(() => {{ const e = document.getElementById('site-tabs'); return e.selectedOptions[0]?.text === {title}; }})()"
        ))
        .await;
    }

    /// Moves the mouse with its button held, which the library has no function for.
    async fn drag_to(&self, (x, y): (f64, f64)) {
        let script = format!(
            "document.getElementById('picture').dispatchEvent(new MouseEvent('mousemove', {{ bubbles: true, buttons: 1, clientX: {x}, clientY: {y} }}))"
        );
        for _ in 0..3 {
            self.tab.evaluate::<bool>(&script).await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn end(self) {
        self.stop.notify_one();
        self.ended().await;
    }
}

async fn site() -> String {
    serve(&[
        ("/", 200, PAGE),
        (
            "/next",
            200,
            "<!doctype html><title>next</title><h1>Next</h1>",
        ),
        (
            "/popup",
            200,
            "<!doctype html><title>popup</title><h1>Popup</h1>",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_a_person_uses_the_site_in_the_editor_alone() {
    let site = site().await;
    let open = Open::new("live", Some(bot(&site)), IDLE).await;
    open.has("#window", "Chrome is open").await;
    open.until("!document.getElementById('picture').hidden")
        .await;
    // Typed as people do.
    let address = open.tab.locator("#address");
    address.fill("file:///etc/passwd").await.unwrap();
    open.press(&["Enter"]).await;
    open.has("#problem", "only http and https URLs are opened, not file:")
        .await;
    address.fill(&site).await.unwrap();
    open.press(&["Enter"]).await;
    open.shows_address(&format!("{site}/")).await;
    open.is_titled("start").await;
    expect(&open.tab.locator("#problem"))
        .to_be_hidden()
        .await
        .unwrap();

    open.click_at(50.0, 50.0).await;
    let keys = open.tab.keyboard();
    keys.type_text("Hi z").await.unwrap();
    open.is_titled("Hi z|0|").await;
    keys.compose("に").await.unwrap();
    keys.compose("にほん").await.unwrap();
    open.is_titled("Hi zにほん|0|").await;
    keys.insert_text("日本").await.unwrap();
    open.is_titled("Hi z日本|0|").await;
    // The site's own undoing, and not that of the bot.
    let chord = |key: &str| {
        let main = if cfg!(target_os = "macos") {
            "Meta"
        } else {
            "Control"
        };
        format!("{main}+{key}")
    };
    keys.press(&chord("a")).await.unwrap();
    keys.press(&chord("x")).await.unwrap();
    open.is_titled("|0|").await;
    for _ in 0..2 {
        keys.press(&chord("v")).await.unwrap();
    }
    open.is_titled("Hi z日本Hi z日本|0|").await;
    keys.press(&chord("a")).await.unwrap();
    keys.press("Backspace").await.unwrap();
    open.is_titled("|0|").await;

    let mouse = open.tab.mouse();
    let (from, to) = (open.at(40.0, 240.0).await, open.at(340.0, 240.0).await);
    mouse.move_to(from.0, from.1, 1).await.unwrap();
    mouse.down(Default::default()).await.unwrap();
    open.drag_to(to).await;
    mouse.move_to(to.0, to.1, 1).await.unwrap();
    mouse.up(Default::default()).await.unwrap();
    open.is_titled("|0|box").await;

    // The wheel turns as far as the picture moves.
    let (left, right) = (open.at(0.0, 0.0).await, open.at(1000.0, 0.0).await);
    mouse.wheel(0.0, right.0 - left.0).await.unwrap();
    open.until("/\\|(999|1000|1001)\\|/.test(document.getElementById('site-tabs').selectedOptions[0]?.text)")
        .await;
    mouse.wheel(0.0, -2000.0).await.unwrap();
    open.is_titled("|0|box").await;

    open.click_at(520.0, 10.0).await;
    open.shows_address(&format!("{site}/next")).await;
    open.press(&["Alt+ArrowLeft"]).await;
    open.shows_address(&format!("{site}/")).await;
    open.tab.locator("[data-go=forward]").click().await.unwrap();
    open.shows_address(&format!("{site}/next")).await;
    open.tab.locator("[data-go=back]").click().await.unwrap();
    open.shows_address(&format!("{site}/")).await;

    // A link that opens a tab, and back to the first.
    open.click_at(520.0, 60.0).await;
    open.shows_address(&format!("{site}/popup")).await;
    let tabs = open.tab.locator("#site-tabs");
    expect(&tabs).to_be_visible().await.unwrap();
    let first = "(() => { const e = document.getElementById('site-tabs'); e.selectedIndex = 0; e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()";
    open.until(first).await;
    open.shows_address(&format!("{site}/")).await;
    open.click_at(50.0, 50.0).await;
    open.write("x").await;
    // The page may be the one from before, with what was dropped.
    open.until("document.getElementById('site-tabs').selectedOptions[0]?.text.startsWith('x|0|')")
        .await;

    // F6 leaves the site, whose keys are not the editor's.
    open.press(&["Delete", "F6"]).await;
    open.until("document.activeElement.closest('#tree') !== null")
        .await;
    assert_eq!(open.saved().await["steps"].as_array().unwrap().len(), 1);

    // Nothing of it is kept.
    assert!(!open.folder.join(".rado").exists());
    open.end().await;
}

/// The page is that of the bot when it pauses, and the bot's own tabs show.
#[tokio::test(flavor = "multi_thread")]
async fn edt_11_the_page_of_the_bot_shows() {
    let site = site().await;
    let mut bot = bot(&site);
    let steps = bot["steps"].as_array_mut().unwrap();
    steps.push(
        json!({ "id": "in", "do": "visit", "url": format!("{site}/next"), "steps": [
        { "id": "title", "do": "reload" } ] }),
    );
    let open = Open::new("live-bot", Some(bot), IDLE).await;
    open.has("#window", "Chrome is open").await;
    open.select("title").await;
    open.tab.locator("[data-start=to]").click().await.unwrap();
    open.shows_address(&format!("{site}/next")).await;
    let state = open.tab.locator("#run-state");
    expect(&state)
        .to_contain_text("Paused before title")
        .await
        .unwrap();
    // The keys of the run are still its own.
    open.click_at(50.0, 300.0).await;
    open.press(&["F8"]).await;
    expect(&state).to_contain_text("At the end").await.unwrap();
    open.shows_address(&format!("{site}/")).await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_a_window_of_its_own_is_not_in_the_editor() {
    // Joining counts as one, and needs no display.
    let options = SessionOptions {
        connect: Some("http://127.0.0.1:1".into()),
        ..Default::default()
    };
    let open = Open::with("live-not", Some(bot("https://example.com")), IDLE, options).await;
    open.has("#window", "Chrome is not open").await;
    let site = open.tab.locator("#site");
    expect(&site).to_be_hidden().await.unwrap();
    open.end().await;
}
