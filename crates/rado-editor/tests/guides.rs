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
use serde_json::Value;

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
        assert!(self.guide.contains(words), "the guide has no {words:?}");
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
            if self.finds(name).await {
                return self.clicks_on("[data-found]").await;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("there is no button {name:?}");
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
    fn rows(&self) -> String {
        let runs = std::fs::read_dir(self.open.folder.join(".rado/runs")).unwrap();
        let runs = runs.map(|run| run.unwrap().path());
        std::fs::read_to_string(runs.max().unwrap().join("rows.jsonl")).unwrap()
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
    me.is("At the end").await;

    me.is_sized(1300, 1600).await;
    let list = "Extract the list of 20 li";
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

    // As in the file, which starts as the guide says.
    let mut table = "name,price\n".to_owned();
    let rows = me.rows();
    for row in rows.lines().take(3) {
        let row: Value = serde_json::from_str(row).unwrap();
        assert_eq!(row.as_object().unwrap().len(), 2, "{row}");
        table += &format!("{},{}\n", row["name"].as_str().unwrap(), row["price"]);
    }
    me.says(&format!("```\n{table}```"));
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
    me.is("At the end").await;
    let list = "Extract the list of 3 div";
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
    me.chooses("Run again").await;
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
    let list = "Extract the list of 2 li";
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
    me.is("At the end").await;
    me.scrolls_up("#step").await;
    me.takes("editor", &[]).await;

    // Without the editor, from the start.
    me.open.saved().await;
    me.clicks_on("[data-command=stop]").await;
    me.is("Ended (3 rows").await;
    me.open.start("").await;
    me.is("At the end").await;
    me.clicks_on("[data-command=continue]").await;
    me.is("Ended (3 rows").await;
    let rows = me.rows();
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
    me.is("At the end").await;
    let list = "Extract the list of 2 blockquote";
    me.picks(&first, "blockquote p", list).await;
    me.chooses(list).await;
    me.chooses("Extract these from all 2").await;
    me.said("Added each, and it worked").await;
    me.still_picks().await;
    let pages = "Go through the pages with it";
    me.picks(&first, "a[rel=next]", pages).await;
    me.chooses(pages).await;
    me.said("Added paginate, and it worked").await;
    for (words, act) in [("Move down", "down"), ("Move into the step before", "in")] {
        me.says(&format!("**{words}**"));
        me.open.select("each").await;
        let item = format!("#step-menu [data-act={act}] span");
        me.open.has(&item, words).await;
        me.open.act(act).await;
    }
    let bot = me.open.saved().await;
    assert_eq!(bot["steps"][1]["do"], "paginate");
    assert_eq!(bot["steps"][1]["steps"][0]["id"], "each");
    me.chooses("Run again").await;
    me.chooses("Run").await;
    me.says("five rows");
    me.open.has("[data-view=rows]", "Rows (5)").await;
    me.is("At the end").await;
    me.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_7_saving_pictures_in_the_editor() {
    let names = ["catalogue.html", "lamp.svg", "chair.svg"];
    let files = names.map(|name| (format!("/{name}"), read(&format!("examples/pages/{name}"))));
    let pages: Vec<_> = files
        .iter()
        .map(|(at, page)| (&**at, 200, &**page))
        .collect();
    let site = common::serve(&pages).await;
    let catalogue = format!("{site}/catalogue.html");
    let me = Reader::new("files.md", "pictures.json").await;
    me.says("`http://localhost:8000/catalogue.html`");
    me.creates("pictures", &catalogue).await;
    me.chooses("Create").await;
    me.chooses("Run").await;
    me.is("At the end").await;
    let each = "Save the picture of each of the 2 li";
    me.picks(&catalogue, ".item img", each).await;
    me.chooses(each).await;
    me.said("Added each, and it worked").await;
    me.chooses("2 files").await;
    me.says("**Files**");
    let shown = "[...document.querySelectorAll('#files button')].map((b) => b.textContent)";
    let shown: Vec<String> = me.open.tab.evaluate(shown).await.unwrap();
    assert_eq!(shown, ["lamp.svg", "chair.svg"]);
    for name in shown {
        me.says(&format!("`{name}`"));
    }
    me.clicks_on("#files button").await;
    let picture = me.open.tab.locator("#file-shown img");
    expect(&picture).to_be_visible().await.unwrap();
    assert_eq!(me.rows().lines().count(), 2);
    me.ends().await;
}
