//! The steps as a graph (EDT-13).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::expect;
use open::Open;
use serde_json::{Value, json};

const IDLE: Duration = Duration::from_secs(60);

/// Says what is wrong with how the graph is drawn, or nothing.
const FAULTS: &str = "(() => {
    const faults = [];
    const items = [...document.querySelectorAll('#tree > [role=treeitem]')];
    const boxes = [...document.querySelectorAll('#graph-lines rect')];
    // Borders are never thinner than a pixel, however small it all is.
    const at = (e) => e.getBoundingClientRect();
    const id = (e) => e.dataset.of ?? e.querySelector('.id').textContent;
    const apart = (a, b) => a.right <= b.left + 1 || b.right <= a.left + 1 || a.bottom <= b.top + 1 || b.bottom <= a.top + 1;
    const within = (a, b) => a.left >= b.left - 1 && a.right <= b.right + 1 && a.top >= b.top - 1 && a.bottom <= b.bottom + 1;
    // Those that a step holds follow it, and are deeper.
    const level = (e) => Number(e.getAttribute('aria-level'));
    const held = (item) => { const i = items.indexOf(item); let n = i + 1; while (n < items.length && level(items[n]) > level(item)) n++; return items.slice(i, n); };
    items.forEach((a, i) => items.slice(i + 1).forEach((b) => { if (!apart(at(a), at(b))) faults.push(`${id(a)} is over ${id(b)}`); }));
    for (const word of document.querySelectorAll('#tree .word:not(:empty)')) {
        for (const item of items) if (!apart(at(word), at(item))) faults.push(`the word ${word.textContent} is over ${id(item)}`);
    }
    for (const box of boxes) {
        const inside = held(items.find((item) => id(item) === id(box)));
        for (const item of items) {
            if (inside.includes(item) ? !within(at(item), at(box)) : !apart(at(item), at(box))) faults.push(`${id(item)} and the box of ${id(box)}`);
        }
        const plane = at(document.getElementById('graph-plane'));
        if (!within(at(box), plane)) faults.push(`${id(box)} is cut off`);
    }
    return faults;
})()";

impl Open {
    async fn turns_to_graph(&self) {
        let button = self.tab.locator("#as-graph");
        button.click().await.unwrap();
        let on = expect(&button);
        on.to_have_attribute("aria-pressed", "true").await.unwrap();
    }

    async fn has_no_faults(&self, what: &str) {
        let faults: Vec<String> = self.tab.evaluate(FAULTS).await.unwrap();
        assert!(faults.is_empty(), "{what}: {faults:#?}");
    }

    async fn end(self) {
        self.stop.notify_one();
        self.ended().await;
    }
}

