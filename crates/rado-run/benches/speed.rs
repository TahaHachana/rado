//! Measures the targets of the spec (PERF) on local pages:
//! `cargo bench -p rado-run --features integration`. PERF-4 and PERF-7 can be measured alone:
//! `cargo bench -p rado-run --features integration --bench speed -- PERF-7`.
#![allow(missing_docs)]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use rado_bot::Bot;
use rado_run::{Capture, Event, Next, Options, Plan, Session, SessionOptions, Trace};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The middle of this many runs counts.
const RUNS: usize = 15;
/// The same for what has no target, or is slow.
const SLOW_RUNS: usize = 3;
/// How many detail pages PERF-5 has, and how long each takes to answer.
const PAGES: usize = 40;
const ANSWER: Duration = Duration::from_millis(200);
/// How many files the page of PERF-7 has.
const FILES: usize = 200;

/// 1,000 rows of 5 fields.
fn table() -> String {
    let rows = (0..1000).map(|i| {
        format!(
            "<tr class=item><td class=a><a href=/item/{i}>Item {i}</a><td class=b>{i}.50 EUR\
             <td class=c>Blue<td class=d>in stock<td class=e><img loading=lazy src=/img/{i}.png></tr>"
        )
    });
    let rows: String = rows.collect();
    format!("<!doctype html><title>t</title><table>{rows}</table>")
}

fn bot(steps: &Value) -> Bot {
    let bot = json!({
        "rado": 1,
        "name": "speed",
        "output": {
            "name": { "type": "string" },
            "price": { "type": "number" },
            "color": { "type": "string" },
            "stock": { "type": "string" },
            "image": { "type": "url" },
        },
        "settings": { "block": { "types": ["image"] } },
        "steps": steps,
    });
    Bot::parse(&bot.to_string()).unwrap()
}

/// The time from the first row of `steps` being asked for to the end, after the page is open.
async fn rows(url: &str, steps: &Value, one_by_one: bool, traced: bool) -> Duration {
    let open = bot(&json!([{ "id": "open", "do": "goto", "url": url }]));
    let read = bot(steps);
    let page = common::page().await.unwrap();
    let options = Options {
        one_by_one,
        capture: match traced {
            true => Capture::Errors,
            false => Capture::Never,
        },
        ..Default::default()
    };
    let none = Map::new();
    let opened = Plan::new(&open, &none).unwrap();
    let summary = opened
        .run(&page, &options, &mut |_: Event<'_>| Next::Continue(()))
        .await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    let plan = Plan::new(&read, &none).unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let started = Instant::now();
    let trace = traced.then(|| Trace::create(folder, &plan, "", None).unwrap());
    let mut on_event = |event: Event<'_>| {
        if let Some(trace) = &trace {
            trace.event(&event);
        }
        Next::Continue(())
    };
    let summary = plan.run(&page, &options, &mut on_event).await;
    if let Some(trace) = trace {
        let mut ended = Map::new();
        ended.insert("ok".into(), true.into());
        trace.end(&ended, 1).unwrap();
    }
    let time = started.elapsed();
    assert!(summary.error.is_none(), "{:?}", summary.error);
    assert_eq!(summary.rows, 1000);
    time
}

/// The time to start Chrome and open a first page.
async fn start(url: &str) -> Duration {
    let started = Instant::now();
    let bot = bot(&json!([{ "id": "open", "do": "goto", "url": url }]));
    let plan = Plan::new(&bot, &Map::new()).unwrap();
    let session = Session::open(&plan, &SessionOptions::default())
        .await
        .unwrap();
    let summary = plan
        .run(session.page(), &Options::default(), &mut |_: Event<'_>| {
            Next::Continue(())
        })
        .await;
    let time = started.elapsed();
    assert!(summary.error.is_none(), "{:?}", summary.error);
    session.close().await;
    time
}

/// A site with a list on `/` and slow detail pages.
async fn shop() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let n = socket.read(&mut request).await.unwrap_or_default();
                let body = match request[..n].starts_with(b"GET / ") {
                    true => (0..PAGES)
                        .map(|n| format!("<li><a href=/{n}>{n}</a>"))
                        .collect(),
                    false => {
                        tokio::time::sleep(ANSWER).await;
                        "<h1>Lamp</h1>".to_owned()
                    }
                };
                let length = body.len();
                let answer = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                     Connection: close\r\n\r\n{body}"
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    base
}

/// The time to read all detail pages, as many at once as `parallel` says.
async fn details(base: &str, parallel: usize) -> Duration {
    let bot = bot(&json!([
        { "id": "open", "do": "goto", "url": base },
        { "id": "items", "do": "each", "at": "li", "parallel": parallel, "steps": [
            { "id": "page", "do": "visit", "at": "a", "steps": [
                { "id": "read", "do": "extract", "fields": { "name": { "at": "h1" } } },
            ] },
            { "id": "save", "do": "emit" },
        ] },
    ]));
    let plan = Plan::new(&bot, &Map::new()).unwrap();
    let page = common::page().await.unwrap();
    let started = Instant::now();
    let options = Options::default();
    let summary = plan.run(&page, &options, &mut |_| Next::Continue(())).await;
    let time = started.elapsed();
    assert!(summary.error.is_none(), "{:?}", summary.error);
    assert_eq!(summary.rows, PAGES);
    time
}

