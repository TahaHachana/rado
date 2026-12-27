//! What the editor needs of flows: trials (EDT-22), and what a stage did to its rows (EDT-23). Nothing here needs a browser.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use rado_bot::{Checked, Flow};
use rado_run::{
    Again, Capture, FlowEvent, FlowHistory, FlowPlan, Next, StageState, empty_store, store_rows,
};
use serde_json::{Map, Value, json};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rado-trial-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Reads two files, and says of each row whether it is new.
fn flow() -> Checked {
    let read = |id: &str| json!([{ "id": id, "do": "read", "file": format!("${{input.{id}}}"), "fields": { "n": { "type": "integer" } } }]);
    let file = json!({ "type": "file" });
    let flow = json!({
        "rado": 1, "name": "x", "inputs": { "a": file, "b": file },
        "output": { "n": { "type": "integer" }, "is": { "type": "string" } },
        "stages": [
            { "id": "all", "do": "merge", "sources": [read("a"), read("b")] },
            { "id": "known", "do": "store", "by": ["n"], "to": "is" },
        ],
    });
    Flow::parse(&flow.to_string(), &mut |_| Err("none".into())).unwrap()
}

/// Runs it, and returns the rows as `1new`, with what went out of each stage.
async fn run(folder: &Path, store: &Path, most: Option<u32>) -> (String, Vec<u64>) {
    let flow = flow();
    let file = |name: &str| Value::from(folder.join(format!("{name}.csv")).to_string_lossy());
    let inputs = Map::from_iter(["a", "b"].map(|name| (name.to_owned(), file(name))));
    let (session, options) = Default::default();
    let mut plan = match most.map(|most| NonZeroU32::new(most).unwrap()) {
        Some(most) => FlowPlan::trial(&flow, &inputs, session, options, Some(store), most),
        None => FlowPlan::new(&flow, &inputs, session, options, Some(store)),
    }
    .unwrap();
    assert!(
        plan.counts()
            .iter()
            .all(|count| count.state == StageState::Waits)
    );
    let mut rows = Vec::new();
    let mut on_event = |event: FlowEvent<'_>| {
        if let FlowEvent::Row { row, .. } = event {
            rows.push(format!("{}{}", row["n"], row["is"].as_str().unwrap()));
        }
        Next::Continue(())
    };
    let summary = plan.run(&mut on_event).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    plan.save().unwrap();
    let counts = plan.counts();
    assert!(counts.iter().all(|count| count.state == StageState::Done));
    plan.close().await;
    (rows.join(" "), counts.iter().map(|c| c.went).collect())
}

#[tokio::test]
async fn edt_22_a_trial_takes_the_first_rows_of_each_source_and_keeps_none() {
    let folder = Folder::new("rows");
    let folder = &*folder.0;
    std::fs::write(folder.join("a.csv"), "n\n1\n2\n3\n").unwrap();
    std::fs::write(folder.join("b.csv"), "n\n4\n").unwrap();
    let store = folder.join("store.jsonl");
    let tried = run(folder, &store, Some(2)).await;
    assert_eq!(tried, ("1new 2new 4new".into(), vec![2, 1, 3, 3]));
    assert!(!store.exists());
    assert_eq!(store_rows(&store), Ok(None));

    let all = run(folder, &store, None).await;
    assert_eq!(all, ("1new 2new 3new 4new".into(), vec![3, 1, 4, 4]));
    assert_eq!(store_rows(&store), Ok(Some(4)));

    // A trial says what is known, and leaves the file as it was.
    std::fs::write(folder.join("b.csv"), "n\n5\n").unwrap();
    let before = std::fs::read_to_string(&store).unwrap();
    let tried = run(folder, &store, Some(1)).await;
    assert_eq!(tried, ("1same 5new".into(), vec![1, 1, 2, 2]));
    assert_eq!(std::fs::read_to_string(&store).unwrap(), before);

    empty_store(&store).unwrap();
    assert_eq!(store_rows(&store), Ok(Some(0)));
    let tried = run(folder, &store, Some(1)).await;
    assert_eq!(tried.0, "1new 5new");
}

#[test]
fn edt_22_only_a_store_is_emptied() {
    let folder = Folder::new("other");
    let other = folder.0.join("notes.txt");
    std::fs::write(&other, "mine").unwrap();
    assert!(
        empty_store(&other)
            .unwrap_err()
            .contains("is no store of rado")
    );
    assert!(store_rows(&other).is_err());
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "mine");
    assert_eq!(empty_store(&folder.0.join("none")), Ok(()));
}

