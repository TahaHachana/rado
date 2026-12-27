//! The site in the editor's page (EDT-11).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::{expect, serve};
use open::Open;
use rado_cdp::FilePayload;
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

    /// Clicks on a link. Chrome ignores clicks on a page that it did not draw yet.
    async fn follows(&self, (x, y): (f64, f64), url: &str) {
        let shown = self.tab.locator("#address");
        for _ in 0..5 {
            self.click_at(x, y).await;
            let shown = expect(&shown).with_timeout(Duration::from_secs(2));
            if shown.to_have_value(url).await.is_ok() {
                return;
            }
        }
        panic!("{url} does not show");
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

    let next = format!("{site}/next");
    open.follows((520.0, 10.0), &next).await;
    open.press(&["Alt+ArrowLeft"]).await;
    open.shows_address(&format!("{site}/")).await;
    open.tab.locator("[data-go=forward]").click().await.unwrap();
    open.shows_address(&format!("{site}/next")).await;
    open.tab.locator("[data-go=back]").click().await.unwrap();
    open.shows_address(&format!("{site}/")).await;

    // A link that opens a tab, and back to the first.
    let popup = format!("{site}/popup");
    open.follows((520.0, 60.0), &popup).await;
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
    open.start("to").await;
    open.shows_address(&format!("{site}/next")).await;
    let state = open.tab.locator("#run-state");
    expect(&state)
        .to_contain_text("Paused before title")
        .await
        .unwrap();
    // The keys of the run are still its own.
    open.click_at(50.0, 300.0).await;
    open.press(&["F8"]).await;
    expect(&state)
        .to_contain_text("All steps ran")
        .await
        .unwrap();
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

/// A page that asks for all that Chrome draws outside of it.
const ASKS: &str = "<!doctype html><title>asks</title><body style='margin:0'>
    <style>body > * { position:absolute; left:0; width:200px; height:30px; margin:0 }</style>
    <select id=s><option>red<option>green<option>blue</select>
    <button id=a style='top:50px'>alert</button><button id=c style='top:100px'>confirm</button><button id=p style='top:150px'>prompt</button>
    <input id=f type=file multiple accept='.txt' style='top:200px'><input id=color type=color style='top:250px'>
    <button id=k style='top:300px'>passkey</button>
    <script>
    const say = (text) => document.title = text;
    s.onchange = () => say('chose ' + s.value);
    color.onchange = () => say('colour ' + color.value);
    a.onclick = () => { alert('<b>hi</b>'); say('alerted'); };
    c.onclick = () => say('confirmed ' + confirm('sure?'));
    p.onclick = () => say('prompted ' + prompt('name?', 'nobody'));
    f.onchange = async () => say((await Promise.all([...f.files].map(async (one) => one.name + '=' + await one.text()))).join());
    k.onclick = () => navigator.credentials.get({ publicKey: { challenge: new Uint8Array(8) } }).catch(() => {});
    </script>";

impl Open {
    async fn on(name: &str, page: &str) -> (Self, String) {
        let site = serve(&[("/", 200, page), ("/in", 200, LOGIN)]).await;
        let open = Open::new(name, Some(bot(&site)), IDLE).await;
        open.has("#window", "Chrome is open").await;
        open.goes(&site).await;
        (open, site)
    }

    async fn goes(&self, url: &str) {
        self.tab.locator("#address").fill(url).await.unwrap();
        self.press(&["Enter"]).await;
        self.until("document.getElementById('site-tabs').selectedOptions[0]?.text.length > 0")
            .await;
        // Until there is a picture of it, clicks would land beside it.
        self.until("document.getElementById('picture').width > 300")
            .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    async fn clicks_on(&self, selector: &str) {
        self.tab.locator(selector).click().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_what_chrome_draws_outside_of_the_page_shows() {
    let (open, _) = Open::on("asks", ASKS).await;
    open.is_titled("asks").await;
    // A list, with the mouse and with the keyboard.
    open.click_at(50.0, 15.0).await;
    open.has("#ask option:nth-child(3)", "blue").await;
    open.clicks_on("#ask option:nth-child(3)").await;
    open.is_titled("chose blue").await;
    open.press(&["Space"]).await;
    let list = open.tab.locator("#ask select");
    expect(&list).to_be_visible().await.unwrap();
    open.press(&["ArrowUp"]).await;
    open.is_titled("chose blue").await;
    open.press(&["Enter"]).await;
    open.is_titled("chose green").await;
    open.press(&["Space"]).await;
    expect(&list).to_be_visible().await.unwrap();
    open.press(&["Escape"]).await;
    expect(&open.tab.locator("#ask"))
        .to_be_hidden()
        .await
        .unwrap();

    open.click_at(50.0, 65.0).await;
    open.has("#ask-title", "127.0.0.1 says").await;
    open.has("#ask-text", "<b>hi</b>").await;
    open.press(&["Enter"]).await;
    open.is_titled("alerted").await;
    for (button, said) in [("#ask-yes", "true"), ("#ask-no", "false")] {
        open.click_at(50.0, 115.0).await;
        open.has("#ask-text", "sure?").await;
        open.clicks_on(button).await;
        open.is_titled(&format!("confirmed {said}")).await;
    }
    open.click_at(50.0, 165.0).await;
    let field = open.tab.locator("#ask input");
    expect(&field).to_have_value("nobody").await.unwrap();
    open.write("Ada").await;
    open.press(&["Enter"]).await;
    open.is_titled("prompted Ada").await;

    open.click_at(50.0, 215.0).await;
    expect(&field)
        .to_have_attribute("accept", ".txt")
        .await
        .unwrap();
    // More than one part of it.
    let files = [("a.txt", "one".to_owned()), ("b.txt", "two".to_owned())];
    let files: Vec<_> = files
        .into_iter()
        .map(|(name, text)| FilePayload::new(name, text))
        .collect();
    field.set_input_files(files).await.unwrap();
    open.clicks_on("#ask-yes").await;
    open.is_titled("a.txt=one,b.txt=two").await;

    open.click_at(50.0, 265.0).await;
    expect(&field)
        .to_have_attribute("type", "color")
        .await
        .unwrap();
    let set = "(() => { document.querySelector('#ask input').value = '#00ff00'; return true; })()";
    open.until(set).await;
    open.clicks_on("#ask-yes").await;
    open.is_titled("colour #00ff00").await;

    let unshown = open.tab.locator("#unshown");
    expect(&unshown).to_be_hidden().await.unwrap();
    open.click_at(50.0, 315.0).await;
    expect(&unshown)
        .to_contain_text("The site asks for a passkey, which cannot be shown here.")
        .await
        .unwrap();
    open.end().await;
}

/// Steps cannot wait for a person, so they go as in `rado run`.
#[tokio::test(flavor = "multi_thread")]
async fn edt_11_dialogs_of_steps_are_dismissed() {
    let site = serve(&[("/", 200, ASKS)]).await;
    let mut bot = bot(&site);
    let steps = bot["steps"].as_array_mut().unwrap();
    steps.push(json!({ "id": "ask", "do": "click", "at": "#c" }));
    let open = Open::new("asks-bot", Some(bot), IDLE).await;
    open.has("#window", "Chrome is open").await;
    open.start("").await;
    let state = open.tab.locator("#run-state");
    expect(&state)
        .with_timeout(Duration::from_secs(20))
        .to_contain_text("All steps ran")
        .await
        .unwrap();
    open.is_titled("confirmed false").await;
    // Now a person is there to answer.
    let asked = open.tab.locator("#ask");
    // Clicks do nothing before there is a picture of the new page. None may be answered by itself.
    for _ in 0..20 {
        open.click_at(50.0, 165.0).await;
        let shown = expect(&asked).with_timeout(Duration::from_millis(500));
        if shown.to_be_visible().await.is_ok() {
            break;
        }
        open.is_titled("confirmed false").await;
    }
    expect(&asked).to_be_visible().await.unwrap();
    // The run ends, so nobody is.
    open.tab
        .locator("[data-command=stop]")
        .click()
        .await
        .unwrap();
    expect(&asked).to_be_hidden().await.unwrap();
    expect(&state).to_contain_text("Ended").await.unwrap();
    open.is_titled("prompted null").await;
    open.end().await;
}

/// A login, in all the places where sites keep one.
const LOGIN: &str = "<!doctype html><title>?</title><script>
    if (location.hash === '#login') {
        document.cookie = 'who=ada';
        localStorage.setItem('who', 'ada');
        sessionStorage.setItem('who', 'ada');
    }
    document.title = [document.cookie, localStorage.getItem('who'), sessionStorage.getItem('who')].join();
    </script>";

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_moving_to_a_window_and_back_keeps_the_login() {
    let site = serve(&[("/", 200, ASKS), ("/in", 200, LOGIN)]).await;
    // A window, but without a display.
    let options = SessionOptions {
        args: vec!["--ozone-platform=headless".into()],
        ..Default::default()
    };
    let open = Open::with("moves", Some(bot(&site)), IDLE, options).await;
    open.has("#window", "Chrome is open").await;
    open.goes(&format!("{site}/in#login")).await;
    open.is_titled("who=ada,ada,ada").await;
    open.goes(&format!("{site}/in")).await;
    let (site_, back) = (open.tab.locator("#site"), open.tab.locator("#to-editor"));
    expect(&back).to_be_hidden().await.unwrap();
    for _ in 0..2 {
        open.clicks_on("#to-window").await;
        expect(&back)
            .with_timeout(Duration::from_secs(20))
            .to_be_visible()
            .await
            .unwrap();
        expect(&site_).to_be_hidden().await.unwrap();
        open.has("#window", "Chrome is open").await;
        // Nothing is kept from here, so what comes back was in the window.
        open.clicks_on("#to-editor").await;
        open.is_titled("who=ada,ada,ada").await;
        open.shows_address(&format!("{site}/in")).await;
        expect(&back).to_be_hidden().await.unwrap();
    }
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_without_a_display_the_site_stays() {
    // Chrome does not start with this, but only if it has a window.
    let options = SessionOptions {
        args: vec!["--ozone-platform=none-such".into()],
        ..Default::default()
    };
    let open = Open::with("stays", Some(bot("https://example.com")), IDLE, options).await;
    open.has("#window", "Chrome is open").await;
    open.clicks_on("#to-window").await;
    expect(&open.tab.locator("#problem"))
        .with_timeout(Duration::from_secs(40))
        .to_contain_text("no window can be opened: ")
        .await
        .unwrap();
    open.has("#window", "Chrome is open").await;
    let site = open.tab.locator("#site");
    expect(&site).to_be_visible().await.unwrap();
    open.end().await;
}
