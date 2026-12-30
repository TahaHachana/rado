//! What the pages of a run loaded (TRC-6), in Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::Bot;
use rado_run::{Capture, Event, Next, Options, Plan, Session, SessionOptions, Trace, history};
use serde_json::{Map, Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn trc_6_a_run_says_what_its_pages_loaded() {
    let picture = format!(
        "<svg xmlns='http://www.w3.org/2000/svg'><!--{}--></svg>",
        "x".repeat(50_000)
    );
    let other = common::serve(&[
        ("/a.svg", 200, &picture),
        ("/ad.js", 200, "1"),
        (
            "/frame",
            200,
            "<p>framed</p><script src=/first.js></script><script src=/ad.js></script>",
        ),
        ("/first.js", 200, "1"),
        ("/moved.css", 302, "REDIRECT:/style.css"),
        ("/style.css", 200, "p { color: red }"),
    ])
    .await;
    let (_, port) = other.rsplit_once(':').unwrap();
    let list = format!(
        "<link rel=stylesheet href={other}/moved.css><img src={other}/a.svg><script src={other}/ad.js></script>\
         <script src=http://127.0.0.1:1/x.js></script><img src=data:image/png;base64,AA>\
         <iframe src=http://localhost:{port}/frame></iframe><li><a href=/one>1</a><li><a href=/two>2</a>\
         <a id=pop target=_blank href=/pop>pop</a><script>fetch('/json?key=hunter22')</script>"
    );
    let pop = format!("<img src={other}/a.svg?pop><script src=/pop.js></script>");
    let base = common::serve(&[
        ("/", 200, &list),
        ("/one", 200, "<h1>one</h1>"),
        ("/two", 200, "<h1>two</h1>"),
        ("/pop", 200, &pop),
        ("/pop.js", 200, "1"),
        ("/json", 200, "{}"),
    ])
    .await;
    let bot = json!({
        "rado": 1,
        "name": "loads",
        "inputs": { "key": { "type": "string", "secret": true } },
        "output": { "a": { "type": "string" } },
        "settings": { "block": { "urls": ["**/ad.js"] } },
        "steps": [
            { "id": "open", "do": "goto", "url": format!("{base}/?key=${{input.key}}") },
            { "id": "items", "do": "each", "at": "li", "parallel": 2, "steps": [
                { "id": "page", "do": "visit", "at": "a", "steps": [
                    { "id": "read", "do": "extract", "fields": { "a": { "at": "h1" } } },
                ] },
                { "id": "save", "do": "emit" },
            ] },
            { "id": "pop", "do": "click", "at": "#pop" },
            { "id": "rest", "do": "wait", "ms": 1500 },
        ],
    })
    .to_string();
    let bot = Bot::parse(&bot).unwrap();
    let mut inputs = Map::new();
    inputs.insert("key".into(), "hunter22".into());
    let plan = Plan::new(&bot, &inputs).unwrap();
    let folder = std::env::temp_dir().join(format!("rado-loads-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let trace = Trace::create(&folder, &plan, "", None).unwrap();
    let options = Options {
        capture: Capture::Errors,
        ..Default::default()
    };
    let session = Session::open(&plan, &SessionOptions::default())
        .await
        .unwrap();
    let mut on_event = |event: Event<'_>| {
        trace.event(&event);
        Next::Continue(())
    };
    let summary = plan.run(session.page(), &options, &mut on_event).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    session.close().await;
    let run = trace.folder().to_owned();
    trace.end(&Map::new(), 0).unwrap();

    let text = std::fs::read_to_string(run.join("requests.json")).unwrap();
    assert!(
        !text.contains("hunter22") && !text.contains("/pop"),
        "{text}"
    );
    let loads = history::requests(&run).unwrap();
    println!("{}", history::requests_text(&loads));
    let of = |host: &str, kind: &str| {
        let host = host.trim_start_matches("http://");
        let found = loads
            .iter()
            .find(|load| load["host"] == host && load["kind"] == kind);
        found.unwrap_or_else(|| panic!("no {kind} of {host}: {text}"))
    };
    let counts =
        |load: &Value| ["requests", "blocked", "failed"].map(|name| load[name].as_u64().unwrap());
    // The list, two tabs beside each other, and the one that the click opened.
    assert_eq!(counts(of(&base, "document")), [4, 0, 0]);
    assert_eq!(counts(of(&base, "script")), [1, 0, 0]);
    assert_eq!(counts(of(&base, "fetch")), [1, 0, 0]);
    assert_eq!(counts(of(&other, "script")), [1, 1, 0]);
    assert_eq!(of(&other, "script")["bytes"], 0);
    // Both ends of the redirect.
    assert_eq!(counts(of(&other, "stylesheet")), [2, 0, 0]);
    assert_eq!(counts(of("127.0.0.1:1", "script")), [1, 0, 1]);
    let frame = of(&format!("localhost:{port}"), "document");
    assert_eq!(counts(frame), [1, 0, 0]);
    // It is of another site, and so in a process of its own. One is blocked there too.
    let in_frame = of(&format!("localhost:{port}"), "script");
    assert_eq!(counts(in_frame), [2, 1, 0]);
    let pictures = of(&other, "image");
    assert_eq!(counts(pictures), [2, 0, 0]);
    let bytes = pictures["bytes"].as_u64().unwrap();
    assert!((100_000..102_000).contains(&bytes), "{bytes}");
    // The most bytes first.
    assert_eq!(&loads[0], pictures);
    // It had ended long before the run did.
    for load in &loads {
        assert!(load["ms"].as_u64().unwrap() < 1000, "{load}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
