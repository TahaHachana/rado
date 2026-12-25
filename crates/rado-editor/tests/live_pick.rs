//! Picking in the live page (EDT-12), with nothing but the editor's page.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::{expect, serve};
use open::Open;
use serde_json::{Value, json};

const IDLE: Duration = Duration::from_secs(60);

/// Three products, each with a page of its own.
const LIST: &str = "<!doctype html><title>list</title><style>
    body { margin:0; font:20px/25px sans-serif }
    .product { position:absolute; left:0; width:400px; height:60px }
    h2 { font:inherit; margin:0 } a { position:absolute; top:30px; width:400px }</style>
    <div class=product style='top:0'><h2>Lamp</h2><a href=/1>Details</a></div>
    <div class=product style='top:70px'><h2>Chair</h2><a href=/2>Details</a></div>
    <div class=product style='top:140px'><h2>Clock</h2><a href=/3>Details</a></div>";

fn detail(price: &str, text: &str, variants: [&str; 2]) -> String {
    let [a, b] = variants;
    format!(
        "<style>:is(p, ul) {{ position:absolute; left:0; margin:0; padding:0; width:400px; font:20px/30px sans-serif; list-style:none }}</style>
        <p class=price style='top:0'>Price: {price} EUR</p><p class=description style='top:40px'>{text}</p>
        <ul class=variants style='top:80px'><li>{a}</li><li>{b}</li></ul>"
    )
}

