//! What is told of elements that a person chooses (EDT-4, EDT-6).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::time::Duration;

use rado_bot::Bot;
use rado_cdp::Page;
use rado_run::{Breakpoint, Control, Debugger, Event, Next, Options, Plan, Resume};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

const SHOP: &str = "<!doctype html><title>Shop</title><body style='margin: 0'>
<style>body *{ min-height: 12px } iframe { width: 300px; height: 80px; border: 0; display: block }</style>
<nav><a href=/>Home</a> <a rel=next href='/?page=2'>Next</a></nav>
<h1>Lamps</h1>
<label>Your name <input name=who></label>
<select name=size><option>Small<option>Big</select>
<label><input type=checkbox id=agree> I agree</label>
<button class='btn css-1x2y3z' type=button>Search</button>
<ul class=books>
  <li class=book><b class=title>One</b> <i class=price>1.50</i> <a href=/1><img src=/1.png alt=Cover width=20 height=20></a>
  <li class=book><b class=title>Two</b> <i class=price>2.50</i> <a href=/2><img src=/2.png alt=Cover width=20 height=20></a>
  <li class=book><b class=title>Three</b> <i class=price>3.50</i> <a href=/3><img src=/3.png alt=Cover width=20 height=20></a>
</ul>
<div id=host></div><iframe id=in src=/inner></iframe>
<script>host.attachShadow({ mode: 'open' }).innerHTML = '<p>Before</p><button id=deep>Deep</button>'</script>";
const INNER: &str =
    "<!doctype html><body style='margin: 0'><p>Hello</p><button id=pay>Pay hunter22</button>";

struct Shop {
    page: Page,
    control: Control,
    paused: UnboundedReceiver<String>,
    picked: UnboundedReceiver<Value>,
}

impl Shop {
    async fn open() -> Self {
        let base = common::serve(&[("/", 200, SHOP), ("/inner", 200, INNER)]).await;
        let bot = json!({ "rado": 1, "name": "pick",
            "inputs": { "key": { "type": "string", "secret": true } },
            "output": { "a": { "type": "string" } },
            "steps": [
                { "id": "open", "do": "goto", "url": base },
                { "id": "books", "do": "each", "at": ".book", "steps": [{ "id": "in", "do": "set", "fields": { "a": "b" } }] },
                { "id": "frame", "do": "within", "at": "#in >> body", "steps": [{ "id": "pay", "do": "set", "fields": { "a": "b" } }] },
            ] });
        let bot = Bot::parse(&bot.to_string()).unwrap();
        let (control, debugger) = Debugger::new(&bot);
        let (pause, paused) = unbounded_channel();
        let (pick, picked) = unbounded_channel();
        let page = common::page().await.unwrap();
        let of = page.clone();
        tokio::spawn(async move {
            let options = Options {
                debugger: Some(debugger),
                ..Default::default()
            };
            let mut on_event = |event: Event<'_>| {
                match event {
                    Event::Paused(at) => drop(pause.send(at.step.to_owned())),
                    Event::Picked(about) => drop(pick.send(about.clone())),
                    _ => {}
                }
                Next::Continue(())
            };
            let inputs = Map::from_iter([("key".to_owned(), json!("hunter22"))]);
            let plan = Plan::new(&bot, &inputs).unwrap();
            plan.run(&of, &options, &mut on_event).await;
        });
        let mut shop = Self {
            page,
            control,
            paused,
            picked,
        };
        shop.paused.recv().await.unwrap();
        shop.to("books").await;
        shop
    }

    async fn to(&mut self, step: &str) {
        self.control.resume(Resume::To(step.into())).unwrap();
        assert_eq!(self.paused.recv().await.unwrap(), step);
    }

    /// Clicks on what an expression gives, and returns what is told of it.
    async fn pick(&mut self, element: &str) -> Value {
        let middle = format!(
            "(() => {{ const e = {element}; const r = e.getBoundingClientRect(); const f = e.ownerDocument.defaultView.frameElement?.getBoundingClientRect() ?? {{ x: 0, y: 0 }}; return [f.x + r.x + r.width / 2, f.y + r.y + r.height / 2]; }})()"
        );
        let (x, y): (f64, f64) = self.page.evaluate(&middle).await.unwrap();
        self.page
            .mouse()
            .click(x, y, Default::default())
            .await
            .unwrap();
        let picked = tokio::time::timeout(Duration::from_secs(10), self.picked.recv());
        picked.await.expect("it is told").unwrap()
    }

    /// Every selector offered for an element must match only that. Returns what is told of it.
    async fn check(&mut self, element: &str) -> Value {
        let told = self.pick(element).await;
        let selectors = told["selectors"].as_array().unwrap();
        assert!(!selectors.is_empty() && selectors.len() <= 6, "{told:#}");
        let html: String = self
            .page
            .evaluate(&format!("({element}).outerHTML"))
            .await
            .unwrap();
        let html = html.replace("hunter22", "***");
        for selector in selectors {
            let found = self.control.find(selector.clone()).await.unwrap();
            assert_eq!(found["matched"], 1, "{element}: {selector}: {found:#}");
            let shown = found["elements"][0]["html"].as_str().unwrap();
            assert!(
                html.starts_with(shown.trim_end_matches("...")),
                "{selector}: {shown}"
            );
        }
        for list in told["lists"].as_array().unwrap() {
            let found = self.control.find(list["selector"].clone()).await.unwrap();
            assert_eq!(found["matched"], list["count"], "{list:#}");
        }
        told
    }
}

