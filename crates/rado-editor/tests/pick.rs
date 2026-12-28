//! Picking elements in Chrome, and making steps of them (EDT-4, EDT-6).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::process::Stdio;
use std::time::Duration;

use common::{expect, serve};
use open::Open;
use rado_bot::Bot;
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

async fn join_all(address: &str) -> (Browser, BrowserContext) {
    let browser = rado_cdp::connect(address, Default::default());
    let browser = browser.await.unwrap();
    let context = browser.default_context(Default::default()).await.unwrap();
    (browser, context)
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
        Self::with(name, pages, path, Some(steps)).await
    }

    /// Makes a new bot with the page's form if there are no `steps`.
    async fn with(
        name: &str,
        pages: &[(&str, u16, &str)],
        path: &str,
        steps: Option<Value>,
    ) -> Self {
        Self::until(name, pages, path, steps, "All steps ran").await
    }

    /// With steps that fail.
    async fn failing(name: &str, pages: &[(&str, u16, &str)], steps: Value) -> Self {
        Self::until(name, pages, "/", Some(steps), "Failed at").await
    }

    async fn until(
        name: &str,
        pages: &[(&str, u16, &str)],
        path: &str,
        steps: Option<Value>,
        state: &str,
    ) -> Self {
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
        let is_new = steps.is_none();
        let steps = steps.unwrap_or_else(|| json!([]));
        all.extend(steps.as_array().unwrap().iter().cloned());
        let mut bot = json!({ "rado": 1, "name": "shop", "steps": all });
        if bot.to_string().contains("extract") {
            bot["output"] = json!({ "t": { "type": "string" } });
        }
        let options = SessionOptions {
            connect: Some(address.clone()),
            ..Default::default()
        };
        let open = Open::with(name, (!is_new).then_some(bot), IDLE, options).await;
        if is_new {
            let field = |name: &str| open.tab.locator(&format!("#create [name={name}]"));
            field("name").fill("shop").await.unwrap();
            field("url").fill(&format!("{base}{path}")).await.unwrap();
            open.tab.locator("#create button").click().await.unwrap();
        }
        open.tab
            .locator("#starts [data-start='']")
            .click()
            .await
            .unwrap();
        open.is(state).await;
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

    /// Finds the site's tab whose address contains `part`, once it is there.
    async fn tab(&mut self, part: &str) {
        for _ in 0..100 {
            let (browser, context) = &self._browser;
            let _ = browser;
            let page = context
                .pages()
                .into_iter()
                .find(|page| page.url().contains(part));
            if let Some(page) = page {
                self.page = page;
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            self._browser = join_all(&self.address).await;
        }
        panic!("no tab with {part}");
    }

    async fn click(&self, selector: &str) {
        let button = self.open.tab.locator(selector).first();
        button.click().await.unwrap();
    }

    /// Clicks on an element of the site, whatever its selector.
    async fn point(&self, css: &str) {
        let element = self.page.locator(css).first();
        expect(&element).to_be_visible().await.unwrap();
        let (x, y) = element.bounding_box().await.unwrap().unwrap().center();
        let mouse = self.page.mouse();
        mouse.click(x, y, Default::default()).await.unwrap();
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
    site.click("[data-panel=picked] [data-step=paginate]").await;
    let said = "Added paginate, and it worked. It has no steps yet: put those into it that are for every page";
    site.open.has("#pick-said", said).await;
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
            { "id": "paginate", "do": "paginate", "next": "a[rel='next']", "steps": [] },
        ])
    );
    let types = json!({ "search": { "type": "string" }, "more": { "type": "url" } });
    assert_eq!(bot["output"], types);
    // This run has nothing left to run, but the next one runs them.
    let calls = "performance.getEntriesByType('navigation').length + document.querySelectorAll('h1').length";
    assert_eq!(site.page.evaluate::<usize>(calls).await.unwrap(), 2);
    site.open.is("All steps ran").await;
    let since = std::time::Instant::now();
    site.open
        .tab
        .locator("[data-command=stop]")
        .click()
        .await
        .unwrap();
    site.open.is("Ended (0 rows").await;
    assert!(since.elapsed() < Duration::from_secs(3));
    // The bot runs from the start.
    site.open
        .tab
        .locator("#starts [data-start='']")
        .click()
        .await
        .unwrap();
    site.open.is("All steps ran").await;
    site.end().await;
}

