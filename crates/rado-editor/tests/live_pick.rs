//! Picking in the live page (EDT-12), with nothing but the editor's page.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::{expect, serve};
use open::Open;
use rado_bot::Flow;
use rado_run::{Capture, FlowEvent, FlowPlan, Next};
use serde_json::{Map, Value, json};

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

    async fn focus_tree(&self) {
        let script = "document.querySelector(\"#tree [tabindex='0']\").focus()";
        self.tab.evaluate::<Value>(script).await.unwrap();
    }

    /// Waits until a bot that was opened from its flow is saved.
    async fn saved_text(&self) {
        let written = self.tab.locator("#saved:not([aria-busy])");
        expect(&written).to_have_text("Saved").await.unwrap();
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
        self.start("").await;
        self.is("All steps ran").await;
        let [list, detail] = inner;

        self.starts_to_pick().await;
        let first = format!("{list}h2:text_is('Lamp')");
        self.pick((10.0, 12.0), &first).await;
        self.clicks_on("#picked [data-list]").await;
        let name = self.tab.locator("#pick-fields [aria-label=Name]").first();
        expect(&name).to_have_value("title").await.unwrap();
        // The table has the room that there is, and not only that beside the element.
        let fits = "(async () => { const p = document.getElementById('picked'), site = p.parentElement;
            for (let i = 0; i < 50; i++) {
                if (p.scrollHeight <= p.clientHeight + 1 || p.offsetHeight >= site.clientHeight - 40) return true;
                await new Promise((go) => setTimeout(go, 50));
            }
            return false; })()";
        assert!(self.tab.evaluate::<bool>(fits).await.unwrap());
        name.fill("name").await.unwrap();
        self.clicks_on("[aria-label='Keep link']").await;
        self.clicks_on("#pick-build").await;
        self.added("each").await;

        // Into the page of the first.
        self.select("emit").await;
        self.start("to").await;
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
        self.start("").await;
        self.is("All steps ran").await;
        self.clicks_on("[data-command=stop]").await;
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

/// Runs a flow as `rado run` does, with its trace where the editor has them.
async fn run_flow(open: &Open) -> Vec<Value> {
    let source = std::fs::read_to_string(&open.file).unwrap();
    let folder = open.file.parent().unwrap();
    let checked = Flow::parse(&source, &mut rado_run::bots_in(folder)).unwrap();
    let options = Default::default();
    let plan = FlowPlan::new(&checked, &Map::new(), Default::default(), options, None);
    let mut plan = plan.unwrap();
    let file = Some(&*open.file);
    let trace = plan.trace(&open.folder, &source, file, folder, Capture::Errors);
    let trace = trace.unwrap();
    let mut rows = Vec::new();
    let mut on_event = |event: FlowEvent<'_>| {
        trace.flow_event(&event);
        if let FlowEvent::Row { row, .. } = event {
            rows.push(row.clone().into());
        }
        Next::Continue(())
    };
    let summary = plan.run(&mut on_event).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    plan.close().await;
    trace.end(&Map::new(), 0).unwrap();
    rows
}

