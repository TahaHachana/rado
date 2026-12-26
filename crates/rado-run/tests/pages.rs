//! `paginate`, `load_more` and `scroll` to the end, in Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::time::Instant;

use rado_bot::Bot;
use rado_run::{Code, Error, Event, LoopEnd, Next, Options, Plan};
use serde_json::{Value, json};

struct Ran {
    /// The field `a` of each row.
    rows: Vec<Value>,
    ends: Vec<(LoopEnd, usize)>,
    error: Option<Error>,
}

async fn run(routes: &[(&str, u16, &str)], steps: Value) -> Ran {
    let base = common::serve(routes).await;
    let mut all = vec![json!({ "id": "open", "do": "goto", "url": "${input.base}/" })];
    all.extend(steps.as_array().unwrap().clone());
    let bot = json!({
        "rado": 1,
        "name": "test",
        "inputs": { "base": { "type": "string" } },
        "output": { "a": { "type": "string" }, "b": { "type": "string" } },
        "settings": { "timeout": 5000 },
        "steps": all,
    });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let inputs = json!({ "base": base });
    let plan = Plan::new(&bot, inputs.as_object().unwrap()).unwrap();
    let page = common::page().await.unwrap();
    let (mut rows, mut ends) = (Vec::new(), Vec::new());
    let mut on_event = |event: Event<'_>| {
        match event {
            Event::Row { row, .. } => rows.push(row["a"].clone()),
            Event::LoopEnded { reason, times, .. } => ends.push((reason, times)),
            _ => {}
        }
        Next::Continue(())
    };
    let summary = plan.run(&page, &Options::default(), &mut on_event).await;
    Ran {
        rows,
        ends,
        error: summary.error,
    }
}

/// Emits the text of each `at`.
fn items(at: &str) -> Value {
    json!({ "id": "items", "do": "each", "at": at, "steps": [
        { "id": "read", "do": "extract", "fields": { "a": {} } },
        { "id": "save", "do": "emit" },
    ] })
}

fn paginate(next: &str, steps: Value) -> Value {
    json!({ "id": "pages", "do": "paginate", "next": next, "steps": steps })
}

#[tokio::test]
async fn stp_7_paginate_opens_page_after_page() {
    let routes = [
        (
            "/",
            200,
            "<li>1<li>2</li><a class=next href=/slow2>next</a>",
        ),
        (
            "/slow2",
            200,
            "<li>3</li><a class=next href=/three>next</a>",
        ),
        ("/three", 200, "<li><a href=/detail>4</a></li>"),
        ("/detail", 200, "<h1>detail</h1>"),
    ];
    let mut limited = paginate(".next", json!([items("li")]));
    limited["max"] = json!(2);
    let leaves = paginate(
        ".next",
        json!([
            items("li"),
            { "id": "leave", "do": "goto", "url": "/detail" },
        ]),
    );
    let (all, limited, left) = tokio::join!(
        run(&routes, json!([paginate(".next", json!([items("li")]))])),
        run(&routes, json!([limited])),
        run(&routes, json!([leaves])),
    );
    for ran in [&all, &left] {
        assert!(ran.error.is_none(), "{:?}", ran.error);
        assert_eq!(ran.rows, ["1", "2", "3", "4"]);
        assert_eq!(ran.ends, [(LoopEnd::Missing, 3)]);
    }
    assert_eq!(limited.rows, ["1", "2", "3"]);
    assert_eq!(limited.ends, [(LoopEnd::Max, 2)]);
}

/// Pages drawn by a script that asks a slow server, with a sign that it is loading.
fn app(end: &str) -> String {
    format!(
        "<ul id=u></ul><i id=busy></i><p><button id=next>next</button></p><script>
        let page = 1;
        const draw = () => {{ busy.textContent = '';
            u.innerHTML = `<li>${{page}}a<li>${{page}}b`; next.disabled = false }};
        next.onclick = async () => {{
            if (page === 3) return;
            next.disabled = true; busy.textContent = 'loading';
            await fetch('/slow'); page++; draw();
            if (page === 3) {{ {end} }}
        }};
        setTimeout(draw, 200)</script>"
    )
}