/// A list that was extracted gives the rows of all pages, without moving any step by hand.
#[tokio::test(flavor = "multi_thread")]
async fn edt_4_a_list_goes_into_the_pages() {
    let two = SHOP
        .replace("rel=next", "hidden")
        .replace(">One<", ">Five<");
    let pages = [("/", 200, SHOP), ("/two", 200, &two)];
    let site = Site::at("pick-pages", &pages, "/", json!([])).await;
    site.point(".book .title").await;
    site.click("[data-list]").await;
    site.click("#pick-build").await;
    let said = "Added each, and it worked";
    site.open.has("#pick-said", said).await;
    site.pick("[rel=next]", "a[rel='next']").await;
    site.click("[data-panel=picked] [data-step=paginate]").await;
    let said = "Put each into paginate, so that it runs on every page. Run the bot again to get all rows. \"max\" says of how many pages at most";
    site.open.has("#pick-said", said).await;
    let bot = site.open.saved().await;
    assert_eq!(bot["steps"].as_array().unwrap().len(), 2, "{bot:#}");
    assert_eq!(bot["steps"][1]["next"], "a[rel='next']");
    assert_eq!(bot["steps"][1]["steps"][0]["id"], "each");

    site.open.start("").await;
    site.open.is("All steps ran").await;
    let rows = site.open.tab.locator("#rows tbody tr");
    expect(&rows).to_have_count(8).await.unwrap();
    // Both at once.
    site.click("[data-act=undo]").await;
    let bot = site.open.saved().await;
    assert_eq!(bot["steps"][1]["id"], "each", "{bot:#}");
    site.end().await;
}

/// A bot that opens the page of each item is made first, and its pages are added when it is back at the list.
#[tokio::test(flavor = "multi_thread")]
async fn edt_4_a_list_before_the_run_goes_into_the_pages() {
    let inner = json!([
        { "id": "read", "do": "extract", "fields": { "t": { "at": ".title" } } },
        { "id": "emit", "do": "emit" },
    ]);
    let each = json!([{ "id": "each", "do": "each", "at": ".book", "steps": inner }]);
    let mut site = Site::new("pick-pages-before", each).await;
    site.open.select("each").await;
    site.open.start("to").await;
    site.open.is("Paused before each").await;
    site.again().await;
    site.start().await;
    site.pick("[rel=next]", "a[rel='next']").await;
    site.click("[data-panel=picked] [data-step=paginate]").await;
    let said = "Put each into paginate, so that it runs on every page.";
    let words = site.open.tab.locator("#pick-said");
    expect(&words).to_contain_text(said).await.unwrap();
    let bot = site.open.saved().await;
    let steps = bot["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{bot:#}");
    assert_eq!(steps[1]["steps"][0]["id"], "each", "{bot:#}");
    site.end().await;
}

/// What fails after the person looked elsewhere is still said.
#[tokio::test(flavor = "multi_thread")]
async fn edt_4_a_picked_step_that_fails_is_said_elsewhere_too() {
    let site = Site::new("pick-fails", json!([])).await;
    site.pick("button", "button").await;
    let gone = "document.querySelector('button').remove()";
    site.page.evaluate::<()>(gone).await.unwrap();
    site.click("[data-panel=picked] [data-step=extract]").await;
    site.click("#views [data-view=rows]").await;
    let problem = site.open.tab.locator("#problem");
    expect(&problem)
        .with_timeout(Duration::from_secs(20))
        .to_contain_text("Added extract, but it failed: ")
        .await
        .unwrap();
    site.end().await;
}

