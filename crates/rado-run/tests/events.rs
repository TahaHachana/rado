//! What a run reports of its steps, in Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::collections::BTreeSet;

use rado_bot::Bot;
use rado_run::{Event, Next, Options, Plan};
use serde_json::{Value, json};

const PAGE: &str = "<h1>Shop</h1><ul><li><a href=/item>One</a><li><a href=/item>Two</a></ul>
    <form><input id=text><select><option>Red<option>Blue</select><input type=checkbox></form>
    <button id=more onclick=\"this.remove(); document.body.append('more')\">More</button>
    <a id=go href=/item>Go</a>";

/// Runs `steps`. Gives the events of steps without their times, and which steps the rows came
/// from.
async fn run(steps: Value) -> (Vec<Value>, Vec<Value>) {
    let base = common::serve(&[("/", 200, PAGE), ("/item", 200, "<h1>Item</h1>")]).await;
    let bot = json!({
        "rado": 1,
        "name": "test",
        "inputs": {
            "base": { "type": "string" },
            "pass": { "type": "string", "secret": true },
        },
        "output": {
            "a": { "type": "string" },
            "b": { "type": "string" },
            "list": { "type": "list", "items": { "type": "object", "fields": {
                "name": { "type": "string" } } } },
        },
        "settings": { "timeout": 200 },
        "steps": steps,
    });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let inputs = json!({ "base": base, "pass": "hunter 22" });
    let plan = Plan::new(&bot, inputs.as_object().unwrap()).unwrap();
    let page = common::page().await.unwrap();
    let mut events = Vec::new();
    let mut rows = Vec::new();
    let mut on_event = |event: Event<'_>| {
        match event {
            Event::Started(start) => events.push(start.to_json()),
            Event::Ended(end) => events.push(end.to_json()),
            Event::Row {
                number, step, from, ..
            } => rows.push(json!({ "number": number, "step": step, "from": from })),
            _ => {}
        }
        Next::Continue(())
    };
    let options = Options::default();
    plan.run(&page, &options, &mut on_event).await;
    let text = Value::from(events).to_string().replace(&base, "");
    let mut events: Vec<Value> = serde_json::from_str(&text).unwrap();
    let mut last = 0.0;
    for event in &mut events {
        let event = event.as_object_mut().unwrap();
        let at = event.remove("at").unwrap().as_f64().unwrap();
        if let Some(ms) = event.remove("ms") {
            // Events come in the order that they happen.
            let end = at + ms.as_f64().unwrap();
            assert!(end >= last - 0.02, "{end} after {last}");
            last = end;
        }
    }
    (events, rows)
}

fn open() -> Value {
    json!({ "id": "open", "do": "goto", "url": "${input.base}/" })
}

/// The end of the step with this id, the first time.
fn end<'e>(events: &'e [Value], id: &str) -> &'e Value {
    let mut ends = events.iter().filter(|e| e["event"] == "step");
    ends.find(|e| e["step"] == id).unwrap()
}

