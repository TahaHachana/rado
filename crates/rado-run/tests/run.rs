//! Running bots in Chrome: steps in order, values, rows and errors.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::Bot;
use rado_run::{Code, Error, Event, Options, Plan, Summary};
use serde_json::{Value, json};

/// What a run gave.
struct Ran {
    rows: Vec<Value>,
    absorbed: Vec<Error>,
    summary: Summary,
}

impl Ran {
    /// The error that ended the run.
    fn error(&self) -> &Error {
        self.summary
            .error
            .as_ref()
            .expect("the run should have failed")
    }

    /// Fails the test if the run failed.
    fn ok(self) -> Self {
        assert!(self.summary.error.is_none(), "{:?}", self.summary.error);
        self
    }
}

fn bot(steps: Value) -> Bot {
    let bot = json!({
        "rado": 1,
        "name": "test",
        "inputs": {
            "base": { "type": "string", "default": "" },
            "n": { "type": "integer", "default": 2 },
            "none": { "type": "string" },
        },
        "output": {
            "a": { "type": "string" },
            "n": { "type": "integer" },
            "any": { "type": "list", "items": { "type": "string" } },
            "items": { "type": "list", "items": {
                "type": "object", "fields": { "i": { "type": "integer" } } } },
        },
        "settings": { "timeout": 300 },
        "steps": steps,
    });
    Bot::parse(&bot.to_string()).unwrap()
}

async fn run_with(steps: Value, base: &str, options: Options) -> Ran {
    let bot = bot(steps);
    let inputs = json!({ "base": base });
    let plan = Plan::new(&bot, inputs.as_object().unwrap()).unwrap();
    let page = common::page().await.unwrap();
    let (mut rows, mut absorbed) = (Vec::new(), Vec::new());
    let mut on_event = |event: Event<'_>| match event {
        Event::Row(row) => rows.push(Value::Object(row.clone())),
        Event::Absorbed(error) => absorbed.push(error.clone()),
        _ => {}
    };
    let summary = plan.run(&page, &options, &mut on_event).await;
    assert_eq!(summary.rows, rows.len());
    assert_eq!(summary.absorbed, absorbed.len());
    Ran {
        rows,
        absorbed,
        summary,
    }
}

async fn run(steps: Value) -> Ran {
    run_with(steps, "", Options::default()).await
}

/// One field of each row.
fn column(ran: &Ran, name: &str) -> Vec<Value> {
    ran.rows.iter().map(|row| row[name].clone()).collect()
}