/// A page with `FILES` scripts, a quarter of them in `/some/`.
async fn files() -> String {
    let path = |i: usize| {
        format!(
            "/{}/{i}.js",
            if i.is_multiple_of(4) { "some" } else { "most" }
        )
    };
    let tags: String = (0..FILES)
        .map(|i| format!("<script async src={}></script>", path(i)))
        .collect();
    let mut routes = vec![(
        "/".to_owned(),
        format!("<!doctype html><title>t</title>{tags}"),
    )];
    routes.extend((0..FILES).map(|i| (path(i), format!("window.a{i} = 1"))));
    let routes: Vec<_> = routes
        .iter()
        .map(|(path, body)| (path.as_str(), 200, body.as_str()))
        .collect();
    common::serve(&routes).await
}

/// The time to open the page with many files, in a browser that has none of them yet.
async fn many_files(url: &str, block: &Value) -> Duration {
    let mut bot = bot(&json!([{ "id": "open", "do": "goto", "url": url }])).to_json();
    bot["settings"] = json!({ "block": block });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let plan = Plan::new(&bot, &Map::new()).unwrap();
    let session = Session::open(&plan, &SessionOptions::default())
        .await
        .unwrap();
    let page = session.page().clone();
    let started = Instant::now();
    let summary = plan
        .run(&page, &Options::default(), &mut |_| Next::Continue(()))
        .await;
    page.wait_for_load_state(rado_cdp::WaitUntil::Load, None)
        .await
        .unwrap();
    let time = started.elapsed();
    assert!(summary.error.is_none(), "{:?}", summary.error);
    let loaded = "Object.keys(window).filter((name) => /^a\\d+$/.test(name)).length";
    let loaded: usize = page.evaluate(loaded).await.unwrap();
    let blocked = if block["urls"].is_null() {
        0
    } else {
        FILES / 4
    };
    assert_eq!(loaded, FILES - blocked);
    session.close().await;
    time
}

/// A file with 100,000 rows, half of them with a URL that was there before.
fn prices() -> String {
    let mut file = String::from("name,price,shop,url\n");
    for i in 0..100_000 {
        let (price, shop, page) = (i % 977, i % 50, i / 2);
        file += &format!("Item {i},\"£{price}.50\",shop-{shop},https://x.test/{page}\n");
    }
    file
}

async fn flow(file: &std::path::Path, with_script: bool) -> Duration {
    let mut flow = json!({
        "rado": 1,
        "name": "speed",
        "inputs": { "prices": { "type": "file" } },
        "output": { "shop": { "type": "string" }, "n": { "type": "integer" } },
        "stages": [
            { "id": "rows", "do": "read", "file": "${input.prices}", "fields": {
                "name": { "type": "string" }, "price": { "type": "string" },
                "shop": { "type": "string" }, "url": { "type": "url" } } },
            { "id": "clean", "do": "set", "fields": {
                "price": { "value": "${row.price}", "clean": [{ "number": "." }] },
                "label": "${row.name} at ${row.shop}" } },
            { "id": "cheap", "do": "filter", "when": { "at_most": ["${row.price}", 900] } },
            { "id": "once", "do": "unique", "by": ["url"] },
            { "id": "shops", "do": "group", "by": ["shop"], "fields": {
                "n": "count", "lowest": { "min": "price" } } },
        ],
    });
    if with_script {
        flow["stages"] = json!([
            flow["stages"][0],
            { "id": "few", "do": "limit", "max": 10_000 },
            { "id": "script", "do": "set", "fields": {
                "price": { "js": "Number(row.price.slice(1)) * 2", "type": "number" } } },
            flow["stages"][4],
        ]);
    }
    let load = &mut |_: &str| unreachable!("it has no bots");
    let checked = rado_bot::Flow::parse(&flow.to_string(), load).unwrap();
    let start = Instant::now();
    let inputs = json!({ "prices": file });
    let mut plan = rado_run::FlowPlan::new(
        &checked,
        inputs.as_object().unwrap(),
        Default::default(),
        Default::default(),
        None,
    )
    .unwrap();
    let summary = plan.run(&mut |_| rado_run::Next::Continue(())).await;
    assert!(summary.error.is_none() && summary.rows == 50, "{summary:?}");
    let time = start.elapsed();
    let script = plan
        .counts()
        .into_iter()
        .find(|count| count.stage == "script");
    plan.close().await;
    // Of the script, with the start of Chrome.
    script.map_or(time, |script| script.time)
}