impl Open {
    async fn at(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let script = format!(
            "(() => {{ const c = document.getElementById('picture'), b = c.getBoundingClientRect(), s = b.width / c.width;
                return [b.left + {x} * s, b.top + {y} * s]; }})()"
        );
        self.tab.evaluate(&script).await.unwrap()
    }

    /// Moves over a place in the site, until something is outlined there.
    async fn hovers(&self, place: (f64, f64)) {
        // How red the picture is there, and not green. Everything is that wide, and texts are shorter.
        let script = format!(
            "(() => {{ const c = document.createElement('canvas'), from = document.getElementById('picture');
                [c.width, c.height] = [from.width, from.height];
                const to = c.getContext('2d'); to.drawImage(from, 0, 0);
                const [r, g] = to.getImageData({}, {}, 1, 1).data; return r - g; }})()",
            place.0 + 200.0,
            place.1
        );
        for _ in 0..100 {
            // It moves when another page comes to show.
            let (x, y) = self.at(place).await;
            self.tab.mouse().move_to(x, y, 1).await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            if self.tab.evaluate::<f64>(&script).await.unwrap() > 8.0 {
                return;
            }
        }
        panic!("nothing is outlined at {place:?}");
    }

    /// Picks what is at a place in the site.
    async fn pick(&self, place: (f64, f64), selector: &str) {
        self.hovers(place).await;
        let (x, y) = self.at(place).await;
        let click = self.tab.mouse().click(x, y, Default::default());
        click.await.unwrap();
        self.has("#picked #pick-selectors label:first-of-type code", selector)
            .await;
        // It is outlined, and what can be done with it covers nothing of it.
        let script = format!(
            "(() => {{ const inside = (id, x, y) => {{ const b = document.getElementById(id).getBoundingClientRect(); return b.left <= x && x <= b.right && b.top <= y && y <= b.bottom; }};
                return inside('picked-outline', {x}, {y}) && !inside('picked', {x}, {y}); }})()"
        );
        assert!(self.tab.evaluate::<bool>(&script).await.unwrap());
    }

    async fn clicks_on(&self, selector: &str) {
        self.tab.locator(selector).first().click().await.unwrap();
    }

    async fn is(&self, text: &str) {
        let state = self.tab.locator("#run-state");
        let state = expect(&state).with_timeout(Duration::from_secs(20));
        state.to_contain_text(text).await.unwrap();
    }

    async fn starts_to_pick(&self) {
        let pick = self.tab.locator("#pick");
        pick.click().await.unwrap();
        let on = expect(&pick);
        on.to_have_attribute("aria-pressed", "true").await.unwrap();
    }

    /// Waits until a step was added and run, and what was picked is out of the way.
    async fn added(&self, id: &str) {
        self.has("#pick-said", &format!("Added {id}, and it worked"))
            .await;
        let rest = self.tab.locator("#pick-selectors");
        expect(&rest).to_be_hidden().await.unwrap();
        let outline = self.tab.locator("#picked-outline");
        expect(&outline).to_be_hidden().await.unwrap();
    }

    /// Makes the list/detail bot from nothing. `inner` is what selectors start with on the list, and on
    /// the page of a product.
    async fn makes_the_list_detail_bot(&self, url: &str, inner: [&str; 2]) -> Vec<Value> {
        let field = |name: &str| self.tab.locator(&format!("#create [name={name}]"));
        field("name").fill("shop").await.unwrap();
        field("url").fill(url).await.unwrap();
        self.clicks_on("#create button").await;
        self.clicks_on("[data-start='']").await;
        self.is("At the end").await;
        let [list, detail] = inner;

        self.starts_to_pick().await;
        let first = format!("{list}h2:text_is('Lamp')");
        self.pick((10.0, 12.0), &first).await;
        self.clicks_on("#picked [data-list]").await;
        let name = self.tab.locator("#pick-fields [aria-label=Name]").first();
        expect(&name).to_have_value("title").await.unwrap();
        name.fill("name").await.unwrap();
        self.clicks_on("[aria-label='Keep link']").await;
        self.clicks_on("#pick-build").await;
        self.added("each").await;

        // Into the page of the first.
        self.select("emit").await;
        self.clicks_on("[data-start=to]").await;
        self.is("Paused before emit in each[0]").await;
        let picked = self.tab.locator("#picked");
        expect(&picked).to_be_hidden().await.unwrap();
        self.starts_to_pick().await;
        self.pick((10.0, 42.0), "a").await;
        self.clicks_on("#picked [data-step=visit]").await;
        self.is("Paused inside visit in each[0]").await;
        expect(&picked).to_be_hidden().await.unwrap();

        self.starts_to_pick().await;
        self.pick((10.0, 15.0), &format!("{detail}p.price")).await;
        self.clicks_on("#picked [data-step=extract]:nth-of-type(2)")
            .await;
        self.added("extract-2").await;
        self.pick((10.0, 55.0), &format!("{detail}p.description"))
            .await;
        self.clicks_on("#picked [data-step=extract]").await;
        self.added("extract-2").await;
        self.pick(
            (10.0, 95.0),
            &format!("{detail}ul.variants > li:nth-of-type(1)"),
        )
        .await;
        self.clicks_on("#picked [data-list]").await;
        self.clicks_on("#pick-build").await;
        self.added("each-2").await;

        // The whole bot.
        self.clicks_on("[data-command=stop]").await;
        self.is("Ended").await;
        self.clicks_on("[data-start='']").await;
        self.is("At the end").await;
        self.clicks_on("[data-command=continue]").await;
        self.is("Ended (3 rows").await;
        self.saved().await;
        let runs = std::fs::read_dir(self.folder.join(".rado/runs")).unwrap();
        let mut runs: Vec<_> = runs.map(|run| run.unwrap().path()).collect();
        runs.sort();
        let rows = std::fs::read_to_string(runs.last().unwrap().join("rows.jsonl")).unwrap();
        let rows = rows.lines().map(|line| serde_json::from_str(line).unwrap());
        rows.collect()
    }

    async fn end(self) {
        self.stop.notify_one();
        self.ended().await;
    }
}

fn rows() -> Value {
    let row = |name: &str, price: f64, description: &str, [a, b]: [&str; 2]| json!({ "name": name, "price": price, "description": description, "variants": [{ "text": a }, { "text": b }] });
    json!([
        row("Lamp", 49.0, "For the desk.", ["White", "Black"]),
        row("Chair", 120.5, "Without a creak.", ["Oak", "Pine"]),
        row("Clock", 18.0, "Ticks.", ["Round", "Square"]),
    ])
}

