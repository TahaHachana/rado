//! Measures the targets of the spec (PERF) on local pages:
//! `cargo bench -p rado-run --features integration`.
#![allow(missing_docs)]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use rado_bot::Bot;
use rado_run::{Capture, Event, Next, Options, Plan, Session, SessionOptions, Trace};
use serde_json::{Map, Value, json};

/// The middle of this many runs counts.
const RUNS: usize = 15;
/// The same for what has no target.
const SLOW_RUNS: usize = 3;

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

    let mut times = vec![Vec::new(); 7];
    for i in 0..RUNS {
        times[1].push(rows(&base, &one, false, false).await);
        times[2].push(rows(&base, &one, false, true).await);
        times[3].push(rows(&base, &five, false, false).await);
        times[4].push(rows(&base, &five, false, true).await);
        if i < SLOW_RUNS {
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
}
