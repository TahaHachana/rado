//! `if`, `try` and `js`, in Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::Bot;
use rado_run::{Code, Error, Event, Next, Options, Plan};
use serde_json::{Value, json};

const PAGE: &str = "<h1>Title</h1><p id=p class=on>text</p><li>1<li>2</li>
    <script>const boom = () => { throw new Error('from the page') }</script>";

/// Runs `steps`, then emits a row. Gives the rows, or the error.
async fn run(steps: Value) -> Result<Vec<Value>, Error> {
    let base = common::serve(&[
        ("/", 200, PAGE),
        ("/slow", 200, "<h1>Other</h1>"),
        ("/data", 200, r#"{"n":5}"#),
    ])
    .await;
    let mut all = vec![json!({ "do": "goto", "url": "${input.base}/" })];
    all.extend(steps.as_array().unwrap().clone());
    all.push(json!({ "do": "emit" }));
    let mut next = 0;
    for step in &mut all {
        name(step, &mut next);
    }
    let bot = json!({
        "rado": 1,
        "name": "test",
        "inputs": {
            "base": { "type": "string" },
            "n": { "type": "integer", "default": 2 },
        },
        "output": {
            "a": { "type": "string" },
            "n": { "type": "number" },
            "list": { "type": "list", "items": { "type": "string" } },
        },
        "settings": { "timeout": 500 },
        "steps": all,
    });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let inputs = json!({ "base": base });
    let plan = Plan::new(&bot, inputs.as_object().unwrap()).unwrap();
    let page = common::page().await.unwrap();
    let mut rows = Vec::new();
    let mut on_event = |event: Event<'_>| {
        if let Event::Row { row, .. } = event {
            rows.push(Value::Object(row.clone()));
        }
        Next::Continue(())
    };
    let summary = plan.run(&page, &Options::default(), &mut on_event).await;
    summary.error.map_or(Ok(rows), Err)
}

/// Gives every step without an id one: `s0`, `s1`, ...
fn name(json: &mut Value, next: &mut usize) {
    match json {
        Value::Object(object) => {
            if object.contains_key("do") && !object.contains_key("id") {
                object.insert("id".into(), format!("s{next}").into());
                *next += 1;
            }
            object.values_mut().for_each(|value| name(value, next));
        }
        Value::Array(items) => items.iter_mut().for_each(|item| name(item, next)),
        _ => {}
    }
}

fn set(value: &str) -> Value {
    json!({ "do": "set", "fields": { "a": value } })
}

fn js(code: &str) -> Value {
    json!({ "do": "js", "code": code, "to": "row.a" })
}

#[tokio::test]
async fn stp_5_if_chooses_by_every_kind_of_condition() {
    let holds = [
        json!({ "exists": "h1" }),
        json!({ "missing": "h2" }),
        json!({ "equals": ["${input.n}", 2] }),
        json!({ "matches": ["${var.v}", "^w"] }),
        json!({ "js": "document.querySelector('p')" }),
        json!({ "all": [{ "exists": "h1" }, { "exists": "p.on" }] }),
        json!({ "any": [{ "exists": "h2" }, { "exists": "p.on" }] }),
        json!({ "not": { "exists": "h2" } }),
    ];
    let mut steps = vec![json!({ "do": "set", "vars": { "v": "word" } })];
    for condition in &holds {
        for when in [condition.clone(), json!({ "not": condition })] {
            steps.push(
                json!({ "do": "if", "when": when, "steps": [set("yes")], "else": [set("no")] }),
            );
            steps.push(json!({ "do": "emit" }));
        }
    }
    // Without `else`, nothing happens.
    steps.push(set("same"));
    steps.push(json!({ "do": "if", "when": { "exists": "h2" }, "steps": [set("no")] }));
    let rows = run(json!(steps)).await.unwrap();
    let got: Vec<_> = rows.iter().map(|row| row["a"].as_str().unwrap()).collect();
    let mut expected = ["yes", "no"].repeat(holds.len());
    expected.push("same");
    assert_eq!(got, expected);
}

#[tokio::test]
async fn stp_5_conditions_in_loops_see_the_element() {
    let rows = run(json!([
        { "do": "each", "at": "li", "steps": [
            { "do": "if", "when": { "js": "el.textContent.trim() === '2'" }, "steps": [
                { "do": "set", "fields": { "a": "second" } },
                { "do": "emit" },
            ], "else": [{ "do": "extract", "fields": { "a": { "at": "h2" } }, "onError": "skip" }] },
        ] },
    ]))
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["a"], "second");
}