/// A flow and its two bots are made in one window, without typing the name of a file or a reference.
#[tokio::test(flavor = "multi_thread")]
async fn edt_20_bots_are_made_and_opened_from_their_flow() {
    let [one, two, three] = details();
    let pages = [
        ("/", 200, LIST),
        ("/1", 200, &one),
        ("/2", 200, &two),
        ("/3", 200, &three),
    ];
    let site = serve(&pages).await;
    let open = Open::flow("bots", None, &[]).await;
    let folder = open.file.parent().unwrap().to_owned();
    open.clicks_on("[name=kind][value=flow]").await;
    let name = open.tab.locator("#create [name=name]");
    name.fill("watch").await.unwrap();
    open.clicks_on("#create button").await;
    open.has("#name", "watch").await;
    let new = |name: &str| open.tab.locator(&format!("#new-bot [name={name}]"));

    // The first bot has one address.
    open.clicks_on("#add-step").await;
    open.press(&["Enter"]).await;
    open.has("#form h2", "Run a bot").await;
    open.clicks_on("[data-path$='.bot'] .line button:last-child")
        .await;
    expect(&new("from")).to_be_hidden().await.unwrap();
    new("name").fill("All products").await.unwrap();
    new("url").fill("not a page").await.unwrap();
    open.press(&["Enter"]).await;
    let said = "\"https://not a page\" is not the address of a page";
    open.has("#new-bot [role=alert]", said).await;
    new("url").fill(&site).await.unwrap();
    open.press(&["Enter"]).await;
    open.has("#name", "All products").await;
    open.has("#back", "← watch").await;
    // Now everything is as for any bot.
    open.has("#forms [data-form=step]", "Step").await;
    open.start("").await;
    open.is("All steps ran").await;
    open.starts_to_pick().await;
    open.pick((10.0, 12.0), "h2:text_is('Lamp')").await;
    open.clicks_on("#picked [data-list]").await;
    open.clicks_on("#pick-build").await;
    open.added("each").await;
    open.clicks_on("[data-command=stop]").await;
    open.is("Ended").await;
    open.start("").await;
    open.is("All steps ran").await;
    open.clicks_on("[data-command=stop]").await;
    open.is("Ended (3 rows").await;

    // Back in the flow, which nobody wrote before, since it had no bot.
    open.clicks_on("#back").await;
    open.has("#name", "watch").await;
    open.has("#forms [data-form=step]", "Stage").await;
    let bot = open.tab.locator("[id='in:stages[0].bot']");
    expect(&bot)
        .to_have_value("all-products.json")
        .await
        .unwrap();
    open.has(
        "[id='in:stages[0].bot'] option",
        "all-products.json (title, link)",
    )
    .await;
    let saved = open.saved().await;
    let list = json!({ "id": "bot", "do": "bot", "bot": "all-products.json" });
    assert_eq!(saved["stages"], json!([list]));

    // The second one gets its address from each row, and can be tried with those of the first.
    open.clicks_on("#add-step").await;
    open.write("run a bot").await;
    open.press(&["Enter"]).await;
    open.clicks_on("[data-path$='.bot'] .line button:last-child")
        .await;
    expect(&new("from")).to_have_value("link").await.unwrap();
    expect(&new("url")).to_be_hidden().await.unwrap();
    new("name").fill("Product").await.unwrap();
    open.press(&["Enter"]).await;
    open.has("#name", "Product").await;
    let rows = open.tab.locator("#from option");
    expect(&rows).to_have_count(3).await.unwrap();
    open.start("").await;
    open.is("All steps ran").await;
    open.starts_to_pick().await;
    open.pick((10.0, 15.0), "p.price").await;
    open.clicks_on("#picked [data-step=extract]:nth-of-type(2)")
        .await;
    open.added("extract").await;
    open.select("extract").await;
    open.press(&["+"]).await;
    open.write("emit").await;
    open.press(&["Enter"]).await;
    let bot = |name: &str| {
        let bot = std::fs::read_to_string(folder.join(name)).unwrap();
        serde_json::from_str::<Value>(&bot).unwrap()
    };
    open.saved_text().await;
    assert_eq!(bot("product.json")["steps"][0]["url"], "${input.url}");
    let row = open.tab.locator("#from select");
    row.select_option(&["1"]).await.unwrap();
    open.start("").await;
    open.is("All steps ran").await;
    open.has("#rows tbody td:last-child", "120.5").await;

    // A run that is paused ends with going back.
    open.clicks_on("#back").await;
    open.has("#name", "watch").await;
    let saved = open.saved().await;
    let product = json!({ "id": "bot-2", "do": "bot", "bot": "product.json", "with": { "url": "${row.link}" } });
    assert_eq!(saved["stages"], json!([list, product]));
    open.focus_tree().await;
    // The bot of the stage, and then the stage.
    open.press(&["Control+z", "Control+z"]).await;
    let undone = open.tab.locator("#tree > *");
    expect(&undone).to_have_count(1).await.unwrap();
    open.press(&["Control+Shift+z", "Control+Shift+z"]).await;
    expect(&undone).to_have_count(2).await.unwrap();
    open.saved().await;

    // After a run of the flow, the bot opens with what it got there. The choice of the row stays.
    run_flow(&open).await;
    open.select("bot-2").await;
    open.act("open").await;
    open.has("#name", "Product").await;
    expect(&rows).to_have_count(3).await.unwrap();
    open.has("#from option:nth-child(3)", &format!("row 3: {site}/3"))
        .await;
    expect(&row).to_have_value("1").await.unwrap();

    // A change that the flow does not fit any more is said at its stage.
    open.select("Inputs").await;
    open.set("name:inputs.url", "address").await;
    open.saved_text().await;
    open.clicks_on("#back").await;
    open.has("#name", "watch").await;
    open.select("bot-2").await;
    open.has("#saved", "2 problems").await;
    open.has(
        "[data-path='stages[1].with.url'] .wrong-here",
        "unknown input of the bot \"url\"; expected address",
    )
    .await;
    // The bot has another input now, and what the old one got can go.
    open.choose("[id='in:stages[1].with.address']", "${row.link}")
        .await;
    open.clicks_on("[aria-label='Remove url']").await;
    let saved = open.saved().await;
    assert_eq!(
        saved["stages"][1]["with"],
        json!({ "address": "${row.link}" })
    );
    open.stop.notify_one();
    open.ended().await;
    std::fs::remove_dir_all(folder).unwrap();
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
    open.start("").await;
    open.is("All steps ran").await;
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
    open.clicks_on("[data-command=stop]").await;
    open.is("Ended").await;
    expect(&picked).to_be_hidden().await.unwrap();
    open.end().await;
}

