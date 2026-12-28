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
        Self::with(SHOP).await
    }

    async fn with(html: &str) -> Self {
        let base = common::serve(&[("/", 200, html), ("/inner", 200, INNER)]).await;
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
    let list = &told["lists"][0];
    let about = [
        &list["selector"],
        &list["tag"],
        &list["inner"],
        &list["count"],
    ];
    assert_eq!(json!(about), json!(["li.book", "li", "i.price", 3]));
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

const JOBS: &str = "<!doctype html><title>Jobs</title>
<ul><li class=book><h2><span class=name><a href=/1>Engineer</a> Ada Ltd</span> <span class=place><a href=/berlin>Berlin</a></span></h2>
<ul><li>Contact: <a href=/ada>Ada</a><li><b>E-mail</b>: <a href=/mail>a@b.c</a><li><b>Web</b>: <a href=/web>ada.example</a></ul><div><p>Berlin</p><p><b>Staff:</b> 12 999</p><p>Since 2020</p></div>
<li class=book><h2><span class=name><a href=/2>Tester</a> Bob Ltd</span> <span class=place><a href=/paris>Paris</a></span></h2>
<ul><li><b>E-mail</b>: <a href=/mail2>b@b.c</a><li><b>Web</b>: <a href=/web2>bob.example</a></ul><div><p><b>Staff:</b> 7</p></div></ul><iframe id=in src=/inner></iframe>";

/// What was picked in one item is there in the others too, though they have other texts and lines.
#[tokio::test(flavor = "multi_thread")]
async fn edt_6_in_a_loop_selectors_fit_every_item_first() {
    let mut shop = Shop::with(JOBS).await;
    shop.control.pick(true).await.unwrap();
    let link = "document.querySelector('.name a')";
    // Outside of loops, its text says best which it is.
    let told = shop.check(link).await;
    assert_eq!(first(&told), "a:text_is('Engineer')");

    shop.to("in").await;
    shop.control.pick(true).await.unwrap();
    let told = shop.check(link).await;
    assert_eq!(first(&told), "span.name > a", "{told:#}");
    let told = shop
        .check("document.querySelector('[href=\"/web\"]')")
        .await;
    let web = first(&told).to_owned();
    assert_eq!(web, "li:text_start('Web:') > a", "{told:#}");

    assert_eq!(told["names"][0], "Web", "{told:#}");
    // The label is in the element itself. Narrow spaces stand between thousands.
    let told = shop.check("document.querySelector('p:nth-child(2)')").await;
    let staff = first(&told).to_owned();
    assert_eq!(staff, "p:text_start('Staff:')", "{told:#}");
    assert_eq!(
        (&told["names"][0], &told["number"]["type"]),
        (&json!("Staff"), &json!("integer"))
    );

    // The second has no contact, so its lines have other places.
    shop.to("in").await;
    let found = shop.control.find(json!(web)).await.unwrap();
    assert_eq!(found["matched"], 1, "{found:#}");
    let html = found["elements"][0]["html"].as_str().unwrap();
    assert!(html.contains("bob.example"), "{html}");
    let found = shop.control.find(json!(staff)).await.unwrap();
    assert_eq!(found["matched"], 1, "{found:#}");
}

/// The last lines of a long list are often of another kind.
#[tokio::test(flavor = "multi_thread")]
async fn edt_5_what_only_the_last_lack_is_optional() {
    let row = |n| format!("<tr><td><a class=name href=/{n}>Land {n}</a></td><td>{n}</td></tr>");
    let rows: String = (1..90).map(row).collect();
    let html = format!(
        "<!doctype html><title>L</title><table><tr><th>Country<th>People</tr>{rows}<tr><td>Isle</td><td>–</td></tr>{}</table><iframe id=in src=/inner></iframe>",
        (90..120).map(row).collect::<String>()
    );
    let mut shop = Shop::with(&html).await;
    shop.control.pick(true).await.unwrap();
    let told = shop.pick("document.querySelector('td:nth-child(2)')").await;
    let fields = told["lists"][0]["fields"].as_array().unwrap();
    let people = fields.iter().find(|f| f["names"][0] == "People").unwrap();
    assert_eq!(
        (&people["type"], &people["optional"]),
        (&json!("integer"), &json!(true)),
        "{people:#}"
    );
    let link = fields.iter().find(|f| f["type"] == "url").unwrap();
    assert_eq!(link["optional"], true, "{link:#}");
}

/// The answers of a FAQ are what people came for.
#[tokio::test(flavor = "multi_thread")]
async fn edt_5_what_is_folded_away_is_proposed() {
    let item = |n| {
        format!(
            "<details class=faq><summary>Question {n}</summary><p class=answer>Answer {n}</p><p class=draft style='display:none'>Draft {n}</p></details>"
        )
    };
    let items: String = (1..4).map(item).collect();
    let html = format!(
        "<!doctype html><title>F</title><section>{items}</section><iframe id=in src=/inner></iframe>"
    );
    let mut shop = Shop::with(&html).await;
    shop.control.pick(true).await.unwrap();
    let told = shop.pick("document.querySelector('summary')").await;
    let fields = told["lists"][0]["fields"].as_array().unwrap();
    let values: Vec<_> = fields.iter().map(|field| &field["values"]).collect();
    assert_eq!(
        values,
        [
            &json!(["Question 1", "Question 2", "Question 3"]),
            &json!(["Answer 1", "Answer 2", "Answer 3"]),
        ],
        "{fields:#?}"
    );
    assert_eq!(fields[1]["keep"], true);
    let found = shop.control.find(json!("p.answer")).await.unwrap();
    assert_eq!(found["elements"][0]["text"], "Answer 1", "{found:#}");
}

/// A label needs no colon where there are several lines of that kind.
#[tokio::test(flavor = "multi_thread")]
async fn edt_6_lines_with_a_label_need_no_colon() {
    let html = "<!doctype html><title>Plugin</title><ul class=book><li>\n Version <strong>4.4.4</strong> </li><li>Tested up to <strong>7.2</strong></li>
<li>PHP version <strong>7.4 or higher</strong></li></ul><p>By <b>Ada</b></p><div><p>Engineer <span>Berlin</span></p></div><iframe id=in src=/inner></iframe>";
    let mut shop = Shop::with(html).await;
    shop.control.pick(true).await.unwrap();
    let told = shop
        .check("document.querySelector('li:nth-child(3) strong')")
        .await;
    assert_eq!(first(&told), "li:text_start('PHP version') > strong");
    assert_eq!(told["names"], json!(["PHP version"]));
    // A single one is as likely a value.
    let told = shop.check("document.querySelector('div span')").await;
    assert!(!told.to_string().contains("text_start"), "{told:#}");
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

const AWKWARD: &str = "<!doctype html><html lang=de><title>a</title><style>.x { display: none }</style>
<div class=grid>
<article class='card mt-4'><a href=/a><img src=data:image/gif;base64,R0lGODlhAQABAAAAACw= data-src=/a.png width=9 height=9></a>
  <h3 class='css-1x2y3z'>Alpha 12</h3><span class=price>1.136,75 €</span><span class=stock>3</span><span class=x>secret</span>
  <div class=tags><span class=tag>new</span><span class=tag>red</span></div><a href=/a class=more>Mehr</a><button>Kaufen</button></article>
<article class='card mt-4'><a href=/b><img src=data:image/gif;base64,R0lGODlhAQABAAAAACw= data-src=/b.png width=9 height=9></a>
  <h3 class='css-1x2y3z'>Beta 7</h3><span class=price>99 €</span><span class='sale'>-10%</span><span class=stock>12</span>
  <div class=tags><span class=tag>red</span></div><a href=/b class=more>Mehr</a><button>Kaufen</button></article>
<article class='card mt-4'><a href=/c><img src=data:image/gif;base64,R0lGODlhAQABAAAAACw= data-src=/c.png width=9 height=9></a>
  <h3 class='css-1x2y3z'>Gamma 007</h3><span class=price></span><span class=stock>0</span>
  <div class=tags></div><a href=/c class=more>Mehr</a><button>Kaufen</button></article>
</div>
<table><tr><th>Time</th><th>Fare</th><th>Room</th></tr>
<tr><td>09:32</td><td>58.00 CHF</td><td>Room 1</td></tr><tr><td>07:02</td><td>1'074.50 CHF</td><td>Room 2</td></tr></table>
<ul class=plain><li>One</li><li>Two</li></ul>
<div class=quote><span>by <small class=author>Ada</small> <a href=/ada>(about)</a></span> <a class=full title='A long title' href=/ada>A long...</a>
  <div class=topics>Tags: <meta content=x><a class=topic href=/t1>one</a> <a class=topic href=/t2>two</a></div></div>
<div class=quote><span>by <small class=author>Bob</small> <a href=/bob>(about)</a></span> <a class=full title='Short' href=/bob>Short</a>
  <div class=topics>Tags: <meta content=x><a class=topic href=/t3>three</a></div></div>";

/// Fields fit all the elements, not only the one that was picked.
#[tokio::test(flavor = "multi_thread")]
async fn edt_5_fields_are_proposed_for_all_alike_elements() {
    let mut shop = Shop::with(AWKWARD).await;
    shop.control.pick(true).await.unwrap();
    let told = shop.pick("document.querySelector('h3')").await;
    let list = &told["lists"][0];
    assert_eq!(
        (&list["selector"], &list["count"]),
        (&json!("article.card"), &json!(3))
    );
    let field = |name: &str| {
        let fields = list["fields"].as_array().unwrap();
        let found = fields.iter().find(|field| field["names"][0] == name);
        found
            .unwrap_or_else(|| panic!("no {name}: {list:#}"))
            .clone()
    };
    let is = |name: &str, expected: Value| {
        let mut found = field(name);
        found.as_object_mut().unwrap().remove("names");
        assert_eq!(found, expected, "{name}");
    };
    is(
        "title",
        json!({ "at": "h3", "type": "string", "keep": true, "values": ["Alpha 12", "Beta 7", "Gamma 007"] }),
    );
    is(
        "price",
        json!({ "at": "span.price", "type": "number", "keep": true, "optional": true, "clean": [{ "number": "," }], "values": ["1.136,75 €", "99 €", ""] }),
    );
    is(
        "stock",
        json!({ "at": "span.stock", "type": "integer", "keep": true, "values": ["3", "12", "0"] }),
    );
    // Only one has it.
    is(
        "sale",
        json!({ "at": "span.sale", "type": "integer", "keep": true, "optional": true, "clean": [{ "number": "." }], "values": [null, "-10%", null] }),
    );
    is(
        "tags",
        json!({ "at": "div.tags > span.tag", "all": true, "type": "list", "keep": true, "optional": true, "values": ["new, red", "red", ""] }),
    );
    is(
        "more",
        json!({ "at": "a.more", "type": "string", "keep": false, "values": ["Mehr", "Mehr", "Mehr"] }),
    );
    let image = field("image");
    assert_eq!(
        (&image["at"], &image["get"], &image["type"]),
        (&json!("img"), &json!("attr:data-src"), &json!("url"))
    );
    let all = list["fields"].to_string();
    assert!(!all.contains("Kaufen") && !all.contains("secret"), "{all}");

    let told = shop.pick("document.querySelector('td')").await;
    let list = &told["lists"][0];
    let found = shop.control.find(list["selector"].clone()).await.unwrap();
    assert_eq!(
        (&list["count"], &found["matched"]),
        (&json!(2), &json!(2)),
        "the header is no row"
    );
    let fields: Vec<_> = list["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| json!([field["names"][0], field["type"], field["clean"]]))
        .collect();
    assert_eq!(
        json!(fields),
        json!([["Time", "string", null], ["Fare", "number", [{ "number": "." }]], ["Room", "string", null]])
    );

    let told = shop.pick("document.querySelector('.plain li')").await;
    assert_eq!(
        told["lists"][0]["fields"],
        json!([{ "names": ["text"], "at": ":self", "type": "string", "keep": true, "values": ["One", "Two"] }])
    );

    // A label beside a list, a text that was cut, and a link that is there twice.
    let told = shop.pick("document.querySelector('.author')").await;
    let fields = told["lists"][0]["fields"].as_array().unwrap();
    let kept = fields.iter().filter(|field| field["keep"] == true);
    let kept: Vec<_> = kept
        .map(|field| json!([field["at"], field["get"], field["all"], field["values"]]))
        .collect();
    let base = shop.page.url();
    let url = |page: &str| format!("{}{page}", base.trim_end_matches('/'));
    assert_eq!(
        json!(kept),
        json!([
            ["small.author", null, null, ["Ada", "Bob"]],
            ["span > a", "attr:href", null, [url("/ada"), url("/bob")]],
            ["a.full", "attr:title", null, ["A long title", "Short"]],
            ["div.topics > a.topic", null, true, ["one, two", "three"]],
        ])
    );
}

/// Only what the last selector matches is outlined, however fast they follow each other.
#[tokio::test(flavor = "multi_thread")]
async fn edt_6_only_the_last_selector_is_outlined() {
    let shop = Shop::with("<ul><li><b>One</b></li><li><b>Two</b></li><li>Three</li></ul>").await;
    let outlined = "document.getAnimations().map((a) => a.effect.target.textContent)";
    for (selector, expected) in [
        ("b", vec!["One", "Two"]),
        ("li:last-child", vec!["Three"]),
        ("b", vec!["One", "Two"]),
    ] {
        shop.control.find(json!(selector)).await.unwrap();
        let mut texts: Vec<String> = shop.page.evaluate(outlined).await.unwrap();
        texts.sort();
        assert_eq!(texts, expected, "{selector}");
    }
}