#[tokio::test]
async fn stp_9_try_uses_the_first_alternative_that_works() {
    let rows = run(json!([
        { "do": "set", "fields": { "a": "before" }, "vars": { "v": 1 } },
        { "do": "try", "any": [
            [{ "do": "set", "fields": { "a": "lost" }, "vars": { "v": 2 } },
             { "do": "within", "at": "p", "steps": [{ "do": "click", "at": "h2" }] }],
            [{ "do": "extract", "fields": { "a": { "at": "h1" } } },
             { "do": "set", "vars": { "v": "${row.a} ${var.v}" } }],
            [{ "do": "set", "vars": { "v": 3 } }],
        ] },
        { "do": "set", "fields": { "a": "${var.v}" } },
    ]))
    .await
    .unwrap();
    assert_eq!(rows[0]["a"], "Title 1");
}

#[tokio::test]
async fn stp_9_try_reports_every_error() {
    let error = run(json!([
        { "id": "t", "do": "try", "any": [
            [{ "id": "one", "do": "click", "at": "h2" }],
            [{ "id": "two", "do": "js", "code": "null.x" }],
        ] },
    ]))
    .await
    .unwrap_err();
    assert_eq!(error.code, Code::AllFailed, "{error:?}");
    assert_eq!(error.step.as_deref(), Some("t"));
    let errors = &error.facts["errors"];
    assert_eq!(
        (&errors[0]["step"], &errors[1]["step"]),
        (&json!("one"), &json!("two"))
    );
    assert_eq!(errors[0]["code"], "not_found");

    // `fail` ends the run even here.
    let fail = json!([{ "do": "try", "any": [[{ "do": "fail", "message": "no" }], []] }]);
    assert_eq!(run(fail).await.unwrap_err().code, Code::BotFailed);
}

#[tokio::test]
async fn stp_6_js_reads_values_and_returns_one() {
    for (code, expected) in [
        ("document.title || input.n + row.n + vars.v.length", "10"),
        ("document.querySelector('h1').textContent;", "Title"),
        ("const el = 5, row = 1; return el + row", "6"),
        ("[1, 2].map((n) => { return n * 2 }).join()", "2,4"),
        ("(await (await fetch('/data')).json()).n", "5"),
        (
            "return new Promise((r) => setTimeout(r, 50, 'late')) // why",
            "late",
        ),
        ("row.n = 100; vars.v = ''; return el === null", "true"),
    ] {
        let steps = json!([
            { "do": "set", "fields": { "n": 4 }, "vars": { "v": "word" } },
            js(code),
        ]);
        let rows = run(steps).await.unwrap_or_else(|e| panic!("{code}: {e:?}"));
        assert_eq!(rows[0]["a"], expected, "{code}");
        // Scripts get copies.
        assert_eq!(rows[0]["n"], 4.0, "{code}");
    }
    let rows = run(json!([
        { "do": "js", "code": "[el.id, el.className]", "at": "p", "to": "var.v" },
        { "do": "js", "code": "document.body" },
        { "do": "set", "fields": { "list": "${var.v}" } },
        { "do": "js", "code": "location = '/slow'" },
        { "do": "extract", "fields": { "a": { "at": "h1" } } },
    ]))
    .await
    .unwrap();
    assert_eq!(rows[0]["list"], json!(["p", "on"]));
    assert_eq!(rows[0]["a"], "Other");
}

#[tokio::test]
async fn saf_2_js_runs_only_in_the_page() {
    let outside = "[typeof process, typeof require, typeof Deno, typeof window].join()";
    let rows = run(json!([js(outside)])).await.unwrap();
    assert_eq!(rows[0]["a"], "undefined,undefined,undefined,object");
    let error = run(json!([js("await fetch('file:///etc/passwd')")])).await;
    assert_eq!(error.unwrap_err().code, Code::ScriptError);
}

#[tokio::test]
async fn stp_6_script_errors_have_a_message_and_a_line() {
    for (code, expected, message, line) in [
        ("const a = 1;\nnull.x", Code::ScriptError, "TypeError: ", 2),
        (
            "1 +\n2 +\nnope",
            Code::ScriptError,
            "nope is not defined",
            3,
        ),
        (
            "const a = 1;\n\nboom()",
            Code::ScriptError,
            "from the page",
            3,
        ),
        (
            "await 1;\nthrow new Error('x')",
            Code::ScriptError,
            "Error: x",
            2,
        ),
        (
            "const a = 1;\nconst b = ;",
            Code::InvalidValue,
            "SyntaxError",
            2,
        ),
    ] {
        let error = run(json!([js(code)])).await.unwrap_err();
        assert_eq!(error.code, expected, "{code}: {error:?}");
        assert!(error.message.contains(message), "{code}: {error:?}");
        assert_eq!(error.facts["line"], line, "{code}: {error:?}");
        assert!(!error.message.contains('\n'), "{code}: {error:?}");
    }
    let error = run(json!([js("throw 'plain'")])).await.unwrap_err();
    assert_eq!(error.message, "plain");
    let error = run(json!([js("new Promise(() => {})")])).await.unwrap_err();
    assert_eq!(error.code, Code::Timeout, "{error:?}");
}