/// The bots of a flow that lists products, and opens each with `steps` after its page.
async fn products(name: &str, site: &str, output: Value, steps: &[Value]) -> Open {
    let list = json!({
        "rado": 1, "name": "list", "output": { "link": { "type": "url" } },
        "steps": [
            { "id": "open", "do": "goto", "url": site },
            { "id": "all", "do": "each", "at": ".product", "steps": [
                { "id": "link", "do": "extract", "fields": { "link": { "at": "a", "get": "attr:href" } } },
                { "id": "give", "do": "emit" },
            ] },
        ],
    });
    let mut all = vec![json!({ "id": "page", "do": "goto", "url": "${input.url}" })];
    all.extend_from_slice(steps);
    let product = json!({
        "rado": 1, "name": "product", "inputs": { "url": { "type": "url", "required": true } },
        "output": output, "steps": all,
    });
    let flow = json!({
        "rado": 1, "name": "watch", "output": output,
        "stages": [
            { "id": "list", "do": "bot", "bot": "list.json" },
            { "id": "each", "do": "bot", "bot": "product.json", "with": { "url": "${row.link}" }, "onError": "skip" },
        ],
    });
    Open::flow(
        name,
        Some(flow),
        &[("list.json", list), ("product.json", product)],
    )
    .await
}

impl Open {
    async fn failed(&self, text: &str) {
        let error = self.tab.locator(FAILED);
        expect(&error).to_contain_text(text).await.unwrap();
    }
}

const FAILED: &str = "#failed li:nth-child(2)";

/// A broken selector is found at its stage, mended in the bot with the row that failed, and the flow
/// runs through, all in one window.
#[tokio::test(flavor = "multi_thread")]
async fn edt_24_a_broken_selector_is_mended_from_the_flow() {
    let [one, two, three] = details();
    let pages = [
        ("/", 200, LIST),
        ("/1", 200, &one),
        ("/2", 200, &two),
        ("/3", 200, &three),
    ];
    let site = serve(&pages).await;
    let price = json!({ "at": "p.cost", "clean": [{ "number": "." }] });
    let steps = [
        json!({ "id": "read", "do": "extract", "timeout": 300, "fields": { "text": { "at": "p.description" }, "price": price } }),
        json!({ "id": "give", "do": "emit" }),
    ];
    let output = json!({ "text": { "type": "string" }, "price": { "type": "number" } });
    let open = products("mends", &site, output, &steps).await;
    open.start("").await;
    open.is("Ended (0 rows").await;
    open.select("list").await;
    let failed = open.tab.locator("#failed");
    expect(&failed).to_be_hidden().await.unwrap();
    open.select("each").await;
    let errors = open.tab.locator("#failed li");
    expect(&errors).to_have_count(3).await.unwrap();
    open.failed("Row 2: product.json: read: ").await;

    open.clicks_on(&format!("{FAILED} button")).await;
    open.has("#name", "product").await;
    open.is("Failed at read: ").await;
    assert_eq!(open.chosen().await, "read");
    let row = open.tab.locator("#from select");
    expect(&row).to_have_value("1").await.unwrap();
    open.has("#from option:checked", &format!("row 2: {site}/2"))
        .await;

    // Only the field that failed gets what is picked.
    open.starts_to_pick().await;
    open.pick((10.0, 15.0), "p.price").await;
    open.clicks_on("#pick-use").await;
    open.has("#pick-said", "It is the selector of price in read now")
        .await;
    open.saved_text().await;
    open.clicks_on("[data-command=retry]").await;
    open.is("Paused before give").await;
    open.clicks_on("[data-command=continue]").await;
    open.is("All steps ran").await;
    open.has("#rows tbody td:last-child", "120.5").await;

    open.clicks_on("#back").await;
    open.has("#name", "watch").await;
    // They are those of the last run until there is another.
    open.select("each").await;
    expect(&errors).to_have_count(3).await.unwrap();
    open.start("").await;
    open.is("Ended (3 rows").await;
    expect(&failed).to_be_hidden().await.unwrap();
    let bot = std::fs::read_to_string(open.file.with_file_name("product.json")).unwrap();
    let bot: Value = serde_json::from_str(&bot).unwrap();
    let fields = json!({ "text": { "at": "p.description" }, "price": { "at": "p.price", "clean": [{ "number": "." }] } });
    assert_eq!(bot["steps"][1]["fields"], fields);
    open.end().await;
}

