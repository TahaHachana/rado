//! `visit`, in Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::Bot;
use rado_cdp::Page;
use rado_run::{Code, Event, Next, Options, Plan, Summary};
use serde_json::{Value, json};

const LIST: &str = "<h1>list</h1><script>document.title = performance.now()</script>
    <li><a href=/one><b>1</b></a><li><a href=/gone>2</a><li><a href=/two>3</a><li>4";

/// What a run gave, and the page it ran in.
struct Ran {
    rows: Vec<Value>,
    absorbed: Vec<Code>,
    summary: Summary,
    page: Page,
}

async fn run(settings: Value, steps: Value) -> Ran {
    let base = common::serve(&[
        ("/", 200, LIST),
        ("/one", 200, "<h1>one</h1><a href=/two>next</a><i></i>"),
        ("/two", 200, "<h1>two</h1><i></i>"),
        ("/gone", 404, "<h1>gone</h1>"),
        (
            "/fill.js",
            200,
            "document.querySelector('i').textContent = 'script'",
        ),
        ("/with", 200, "<i></i><script src=/fill.js></script>"),
    ])
    .await;
    let mut all = vec![json!({ "id": "open", "do": "goto", "url": "${input.base}/" })];
    all.extend(steps.as_array().unwrap().clone());
    let bot = json!({
        "rado": 1,
        "name": "test",
        "inputs": { "base": { "type": "string" } },
        "output": { "a": { "type": "string" }, "b": { "type": "string" } },
        "settings": settings,
        "steps": all,
    });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let inputs = json!({ "base": base });
    let plan = Plan::new(&bot, inputs.as_object().unwrap()).unwrap();
    let page = common::page().await.unwrap();
    let (mut rows, mut absorbed) = (Vec::new(), Vec::new());
    let mut on_event = |event: Event<'_>| {
        match event {
            Event::Row { row, .. } => rows.push(Value::Object(row.clone())),
            Event::Absorbed(error) => absorbed.push(error.code),
            _ => {}
        }
        Next::Continue(())
    };
    let summary = plan.run(&page, &Options::default(), &mut on_event).await;
    Ran {
        rows,
        absorbed,
        summary,
        page,
    }
}

fn read(id: &str, field: &str, at: &str) -> Value {
    json!({ "id": id, "do": "extract", "fields": { field: { "at": at } } })
}

fn column(rows: &[Value], name: &str) -> Vec<Value> {
    rows.iter().map(|row| row[name].clone()).collect()
}

#[tokio::test]
async fn nav_1_a_list_and_its_detail_pages() {
    let ran = run(
        json!({ "timeout": 500 }),
        json!([
            { "id": "title", "do": "extract", "fields": { "b": { "at": "h1" } } },
            { "id": "items", "do": "each", "at": "li", "steps": [
                read("name", "a", ":self"),
                // The third is not there, and the last is not a link.
                { "id": "detail", "do": "visit", "at": ["b", "a", ":self"], "onError": "skip", "steps": [
                    read("heading", "b", "h1"),
                ] },
                { "id": "save", "do": "emit" },
            ] },
            // Detail fields reach the row; the scope is the list again.
            { "id": "one", "do": "visit", "url": "/one", "steps": [
                { "id": "deeper", "do": "visit", "at": "a", "steps": [read("two", "a", "h1")] },
                read("back", "b", "h1"),
            ] },
            { "id": "last", "do": "emit" },
        ]),
    )
    .await;
    assert!(ran.summary.error.is_none(), "{:?}", ran.summary.error);
    assert_eq!(column(&ran.rows, "a"), ["1", "3", "two"]);
    assert_eq!(column(&ran.rows, "b"), ["one", "two", "one"]);
    assert_eq!(ran.absorbed, [Code::HttpError, Code::InvalidValue]);
    assert!(ran.page.url().ends_with('/'), "{}", ran.page.url());
    assert_eq!(ran.page.context().pages().len(), 1);
}

#[tokio::test]
async fn nav_1_the_tab_closes_when_a_step_fails_or_ends_the_run() {
    let ending = [
        json!({ "id": "x", "do": "fail", "message": "no" }),
        json!({ "id": "x", "do": "stop" }),
    ];
    for step in ending {
        let steps = json!([{ "id": "v", "do": "visit", "url": "/one", "steps": [step] }]);
        let ran = run(json!({}), steps).await;
        assert_eq!(ran.page.context().pages().len(), 1);
    }
    let steps = json!([{ "id": "v", "do": "visit", "url": "file:///etc/passwd", "steps": [] }]);
    let error = run(json!({}), steps).await.summary.error.unwrap();
    assert_eq!(error.code, Code::InvalidValue, "{error:?}");
}

#[tokio::test]
async fn nav_1_settings_apply_in_the_new_tab() {
    let ran = run(
        json!({ "timeout": 300, "block": { "types": ["script"] },
                "initScript": "window.mine = 'init'" }),
        json!([
            { "id": "v", "do": "visit", "url": "/with", "steps": [
                { "id": "init", "do": "wait", "for": { "js": "window.mine === 'init'" } },
                { "id": "from", "do": "wait", "for": { "js": "document.referrer === input.base + '/'" } },
                read("text", "a", "i"),
            ] },
            { "id": "save", "do": "emit" },
        ]),
    )
    .await;
    assert!(ran.summary.error.is_none(), "{:?}", ran.summary.error);
    assert_eq!(ran.rows[0]["a"], "");
}
