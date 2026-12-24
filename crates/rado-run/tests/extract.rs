//! The `extract` step on real pages (STP-3, ROW-6).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::Bot;
use rado_run::{Code, Error, Event, Next, Options, Plan};
use serde_json::{Value, json};

const PAGE: &str = r#"<base href="/shop/">
<h1 id="t" title="Tip" style="color: rgb(1, 2, 3)">  Red <b>shoes</b><script>1</script>  </h1>
<input id="i" value="typed">
<ul>
  <li><a href="one">One</a> <span>£1.50</span></li>
  <li><a href="/two?x=1">Two</a></li>
  <li><a href="https://other.test/three">Three</a> <span>£3.00</span></li>
</ul>
<div id="host"><template shadowrootmode="open"><i>in shadow</i><i>twice</i></template></div>
<iframe srcdoc="<a href='deep'>framed</a>"></iframe>
<svg><text>drawn</text></svg>
<script>setTimeout(() => document.body.insertAdjacentHTML('beforeend', '<p id=late>late</p>'), 200)</script>"#;

async fn run(steps: Value) -> (Vec<Value>, Option<Error>, String) {
    let base = common::serve(&[("/", 200, PAGE)]).await;
    let mut all = vec![json!({ "id": "open", "do": "goto", "url": base })];
    all.extend(steps.as_array().unwrap().iter().cloned());
    let text = json!({ "type": "string" });
    let bot = json!({
        "rado": 1,
        "name": "test",
        "output": {
            "a": text, "b": text, "c": text, "d": text, "e": text,
            "n": { "type": "integer" },
            "price": { "type": "number" },
            "yes": { "type": "boolean" },
            "url": { "type": "url" },
            "list": { "type": "list", "items": text },
            "urls": { "type": "list", "items": { "type": "url" } },
            "items": { "type": "list", "items": { "type": "object", "fields": {
                "name": text, "url": { "type": "url" }, "price": { "type": "number" } } } },
        },
        "settings": { "timeout": 1000 },
        "steps": all,
    });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let plan = Plan::new(&bot, &Default::default()).unwrap();
    let page = common::page().await.unwrap();
    let mut rows = Vec::new();
    let mut on_event = |event: Event<'_>| {
        if let Event::Row { row, .. } = event {
            let given = row.iter().filter(|(_, value)| !value.is_null());
            rows.push(given.map(|(k, v)| (k.clone(), v.clone())).collect());
        }
        Next::Continue(())
    };
    let summary = plan.run(&page, &Options::default(), &mut on_event).await;
    (rows, summary.error, base)
}

/// The row that extracting `fields` gives.
async fn extract(fields: Value) -> (Value, String) {
    let steps = json!([
        { "id": "read", "do": "extract", "fields": fields },
        { "id": "save", "do": "emit" },
    ]);
    let (mut rows, error, base) = run(steps).await;
    assert!(error.is_none(), "{error:?}");
    (rows.remove(0), base)
}

#[tokio::test]
async fn stp_3_every_way_to_read() {
    let (row, base) = extract(json!({
        "a": { "at": "h1" },
        "b": { "at": "h1 b", "get": "html" },
        "c": { "at": "input", "get": "value" },
        "d": { "at": "h1", "get": "attr:title" },
        "e": { "at": "h1", "get": "css:color" },
        "n": { "at": "li", "get": "count" },
        "yes": { "at": "li.none", "get": "exists" },
        "url": { "at": ["a.none", "li:last a"], "get": "attr:href" },
        "urls": { "at": "li a", "get": "attr:href", "all": true },
        "list": { "at": "li span", "all": true, "clean": [{ "replace": ["£", ""] }] },
    }))
    .await;
    assert_eq!(
        row,
        json!({
            "a": "Red shoes", "b": "shoes", "c": "typed", "d": "Tip", "e": "rgb(1, 2, 3)",
            "n": 3, "yes": false,
            "url": "https://other.test/three",
            "list": ["1.50", "3.00"],
            "urls": [format!("{base}/shop/one"), format!("{base}/two?x=1"), "https://other.test/three"],
        })
    );
}