#[tokio::test]
async fn stp_7_paginate_waits_for_pages_drawn_in_place() {
    let cases = [
        ("next.remove()", LoopEnd::Missing),
        ("next.hidden = true", LoopEnd::Hidden),
        ("next.disabled = true", LoopEnd::Disabled),
        (
            "next.parentElement.className = 'disabled'",
            LoopEnd::Disabled,
        ),
        ("", LoopEnd::Unchanged),
    ];
    let runs = cases.map(|(end, reason)| {
        tokio::spawn(async move {
            let page = app(end);
            let routes = [("/", 200, page.as_str()), ("/slow", 200, "x")];
            let ran = run(&routes, json!([paginate("#next", json!([items("li")]))])).await;
            (reason, ran)
        })
    });
    for run in runs {
        let (reason, ran) = run.await.unwrap();
        assert!(ran.error.is_none(), "{reason:?} {:?}", ran.error);
        assert_eq!(ran.rows, ["1a", "1b", "2a", "2b", "3a", "3b"], "{reason:?}");
        assert_eq!(ran.ends, [(reason, 3)]);
    }
}

#[tokio::test]
async fn nav_3_going_back_to_a_page_drawn_in_place() {
    // Going back shows the first page again, whether Chrome kept the page or not. Both have as
    // many items, so counting them would not tell.
    let page = "<ul id=u></ul><button id=next>next</button><script>
        const draw = (n) => u.innerHTML = `<li><a href=/one>${n}</a>`; draw(1);
        next.onclick = () => { draw(2); next.hidden = true };
        onpageshow = (e) => { if (e.persisted) { draw(1); next.hidden = false } }</script>";
    let steps = json!([paginate(
        "#next",
        json!([
            { "id": "items", "do": "each", "at": "li", "steps": [
                { "id": "read", "do": "extract", "fields": { "a": { "at": "a" } } },
                { "id": "item", "do": "click", "at": "a" },
                { "id": "save", "do": "emit" },
            ] },
        ])
    )]);
    let mut ran = run(&[("/", 200, page), ("/one", 200, "<h1>one</h1>")], steps).await;
    assert_eq!(ran.rows, ["1", "2"]);
    let error = ran.error.take().expect("the run cannot go on");
    assert_eq!(error.code, Code::LoopChanged, "{error:?}");
    assert!(error.message.contains("visit"), "{error:?}");
}

#[tokio::test]
async fn row_2_pages_start_from_the_row_before_the_loop() {
    let routes = [
        ("/", 200, "<b>1</b><a href=/two>next</a>"),
        ("/two", 200, "<i>2</i>"),
    ];
    let steps = json!([
        paginate("a", json!([
            { "id": "save", "do": "emit" },
            { "id": "set", "do": "set", "fields": { "a": "page ${loop.index}" } },
            { "id": "again", "do": "emit" },
        ])),
        { "id": "last", "do": "emit" },
    ]);
    let ran = run(&routes, steps).await;
    assert_eq!(
        ran.rows,
        [
            json!(null),
            json!("page 0"),
            json!(null),
            json!("page 1"),
            json!(null)
        ]
    );
}

#[tokio::test]
async fn stp_7_load_more_clicks_until_the_button_is_gone() {
    let page = "<ul id=u><li>1</ul><button id=more>more</button><script>
        more.onclick = async () => { await fetch('/slow');
            u.insertAdjacentHTML('beforeend', `<li>${u.children.length + 1}`);
            if (u.children.length === 4) more.remove() }</script>";
    let routes = [("/", 200, page), ("/slow", 200, "x")];
    let more = |max: Value| {
        json!([
            { "id": "more", "do": "load_more", "at": "#more", "max": max, "pause": 10 },
            items("li"),
        ])
    };
    let mut unlimited = more(json!(9));
    unlimited[0].as_object_mut().unwrap().remove("max");
    let (all, two) = tokio::join!(run(&routes, unlimited), run(&routes, more(json!(2))));
    assert!(all.error.is_none(), "{:?}", all.error);
    assert_eq!(all.rows, ["1", "2", "3", "4"]);
    assert_eq!(all.ends, [(LoopEnd::Missing, 3)]);
    assert_eq!(two.rows, ["1", "2", "3"]);
    assert_eq!(two.ends, [(LoopEnd::Max, 2)]);
}

