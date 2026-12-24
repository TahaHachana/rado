//! Picking elements in Chrome, and making steps of them (EDT-4, EDT-6).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::process::Stdio;
use std::time::Duration;

use common::{expect, serve};
use open::Open;
use rado_cdp::{Browser, BrowserContext, Page};
use rado_run::SessionOptions;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

const IDLE: Duration = Duration::from_secs(60);

const SHOP: &str = "<!doctype html><title>Shop</title>
<nav><a href=/>Home</a> <a rel=next href='/two'>Next</a></nav>
<label>Your name <input name=who oninput='echo.textContent = this.value'></label> <output id=echo></output>
<select name=size><option>Small<option>Big</select>
<label><input type=checkbox id=agree> I agree</label>
<button type=button onclick='this.textContent = \"Found\"'>Search</button>
<ul><li class=book><b class=title>One</b> <a href=/1>more</a><li class=book><b class=title>Two</b> <a href=/2>more</a>
<li class=book><b class=title>Three</b> <a href=/3>more</a><li class=book><b class=title>Four</b> <a href=/4>more</a></ul>";

/// A Chrome that the editor joins, so that the test can reach its window too.
struct Site {
    open: Open,
    page: Page,
    base: String,
    address: String,
    // They end with it.
    _browser: (Browser, BrowserContext),
    _chrome: Child,
    profile: std::path::PathBuf,
}

/// The site's page in the browser at `address`. Tabs that others opened since are only found anew.
async fn join(address: &str, base: &str) -> ((Browser, BrowserContext), Page) {
    let browser = rado_cdp::connect(address, Default::default())
        .await
        .unwrap();
    let context = browser.default_context(Default::default()).await.unwrap();
    let pages = context.pages();
    let page = pages.into_iter().find(|page| page.url().starts_with(base));
    ((browser, context), page.expect("the site is open"))
}

impl Site {
    async fn new(name: &str, steps: Value) -> Self {
        let pages = [("/", 200, SHOP), ("/two", 200, "<h1>Two</h1>")];
        Self::at(name, &pages, "", steps).await
    }

    /// Opens `path` of a site.
    async fn at(name: &str, pages: &[(&str, u16, &str)], path: &str, steps: Value) -> Self {
        let base = serve(pages).await;
        let options = rado_cdp::LaunchOptions::default();
        let chrome =
            rado_cdp::launch::finder::resolve(None, options.executable_path.as_deref()).unwrap();
        let profile = format!("rado-editor-{name}-{}", std::process::id());
        let profile = std::env::temp_dir().join(profile);
        let mut chrome = Command::new(chrome)
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-sandbox",
            ])
            .arg(format!("--user-data-dir={}", profile.display()))
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut log = BufReader::new(chrome.stderr.take().unwrap()).lines();
        let address = loop {
            let line = log.next_line().await.unwrap().expect("an address");
            if let Some(address) = line.strip_prefix("DevTools listening on ") {
                break address.trim().to_owned();
            }
        };
        tokio::spawn(async move { while let Ok(Some(_)) = log.next_line().await {} });
        let mut all = vec![json!({ "id": "open", "do": "goto", "url": format!("{base}{path}") })];
        all.extend(steps.as_array().unwrap().iter().cloned());
        let mut bot = json!({ "rado": 1, "name": "shop", "steps": all });
        if bot.to_string().contains("extract") {
            bot["output"] = json!({ "t": { "type": "string" } });
        }
        let options = SessionOptions {
            connect: Some(address.clone()),
            ..Default::default()
        };
        let open = Open::with(name, Some(bot), IDLE, options).await;
        open.tab.locator("[data-start='']").click().await.unwrap();
        open.is("At the end").await;
        let (browser, page) = join(&address, &base).await;
        let site = Self {
            open,
            page,
            base,
            address,
            _browser: browser,
            _chrome: chrome,
            profile,
        };
        site.start().await;
        site
    }

    /// Finds the site's page again, since each run has one of its own.
    async fn again(&mut self) {
        (self._browser, self.page) = join(&self.address, &self.base).await;
    }

    /// Turns picking on.
    async fn start(&self) {
        let pick = self.open.tab.locator("#pick");
        pick.click().await.unwrap();
        expect(&pick)
            .to_have_attribute("aria-pressed", "true")
            .await
            .unwrap();
    }

    /// Clicks on an element of the site, and waits until the editor shows it.
    async fn pick(&self, css: &str, selector: &str) {
        let middle = format!(
            "(() => {{ const r = document.querySelector({css:?}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()"
        );
        let (x, y): (f64, f64) = self.page.evaluate(&middle).await.unwrap();
        self.page
            .mouse()
            .click(x, y, Default::default())
            .await
            .unwrap();
        self.open
            .has("#pick-selectors label:first-of-type code", selector)
            .await;
    }

    /// Clicks on an action, and waits until its step was run.
    async fn act(&self, action: &str, id: &str) {
        let button = self
            .open
            .tab
            .locator(&format!("[data-panel=picked] [data-step={action}]"))
            .first();
        button.click().await.unwrap();
        self.open
            .has("#pick-said", &format!("Added {id}, and it worked"))
            .await;
        self.open.has("#tree [aria-selected=true] .id", id).await;
    }

    async fn end(self) {
        self.open.stop.notify_one();
        self.open.ended().await;
        drop(self._chrome);
        // Chrome may still write to it.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let _ = std::fs::remove_dir_all(self.profile);
    }
}