/// Runs stages over a file with the fields `n` and `of`, and reads what is kept of it.
async fn kept(folder: &Path, rows: &str, stages: &[Value]) -> FlowHistory {
    std::fs::write(folder.join("rows.csv"), format!("n,of\n{rows}")).unwrap();
    let fields = json!({ "n": { "type": "integer" }, "of": { "type": "string" } });
    let mut all =
        vec![json!({ "id": "rows", "do": "read", "file": "${input.file}", "fields": fields })];
    all.extend_from_slice(stages);
    let source = json!({
        "rado": 1, "name": "x", "inputs": { "file": { "type": "file" } }, "stages": all,
    });
    let source = source.to_string();
    let flow = Flow::parse(&source, &mut |_| Err("none".into())).unwrap();
    let file = Value::from(folder.join("rows.csv").to_string_lossy());
    let inputs = Map::from_iter([("file".to_owned(), file)]);
    let (session, options) = Default::default();
    let mut plan = FlowPlan::new(&flow, &inputs, session, options, None).unwrap();
    plan.tell_all_rows();
    let trace = plan.trace(folder, &source, None, folder, Capture::Errors);
    let trace = trace.unwrap();
    let mut on_event = |event: FlowEvent<'_>| {
        trace.flow_event(&event);
        Next::Continue(())
    };
    let summary = plan.run(&mut on_event).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    let stages: Vec<_> = plan
        .counts()
        .iter()
        .map(|count| json!({ "stage": count.stage, "in": count.came, "out": count.went }))
        .collect();
    let end = json!({ "ok": true, "stages": stages });
    trace.end(end.as_object().unwrap(), 0).unwrap();
    let run = std::fs::read_dir(folder.join(".rado/runs")).unwrap();
    FlowHistory::read_stages(run.last().unwrap().unwrap().path()).unwrap()
}