#[tokio::test]
async fn val_1_references_become_values() {
    let ran = run(json!([
        { "id": "a", "do": "set", "vars": { "v": { "deep": [1, "${input.n}"] } }, "fields": { "n": "${input.n}" } },
        { "id": "b", "do": "set", "fields": { "a": "n=${row.n} $${x} ${var.v}", "any": ["${run.id}", "${run.time}"] } },
        { "id": "c", "do": "emit" },
    ]))
    .await
    .ok();
    let row = &ran.rows[0];
    assert_eq!(row["n"], 2);
    assert_eq!(row["a"], r#"n=2 ${x} {"deep":[1,2]}"#);
    assert_eq!(row["any"][0], ran.summary.id);
    assert!(row["any"][1].as_str().unwrap().ends_with('Z'), "{row}");
}

#[tokio::test]
async fn val_1_a_missing_value_in_text_is_an_error() {
    let ran = run(json!([
        { "id": "a", "do": "set", "fields": { "a": "${input.none}" } },
        { "id": "b", "do": "set", "fields": { "a": "x${row.a}" } },
    ]))
    .await;
    let error = ran.error();
    assert_eq!(
        (error.code, error.step.as_deref()),
        (Code::InvalidValue, Some("b"))
    );
    assert_eq!(error.message, "row.a has no value");
}

#[tokio::test]
async fn row_1_emit_outputs_a_copy() {
    let ran = run(json!([
        { "id": "a", "do": "set", "fields": { "a": "one" } },
        { "id": "b", "do": "emit" },
        { "id": "c", "do": "set", "fields": { "n": 1 } },
        { "id": "d", "do": "emit" },
    ]))
    .await
    .ok();
    assert_eq!(
        ran.rows,
        [
            json!({ "a": "one", "n": null, "any": null, "items": null }),
            json!({ "a": "one", "n": 1, "any": null, "items": null }),
        ]
    );
}

#[tokio::test]
async fn row_5_emit_names_the_field_and_value() {
    let ran = run(json!([
        { "id": "a", "do": "set", "fields": { "n": "£5" } },
        { "id": "b", "do": "emit" },
    ]))
    .await;
    assert_eq!(
        ran.error().to_json(),
        json!({
            "code": "invalid_value",
            "message": "n: expected a whole number, found \"£5\"",
            "step": "b",
            "facts": { "field": "n", "value": "£5" },
        })
    );
}

const LIST: &str = "<ul><li>a<li>b<li>c<li>d<li>e</ul>";

#[tokio::test]
async fn stp_1_on_error_says_what_happens_next() {
    let base = common::serve(&[("/", 200, LIST)]).await;
    let steps = |on_error: &str| {
        json!([
            { "id": "open", "do": "goto", "url": "${input.base}/" },
            { "id": "items", "do": "each", "at": "li", "max": 2, "steps": [
                { "id": "bad", "do": "goto", "url": "${input.none}", "onError": on_error },
                { "id": "save", "do": "emit" },
            ] },
            { "id": "last", "do": "emit" },
        ])
    };

    let ran = run_with(steps("fail"), &base, Options::default()).await;
    assert_eq!((ran.rows.len(), ran.absorbed.len()), (0, 0));
    let error = ran.error();
    assert_eq!(error.step.as_deref(), Some("bad"));
    assert_eq!(error.position, "items[0]");
    assert_eq!(
        error.to_string(),
        "bad in items[0]: input.none has no value (invalid_value)"
    );

    let ran = run_with(steps("continue"), &base, Options::default())
        .await
        .ok();
    assert_eq!((ran.rows.len(), ran.absorbed.len()), (3, 2));
    assert_eq!(ran.absorbed[1].position, "items[1]");

    let ran = run_with(steps("skip"), &base, Options::default())
        .await
        .ok();
    assert_eq!((ran.rows.len(), ran.absorbed.len()), (1, 2));
}

#[tokio::test]
async fn stp_1_an_error_goes_up_until_a_step_absorbs_it() {
    let base = common::serve(&[("/", 200, LIST)]).await;
    let ran = run_with(
        json!([
            { "id": "open", "do": "goto", "url": "${input.base}/" },
            { "id": "set", "do": "set", "fields": { "a": "before" } },
            { "id": "items", "do": "each", "at": "li", "onError": "continue", "retry": 2, "steps": [
                { "id": "change", "do": "set", "fields": { "a": "inside" } },
                { "id": "save", "do": "emit" },
                { "id": "bad", "do": "goto", "url": "${input.none}" },
            ] },
            { "id": "last", "do": "emit" },
        ]),
        &base,
        Options::default(),
    )
    .await
    .ok();
    assert_eq!(column(&ran, "a"), ["inside", "inside", "inside", "before"]);
    let [error] = &ran.absorbed[..] else {
        panic!("{:?}", ran.absorbed);
    };
    assert_eq!(error.step.as_deref(), Some("bad"));
    assert_eq!(error.facts["attempts"], 3);
}

#[tokio::test]
async fn fail_and_stop_end_the_run() {
    let ran = run(json!([
        { "id": "a", "do": "fail", "message": "no ${input.n}", "onError": "continue", "retry": 3 },
        { "id": "b", "do": "emit" },
    ]))
    .await;
    assert_eq!(ran.error().to_string(), "a: no 2 (bot_failed)");
    assert!(ran.rows.is_empty());

    let ran = run(json!([
        { "id": "a", "do": "emit" },
        { "id": "b", "do": "stop", "message": "enough" },
        { "id": "c", "do": "emit" },
    ]))
    .await
    .ok();
    assert_eq!(ran.rows.len(), 1);
    assert_eq!(ran.summary.message.as_deref(), Some("enough"));
}

#[tokio::test]
async fn row_2_each_iteration_starts_from_the_row_before_the_loop() {
    let base = common::serve(&[("/", 200, LIST)]).await;
    let ran = run_with(
        json!([
            { "id": "open", "do": "goto", "url": "${input.base}/" },
            { "id": "set", "do": "set", "fields": { "a": "x" } },
            { "id": "items", "do": "each", "at": "li", "skip": 1, "skipLast": 1, "every": "${input.n}", "steps": [
                { "id": "save", "do": "emit" },
                { "id": "change", "do": "set", "fields": { "a": "changed", "n": "${loop.index}" } },
                { "id": "again", "do": "emit" },
            ] },
            { "id": "inner", "do": "each", "at": "li", "max": 2, "into": "items", "steps": [
                { "id": "item", "do": "set", "fields": { "i": "${loop.index}" } },
            ] },
            { "id": "last", "do": "emit" },
        ]),
        &base,
        Options::default(),
    )
    .await
    .ok();
    assert_eq!(column(&ran, "a"), ["x", "changed", "x", "changed", "x"]);
    assert_eq!(
        column(&ran, "n"),
        [json!(null), json!(0), json!(null), json!(1), json!(null)]
    );
    assert_eq!(ran.rows[4]["items"], json!([{ "i": 0 }, { "i": 1 }]));
}

#[tokio::test]
async fn err_1_errors_have_stable_codes() {
    let base = common::serve(&[("/", 200, LIST), ("/gone", 410, "gone")]).await;
    let open = json!({ "id": "open", "do": "goto", "url": "${input.base}/" });
    for (step, code, fact) in [
        (
            json!({ "do": "goto", "url": "gone" }),
            Code::HttpError,
            "status",
        ),
        (
            json!({ "do": "goto", "url": "http://127.0.0.1:1/" }),
            Code::NavigationFailed,
            "url",
        ),
        (
            json!({ "do": "goto", "url": "/slow", "timeout": 50 }),
            Code::Timeout,
            "url",
        ),
        (
            json!({ "do": "each", "at": "li b", "steps": [] }),
            Code::NotFound,
            "selector",
        ),
        (
            json!({ "do": "each", "at": "li:nope", "steps": [] }),
            Code::InvalidValue,
            "",
        ),
    ] {
        let mut step = step;
        step["id"] = "x".into();
        let ran = run_with(json!([open, step]), &base, Options::default()).await;
        let error = ran.error();
        assert_eq!(error.code, code, "{error}");
        assert!(
            fact.is_empty() || error.facts.contains_key(fact),
            "{error:?}"
        );
    }
}

#[tokio::test]
async fn saf_3_only_web_pages_are_opened() {
    let file = std::env::temp_dir().join(format!("rado-run-{}.html", std::process::id()));
    std::fs::write(&file, LIST).unwrap();
    let url = format!("file://{}", file.to_str().unwrap().replace('\\', "/"));
    let steps = |url: &str| json!([{ "id": "a", "do": "goto", "url": url }]);

    for url in [
        &url,
        "data:text/html,x",
        "javascript:1",
        "about:blank",
        "chrome://version",
    ] {
        let ran = run(steps(url)).await;
        assert_eq!(ran.error().code, Code::InvalidValue, "{url}");
    }
    let options = Options { allow_file: true };
    run_with(steps(&url), "", options.clone()).await.ok();
    let ran = run_with(steps("data:text/html,x"), "", options).await;
    assert_eq!(ran.error().code, Code::InvalidValue);
    std::fs::remove_file(&file).unwrap();
}