#[tokio::test]
async fn stp_3_reading_across_shadow_roots_and_iframes() {
    let (row, base) = extract(json!({
        "a": { "at": "#host >> i:last" },
        "list": { "at": "#host >> i", "all": true },
        "n": { "at": "#host >> i", "get": "count" },
        "b": { "at": "iframe >> a" },
        // An iframe with srcdoc has the base of the page around it.
        "url": { "at": "iframe >> a", "get": "attr:href" },
        "c": { "at": "svg text" },
        "d": { "get": "css:display" },
    }))
    .await;
    assert_eq!(
        row,
        json!({
            "a": "twice", "b": "framed", "c": "drawn", "d": "block", "n": 2,
            "url": format!("{base}/shop/deep"),
            "list": ["in shadow", "twice"],
        })
    );
}

#[tokio::test]
async fn stp_3_missing_elements_fail_unless_optional() {
    let (row, _) = extract(json!({
        "a": { "at": "h2", "optional": true, "clean": ["lower"] },
        "b": { "at": "h1", "get": "attr:none", "optional": true },
        "list": { "at": "h2", "all": true, "optional": true },
        // It is added later; the step waits for it.
        "c": { "at": "#late" },
    }))
    .await;
    assert_eq!(row, json!({ "c": "late", "list": [] }));

    for (read, message, selector) in [
        (
            json!({ "at": ["h2", "h3"] }),
            "a: nothing matched h2 or h3 within 100 ms",
            true,
        ),
        (
            json!({ "at": "h1", "get": "attr:none" }),
            "a: h1 has no attr:none within 100 ms",
            true,
        ),
        (
            json!({ "get": "value" }),
            "a: the current element has no value within 100 ms",
            false,
        ),
    ] {
        let step = json!({ "id": "x", "do": "extract", "timeout": 100, "fields": { "a": read } });
        let (_, error, base) = run(json!([step])).await;
        let error = error.unwrap();
        assert_eq!(
            (error.code, error.message.as_str()),
            (Code::NotFound, message)
        );
        assert_eq!(error.facts["field"], "a");
        assert_eq!(error.facts["url"], format!("{base}/"));
        assert_eq!(error.facts.contains_key("selector"), selector);
    }
}

#[tokio::test]
async fn row_4_extract_fills_nested_lists() {
    let (rows, error, base) = run(json!([
        { "id": "each", "do": "each", "at": "li", "into": "items", "steps": [
            { "id": "read", "do": "extract", "fields": {
                "name": { "at": "a" },
                "url": { "at": "a", "get": "attr:href" },
                "price": { "at": "span", "optional": true, "clean": [{ "match": "[0-9.]+" }] },
            } },
        ] },
        { "id": "title", "do": "extract", "fields": { "a": { "at": "h1" } } },
        { "id": "save", "do": "emit" },
    ]))
    .await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(
        rows[0],
        json!({
            "a": "Red shoes",
            "items": [
                { "name": "One", "url": format!("{base}/shop/one"), "price": 1.5 },
                { "name": "Two", "url": format!("{base}/two?x=1"), "price": null },
                { "name": "Three", "url": "https://other.test/three", "price": 3.0 },
            ],
        })
    );
}

#[tokio::test]
async fn a_failed_extract_leaves_the_row_alone() {
    let (rows, error, _) = run(json!([
        { "id": "set", "do": "set", "fields": { "a": "before" } },
        { "id": "read", "do": "extract", "onError": "continue", "fields": {
            "a": { "at": "h1" }, "n": { "at": "h1", "clean": ["floor"] } } },
        { "id": "save", "do": "emit" },
    ]))
    .await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(rows, [json!({ "a": "before" })]);
}