/// The row has the field under its old name, so nothing can be run until the bot starts again.
#[tokio::test(flavor = "multi_thread")]
async fn edt_4_after_a_field_was_renamed_the_run_starts_again() {
    let site = Site::new("pick-renamed", json!([])).await;
    site.pick("button", "button").await;
    site.act("extract", "extract").await;
    let name = "[id='name:steps[1].fields.search']";
    let field = site.open.tab.locator(name);
    field.fill("found").await.unwrap();
    site.open.press(&["Enter"]).await;
    site.open.is("since the field \"search\" is gone").await;
    site.pick("[name=who]", "input[name='who']").await;
    site.click("[data-panel=picked] [data-step=extract]").await;
    let said = "Added extract. It was not run, since the field \"search\" is gone: run the bot again to get here";
    site.open.has("#pick-said", said).await;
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
    open.select("in").await;
    open.start("to").await;
    open.is("Paused before in in all[0]").await;
    site.again().await;
    let open = &site.open;
    site.start().await;
    site.pick(".book .title", "b.title").await;
    site.click("#pick-more > summary").await;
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
    open.is("All steps ran").await;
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

/// The aim of milestone 4: the list/detail bot, from nothing, with what the page offers and no
/// JSON (EDT-3, EDT-4, EDT-5, DBG-8).
#[tokio::test(flavor = "multi_thread")]
async fn edt_3_the_list_detail_bot_is_made_without_json() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pages");
    let read = |name: &str| std::fs::read_to_string(format!("{folder}/{name}.html")).unwrap();
    let names = ["products", "product-1", "product-2", "product-3"];
    let files = names.map(|name| (format!("/{name}.html"), read(name)));
    let pages: Vec<_> = files
        .iter()
        .map(|(path, body)| (&**path, 200, &**body))
        .collect();
    let mut site = Site::with("accept", &pages, "/products.html", None).await;

    // The list, with one field of it.
    site.point(".product h2").await;
    site.click("[data-list]").await;
    let name = site
        .open
        .tab
        .locator("#pick-fields [aria-label=Name]")
        .first();
    expect(&name).to_have_value("title").await.unwrap();
    name.fill("name").await.unwrap();
    let all = site.open.tab.locator("[aria-label='Keep all']");
    all.click().await.unwrap();
    let kept = "document.querySelectorAll('#pick-fields td [type=checkbox]:checked').length";
    if all.is_checked().await.unwrap() {
        all.click().await.unwrap();
    }
    assert_eq!(site.open.tab.evaluate::<usize>(kept).await.unwrap(), 0);
    site.click("[aria-label='Keep title']").await;
    site.click("#pick-build").await;
    site.open
        .has("#pick-said", "Added each, and it worked")
        .await;

    // Into the page of the first.
    site.open.select("emit").await;
    site.open.start("to").await;
    site.open.is("Paused before emit in each[0]").await;
    site.tab("products.html").await;
    site.start().await;
    site.point(".product a").await;
    site.click("[data-step=visit]").await;
    site.open.is("Paused inside visit in each[0]").await;
    site.tab("product-1.html").await;
    site.start().await;
    // Nothing is offered for the page before.
    let picked = site.open.tab.locator("#pick-selectors code").first();
    expect(&picked).to_have_count(0).await.unwrap();
    site.point(".price").await;
    expect(&picked).to_have_text("p.price").await.unwrap();
    site.click("[data-step=extract]").await;
    site.open
        .has("#pick-said", "Added extract-2, and it worked")
        .await;
    site.point(".description").await;
    expect(&picked).to_have_text("p.description").await.unwrap();
    site.click("[data-step=extract]").await;
    expect(&site.open.tab.locator("#pick-selectors code").first())
        .to_have_text("p.description")
        .await
        .unwrap();
    site.open
        .has("#pick-said", "Added extract-2, and it worked")
        .await;
    site.point(".variants li").await;
    site.click("[data-list]").await;
    let into = site.open.tab.locator("#pick-into");
    expect(&into).to_have_value("variants").await.unwrap();
    site.click("#pick-build").await;
    site.open
        .has("#pick-said", "Added each-2, and it worked")
        .await;

    // It goes on where it is, until a product lacks something. That is mended on the spot.
    site.click("[data-command=continue]").await;
    site.open.is("Failed at extract-2 in each[2]").await;
    site.open
        .is("If only some have description, tick optional for it and retry")
        .await;
    site.click("[id$='fields.description.optional']").await;
    site.click("[data-command=retry]").await;
    site.open.is("Paused before each-2 in each[2]").await;
    let each = "in:steps[1].steps[1].steps[1]";
    site.open.set(&format!("{each}.timeout"), "200").await;
    site.open.set(&format!("{each}.onError"), "continue").await;
    site.click("[data-command=continue]").await;
    site.open.is("All steps ran").await;

    // The whole bot, from the start.
    site.click("[data-command=stop]").await;
    site.open.is("Ended (3 rows").await;
    site.open.start("").await;
    site.open.is("All steps ran").await;
    site.click("[data-command=stop]").await;
    site.open.is("Ended (3 rows").await;
    site.open.saved().await;
    let runs = std::fs::read_dir(site.open.folder.join(".rado/runs")).unwrap();
    let mut runs: Vec<_> = runs.map(|run| run.unwrap().path()).collect();
    runs.sort();
    let rows = std::fs::read_to_string(runs.last().unwrap().join("rows.jsonl")).unwrap();
    let rows: Vec<Value> = rows
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        Value::from(rows),
        json!([
            { "name": "Lamp", "price": 49.0, "description": "A lamp for the desk.", "variants": [{ "text": "White" }, { "text": "Black" }] },
            { "name": "Chair", "price": 120.5, "description": "Sits four hours without a creak.", "variants": [{ "text": "Oak" }] },
            { "name": "Clock", "price": 18.0, "description": null, "variants": null },
        ])
    );
    site.end().await;
}