fn details() -> [String; 3] {
    [
        detail("49.00", "For the desk.", ["White", "Black"]),
        detail("120.50", "Without a creak.", ["Oak", "Pine"]),
        detail("18.00", "Ticks.", ["Round", "Square"]),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_12_the_list_detail_bot_is_made_in_the_live_page() {
    let [one, two, three] = details();
    let pages = [
        ("/", 200, LIST),
        ("/1", 200, &one),
        ("/2", 200, &two),
        ("/3", 200, &three),
    ];
    let site = serve(&pages).await;
    let open = Open::new("live-pick", None, IDLE).await;
    let made = open.makes_the_list_detail_bot(&site, ["", ""]).await;
    assert_eq!(Value::from(made), rows());
    open.end().await;
}

/// The list is in an iframe of another site, and the products in shadow roots.
#[tokio::test(flavor = "multi_thread")]
async fn edt_12_iframes_and_shadow_roots_are_picked_in_too() {
    let [one, two, three] = details().map(|detail| {
        let detail = Value::from(detail);
        format!("<!doctype html><title>product</title><main id=host></main><script>host.attachShadow({{ mode: 'open' }}).innerHTML = {detail}</script>")
    });
    // Its address is only known once it is there.
    let outer = "<!doctype html><title>outer</title><body style='margin:0'><iframe style='border:0;width:700px;height:400px'></iframe>
        <script>document.querySelector('iframe').src = `http://localhost:${location.port}/list`</script>";
    let pages = [
        ("/", 200, outer),
        ("/list", 200, LIST),
        ("/1", 200, &one),
        ("/2", 200, &two),
        ("/3", 200, &three),
    ];
    let site = serve(&pages).await;
    let open = Open::new("live-pick-in", None, IDLE).await;
    let inner = ["iframe >> ", "#host >> "];
    let made = open.makes_the_list_detail_bot(&site, inner).await;
    assert_eq!(Value::from(made), rows());
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_12_picking_shows_the_page_of_the_run() {
    let list = format!("{LIST}<a href=/tab target=_blank style='left:500px;top:0'>tab</a>");
    let site = serve(&[
        ("/", 200, &list),
        ("/tab", 200, "<!doctype html><title>other</title>"),
    ])
    .await;
    let steps = json!([
        { "id": "open", "do": "goto", "url": site },
    ]);
    let bot = json!({ "rado": 1, "name": "tabs", "steps": steps });
    let open = Open::new("live-pick-tab", Some(bot), IDLE).await;
    open.has("#window", "Chrome is open").await;
    open.clicks_on("[data-start='']").await;
    open.is("At the end").await;
    // The person looks at something else.
    let shown = "document.getElementById('site-tabs').selectedOptions[0]?.text";
    let shows = async |title: &str| {
        for _ in 0..100 {
            let now: Option<String> = open.tab.evaluate(shown).await.unwrap();
            if now.as_deref() == Some(title) {
                return;
            }
            // Clicks do nothing before there is a picture of the page.
            if title == "other" && now.as_deref() == Some("list") {
                let (x, y) = open.at((510.0, 12.0)).await;
                let click = open.tab.mouse().click(x, y, Default::default());
                click.await.unwrap();
                // A second click would open a second tab.
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{title} does not show");
    };
    shows("other").await;
    open.starts_to_pick().await;
    shows("list").await;
    open.pick((10.0, 12.0), "h2:text_is('Lamp')").await;
    // Escape closes it, and picking goes on.
    open.press(&["Escape"]).await;
    let picked = open.tab.locator("#picked");
    expect(&picked).to_be_hidden().await.unwrap();
    open.pick((10.0, 82.0), "h2:text_is('Chair')").await;
    // Once it scrolls, nobody knows where the element is.
    let (x, y) = open.at((10.0, 82.0)).await;
    open.tab.mouse().move_to(x, y, 1).await.unwrap();
    open.tab.mouse().wheel(0.0, 50.0).await.unwrap();
    let outline = open.tab.locator("#picked-outline");
    expect(&outline).to_be_hidden().await.unwrap();
    expect(&picked).to_be_visible().await.unwrap();
    // It ends with the run.
    open.press(&["F8"]).await;
    open.is("Ended").await;
    expect(&picked).to_be_hidden().await.unwrap();
    open.end().await;
}