/// Every step type that holds others, in itself and in each other.
fn holders() -> Value {
    let leaf = |id: &str| json!({ "id": id, "do": "wait", "ms": 1 });
    let hold = |prefix: &str, inner: &dyn Fn(&str) -> Value| {
        let id = |name: &str| format!("{prefix}{name}");
        let inside = |name: &str| inner(&id(name));
        json!([
            { "id": id("each"), "do": "each", "at": "li", "steps": [inside("e1"), leaf(&id("e2"))] },
            { "id": id("visit"), "do": "visit", "at": "a", "steps": [inside("v1")] },
            { "id": id("within"), "do": "within", "at": "div", "steps": [] },
            { "id": id("pages"), "do": "paginate", "next": "a", "steps": [inside("p1")] },
            { "id": id("if"), "do": "if", "when": { "exists": "p" }, "steps": [inside("t1"), leaf(&id("t2"))], "else": [inside("f1")] },
            { "id": id("only"), "do": "if", "when": { "exists": "p" }, "steps": [leaf(&id("o1"))] },
            { "id": id("try"), "do": "try", "any": [[inside("a1")], [inside("b1"), leaf(&id("b2"))], [leaf(&id("c1"))]] },
        ])
    };
    let once = |prefix: &str| {
        let steps = hold(&format!("{prefix}-"), &leaf);
        json!({ "id": prefix, "do": "within", "at": "div", "steps": steps })
    };
    json!({ "rado": 1, "name": "holders", "steps": hold("", &once) })
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_13_every_bot_is_drawn_without_overlaps() {
    let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    let mut bots = vec![("holders".to_owned(), holders())];
    for file in std::fs::read_dir(examples).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|end| end == "json") {
            let bot = std::fs::read_to_string(&path).unwrap();
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            bots.push((name, serde_json::from_str(&bot).unwrap()));
        }
    }
    assert!(bots.len() > 5);
    let draw = async |(name, bot): (String, Value)| {
        let open = Open::new(&format!("graph-{name}"), Some(bot), IDLE).await;
        let before = std::fs::read_to_string(&open.file).unwrap();
        open.turns_to_graph().await;
        open.has_no_faults(&name).await;
        if name == "holders" {
            // Steps go to the right, and branches are one below the other.
            let shape = "(() => {
                const at = (id) => [...document.querySelectorAll('#tree [role=treeitem]')].find((e) => e.querySelector('.id').textContent === id).getBoundingClientRect();
                return [at('t1').left === at('f1').left, at('t1').bottom < at('f1').top, Math.abs(at('e2').top - at('each').top) < 1, at('visit').left > at('each').right,
                    [...document.querySelectorAll('#tree .word:not(:empty)')].slice(0, 2).map((e) => e.textContent).join()];
            })()";
            let shape: Value = open.tab.evaluate(shape).await.unwrap();
            assert_eq!(shape, json!([true, true, true, true, "then,else"]));
            // Without the steps of what is folded.
            let folds = open.tab.locator("#tree [aria-expanded=true] > .fold");
            for _ in 0..3 {
                folds.last().click().await.unwrap();
                open.has_no_faults("folded").await;
            }
        }
        // Nothing of it is in the file.
        assert_eq!(std::fs::read_to_string(&open.file).unwrap(), before);
        open.end().await;
    };
    futures::future::join_all(bots.into_iter().map(draw)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_13_the_graph_is_used_with_the_keyboard() {
    let open = Open::new("graph-keys", Some(holders()), IDLE).await;
    open.turns_to_graph().await;
    // It is still a tree, of which each part can be reached and shows then.
    let count =
        "document.querySelectorAll('#tree[role=tree] > [role=treeitem][aria-level]').length";
    let count: usize = open.tab.evaluate(count).await.unwrap();
    assert!(count > 80, "{count}");
    open.select("Inputs").await;
    let visited = "(() => {
        const e = document.activeElement, a = e.getBoundingClientRect(), b = document.getElementById('graph').getBoundingClientRect();
        const isIn = a.left >= b.left - 1 && a.right <= b.right + 1 && a.top >= b.top - 1 && a.bottom <= b.bottom + 1;
        return [[...e.parentNode.children].indexOf(e), isIn && e.ariaSelected === 'true'];
    })()";
    for i in 0..count {
        let at: (usize, bool) = open.tab.evaluate(visited).await.unwrap();
        assert_eq!(at, (i, true));
        open.press(&["ArrowRight"]).await;
    }
    open.press(&["Home"]).await;
    let first = "document.activeElement.querySelector('.id').textContent === 'Inputs'";
    assert!(open.tab.evaluate::<bool>(first).await.unwrap());

    // Folding, and what can be done to a step.
    open.select("each").await;
    open.press(&["ArrowUp"]).await;
    let closed = open.tab.locator("#tree [aria-expanded=false] .id");
    expect(&closed).to_have_text("each").await.unwrap();
    open.has_no_faults("folded").await;
    open.press(&["Alt+ArrowRight"]).await;
    let bot = open.saved().await;
    assert_eq!(bot["steps"][1]["id"], "each");
    open.has_no_faults("moved").await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_13_the_graph_is_moved_and_zoomed() {
    let open = Open::new("graph-zoom", Some(holders()), IDLE).await;
    open.turns_to_graph().await;
    let state = "(() => { const g = document.getElementById('graph'); return [g.scrollLeft, g.scrollTop, Number(document.getElementById('graph-plane').style.zoom), g.scrollWidth - g.clientWidth, g.scrollHeight - g.clientHeight]; })()";
    let state = async || open.tab.evaluate::<[f64; 5]>(state).await.unwrap();
    // Dragged at a place without a step.
    let empty = "(() => { const b = document.getElementById('graph').getBoundingClientRect();
        for (let y = b.top + 60; y < b.bottom - 20; y += 5) for (let x = b.left + 60; x < b.right - 20; x += 5)
            if (!document.elementFromPoint(x, y).closest('[role=treeitem]')) return [x, y]; })()";
    let (x, y): (f64, f64) = open.tab.evaluate(empty).await.unwrap();
    let before = state().await;
    let mouse = open.tab.mouse();
    mouse.move_to(x, y, 1).await.unwrap();
    mouse.down(Default::default()).await.unwrap();
    mouse.move_to(x - 30.0, y - 40.0, 3).await.unwrap();
    mouse.up(Default::default()).await.unwrap();
    let after = state().await;
    assert_eq!(
        (after[0] - before[0], after[1] - before[1]),
        (30.0, 40.0),
        "{before:?} {after:?}"
    );
    let zoom = async |by: &str| {
        let button = open.tab.locator(&format!("[data-zoom='{by}']"));
        button.click().await.unwrap();
        state().await
    };
    assert_eq!(zoom("1.25").await[2], 1.25);
    assert_eq!(zoom("0.8").await[2], 1.0);
    // All of it, or as much as can still be made out.
    let fit = zoom("fit").await;
    assert!(fit[2] == 0.2 || (fit[3] <= 1.0 && fit[4] <= 1.0), "{fit:?}");
    open.has_no_faults("zoomed").await;
    // The wheel of a mouse scrolls along the steps if nothing is above or below.
    while state().await[2] < 0.9 {
        zoom("1.25").await;
    }
    for id in ["each", "visit", "pages", "if", "only", "try"] {
        open.select(id).await;
        open.press(&["ArrowUp"]).await;
    }
    open.press(&["Home"]).await;
    let before = state().await;
    assert!(before[3] > 100.0 && before[4] <= 0.0, "{before:?}");
    mouse.move_to(x, y, 1).await.unwrap();
    mouse.wheel(0.0, 100.0).await.unwrap();
    let mut after = state().await;
    for _ in 0..40 {
        if after[0] > before[0] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        after = state().await;
    }
    assert!(after[0] > before[0], "{after:?}");
    // Back to the list.
    open.tab.locator("#as-graph").click().await.unwrap();
    let placed = "document.querySelectorAll('#tree > [style*=left]').length";
    assert_eq!(open.tab.evaluate::<usize>(placed).await.unwrap(), 0);
    open.end().await;
}
