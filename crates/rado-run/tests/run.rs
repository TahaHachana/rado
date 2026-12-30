//! Running bots in Chrome: steps in order, values, rows and errors.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::Bot;
use rado_run::{Code, Error, Event, Next, Options, Plan, Session, SessionOptions, Summary};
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
        Event::Row { row, .. } => {
            rows.push(Value::Object(row.clone()));
            Next::Continue(())
        }
        Event::Absorbed(error) => {
            absorbed.push(error.clone());
            Next::Continue(())
        }
        _ => Next::Continue(()),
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
    let base = common::serve(&[
        ("/", 200, LIST),
        ("/gone", 410, "gone"),
        ("/empty", 500, ""),
    ])
    .await;
    let open = json!({ "id": "open", "do": "goto", "url": "${input.base}/" });
    for (step, code, fact) in [
        (
            json!({ "do": "goto", "url": "gone" }),
            Code::HttpError,
            "status",
        ),
        (
            json!({ "do": "goto", "url": "empty" }),
            Code::HttpError,
            "url",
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
    let options = Options {
        allow_file: true,
        ..Default::default()
    };
    run_with(steps(&url), "", options.clone()).await.ok();
    let ran = run_with(steps("data:text/html,x"), "", options).await;
    assert_eq!(ran.error().code, Code::InvalidValue);
    std::fs::remove_file(&file).unwrap();
}

#[tokio::test]
async fn bot_8_settings_apply() {
    let html = "<img src=/a.png><script src=/lib/a.js></script><script src=/b.js></script><script src='/c.js?v=1'></script><iframe src=/lib/frame></iframe>";
    let base = common::serve(&[
        ("/", 200, html),
        ("/a.png", 200, "x"),
        ("/lib/a.js", 200, "window.a = 1"),
        ("/b.js", 200, "window.b = 1"),
        ("/lib/frame", 200, "<script>parent.framed = 1</script>"),
        ("/list", 200, LIST),
    ])
    .await;
    let mut json = bot(json!([
        { "id": "a", "do": "goto", "url": "${input.base}/" },
        { "id": "b", "do": "goto", "url": "/list" },
        { "id": "c", "do": "goto", "url": "/" },
    ]))
    .to_json();
    json["settings"] = json!({
        "viewport": { "width": 700, "height": 500 },
        "userAgent": "rado ${input.n}",
        "locale": "fr-FR",
        "headers": { "X-Run": "${run.id}" },
        "delay": 300,
        "block": { "types": ["image"], "urls": ["**/lib/*", "**/c.js?v=*"] },
        "initScript": "window.early = document.readyState",
    });
    let bot = Bot::parse(&json.to_string()).unwrap();
    let plan = Plan::new(&bot, json!({ "base": base }).as_object().unwrap()).unwrap();
    let session = Session::open(&plan, &SessionOptions::default())
        .await
        .unwrap();
    assert!(session.ignored_settings.is_empty());

    let page = session.page().clone();
    let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = requests.clone();
    page.on_response(move |response| seen.lock().unwrap().push(response.url().to_owned()));
    let headers = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sent = headers.clone();
    page.on_request(move |request| {
        // Chrome's own page in the blocked frame has pictures that are asked of nobody.
        if request.url().starts_with("data:") {
            return;
        }
        let header = request.header("X-Run").map(str::to_owned);
        sent.lock().unwrap().push(header);
    });
    let started = std::time::Instant::now();
    let summary = plan
        .run(&page, &Options::default(), &mut |_| Next::Continue(()))
        .await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    assert!(started.elapsed().as_millis() >= 600, "two delays");

    page.wait_for_load_state(rado_cdp::WaitUntil::Load, None)
        .await
        .unwrap();
    let found: Value = page
        .evaluate(
            "({ size: [innerWidth, innerHeight], agent: navigator.userAgent, \
             language: navigator.language, a: window.a ?? null, framed: window.framed ?? null, b: window.b, early: window.early })",
        )
        .await
        .unwrap();
    assert_eq!(
        found,
        json!({ "size": [700, 500], "agent": "rado 2", "language": "fr-FR",
                "a": null, "framed": null, "b": 1, "early": "loading" })
    );
    let requests = requests.lock().unwrap().join(" ");
    assert!(
        requests.contains("/b.js") && !requests.contains("a.png") && !requests.contains("c.js"),
        "{requests}"
    );

    let headers = headers.lock().unwrap().clone();
    assert!(
        headers
            .iter()
            .all(|sent| sent.as_deref() == Some(plan.id())),
        "{headers:?}"
    );
    session.close().await;
}

#[tokio::test]
async fn saf_5_a_profile_keeps_its_logins_and_runs_do_not_share_any() {
    let base = common::serve(&[("/", 200, LIST)]).await;
    let bot = bot(json!([{ "id": "a", "do": "goto", "url": "${input.base}/" }]));
    let plan = Plan::new(&bot, json!({ "base": base }).as_object().unwrap()).unwrap();
    let visits = async |options: &SessionOptions| -> i64 {
        let session = Session::open(&plan, options).await.unwrap();
        let page = session.page().clone();
        plan.run(&page, &Options::default(), &mut |_| Next::Continue(()))
            .await;
        let script = "localStorage.n = Number(localStorage.n || 0) + 1, Number(localStorage.n)";
        let visits = page.evaluate(script).await.unwrap();
        session.close().await;
        visits
    };
    let fresh = SessionOptions::default();
    assert_eq!((visits(&fresh).await, visits(&fresh).await), (1, 1));

    let dir = std::env::temp_dir().join(format!("rado-test-profile-{}", std::process::id()));
    let kept = SessionOptions {
        profile: Some(dir.clone()),
        ..Default::default()
    };
    assert_eq!((visits(&kept).await, visits(&kept).await), (1, 2));
    std::fs::remove_dir_all(dir).unwrap();
}