#[tokio::test]
async fn trc_2_every_step_type_has_an_event() {
    let steps = json!([
        open(),
        { "id": "text", "do": "fill", "at": "#text", "value": "hello" },
        { "id": "color", "do": "select", "at": "select", "option": "Blue" },
        { "id": "box", "do": "check", "at": "[type=checkbox]" },
        { "id": "tab", "do": "press", "key": "Tab" },
        { "id": "down", "do": "scroll", "at": "#go" },
        { "id": "more", "do": "load_more", "at": "#more" },
        { "id": "code", "do": "js", "code": "1 + 1", "to": "var.v" },
        { "id": "put", "do": "set", "fields": { "a": "${var.v}" } },
        { "id": "h", "do": "within", "at": ["h6", "h1"], "steps": [
            { "id": "title", "do": "extract", "fields": { "b": {} } }] },
        { "id": "or", "do": "try", "any": [
            [{ "id": "no", "do": "click", "at": "#no" }],
            [{ "id": "yes", "do": "wait", "ms": 1 }]] },
        { "id": "go", "do": "click", "at": "a" },
        { "id": "return", "do": "back" },
        { "id": "forth", "do": "forward" },
        { "id": "return-2", "do": "back" },
        { "id": "again", "do": "reload" },
        { "id": "over", "do": "hover", "at": "#go" },
        { "id": "tint", "do": "style", "at": "li", "set": { "color": "red" } },
        { "id": "drop", "do": "remove", "at": "#none", "optional": true },
        { "id": "pages", "do": "paginate", "next": "#no", "steps": [
            { "id": "items", "do": "each", "at": "li", "into": "list", "steps": [
                { "id": "name", "do": "extract", "fields": { "name": { "at": "a" } } }] }] },
        { "id": "twice", "do": "while", "when": { "exists": "h1" }, "max": 2, "steps": [] },
        { "id": "colors", "do": "each_option", "at": "select", "max": 1, "steps": [
            { "id": "shade", "do": "set", "fields": { "a": "${loop.option}" } }] },
        { "id": "if", "do": "if", "when": { "exists": "h6" }, "steps": [
            { "id": "never", "do": "wait", "ms": 1 }] },
        { "id": "look", "do": "visit", "at": "#go", "steps": [{ "id": "save", "do": "emit" }] },
        { "id": "login", "do": "session", "action": "load" },
        { "id": "end", "do": "stop", "message": "done" },
    ]);
    let (events, _) = run(steps).await;
    let facts = |id: &str| end(&events, id)["facts"].clone();
    for (id, expected) in [
        ("open", json!({ "url": "/" })),
        (
            "text",
            json!({ "value": "hello", "selector": "#text", "matched": 1 }),
        ),
        (
            "color",
            json!({ "option": "Blue", "selector": "select", "matched": 1 }),
        ),
        (
            "box",
            json!({ "checked": true, "selector": "[type=checkbox]", "matched": 1 }),
        ),
        ("over", json!({ "selector": "#go", "matched": 1 })),
        ("drop", json!({ "matched": 0 })),
        ("tab", json!({ "key": "Tab" })),
        ("down", json!({ "selector": "#go", "matched": 1 })),
        (
            "more",
            json!({ "selector": "#more", "matched": 1, "end": "missing", "times": 1 }),
        ),
        ("code", json!({ "vars": { "v": 2 } })),
        ("put", json!({ "row": { "a": 2 } })),
        ("h", json!({ "selector": "h1", "matched": 1 })),
        ("title", json!({ "fields": { "b": { "value": "Shop" } } })),
        ("or", json!({ "alternative": 1 })),
        ("no", Value::Null),
        // SEL-5: it acts on the first of three.
        (
            "go",
            json!({ "selector": "a", "matched": 3, "url": "/item" }),
        ),
        ("return", json!({ "url": "/" })),
        ("again", json!({ "url": "/" })),
        ("pages", json!({ "end": "missing", "times": 1 })),
        (
            "items",
            json!({ "selector": "li", "matched": 2, "times": 2 }),
        ),
        (
            "name",
            json!({ "fields": { "name": { "selector": "a", "matched": 1, "value": "One" } } }),
        ),
        ("twice", json!({ "end": "max", "times": 2 })),
        (
            "colors",
            json!({ "selector": "select", "matched": 1, "times": 1 }),
        ),
        ("if", json!({ "holds": false })),
        (
            "look",
            json!({ "selector": "#go", "matched": 1, "url": "/item" }),
        ),
        ("save", json!({ "number": 1 })),
        ("login", json!({ "nothing": "no --session" })),
        ("end", json!({ "message": "done" })),
    ] {
        assert_eq!(facts(id), expected, "{id}");
        let outcome = match id {
            "no" => "failed",
            "end" => "stopped",
            _ => "ok",
        };
        assert_eq!(end(&events, id)["outcome"], outcome, "{id}");
    }
    assert_eq!(end(&events, "no")["error"]["code"], "not_found");
    assert_eq!(end(&events, "name")["position"], "pages[0].items[0]");

    // `fail` ends a run, and those that need files or a site have tests of their own.
    let mut seen: BTreeSet<_> = events.iter().map(|e| e["do"].as_str().unwrap()).collect();
    seen.extend(["fail", "download", "screenshot", "pdf", "upload", "cookies"]);
    let all: BTreeSet<_> = rado_bot::Action::defs().iter().map(|d| d.name).collect();
    assert_eq!(seen, all);

    // Those that hold others have a start too.
    let starts = events.iter().filter(|e| e["event"] == "start");
    let starts: Vec<_> = starts.map(|e| e["step"].as_str().unwrap()).collect();
    assert_eq!(
        starts,
        ["h", "or", "pages", "items", "twice", "colors", "if", "look"]
    );
}

