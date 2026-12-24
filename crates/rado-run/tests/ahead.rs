//! Reading many elements in one call gives what running the steps one by one does, in Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::Bot;
use rado_run::{Event, Next, Options, Plan};
use serde_json::{Map, Value, json};

/// 250 rows, some of them with something missing or odd.
fn page() -> String {
    let rows = (0..250).map(|i| {
        let price = match i % 50 {
            7 => String::new(),
            9 => "<b>free</b>".into(),
            _ => format!("<b>{i}.50 EUR</b>"),
        };
        format!("<li id=r{i}><a href=/item/{i}>Item {i}</a>{price}<i>x</i><i>{i}</i></li>")
    });
    format!("<h1>Shop</h1><ul>{}</ul>", rows.collect::<String>())
}

/// Everything a run reports: its rows and errors, and its steps.
async fn run(url: &str, steps: &Value, one_by_one: bool) -> (Vec<Value>, Vec<Value>) {
    let bot = json!({
        "rado": 1,
        "name": "test",
        "inputs": { "tag": { "type": "string", "default": "a" } },
        "output": {
            "name": { "type": "string" },
            "price": { "type": "string" },
            "link": { "type": "url" },
            "all": { "type": "list", "items": { "type": "string" } },
            "n": { "type": "integer" },
        },
        "settings": { "timeout": 100 },
        "steps": [
            { "id": "open", "do": "goto", "url": url },
            { "id": "rows", "do": "each", "at": "li", "steps": steps },
        ],
    });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let plan = Plan::new(&bot, &Map::new()).unwrap();
    let page = common::page().await.unwrap();
    let options = Options {
        one_by_one,
        ..Default::default()
    };
    let mut events = Vec::new();
    let mut steps_seen = Vec::new();
    let mut on_event = |event: Event<'_>| {
        match event {
            Event::Row { row, .. } => events.push(Value::Object(row.clone())),
            Event::Started(start) => steps_seen.push(without_times(start.to_json())),
            Event::Ended(end) => steps_seen.push(without_times(end.to_json())),
            Event::Absorbed(error) => events.push(unexplained(error.to_json())),
            _ => {}
        }
        Next::Continue(())
    };
    let summary = plan.run(&page, &options, &mut on_event).await;
    events.extend(summary.error.map(|error| unexplained(error.to_json())));
    (events, steps_seen)
}

fn without_times(mut event: Value) -> Value {
    let keys = event.as_object_mut().unwrap();
    keys.remove("at");
    keys.remove("ms");
    if let Some(error) = keys.get_mut("error") {
        *error = unexplained(error.take());
    }
    event
}

/// An error without how far its selectors got. That is only looked for as long as there is time, so
/// on a slow machine one of two runs may not say it.
fn unexplained(mut error: Value) -> Value {
    if let Some(facts) = error["facts"].as_object_mut() {
        facts.remove("tried");
    }
    let message = error["message"].as_str().unwrap();
    if let Some((what, _)) = message.split_once(" ms: ") {
        error["message"] = format!("{what} ms").into();
    }
    error
}

#[tokio::test]
async fn perf_2_reading_ahead_changes_nothing() {
    let page = page();
    // While the first row without a price is waited for, another gets one, and a name changes.
    // Both were read before in the same call.
    let late = format!(
        "{page}<script>setTimeout(() => {{ r57.insertAdjacentHTML('beforeend', '<b>late</b>');
            r58.querySelector('a').textContent = 'changed' }}, 700)</script>"
    );
    let base = common::serve(&[("/", 200, &page), ("/late", 200, &late)]).await;
    let name = json!({ "id": "name", "do": "extract", "fields": {
        "name": { "at": "${input.tag}" },
        "link": { "at": "a", "get": "attr:href" },
        "all": { "at": "i", "all": true },
    } });
    let price = |more: Value| {
        let mut step =
            json!({ "id": "price", "do": "extract", "fields": { "price": { "at": "b" } } });
        for (key, value) in more.as_object().unwrap() {
            step[key] = value.clone();
        }
        step
    };
    let emit = json!({ "id": "save", "do": "emit" });
    let number = json!({ "price": { "at": "b", "clean": [{ "match": "[\\d.]+" }] } });
    let cases = [
        // Missing values: absorbed, tried again, optional, and ending the run.
        (
            json!([name, price(json!({ "onError": "continue" })), emit]),
            250 + 5,
        ),
        (
            json!([name, price(json!({ "onError": "skip", "retry": 1 })), emit]),
            250,
        ),
        (
            json!([
                name,
                price(json!({ "fields": { "price": { "at": "b", "optional": true } } })),
                emit
            ]),
            250,
        ),
        (json!([name, price(json!({})), emit]), 8),
        // One waits long enough for its value.
        (
            json!([
                name,
                price(json!({ "onError": "skip", "timeout": 1000 })),
                emit
            ]),
            250,
        ),
        // Values that cannot be cleaned, and selectors that change.
        (
            json!([price(json!({ "fields": number, "onError": "skip" })), emit]),
            250,
        ),
        (
            json!([
                { "id": "n", "do": "set", "fields": { "n": "${loop.index}" } },
                { "id": "own", "do": "extract", "fields": { "name": { "at": "a:text('${loop.index}')" } } },
                emit,
            ]),
            250,
        ),
    ];
    let waits = json!([
        name,
        price(json!({ "onError": "skip", "timeout": 1500 })),
        emit
    ]);
    let cases = cases.map(|(steps, count)| ("/", steps, count));
    let cases = cases.into_iter().chain([("/late", waits, 250)]);
    let runs: Vec<_> = cases
        .map(|(path, steps, count)| {
            let base = format!("{base}{path}");
            tokio::spawn(async move {
                let (ahead, one_by_one) =
                    tokio::join!(run(&base, &steps, false), run(&base, &steps, true));
                (path, steps, count, ahead, one_by_one)
            })
        })
        .collect();
    for task in runs {
        let (path, steps, count, (ahead, steps_ahead), (one_by_one, steps_one_by_one)) =
            task.await.unwrap();
        if path == "/late" {
            assert_eq!(ahead[57]["price"], "late");
            assert_eq!(ahead[58]["name"], "changed");
        }
        assert_eq!(ahead.len(), count, "{steps}");
        for (a, b) in ahead.iter().zip(&one_by_one) {
            assert_eq!(a, b, "{steps}");
        }
        assert_eq!(ahead.len(), one_by_one.len(), "{steps}");
        assert!(steps_ahead.len() > count, "{steps}");
        assert!(steps_ahead == steps_one_by_one, "{steps}");
    }
}
