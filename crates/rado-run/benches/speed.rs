//! Measures the targets of the spec (PERF) on local pages:
//! `cargo bench -p rado-run --features integration`.
#![allow(missing_docs)]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::time::{Duration, Instant};

use rado_bot::Bot;
use rado_run::{Event, Next, Options, Plan, Session, SessionOptions};
use serde_json::{Map, Value, json};

/// The middle of this many runs counts.
const RUNS: usize = 7;

/// 1,000 rows of 5 fields.
fn table() -> String {
    let rows = (0..1000).map(|i| {
        format!(
            "<tr class=item><td class=a><a href=/item/{i}>Item {i}</a><td class=b>{i}.50 EUR\
             <td class=c>Blue<td class=d>in stock<td class=e><img src=/img/{i}.png></tr>"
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
async fn rows(url: &str, steps: &Value, one_by_one: bool) -> Duration {
    let open = bot(&json!([{ "id": "open", "do": "goto", "url": url }]));
    let read = bot(steps);
    let page = common::page().await.unwrap();
    let options = Options {
        one_by_one,
        ..Default::default()
    };
    let none = Map::new();
    let opened = Plan::new(&open, &none).unwrap();
    let summary = opened
        .run(&page, &options, &mut |_: Event<'_>| Next::Continue(()))
        .await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    let plan = Plan::new(&read, &none).unwrap();
    let started = Instant::now();
    let summary = plan
        .run(&page, &options, &mut |_: Event<'_>| Next::Continue(()))
        .await;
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

fn report(name: &str, mut times: Vec<Duration>, target: Option<f64>) {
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
}

#[tokio::main]
async fn main() {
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

    let mut times = vec![Vec::new(); 5];
    for _ in 0..RUNS {
        times[0].push(start(&base).await);
        times[1].push(rows(&base, &one, false).await);
        times[2].push(rows(&base, &five, false).await);
        times[3].push(rows(&base, &one, true).await);
        times[4].push(rows(&base, &five, true).await);
    }
    let names = [
        ("PERF-3: start Chrome and open a page", Some(1000.0)),
        ("PERF-1: 1,000 rows, 1 extract step", Some(1000.0)),
        ("PERF-1: 1,000 rows, 5 extract steps", Some(1000.0)),
        ("  the same, 1 step, one by one", None),
        ("  the same, 5 steps, one by one", None),
    ];
    for ((name, target), times) in names.into_iter().zip(times) {
        report(name, times, target);
    }
}
