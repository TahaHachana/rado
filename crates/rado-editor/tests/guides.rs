//! Follows the guides of the documentation, word for word, and gets the rows that they show (DOC-4).
//! `cargo xtask pictures` also saves the pictures of the editor in them (DOC-5).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::path::PathBuf;
use std::time::Duration;

use common::expect;
use open::Open;
use rado_cdp::{BoundingBox, ScreenshotOptions, Viewport};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const IDLE: Duration = Duration::from_secs(60);
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn read(file: &str) -> String {
    let text = std::fs::read_to_string(format!("{ROOT}/{file}")).unwrap();
    text.replace("\r\n", "\n")
}

/// Where the pictures go, if they are wanted.
fn folder() -> Option<PathBuf> {
    std::env::var_os("RADO_PICTURES").map(PathBuf::from)
}

/// Somebody who follows a guide.
struct Reader {
    guide: String,
    /// The file as the guide calls it.
    file: &'static str,
    open: Open,
}

impl Reader {
    async fn new(guide: &str, file: &'static str) -> Self {
        let open = Open::new(&file.replace(".json", "-guide"), None, IDLE).await;
        let guide = read(&format!("docs/guide/src/{guide}"));
        assert!(guide.contains(&format!("\nrado edit {file}\n")));
        let reader = Self { guide, file, open };
        reader.is_sized(1100, 720).await;
        reader
    }

    /// The guide has to say so.
    fn says(&self, words: &str) {
        // A sentence can go on in the next line.
        let flat = self.guide.split_whitespace().collect::<Vec<_>>().join(" ");
        let is_there = self.guide.contains(words) || flat.contains(words);
        assert!(is_there, "the guide has no {words:?}");
    }

    async fn is_sized(&self, width: u32, height: u32) {
        let size = Viewport { width, height };
        self.open.tab.set_viewport(size).await.unwrap();
    }

    async fn clicks_on(&self, selector: &str) {
        let place = self.open.tab.locator(selector).first();
        place.click().await.unwrap();
    }

