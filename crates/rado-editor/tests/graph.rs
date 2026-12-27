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
    const slots = [...document.querySelectorAll('#graph-slots > button')];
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
    slots.forEach((slot, n) => { for (const other of [...items, ...slots.slice(n + 1)]) if (!apart(at(slot), at(other))) faults.push(`a place is over ${other.textContent}`); });
    for (const did of document.querySelectorAll('#tree .did:not(:empty)')) {
        for (const other of [...items.filter((item) => !item.contains(did)), ...document.querySelectorAll('#tree .fold:not(:empty)')]) if (!apart(at(did), at(other))) faults.push(`the sign ${did.textContent} is over ${other.textContent}`);
    }
    for (const word of document.querySelectorAll('#tree .word:not(:empty)')) {
        for (const item of items) if (!apart(at(word), at(item))) faults.push(`the word ${word.textContent} is over ${id(item)}`);
    }
    for (const count of document.querySelectorAll('#graph-counts > :not(:empty)')) {
        for (const other of [...items, ...slots, ...document.querySelectorAll('#tree .word:not(:empty), #tree .did:not(:empty)')]) if (!apart(at(count), at(other))) faults.push(`the count ${count.dataset.of} is over ${other.textContent}`);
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
            { "id": id("while"), "do": "while", "when": { "exists": "p" }, "steps": [inside("w1")] },
            { "id": id("options"), "do": "each_option", "at": "select", "steps": [inside("o1"), leaf(&id("o2"))] },
            { "id": id("if"), "do": "if", "when": { "exists": "p" }, "steps": [inside("t1"), leaf(&id("t2"))], "else": [inside("f1")] },
            { "id": id("only"), "do": "if", "when": { "exists": "p" }, "steps": [leaf(&id("y1"))] },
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
    open.select("each").await;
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
    let first = "document.activeElement.querySelector('.id').textContent === 'each'";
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
    for id in [
        "each", "visit", "pages", "while", "options", "if", "only", "try",
    ] {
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

/// A loop with a step, then a condition with a step in one branch.
fn small() -> Value {
    let leaf = |id: &str| json!({ "id": id, "do": "wait", "ms": 1 });
    json!({ "rado": 1, "name": "small", "steps": [
        leaf("a"),
        { "id": "loop", "do": "each", "at": "li", "steps": [leaf("b")] },
        { "id": "if", "do": "if", "when": { "exists": "p" }, "steps": [leaf("c")] },
    ] })
}

/// The ids of a bot's steps, with those that each holds.
fn shape(steps: &Value) -> String {
    let steps = steps.as_array().into_iter().flatten();
    let one = |step: &Value| {
        let id = step["id"].as_str().unwrap();
        let inner = |key: &str| match step.get(key) {
            Some(steps) => format!("({})", shape(steps)),
            None => String::new(),
        };
        format!("{id}{}{}", inner("steps"), inner("else"))
    };
    steps.map(one).collect::<Vec<_>>().join(" ")
}

impl Open {
    async fn middle(&self, element: &str) -> (f64, f64) {
        let script = format!(
            "(() => {{ const b = {element}.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; }})()"
        );
        self.tab.evaluate(&script).await.unwrap()
    }

    async fn step(&self, id: &str) -> (f64, f64) {
        let of = "[...document.querySelectorAll('#tree > *')].find((e) => e.querySelector('.id').textContent ===";
        self.middle(&format!("{of} '{id}')")).await
    }

    async fn slot(&self, n: usize) -> (f64, f64) {
        self.middle(&format!(
            "document.getElementById('graph-slots').children[{n}]"
        ))
        .await
    }

    /// Drags from one place to another, without letting go.
    async fn drags(&self, from: (f64, f64), to: (f64, f64)) {
        let mouse = self.tab.mouse();
        mouse.move_to(from.0, from.1, 1).await.unwrap();
        mouse.down(Default::default()).await.unwrap();
        mouse.move_to(to.0, to.1, 5).await.unwrap();
    }

    async fn lets_go(&self) -> String {
        self.tab.mouse().up(Default::default()).await.unwrap();
        self.shape().await
    }

    async fn shape(&self) -> String {
        shape(&self.saved().await["steps"])
    }
}

/// The places are, in this order: before a, before the loop, before b and after it, before the
/// condition, before c and after it, in the other branch, and at the end.
#[tokio::test(flavor = "multi_thread")]
async fn edt_13_steps_are_added_and_dragged_on_the_lines() {
    let open = Open::new("graph-drag", Some(small()), IDLE).await;
    open.tab
        .set_viewport(rado_cdp::Viewport {
            width: 2600,
            height: 1000,
        })
        .await
        .unwrap();
    open.turns_to_graph().await;
    open.has_no_faults("small").await;
    let places = open.tab.locator("#graph-slots > button");
    expect(&places).to_have_count(9).await.unwrap();

    // Added where it was asked for, not after the selected step.
    places.nth(3).click().await.unwrap();
    open.write("reload").await;
    open.press(&["Enter"]).await;
    assert_eq!(open.shape().await, "a loop(b reload) if(c)");
    open.has("#tree [aria-selected=true] .id", "reload").await;
    open.tab.locator("[data-act=undo]").click().await.unwrap();
    assert_eq!(open.shape().await, "a loop(b) if(c)");

    // Into the loop, to the other branch, which has no steps, and to the end.
    open.drags(open.step("a").await, open.slot(3).await).await;
    let nearest = open.tab.locator("#graph-slots .nearest");
    expect(&nearest).to_have_count(1).await.unwrap();
    assert_eq!(open.lets_go().await, "loop(b a) if(c)");
    open.has("#tree [aria-selected=true] .id", "a").await;
    open.has_no_faults("moved").await;
    open.press(&["Control+z"]).await;
    assert_eq!(open.shape().await, "a loop(b) if(c)");
    // Several at once.
    open.select("a").await;
    open.click_with("if", 2).await;
    open.drags(open.step("if").await, open.slot(3).await).await;
    assert_eq!(open.lets_go().await, "loop(b a if(c))");
    assert_eq!(open.chosen().await, "a if");
    open.press(&["Control+z"]).await;
    assert_eq!(open.shape().await, "a loop(b) if(c)");
    open.drags(open.step("a").await, open.slot(7).await).await;
    assert_eq!(open.lets_go().await, "loop(b) if(c)(a)");
    // The whole loop, with what is in it.
    open.drags(open.step("loop").await, open.slot(7).await)
        .await;
    assert_eq!(open.lets_go().await, "if(c)(a loop(b))");

    // Not into itself, not to where nothing is, and not after Escape.
    open.drags(open.step("if").await, open.slot(2).await).await;
    expect(&nearest).to_have_count(0).await.unwrap();
    assert_eq!(open.lets_go().await, "if(c)(a loop(b))");
    let (x, y) = open.step("a").await;
    open.drags((x, y), (x, y + 200.0)).await;
    assert_eq!(open.lets_go().await, "if(c)(a loop(b))");
    open.drags(open.step("a").await, open.slot(1).await).await;
    expect(&nearest).to_have_count(1).await.unwrap();
    open.press(&["Escape"]).await;
    expect(&nearest).to_have_count(0).await.unwrap();
    assert_eq!(open.lets_go().await, "if(c)(a loop(b))");
    // A click still selects.
    let (x, y) = open.step("c").await;
    let click = open.tab.mouse().click(x, y, Default::default());
    click.await.unwrap();
    open.has("#tree [aria-selected=true] .id", "c").await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_13_the_view_is_the_one_that_was_used_last() {
    let open = Open::new("graph-last", Some(small()), IDLE).await;
    let other = Open::new("graph-next", Some(small()), IDLE).await;
    let button = open.tab.locator("#as-graph");
    let is_graph = async |pressed: &str| {
        let step = open.tab.locator("#tree > :first-child");
        expect(&step).to_be_visible().await.unwrap();
        let is = expect(&button);
        is.to_have_attribute("aria-pressed", pressed).await.unwrap();
    };
    is_graph("false").await;
    open.turns_to_graph().await;
    // Another editor, at another port, in the same browser.
    open.tab.goto(&other.address).await.unwrap();
    is_graph("true").await;
    open.has_no_faults("next").await;
    button.click().await.unwrap();
    open.tab.goto(&open.address).await.unwrap();
    is_graph("false").await;
    open.end().await;
    other.end().await;
}

impl Open {
    /// Waits until the state of the run contains `text`.
    async fn runs_until(&self, text: &str) {
        let state = self.tab.locator("#run-state");
        let state = expect(&state).with_timeout(Duration::from_secs(20));
        state.to_contain_text(text).await.unwrap();
    }

    async fn click(&self, selector: &str) {
        self.tab.locator(selector).click().await.unwrap();
    }

    /// Waits until the signs of the steps that have one are these, such as `read: ✓ 2`.
    async fn signs(&self, wanted: &str) {
        let script = "[...document.querySelectorAll('#tree > *')].filter((e) => e.lastElementChild.textContent).map((e) => `${e.querySelector('.id').textContent}: ${e.lastElementChild.textContent.replaceAll('\\ufe0e', '')}`).join(', ')";
        let mut signs = String::new();
        for _ in 0..100 {
            signs = self.tab.evaluate(script).await.unwrap();
            if signs == wanted {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(signs, wanted);
    }

    /// What is said of a step that ran.
    async fn said(&self, id: &str) -> String {
        let script = format!(
            "[...document.querySelectorAll('#tree > *')].find((e) => e.querySelector('.id').textContent === '{id}').lastElementChild.getAttribute('aria-label')"
        );
        self.tab.evaluate(&script).await.unwrap()
    }
}

/// A run is followed, and the cause of a failed one is found, without leaving the graph.
#[tokio::test(flavor = "multi_thread")]
async fn edt_14_a_run_is_followed_in_the_graph() {
    let page = "<ul><li><b>One</b></li><li><b>Two</b></li><li><i>Three</i></li></ul>";
    let url = common::serve(&[("/", 200, page), ("/never", 200, "")]).await;
    let read = |id: &str, at: &str| json!({ "id": id, "do": "extract", "fields": { "title": { "at": at } }, "timeout": 200 });
    let mut optional = read("maybe", "em");
    optional["onError"] = "continue".into();
    let bot = json!({ "rado": 1, "name": "signs", "output": { "title": { "type": "string" } }, "steps": [
        { "id": "open", "do": "goto", "url": url },
        { "id": "books", "do": "each", "at": "li", "steps": [
            { "id": "either", "do": "try", "any": [[read("first", "u")], [{ "id": "second", "do": "wait", "ms": 1 }]] },
            optional,
            read("read", "b"),
            { "id": "out", "do": "emit" },
        ] },
    ] });
    let open = Open::new("graph-run", Some(bot), IDLE).await;
    open.has("#window", "Chrome is open").await;
    open.turns_to_graph().await;
    open.signs("").await;
    open.select("out").await;
    open.start("to").await;
    open.runs_until("Paused before out in books[0]").await;
    open.signs(
        "open: ✓, books: ↻ 1, either: ✓, first: ✓ ! 1, second: ✓, maybe: ✓ ! 1, read: ✓, out: Ⅱ",
    )
    .await;
    open.has("#tree [aria-current] .id", "out").await;
    open.has_no_faults("paused").await;

    // It says why it failed on the step.
    open.click("[data-command=continue]").await;
    open.runs_until("Failed at read in books[2]").await;
    open.signs("open: ✓, books: ↻ 3, either: ✓ 3, first: ✓ 3 ! 3, second: ✓ 3, maybe: ✓ 3 ! 3, read: Ⅱ ✗, out: ✓ 2").await;
    let said = open.said("read").await;
    assert!(said.contains("nothing matched b"), "{said}");
    // In a folded step, it is shown there.
    open.select("books").await;
    open.press(&["ArrowUp"]).await;
    open.has("#tree [aria-current] .id", "books").await;
    open.press(&["ArrowDown"]).await;
    open.has("#tree [aria-current] .id", "read").await;
    open.click("[data-command=stop]").await;
    open.runs_until("Failed at read").await;
    let over = "open: ✓, books: ✗ ↻ 3, either: ✓ 3, first: ✓ 3 ! 3, second: ✓ 3, maybe: ✓ 3 ! 3, read: ✗, out: ✓ 2";
    open.signs(over).await;
    let said = open.said("read").await;
    assert!(
        said.contains("ran 3 times, failed, title: nothing matched b"),
        "{said}"
    );
    let current = open.tab.locator("#tree [aria-current]");
    expect(&current).to_have_count(0).await.unwrap();

    // Another run, and then the one before.
    open.select("read").await;
    open.set("in:steps[1].steps[2].fields.title.at", "b, i")
        .await;
    open.saved().await;
    open.start("").await;
    open.runs_until("All steps ran").await;
    open.click("[data-command=stop]").await;
    open.runs_until("Ended (3 rows").await;
    let fine = "open: ✓, books: ↻ 3, either: ✓ 3, first: ✓ 3 ! 3, second: ✓ 3, maybe: ✓ 3 ! 3, read: ✓ 3, out: ✓ 3";
    open.signs(fine).await;
    open.click("[data-view=past]").await;
    let options = open.tab.locator("#past-run option");
    expect(&options).to_have_count(2).await.unwrap();
    let older = "(() => { const s = document.getElementById('past-run'); s.selectedIndex = 1; s.dispatchEvent(new Event('change')); })()";
    open.tab.evaluate::<Value>(older).await.unwrap();
    open.signs(over).await;
    let line = open.tab.locator("#past-did");
    expect(&line)
        .to_contain_text("ended early, 2 rows")
        .await
        .unwrap();
    open.click("#past-did button").await;
    open.signs(fine).await;
    expect(&line).to_be_hidden().await.unwrap();

    // While a step takes its time, it is the one that shows.
    let steps = open.tab.locator("#past-run");
    expect(&steps).to_be_visible().await.unwrap();
    open.select("open").await;
    open.set("in:steps[0].url", &format!("{url}/never")).await;
    open.saved().await;
    open.start("").await;
    open.signs("open: ▶").await;
    open.click("[data-command=stop]").await;
    open.runs_until("Ended").await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_16_the_steps_get_as_much_room_as_wanted() {
    let open = Open::new("graph-room", Some(small()), IDLE).await;
    open.has("#window", "Chrome is open").await;
    let live = open.tab.locator("#bot.live");
    expect(&live).to_have_count(1).await.unwrap();
    let size = async || -> (f64, f64) {
        let script = "(() => { const [a, b] = ['steps', 'bot'].map((id) => document.getElementById(id).getBoundingClientRect()); return [a.width / b.width, a.height / b.height]; })()";
        open.tab.evaluate(script).await.unwrap()
    };
    let is = async |wide: f64, high: f64| {
        let now = size().await;
        assert!(
            (now.0 - wide).abs() < 0.02 && (now.1 - high).abs() < 0.02,
            "{now:?} is not {wide} and {high}"
        );
    };
    is(0.6, 0.4).await;
    let (x, y) = open.middle("document.getElementById('split-down')").await;
    let bot = "document.getElementById('bot').getBoundingClientRect()";
    let (width, height): (f64, f64) = open
        .tab
        .evaluate(&format!("[{bot}.width, {bot}.height]"))
        .await
        .unwrap();
    open.drags((x, y), (x, y - height * 0.3)).await;
    open.tab.mouse().up(Default::default()).await.unwrap();
    is(0.6, 0.7).await;
    let (x, y) = open.middle("document.getElementById('split-across')").await;
    // Not without end.
    open.drags((x, y), (width - 1.0, y)).await;
    open.tab.mouse().up(Default::default()).await.unwrap();
    is(0.8, 0.7).await;
    // With the keyboard.
    open.press(&["ArrowLeft"; 5]).await;
    is(0.7, 0.7).await;
    let border = open.tab.locator("#split-across");
    let border = expect(&border);
    border
        .to_have_attribute("aria-valuenow", "70")
        .await
        .unwrap();

    // The form has a border of its own, above the results.
    let share = "document.getElementById('step').getBoundingClientRect().height / document.getElementById('bot').getBoundingClientRect().height";
    let form = async || -> f64 { open.tab.evaluate(share).await.unwrap() };
    open.tab.locator("#split-down").focus().await.unwrap();
    open.press(&["ArrowDown"; 15]).await;
    is(0.7, 0.4).await;
    let (x, y) = open.middle("document.getElementById('split-form')").await;
    open.drags((x, y), (x, y + height * 0.15)).await;
    open.tab.mouse().up(Default::default()).await.unwrap();
    assert!((form().await - 0.55).abs() < 0.02, "{}", form().await);
    open.press(&["ArrowUp"]).await;
    assert!((form().await - 0.53).abs() < 0.02, "{}", form().await);
    open.tab.locator("#split-form").dblclick().await.unwrap();
    assert!((form().await - 0.4).abs() < 0.02, "{}", form().await);
    open.tab.locator("#split-down").focus().await.unwrap();
    open.press(&["ArrowUp"; 15]).await;
    is(0.7, 0.7).await;

    // The same next time.
    open.tab.reload().await.unwrap();
    expect(&live).to_have_count(1).await.unwrap();
    is(0.7, 0.7).await;
    open.tab.locator("#split-down").dblclick().await.unwrap();
    is(0.7, 0.4).await;
    // Without the site, the steps have a size of their own.
    let plain = "document.getElementById('bot').classList.remove('live') ?? (document.getElementById('site').hidden = true)";
    open.tab.evaluate::<Value>(plain).await.unwrap();
    is(0.4, 0.6).await;
    open.end().await;
}

/// Reads the file of an input.
fn read(id: &str) -> Value {
    json!({ "id": id, "do": "read", "file": "${input.list}", "fields": { "n": { "type": "integer" } } })
}

fn keep(id: &str, most: u32) -> Value {
    json!({ "id": id, "do": "filter", "when": { "at_most": ["${row.n}", most] } })
}

fn meet(id: &str, sources: &[&[Value]]) -> Value {
    json!({ "id": id, "do": "merge", "sources": sources })
}

fn join(id: &str, stages: &[Value]) -> Value {
    json!({ "id": id, "do": "join", "by": ["n"], "into": id, "stages": stages })
}

fn flow(stages: &[Value]) -> Value {
    json!({
        "rado": 1, "name": "lines", "inputs": { "list": { "type": "file" } },
        "output": { "n": { "type": "integer" } }, "stages": stages,
    })
}

/// Two sources that come together, and another that is joined to them.
fn lines() -> Value {
    flow(&[
        meet("all", &[&[read("a"), keep("few", 2)], &[read("b")]]),
        join("more", &[read("c"), keep("one", 1)]),
        keep("last", 1),
    ])
}

/// The ids of stages, with those in them.
fn stages_of(stages: &Value) -> String {
    let stages = stages.as_array().unwrap().iter().map(|stage| {
        let sources = stage["sources"].as_array().into_iter().flatten();
        let inner = sources.chain(stage.get("stages"));
        let inner: String = inner.map(|list| format!("({})", stages_of(list))).collect();
        format!("{}{inner}", stage["id"].as_str().unwrap())
    });
    stages.collect::<Vec<_>>().join(" ")
}

/// Where a stage is, by its id, for scripts.
const PLACE: &str = "const at = (id) => [...document.querySelectorAll('#tree [role=treeitem]')].find((e) => e.querySelector('.id').textContent === id).getBoundingClientRect();";

impl Open {
    async fn is_wide(&self) {
        let size = rado_cdp::Viewport {
            width: 2600,
            height: 1000,
        };
        self.tab.set_viewport(size).await.unwrap();
    }

    async fn flow_is(&self, expected: &str) {
        assert_eq!(stages_of(&self.saved().await["stages"]), expected);
    }

    /// Has a place for a new stage that is on the line to this one.
    async fn slot_before(&self, id: &str) -> (f64, f64) {
        let script = format!(
            "(() => {{ {PLACE} const b = at('{id}'); const y = b.top + b.height / 2; const all = [...document.querySelectorAll('#graph-slots > button')].map((e) => e.getBoundingClientRect()).map((s) => [s.left + s.width / 2, s.top + s.height / 2]); return all.filter(([x, up]) => x < b.left && Math.abs(up - y) < 2).at(-1); }})()"
        );
        self.tab.evaluate(&script).await.unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_19_the_lines_of_a_flow_come_together() {
    let nested = flow(&[
        meet(
            "outer",
            &[
                &[
                    meet(
                        "inner",
                        &[&[read("a")], &[read("b"), keep("b2", 3)], &[read("c")]],
                    ),
                    join("aside", &[meet("deep", &[&[read("d")], &[read("e")]])]),
                ],
                &[read("f"), join("g", &[read("h"), join("i", &[read("j")])])],
            ],
        ),
        join("k", &[read("l")]),
        keep("end", 2),
    ]);
    let open = Open::flow("graph-nested", Some(nested), &[]).await;
    open.is_wide().await;
    let before = std::fs::read_to_string(&open.file).unwrap();
    open.turns_to_graph().await;
    open.has_no_faults("nested").await;
    let shape = format!(
        "(() => {{ {PLACE} const level = (a, b) => Math.abs(at(a).top - at(b).top) < 2; const under = (a, b) => at(a).bottom < at(b).top; return [
            ['inner', 'f', 'g'].every((id) => at(id).right < at('outer').left), under('a', 'b') && under('b', 'c') && under('aside', 'f'),
            level('inner', 'aside'), level('outer', 'k') && level('k', 'end'), under('k', 'l') && at('l').right < at('k').left && at('l').left > at('outer').right,
            [...document.querySelectorAll('#tree .word:not(:empty)')].map((e) => e.textContent).join(' ')]; }})()"
    );
    let shape: Value = open.tab.evaluate(&shape).await.unwrap();
    let words = "first first then then with first then then with with with";
    assert_eq!(shape, json!([true, true, true, true, true, words]));
    // Without the sources of what is folded.
    for _ in 0..4 {
        let folds = open.tab.locator("#tree [aria-expanded=true] > .fold");
        folds.last().click().await.unwrap();
        open.has_no_faults("folded").await;
    }
    assert_eq!(std::fs::read_to_string(&open.file).unwrap(), before);
    // The view is the one that was used last.
    open.tab.reload().await.unwrap();
    let button = open.tab.locator("#as-graph");
    let on = expect(&button);
    on.to_have_attribute("aria-pressed", "true").await.unwrap();
    button.click().await.unwrap();
    let placed = "document.querySelectorAll('#tree > [style*=left]').length";
    assert_eq!(open.tab.evaluate::<usize>(placed).await.unwrap(), 0);
    let folder = open.file.parent().unwrap().to_owned();
    open.end().await;
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_19_stages_are_added_and_moved_on_the_lines() {
    let open = Open::flow("graph-stages", Some(lines()), &[]).await;
    open.is_wide().await;
    open.turns_to_graph().await;
    open.has_no_faults("lines").await;
    // All of it is in view then, and can be dragged to.
    open.tab.locator("[data-zoom=fit]").click().await.unwrap();
    let start = "all(a few)(b) more(c one) last";
    open.flow_is(start).await;

    // On the line of the second source, after its end.
    let after = format!(
        "(() => {{ {PLACE} const b = at('b'); const y = b.top + b.height / 2; const all = [...document.querySelectorAll('#graph-slots > button')].map((e) => e.getBoundingClientRect()).map((s) => [s.left + s.width / 2, s.top + s.height / 2]); return all.find(([x, up]) => x > b.right && Math.abs(up - y) < 2); }})()"
    );
    let (x, y): (f64, f64) = open.tab.evaluate(&after).await.unwrap();
    let click = open.tab.mouse().click(x, y, Default::default());
    click.await.unwrap();
    open.write("only some rows").await;
    open.press(&["Escape"]).await;
    open.tab
        .mouse()
        .click(x, y, Default::default())
        .await
        .unwrap();
    open.write("limit").await;
    open.press(&["Enter"]).await;
    open.flow_is("all(a few)(b limit) more(c one) last").await;
    open.has_no_faults("added").await;
    open.tab.locator("[data-act=undo]").click().await.unwrap();
    open.flow_is(start).await;

    // From one line to another, with one undo.
    open.drags(open.step("few").await, open.slot_before("last").await)
        .await;
    open.tab.mouse().up(Default::default()).await.unwrap();
    open.flow_is("all(a)(b) more(c one) few last").await;
    open.has_no_faults("moved").await;
    open.tab.locator("[data-act=undo]").click().await.unwrap();
    open.flow_is(start).await;
    open.drags(open.step("last").await, open.slot_before("one").await)
        .await;
    open.tab.mouse().up(Default::default()).await.unwrap();
    open.flow_is("all(a few)(b) more(c last one)").await;
    open.tab.locator("[data-act=undo]").click().await.unwrap();

    // The arrows follow the lines, and with Alt they move a stage along them.
    open.select("a").await;
    for (key, id) in [
        ("ArrowRight", "few"),
        ("ArrowDown", "b"),
        ("ArrowRight", "all"),
        ("ArrowRight", "more"),
        ("ArrowRight", "last"),
        ("ArrowLeft", "more"),
        ("ArrowLeft", "all"),
        ("ArrowLeft", "few"),
        ("ArrowLeft", "a"),
        ("ArrowLeft", "a"),
        ("ArrowUp", "all"),
        ("ArrowDown", "few"),
        ("End", "last"),
        ("ArrowLeft", "more"),
        ("ArrowDown", "one"),
        ("ArrowUp", "more"),
    ] {
        open.press(&[key]).await;
        let chosen = open.chosen().await;
        assert_eq!(chosen, id, "{key}");
    }
    // Folded and opened again.
    let closed = open.tab.locator("#tree [aria-expanded=false] .id");
    open.press(&["ArrowUp"]).await;
    expect(&closed).to_have_text("more").await.unwrap();
    open.has_no_faults("folded").await;
    open.press(&["ArrowDown"]).await;
    expect(&closed).to_have_count(0).await.unwrap();
    open.select("last").await;
    open.press(&["Alt+ArrowLeft"]).await;
    open.flow_is("all(a few)(b) last more(c one)").await;
    open.press(&["Alt+ArrowDown"]).await;
    open.flow_is("all(a few last)(b) more(c one)").await;
    open.press(&["Alt+ArrowUp"]).await;
    open.flow_is("all(a few)(b) last more(c one)").await;
    let folder = open.file.parent().unwrap().to_owned();
    open.end().await;
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_19_each_line_says_how_many_rows_went_through_it() {
    let mut flow = lines();
    let list = std::env::temp_dir().join(format!("rado-graph-rows-{}.csv", std::process::id()));
    std::fs::write(&list, "n\n1\n2\n3\n").unwrap();
    // By default, a file has no value, so the person gives it.
    flow["name"] = "counted".into();
    let open = Open::flow("graph-counts", Some(flow), &[]).await;
    open.is_wide().await;
    open.turns_to_graph().await;
    let shown = "[...document.querySelectorAll('#graph-counts > :not(:empty)')].map((e) => `${e.dataset.of} ${e.textContent}`).sort().join()";
    assert_eq!(open.tab.evaluate::<String>(shown).await.unwrap(), "");
    open.tab
        .locator("[data-view=values]")
        .click()
        .await
        .unwrap();
    let value = open.tab.locator("[data-panel=values] input[list]");
    value.fill(list.to_str().unwrap()).await.unwrap();
    value.press("Tab").await.unwrap();
    open.start("").await;
    let state = open.tab.locator("#run-state");
    let state = expect(&state).with_timeout(Duration::from_secs(20));
    state.to_contain_text("Ended (2 rows").await.unwrap();
    let expected = "a 3,all 5,b 3,c 3,few 2,last 2,more 5,one 1";
    let start = std::time::Instant::now();
    let mut counts: String = open.tab.evaluate(shown).await.unwrap();
    while counts != expected && start.elapsed().as_secs() < 10 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        counts = open.tab.evaluate(shown).await.unwrap();
    }
    assert_eq!(counts, expected);
    open.has_no_faults("counted").await;
    if let Some(folder) = std::env::var_os("RADO_SHOT") {
        let shot = open.tab.screenshot(Default::default()).await.unwrap();
        std::fs::write(std::path::Path::new(&folder).join("flow.png"), shot).unwrap();
    }
    // A line leads to its rows.
    open.tab.locator("[data-view=rows]").click().await.unwrap();
    let line = open.tab.locator("#graph-counts [data-of=few]");
    line.click().await.unwrap();
    assert_eq!(open.chosen().await, "few");
    open.has("#after-said", "3 rows came in, 1 was dropped, 2 went on.")
        .await;
    let _ = std::fs::remove_file(list);
    let folder = open.file.parent().unwrap().to_owned();
    open.end().await;
    let _ = std::fs::remove_dir_all(folder);
}