fn report(name: &str, mut times: Vec<Duration>, target: Option<f64>) -> f64 {
    times.sort();
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    let middle = ms(times[times.len() / 2]);
    let verdict = match target {
        Some(target) if middle <= target => format!("target {target:.0} ms, met"),
        Some(target) => format!("target {target:.0} ms, MISSED"),
        None => String::new(),
    };
    println!(
        "{name:<44} {middle:>6.0} ms  ({:.0} to {:.0})  {verdict}",
        ms(times[0]),
        ms(times[times.len() - 1])
    );
    middle
}

/// PERF-7.
async fn blocks() {
    let files = files().await;
    let blocks = [
        ("  a page with 200 files, no block", json!({})),
        (
            "PERF-7: a block that fits none",
            json!({ "types": ["font"] }),
        ),
        ("  a block that fits 50", json!({ "urls": ["**/some/*"] })),
    ];
    let mut times = vec![Vec::new(); blocks.len()];
    for _ in 0..RUNS {
        for ((_, block), times) in blocks.iter().zip(&mut times) {
            times.push(many_files(&files, block).await);
        }
    }
    let mut middles = Vec::new();
    for ((name, _), times) in blocks.iter().zip(times) {
        middles.push(report(name, times, None));
    }
    let added = (middles[1] - middles[0]) / FILES as f64;
    let verdict = if added <= 0.25 { "met" } else { "MISSED" };
    println!("PERF-7: that adds {added:.2} ms a request, target 0.25 ms, {verdict}");
}

#[tokio::main]
async fn main() {
    if std::env::args().any(|arg| arg == "PERF-7") {
        return blocks().await;
    }
    let base = common::serve(&[("/", 200, &table())]).await;
    let fields = json!({
        "name": { "at": ".a a" },
        "price": { "at": ".b", "clean": [{ "match": "[\\d.]+" }] },
        "color": { "at": ".c" },
        "stock": { "at": ".d" },
        "image": { "at": "img", "get": "attr:src" },
    });
    let each = |mut steps: Vec<Value>| {
        steps.push(json!({ "id": "save", "do": "emit" }));
        json!([{ "id": "rows", "do": "each", "at": "tr.item", "steps": steps }])
    };
    let one = each(vec![
        json!({ "id": "read", "do": "extract", "fields": fields }),
    ]);
    let split = fields.as_object().unwrap().iter().map(|(name, read)| {
        json!({ "id": format!("read-{name}"), "do": "extract", "fields": { name: read } })
    });
    let five = each(split.collect());

    // On its own it can be measured more often, as the times vary by more than the trace adds.
    let only_trace = std::env::args().any(|arg| arg == "PERF-4");
    let (runs, slow) = match only_trace {
        true => (5 * RUNS, 1),
        false => (RUNS, SLOW_RUNS),
    };
    let mut times = vec![Vec::new(); 7];
    for i in 0..runs {
        times[1].push(rows(&base, &one, false, false).await);
        times[2].push(rows(&base, &one, false, true).await);
        times[3].push(rows(&base, &five, false, false).await);
        times[4].push(rows(&base, &five, false, true).await);
        if i < slow {
            times[0].push(start(&base).await);
            times[5].push(rows(&base, &one, true, false).await);
            times[6].push(rows(&base, &five, true, false).await);
        }
    }
    let names = [
        ("PERF-3: start Chrome and open a page", Some(1000.0)),
        ("PERF-1: 1,000 rows, 1 extract step", Some(1000.0)),
        ("  the same, traced", None),
        ("PERF-1: 1,000 rows, 5 extract steps", Some(1000.0)),
        ("  the same, traced", None),
        ("  1 step, one by one", None),
        ("  5 steps, one by one", None),
    ];
    let mut middles = Vec::new();
    for ((name, target), times) in names.into_iter().zip(times) {
        middles.push(report(name, times, target));
    }
    for (name, i) in [("1 step", 1), ("5 steps", 3)] {
        let added = (middles[i + 1] / middles[i] - 1.0) * 100.0;
        println!("PERF-4: the trace adds {added:.0}% with {name}, target 10%");
    }
    if only_trace {
        return;
    }

    let shop = shop().await;
    let (mut one, mut eight) = (Vec::new(), Vec::new());
    for _ in 0..SLOW_RUNS {
        one.push(details(&shop, 1).await);
        eight.push(details(&shop, 8).await);
    }
    let one = report("  40 detail pages, one by one", one, None);
    report("PERF-5: the same, 8 at a time", eight, Some(one / 4.0));

    blocks().await;

    let file = std::env::temp_dir().join(format!("rado-speed-{}.csv", std::process::id()));
    std::fs::write(&file, prices()).unwrap();
    let mut flows = Vec::new();
    let mut scripts = Vec::new();
    for _ in 0..RUNS {
        flows.push(flow(&file, false).await);
        scripts.push(flow(&file, true).await);
    }
    std::fs::remove_file(&file).unwrap();
    report("PERF-6: 100,000 rows through a flow", flows, Some(2000.0));
    report(
        "PERF-6: 10,000 rows through a script",
        scripts,
        Some(1000.0),
    );
}