    /// Whether a button with this name shows. It is marked then.
    async fn finds(&self, name: &str) -> bool {
        // One that opens a menu has a sign after its name.
        let script = format!(
            "(() => {{ document.querySelectorAll('[data-found]').forEach((e) => delete e.dataset.found);
                const found = [...document.querySelectorAll('button')].find((e) => e.textContent.replace(' ▾', '') === {} && e.checkVisibility({{ visibilityProperty: true }}));
                if (found) found.dataset.found = '';
                return found !== undefined; }})()",
            Value::from(name)
        );
        self.open.tab.evaluate(&script).await.unwrap()
    }

    /// Chooses the button with this name, as the guide says.
    async fn chooses(&self, name: &str) {
        self.says(&format!("**{name}**"));
        for _ in 0..200 {
            let is_there = self.finds(name).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            // Not while a change is saved, as the form can be shown anew after that. No person is so quick.
            let is_quiet = "!!document.querySelector('[data-found]') && !document.querySelector('#saved[aria-busy]')";
            if is_there && self.open.tab.evaluate::<bool>(is_quiet).await.unwrap() {
                return self.clicks_on("[data-found]").await;
            }
        }
        panic!("there is no button {name:?}");
    }

    /// Runs the bot again, and waits until that started, as the last run may look the same at its end.
    async fn runs_again(&self) {
        self.says("**Run again**");
        self.open.start("").await;
    }

    async fn is(&self, text: &str) {
        let state = self.open.tab.locator("#run-state");
        let state = expect(&state).with_timeout(Duration::from_secs(30));
        state.to_contain_text(text).await.unwrap();
    }

    async fn said(&self, text: &str) {
        self.open.has("#pick-said", text).await;
    }

    /// The guide says that nobody has to turn it on again.
    async fn still_picks(&self) {
        self.says("**Pick** is still on");
        let pick = self.open.tab.locator("#pick");
        let pick = expect(&pick);
        let is_on = pick.to_have_attribute("aria-pressed", "true");
        is_on.await.unwrap();
    }

    async fn creates(&self, name: &str, url: &str) {
        // A bot is chosen already.
        self.says("eave it at a bot");
        let kind = self.open.tab.locator("#create [name=kind]:checked");
        expect(&kind).to_have_value("bot").await.unwrap();
        let field = |name: &str| self.open.tab.locator(&format!("#create [name={name}]"));
        field("name").fill(name).await.unwrap();
        field("url").fill(url).await.unwrap();
    }

    /// Picks an element of the page `url`, which the site shows, until `offer` can be chosen.
    async fn picks(&self, url: &str, css: &str, offer: &str) {
        let tab = &self.open.tab;
        let pick = tab.locator("#pick");
        if pick.get_attribute("aria-pressed").await.unwrap().as_deref() != Some("true") {
            self.chooses("Pick").await;
        }
        // It is at the same place in a page of the same size.
        let size = "(() => { const c = document.getElementById('picture'); return [c.width, c.height]; })()";
        let (width, height): (u32, u32) = tab.evaluate(size).await.unwrap();
        let page = common::page().await.unwrap();
        page.set_viewport(Viewport { width, height }).await.unwrap();
        page.goto(url).await.unwrap();
        // The middle of its text, as that of a heading can be far to the right.
        let middle = format!(
            "(() => {{ const e = document.querySelector(\"{css}\"), range = document.createRange(); range.selectNodeContents(e); const b = (e.firstChild ? range : e).getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; }})()"
        );
        let (x, y): (f64, f64) = page.evaluate(&middle).await.unwrap();
        let place = format!(
            "(() => {{ const c = document.getElementById('picture'), b = c.getBoundingClientRect(), s = b.width / c.width; return [b.left + {x} * s, b.top + {y} * s]; }})()"
        );
        for _ in 0..50 {
            // It moves when another page comes to show.
            let (x, y): (f64, f64) = tab.evaluate(&place).await.unwrap();
            tab.mouse().move_to(x, y, 1).await.unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            let click = tab.mouse().click(x, y, Default::default());
            click.await.unwrap();
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.finds(offer).await {
                return;
            }
        }
        panic!("{css} was not picked");
    }

    /// Unticks a proposed field, or gives it another name.
    async fn unticks(&self, name: &str) {
        self.says(&format!("`{name}`"));
        self.clicks_on(&format!("[aria-label='Keep {name}']")).await;
    }

    async fn renames(&self, nth: usize, from: &str, to: &str) {
        self.says(&format!("`{from}`"));
        self.says(&format!("`{to}`"));
        let name = self
            .open
            .tab
            .locator("#pick-fields [aria-label=Name]")
            .nth(nth);
        expect(&name).to_have_value(from).await.unwrap();
        name.fill(to).await.unwrap();
    }

    /// The rows of the last run, as `rado run` prints them.
    async fn rows(&self) -> String {
        let shown = "document.querySelectorAll('#rows tbody tr').length";
        let shown: usize = self.open.tab.evaluate(shown).await.unwrap();
        let runs = std::fs::read_dir(self.open.folder.join(".rado/runs")).unwrap();
        let runs = runs.map(|run| run.unwrap().path());
        let file = runs.max().unwrap().join("rows.jsonl");
        // They are written a moment after they show.
        for _ in 0..100 {
            let rows = std::fs::read_to_string(&file).unwrap();
            if rows.lines().count() >= shown {
                return rows;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{} has not the {shown} rows", file.display());
    }

    /// Shows a part of the editor from its start.
    async fn scrolls_up(&self, part: &str) {
        let script = format!(
            "document.querySelectorAll('{part}, {part} *').forEach((e) => (e.scrollTop = 0))"
        );
        self.open.tab.evaluate::<Value>(&script).await.unwrap();
    }

    /// Takes a picture in both looks: of the first of these to the last, or of everything.
    async fn takes(&self, name: &str, parts: &[&str]) {
        self.says(&format!("(pictures/{name}-light.png)"));
        let tab = &self.open.tab;
        // What was just done shows a moment later, also in the site.
        tokio::time::sleep(Duration::from_millis(500)).await;
        // As after `rado edit`, with the file in the same folder.
        let named = format!(
            "document.getElementById('file').textContent = '{}'",
            self.file
        );
        tab.evaluate::<Value>(&named).await.unwrap();
        let text = "document.title + document.body.innerText + [...document.querySelectorAll('input, textarea')].map((e) => e.value).join(' ')";
        let text: String = tab.evaluate(text).await.unwrap();
        // It says nothing of whoever takes it.
        let home = std::env::var("HOME").unwrap_or_else(|_| "/home/".into());
        let file = self.open.file.file_stem().unwrap().to_string_lossy();
        // A flow has a folder of its own, which the first line covers.
        let file = match &*file {
            "flow" => "rado-editor-".into(),
            _ => file,
        };
        for private in [&*home, &*std::env::temp_dir().to_string_lossy(), &*file] {
            assert!(!text.contains(private), "{name}: {private} in {text}");
        }
        let mut boxes = Vec::new();
        for part in parts {
            let part = tab.locator(part).bounding_box().await.unwrap();
            boxes.push(part.unwrap());
        }
        let clip = boxes.first().map(|first| {
            let ends = |end: fn(&BoundingBox) -> f64| boxes.iter().map(end).fold(0.0, f64::max);
            BoundingBox {
                x: first.x,
                y: first.y,
                width: ends(|part| part.x + part.width) - first.x,
                height: ends(|part| part.y + part.height) - first.y,
            }
        });
        for look in ["light", "dark"] {
            // The first click can choose what it was already.
            let script = format!(
                "(() => {{ while (document.documentElement.dataset.look !== '{look}') document.getElementById('look').click(); }})()"
            );
            tab.evaluate::<Value>(&script).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            let options = ScreenshotOptions {
                clip,
                ..Default::default()
            };
            let picture = tab.screenshot(options).await.unwrap();
            if let Some(folder) = folder() {
                std::fs::write(folder.join(format!("{name}-{look}.png")), picture).unwrap();
            }
        }
    }

    async fn ends(self) {
        self.open.stop.notify_one();
        self.open.ended().await;
    }
}

/// What books.toscrape.com has on its first page: the titles, as they show, and the prices.
const BOOKS: [(&str, &str, &str); 20] = [
    ("A Light in the Attic", "A Light in the ...", "51.77"),
    ("Tipping the Velvet", "Tipping the Velvet", "53.74"),
    ("Soumission", "Soumission", "50.10"),
    ("Sharp Objects", "Sharp Objects", "47.82"),
    (
        "Sapiens: A Brief History of Humankind",
        "Sapiens: A Brief History ...",
        "54.23",
    ),
    ("The Requiem Red", "The Requiem Red", "22.65"),
    (
        "The Dirty Little Secrets of Getting Your Dream Job",
        "The Dirty Little Secrets ...",
        "33.34",
    ),
    (
        "The Coming Woman: A Novel Based on the Life of the Infamous Feminist, Victoria Woodhull",
        "The Coming Woman: A ...",
        "17.93",
    ),
    (
        "The Boys in the Boat: Nine Americans and Their Epic Quest for Gold at the 1936 Berlin Olympics",
        "The Boys in the ...",
        "22.60",
    ),
    ("The Black Maria", "The Black Maria", "52.15"),
    (
        "Starving Hearts (Triangular Trade Trilogy, #1)",
        "Starving Hearts (Triangular Trade ...",
        "13.99",
    ),
    ("Shakespeare's Sonnets", "Shakespeare's Sonnets", "20.66"),
    ("Set Me Free", "Set Me Free", "17.46"),
    (
        "Scott Pilgrim's Precious Little Life (Scott Pilgrim #1)",
        "Scott Pilgrim's Precious Little ...",
        "52.29",
    ),
    ("Rip it Up and Start Again", "Rip it Up and ...", "35.02"),
    (
        "Our Band Could Be Your Life: Scenes from the American Indie Underground, 1981-1991",
        "Our Band Could Be ...",
        "57.25",
    ),
    ("Olio", "Olio", "23.88"),
    (
        "Mesaerion: The Best Science Fiction Stories 1800-1849",
        "Mesaerion: The Best Science ...",
        "37.59",
    ),
    (
        "Libertarianism for Beginners",
        "Libertarianism for Beginners",
        "51.33",
    ),
    (
        "It's Only the Himalayas",
        "It's Only the Himalayas",
        "45.17",
    ),
];

/// That page, as far as the guide needs it.
fn books() -> String {
    let mut list = String::new();
    for (i, (title, short, price)) in BOOKS.iter().enumerate() {
        let title = title.replace('\'', "&#39;");
        list += &format!(
            "<li class='col-xs-6 col-sm-4 col-md-3 col-lg-3'><article class=product_pod>
            <div class=image_container><a href='catalogue/book_{i}/index.html'><img src='media/cache/{i}.jpg' alt='{title}' class=thumbnail></a></div>
            <h3><a href='catalogue/book_{i}/index.html' title='{title}'>{short}</a></h3>
            <div class=product_price><p class=price_color>£{price}</p><p class='instock availability'>In stock</p></div></article></li>"
        );
    }
    format!(
        "<!doctype html><meta charset=utf-8><title>All products</title><style>body {{ font: 14px sans-serif }} li {{ float: left; width: 24%; height: 150px; list-style: none }} img {{ width: 60px; height: 40px }} h3 {{ font: inherit }}</style><h1>All products</h1><ol class=row>{list}</ol>"
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_4_first_rows() {
    let site = common::serve(&[("/", 200, &books())]).await;
    let me = Reader::new("first.md", "books.json").await;
    me.says("`books.toscrape.com`");
    me.creates("books", &site).await;
    me.chooses("Create").await;
    me.chooses("Run").await;
    me.is("All steps ran").await;

    me.is_sized(1300, 1600).await;
    let list = "Extract the list of 20 items";
    me.picks(&site, "h3 a", list).await;
    me.chooses(list).await;
    me.unticks("link").await;
    me.unticks("image").await;
    me.renames(4, "priceColor", "price").await;
    // As on the real site.
    let real = format!(
        "document.querySelectorAll('#pick-fields li').forEach((e) => (e.textContent = e.textContent.replace('{site}', 'https://books.toscrape.com')))"
    );
    me.open.tab.evaluate::<Value>(&real).await.unwrap();
    me.takes("first-fields", &["#pick-fields table"]).await;
    me.chooses("Extract these from all 20").await;
    me.said("Added each, and it worked").await;
    me.says("**Rows**");
    me.is_sized(1300, 720).await;
    // The table follows the last row as long as more come.
    me.open.has("[data-view=rows]", "Rows (20)").await;
    me.scrolls_up("#run").await;
    me.takes("first-rows", &["#run"]).await;
    me.open.saved().await;
    me.says("**Save as CSV**");
    let (name, saved) = me.open.saves("csv").await;
    me.says(&format!("`{name}`"));

    // As in the file, which starts as the guide says.
    let mut table = "name,price\n".to_owned();
    let rows = me.rows().await;
    for row in rows.lines().take(3) {
        let row: Value = serde_json::from_str(row).unwrap();
        assert_eq!(row.as_object().unwrap().len(), 2, "{row}");
        table += &format!("{},{}\n", row["name"].as_str().unwrap(), row["price"]);
    }
    me.says(&format!("```\n{table}```"));
    let saved = saved.replace("\r\n", "\n");
    assert!(saved.starts_with(&table), "{saved}");
    assert_eq!(saved.lines().count(), 21);
    assert_eq!(rows.lines().count(), 20);
    me.ends().await;
}

/// Serves the example pages, where the guide has them if there are to be pictures.
async fn site() -> String {
    let names = ["products", "product-1", "product-2", "product-3"];
    let files = names.map(|name| {
        let page = read(&format!("examples/pages/{name}.html"));
        (format!("/{name}.html"), page)
    });
    let pages = files.iter().map(|(at, page)| (&**at, 200, &**page));
    let pages: Vec<_> = pages.collect();
    if folder().is_none() {
        return common::serve(&pages).await;
    }
    common::serve_at(8000, &pages).await;
    "http://localhost:8000".into()
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_4_making_a_bot_in_the_editor() {
    let site = site().await;
    let products = format!("{site}/products.html");
    let lamp = format!("{site}/product-1.html");
    let me = Reader::new("editor.md", "shop.json").await;
    me.says("`http://localhost:8000/products.html`");
    me.creates("shop", &products).await;
    me.takes("create", &["#create"]).await;
    me.chooses("Create").await;

    // The list.
    me.chooses("Run").await;
    me.is("All steps ran").await;
    let list = "Extract the list of 3 items";
    me.picks(&products, ".product h2", list).await;
    me.takes("pick", &["#site"]).await;
    me.chooses(list).await;
    me.renames(0, "title", "name").await;
    me.unticks("link").await;
    me.is_sized(1100, 1100).await;
    me.scrolls_up("#picked").await;
    me.takes("list", &["#picked"]).await;
    me.is_sized(1100, 720).await;
    me.chooses("Extract these from all 3").await;
    me.said("Added each, and it worked").await;

    // The page of each product.
    me.says("`emit`");
    me.open.select("emit").await;
    me.says("the **▾** beside **Run again**");
    me.clicks_on("#again").await;
    me.chooses("Run to selected").await;
    me.is("Paused before emit in each[0]").await;
    me.picks(&products, ".product a", "Go to its page").await;
    me.chooses("Go to its page").await;
    me.is("Paused inside visit in each[0]").await;
    me.picks(&lamp, ".price", "Extract its number").await;
    me.chooses("Extract its number").await;
    me.said("Added extract-2, and it worked").await;
    me.still_picks().await;
    me.picks(&lamp, ".description", "Extract its text").await;
    me.chooses("Extract its text").await;
    me.said("Added extract-2, and it worked").await;
    let list = "Extract the list of 2 items";
    me.still_picks().await;
    me.picks(&lamp, ".variants li", list).await;
    me.chooses(list).await;
    me.says("`variants`");
    let into = me.open.tab.locator("#pick-into");
    expect(&into).to_have_value("variants").await.unwrap();
    me.chooses("Extract these from all 2").await;
    me.said("Added each-2, and it worked").await;
    me.is_sized(1400, 850).await;
    me.clicks_on("#as-graph").await;
    me.takes("graph", &["#steps"]).await;
    me.clicks_on("#as-graph").await;
    me.is_sized(1100, 720).await;

    // What only some have.
    me.chooses("Continue").await;
    me.is("Failed at extract-2 in each[2]").await;
    me.takes("error", &[]).await;
    me.says("tick **optional** for `description`");
    me.clicks_on("[id$='fields.description.optional']").await;
    me.chooses("Retry").await;
    me.is("Paused before each-2 in each[2]").await;
    me.says("Select the step `each-2` and open **More**");
    me.open.select("each-2").await;
    me.open.unfold().await;
    let each = "in:steps[1].steps[1].steps[1]";
    me.says("Set `onError` to `continue`");
    me.open.set(&format!("{each}.onError"), "continue").await;
    me.says("`timeout` to `1000`");
    me.open.set(&format!("{each}.timeout"), "1000").await;
    me.chooses("Continue").await;
    me.is("All steps ran").await;
    me.scrolls_up("#step").await;
    me.takes("editor", &[]).await;

    // Without the editor, from the start.
    me.open.saved().await;
    me.clicks_on("[data-command=stop]").await;
    me.is("Ended (3 rows").await;
    me.open.start("").await;
    me.is("All steps ran").await;
    me.clicks_on("[data-command=stop]").await;
    me.is("Ended (3 rows").await;
    let rows = me.rows().await;
    me.says(&format!("```json\n{rows}```"));
    me.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_4_a_list_over_many_pages() {
    let names = ["quotes-1", "quotes-2", "quotes-3"];
    let files = names.map(|name| {
        let page = read(&format!("examples/pages/{name}.html"));
        (format!("/{name}.html"), page)
    });
    let pages = files.iter().map(|(at, page)| (&**at, 200, &**page));
    let site = common::serve(&pages.collect::<Vec<_>>()).await;
    let first = format!("{site}/quotes-1.html");
    let me = Reader::new("editor.md", "quotes.json").await;
    me.says("`http://localhost:8000/quotes-1.html`");
    me.creates("quotes", &first).await;
    me.chooses("Create").await;
    me.chooses("Run").await;
    me.is("All steps ran").await;
    let list = "Extract the list of 2 items";
    me.picks(&first, "blockquote p", list).await;
    me.chooses(list).await;
    me.chooses("Extract these from all 2").await;
    me.said("Added each, and it worked").await;
    me.still_picks().await;
    let pages = "Go through the pages with it";
    me.picks(&first, "a[rel=next]", pages).await;
    me.chooses(pages).await;
    let said = "Put each into paginate, so that it runs on every page. Run the bot again to get all rows. \"max\" says of how many pages at most";
    me.said(said).await;
    let bot = me.open.saved().await;
    assert_eq!(bot["steps"][1]["do"], "paginate");
    assert_eq!(bot["steps"][1]["steps"][0]["id"], "each");
    me.runs_again().await;
    me.says("five rows");
    me.open.has("[data-view=rows]", "Rows (5)").await;
    me.is("All steps ran").await;
    me.ends().await;
}

/// What is only in the guides to files, to many inputs and to a broken bot.
impl Reader {
    /// Starts another bot of the same guide, and runs it.
    async fn starts(guide: &str, file: &'static str, name: &str, site: &str, page: &str) -> Self {
        let me = Self::new(guide, file).await;
        me.says(&format!("`{name}`"));
        me.says(&format!("`http://localhost:8000/{page}`"));
        me.creates(name, &format!("{site}/{page}")).await;
        me.chooses("Create").await;
        me.chooses("Run").await;
        me.is("All steps ran").await;
        me
    }

    /// Chooses a type of step in the list that the menu of a step opens.
    async fn adds_after(&self, step: &str, kind: &str) {
        self.open.select(step).await;
        self.says(&format!("the menu of the step `{step}`"));
        self.open
            .has("#step-menu [data-act=add] span", "Add a step after it")
            .await;
        self.says("**Add a step after it**");
        self.open.act("add").await;
        self.takes_type(kind).await;
        self.open.has("#form h2", kind).await;
    }

    /// The files of the run, which the guide names.
    async fn has_files(&self, files: &[&str]) {
        let script = "[...document.querySelectorAll('#files button')].map((b) => b.textContent)";
        let shown: Vec<String> = self.open.tab.evaluate(script).await.unwrap();
        assert_eq!(shown, files);
        for name in files {
            self.says(&format!("`{name}`"));
        }
    }

    /// Scrolls the form to a control, as a person does.
    async fn scrolls_to(&self, path: &str) {
        let script =
            format!("document.getElementById('in:{path}').scrollIntoView({{ block: 'center' }})");
        self.open.tab.evaluate::<Value>(&script).await.unwrap();
    }

    /// Writes in a key of the form.
    async fn writes(&self, key: &str, path: &str, value: &str) {
        self.says(&format!("`{value}` in `{key}`"));
        self.open.set(&format!("in:{path}.{key}"), value).await;
    }

    /// The bot in the file, as one for the pages of the guide.
    async fn made(&self, site: &str) -> Value {
        let bot = self.open.saved().await.to_string();
        serde_json::from_str(&bot.replace(site, "http://localhost:8000")).unwrap()
    }
}

/// A bot that the tests of `rado run` follow the same guide with.
fn bot_of_guide(file: &str) -> Value {
    serde_json::from_str(&read(&format!("crates/rado/tests/bots/{file}"))).unwrap()
}

async fn example_pages() -> String {
    serve_folder(PathBuf::from(format!("{ROOT}/examples/pages"))).await
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_7_saving_pictures_in_the_editor() {
    let site = example_pages().await;
    let page = "catalogue.html";
    let catalogue = format!("{site}/{page}");
    let me = Reader::starts("files.md", "pictures.json", "pictures", &site, page).await;
    let each = "Save the picture of each of the 2 items";
    me.picks(&catalogue, ".item img", each).await;
    me.chooses(each).await;
    me.said("Added each, and it worked").await;
    me.chooses("2 files").await;
    me.says("**Files**");
    me.has_files(&["lamp.svg", "chair.svg"]).await;
    me.clicks_on("#files button").await;
    let picture = me.open.tab.locator("#file-shown img");
    expect(&picture).to_be_visible().await.unwrap();
    assert_eq!(me.rows().await.lines().count(), 2);
    me.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_7_files_that_belong_to_a_row() {
    let site = example_pages().await;
    let page = "catalogue.html";
    let me = Reader::starts("files.md", "catalogue.json", "catalogue", &site, page).await;
    let list = "Extract the list of 2 items";
    me.picks(&format!("{site}/{page}"), ".item h2", list).await;
    me.chooses(list).await;
    me.says("proposes `image`, `title` and `link`");
    me.says("Change the type of both from `url` to `file`");
    for (nth, from, to) in [(0, "image", "picture"), (3, "link", "manual")] {
        let kind = format!("#pick-fields [aria-label='Type of {from}']");
        me.open.choose(&kind, "file").await;
        me.renames(nth, from, to).await;
    }
    me.chooses("Extract these from all 2").await;
    me.said("Added each, and it worked").await;
    assert_eq!(me.made(&site).await, bot_of_guide("catalogue.json"));
    me.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_7_a_button_that_makes_a_file() {
    let site = example_pages().await;
    let page = "catalogue.html";
    let me = Reader::starts("files.md", "export.json", "export", &site, page).await;
    me.adds_after("open", "download").await;
    let put = "Put the selector in the selected step";
    me.picks(&format!("{site}/{page}"), "#export", put).await;
    me.chooses(put).await;
    me.said("It is the selector of download now").await;
    me.says("Open **More** in the form of the step, and tick `click`");
    me.open.unfold().await;
    me.scrolls_to("steps[1].click").await;
    me.clicks_on("[id='in:steps[1].click']").await;
    me.chooses("Continue").await;
    me.chooses("1 file").await;
    me.has_files(&["catalogue.csv"]).await;
    me.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_7_a_page_as_it_was() {
    let site = example_pages().await;
    let page = "products.html";
    let me = Reader::starts("files.md", "sheets.json", "sheets", &site, page).await;
    let products = format!("{site}/{page}");
    let list = "Extract the list of 3 items";
    me.picks(&products, ".product h2", list).await;
    me.chooses(list).await;
    me.chooses("Extract these from all 3").await;
    me.said("Added each, and it worked").await;
    me.open.select("emit").await;
    me.says("the **▾** beside **Run again**");
    me.clicks_on("#again").await;
    me.chooses("Run to selected").await;
    me.is("Paused before emit").await;
    let visit = "Go to its page";
    me.picks(&products, ".product a", visit).await;
    me.chooses(visit).await;
    me.is("Paused inside visit").await;
    me.says("Click **No steps** below it, press the key **+**");
    let empty = "[...document.querySelectorAll('#tree > *')].find((e) => e.textContent.includes('No steps')).click()";
    me.open.tab.evaluate::<Value>(empty).await.unwrap();
    me.open.press(&["+"]).await;
    me.takes_type("pdf").await;
    me.open.has("#form h2", "pdf").await;
    let step = "steps[1].steps[1].steps[0]";
    me.writes("name", step, "${row.title}").await;
    me.writes("to", step, "row.sheet").await;
    me.chooses("Continue").await;
    me.chooses("3 files").await;
    me.has_files(&["Lamp.pdf", "Chair.pdf", "Clock.pdf"]).await;
    let sheets = me.rows().await;
    assert_eq!(sheets.matches("\"sheet\":\"").count(), 3, "{sheets}");
    me.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_7_a_bot_gets_an_input_in_the_editor() {
    let site = example_pages().await;
    let page = "product-1.html";
    let me = Reader::starts("many.md", "product.json", "product", &site, page).await;
    let lamp = format!("{site}/{page}");
    me.picks(&lamp, "h1", "Extract its text").await;
    me.chooses("Extract its text").await;
    me.said("Added extract, and it worked").await;
    me.still_picks().await;
    me.picks(&lamp, ".price", "Extract its number").await;
    me.chooses("Extract its number").await;
    let step = me.open.tab.locator("#tree > :nth-child(2)");
    expect(&step).to_contain_text("lamp, price").await.unwrap();
    me.says("The first field is called `lamp`");
    me.says("Call it `name`");
    let name = me.open.tab.locator("[aria-label='Name of lamp']");
    name.fill("name").await.unwrap();
    me.open.press(&["Tab"]).await;
    me.open.saved().await;
    me.emits().await;

    me.says("Choose **Inputs**");
    me.open.select("Inputs").await;
    me.chooses("Add to inputs").await;
    me.says("Call it `page`");
    me.open.write("page").await;
    me.open.press(&["Tab"]).await;
    me.says("the type `url`");
    me.open.choose("#form [aria-label=type]", "url").await;
    me.chooses("Add default").await;
    me.says("write `http://localhost:8000/product-1.html`");
    me.open.set("in:inputs.page.default", &lamp).await;
    me.open.select("open").await;
    me.writes("url", "steps[0]", "${input.page}").await;
    assert_eq!(me.made(&site).await, bot_of_guide("product.json"));
    me.runs_again().await;
    me.open.has("[data-view=rows]", "Rows (1)").await;
    me.is("All steps ran").await;
    assert_eq!(me.rows().await.trim(), r#"{"name":"Lamp","price":49.0}"#);

    // Going easy on the site.
    me.says("Choose **Settings** in the editor");
    me.open.select("Settings").await;
    me.says("write `1000` in `delay`");
    me.open.set("in:settings.delay", "1000").await;
    assert_eq!(me.open.saved().await["settings"]["delay"], 1000);
    me.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_7_the_pages_of_a_list_open_at_the_same_time() {
    let site = example_pages().await;
    let bot = json!({ "rado": 1, "name": "shop", "output": { "name": { "type": "string" }, "price": { "type": "number" } }, "steps": [
        { "id": "open", "do": "goto", "url": format!("{site}/products.html") },
        { "id": "each", "do": "each", "at": "div.product", "steps": [
            { "id": "extract", "do": "extract", "fields": { "name": { "at": "h2" } } },
            { "id": "visit", "do": "visit", "at": "a", "steps": [
                { "id": "extract-2", "do": "extract", "fields": { "price": { "at": "p.price", "clean": [{ "number": "." }] } } },
            ] },
            { "id": "emit", "do": "emit" },
        ] },
    ] });
    let open = Open::new("parallel-guide", Some(bot), IDLE).await;
    let guide = read("docs/guide/src/many.md");
    let file = "shop.json";
    let me = Reader { guide, file, open };
    me.says("`rado edit shop.json`, select the loop `each`, open **More** in its form, and write `3` in `parallel`");
    me.open.select("each").await;
    me.open.unfold().await;
    me.open.set("in:steps[1].parallel", "3").await;
    assert_eq!(me.open.saved().await["steps"][1]["parallel"], 3);
    me.chooses("Run").await;
    me.is("All steps ran").await;
    me.open.has("[data-view=rows]", "Rows (3)").await;
    let rows = me.table().await;
    assert_eq!(rows[1..], ["Lamp | 49", "Chair | 120.5", "Clock | 18"]);
    me.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_9_a_broken_bot_is_mended_in_the_editor() {
    let site = example_pages().await;
    let whole = read("examples/list-detail.json").replace("http://localhost:8000", &site);
    // Nothing on these pages comes late.
    let whole = whole.replacen(
        "\"steps\"",
        "\"settings\": { \"timeout\": 1000 }, \"steps\"",
        1,
    );
    let broken = whole.replace("\".price\"", "\".cost\"");
    let open = Open::new(
        "broken-guide",
        Some(serde_json::from_str(&broken).unwrap()),
        IDLE,
    )
    .await;
    let guide = read("docs/guide/src/debugging.md");
    let file = "shop.json";
    let me = Reader { guide, file, open };
    me.is_sized(1100, 900).await;
    me.says("\nrado edit shop.json\n");
    me.chooses("Run").await;
    me.is("Failed at facts in products[0]: price: nothing matched .cost")
        .await;

    // The guide has a run without the editor here, which looks the same once it has ended.
    me.clicks_on("[data-command=stop]").await;
    me.is("Failed at facts").await;
    me.chooses("Runs").await;
    let step = me.open.tab.locator("#past-tree [aria-selected=true] .id");
    expect(&step).to_contain_text("facts").await.unwrap();
    expect(&me.open.tab.locator("#past-step img"))
        .to_be_visible()
        .await
        .unwrap();

    me.chooses("Run").await;
    me.is("Failed at facts in products[0]: price: nothing matched .cost")
        .await;
    let put = "Put the selector in the selected step";
    me.picks(&format!("{site}/product-1.html"), ".price", put)
        .await;
    me.chooses(put).await;
    me.says("“It is the selector of price in facts now”");
    me.said("It is the selector of price in facts now").await;
    me.chooses("Retry").await;
    me.is("Paused before has-variants in products[0]").await;
    me.chooses("Continue").await;
    me.is("All steps ran").await;
    me.says("all three rows");
    assert_eq!(me.rows().await.lines().count(), 3);
    assert!(me.open.saved().await.to_string().contains("p.price"));
    me.ends().await;
}

/// Serves the files of a folder as they are at that moment, as the server of the guide does.
async fn serve_folder(folder: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = [0; 4096];
            let read = socket.read(&mut request).await.unwrap_or_default();
            let request = String::from_utf8_lossy(&request[..read]);
            let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
            let page = std::fs::read(folder.join(path.trim_start_matches('/')));
            let (status, page) =
                page.map_or(("404 Not Found", Vec::new()), |page| ("200 OK", page));
            let kind = if path.ends_with(".svg") {
                "image/svg+xml"
            } else {
                "text/html"
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                page.len()
            );
            let _ = socket.write_all(&[head.as_bytes(), &page].concat()).await;
        }
    });
    site
}

/// What is only in the guide to flows.
impl Reader {
    /// Adds a stage or a step that people know by these words.
    async fn adds(&self, words: &str) {
        self.chooses("Add a stage").await;
        self.takes_type(words).await;
    }

    async fn takes_type(&self, words: &str) {
        self.says(&format!("**{words}**"));
        let script = format!(
            "(() => {{ const found = [...document.querySelectorAll('#type-list button')].find((e) => [...e.children].some((part) => part.textContent === {})); found?.click(); return Boolean(found); }})()",
            Value::from(words)
        );
        let is_there = self.open.tab.evaluate::<bool>(&script).await.unwrap();
        assert!(is_there, "nothing is called {words:?}");
    }

    /// Makes a bot for the stage that was just added, and runs it.
    async fn makes_a_bot(&self, name: &str, address: Option<(&str, &str)>) {
        self.says(&format!("all it `{name}`"));
        self.chooses("New bot").await;
        let field = |name: &str| self.open.tab.locator(&format!("#new-bot [name={name}]"));
        field("name").fill(name).await.unwrap();
        match address {
            Some((said, address)) => {
                self.says(&format!("the address `{said}`"));
                field("url").fill(address).await.unwrap();
            }
            None => {
                self.says("**The address in link of each row**");
                expect(&field("from")).to_have_value("link").await.unwrap();
            }
        }
        self.clicks_on("#new-bot button:not([type])").await;
        self.open.has("#name", name).await;
        self.chooses("Run").await;
        self.is("All steps ran").await;
    }

    /// Lets the bot give out what it read.
    async fn emits(&self) {
        self.said("Added extract, and it worked").await;
        self.says("no “emit” outputs the row");
        self.chooses("Add emit").await;
        self.open.has("#form h2", "emit").await;
        let mend = self.open.tab.locator("#problems .mend");
        expect(&mend).to_have_count(0).await.unwrap();
    }

    async fn goes_back(&self) {
        let written = self.open.tab.locator("#saved:not([aria-busy])");
        expect(&written).to_have_text("Saved").await.unwrap();
        self.chooses("← price-watch").await;
        self.open.has("#name", "price-watch").await;
        self.open.has("#forms [data-form=step]", "Stage").await;
    }

    /// Chooses in a list what the guide calls `word`.
    async fn sets(&self, list: &str, word: &str, value: &str) {
        self.says(&format!("`{word}`"));
        self.open.choose(list, value).await;
    }

    /// Runs the flow from its start to its end.
    async fn runs(&self, rows: usize) {
        // The run before can look the same at its end.
        let watch = "(() => { const state = document.querySelector('#run-state'); globalThis.starts = new Promise((go) => new MutationObserver(() => state.textContent === 'Starting' && go(true)).observe(state, { childList: true })); })()";
        self.open.tab.evaluate::<Value>(watch).await.unwrap();
        self.chooses("Run").await;
        let starts = "Promise.race([starts, new Promise((go) => setTimeout(go, 20000, false))])";
        let has_started: bool = self.open.tab.evaluate(starts).await.unwrap();
        assert!(has_started, "the flow did not start");
        let s = if rows == 1 { "" } else { "s" };
        self.is(&format!("Ended ({rows} row{s} in")).await;
    }

    /// The table of rows, a line for each.
    async fn table(&self) -> Vec<String> {
        let script = "[...document.querySelectorAll('#rows tr')].map((row) => [...row.children].slice(1).map((e) => e.textContent).join(' | '))";
        self.open.tab.evaluate(script).await.unwrap()
    }

    /// Shows the address of the example pages, and the files, as the guide has them.
    async fn is_at(&self, site: &str) {
        let file = self.open.file.with_extension("");
        let script = format!(
            "((site, file) => {{ const said = (text) => text.replaceAll(site, 'http://localhost:8000').replaceAll(file, 'price-watch').replace('flow.store', 'price-watch.store');
                const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
                while (texts.nextNode()) texts.currentNode.data = said(texts.currentNode.data);
                document.getElementById('store-path').value = said(document.getElementById('store-path').value); }})({}, {})",
            Value::from(site),
            Value::from(file.to_string_lossy())
        );
        self.open.tab.evaluate::<Value>(&script).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_8_two_shops_are_compared_with_a_flow() {
    let folder = std::env::temp_dir().join(format!("rado-shops-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["products", "market"] {
        let names = [name.to_owned()];
        let one = name.trim_end_matches('s');
        for name in names
            .into_iter()
            .chain((1..4).map(|n| format!("{one}-{n}")))
        {
            let page = read(&format!("examples/pages/{name}.html"));
            std::fs::write(folder.join(format!("{name}.html")), page).unwrap();
        }
    }
    let site = serve_folder(folder.clone()).await;
    let at = |page: &str| format!("{site}/{page}.html");
    let open = Open::flow("flow-guide", None, &[]).await;
    let guide = read("docs/guide/src/flows.md");
    assert!(guide.contains("\nrado edit price-watch.json\n"));
    let me = Reader {
        guide,
        file: "price-watch.json",
        open,
    };
    me.is_sized(1200, 900).await;
    me.says("**A flow, which connects bots and works on their rows**");
    me.clicks_on("[name=kind][value=flow]").await;
    let name = me.open.tab.locator("#create [name=name]");
    me.says("leave the name `price-watch`");
    name.fill("price-watch").await.unwrap();
    me.chooses("Create").await;
    me.open.has("#name", "price-watch").await;

    // The products of the first shop.
    me.adds("Run a bot").await;
    let address = "http://localhost:8000/products.html";
    let products = at("products");
    me.makes_a_bot("Products", Some((address, &products))).await;
    let list = "Extract the list of 3 items";
    me.picks(&products, ".product h2", list).await;
    me.chooses(list).await;
    me.says("Only `title` and `link` are ticked");
    let name = me.open.tab.locator("[aria-label='Keep name']");
    expect(&name).not().to_be_checked().await.unwrap();
    me.chooses("Extract these from all 3").await;
    me.said("Added each, and it worked").await;
    me.goes_back().await;

    // The page of each product.
    me.adds("Run a bot").await;
    me.makes_a_bot("Product", None).await;
    let number = "Extract its number";
    me.picks(&at("product-1"), ".price", number).await;
    me.chooses(number).await;
    me.emits().await;
    me.goes_back().await;
    me.runs(3).await;
    me.says("**✓ 3 → 3**");
    me.open.has("#tree > :nth-child(2) > .did", "✓ 3 → 3").await;
    let rows = me.table().await;
    assert_eq!(rows[0], "title | link | price");

    // One way to write the names.
    me.open.select("bot-2").await;
    me.adds("Set or change fields").await;
    me.chooses("Add to fields").await;
    let name = me.open.tab.locator("[id='name:stages[2].fields.new']");
    me.says("`key`");
    name.fill("key").await.unwrap();
    me.open.press(&["Tab"]).await;
    let kind = "[aria-label='Kind of value']";
    me.sets(kind, "title", "${row.title}").await;
    me.chooses("Add to clean").await;
    me.sets("[aria-label='clean 1']", "lower", "lower").await;

    // The second shop.
    me.adds("Add what another source knows about each row")
        .await;
    me.says("**No stages**");
    me.clicks_on("#tree > :last-child").await;
    me.adds("Run a bot").await;
    let address = "http://localhost:8000/market.html";
    let market = at("market");
    me.makes_a_bot("Market", Some((address, &market))).await;
    let list = "Extract the list of 3 rows";
    me.picks(&market, "a", list).await;
    me.chooses(list).await;
    me.chooses("Extract these from all 3").await;
    me.said("Added each, and it worked").await;
    me.goes_back().await;
    me.adds("Run a bot").await;
    me.makes_a_bot("Offer", None).await;
    me.picks(&at("market-1"), "td + td", number).await;
    me.chooses(number).await;
    me.emits().await;
    me.goes_back().await;
    me.adds("Set or change fields").await;
    me.says("**Change a field**");
    me.sets("[aria-label='Change a field']", "name", "name")
        .await;
    me.chooses("Add to clean").await;
    me.sets("[aria-label='clean 1']", "lower", "lower").await;

    me.says("Select `join`");
    me.open.select("join").await;
    me.sets("[aria-label='Add to by']", "key", "key").await;
    let there = "[aria-label='Name of key there']";
    me.sets(there, "name", "name").await;
    me.sets("[aria-label='Add to fields']", "td", "td").await;
    me.says("`marketPrice`");
    me.open.set("in:stages[3].fields[0]", "marketPrice").await;
    me.open.saved().await;
    me.is_sized(1200, 1500).await;
    me.scrolls_up("#step").await;
    me.takes("flow-join", &["#form"]).await;
    me.is_sized(1200, 900).await;
    me.runs(3).await;
    let prices = |rows: &[String]| {
        let rows = rows
            .iter()
            .skip(1)
            .map(|row| row.rsplit(" | ").next().unwrap().to_owned());
        rows.collect::<Vec<_>>()
    };
    me.says("`null`");
    assert_eq!(prices(&me.table().await), ["54.9", "112", "null"]);

    // Only what changed.
    me.open.select("join").await;
    me.adds("Find what is new since the last run").await;
    me.sets("[aria-label='Add to by']", "link", "link").await;
    me.says("It has `new` and `changed`");
    for (n, word) in ["new", "changed"].iter().enumerate() {
        let one = me
            .open
            .tab
            .locator(&format!("[aria-label='only {}']", n + 1));
        expect(&one).to_have_value(word).await.unwrap();
    }
    me.says("In `to`, write `change`");
    me.open.set("in:stages[4].to", "change").await;
    me.says("Open **Output**, and remove `key`");
    me.open.select("Output").await;
    me.clicks_on("[aria-label='Remove key']").await;
    me.open.saved().await;
    me.runs(3).await;
    assert_eq!(prices(&me.table().await), ["new", "new", "new"]);
    me.open.select("join").await;
    me.clicks_on("[data-view=rows]").await;
    me.scrolls_up("#step").await;
    me.is_at(&site).await;
    me.takes("flow", &[]).await;
    // The whole of it would be too small to read.
    me.is_sized(2100, 560).await;
    me.clicks_on("#as-graph").await;
    let end = "document.getElementById('graph').scrollLeft = 9999";
    me.open.tab.evaluate::<Value>(end).await.unwrap();
    me.takes("flow-graph", &["#graph"]).await;
    me.clicks_on("#as-graph").await;
    me.is_sized(1200, 900).await;
    me.runs(0).await;

    // The shop lowers a price.
    me.says("`examples/pages/product-1.html`");
    me.says("change `49.00` to `45.00`");
    let page = folder.join("product-1.html");
    let lower = std::fs::read_to_string(&page).unwrap();
    assert!(lower.contains("49.00"));
    std::fs::write(&page, lower.replace("49.00", "45.00")).unwrap();
    me.runs(1).await;
    let rows = me.table().await.join(" |\n|---|---|---|---|---|\n| ");
    let rows = rows.replace(&site, "http://localhost:8000");
    me.says(&format!("\n| {rows} |\n"));

    let beside = me.open.file.parent().unwrap().to_owned();
    assert!(beside.join("flow.store.jsonl").exists());
    me.ends().await;
    std::fs::remove_dir_all(beside).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
}
