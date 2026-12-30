//! Network events, routing and HAR. Run with `--features integration`.
#![cfg(feature = "integration")]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::expect;
use common::serve;
use rado_cdp::{ContinueOptions, ErrorKind, FulfillOptions, NavigateOptions};
use serde_json::{Value, json};

const APP: &str = r#"<button id="load" onclick="
    fetch('/api/data').then(r => r.json()).then(d => document.getElementById('out').textContent = d.name)
      .catch(e => document.getElementById('out').textContent = 'error: ' + e.message)">load</button>
  <button id="post" onclick="
    fetch('/echo', { method: 'POST', body: JSON.stringify({ q: 'rust' }) }).then(r => r.json())
      .then(d => document.getElementById('out').textContent = d.body)">post</button>
  <button id="slow" onclick="fetch('/slow').then(() => window.slowDone = true)">slow</button>
  <p id="out"></p>"#;

async fn app() -> String {
    serve(&[
        ("/", 200, APP),
        ("/api/data", 200, r#"{"name":"server"}"#),
        ("/slow", 200, "done"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn request_and_response_events() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    let base = app().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    page.on_request(move |r| {
        sink.lock()
            .unwrap()
            .push(format!("{} {}", r.method(), r.url()))
    });
    let finished = Arc::new(AtomicUsize::new(0));
    let counter = finished.clone();
    page.on_request_finished(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    page.goto(&base).await?;

    let response = page.wait_for_response("**/api/data", None);
    page.locator("#load").click().await?;
    let response = response.await?;
    assert_eq!(response.status(), 200);
    assert!(response.ok());
    assert_eq!(response.header("content-type"), Some("application/json"));
    let body: Value = response.json().await?;
    assert_eq!(body, json!({ "name": "server" }));
    let request = response
        .request()
        .expect("a browser response has its request");
    assert_eq!(request.method(), "GET");
    assert_eq!(request.resource_type(), "Fetch");
    assert!(request.frame().unwrap().is_main());
    expect(&page.locator("#out")).to_have_text("server").await?;

    let seen = seen.lock().unwrap().clone();
    assert!(seen.iter().any(|s| s.ends_with("/api/data")), "{seen:?}");
    assert!(
        seen.iter().any(|s| s == &format!("GET {base}/")),
        "{seen:?}"
    );
    assert!(finished.load(Ordering::SeqCst) >= 2);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn post_bodies_are_visible() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    page.goto(&app().await).await?;
    let request = page.wait_for_request("**/echo", None);
    page.locator("#post").click().await?;
    let request = request.await?;
    assert_eq!(request.method(), "POST");
    assert_eq!(
        request.post_data_json::<Value>()?,
        Some(json!({ "q": "rust" }))
    );
    expect(&page.locator("#out"))
        .to_have_text(r#"{"q":"rust"}"#)
        .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_fulfill_with_mock_data() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    page.goto(&app().await).await?;
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    page.route("**/api/data", move |route| {
        counter.fetch_add(1, Ordering::SeqCst);
        async move {
            let _ = route
                .fulfill(FulfillOptions::json(&json!({ "name": "mocked" })))
                .await;
        }
    })
    .await?;
    page.locator("#load").click().await?;
    expect(&page.locator("#out")).to_have_text("mocked").await?;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_abort_and_report_failures() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    page.goto(&app().await).await?;
    let failures = Arc::new(Mutex::new(Vec::new()));
    let sink = failures.clone();
    page.on_request_failed(move |r| sink.lock().unwrap().push(r.failure().unwrap_or_default()));
    page.route("/api/data", |route| async move {
        let _ = route.abort(Some("connectionrefused")).await;
    })
    .await?;
    page.locator("#load").click().await?;
    expect(&page.locator("#out"))
        .to_contain_text("error:")
        .await?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while failures.lock().unwrap().is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        failures
            .lock()
            .unwrap()
            .iter()
            .any(|f| f.contains("ERR_CONNECTION_REFUSED")),
        "{failures:?}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_a_route_is_about_pauses() -> rado_cdp::Result<()> {
    let html = "<img src=/a.png><script src=/lib/a.js></script><script src=/lib/deep/b.js></script>\
                <script src='/c.js?v=1'></script><script src=/c.jsxv=1></script><script src=/d.js></script>";
    let url = serve(&[
        ("/", 200, html),
        ("/a.png", 200, "x"),
        ("/lib/a.js", 200, "window.a = 1"),
        ("/lib/deep/b.js", 200, "window.b = 1"),
        ("/c.js", 200, "window.c = 1"),
        ("/d.js", 200, "window.d = 1"),
    ])
    .await;
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    let log = rado_cdp::transport::ProtocolLogOptions {
        sink: Some(Arc::new(move |line: &str| {
            sink.lock().unwrap().push(line.to_owned())
        })),
        ..Default::default()
    };
    let options = rado_cdp::LaunchOptions {
        protocol_log: Some(log),
        ..Default::default()
    };
    let browser = rado_cdp::launch(options).await?;
    let context = browser.new_context(Default::default()).await?;
    let load = NavigateOptions {
        wait_until: rado_cdp::WaitUntil::Load,
        ..Default::default()
    };
    let paused = |file: &str| {
        let lines = lines.lock().unwrap();
        let is_it = |line: &&String| line.contains("Fetch.requestPaused") && line.contains(file);
        lines.iter().filter(is_it).count()
    };
    // The second is a new tab, which has the same.
    for tab in 1..=2 {
        let page = context.new_page().await?;
        let globs = vec!["**/lib/*".to_owned(), "**/c.js?v=*".to_owned()];
        let types = vec![rado_cdp::cdp::network::ResourceType::Image];
        let pattern = rado_cdp::network::RoutePattern::any_of(types, globs);
        page.route(pattern, |route| async move {
            let _ = route.abort(None).await;
        })
        .await?;
        page.goto_with(&url, load.clone()).await?;
        let ran: String = page
            .evaluate("['a', 'b', 'c', 'd'].filter((name) => window[name]).join('')")
            .await?;
        assert_eq!(ran, "bd");
        // The log is written on a thread of its own.
        let deadline = Instant::now() + Duration::from_secs(5);
        while paused("/c.js?v=1") < tab && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        for file in ["/a.png", "/lib/a.js", "/c.js?v=1"] {
            assert_eq!(paused(file), tab, "{file}");
        }
        // Chrome's `*` stands for `/` too, so this pauses, and goes on.
        assert_eq!(paused("/lib/deep/b.js"), tab);
        assert_eq!(paused("/d.js") + paused("/c.jsxv=1"), 0);
        // A route for any URL pauses all again.
        if tab == 2 {
            page.route("/d.js", |_route| async {}).await?;
            page.goto_with(&url, load.clone()).await?;
            let deadline = Instant::now() + Duration::from_secs(5);
            while paused("/d.js") == 0 && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_eq!(paused("/d.js"), 1);
        }
    }
    browser.close().await
}

#[tokio::test(flavor = "multi_thread")]
async fn loads_know_caches_and_workers_still_run() -> rado_cdp::Result<()> {
    let text = "x".repeat(5000);
    let worker = "postMessage('works')";
    let url = serve(&[
        ("/", 200, "<p>1</p>"),
        ("/text", 200, &text),
        ("/worker.js", 200, worker),
    ])
    .await;
    let page = common::page().await?;
    page.goto(&url).await?;
    let loads = rado_cdp::network::Loads::default();
    page.count_loads(&loads);
    let script = "(async () => {
        for (const cache of ['no-cache', 'force-cache']) await (await fetch('/text', { cache })).text();
        const worker = new Worker('/worker.js');
        return new Promise((done) => (worker.onmessage = ({ data }) => done(data)));
    })()";
    assert_eq!(page.evaluate::<String>(script).await?, "works");
    let list = loads.list();
    let fetched = list.iter().find(|load| load.kind == "fetch").unwrap();
    assert_eq!((fetched.requests, fetched.failed), (2, 0), "{list:?}");
    // The second came from the cache.
    assert!((5000..6000).contains(&fetched.bytes), "{list:?}");
    // What nobody holds is not counted for.
    drop(loads);
    assert_eq!(page.evaluate::<String>(script).await?, "works");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_continue_with_changes() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    page.goto(&app().await).await?;
    page.route("**/echo", |route| async move {
        let _ = route
            .continue_(ContinueOptions {
                post_data: Some("rewritten".into()),
                ..Default::default()
            })
            .await;
    })
    .await?;
    page.locator("#post").click().await?;
    expect(&page.locator("#out"))
        .to_have_text("rewritten")
        .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn unhandled_and_panicking_routes_let_requests_through() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    page.goto(&app().await).await?;
    let id = page.route("**/api/data", |_route| async move {}).await?;
    page.locator("#load").click().await?;
    expect(&page.locator("#out")).to_have_text("server").await?;

    page.unroute(id).await?;
    page.route("**/api/data", |_route| async move { panic!("handler bug") })
        .await?;
    page.evaluate::<()>("document.getElementById('out').textContent = ''")
        .await?;
    page.locator("#load").click().await?;
    expect(&page.locator("#out")).to_have_text("server").await?;

    page.unroute_all().await?;
    page.evaluate::<()>("document.getElementById('out').textContent = ''")
        .await?;
    page.locator("#load").click().await?;
    expect(&page.locator("#out")).to_have_text("server").await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn documents_can_be_served_from_routes() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    page.route("http://rado.test/**", |route| async move {
        let _ = route
            .fulfill(FulfillOptions::html("<h1>fake site</h1>").with_status(203))
            .await;
    })
    .await?;
    let response = page
        .goto("http://rado.test/home")
        .await?
        .expect("document response");
    assert_eq!(response.status(), 203);
    expect(&page.locator("h1"))
        .to_have_text("fake site")
        .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn context_routes_apply_to_new_pages_and_page_routes_win() -> rado_cdp::Result<()> {
    let context = common::context().await?;
    let page = context.new_page().await?;
    let base = app().await;
    context
        .route("**/api/data", |route| async move {
            let _ = route
                .fulfill(FulfillOptions::json(&json!({ "name": "context" })))
                .await;
        })
        .await?;
    let second = context.new_page().await?;
    second.goto(&base).await?;
    second.locator("#load").click().await?;
    expect(&second.locator("#out"))
        .to_have_text("context")
        .await?;

    page.goto(&base).await?;
    page.route("**/api/data", |route| async move {
        let _ = route
            .fulfill(FulfillOptions::json(&json!({ "name": "page" })))
            .await;
    })
    .await?;
    page.locator("#load").click().await?;
    expect(&page.locator("#out")).to_have_text("page").await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn redirects_are_followed_and_reported() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    let base = serve(&[("/old", 302, "REDIRECT:/new"), ("/new", 200, "<p>new</p>")]).await;
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let sink = statuses.clone();
    page.on_response(move |r| sink.lock().unwrap().push((r.status(), r.url().to_owned())));
    let response = page.goto(&format!("{base}/old")).await?.unwrap();
    assert!(response.url().ends_with("/new"), "{}", response.url());
    assert_eq!(response.status(), 200);
    let statuses = statuses.lock().unwrap().clone();
    assert!(
        statuses
            .iter()
            .any(|(s, u)| *s == 302 && u.ends_with("/old")),
        "{statuses:?}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn waits_for_the_network_to_go_quiet() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    page.goto(&app().await).await?;
    page.locator("#slow").click().await?;
    page.wait_for_network_idle(Duration::from_millis(300), None)
        .await?;
    let done: bool = page.evaluate("window.slowDone === true").await?;
    assert!(done);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn waiting_for_a_response_that_never_comes_times_out() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    page.goto(&app().await).await?;
    let err = page
        .wait_for_response("**/never", Some(Duration::from_millis(300)))
        .await
        .unwrap_err();
    assert!(err.is_timeout(), "{err:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn har_records_what_loaded() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    let base = app().await;
    page.start_har();
    page.goto(&base).await?;
    page.locator("#load").click().await?;
    expect(&page.locator("#out")).to_have_text("server").await?;
    page.wait_for_network_idle(Duration::from_millis(200), None)
        .await?;
    let har = page.stop_har().expect("recording");
    let entries = har["log"]["entries"].as_array().unwrap();
    let api = entries
        .iter()
        .find(|e| {
            e["request"]["url"]
                .as_str()
                .is_some_and(|u| u.ends_with("/api/data"))
        })
        .expect("api call recorded");
    assert_eq!(api["response"]["status"], 200);
    assert_eq!(api["response"]["content"]["mimeType"], "application/json");
    assert!(page.stop_har().is_none());

    let path = std::env::temp_dir().join(format!("rado-har-{}.har", std::process::id()));
    page.start_har();
    page.reload().await?;
    page.stop_har_to(&path)?;
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["log"]["version"], "1.2");
    std::fs::remove_file(path).unwrap();
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_reach_out_of_process_iframes() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    let base = serve(&[
        ("/", 200, r#"<iframe id="f"></iframe>
            <script>document.getElementById('f').src = 'http://localhost:' + location.port + '/inner';</script>"#),
        ("/inner", 200, APP),
        ("/api/data", 200, r#"{"name":"server"}"#),
    ])
    .await;
    page.route("**/api/data", |route| async move {
        let _ = route
            .fulfill(FulfillOptions::json(&json!({ "name": "mocked in iframe" })))
            .await;
    })
    .await?;
    page.goto(&base).await?;
    let frame = page.frame_locator("#f");
    frame.locator("#load").click().await?;
    expect(&frame.locator("#out"))
        .to_have_text("mocked in iframe")
        .await?;
    assert!(frame.frame().await?.is_out_of_process());
    Ok(())
}

/// ARC-7: the timeout covers the time until the server answers.
#[tokio::test(flavor = "multi_thread")]
async fn arc_7_navigation_times_out_when_the_server_does_not_answer() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    let base = serve(&[("/", 200, "<h1>home</h1>"), ("/slow", 200, "<h1>late</h1>")]).await;
    page.goto(&base).await?;
    // The server takes 400 ms.
    let options = NavigateOptions {
        timeout: Some(Duration::from_millis(50)),
        ..Default::default()
    };
    let started = Instant::now();
    let error = page
        .goto_with(&format!("{base}/slow"), options)
        .await
        .unwrap_err();
    assert!(
        matches!(error.kind(), ErrorKind::NavigationTimeout { .. }),
        "{error}"
    );
    assert!(started.elapsed() < Duration::from_millis(350), "{error}");
    // The page that came too late does not replace the one that is open.
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(
        page.evaluate::<String>("document.body.innerText").await?,
        "home"
    );
    Ok(())
}

/// Chrome's own error page must not replace the page under what is done next.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_navigation_is_over_when_goto_returns() -> rado_cdp::Result<()> {
    let base = common::serve(&[("/", 200, "<p>start</p>"), ("/gone", 404, "")]).await;
    let page = common::page().await?;
    page.goto(&base).await?;
    let entry = page.history_entry().await?;
    for _ in 0..10 {
        page.goto(&format!("{base}/gone")).await.unwrap_err();
        let document = page.main_frame().document_id();
        page.evaluate::<i32>("1").await?;
        assert_eq!(page.main_frame().document_id(), document);
        page.return_to(&entry, rado_cdp::NavigateOptions::default())
            .await?;
        expect(&page.locator("p")).to_have_text("start").await?;
    }
    Ok(())
}

/// Such as a page for members that sends others to the login. Its own document never gets ready.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_goes_on_by_script_while_it_loads_is_followed() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    let going = |to: &str| format!("<p>going</p><script>location.replace('{to}')</script>");
    let (one, two, back) = (going("/two"), going("/login"), going("/one"));
    let base = serve(&[
        ("/one", 200, &one),
        ("/two", 200, &two),
        ("/login", 200, "<p>login</p>"),
        ("/back", 200, &back),
    ])
    .await;
    for path in ["/one", "/back"] {
        let started = std::time::Instant::now();
        let response = page.goto(&format!("{base}{path}")).await?.unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(page.url(), format!("{base}/login"));
        assert_eq!(response.url(), page.url());
        expect(&page.locator("p")).to_have_text("login").await?;
    }
    Ok(())
}