fn first(told: &Value) -> &str {
    told["selectors"][0].as_str().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_6_every_selector_that_is_offered_matches_what_was_picked() {
    let mut shop = Shop::open().await;
    shop.control.pick(true).await.unwrap();
    let one = |css: &str| format!("document.querySelector({css:?})");

    let told = shop.check(&one("[rel=next]")).await;
    assert_eq!(
        (first(&told), &told["kind"], &told["isNext"]),
        ("a[rel='next']", &json!("link"), &json!(true))
    );
    let told = shop.check(&one("h1")).await;
    assert_eq!((first(&told), &told["text"]), ("h1", &json!("Lamps")));
    let told = shop.check(&one("[name=who]")).await;
    assert_eq!(
        (first(&told), &told["names"][0], &told["names"][1]),
        ("input[name='who']", &json!("who"), &json!("Your name"))
    );
    let told = shop.check(&one("#agree")).await;
    assert_eq!((first(&told), &told["checked"]), ("#agree", &json!(false)));
    let told = shop.check(&one("button")).await;
    // Not the class that a program made.
    assert!(told["selectors"].as_array().unwrap().len() > 2, "{told:#}");
    assert_eq!(
        (first(&told), &told["kind"]),
        ("button.btn", &json!("button"))
    );
    // The size of a select is its list of options.
    let told = shop.check(&one("select")).await;
    assert_eq!(told["options"], json!(["Small", "Big"]));

    let told = shop.check(&one(".book:nth-child(2) .price")).await;
    let list = json!([{ "selector": "li.book", "tag": "li", "count": 3, "inner": "i.price" }]);
    assert_eq!(told["lists"], list);
    let told = shop.check(&one(".book:nth-child(3) img")).await;
    assert_eq!(
        (&told["kind"], &told["lists"][0]["inner"]),
        (&json!("image"), &json!("img"))
    );

    let told = shop
        .check("document.getElementById('host').shadowRoot.getElementById('deep')")
        .await;
    assert_eq!(first(&told), "#host >> #deep");
    let told = shop
        .check("document.getElementById('in').contentDocument.getElementById('pay')")
        .await;
    assert_eq!(
        (first(&told), &told["text"]),
        ("#in >> #pay", &json!("Pay ***"))
    );
    let url: String = shop
        .page
        .evaluate("location.href + document.querySelector('[name=who]').matches(':focus')")
        .await
        .unwrap();
    assert!(url.ends_with("/false"), "{url}");

    // In a loop they start from its element, and elsewhere from the page.
    shop.to("in").await;
    shop.control.pick(true).await.unwrap();
    let told = shop.check(&one(".book .title")).await;
    assert_eq!((first(&told), &told["lists"]), ("b.title", &json!([])));
    let told = shop.check(&one(".book")).await;
    assert_eq!(first(&told), ":self");
    let told = shop.check(&one(".book:nth-child(2) .title")).await;
    assert!(first(&told).starts_with(":page "), "{told:#}");
    assert_eq!(told["lists"][0]["selector"], ":page li.book");
    let told = shop
        .check("document.getElementById('in').contentDocument.getElementById('pay')")
        .await;
    assert_eq!(first(&told), ":page #in >> #pay");

    // In an iframe too.
    shop.to("pay").await;
    shop.control.pick(true).await.unwrap();
    let told = shop
        .check("document.getElementById('in').contentDocument.querySelector('p')")
        .await;
    assert_eq!(first(&told), "p");
    let told = shop.check(&one("h1")).await;
    assert_eq!(first(&told), ":page h1");
}

/// The mouse is that of a step that is run, and the page's again when picking ends.
#[tokio::test(flavor = "multi_thread")]
async fn edt_4_steps_can_click_while_picking() {
    let mut shop = Shop::open().await;
    shop.control.pick(true).await.unwrap();
    let step = json!({ "do": "check", "at": "#agree" });
    let done = shop.control.run(step).await.unwrap();
    assert_eq!(done["outcome"], "ok", "{done:#}");
    assert!(
        shop.page
            .evaluate::<bool>("document.getElementById('agree').checked")
            .await
            .unwrap()
    );
    // Steps in it need no ids, and may have those of others.
    let inner = json!([{ "do": "set", "fields": { "a": "1" } }, { "id": "in", "do": "set", "fields": { "a": "2" } }]);
    let step = json!({ "do": "each", "at": ".book", "steps": inner });
    let done = shop.control.run(step).await.unwrap();
    assert_eq!(done["outcome"], "ok", "{done:#}");
    // It goes on.
    let told = shop.check("document.getElementById('agree')").await;
    assert_eq!(told["checked"], true);
    shop.control.pick(false).await.unwrap();
    shop.page.locator("#agree").click().await.unwrap();
    assert!(
        !shop
            .page
            .evaluate::<bool>("document.getElementById('agree').checked")
            .await
            .unwrap()
    );

    // Going on ends it.
    shop.control.pick(true).await.unwrap();
    shop.control
        .add_breakpoint(Breakpoint {
            step: "in".into(),
            at: None,
        })
        .unwrap();
    shop.control.resume(Resume::Continue).unwrap();
    assert_eq!(shop.paused.recv().await.unwrap(), "in");
    shop.page.locator("#agree").click().await.unwrap();
    assert!(
        shop.page
            .evaluate::<bool>("document.getElementById('agree').checked")
            .await
            .unwrap()
    );
    assert!(shop.picked.try_recv().is_err());
}

/// A step that was tried after the last one is not run again.
#[tokio::test(flavor = "multi_thread")]
async fn dbg_8_a_step_that_was_tried_at_the_end_is_passed() {
    let page = common::page().await.unwrap();
    let count = |id: &str| json!({ "id": id, "do": "js", "code": format!("window.did = (window.did ?? '') + '{id} '") });
    let with = |ids: &[&str]| {
        let steps: Vec<_> = ids.iter().map(|id| count(id)).collect();
        let bot = json!({ "rado": 1, "name": "end", "steps": steps });
        Bot::parse(&bot.to_string()).unwrap()
    };
    let bot = with(&["a"]);
    let (control, debugger) = Debugger::new(&bot);
    control.pause_at_end(true);
    let (pause, mut paused) = unbounded_channel();
    let of = page.clone();
    let ran = tokio::spawn(async move {
        let options = Options {
            debugger: Some(debugger),
            ..Default::default()
        };
        let mut on_event = |event: Event<'_>| {
            if let Event::Paused(at) = event {
                let _ = pause.send(at.step.to_owned());
            }
            Next::Continue(())
        };
        let plan = Plan::new(&bot, &Map::new()).unwrap();
        plan.run(&of, &options, &mut on_event).await.error
    });
    paused.recv().await.unwrap();
    assert!(!control.passed("a").unwrap(), "it is not at the end");
    control.resume(Resume::Continue).unwrap();
    assert_eq!(paused.recv().await.unwrap(), "a");
    let _ = control.replace(&with(&["a", "b", "c", "d"])).unwrap();
    assert!(!control.passed("c").unwrap(), "b is next");
    control.run(count("b")).await.unwrap();
    assert!(control.passed("b").unwrap());
    // It is where it was also in a newer version.
    let _ = control.replace(&with(&["a", "b", "x", "d"])).unwrap();
    control.resume(Resume::Continue).unwrap();
    assert_eq!(paused.recv().await.unwrap(), "d");
    let did: String = page.evaluate("window.did").await.unwrap();
    assert_eq!(did, "a b x d ");
    control.resume(Resume::Continue).unwrap();
    assert_eq!(ran.await.unwrap(), None);
}