/// The bot goes on after the error itself, so nothing but its place says where to pause.
#[tokio::test(flavor = "multi_thread")]
async fn edt_24_a_bot_pauses_in_the_round_that_failed() {
    let detail = "<!doctype html><ul><li><b>1</b><li><b>2</b><li>3<li>4</ul>";
    let pages = [
        ("/", 200, LIST),
        ("/1", 200, detail),
        ("/2", 200, detail),
        ("/3", 200, detail),
    ];
    let site = serve(&pages).await;
    let read = json!({ "id": "read", "do": "extract", "timeout": 100, "onError": "continue", "fields": { "n": { "at": "b" } } });
    let steps = [
        json!({ "id": "all", "do": "each", "at": "li", "steps": [read, { "id": "give", "do": "emit" }] }),
    ];
    let output = json!({ "n": { "type": "string" } });
    let open = products("rounds", &site, output, &steps).await;
    open.start("").await;
    open.is("Ended (12 rows").await;
    open.select("each").await;
    open.failed("Row 1: product.json: read in all[3]: ").await;
    open.clicks_on(&format!("{FAILED} button")).await;
    // Not at the third, which fails before it.
    open.is("Failed at read in all[3]: ").await;
    open.has("#from option:checked", &format!("row 1: {site}/1"))
        .await;

    // Somebody mended it meanwhile.
    open.clicks_on("#back").await;
    open.has("#name", "watch").await;
    let file = open.file.with_file_name("product.json");
    let bot = std::fs::read_to_string(&file).unwrap();
    let mended = bot.replace(r#""b""#, r#"":self""#);
    assert_ne!(mended, bot);
    std::fs::write(&file, mended).unwrap();
    open.select("each").await;
    open.clicks_on(&format!("{FAILED} button")).await;
    open.is("Paused before give in all[3]").await;
    open.has("#problem", "read in all[3] did not fail this time")
        .await;
    open.end().await;
}

/// A value that is read alone, as on the page of one product, needs an `emit` that nobody asked for.
#[tokio::test(flavor = "multi_thread")]
async fn edt_5_a_lost_row_is_given_out_with_a_button() {
    let read = |id: &str| json!({ "id": id, "do": "extract", "fields": { "name": { "at": "b" } } });
    let goto = json!({ "id": "open", "do": "goto", "url": "http://127.0.0.1:9/" });
    let bot = |steps: Value| {
        let output = json!({ "name": { "type": "string" } });
        json!({ "rado": 1, "name": "lost", "output": output, "steps": [goto, steps] })
    };
    // Alone, and on another page in a loop.
    let visit = json!({ "id": "visit", "do": "visit", "at": "a", "steps": [read("read")] });
    let each = json!({ "id": "each", "do": "each", "at": "li", "steps": [visit] });
    let cases = [(read("read"), "/steps/2/do"), (each, "/steps/1/steps/1/do")];
    for (steps, place) in cases {
        let open = Open::new("lost", Some(bot(steps)), IDLE).await;
        let mend = open.tab.locator("#problems .mend");
        expect(&mend).to_have_text("Add emit").await.unwrap();
        mend.click().await.unwrap();
        expect(&mend).to_have_count(0).await.unwrap();
        assert_eq!(open.saved().await.pointer(place), Some(&json!("emit")));
        assert_eq!(open.chosen().await, "emit");
        open.end().await;
    }
}
