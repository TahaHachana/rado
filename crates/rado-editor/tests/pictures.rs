//! The pictures in the documentation (DOC-5). `cargo xtask pictures` saves them. Without it, this only
//! goes the way that they show.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::path::PathBuf;
use std::time::Duration;

use common::expect;
use open::Open;
use rado_cdp::{BoundingBox, ScreenshotOptions};
use serde_json::Value;

const IDLE: Duration = Duration::from_secs(60);
const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");

/// Where the pictures go, if they are wanted.
fn folder() -> Option<PathBuf> {
    std::env::var_os("RADO_PICTURES").map(PathBuf::from)
}

/// Serves the example pages, where the guide has them if there are to be pictures.
async fn site() -> String {
    let names = ["products", "product-1", "product-2", "product-3"];
    let files = names.map(|name| {
        let file = format!("{EXAMPLES}/pages/{name}.html");
        let page = std::fs::read_to_string(file).unwrap();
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

impl Open {
    async fn is_sized(&self, width: u32, height: u32) {
        let size = rado_cdp::Viewport { width, height };
        self.tab.set_viewport(size).await.unwrap();
    }

    /// Takes a picture in both looks: of the first of these to the last, or of everything.
    async fn takes(&self, name: &str, parts: &[&str]) {
        // What was just done shows a moment later, also in the site.
        tokio::time::sleep(Duration::from_millis(500)).await;
        // As after `rado edit shop.json`.
        let named = "document.getElementById('file').textContent = 'shop.json'";
        self.tab.evaluate::<Value>(named).await.unwrap();
        let text = "document.title + document.body.innerText + [...document.querySelectorAll('input, textarea')].map((e) => e.value).join(' ')";
        let text: String = self.tab.evaluate(text).await.unwrap();
        // It says nothing of whoever takes it.
        let home = std::env::var("HOME").unwrap_or_else(|_| "/home/".into());
        let file = self.file.file_stem().unwrap().to_string_lossy();
        for private in [&*home, &*std::env::temp_dir().to_string_lossy(), &*file] {
            assert!(!text.contains(private), "{name}: {private} in {text}");
        }
        let mut boxes = Vec::new();
        for part in parts {
            let part = self.tab.locator(part).bounding_box().await.unwrap();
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
            self.tab.evaluate::<Value>(&script).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            let picture = self
                .tab
                .screenshot(ScreenshotOptions {
                    clip,
                    ..Default::default()
                })
                .await
                .unwrap();
            if let Some(folder) = folder() {
                std::fs::write(folder.join(format!("{name}-{look}.png")), picture).unwrap();
            }
        }
    }

    async fn clicks_on(&self, selector: &str) {
        self.tab.locator(selector).first().click().await.unwrap();
    }

    async fn is(&self, text: &str) {
        let state = self.tab.locator("#run-state");
        let state = expect(&state).with_timeout(Duration::from_secs(20));
        state.to_contain_text(text).await.unwrap();
    }

    /// Makes the description optional, in the file.
    fn makes_optional(&self) {
        let bot = std::fs::read_to_string(&self.file).unwrap();
        let mut bot: Value = serde_json::from_str(&bot).unwrap();
        let field = bot.pointer_mut("/steps/1/steps/1/steps/0/fields/description");
        field.unwrap()["optional"] = true.into();
        std::fs::write(&self.file, bot.to_string()).unwrap();
    }

    async fn end(self) {
        self.stop.notify_one();
        self.ended().await;
    }
}

/// "Making a bot in the editor", up to its first rows.
async fn made(site: &str) {
    let open = Open::new("made", None, IDLE).await;
    open.is_sized(1100, 720).await;
    let field = |name: &str| open.tab.locator(&format!("#create [name={name}]"));
    field("name").fill("shop").await.unwrap();
    let url = format!("{site}/products.html");
    field("url").fill(&url).await.unwrap();
    open.takes("create", &["#create"]).await;

    open.clicks_on("#create button").await;
    open.start("").await;
    open.is("At the end").await;
    open.clicks_on("#pick").await;
    // The name of the first product.
    let place = "(() => { const c = document.getElementById('picture'), b = c.getBoundingClientRect(), s = b.width / c.width; return [b.left + 30 * s, b.top + 93 * s]; })()";
    let picked = open.tab.locator("#picked");
    for _ in 0..50 {
        let (x, y): (f64, f64) = open.tab.evaluate(place).await.unwrap();
        open.tab.mouse().move_to(x, y, 1).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let click = open.tab.mouse().click(x, y, Default::default());
        click.await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        if picked.is_visible().await.unwrap() {
            break;
        }
    }
    let list = open.tab.locator("#picked [data-list]");
    expect(&list)
        .to_have_text("Extract the list of 3 div")
        .await
        .unwrap();
    open.takes("pick", &["#site"]).await;

    list.click().await.unwrap();
    let name = open.tab.locator("#pick-fields [aria-label=Name]").first();
    expect(&name).to_have_value("title").await.unwrap();
    name.fill("name").await.unwrap();
    open.clicks_on("[aria-label='Keep link']").await;
    open.is_sized(1100, 1100).await;
    let top = "document.querySelectorAll('#picked, #picked *').forEach((e) => (e.scrollTop = 0))";
    open.tab.evaluate::<Value>(top).await.unwrap();
    open.takes("list", &["#picked"]).await;

    open.clicks_on("#pick-build").await;
    open.has("#pick-said", "Added each, and it worked").await;
    open.end().await;
}

/// A bot that is run, and fails at a product that has no description.
async fn runs(site: &str) {
    let bot = std::fs::read_to_string(format!("{EXAMPLES}/list-detail.json")).unwrap();
    let bot = bot.replace(", \"optional\": true", "");
    let mut bot: Value = serde_json::from_str(&bot).unwrap();
    bot["name"] = "shop".into();
    bot["inputs"]["site"]["default"] = site.into();
    let open = Open::new("runs", Some(bot), IDLE).await;
    open.is_sized(1100, 720).await;
    open.has("#window", "Chrome is open").await;
    open.select("facts").await;
    open.start("to").await;
    open.is("Paused before facts").await;
    open.is_sized(1400, 850).await;
    open.clicks_on("#as-graph").await;
    open.takes("graph", &["#steps"]).await;
    open.clicks_on("#as-graph").await;

    open.is_sized(1100, 720).await;
    open.clicks_on("[data-command=continue]").await;
    let retry = open.tab.locator("[data-command=retry]");
    let retry = expect(&retry).with_timeout(Duration::from_secs(60));
    retry.to_be_visible().await.unwrap();
    open.takes("error", &[]).await;

    // What the guide does then.
    open.makes_optional();
    open.has("#saved", "Saved").await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    open.clicks_on("[data-command=retry]").await;
    open.is("Paused before has-variants").await;
    open.clicks_on("[data-command=continue]").await;
    open.is("At the end").await;
    open.takes("editor", &[]).await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_5_the_pictures_can_be_taken() {
    let site = site().await;
    tokio::join!(made(&site), runs(&site));
}
