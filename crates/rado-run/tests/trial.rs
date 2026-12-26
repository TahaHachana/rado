//! Trials of flows, for the editor (EDT-22). Nothing here needs a browser.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use rado_bot::{Checked, Flow};
use rado_run::{FlowEvent, FlowPlan, Next, StageState, empty_store, store_rows};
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