impl Open {
    /// Waits until the state of the run contains `text`.
    async fn is(&self, text: &str) {
        let state = self.tab.locator("#run-state");
        let state = expect(&state).with_timeout(Duration::from_secs(20));
        state.to_contain_text(text).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_4_steps_are_made_of_what_is_picked() {
    let site = Site::new("pick-make", json!([])).await;
    let value = site.open.tab.locator("#pick-value");
    site.pick("[name=who]", "input[name='who']").await;
    value.fill("Ada").await.unwrap();
    site.act("fill", "fill").await;
    let echo = site.page.locator("#echo");
    expect(&echo).to_have_text("Ada").await.unwrap();

    site.pick("select", "select[name='size']").await;
    let chosen = "document.getElementById('pick-value').value = 'Big'";
    site.open.tab.evaluate::<Value>(chosen).await.unwrap();
    site.act("select", "select").await;
    site.pick("#agree", "#agree").await;
    site.act("check", "check").await;
    let state =
        "[document.querySelector('select').value, document.getElementById('agree').checked]";
    let state: Value = site.page.evaluate(state).await.unwrap();
    assert_eq!(state, json!(["Big", true]));

    // Two values make one step, and the names of their fields differ.
    site.pick("button", "button").await;
    site.act("extract", "extract").await;
    site.pick(".book:nth-child(2) a", "a[href='/2']").await;
    let actions = site
        .open
        .tab
        .locator("[data-panel=picked] [data-step=extract]");
    expect(&actions).to_have_count(2).await.unwrap();
    actions.nth(1).click().await.unwrap();
    site.open
        .has("#pick-said", "Added extract, and it worked")
        .await;
    site.pick("button", "button").await;
    site.act("click", "click").await;
    expect(&site.page.locator("button"))
        .to_have_text("Found")
        .await
        .unwrap();

    site.pick(".book .title", "ul > li:nth-of-type(1) > b")
        .await;
    site.act("each", "each").await;
    site.pick("[rel=next]", "a[rel='next']").await;
    let first = site
        .open
        .tab
        .locator("[data-panel=picked] [data-step]")
        .first();
    expect(&first)
        .to_have_text("Go through the pages with it")
        .await
        .unwrap();
    site.act("paginate", "paginate").await;
    expect(&site.page.locator("h1"))
        .to_have_text("Two")
        .await
        .unwrap();

    let bot = site.open.saved().await;
    let mut steps = bot["steps"].as_array().unwrap().clone();
    steps.remove(0);
    assert_eq!(
        Value::from(steps),
        json!([
            { "id": "fill", "do": "fill", "at": "input[name='who']", "value": "Ada" },
            { "id": "select", "do": "select", "at": "select[name='size']", "option": "Big" },
            { "id": "check", "do": "check", "at": "#agree" },
            { "id": "extract", "do": "extract", "fields": {
                "search": { "at": "button" },
                "more": { "at": "a[href='/2']", "get": "attr:href" },
            } },
            { "id": "click", "do": "click", "at": "button" },
            { "id": "each", "do": "each", "at": "li.book", "steps": [
                { "id": "extract-2", "do": "extract", "fields": { "title": { "at": "b.title" } } },
            ] },
            { "id": "paginate", "do": "paginate", "next": "a[rel='next']", "steps": [] },
        ])
    );
    let types = json!({ "search": { "type": "string" }, "more": { "type": "url" }, "title": { "type": "string" } });
    assert_eq!(bot["output"], types);
    // They are not run again when it goes on, but they are when it starts.
    let calls = "performance.getEntriesByType('navigation').length + document.querySelectorAll('h1').length";
    assert_eq!(site.page.evaluate::<usize>(calls).await.unwrap(), 2);
    let since = std::time::Instant::now();
    site.open
        .tab
        .locator("[data-command=continue]")
        .click()
        .await
        .unwrap();
    site.open.is("Ended (0 rows").await;
    assert!(since.elapsed() < Duration::from_secs(3));
    // The bot runs from the start.
    site.open
        .tab
        .locator("[data-start='']")
        .click()
        .await
        .unwrap();
    site.open.is("At the end").await;
    site.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_6_a_selector_shows_what_it_matches_as_it_is_typed() {
    let steps = json!([{ "id": "all", "do": "each", "at": ".book", "steps": [{ "id": "in", "do": "extract", "fields": { "t": { "at": ".wrong" } }, "timeout": 100 }] }]);
    let mut steps = steps.as_array().unwrap().clone();
    steps[0]["max"] = 1.into();
    steps[0]["steps"][0]["onError"] = "continue".into();
    let mut site = Site::new("pick-type", steps.into()).await;
    let open = &site.open;
    open.select("all").await;
    let field = open.tab.locator("[id='in:steps[1].at']");
    field.click().await.unwrap();
    open.has("#form .matches", "Matches 4 here").await;
    open.press(&["End"]).await;
    open.write(" .title").await;
    open.has("#form .matches", "Matches 4 here").await;
    open.write(":eq(1").await;
    let shown = open.tab.locator("#form .matches");
    expect(&shown).to_contain_text("steps").await.unwrap();
    open.write(")").await;
    open.has("#form .matches", "Matches 1 here").await;
    // It is outlined, and nothing of that is in the document.
    let outlined = "document.querySelector('.book:nth-child(2) .title').getAnimations().length";
    assert_eq!(site.page.evaluate::<usize>(outlined).await.unwrap(), 1);
    open.write("x").await;
    open.press(&["Control+a"]).await;
    open.write("li.book").await;
    open.has("#form .matches", "Matches 4 here").await;
    open.press(&["Enter"]).await;
    assert_eq!(open.saved().await["steps"][1]["at"], "li.book");

    // What was picked goes in a step that is there.
    let start = open.tab.locator("[data-start=to]");
    open.select("in").await;
    start.click().await.unwrap();
    open.is("Paused before in in all[0]").await;
    site.again().await;
    let open = &site.open;
    site.start().await;
    site.pick(".book .title", "b.title").await;
    let second = open
        .tab
        .locator("#pick-selectors label:nth-of-type(2) input");
    second.click().await.unwrap();
    open.has("#pick-said", "Matches 1 here").await;
    open.tab.locator("#pick-use").click().await.unwrap();
    open.has("#pick-said", "The selected step has no selector of its own")
        .await;
    open.select("all").await;
    open.tab.locator("#pick-use").click().await.unwrap();
    open.has("#pick-said", "It is the selector of all now")
        .await;
    // With the keyboard, and not once the run goes on.
    open.press(&["F9"]).await;
    let pick = open.tab.locator("#pick");
    expect(&pick)
        .to_have_attribute("aria-pressed", "false")
        .await
        .unwrap();
    open.press(&["F9"]).await;
    expect(&pick)
        .to_have_attribute("aria-pressed", "true")
        .await
        .unwrap();
    open.press(&["F8"]).await;
    open.is("At the end").await;
    expect(&pick)
        .to_have_attribute("aria-pressed", "false")
        .await
        .unwrap();
    site.end().await;
}

/// Card 43's aim: one click and the proposed fields give the right rows.
#[tokio::test(flavor = "multi_thread")]
async fn edt_5_one_click_extracts_the_example_pages() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pages");
    let files = std::fs::read_dir(folder).unwrap().map(|file| {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        (format!("/{name}"), std::fs::read_to_string(path).unwrap())
    });
    let files: Vec<_> = files.collect();
    let pages: Vec<_> = files
        .iter()
        .map(|(path, body)| (&**path, 200, &**body))
        .collect();
    let country = |name: &str, capital: &str, population: u32, languages: &[&str], id: &str| json!({ "name": name, "link": format!("/table.html#{id}"), "capital": capital, "population": population, "languages": languages });
    let story =
        |i: u32| json!({ "title": format!("Story {i}"), "date": format!("2026-12-{}", 25 - i) });
    let cases = [
        (
            "table",
            "tr:nth-child(2) td:nth-child(2)",
            vec![
                country(
                    "Switzerland",
                    "Bern",
                    9_050_000,
                    &["German", "French", "Italian", "Romansh"],
                    "ch",
                ),
                country("Iceland", "Reykjavík", 390_000, &["Icelandic"], "is"),
                country("Nauru", "", 12_000, &["Nauruan", "English"], "nr"),
            ],
        ),
        (
            "products",
            ".product h2",
            vec![
                json!({ "title": "Lamp", "link": "/product-1.html" }),
                json!({ "title": "Chair", "link": "/product-2.html" }),
                json!({ "title": "Clock", "link": "/product-3.html" }),
            ],
        ),
        (
            "quotes-1",
            "cite",
            vec![
                json!({ "text": "Well begun is half done.", "author": "Aristotle" }),
                json!({ "text": "Simplicity is the ultimate sophistication.", "author": "Unknown" }),
            ],
        ),
        (
            "load-more",
            "#news li:nth-child(2) time",
            vec![story(1), story(2), story(3)],
        ),
    ];
    let run = async |(page, css, expected): (&str, &str, Vec<Value>)| {
        let path = format!("/{page}.html");
        let site = Site::at(&format!("list-{page}"), &pages, &path, json!([])).await;
        let first = site.page.locator(css).first();
        expect(&first).to_be_visible().await.unwrap();
        let middle = first.bounding_box().await.unwrap().unwrap().center();
        site.page
            .mouse()
            .click(middle.0, middle.1, Default::default())
            .await
            .unwrap();
        let list = site.open.tab.locator("[data-list]").first();
        list.click().await.unwrap();
        site.open.tab.locator("#pick-build").click().await.unwrap();
        site.open
            .has("#pick-said", "Added each, and it worked")
            .await;
        let mut rows = Vec::new();
        for _ in 0..50 {
            let runs = std::fs::read_dir(site.open.folder.join(".rado/runs")).unwrap();
            let run = runs.last().unwrap().unwrap().path();
            let text = std::fs::read_to_string(run.join("rows.jsonl")).unwrap();
            rows = text
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .collect();
            if rows.len() == expected.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let rows = Value::from(rows).to_string().replace(&site.base, "");
        assert_eq!(
            serde_json::from_str::<Value>(&rows).unwrap(),
            Value::from(expected),
            "{page}"
        );
        site.open.saved().await;
        site.end().await;
    };
    futures::future::join_all(cases.map(run)).await;
}
