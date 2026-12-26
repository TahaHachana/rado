//! `each` with `parallel`, in Chrome (RUN-7).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rado_bot::Bot;
use rado_run::{Capture, Debugger, Event, Next, Options, Plan, Resume};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A site with a list of `count` links on `/`. The pages `/N` answer after 200 ms, except that
/// every seventh is not there, and every fifth has no price.
async fn shop(count: usize) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let n = socket.read(&mut request).await.unwrap_or_default();
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                let (mut status, mut head) = ("200 OK", String::new());
                let body = if path == "/" {
                    let items = (0..count).map(|n| format!("<li><a href=/{n}>{n}</a>"));
                    format!("<ul>{}</ul>", items.collect::<String>())
                } else if let Some(n) = path.strip_prefix("/file/") {
                    head = format!("Content-Disposition: attachment; filename=f{n}.txt\r\n");
                    format!("file {n}")
                } else if let Ok(n) = path.trim_start_matches('/').parse::<usize>() {
                    // The first ones take longest, so that the order is not kept by chance.
                    let wait = if n < 3 { 300 } else { 200 };
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    if n % 7 == 6 {
                        status = "404 No";
                    }
                    let price = if n % 5 == 4 { "" } else { "<i>9</i>" };
                    format!(
                        "<h1>page {n}</h1>{price}<input><button onclick=\"b.textContent = \
                         document.querySelector('input').value + '!'\">go</button><b id=b></b>
                         <a class=file href=/file/{n}>file</a>
                         <a class=tab href=/file/{n} target=_blank>file</a>"
                    )
                } else {
                    status = "404 No";
                    String::new()
                };
                let length = body.len();
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html\r\n{head}\
                     Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    base
}

struct Ran {
    /// Everything it told of, without times.
    events: Vec<Value>,
    rows: Vec<Value>,
    /// How it ended.
    summary: Value,
    took: Duration,
    /// How many tabs are open after it.
    tabs: usize,
    /// The files it saved, with what is in them.
    files: Vec<(String, String)>,
}