#[tokio::test]
async fn edt_23_rows_are_compared_with_those_that_came_in() {
    let folder = Folder::new("compared");
    let stages = [
        json!({ "id": "once", "do": "unique", "by": ["n"] }),
        json!({ "id": "change", "do": "set", "fields": { "of": "${row.of}!", "more": "${row.n}" } }),
        json!({ "id": "order", "do": "sort", "by": [{ "n": "desc" }] }),
        json!({ "id": "all", "do": "group", "by": ["of"], "fields": { "n": { "sum": "n" } } }),
        json!({ "id": "few", "do": "limit", "max": 1 }),
    ];
    let run = kept(&folder.0, "1,a\n1,b\n2,a\n2,c\n", &stages).await;
    let compared = |stage: &str| run.compared(stage).unwrap();

    let first = compared("rows");
    assert_eq!((&first["came"], &first["out"]), (&Value::Null, &json!(4)));
    assert_eq!(first["rows"][0], json!({ "row": { "n": 1, "of": "a" } }));
    let once = compared("once");
    assert_eq!(
        once["dropped"],
        json!([
            { "number": 1, "row": { "n": 1, "of": "b" } },
            { "number": 3, "row": { "n": 2, "of": "c" } },
        ])
    );
    let same = json!({ "row": { "n": 2, "of": "a" }, "from": 2, "new": [], "was": {} });
    assert_eq!(once["rows"][1], same);
    let change = &compared("change")["rows"][0];
    assert_eq!(
        (&change["new"], &change["was"]),
        (&json!(["more"]), &json!({ "of": "a" }))
    );
    let order = compared("order");
    assert_eq!(
        (&order["rows"][0]["from"], &order["dropped"]),
        (&json!(1), &json!([]))
    );
    // Of a group, the first row counts. None is dropped.
    let all = compared("all");
    assert_eq!(all["rows"][0]["was"], json!({ "n": 2 }));
    assert_eq!((&all["in"], &all["out"]), (&json!(2), &json!(1)));
    assert_eq!(all["dropped"], json!([]));
    assert!(run.compared("none").unwrap_err().contains("no stage"));

    let from = |stage: &str, field: &str| {
        let origins = run.origins(Some(stage), 0, field).unwrap();
        origins
            .into_iter()
            .map(|from| from.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(from("change", "of"), ["change, from rows row 0"]);
    assert_eq!(from("order", "n"), ["rows row 2"]);
}

/// The flow of [`kept`] with these stages, as it is now.
fn changed(stages: &[Value], inputs: &Value) -> Checked {
    let fields = json!({ "n": { "type": "integer" }, "of": { "type": "string" } });
    let mut all =
        vec![json!({ "id": "rows", "do": "read", "file": "${input.file}", "fields": fields })];
    all.extend_from_slice(stages);
    let mut declared = json!({ "file": { "type": "file" } });
    let more = inputs.as_object().unwrap().clone();
    declared.as_object_mut().unwrap().extend(more);
    let source = json!({ "rado": 1, "name": "x", "inputs": declared, "stages": all });
    Flow::parse(&source.to_string(), &mut |_| Err("none".into())).unwrap()
}

/// Works out the rows after a stage from those of the last run in `folder`.
async fn again(folder: &Path, flow: &Checked, given: &Value, stage: &str) -> Result<Again, String> {
    let run = std::fs::read_dir(folder.join(".rado/runs")).unwrap();
    let run = run.last().unwrap().unwrap().path();
    let given = given.as_object().unwrap();
    Again::new(run, flow, given, stage, &Default::default()).await
}

fn rows(found: &Value) -> Vec<Value> {
    let rows = found["rows"].as_array().unwrap().iter();
    rows.map(|row| row["row"]["n"].clone()).collect()
}

#[tokio::test]
async fn edt_23_a_changed_stage_works_on_the_rows_of_the_last_run() {
    let folder = Folder::new("again");
    let folder = &*folder.0;
    let at_least = |least: Value| json!({ "id": "some", "do": "filter", "when": { "at_least": ["${row.n}", least] } });
    let double = json!({ "id": "said", "do": "set", "fields": { "of": "${row.of}!" } });
    let sort = json!({ "id": "order", "do": "sort", "by": [{ "n": "desc" }] });
    let first = [at_least(json!(3)), double.clone(), sort.clone()];
    kept(folder, "1,a\n2,b\n3,c\n4,d\n", &first).await;
    // It is not read again.
    std::fs::remove_file(folder.join("rows.csv")).unwrap();
    let none = json!({});

    // As it was, the rows are those of the run.
    let same = changed(&first, &none);
    let found = again(folder, &same, &none, "order").await.unwrap();
    assert!(!found.is_made());
    let found = found.compared().unwrap();
    assert_eq!(
        (rows(&found), &found["changed"]),
        (vec![json!(4), json!(3)], &json!([]))
    );

    // The changed stage, and those after it.
    let other = changed(&[at_least(json!(2)), double.clone(), sort.clone()], &none);
    let some = again(folder, &other, &none, "some").await.unwrap();
    let found = some.compared().unwrap();
    assert_eq!(rows(&found), [2, 3, 4]);
    assert_eq!((&found["in"], &found["out"]), (&json!(4), &json!(3)));
    assert_eq!(
        found["dropped"],
        json!([{ "number": 0, "row": { "n": 1, "of": "a" } }])
    );
    assert_eq!(
        (&found["isAgain"], &found["isPart"]),
        (&json!(true), &json!(false))
    );
    let order = again(folder, &other, &none, "order").await.unwrap();
    let found = order.compared().unwrap();
    assert_eq!(
        (rows(&found), &found["changed"]),
        (vec![json!(4), json!(3), json!(2)], &json!([]))
    );
    // Where a value is from is known as after a run.
    let from = order
        .history()
        .unwrap()
        .origins(Some("order"), 2, "of")
        .unwrap();
    assert_eq!(from[0].text, "said, from rows row 1");
    // What comes before it is the run's.
    assert!(
        !again(folder, &other, &none, "rows")
            .await
            .unwrap()
            .is_made()
    );

    // One that is new, one that is gone, and an error.
    let limit = json!({ "id": "one", "do": "limit", "max": 1 });
    let shorter = changed(&[sort, limit], &none);
    let found = again(folder, &shorter, &none, "one").await.unwrap();
    let found = found.compared().unwrap();
    assert_eq!((rows(&found), &found["out"]), (vec![json!(4)], &json!(1)));
    let wrong = json!({ "id": "wrong", "do": "set", "fields": { "n": { "value": "${row.of}", "type": "integer" } } });
    let wrong = changed(&[wrong], &none);
    let found = again(folder, &wrong, &none, "wrong").await.unwrap();
    let found = found.compared().unwrap();
    assert!(
        found["error"].as_str().unwrap().contains("wrong in row 0"),
        "{found}"
    );

    // The value of an input counts, and that of the run if there is none.
    let least = json!({ "least": { "type": "integer", "required": true } });
    let by_input = changed(&[at_least(json!("${input.least}"))], &least);
    let found = again(folder, &by_input, &json!({ "least": 4 }), "some").await;
    assert_eq!(rows(&found.unwrap().compared().unwrap()), [4]);

    // Another source has no rows yet.
    let mut merged = json!({ "id": "both", "do": "merge" });
    let read = |id: &str| json!([{ "id": id, "do": "read", "file": "${input.file}", "fields": { "n": { "type": "integer" } } }]);
    merged["sources"] = json!([read("rows"), read("more")]);
    let source = json!({
        "rado": 1, "name": "x", "inputs": { "file": { "type": "file" } }, "stages": [merged],
    });
    let merged = Flow::parse(&source.to_string(), &mut |_| Err("none".into())).unwrap();
    let why = again(folder, &merged, &none, "both").await.unwrap_err();
    assert_eq!(why, "more has not run yet");
}

#[tokio::test]
async fn edt_23_the_rows_of_a_changed_source_are_marked() {
    let folder = Folder::new("marked");
    let folder = &*folder.0;
    let limit = json!({ "id": "few", "do": "limit", "max": 1 });
    kept(folder, "1,a\n2,b\n", std::slice::from_ref(&limit)).await;
    let fields = json!({ "n": { "type": "number" }, "of": { "type": "string" } });
    let source = json!({
        "rado": 1, "name": "x", "inputs": { "file": { "type": "file" } },
        "stages": [{ "id": "rows", "do": "read", "file": "${input.file}", "fields": fields }, limit],
    });
    let flow = Flow::parse(&source.to_string(), &mut |_| Err("none".into())).unwrap();
    for stage in ["rows", "few"] {
        let found = again(folder, &flow, &json!({}), stage).await.unwrap();
        let found = found.compared().unwrap();
        assert_eq!(found["changed"], json!(["rows"]));
    }
}

#[tokio::test]
async fn edt_23_a_changed_store_compares_with_what_was_there_before_the_run() {
    let folder = Folder::new("stored");
    let folder = &*folder.0;
    let store = folder.join("store.jsonl");
    let file = folder.join("rows.csv");
    let known = |ignore: &[&str]| {
        let known =
            json!({ "id": "known", "do": "store", "by": ["n"], "to": "is", "ignore": ignore });
        changed(&[known], &json!({}))
    };
    let inputs = json!({ "file": file.to_string_lossy() });
    for (rows, runs) in [("1,a\n2,b\n", 1), ("1,c\n2,b\n3,d\n", 2)] {
        std::fs::write(&file, format!("n,of\n{rows}")).unwrap();
        let (flow, given) = (known(&[]), inputs.as_object().unwrap());
        let (session, options) = Default::default();
        let mut plan = FlowPlan::new(&flow, given, session, options, Some(&store)).unwrap();
        plan.tell_all_rows();
        let source = flow.flow.to_text();
        let trace = plan.trace(folder, &source, None, folder, Capture::Errors);
        let trace = trace.unwrap();
        let mut on_event = |event: FlowEvent<'_>| {
            trace.flow_event(&event);
            Next::Continue(())
        };
        assert!(plan.run(&mut on_event).await.error.is_none());
        plan.save().unwrap();
        trace
            .end(json!({ "ok": true }).as_object().unwrap(), 0)
            .unwrap();
        let all = std::fs::read_dir(folder.join(".rado/runs")).unwrap();
        let all: Vec<_> = all.map(|run| run.unwrap().path()).collect();
        // Only the last run has a copy.
        let copies = all.iter().filter(|run| run.join("store.jsonl").exists());
        assert_eq!((all.len(), copies.count()), (runs, 1));
    }
    let before = std::fs::read_to_string(&store).unwrap();
    let all = std::fs::read_dir(folder.join(".rado/runs")).unwrap();
    let last = all
        .map(|run| run.unwrap().path())
        .find(|run| run.join("store.jsonl").exists());
    let last = last.unwrap();
    let given = inputs.as_object().unwrap();
    let words = async |flow: &Checked| {
        let again = Again::new(last.clone(), flow, given, "known", &Default::default()).await;
        let found = again.unwrap().compared().unwrap();
        let rows = found["rows"].as_array().unwrap().iter();
        let words = rows.map(|row| row["row"]["is"].as_str().unwrap().to_owned());
        words.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(words(&known(&[])).await, "changed same new");
    assert_eq!(words(&known(&["of"])).await, "same same new");
    assert_eq!(std::fs::read_to_string(&store).unwrap(), before);
}