const PRODUCTS: &str = "<!doctype html><title>Products</title>
<ul><li class=product><h2>Lamp</h2><img src=/lamp.svg width=80 height=40></li>
<li class=product><h2>Chair</h2><img src=/chair.svg width=80 height=40></li>
<li class=product><h2>Clock</h2><img src=/clock.svg width=80 height=40></li></ul>";

const PICTURE: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='20'><rect width='30' height='20'/></svg>";

/// The names of the files of the last run, in their order.
async fn files(open: &Open) -> Vec<String> {
    let names = "[...document.querySelectorAll('#files button')].map((b) => b.textContent)";
    open.tab.evaluate(names).await.unwrap()
}

/// Card 71's aim: a bot that saves the picture of each product, by buttons alone.
#[tokio::test(flavor = "multi_thread")]
async fn edt_18_the_picture_of_each_product_is_saved() {
    let pages = [
        ("/", 200, PRODUCTS),
        ("/lamp.svg", 200, PICTURE),
        ("/chair.svg", 200, PICTURE),
        ("/clock.svg", 200, PICTURE),
    ];
    let site = Site::at("pick-pictures", &pages, "", json!([])).await;
    let open = &site.open;
    expect(&open.tab.locator("#saved-files"))
        .to_be_hidden()
        .await
        .unwrap();
    site.pick("img", "ul > li:nth-of-type(1) > img").await;
    let titles = "[...document.querySelectorAll('[data-panel=picked] [data-step]')].map((b) => b.textContent)";
    let titles: Vec<String> = open.tab.evaluate(titles).await.unwrap();
    assert_eq!(titles[0], "Save the picture");
    assert_eq!(titles.last().unwrap(), "Remove it from the page");
    assert!(
        titles.contains(&"Save the picture of each of the 3 items".to_owned()),
        "{titles:?}"
    );

    // With the name beside it: the picture is a file rather than an address.
    site.click("[data-list]").await;
    let choose = "(() => { const s = [...document.querySelectorAll('#pick-fields select')].find((s) => [...s.options].some((o) => o.value === 'file')); s.value = 'file'; })()";
    open.tab.evaluate::<Value>(choose).await.unwrap();
    site.click("#pick-build").await;
    open.has("#pick-said", "Added each, and it worked").await;
    let bot = open.saved().await;
    assert_eq!(
        bot["steps"][1],
        json!({ "id": "each", "do": "each", "at": "li.product", "steps": [
            { "id": "extract", "do": "extract", "fields": { "title": { "at": "h2" } } },
            { "id": "download", "do": "download", "at": "img", "to": "row.image" },
            { "id": "emit", "do": "emit" },
        ] })
    );
    assert_eq!(
        bot["output"],
        json!({ "title": { "type": "string" }, "image": { "type": "file" } })
    );

    open.start("").await;
    open.is("All steps ran").await;
    open.has("[data-view=rows]", "Rows (3)").await;
    open.has("#saved-files", "3 files").await;
    site.click("#saved-files").await;
    open.has("[data-view=files]", "Files (3)").await;
    assert_eq!(files(open).await, ["lamp.svg", "chair.svg", "clock.svg"]);
    site.click("#files button").await;
    let is_drawn = "(async () => { for (let i = 0; i < 100; i++) { const [image] = document.querySelectorAll('#file-shown img'); if (image?.naturalWidth) return image.naturalWidth; await new Promise((go) => setTimeout(go, 50)); } })()";
    assert_eq!(open.tab.evaluate::<Value>(is_drawn).await.unwrap(), 30);
    // It is where the page says.
    let at = "document.querySelector('#file-shown code').textContent";
    let at: String = open.tab.evaluate(at).await.unwrap();
    assert_eq!(std::fs::read_to_string(at).unwrap(), PICTURE);
    site.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_18_more_steps_fit_what_is_picked() {
    let page = "<!doctype html><div id=banner>Buy now</div><a href=/list.csv>Prices</a>
        <a href=/other>Other</a><p><input type=file name=photo></p><p id=size>none</p>
        <select onchange='size.textContent = this.value'><option value=''>Choose<option>Small<option>Big</select>";
    let pages = [("/", 200, page), ("/list.csv", 200, "a,b")];
    let mut site = Site::at("pick-more", &pages, "", json!([])).await;
    let offers = async |site: &Site, step: &str, count: usize| {
        let selector = format!("[data-panel=picked] [data-step={step}]");
        let offered = site.open.tab.locator(&selector);
        expect(&offered).to_have_count(count).await.unwrap();
    };
    site.pick("a[href='/other']", "a:text_is('Other')").await;
    offers(&site, "download", 0).await;
    site.pick("a", "a:text_is('Prices')").await;
    site.act("download", "download").await;
    site.open.has("#saved-files", "1 file").await;
    site.pick("#banner", "#banner").await;
    site.click("#pick-more > summary").await;
    site.act("remove", "remove").await;
    expect(&site.page.locator("#banner"))
        .to_have_count(0)
        .await
        .unwrap();

    // A text file is not shown, but where it is.
    site.click("#saved-files").await;
    site.click("#files button").await;
    let shown = site.open.tab.locator("#file-shown");
    expect(&shown).to_contain_text("list.csv").await.unwrap();
    offers(&site, "upload", 0).await;

    // The options are gone through in the page, so that what each shows can be picked.
    site.pick("select", "select").await;
    offers(&site, "each_option", 1).await;
    site.click("[data-panel=picked] [data-step=each_option]")
        .await;
    site.open
        .is("Paused inside each_option in each_option[0]")
        .await;
    site.again().await;
    site.start().await;
    site.pick("#size", "#size").await;
    site.click("[data-panel=picked] [data-step=extract]").await;
    site.open
        .has("#pick-said", "Added extract, and it worked")
        .await;

    // The person names the file, and not the bot.
    site.pick("[type=file]", "input[name='photo']").await;
    site.click("[data-panel=picked] [data-step=upload]").await;
    let said = "Added upload. Give the path of photo under Values, and run the bot again";
    site.open.has("#pick-said", said).await;
    let bot = site.open.saved().await;
    assert_eq!(bot["inputs"], json!({ "photo": { "type": "file" } }));
    let steps = &bot["steps"];
    assert_eq!(steps[1]["to"], "row.prices");
    assert_eq!(bot["output"]["prices"], json!({ "type": "file" }));
    assert_eq!(steps[3]["do"], "each_option");
    assert_eq!(steps[3]["steps"][1]["files"], "${input.photo}");
    let photo = site.open.file.with_extension("photo.txt");
    std::fs::write(&photo, "x").unwrap();
    site.open.set("value:photo", photo.to_str().unwrap()).await;
    site.open.start("").await;
    site.open.is("All steps ran").await;
    let _ = std::fs::remove_file(photo);
    site.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_18_a_session_file_is_chosen_for_the_run() {
    let page = "<script>document.cookie = 'who=ada; max-age=999'</script>";
    let url = serve(&[("/", 200, page)]).await;
    let steps = json!([{ "id": "open", "do": "goto", "url": url }]);
    let bot = json!({ "rado": 1, "name": "login", "steps": steps });
    let open = Open::new("session", Some(bot), IDLE).await;
    let button = open.tab.locator("#session-file");
    expect(&button).to_be_hidden().await.unwrap();
    let mut bot = open.saved().await;
    let save = json!({ "id": "keep", "do": "session", "action": "save" });
    bot["steps"].as_array_mut().unwrap().push(save);
    std::fs::write(&open.file, Bot::parse(&bot.to_string()).unwrap().to_text()).unwrap();
    open.has("#session-file", "Session file ▾").await;

    // Another file is not written over.
    let choose = async |path: &std::path::Path| {
        button.click().await.unwrap();
        let field = open.tab.locator("#session-path");
        field.fill(path.to_str().unwrap()).await.unwrap();
        open.press(&["Enter"]).await;
    };
    choose(&open.file).await;
    let said = open.tab.locator("#session-said");
    expect(&said)
        .to_contain_text("is not a file that")
        .await
        .unwrap();
    open.press(&["Escape"]).await;
    let file = open.folder.join("shop.session");
    choose(&file).await;
    open.has("#session-file", "Session: shop.session ▾").await;
    open.start("").await;
    open.is("All steps ran").await;
    let kept = std::fs::read_to_string(&file).unwrap();
    assert!(kept.contains("ada"), "{kept}");
    open.stop.notify_one();
    open.ended().await;
}

/// The one button that a newcomer should choose looks like it.
#[tokio::test(flavor = "multi_thread")]
async fn edt_4_the_likely_action_is_the_main_one() {
    let page = "<!doctype html><title>Shop</title><nav><a href=/>Home</a> <a rel=next href=/two>Next</a></nav>
        <label>Name <input name=who></label><p id=price>Price: 49.00 EUR</p><p id=ages>For ages 3 and up</p><button>Search</button>
        <ul><li class=book><b class=title>One</b> <a href=/1>more</a></li><li class=book><b class=title>Two</b> <a href=/2>more</a></li></ul>";
    let click = json!([{ "id": "go", "do": "click", "at": "#gone", "timeout": 200 }]);
    let site = Site::at("pick-main", &[("/", 200, page)], "/", json!([])).await;
    let open = &site.open;
    let main = "[...document.querySelectorAll('[data-panel=picked] button.main')].filter((b) => b.checkVisibility()).map((b) => b.textContent).join(', ')";
    let main = async || open.tab.evaluate::<String>(main).await.unwrap();
    for (css, selector, title) in [
        ("[name=who]", "input[name='who']", "Fill"),
        ("#price", "#price", "Extract its number"),
        ("#ages", "#ages", "Extract its text"),
        ("button", "button", "Click"),
        (
            "[rel=next]",
            "a[rel='next']",
            "Go through the pages with it",
        ),
        (
            ".title",
            "ul > li:nth-of-type(1) > b",
            "Extract the list of 2 items",
        ),
    ] {
        site.pick(css, selector).await;
        assert_eq!(main().await, title, "{css}");
    }

    // What is seldom wanted is folded away, and reached with the keyboard. A loop without rows is not there.
    let shows = "['[data-step=remove]', '#pick-use', '#pick-selectors'].map((one) => document.querySelector(`[data-panel=picked] ${one}`).checkVisibility()).join(' ')";
    let shows = async || open.tab.evaluate::<String>(shows).await.unwrap();
    assert_eq!(shows().await, "false false false");
    let each = open.tab.locator("[data-panel=picked] [data-step=each]");
    expect(&each).to_have_count(0).await.unwrap();
    open.tab
        .locator("#pick-more > summary")
        .focus()
        .await
        .unwrap();
    open.press(&["Enter", "Tab"]).await;
    assert_eq!(shows().await, "true true true");
    let focused = "document.activeElement.dataset.step";
    let focused: String = open.tab.evaluate(focused).await.unwrap();
    assert_eq!(focused, "remove");

    // The table of fields has a main button of its own, and nothing for the single element beside it.
    site.click("[data-list]").await;
    assert_eq!(main().await, "Extract these from all 2");
    let single = open.tab.locator("[data-panel=picked] [data-step=extract]");
    expect(&single).to_be_hidden().await.unwrap();
    site.click("#pick-back").await;
    assert_eq!(main().await, "Extract the list of 2 items");
    expect(&single).to_be_visible().await.unwrap();
    site.end().await;

    // A step that failed waits for another selector.
    let site = Site::failing("pick-main-put", &[("/", 200, page)], click).await;
    site.pick("button", "button").await;
    let put = site.open.tab.locator("[data-panel=picked] button.main");
    expect(&put)
        .to_have_text("Put the selector in the selected step")
        .await
        .unwrap();
    site.end().await;
}