fn folder(name: &str) -> PathBuf {
    let name = format!("rado-parallel-{name}-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

fn files(folder: &Path) -> Vec<(String, String)> {
    let Ok(all) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let all = all.map(|file| {
        let file = file.unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        (file.file_name().into_string().unwrap(), text)
    });
    let mut all: Vec<_> = all.collect();
    all.sort();
    all
}

/// How to run a loop with `parallel`.
#[derive(Clone, Copy, PartialEq)]
enum How {
    OneByOne,
    AtOnce,
    /// With a debugger that never pauses.
    Debugged,
}

/// Runs a bot that loops over the list, with `max` rows at most.
async fn run(base: &str, each: Value, how: How, max: usize) -> Ran {
    let bot = json!({
        "rado": 1,
        "name": "test",
        "output": {
            "name": { "type": "string" },
            "title": { "type": "string" },
            "price": { "type": "string" },
            "seen": { "type": "string" },
            "file": { "type": "file" },
            "all": { "type": "list", "items": { "type": "object", "fields": { "title": { "type": "string" } } } },
        },
        "settings": { "timeout": 1500 },
        "steps": [
            { "id": "open", "do": "goto", "url": format!("{base}/") },
            { "id": "start", "do": "set", "fields": { "seen": "none" }, "vars": { "v": "first" } },
            each,
            { "id": "after", "do": "set", "fields": { "seen": "${var.v}", "name": "last" } },
            { "id": "last", "do": "emit" },
        ],
    });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let plan = Plan::new(&bot, &Map::new()).unwrap();
    let page = common::page().await.unwrap();
    let own = folder(plan.id());
    let opened = Arc::new(AtomicUsize::new(0));
    let count = opened.clone();
    page.context().on_page(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let debugger = (how == How::Debugged).then(|| Debugger::new(&bot));
    let (control, debugger) = debugger.unzip();
    let options = Options {
        one_by_one: how == How::OneByOne,
        debugger,
        capture: Capture::Errors,
        files: Some(own.clone()),
        ..Default::default()
    };
    let (mut events, mut rows) = (Vec::new(), Vec::new());
    let mut on_event = |event: Event<'_>| {
        match event {
            Event::Started(start) => events.push(start.to_json()),
            Event::Ended(end) => events.push(end.to_json()),
            Event::Row {
                row,
                number,
                step,
                from,
                ..
            } => {
                rows.push(Value::Object(row.clone()));
                events.push(json!({ "row": number, "step": step, "from": from, "is": row }));
                if rows.len() == max {
                    return Next::Break(());
                }
            }
            Event::Absorbed(error) => events.push(json!({ "absorbed": error.to_json() })),
            Event::Saved { path, bytes } => events.push(json!({ "saved": path, "bytes": bytes })),
            _ => {}
        }
        Next::Continue(())
    };
    let started = Instant::now();
    let go_on = async {
        // It pauses before the first step.
        while control
            .as_ref()
            .is_some_and(|control| control.resume(Resume::Continue).is_err())
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let (summary, ()) = tokio::join!(plan.run(&page, &options, &mut on_event), go_on);
    let took = started.elapsed();
    // Nor does one that was about to open come now, even if it is closed at once.
    let (mut tabs, before) = (page.context().pages().len(), opened.load(Ordering::SeqCst));
    tokio::time::sleep(Duration::from_millis(200)).await;
    tabs += opened.load(Ordering::SeqCst) - before;
    for event in &mut events {
        let event = event.as_object_mut().unwrap();
        event.remove("at");
        event.remove("ms");
    }
    let without_id = |values: Vec<Value>| -> Vec<Value> {
        let text = Value::from(values).to_string().replace(plan.id(), "RUN");
        serde_json::from_str(&text).unwrap()
    };
    let saved = files(&own.join(plan.id()));
    let _ = std::fs::remove_dir_all(own);
    Ran {
        events: without_id(events),
        rows: without_id(rows),
        summary: json!({
            "error": summary.error.map(|e| e.to_json()),
            "message": summary.message,
            "rows": summary.rows,
            "absorbed": summary.absorbed,
        }),
        took,
        tabs,
        files: saved,
    }
}

/// Runs a loop with these steps in both ways, and checks that nobody can tell which was which.
async fn both(base: &str, with: Value, steps: Value, max: usize) -> (Ran, Ran) {
    let mut each = json!({ "id": "items", "do": "each", "at": "li", "parallel": 8 });
    let each = each.as_object_mut().unwrap();
    each.extend(with.as_object().unwrap().clone());
    each.insert("steps".into(), steps);
    let each = Value::from(each.clone());
    let one = run(base, each.clone(), How::OneByOne, max).await;
    let eight = run(base, each, How::AtOnce, max).await;
    assert_eq!(eight.rows, one.rows);
    for (eight, one) in eight.events.iter().zip(&one.events) {
        assert_eq!(eight, one);
    }
    assert_eq!(eight.events.len(), one.events.len());
    assert_eq!(eight.summary, one.summary);
    assert_eq!(eight.files, one.files);
    assert_eq!((eight.tabs, one.tabs), (1, 1));
    (one, eight)
}

fn name() -> Value {
    json!({ "id": "name", "do": "extract", "fields": { "name": { "at": "a" } } })
}

fn emit() -> Value {
    json!({ "id": "emit", "do": "emit" })
}

#[tokio::test(flavor = "multi_thread")]
async fn run_7_a_list_and_its_pages_at_the_same_time() {
    let base = shop(40).await;
    let price = json!({ "id": "price", "do": "extract", "timeout": 50, "retry": 1, "onError": "continue", "fields": { "price": { "at": "i" } } });
    let steps = json!([
        name(),
        { "id": "seen", "do": "set", "fields": { "seen": "${var.v} ${loop.index}" }, "vars": { "v": "changed" } },
        { "id": "page", "do": "visit", "at": "a", "onError": "skip", "steps": [
            { "id": "title", "do": "extract", "fields": { "title": { "at": "h1" } } },
            price,
        ] },
        { "id": "if", "do": "if", "when": { "equals": ["${row.price}", null] }, "steps": [
            { "id": "none", "do": "set", "fields": { "price": "none" } },
        ] },
        emit(),
    ]);
    let (one, eight) = both(&base, json!({}), steps, usize::MAX).await;
    // 5 of 40 are not there, and one row comes after the loop.
    assert_eq!(one.rows.len(), 36);
    assert_eq!(one.rows[4]["price"], "none");
    // No iteration sees the variables of another, and neither do the steps after the loop.
    assert_eq!(one.rows[8]["seen"], "first 9");
    assert_eq!(one.rows[35]["seen"], "first");
    let (one, eight) = (one.took.as_secs_f64(), eight.took.as_secs_f64());
    // How much faster depends on what else the computer does: PERF-5 is measured alone.
    assert!(eight < one, "{eight:.2} s, and {one:.2} s one by one");
}

#[tokio::test(flavor = "multi_thread")]
async fn run_7_a_run_that_ends_early_ends_at_the_same_place() {
    let base = shop(12).await;
    let title = || json!({ "id": "title", "do": "extract", "fields": { "title": { "at": "h1" } } });
    let visit = |steps: Value| json!({ "id": "page", "do": "visit", "at": "a", "steps": steps });

    // An error: the seventh page is not there.
    let steps = json!([name(), visit(json!([title()])), emit()]);
    let (ran, _) = both(&base, json!({}), steps, usize::MAX).await;
    assert_eq!(ran.rows.len(), 6);
    assert_eq!(ran.summary["error"]["code"], "http_error");
    assert_eq!(ran.summary["error"]["position"], "items[6]");

    // `stop`, with a message.
    let stop = json!({ "id": "if", "do": "if", "when": { "equals": ["${row.title}", "page 3"] }, "steps": [
        { "id": "stop", "do": "stop", "message": "at ${row.title}" },
    ] });
    let steps = json!([name(), visit(json!([title(), stop])), emit()]);
    let (ran, _) = both(&base, json!({}), steps, usize::MAX).await;
    assert_eq!(ran.rows.len(), 3);
    assert_eq!(ran.summary["message"], "at page 3");

    // Enough rows, in the middle of an iteration. Files of those after it are not left.
    let save = json!({ "id": "save", "do": "download", "at": "a.file", "to": "row.file" });
    let again = json!({ "id": "again", "do": "emit" });
    let steps = json!([name(), visit(json!([title(), save, emit(), again])),]);
    let (ran, _) = both(&base, json!({}), steps, 5).await;
    assert_eq!(ran.rows.len(), 5);
    assert_eq!(ran.files.len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_7_a_run_that_ends_leaves_no_tab_that_was_opening() {
    let base = shop(8).await;
    // The first row is enough. It comes at different times while the others open their tabs.
    for wait in (5..=40).step_by(5) {
        let each = json!({ "id": "items", "do": "each", "at": "li", "parallel": 8, "steps": [
            { "id": "if", "do": "if", "when": { "equals": ["${loop.index}", 0] }, "steps": [
                { "id": "wait", "do": "extract", "timeout": wait, "onError": "continue", "fields": { "price": { "at": "i" } } },
                emit(),
            ], "else": [{ "id": "page", "do": "visit", "at": "a", "steps": [name()] }] },
        ] });
        let ran = run(&base, each, How::AtOnce, 1).await;
        assert_eq!((ran.rows.len(), ran.tabs), (1, 1), "after {wait} ms");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn run_7_tabs_do_not_get_in_the_way_of_each_other() {
    let base = shop(6).await;
    // What is typed, clicked and offered belongs to its own tab.
    let steps = |link: &str| {
        json!([
            name(),
            { "id": "page", "do": "visit", "at": "a", "steps": [
                { "id": "fill", "do": "fill", "at": "input", "value": "${row.name}" },
                { "id": "enter", "do": "press", "at": "input", "key": "x" },
                { "id": "go", "do": "click", "at": "button" },
                { "id": "said", "do": "extract", "fields": { "title": { "at": "b" } } },
                { "id": "file", "do": "download", "at": link, "click": true, "to": "row.file" },
            ] },
            emit(),
        ])
    };
    for link in ["a.file", "a.tab"] {
        let (ran, _) = both(&base, json!({}), steps(link), usize::MAX).await;
        for (n, row) in ran.rows[..6].iter().enumerate() {
            assert_eq!(row["title"], format!("{n}x!"), "{link}");
            assert_eq!(row["file"], format!("RUN/f{n}.txt"), "{link}");
            assert_eq!(ran.files[n].1, format!("file {n}"), "{link}");
        }
    }

    // ROW-4, and a loop in a loop.
    let steps = json!([
        { "id": "page", "do": "visit", "at": "a", "steps": [
            { "id": "title", "do": "extract", "fields": { "title": { "at": "h1" } } },
            { "id": "home", "do": "goto", "url": "/" },
            { "id": "inner", "do": "each", "at": "li", "max": 2, "parallel": 2, "steps": [
                { "id": "deep", "do": "visit", "at": "a", "steps": [
                    { "id": "url", "do": "js", "code": "location.pathname", "to": "var.v" },
                ] },
            ] },
        ] },
    ]);
    let (ran, _) = both(&base, json!({ "into": "all", "max": 3 }), steps, usize::MAX).await;
    let all = json!([{ "title": "page 0" }, { "title": "page 1" }, { "title": "page 2" }]);
    assert_eq!(ran.rows[0]["all"], all);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_7_a_debug_session_goes_one_by_one() {
    let base = shop(6).await;
    let title = json!({ "id": "title", "do": "extract", "fields": { "title": { "at": "h1" } } });
    let visit = json!({ "id": "page", "do": "visit", "at": "a", "steps": [title] });
    let each = json!({ "id": "items", "do": "each", "at": "li", "parallel": 6, "steps": [name(), visit, emit()] });
    let debugged = run(&base, each.clone(), How::Debugged, usize::MAX).await;
    let one = run(&base, each, How::OneByOne, usize::MAX).await;
    assert_eq!(debugged.rows, one.rows);
    assert_eq!(debugged.events, one.events);
    // Three pages take 300 ms, and three 200.
    assert!(debugged.took.as_millis() >= 1500, "{:?}", debugged.took);
}
