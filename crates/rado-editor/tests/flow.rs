//! Flows in the editor (EDT-19, EDT-22).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::{Duration, Instant};

use common::expect;
use open::Open;
use rado_bot::stage::{StageCommon, Work};
use serde_json::{Value, json};

/// A bot that gives rows with these fields.
fn bot(fields: &[&str]) -> Value {
    let field = |name: &&str| ((*name).to_owned(), json!({ "type": "string" }));
    let output: serde_json::Map<_, _> = fields.iter().map(field).collect();
    json!({ "rado": 1, "name": "shop", "output": output, "steps": [{ "id": "row", "do": "emit" }] })
}

fn shops() -> [(&'static str, Value); 2] {
    [
        ("a.json", bot(&["name", "price"])),
        ("b.json", bot(&["title", "price"])),
    ]
}

fn source(id: &str, bot: &str) -> Value {
    json!({ "id": id, "do": "bot", "bot": bot })
}

fn flow(stages: &Value) -> Value {
    json!({ "rado": 1, "name": "both", "stages": stages })
}

/// The ids of stages, with those in them.
fn shape(stages: &Value) -> String {
    let stages = stages.as_array().unwrap().iter().map(|stage| {
        let mut text = stage["id"].as_str().unwrap().to_owned();
        for inner in stage["sources"].as_array().into_iter().flatten() {
            text += &format!("({})", shape(inner));
        }
        if stage["stages"].is_array() {
            text += &format!("({})", shape(&stage["stages"]));
        }
        text
    });
    stages.collect::<Vec<_>>().join(" ")
}

impl Open {
    async fn focus(&self, id: &str) {
        self.select(id).await;
        let script = "document.querySelector(\"#tree [tabindex='0']\").focus()";
        self.tab.evaluate::<Value>(script).await.unwrap();
    }

    /// Adds a stage after the selected one, found by what the list says of it.
    async fn add(&self, words: &str) {
        self.press(&["+"]).await;
        self.write(words).await;
        self.press(&["Enter"]).await;
    }

    async fn end(self) {
        let folder = self.file.parent().unwrap().to_owned();
        self.stop.notify_one();
        self.ended().await;
        let _ = std::fs::remove_dir_all(folder);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_19_a_flow_is_made_with_the_keyboard() {
    let open = Open::flow("made", None, &shops()).await;
    // There is no site to ask for.
    let kind = open.tab.locator("[name=kind][value=flow]");
    kind.click().await.unwrap();
    let url = open.tab.locator("[name=url]");
    expect(&url).to_be_hidden().await.unwrap();
    open.tab.locator("[name=name]").fill("both").await.unwrap();
    open.tab.locator("#create button").click().await.unwrap();
    open.has("#name", "both").await;
    open.has("#tree", "No stages").await;
    open.has("#saved", "Not saved: 1 problem").await;
    assert!(!open.file.exists());
    for hidden in [
        "#site",
        "#as-graph",
        "#open-window",
        "#pick",
        "[data-start=to]",
    ] {
        let hidden = open.tab.locator(hidden);
        expect(&hidden).to_be_hidden().await.unwrap();
    }

    // Only what makes rows can be the first.
    open.focus("No stages").await;
    open.press(&["+"]).await;
    let offered = "[...document.querySelectorAll('#type-list b')].map((e) => e.textContent)";
    let first: Vec<String> = open.tab.evaluate(offered).await.unwrap();
    let expected = [
        "Run a bot",
        "Take the rows of a file",
        "Put the rows of several bots together",
    ];
    assert_eq!(first, expected);
    open.write("several bots").await;
    open.press(&["Enter"]).await;
    open.has("#form h2", expected[2]).await;

    // The stages are at the top, since there is no site above them.
    let tops = "['steps', 'step', 'bot'].map((id) => document.getElementById(id).getBoundingClientRect().top)";
    let tops: Vec<f64> = open.tab.evaluate(tops).await.unwrap();
    assert!(tops.iter().all(|top| *top == tops[2]), "{tops:?}");
    // It cannot run without a stage.
    open.start("").await;
    let said =
        "Something is wrong with the flow, so it cannot run yet. See the problems of its stages.";
    open.has("#problem", said).await;

    // Each source has a place for its first stage.
    for (row, file) in [(2, "a.json"), (3, "b.json")] {
        let place = open.tab.locator(&format!("#tree > :nth-child({row})"));
        place.click().await.unwrap();
        open.add("run a bot").await;
        open.set(&format!("in:stages[0].sources[{}][0].bot", row - 2), file)
            .await;
    }
    open.saved().await;
    // The two do not call it the same.
    open.has(
        "#problems li:first-child button",
        "merge: this gives no \"title\", unlike another source, so its rows will have null there",
    )
    .await;

    open.focus("merge").await;
    open.press(&["+"]).await;
    let later: Vec<String> = open.tab.evaluate(offered).await.unwrap();
    assert_eq!(later.len(), Work::defs().len() - 2);
    assert!(!later.contains(&expected[1].to_owned()));
    // The name in the file finds it too.
    open.write("unique").await;
    open.press(&["Enter"]).await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.tab
        .locator("[aria-label='Add to by']")
        .click()
        .await
        .unwrap();
    open.write("prise").await;
    open.press(&["Enter"]).await;
    let problem = open.tab.locator("#form .wrong-here");
    let said = "no stage before gives the field \"prise\"; did you mean price?";
    expect(&problem).to_have_text(said).await.unwrap();
    open.set("in:stages[1].by[0]", "price").await;
    let saved = open.saved().await;
    let expected = json!([
        { "id": "merge", "do": "merge", "sources": [[source("bot", "a.json")], [source("bot-2", "b.json")]] },
        { "id": "unique", "do": "unique", "by": ["price"] },
    ]);
    assert_eq!(saved["stages"], expected);

    // A join has a source of its own.
    open.select("unique").await;
    open.tab.locator("#add-stage").click().await.unwrap();
    open.write("another source").await;
    open.press(&["Enter"]).await;
    open.tab
        .locator("[aria-label='Add to by']")
        .click()
        .await
        .unwrap();
    open.write("name").await;
    open.press(&["Enter"]).await;
    let place = open.tab.locator("#tree > :last-child");
    place.click().await.unwrap();
    open.add("run a bot").await;
    open.set("in:stages[2].stages[0].bot", "b.json").await;
    // The same field has another name there.
    open.select("join").await;
    let there = open.tab.locator("[aria-label='Name of name there']");
    there.fill("title").await.unwrap();
    open.press(&["Tab"]).await;
    open.set("in:stages[2].by.name", "name").await;
    open.unfold().await;
    open.set("in:stages[2].into", "offers").await;
    let saved = open.saved().await;
    let expected = json!({
        "id": "join", "do": "join", "by": { "name": "title" }, "into": "offers",
        "stages": [source("bot-3", "b.json")],
    });
    assert_eq!(saved["stages"][2], expected);
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_19_stages_are_moved_copied_and_undone() {
    let stages = json!([
        { "id": "all", "do": "merge", "sources": [[source("a", "a.json")], [source("b", "a.json")]] },
        { "id": "once", "do": "unique", "by": ["name"] },
        { "id": "few", "do": "limit", "max": 3 },
    ]);
    let open = Open::flow("moved", Some(flow(&stages)), &shops()).await;
    let is = async |expected: &str| {
        assert_eq!(shape(&open.saved().await["stages"]), expected);
    };
    is("all(a)(b) once few").await;
    open.focus("few").await;
    open.press(&["Alt+ArrowUp"]).await;
    is("all(a)(b) few once").await;
    // Into the first source, and out again.
    open.press(&["Alt+ArrowRight"]).await;
    is("all(a few)(b) once").await;
    open.press(&["Control+d"]).await;
    is("all(a few few-2)(b) once").await;
    open.press(&["Alt+ArrowLeft"]).await;
    is("all(a few)(b) few-2 once").await;
    open.focus("once").await;
    open.press(&["Control+x"]).await;
    is("all(a few)(b) few-2").await;
    open.focus("b").await;
    open.press(&["Control+v"]).await;
    is("all(a few)(b once) few-2").await;
    for expected in [
        "all(a few)(b) few-2",
        "all(a few)(b) few-2 once",
        "all(a few few-2)(b) once",
    ] {
        open.press(&["Control+z"]).await;
        is(expected).await;
    }
    open.press(&["Control+Shift+z"]).await;
    is("all(a few)(b) few-2 once").await;

    // With the mouse: dragged into the second source, and deleted in the menu.
    let middle = async |id: &str| -> (f64, f64) {
        let script = format!(
            "(() => {{ const e = [...document.querySelectorAll('#tree > *')].find((e) => e.querySelector('.id').textContent === '{id}'); const b = e.getBoundingClientRect(); return [b.left + 120, b.bottom - 3]; }})()"
        );
        open.tab.evaluate(&script).await.unwrap()
    };
    let (from, to) = (middle("once").await, middle("b").await);
    let mouse = open.tab.mouse();
    mouse.move_to(from.0, from.1, 1).await.unwrap();
    mouse.down(Default::default()).await.unwrap();
    mouse.move_to(from.0, from.1 - 10.0, 1).await.unwrap();
    mouse.move_to(to.0, to.1, 1).await.unwrap();
    mouse.up(Default::default()).await.unwrap();
    is("all(a few)(b once) few-2").await;
    open.select("few-2").await;
    let menu = open.tab.locator("#step-menu [data-act=break]");
    open.act("remove").await;
    expect(&menu).to_be_hidden().await.unwrap();
    is("all(a few)(b once)").await;

    // Without its first stage, a source makes no rows, and the file stays.
    let before = std::fs::read_to_string(&open.file).unwrap();
    open.focus("a").await;
    open.press(&["Delete"]).await;
    open.has("#saved", "Not saved: 1 problem").await;
    let said = "few: the first stage must make rows; expected bot, read or merge";
    open.has("#problems li:first-child button", said).await;
    assert_eq!(std::fs::read_to_string(&open.file).unwrap(), before);
    open.press(&["Control+z"]).await;
    is("all(a few)(b once)").await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_19_changes_made_elsewhere_show_within_a_second() {
    let stages = json!([source("a", "a.json"), { "id": "once", "do": "unique", "by": ["name"] }]);
    let open = Open::flow("elsewhere", Some(flow(&stages)), &shops()).await;
    open.saved().await;
    let folder = open.file.parent().unwrap().to_owned();
    let written = std::fs::read_to_string(&open.file).unwrap();
    let soon = async |selector: &str, text: &str, started: Instant| {
        open.has(selector, text).await;
        let took = started.elapsed();
        assert!(took < Duration::from_secs(1), "{text}: {took:?}");
    };
    // A bot of the flow no longer gives what a stage needs, and then does again.
    let started = Instant::now();
    std::fs::write(folder.join("a.json"), bot(&["title"]).to_string()).unwrap();
    let said = "once: no stage before gives the field \"name\"; there are title";
    soon("#problems li:first-child button", said, started).await;
    open.has("#saved", "1 problem").await;
    let started = Instant::now();
    std::fs::write(folder.join("a.json"), bot(&["name"]).to_string()).unwrap();
    soon("#saved", "Saved", started).await;
    assert_eq!(std::fs::read_to_string(&open.file).unwrap(), written);

    // The flow itself.
    let started = Instant::now();
    let changed = written.replace("once", "first");
    std::fs::write(&open.file, &changed).unwrap();
    soon("#tree > :last-child .id", "first", started).await;

    // One that is not saved yet waits for its bot.
    open.select("a").await;
    open.tab.locator("#as-json").click().await.unwrap();
    let new = json!({ "id": "a", "do": "bot", "bot": "new.json" });
    open.set("json", &new.to_string()).await;
    let apply = open.tab.locator("#form [data-path] > button");
    apply.click().await.unwrap();
    open.has("#saved", "Not saved: 1 problem").await;
    std::fs::write(folder.join("new.json"), bot(&["name"]).to_string()).unwrap();
    assert_eq!(open.saved().await["stages"][0]["bot"], "new.json");
    open.end().await;
}

/// Applies every control of a form as it is.
const APPLY_ALL: &str = "(() => { const all = [...document.querySelectorAll('#form :is(input, select, textarea)')].filter((e) => !e.closest('.known') && e.className !== 'known'); for (const e of all) if (e.isConnected) e.dispatchEvent(new Event('change')); return all.length; })()";

#[tokio::test(flavor = "multi_thread")]
async fn edt_19_forms_leave_a_flow_as_it_is() {
    let row = |name: &str| format!("${{row.{name}}}");
    let unusual = json!({
        "rado": 1, "name": "unusual",
        "inputs": { "list": { "type": "file" }, "most": { "type": "integer", "default": 3 } },
        "output": { "name": { "type": "string" }, "many": { "type": "integer" } },
        "stages": [
            { "id": "read", "do": "read", "file": "${input.list}", "fields": { "name": { "type": "string" }, "tags": { "type": "list", "items": { "type": "string" } }, "n": { "type": "number" } } },
            { "id": "set", "do": "set", "note": "a", "fields": {
                "plain": row("name"), "number": 3, "clean": { "value": row("name"), "clean": ["trim", { "prefix": "a" }] },
                "code": { "js": "row.n * 2", "type": "number" }, "list": { "value": [1, row("n")], "type": "list", "items": { "type": "number" } } } },
            { "id": "filter", "do": "filter", "when": { "any": [{ "at_most": [row("n"), 5] }, { "not": { "at_least": [row("n"), "${input.most}"] } }, { "matches": [row("name"), "^a"] }, { "js": "row.n > 1" }] } },
            { "id": "split", "do": "split", "field": "tags", "to": "tag" },
            { "id": "detail", "do": "bot", "bot": "b.json", "fields": { "called": "title" }, "parallel": 2, "onError": "skip", "retry": 1 },
            { "id": "join", "do": "join", "by": { "name": "title" }, "fields": ["price"], "only": "matched", "stages": [source("b", "b.json")] },
            { "id": "store", "do": "store", "by": ["name", "tag"], "only": ["new", "changed"], "to": "change", "ignore": ["n"] },
            { "id": "sort", "do": "sort", "by": ["name", { "n": "desc" }] },
            { "id": "group", "do": "group", "by": ["name"], "fields": { "many": "count", "sum": { "sum": "n" } } },
            { "id": "limit", "do": "limit", "max": "${input.most}" },
        ],
    });
    let open = Open::flow("as-it-is", Some(unusual), &shops()).await;
    let before = std::fs::read_to_string(&open.file).unwrap();
    let items = open.tab.locator("#tree > *");
    expect(&items).to_have_count(11).await.unwrap();
    let mut parts = vec![
        "Inputs".to_owned(),
        "Output".to_owned(),
        "Settings".to_owned(),
    ];
    let ids = "[...document.querySelectorAll('#tree .id')].map((e) => e.textContent)";
    parts.extend(open.tab.evaluate::<Vec<String>>(ids).await.unwrap());
    for part in parts {
        open.select(&part).await;
        open.unfold().await;
        let applied: usize = open.tab.evaluate(APPLY_ALL).await.unwrap();
        assert!(applied > 0, "{part}");
        open.saved().await;
        let after = std::fs::read_to_string(&open.file).unwrap();
        assert_eq!(after, before, "{part}");
    }

    // What a row is sorted by, and which way.
    open.select("sort").await;
    open.set("in:stages[7].by[0] way", "desc").await;
    let saved = open.saved().await;
    assert_eq!(
        saved["stages"][7]["by"],
        json!([{ "name": "desc" }, { "n": "desc" }])
    );
    // A script instead of a value.
    open.select("set").await;
    open.set("in:stages[1].fields.plain.js", "row.name + '!'")
        .await;
    open.set("in:stages[1].fields.plain.type", "string").await;
    open.set("in:stages[1].fields.plain.value", "").await;
    open.tab
        .locator("[data-path='stages[1].fields.plain'] [aria-label='Remove value']")
        .click()
        .await
        .unwrap();
    let saved = open.saved().await;
    let expected = json!({ "js": "row.name + '!'", "type": "string" });
    assert_eq!(saved["stages"][1]["fields"]["plain"], expected);
    // References follow the name of an input.
    open.select("Inputs").await;
    open.set("name:inputs.most", "count").await;
    let saved = open.saved().await;
    assert_eq!(saved["stages"][9]["max"], "${input.count}");
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_19_every_key_of_every_stage_has_a_control() {
    let open = Open::flow(
        "keys",
        Some(flow(&json!([source("a", "a.json")]))),
        &shops(),
    )
    .await;
    open.saved().await;
    let is_stages = |name: &str| name == "sources" || name == "stages";
    for def in Work::defs() {
        // Those that make rows are offered at the start only, so any is put in as JSON.
        let script = format!(
            "(async () => {{ const model = await import('/model.js'); const bot = {{ stages: [] }}; return JSON.stringify(model.newStep(bot, '{}')); }})()",
            def.name
        );
        let blank: String = open.tab.evaluate(&script).await.unwrap();
        open.tab
            .locator("#tree > :first-child")
            .click()
            .await
            .unwrap();
        let json = open.tab.locator("#as-json");
        json.click().await.unwrap();
        open.set("json", &blank).await;
        open.tab
            .locator("#form [data-path] > button")
            .click()
            .await
            .unwrap();
        json.click().await.unwrap();
        let help = open.tab.locator("#form").text_content().await.unwrap();
        let help = help.unwrap();
        assert!(help.contains(&def.help), "{}", def.name);
        for key in def.keys.iter().chain(&StageCommon::def().keys) {
            if is_stages(&key.name) {
                continue;
            }
            let control = format!(
                "#form .field[data-path$='.{}'] :is(input, select, textarea, button)",
                key.name
            );
            let count = open.tab.locator(&control).count().await.unwrap();
            assert!(count > 0, "{} {}", def.name, key.name);
            assert!(help.contains(&key.help), "{} {}", def.name, key.name);
        }
    }
    open.end().await;
}

/// A flow over the rows of a file, with a bot for each that takes a moment.
fn slow() -> (Value, [(&'static str, Value); 1]) {
    let bot = json!({
        "rado": 1, "name": "each",
        "inputs": { "name": { "type": "string" } },
        "output": { "upper": { "type": "string" } },
        "steps": [
            { "id": "moment", "do": "wait", "ms": 300 },
            { "id": "row", "do": "set", "fields": { "upper": "${input.name}!" } },
            { "id": "give", "do": "emit" },
        ],
    });
    let flow = json!({
        "rado": 1, "name": "names",
        "inputs": { "list": { "type": "file" } },
        "output": { "upper": { "type": "string" }, "is": { "type": "string" } },
        "stages": [
            { "id": "names", "do": "read", "file": "${input.list}", "fields": { "name": { "type": "string" } } },
            { "id": "each", "do": "bot", "bot": "each.json", "with": { "name": "${row.name}" } },
            { "id": "known", "do": "store", "by": ["name"], "to": "is" },
        ],
    });
    (flow, [("each.json", bot)])
}

impl Open {
    /// What a stage had, as its row says it.
    async fn did(&self, id: &str, expected: &str) {
        let at = json!(["names", "each", "known"]);
        let at = at.as_array().unwrap().iter().position(|one| one == id);
        let badge = format!("#tree > :nth-child({}) > .did", at.unwrap() + 1);
        self.has(&badge, expected).await;
    }

    async fn run_is(&self, text: &str) {
        let state = self.tab.locator("#run-state");
        let state = expect(&state).with_timeout(Duration::from_secs(20));
        state.to_contain_text(text).await.unwrap();
    }

    async fn clicks(&self, selector: &str) {
        self.tab.locator(selector).click().await.unwrap();
    }

    /// The last cells of all rows.
    async fn last_cells(&self) -> String {
        let script = "[...document.querySelectorAll('#rows tbody tr')].map((row) => row.lastElementChild.textContent).join(' ')";
        self.tab.evaluate(script).await.unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_22_a_flow_is_tried_and_run() {
    let (flow, bots) = slow();
    let open = Open::flow("runs", Some(flow), &bots).await;
    let folder = open.file.parent().unwrap().to_owned();
    let names = ["a", "b", "c", "d", "e", "f", "g"].join("\n");
    let list = folder.join("list.csv");
    std::fs::write(&list, format!("name\n{names}\n")).unwrap();
    let store = folder.join("flow.store.jsonl");

    // Without the file, it says where to choose one, and offers what is in the folder.
    open.start("").await;
    let said = "Did not start: names: it needs a file; choose one for list under Values";
    open.has("#run-state", said).await;
    let offered = open.tab.locator("#input-files option");
    expect(&offered).to_have_count(1).await.unwrap();
    let script = "document.querySelector('#input-files option').value";
    let offered: String = open.tab.evaluate(script).await.unwrap();
    assert_eq!(offered, list.to_string_lossy());
    open.set("value:list", &offered).await;
    let forget = open.tab.locator("[aria-label='Forget the value of list']");
    expect(&forget).to_be_visible().await.unwrap();

    open.clicks("[data-view=rows]").await;
    open.has("#store-file", "Store: flow.store.jsonl ▾").await;
    open.start("try").await;
    open.run_is("Tried with 5 rows of each source. Ended (5 rows")
        .await;
    open.did("names", "✓ 5").await;
    open.did("each", "✓ 5 → 5").await;
    assert_eq!(open.last_cells().await, "new new new new new");
    assert_eq!(rado_run::store_rows(&store), Ok(Some(0)));

    // The counts change while all of it runs, which can be stopped.
    let watch = "(() => { const badge = document.querySelector('#tree > :nth-child(2) > .did'); globalThis.seen = []; new MutationObserver(() => seen.push(badge.textContent)).observe(badge, { childList: true, characterData: true, subtree: true }); })()";
    open.tab.evaluate::<Value>(watch).await.unwrap();
    open.start("").await;
    open.run_is("Ended (7 rows").await;
    open.did("names", "✓ 7").await;
    open.did("each", "✓ 7 → 7").await;
    open.did("known", "✓ 7 → 7").await;
    let seen: Vec<String> = open.tab.evaluate("seen").await.unwrap();
    let working = seen.iter().filter(|text| text.starts_with('▶'));
    assert!(working.count() >= 3, "{seen:?}");
    open.has("#store-said", "It has 7 rows.").await;

    // They are still there after one of its bots was open.
    open.select("each").await;
    open.act("open").await;
    open.has("#name", "each").await;
    let rows = open.tab.locator("#from option");
    expect(&rows).to_have_count(7).await.unwrap();
    open.clicks("#back").await;
    open.has("#name", "names").await;
    open.did("each", "✓ 7 → 7").await;
    open.run_is("Ended (7 rows").await;

    // A trial of fewer rows knows them.
    let before = std::fs::read_to_string(&store).unwrap();
    let count = open.tab.locator("#try-rows");
    count.fill("2").await.unwrap();
    open.start("try").await;
    open.run_is("Tried with 2 rows").await;
    assert_eq!(open.last_cells().await, "same same");
    assert_eq!(std::fs::read_to_string(&store).unwrap(), before);

    // The store is only emptied after a question.
    open.clicks("#store-file").await;
    open.clicks("#store-empty").await;
    let said = "Forget all 7 rows? Everything is new for the next run then.";
    open.has("#store-sure span", said).await;
    open.clicks("#store-keep").await;
    assert_eq!(std::fs::read_to_string(&store).unwrap(), before);
    open.clicks("#store-empty").await;
    open.clicks("#store-forget").await;
    open.has("#store-said", "It has 0 rows.").await;
    // Something else is not taken for one.
    let path = open.tab.locator("#store-path");
    path.fill(&offered).await.unwrap();
    open.press(&["Enter"]).await;
    let said = open.tab.locator("#store-said");
    let said = expect(&said);
    said.to_contain_text("is no store of rado").await.unwrap();
    open.press(&["Escape"]).await;

    open.start("").await;
    let first = open.tab.locator("#rows tbody tr");
    let first = expect(&first).with_timeout(Duration::from_secs(20));
    first.to_have_count(1).await.unwrap();
    open.clicks("[data-command=stop]").await;
    open.run_is("Ended early: stopped").await;
    // What came to the end until then is known.
    let kept = std::fs::read_to_string(&store).unwrap().lines().count() - 1;
    assert!((1..7).contains(&kept), "{kept}");
    let start = open.tab.locator("[data-start='']");
    expect(&start).to_be_visible().await.unwrap();
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_22_a_failed_stage_says_so() {
    let (mut flow, mut bots) = slow();
    let kept = std::mem::take(&mut bots[0].1["steps"][0]);
    bots[0].1["steps"][0] = json!({ "id": "gone", "do": "goto", "url": "http://127.0.0.1:9/" });
    let open = Open::flow("fails", Some(flow.clone()), &bots).await;
    let list = open.file.with_file_name("list.csv");
    std::fs::write(&list, "name\na\n").unwrap();
    open.set("value:list", &list.to_string_lossy()).await;
    open.start("").await;
    open.run_is("Failed at each in row 0: each.json: gone: ")
        .await;
    open.did("each", "✗ 1 → 0").await;

    // Without an output, it says why there is nothing to see.
    open.select("Output").await;
    let field = open.tab.locator("[id='name:output.upper']");
    expect(&field).to_have_count(1).await.unwrap();
    bots[0].1["steps"][0] = kept;
    std::fs::write(open.file.with_file_name("each.json"), bots[0].1.to_string()).unwrap();
    flow["output"] = json!({});
    std::fs::write(&open.file, flow.to_string()).unwrap();
    expect(&field).to_have_count(0).await.unwrap();
    open.start("").await;
    open.has(
        "#origin",
        "The rows are empty, since the flow has no fields under Output.",
    )
    .await;
    open.end().await;
}