#[tokio::test]
async fn stp_7_scroll_goes_on_until_nothing_new_loads() {
    let feed = |outer: &str, target: &str| {
        format!(
            "<style>li {{ height: 900px }} #box {{ height: 400px; overflow: auto }}</style>
            {outer}<ul id=u><li>1</ul></div><script>
            let busy = false;
            {target}.addEventListener('scroll', async () => {{
                if (busy || u.children.length === 4) return;
                busy = true; await fetch('/slow'); busy = false;
                u.insertAdjacentHTML('beforeend', `<li>${{u.children.length + 1}}`) }})</script>"
        )
    };
    let (page, inner) = (feed("<div>", "document"), feed("<div id=box>", "box"));
    let scroll = |max: u32| json!([{ "id": "s", "do": "scroll", "until": "end", "max": max, "timeout": 60000 }, items("li")]);
    let start = Instant::now();
    let (page_routes, inner_routes) = (
        [("/", 200, page.as_str()), ("/slow", 200, "x")],
        [("/", 200, inner.as_str()), ("/slow", 200, "x")],
    );
    let (page, inner, two) = tokio::join!(
        run(&page_routes, scroll(20)),
        run(&inner_routes, scroll(20)),
        run(&page_routes, scroll(2)),
    );
    for ran in [page, inner] {
        assert!(ran.error.is_none(), "{:?}", ran.error);
        assert_eq!(ran.rows, ["1", "2", "3", "4"]);
        assert_eq!(ran.ends[0].0, LoopEnd::Unchanged);
    }
    assert_eq!(two.rows, ["1", "2", "3"]);
    assert_eq!(two.ends, [(LoopEnd::Max, 2)]);
    // The end is noticed without waiting for the timeout.
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

#[tokio::test]
async fn stp_7_requests_from_before_a_scroll_may_bring_more() {
    // The first items were asked for before the runner scrolls.
    let page = "<ul></ul><script>
        const items = fetch('/slower');
        onload = async () => { await items;
            document.querySelector('ul').innerHTML = '<li>1<li>2'.replaceAll('<li>', '<li style=height:2000px>'); };
        let more = 1;
        onscroll = () => { if (more-- > 0) document.querySelector('ul').append(
            Object.assign(document.createElement('li'), { textContent: '3' })); };
        </script>";
    let open = "<li>1</li><script>fetch('/never')</script>";
    let steps =
        json!([{ "id": "s", "do": "scroll", "until": "end", "timeout": 60000 }, items("li")]);
    let (page_routes, open_routes) = (
        [("/", 200, page), ("/slower", 200, "x")],
        [("/", 200, open), ("/never", 200, "x")],
    );
    let since = Instant::now();
    let (ran, stays_open) = tokio::join!(
        run(&page_routes, steps.clone()),
        run(&open_routes, steps.clone())
    );
    assert!(ran.error.is_none(), "{:?}", ran.error);
    assert_eq!(ran.rows, ["1", "2", "3"]);
    // One that stays open does not hold it up until the step's timeout.
    assert_eq!(stays_open.rows, ["1"]);
    assert_eq!(stays_open.ends, [(LoopEnd::Unchanged, 1)]);
    assert!(since.elapsed().as_secs() < 30);
}

/// Pages that watch for their end load more when Chrome draws, which can take long on a busy computer.
#[tokio::test]
async fn stp_7_a_page_that_is_slow_to_draw_is_no_end() {
    let page = "<style>li { height: 900px }</style><ul><li>1</ul><p>end</p><script>
        onscroll = () => { const since = performance.now(); while (performance.now() - since < 1500); };
        const list = document.querySelector('ul');
        new IntersectionObserver(([entry], observer) => {
            if (!entry.isIntersecting || list.children.length === 4) return;
            observer.unobserve(entry.target);
            list.insertAdjacentHTML('beforeend', `<li>${list.children.length + 1}`);
            observer.observe(entry.target);
        }).observe(document.querySelector('p'));</script>";
    let steps =
        json!([{ "id": "s", "do": "scroll", "until": "end", "timeout": 60000 }, items("li")]);
    let ran = run(&[("/", 200, page)], steps).await;
    assert!(ran.error.is_none(), "{:?}", ran.error);
    assert_eq!(ran.rows, ["1", "2", "3", "4"]);
}

/// Many pages look only at the first of what they are told at once, which may be old.
#[tokio::test(flavor = "multi_thread")]
async fn stp_7_a_page_that_misses_its_end_is_told_again() {
    let page = "<style>li { height: 900px }</style><ul><li>1</ul><p>end</p><script>
        const list = document.querySelector('ul');
        let missed = 0;
        new IntersectionObserver(([entry], observer) => {
            if (!entry.isIntersecting || list.children.length === 3 || missed++ % 2 === 0) return;
            observer.unobserve(entry.target);
            list.insertAdjacentHTML('beforeend', `<li>${list.children.length + 1}`);
            observer.observe(entry.target);
        }).observe(document.querySelector('p'));</script>";
    let steps = json!([{ "id": "s", "do": "scroll", "until": "end" }, items("li")]);
    let ran = run(&[("/", 200, page)], steps).await;
    assert!(ran.error.is_none(), "{:?}", ran.error);
    assert_eq!(ran.rows, ["1", "2", "3"]);
}

/// A `while` that goes on until the variable `n` is "aaa", and adds an "a" each time.
fn count(more: Value) -> Value {
    let mut step = json!({ "id": "count", "do": "while", "when": { "not": { "equals": ["${var.n}", "aaa"] } }, "steps": [
        { "id": "more", "do": "set", "fields": { "a": "${loop.index}" }, "vars": { "n": "${var.n}a" } },
        { "id": "save", "do": "emit" },
    ] });
    let more = more.as_object().unwrap().clone();
    step.as_object_mut().unwrap().extend(more);
    step
}

#[tokio::test]
async fn stp_17_while_ends_in_each_way() {
    let set = |n: &str| json!({ "id": "n", "do": "set", "vars": { "n": n } });
    let ran = |n: &str, more: Value| {
        let steps = json!([set(n), count(more)]);
        async move { run(&[("/", 200, "x")], steps).await }
    };
    let always = json!({ "equals": [1, 1] });
    let skips = json!({ "steps": [
        { "id": "more", "do": "set", "vars": { "n": "${var.n}a" } },
        { "id": "no", "do": "click", "at": "#no", "timeout": 50, "onError": "skip" },
        { "id": "save", "do": "emit" },
    ] });
    let (three, none, once, max, exact, long, endless, skipped) = tokio::join!(
        ran("", json!({})),
        ran("aaa", json!({})),
        // It runs before it looks.
        ran("aa", json!({ "first": true })),
        ran("", json!({ "max": 2 })),
        ran("", json!({ "max": 3 })),
        ran("", json!({ "when": always, "max": 1200, "steps": [] })),
        ran(
            "",
            json!({ "when": always, "steps": [{ "id": "more", "do": "set", "vars": { "n": "" } }] })
        ),
        ran("", skips),
    );
    for (ran, rows, end) in [
        (three, 3, (LoopEnd::Condition, 3)),
        (none, 0, (LoopEnd::Condition, 0)),
        (once, 1, (LoopEnd::Condition, 1)),
        (max, 2, (LoopEnd::Max, 2)),
        (exact, 3, (LoopEnd::Max, 3)),
        (long, 0, (LoopEnd::Max, 1200)),
        (skipped, 0, (LoopEnd::Condition, 3)),
    ] {
        assert!(ran.error.is_none(), "{:?}", ran.error);
        let expected: Vec<_> = (0..rows).map(|i| json!(i.to_string())).collect();
        assert_eq!((ran.rows, ran.ends), (expected, vec![end]));
    }
    let error = endless.error.unwrap();
    assert_eq!(error.code, Code::LoopLimit, "{error:?}");
    assert!(error.message.contains("1000 times"), "{error:?}");
    assert_eq!(error.step.as_deref(), Some("count"));
}

#[tokio::test]
async fn stp_17_while_goes_from_page_to_page() {
    let routes = [
        ("/", 200, "<h1>1</h1><a href=/two>next</a>"),
        ("/two", 200, "<h1>2</h1><a href=/three>next</a>"),
        ("/three", 200, "<h1>3</h1>"),
    ];
    let steps = json!([
        { "id": "pages", "do": "while", "when": { "exists": "a" }, "steps": [
            { "id": "read", "do": "extract", "fields": { "a": { "at": "h1" } } },
            { "id": "save", "do": "emit" },
            { "id": "next", "do": "click", "at": "a" },
        ] },
        // It is where the loop left it, with the row from before.
        { "id": "last", "do": "extract", "fields": { "b": { "at": "h1" } } },
        { "id": "end", "do": "set", "fields": { "a": "${row.b}" } },
        { "id": "save-last", "do": "emit" },
    ]);
    let ran = run(&routes, steps).await;
    assert!(ran.error.is_none(), "{:?}", ran.error);
    assert_eq!(ran.rows, ["1", "2", "3"]);
    assert_eq!(ran.ends, [(LoopEnd::Condition, 2)]);
}