#[tokio::test]
async fn trc_2_steps_are_numbered_and_know_the_step_around_them() {
    let steps = json!([
        open(),
        { "id": "items", "do": "each", "at": "li", "steps": [
            { "id": "name", "do": "extract", "fields": { "a": { "at": "a" } } },
            { "id": "save", "do": "emit" }] },
        { "id": "last", "do": "emit" },
    ]);
    let (events, rows) = run(steps).await;
    let tree: Vec<_> = events
        .iter()
        .map(|e| json!([e["event"], e["n"], e["parent"], e["step"], e["position"]]))
        .collect();
    let expected = json!([
        ["step", 1, null, "open", null],
        ["start", 2, null, "items", null],
        ["step", 3, 2, "name", "items[0]"],
        ["step", 4, 2, "save", "items[0]"],
        ["step", 5, 2, "name", "items[1]"],
        ["step", 6, 2, "save", "items[1]"],
        ["step", 2, null, "items", null],
        ["step", 7, null, "last", null],
    ]);
    assert_eq!(Value::from(tree), expected);
    // What an iteration set is dropped at its end (ROW-2).
    let expected = json!([
        { "number": 1, "step": 4, "from": { "a": [3] } },
        { "number": 2, "step": 6, "from": { "a": [5] } },
        { "number": 3, "step": 7, "from": {} },
    ]);
    assert_eq!(Value::from(rows), expected);
}

#[tokio::test]
async fn trc_2_events_say_how_steps_failed() {
    let steps = json!([
        open(),
        { "id": "put", "do": "set", "fields": { "a": "old" } },
        { "id": "twice", "do": "if", "when": { "exists": "h1" }, "retry": 1, "onError": "continue", "steps": [
            { "id": "change", "do": "set", "fields": { "a": "new" } },
            { "id": "no", "do": "click", "at": "#no" }] },
        { "id": "items", "do": "each", "at": "li", "max": 1, "steps": [
            { "id": "in", "do": "within", "at": "a", "steps": [
                { "id": "skip", "do": "click", "at": "#no", "onError": "skip" }] }] },
        { "id": "save", "do": "emit" },
        { "id": "end", "do": "fail", "message": "enough" },
    ]);
    let (events, rows) = run(steps).await;
    let twice = end(&events, "twice");
    assert_eq!(twice["outcome"], "absorbed");
    assert_eq!(twice["attempts"], 2);
    assert_eq!(twice["error"]["step"], "no");
    assert_eq!(end(&events, "no")["outcome"], "failed");
    assert_eq!(events.iter().filter(|e| e["step"] == "no").count(), 2);
    assert_eq!(end(&events, "skip")["outcome"], "absorbed");
    assert_eq!(end(&events, "in")["outcome"], "skipped");
    assert_eq!(end(&events, "items")["outcome"], "ok");
    assert_eq!(end(&events, "end")["outcome"], "failed");
    assert_eq!(end(&events, "end")["error"]["message"], "enough");
    // The second attempt set the field last, and its step failed later.
    let mut changes = events.iter().filter(|e| e["step"] == "change");
    let last = changes.next_back().unwrap()["n"].clone();
    assert_eq!(rows[0]["from"]["a"], json!([last]));
}

#[tokio::test]
async fn saf_1_events_have_no_secrets() {
    let long = format!("{}${{input.pass}}", "x".repeat(195));
    let steps = json!([
        open(),
        { "id": "text", "do": "fill", "at": "#text", "value": "${input.pass}" },
        { "id": "read", "do": "extract", "fields": { "a": { "at": "#text", "get": "value" } } },
        // It is cut in the middle of the secret.
        { "id": "put", "do": "set", "fields": { "b": long }, "vars": { "v": { "p": ["${input.pass}"] } } },
        { "id": "code", "do": "js", "code": "input.pass", "to": "var.v" },
        { "id": "at", "do": "click", "at": "[title='${input.pass}']", "onError": "continue" },
        // Taken apart, it would show the secret in two halves.
        { "id": "apart", "do": "click", "at": "p ${input.pass} b", "onError": "continue" },
        { "id": "go", "do": "goto", "url": "/item?p=${input.pass}" },
        { "id": "end", "do": "fail", "message": "with ${input.pass}" },
    ]);
    let (events, _) = run(steps).await;
    assert_eq!(end(&events, "end")["error"]["message"], "with ***");
    assert_eq!(end(&events, "text")["facts"]["value"], "***");
    assert_eq!(end(&events, "go")["facts"]["url"], "/item?p=***");
    assert_eq!(end(&events, "apart")["error"]["facts"].get("tried"), None);
    let text = Value::from(events).to_string();
    assert!(!text.contains("hunt"), "{text}");
}

#[tokio::test]
async fn trc_2_a_failed_extract_says_how_far_it_got() {
    let steps = json!([
        open(),
        { "id": "read", "do": "extract", "onError": "continue", "fields": {
            "a": { "at": "h1" },
            "b": { "at": "h1", "clean": [{ "match": "[0-9]+" }] } } },
    ]);
    let (events, _) = run(steps).await;
    let read = end(&events, "read");
    let expected = json!({ "fields": {
        "a": { "selector": "h1", "matched": 1, "value": "Shop" },
        "b": { "selector": "h1", "matched": 1 } } });
    assert_eq!(read["facts"], expected);
    assert_eq!(read["outcome"], "absorbed");
}
