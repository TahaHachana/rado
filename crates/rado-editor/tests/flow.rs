//! Flows in the editor (EDT-19, EDT-21 to EDT-23).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::{Duration, Instant};

use common::{expect, serve};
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
    for hidden in ["#site", "#open-window", "#pick", "[data-start=to]"] {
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
        "merge: \"a.json\" gives no \"title\", unlike another source, so its rows will have null there",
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
    open.choose("[aria-label='Add to by']", "price").await;
    let saved = open.saved().await;
    let expected = json!([
        { "id": "merge", "do": "merge", "sources": [[source("bot", "a.json")], [source("bot-2", "b.json")]] },
        { "id": "unique", "do": "unique", "by": ["price"] },
    ]);
    assert_eq!(saved["stages"], expected);

    // A join has a source of its own.
    open.select("unique").await;
    open.tab.locator("#add-step").click().await.unwrap();
    open.write("another source").await;
    open.press(&["Enter"]).await;
    let place = open.tab.locator("#tree > :last-child");
    place.click().await.unwrap();
    open.add("run a bot").await;
    open.set("in:stages[2].stages[0].bot", "b.json").await;
    // The same field has another name there.
    open.select("join").await;
    open.choose("[aria-label='Add to by']", "name").await;
    open.choose("[aria-label='Name of name there']", "title")
        .await;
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
            // That of the id is in its title.
            let is_said = key.name == "id" || help.contains(&key.help);
            assert!(is_said, "{} {}", def.name, key.name);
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
    // Its rows are saved like those of a bot, all of them and in the format of `--out`.
    let runs = std::fs::read_dir(open.folder.join(".rado/runs")).unwrap();
    let kept = runs.map(|run| run.unwrap().path());
    let kept = kept.filter(|run| run.join("flow.json").exists()).max();
    let kept = std::fs::read_to_string(kept.unwrap().join("rows.jsonl")).unwrap();
    assert_eq!(open.saves("jsonl").await, ("flow-rows.jsonl".into(), kept));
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
    let start = open.tab.locator("#starts [data-start='']");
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
    open.run_is("Failed at each in row 1: each.json: gone: ")
        .await;
    open.did("each", "✗ 1 → 0").await;
    // The error is there without looking for its stage (EDT-24).
    assert_eq!(open.chosen().await, "each");
    let error = open.tab.locator("#failed li");
    let said = "Row 1: each.json: gone: ";
    expect(&error).to_contain_text(said).await.unwrap();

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

fn example(path: &str) -> String {
    let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/");
    std::fs::read_to_string(format!("{examples}{path}")).unwrap()
}

impl Open {
    /// Adds a stage after the selected one, with this id.
    async fn add_as(&self, words: &str, id: &str) {
        self.focus_list().await;
        self.add(words).await;
        let old = self.chosen().await;
        let input = self.tab.locator("#form .title input");
        input.fill(id).await.unwrap();
        self.press(&["Enter"]).await;
        assert_ne!(old, id);
    }

    async fn focus_list(&self) {
        let script = "document.querySelector(\"#tree [tabindex='0']\").focus()";
        self.tab.evaluate::<Value>(script).await.unwrap();
    }

    /// Sets the field `key` to a field of the row, in small letters and without spaces around it.
    async fn add_key(&self, from: &str) {
        self.answered().await;
        self.clicks("[aria-label='Add to fields']").await;
        self.write_over("key").await;
        self.choose("[aria-label='Kind of value']", from).await;
        self.answered().await;
        for (n, word) in ["trim", "lower"].iter().enumerate() {
            let clean = self.tab.locator("[aria-label='Add clean']");
            match clean.is_visible().await.unwrap() {
                true => {
                    clean.click().await.unwrap();
                    self.clicks("[aria-label='Add to clean']").await;
                }
                false => self.clicks("[aria-label='Add to clean']").await,
            }
            let list = format!("[aria-label='clean {}']", n + 1);
            self.choose(&list, word).await;
        }
    }

    /// Waits for what comes back of a change. The form moves when new fields come, and nobody clicks as
    /// quickly after it as a test.
    async fn answered(&self) {
        let answered = self.tab.locator("#saved:not([aria-busy])");
        let answered = expect(&answered).with_timeout(std::time::Duration::from_secs(20));
        answered.to_have_count(1).await.unwrap();
    }

    async fn write_over(&self, text: &str) {
        self.press(&["Control+a"]).await;
        self.write(text).await;
        self.press(&["Tab"]).await;
    }

    /// Waits for these options, as what comes to a stage is known once the flow was checked.
    async fn offers(&self, options: &str, expected: &[&str]) {
        let start = std::time::Instant::now();
        let mut offered = self.texts(options).await;
        while offered != expected && start.elapsed().as_secs() < 10 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            offered = self.texts(options).await;
        }
        assert_eq!(offered, expected);
    }

    async fn texts(&self, options: &str) -> Vec<String> {
        let script = format!(
            "[...document.querySelectorAll({})].map((e) => e.textContent)",
            Value::from(options)
        );
        self.tab.evaluate(&script).await.unwrap()
    }
}

/// The shops of the example, with its bots.
async fn price_watch() -> (String, [(&'static str, Value); 4]) {
    let pages = [
        "products.html",
        "market.html",
        "product-1.html",
        "product-2.html",
        "product-3.html",
        "market-1.html",
        "market-2.html",
        "market-3.html",
    ];
    let pages = pages.map(|page| (format!("/{page}"), example(&format!("pages/{page}"))));
    let pages: Vec<_> = pages
        .iter()
        .map(|(at, page)| (&**at, 200, &**page))
        .collect();
    let site = serve(&pages).await;
    let bots = ["products.json", "product.json", "offers.json", "offer.json"];
    let bots = bots.map(|bot| {
        let source = example(&format!("shops/{bot}"));
        (bot, serde_json::from_str::<Value>(&source).unwrap())
    });
    (site, bots)
}

/// The example is built with nothing typed but new names, addresses and numbers.
#[tokio::test(flavor = "multi_thread")]
async fn edt_21_the_price_watch_is_made_by_choosing() {
    let (site, bots) = price_watch().await;
    let open = Open::flow("chosen", None, &bots).await;
    open.clicks("[name=kind][value=flow]").await;
    let name = open.tab.locator("#create [name=name]");
    name.fill("price-watch").await.unwrap();
    open.clicks("#create button").await;
    open.has("#name", "price-watch").await;
    open.select("Inputs").await;
    open.clicks("[aria-label='Add to inputs']").await;
    open.write_over("site").await;
    open.clicks("[aria-label='Add default']").await;
    open.set("in:inputs.site.default", &site).await;

    // What has the same name and type is given by itself.
    let bot = "#form [aria-label=bot] select, #form select[aria-label=bot]";
    open.clicks("#add-step").await;
    open.write("run a bot").await;
    open.press(&["Enter"]).await;
    open.set("in:stages[0].id", "products").await;
    open.choose(bot, "products.json").await;
    let given = open.tab.locator("[id='in:stages[0].with.site']");
    expect(&given).to_have_value("${input.site}").await.unwrap();
    // The output follows the last stage.
    let saved = open.saved().await;
    let fields = json!({ "name": { "type": "string" }, "url": { "type": "url" } });
    assert_eq!(saved["output"], fields);

    open.add_as("run a bot", "product").await;
    open.choose(bot, "product.json").await;
    let given = open.tab.locator("[id='in:stages[1].with.url']");
    expect(&given).to_have_value("${row.url}").await.unwrap();
    open.set("in:stages[1].parallel", "3").await;
    open.saved().await;
    // Undoing the bot undoes what the output got from it.
    open.focus_list().await;
    open.press(&["Control+z", "Control+z"]).await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.press(&["Control+Shift+z", "Control+Shift+z"]).await;
    let saved = open.saved().await;
    assert_eq!(saved["output"]["price"], json!({ "type": "number" }));

    // After a run, a value of each field is beside it.
    open.start("").await;
    open.run_is("Ended (3 rows").await;
    open.add_as("change fields", "key").await;
    open.add_key("${row.name}").await;
    let offered = "[data-path='stages[2].fields.key.value'] .source optgroup[label=Fields] option";
    let url = format!("url (url): {site}/product-1.html");
    let expected = ["name (string): Lamp", &*url, "price (number): 49"];
    open.offers(offered, &expected).await;

    open.add_as("another source", "market").await;
    let place = open.tab.locator("#tree > :last-child");
    place.click().await.unwrap();
    open.add_as("run a bot", "offers").await;
    open.choose(bot, "offers.json").await;
    open.add_as("run a bot", "offer").await;
    open.choose(bot, "offer.json").await;
    open.set("in:stages[3].stages[1].parallel", "3").await;
    open.add_as("change fields", "offer-key").await;
    open.add_key("${row.title}").await;
    open.select("market").await;
    open.choose("[aria-label='Add to by']", "key").await;
    let there = open.tab.locator("[aria-label='Name of key there']");
    expect(&there).to_have_value("key").await.unwrap();
    // The price is there twice, so one gets another name.
    open.choose("[aria-label='Add to fields']", "price").await;
    open.set("in:stages[3].fields[0]", "marketPrice").await;

    open.add_as("say what is new", "changes").await;
    open.choose("[aria-label='Add to by']", "key").await;
    // Only what is new goes on from the start. A word that is there is not added again.
    let second = open.tab.locator("[aria-label='only 2']");
    expect(&second).to_have_value("changed").await.unwrap();
    open.answered().await;
    open.clicks("[aria-label='Remove only 2']").await;
    open.clicks("[aria-label='Add to only']").await;
    expect(&second).to_have_value("changed").await.unwrap();
    open.set("in:stages[4].to", "change").await;
    let saved = open.saved().await;
    let expected: Value = serde_json::from_str(&example("shops/price-watch.json")).unwrap();
    assert_eq!(saved["stages"], expected["stages"]);
    let names = |flow: &Value| {
        let output = flow["output"].as_object().unwrap();
        output.keys().cloned().collect::<Vec<_>>().join(" ")
    };
    assert_eq!(names(&saved), "name url price key marketPrice change");

    // Once a field is taken out, it is the person's.
    open.select("Output").await;
    open.clicks("[aria-label='Remove key']").await;
    open.focus_list().await;
    open.select("changes").await;
    open.set("in:stages[4].to", "is").await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.set("in:stages[4].to", "change").await;
    let saved = open.saved().await;
    assert_eq!(names(&saved), "name url price marketPrice change");
    open.start("").await;
    open.run_is("Ended (3 rows").await;
    open.start("").await;
    open.run_is("Ended (0 rows").await;
    let said = "All 3 rows that came to changes ended there: nothing is new since the last run.";
    open.has("#origin", said).await;
    open.select("Output").await;
    open.clicks("#follows button").await;
    let saved = open.saved().await;
    assert_eq!(names(&saved), "name url price key marketPrice change");
    open.end().await;
}

/// The answer to the first change has new fields. The form gets them, also if there was a second
/// change before that answer.
#[tokio::test(flavor = "multi_thread")]
async fn edt_21_new_fields_come_also_between_two_changes() {
    let bot = |field: &str| {
        let output = json!({ field: { "type": "string" } });
        json!({ "rado": 1, "name": "shop", "output": output, "steps": [{ "id": "row", "do": "emit" }] })
    };
    let join =
        json!({ "id": "join", "do": "join", "by": ["name"], "stages": [source("b", "b.json")] });
    let stages = json!([source("a", "a.json"), join]);
    let bots = [
        ("a.json", bot("name")),
        ("b.json", bot("name")),
        ("c.json", bot("title")),
    ];
    let open = Open::flow("between", Some(flow(&stages)), &bots).await;
    open.select("b").await;
    open.saved().await;
    // Both at once, so no answer comes in between.
    let changes = "(() => {
        const change = (e, value) => { e.value = value; e.dispatchEvent(new Event('change', { bubbles: true })); };
        change(document.getElementById('in:stages[1].stages[0].bot'), 'c.json');
        [...document.querySelectorAll('#tree .id')].find((e) => e.textContent === 'join').click();
        change(document.getElementById('in:stages[1].note'), 'Titles');
    })()";
    open.tab.evaluate::<Value>(changes).await.unwrap();
    open.choose("[aria-label='Name of name there']", "title")
        .await;
    let saved = open.saved().await;
    assert_eq!(saved["stages"][1]["by"], json!({ "name": "title" }));
    assert_eq!(saved["stages"][1]["note"], "Titles");
    open.end().await;
}

/// A name that is being typed is applied with Enter, also if the form was shown anew meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn edt_19_a_name_is_applied_after_a_change_elsewhere() {
    let set = json!({ "id": "set", "do": "set", "fields": { "key": "${row.name}" } });
    let first = flow(&json!([source("a", "a.json"), set]));
    let open = Open::flow("typed", Some(first.clone()), &shops()).await;
    open.select("set").await;
    let name = "name:stages[1].fields.key";
    let field = open.tab.locator(&format!("[id='{name}']"));
    field.click().await.unwrap();
    open.press(&["Control+a"]).await;
    open.write("code").await;
    let mut other = first;
    other["stages"][0]["note"] = "The first".into();
    std::fs::write(&open.file, other.to_string()).unwrap();
    open.select("a").await;
    let note = open.tab.locator("[id='in:stages[0].note']");
    expect(&note).to_have_value("The first").await.unwrap();
    let saved = open.saved().await;
    assert!(
        saved["stages"][1]["fields"]["code"].is_string(),
        "{saved:#}"
    );

    // Without leaving it.
    open.select("set").await;
    let field = open.tab.locator("[id='name:stages[1].fields.code']");
    field.click().await.unwrap();
    open.press(&["Control+a"]).await;
    open.write("key").await;
    let mut other = saved;
    other["stages"][0]["note"] = "Again".into();
    std::fs::write(&open.file, other.to_string()).unwrap();
    let written = "document.querySelector('#form').dataset.old = ''; new Promise((go) => new MutationObserver(() => go(true)).observe(document.querySelector('#form'), { childList: true }))";
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        open.tab.evaluate::<bool>(written),
    )
    .await;
    open.press(&["Enter"]).await;
    let field = open.tab.locator("[id='name:stages[1].fields.key']");
    expect(&field).to_have_count(1).await.unwrap();
    let saved = open.saved().await;
    assert_eq!(saved["stages"][0]["note"], "Again");
    assert!(saved["stages"][1]["fields"]["key"].is_string(), "{saved:#}");
    open.end().await;
}

/// Tab leads from the name of a field to the list of its values. That is not open then, so it can get
/// what becomes known a moment later.
#[tokio::test(flavor = "multi_thread")]
async fn edt_21_a_list_with_the_focus_gets_new_fields() {
    let bot = |field: &str| {
        let output = json!({ field: { "type": "string" } });
        json!({ "rado": 1, "name": "shop", "output": output, "steps": [{ "id": "row", "do": "emit" }] })
    };
    let join =
        json!({ "id": "join", "do": "join", "by": ["name"], "stages": [source("b", "b.json")] });
    let stages = json!([source("a", "a.json"), join]);
    let bots = [
        ("a.json", bot("name")),
        ("b.json", bot("name")),
        ("c.json", bot("title")),
    ];
    let open = Open::flow("focus", Some(flow(&stages)), &bots).await;
    open.select("b").await;
    open.saved().await;
    let there = "[aria-label='Name of name there']";
    let changes = format!(
        "(() => {{
        const bot = document.getElementById('in:stages[1].stages[0].bot');
        bot.value = 'c.json';
        bot.dispatchEvent(new Event('change', {{ bubbles: true }}));
        [...document.querySelectorAll('#tree .id')].find((e) => e.textContent === 'join').click();
        document.querySelector(\"{there}\").focus();
    }})()"
    );
    open.tab.evaluate::<Value>(&changes).await.unwrap();
    let option = open.tab.locator(&format!("{there} option[value=title]"));
    expect(&option).to_have_count(1).await.unwrap();
    let focus = "document.activeElement.getAttribute('aria-label')";
    let focus: String = open.tab.evaluate(focus).await.unwrap();
    assert_eq!(focus, "Name of name there");

    // An open one stays as it is.
    let list = open.tab.locator(there);
    let mark = format!("document.querySelector(\"{there}\").dataset.same = ''");
    open.tab.evaluate::<Value>(&mark).await.unwrap();
    list.click().await.unwrap();
    let file = open.file.with_file_name("c.json");
    std::fs::write(file, bot("label").to_string()).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let is_same = format!("document.querySelector(\"{there}\").dataset.same === ''");
    assert!(open.tab.evaluate::<bool>(&is_same).await.unwrap());
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_21_only_fields_that_fit_are_offered() {
    let bot = json!({
        "rado": 1, "name": "shop",
        "output": {
            "name": { "type": "string" }, "price": { "type": "number" },
            "tags": { "type": "list", "items": { "type": "string" } },
        },
        "steps": [{ "id": "row", "do": "emit" }],
    });
    let mut first = flow(&json!([source("a", "a.json")]));
    first["inputs"] = json!({ "most": { "type": "number", "default": 9 }, "key": { "type": "string", "secret": true } });
    let open = Open::flow("fitting", Some(first), &[("a.json", bot)]).await;

    // A condition is put together from choices, with a script as the last of them.
    open.add_as("condition", "cheap").await;
    let kinds = open.texts("[data-path='stages[1].when'] > .tagged > select option");
    assert_eq!(kinds.await.last().unwrap(), "A script says so");
    open.choose("[id='in:stages[1].when']", "at_most").await;
    open.choose("[aria-label='Kind of at_most 1']", "${row.price}")
        .await;
    // One that is secret can only go to a bot.
    let expected = [
        "name (string)",
        "price (number)",
        "tags (list)",
        "most (number)",
        "when it started",
        "its id",
    ];
    open.offers(
        "[data-path$='at_most[1]'] .source optgroup option",
        &expected,
    )
    .await;
    open.choose("[aria-label='Kind of at_most 2']", "${input.most}")
        .await;

    // Its id is only a text.
    let sources = open.tab.locator("[data-path='stages[1].id'] select");
    expect(&sources).to_have_count(0).await.unwrap();

    // A field in a text.
    open.add_as("change fields", "said").await;
    open.choose("[aria-label='Change a field']", "name").await;
    let kind = "[id='in:stages[2].fields.name.value']";
    expect(&open.tab.locator(kind))
        .to_have_value("${row.name}")
        .await
        .unwrap();
    open.choose(kind, "text").await;
    open.write("for ").await;
    open.choose("[aria-label='Put a field into value']", "${row.price}")
        .await;

    open.add_as("in order", "order").await;
    let expected = ["Add a field", "name (string)", "price (number)"];
    open.offers("[aria-label='Add to by'] option", &expected)
        .await;
    open.choose("[aria-label='Add to by']", "price").await;
    open.set("in:stages[3].by[0] way", "desc").await;

    open.add_as("one row of all", "sums").await;
    open.choose("[aria-label='Add to by']", "name").await;
    open.clicks("[aria-label='Add to fields']").await;
    open.write_over("total").await;
    open.choose("[id='in:stages[4].fields.total']", "sum").await;
    let sum = "[id='in:stages[4].fields.total.sum']";
    let expected = ["Choose a field", "price (number)"];
    open.offers(&format!("{sum} option"), &expected).await;
    open.choose(sum, "price").await;

    let saved = open.saved().await;
    let expected = json!([
        source("a", "a.json"),
        { "id": "cheap", "do": "filter", "when": { "at_most": ["${row.price}", "${input.most}"] } },
        { "id": "said", "do": "set", "fields": { "name": "for ${row.price}" } },
        { "id": "order", "do": "sort", "by": [{ "price": "desc" }] },
        { "id": "sums", "do": "group", "by": ["name"], "fields": { "total": { "sum": "price" } } },
    ]);
    assert_eq!(saved["stages"], expected);

    // The file of a `read` is an input, which is made here.
    open.add_as("another source", "more").await;
    let place = open.tab.locator("#tree > :last-child");
    place.click().await.unwrap();
    open.add("rows of a file").await;
    open.clicks("[data-path$='.file'] button").await;
    let file = open.tab.locator("[id='in:stages[5].stages[0].file']");
    expect(&file).to_have_value("${input.file}").await.unwrap();
    open.end().await;
}

/// The first rows of two sources need not be about the same things. That is no fault of the join.
#[tokio::test(flavor = "multi_thread")]
async fn edt_23_a_trial_whose_rows_do_not_meet_says_why() {
    let bot = |names: [&str; 2]| {
        let steps = names.iter().enumerate().flat_map(|(i, name)| {
            [
                json!({ "id": format!("set-{i}"), "do": "set", "fields": { "name": name } }),
                json!({ "id": format!("emit-{i}"), "do": "emit" }),
            ]
        });
        json!({ "rado": 1, "name": "x", "output": { "name": { "type": "string" } }, "steps": steps.collect::<Vec<_>>() })
    };
    let join = json!({ "id": "join", "do": "join", "by": ["name"], "only": "matched", "stages": [source("b", "b.json")] });
    let stages = json!([source("a", "a.json"), join]);
    let bots = [
        ("a.json", bot(["Peru", "Chad"])),
        ("b.json", bot(["Chad", "Peru"])),
    ];
    let open = Open::flow("meet", Some(flow(&stages)), &bots).await;
    let count = open.tab.locator("#try-rows");
    count.fill("1").await.unwrap();
    open.start("try").await;
    open.run_is("Ended (0 rows").await;
    let said = "The row that came to join ended there. The first rows of the two sources may not be about the same things. Try with more, or choose Run.";
    open.has("#origin", said).await;
    open.start("").await;
    open.run_is("Ended (2 rows").await;
    // The tab says whose rows it has, for a stage that was just added too.
    open.select("join").await;
    open.add("what is new").await;
    open.has("[data-view=after]", "After store").await;
    open.end().await;
}

/// The rows after the selected stage, as the table shows them.
const AFTER: &str = "[...document.querySelectorAll('#after tr')].filter((line) => line.checkVisibility()).map((line) => [...line.children].map((cell) => cell.textContent).join('|'))";

#[tokio::test(flavor = "multi_thread")]
async fn edt_23_rows_after_a_stage_lead_back_to_the_bots() {
    let (site, bots) = price_watch().await;
    let mut watch: Value = serde_json::from_str(&example("shops/price-watch.json")).unwrap();
    watch["inputs"]["site"]["default"] = site.as_str().into();
    let stages = watch["stages"].as_array_mut().unwrap();
    // Both shops in one list, with those of the first that the second has too left out.
    let both = json!({ "id": "both", "do": "merge", "sources": [
        [{ "id": "again", "do": "bot", "bot": "products.json", "with": { "site": "${input.site}" } }],
        [{ "id": "others", "do": "bot", "bot": "offers.json", "with": { "site": "${input.site}" }, "fields": { "name": "title", "url": "url" } }],
    ] });
    let by_key = stages[2].clone();
    let mut listed = watch.clone();
    listed["name"] = "listed".into();
    let once = json!({ "id": "once", "do": "unique", "by": ["key"] });
    listed["stages"] = json!([both, by_key, once]);
    listed["output"] = json!({ "name": { "type": "string" }, "key": { "type": "string" } });

    let open = Open::flow("after", Some(watch), &bots).await;
    let table = async |expected: &[String]| {
        let start = std::time::Instant::now();
        let mut shown: Vec<String> = open.tab.evaluate(AFTER).await.unwrap();
        while shown != expected && start.elapsed().as_secs() < 10 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            shown = open.tab.evaluate(AFTER).await.unwrap();
        }
        assert_eq!(shown, expected);
    };
    let words = |lines: &[&str]| -> Vec<String> {
        let lines = lines.iter().map(|line| line.replace("SITE", &site));
        lines.collect()
    };
    // Without a run, there is nothing to show.
    open.select("product").await;
    let panel = open.tab.locator("#after-panel");
    expect(&panel).to_be_hidden().await.unwrap();
    open.clicks("[data-view=after]").await;
    open.has("#after-said", "The flow has not run yet.").await;
    open.start("").await;
    open.run_is("Ended (3 rows").await;
    // What is shown is that of the new run.
    open.has("#after-said", "3 rows came in, 3 went on. Added: price.")
        .await;
    table(&words(&[
        "#|name|url|price new",
        "1|Lamp|SITE/product-1.html|49",
        "2|Chair|SITE/product-2.html|120.5",
        "3|Clock|SITE/product-3.html|18",
    ]))
    .await;

    // Through the join, to the bot in it, which opens at the step with its row.
    open.select("market").await;
    open.has("[data-view=after]", "After market").await;
    let value = "#after tbody tr:nth-child(2) td:last-child";
    open.has(value, "112").await;
    open.clicks(value).await;
    let origin = open.tab.locator("#after-origin");
    let read = "marketPrice: from offer row ";
    expect(&origin).to_contain_text(read).await.unwrap();
    expect(&origin)
        .to_contain_text("td:text_is('Preis'):next")
        .await
        .unwrap();
    open.has("#after-origin button", "Open facts in offer.json")
        .await;
    open.clicks("#after-origin button").await;
    open.has("#name", "offer").await;
    open.has("#tree [aria-selected=true] .id", "facts").await;
    let row = "document.querySelector('#from select').selectedOptions[0].textContent";
    let row: String = open.tab.evaluate(row).await.unwrap();
    assert!(row.contains("/market-"), "{row}");
    open.clicks("#back").await;
    open.has("#name", "price-watch").await;

    // Nothing is new the second time, so all are dropped.
    open.start("").await;
    open.run_is("Ended (0 rows").await;
    open.select("changes").await;
    open.has("#after-said", "3 rows came in, 3 were dropped, 0 went on.")
        .await;
    let dropped = open.tab.locator("#after .dropped");
    expect(&dropped).to_have_count(3).await.unwrap();
    // One of them leads back too, and the keyboard goes from one to the next.
    open.clicks("#after .dropped td").await;
    open.press(&["ArrowDown", "ArrowRight"]).await;
    let origin = open.tab.locator("#after-origin");
    expect(&origin)
        .to_contain_text("url: from products: card")
        .await
        .unwrap();
    open.has("#after-origin button", "Open card in products.json")
        .await;

    // Through a merge. What was changed has the old value beside it.
    std::fs::write(&open.file, listed.to_string()).unwrap();
    open.has("#name", "listed").await;
    open.start("").await;
    open.run_is("Ended (").await;
    open.select("once").await;
    let all = open.tab.locator("#after tbody tr");
    expect(&all).to_have_count(6).await.unwrap();
    open.clicks("#after tbody tr:last-child td").await;
    let origin = open.tab.locator("#after-origin");
    expect(&origin)
        .to_contain_text("name: from others: line")
        .await
        .unwrap();
    open.has("#after-origin button", "Open line in offers.json")
        .await;
    open.clicks("#after-compare").await;
    let left: Vec<String> = open.tab.evaluate(AFTER).await.unwrap();
    assert!(left.len() == 5 && !left.iter().any(|line| line.starts_with("dropped")));

    // The rows that came to the end lead back as well.
    open.clicks("[data-view=rows]").await;
    open.clicks("#rows tbody td").await;
    open.has("#origin button", "Open card in products.json")
        .await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_23_a_changed_stage_shows_its_rows_without_a_run() {
    let (site, bots) = price_watch().await;
    let bot = |id: &str, with: Value| json!({ "id": id, "do": "bot", "bot": format!("{id}.json"), "with": with });
    let mut first = flow(&json!([
        bot("products", json!({ "site": "${input.site}" })),
        { "id": "some", "do": "filter", "when": { "matches": ["${row.name}", "a"] } },
        bot("product", json!({ "url": "${row.url}" })),
        { "id": "cheap", "do": "filter", "when": { "at_most": ["${row.price}", 50] } },
        { "id": "said", "do": "set", "fields": { "name": "${row.name}!" } },
    ]));
    first["inputs"] = json!({ "site": { "type": "string", "default": site } });
    first["output"] = json!({ "name": { "type": "string" } });
    let open = Open::flow("again", Some(first), &bots).await;
    let runs = || {
        let runs = std::fs::read_dir(open.folder.join(".rado/runs")).unwrap();
        runs.count()
    };
    open.start("").await;
    open.run_is("Ended (1 row").await;
    let ran = runs();
    open.select("cheap").await;
    open.has("#after-said", "2 rows came in, 1 was dropped, 1 went on.")
        .await;

    // The changed filter, and the stage after it.
    let more = "2 rows came in, 2 went on. Worked out from the rows of the last run.";
    open.set("in:stages[3].when.at_most[1]", "200").await;
    open.has("#after-said", more).await;
    open.has("#after-old", "").await;
    open.select("said").await;
    open.has(
        "#after-said",
        "2 rows came in, 2 went on. Changed: name. Worked out from the rows of the last run.",
    )
    .await;
    // A value leads back to the bot as after a run.
    open.clicks("#after tbody tr:nth-child(2) td:nth-of-type(3)")
        .await;
    let origin = open.tab.locator("#after-origin");
    expect(&origin)
        .to_contain_text("price: from product row 2")
        .await
        .unwrap();
    // Undone, the rows are those of the run again.
    open.select("cheap").await;
    open.focus_list().await;
    open.press(&["Control+z"]).await;
    open.has("#after-said", "2 rows came in, 1 was dropped, 1 went on.")
        .await;

    // A script needs no site either.
    open.saved().await;
    let mut other: Value =
        serde_json::from_str(&std::fs::read_to_string(&open.file).unwrap()).unwrap();
    other["stages"][3]["when"] = json!({ "js": "row.price > 100" });
    std::fs::write(&open.file, other.to_string()).unwrap();
    open.has("#after tbody tr:not(.dropped) td", "Chair").await;

    // The bot after a changed stage has not seen its rows.
    other["stages"][1]["when"] = json!({ "matches": ["${row.name}", "."] });
    std::fs::write(&open.file, other.to_string()).unwrap();
    open.has(
        "#after-old",
        "These rows are from before some changed. Run the flow to get new ones.",
    )
    .await;
    open.select("some").await;
    open.has(
        "#after-said",
        "3 rows came in, 3 went on. Worked out from the rows of the last run.",
    )
    .await;
    open.has("#after-old", "").await;

    // So has a bot that was changed itself.
    let file = open.file.with_file_name("products.json");
    let mut products: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    products["name"] = "others".into();
    std::fs::write(&file, products.to_string()).unwrap();
    open.has(
        "#after-old",
        "These rows are from before products changed. Run the flow to get new ones.",
    )
    .await;
    assert_eq!(runs(), ran);
    open.start("").await;
    open.run_is("Ended (1 row").await;
    open.has("#after-said", "3 rows came in, 3 went on.").await;
    open.has("#after-old", "").await;

    // Once a stage is removed, those after the one that is selected then show.
    open.act("remove").await;
    open.has("[data-view=after]", "After product").await;
    open.has("#after-said", "3 rows came in, 3 went on. Added: price.")
        .await;
    open.end().await;
}

/// Choosing JSON took the value away, so the flow was not valid any more.
#[tokio::test(flavor = "multi_thread")]
async fn edt_3_a_value_of_a_stage_becomes_json() {
    let flow = json!({ "rado": 1, "name": "f",
        "inputs": { "rows": { "type": "file" } },
        "stages": [
            { "id": "read", "do": "read", "file": "${input.rows}", "fields": { "a": { "type": "string" } } },
            { "id": "set", "do": "set", "fields": { "b": "${row.a}" } } ] });
    let open = Open::flow("json-stage", Some(flow), &[]).await;
    open.has("#saved", "Saved").await;
    open.select("set").await;
    let field = "[id='in:stages[1].fields.b.value']";
    let value = async |json: serde_json::Value| {
        assert_eq!(open.saved().await["stages"][1]["fields"]["b"], json);
    };
    open.choose(field, "json").await;
    value(json!("${row.a}")).await;
    open.set("in:stages[1].fields.b.value", "[1").await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.set("in:stages[1].fields.b.value", "5").await;
    value(json!(5)).await;
    let kind = "[aria-label='Kind of value']";
    open.choose(kind, "text").await;
    value(json!("5")).await;
    open.choose(kind, "json").await;
    value(json!(5)).await;
    open.choose(kind, "${row.a}").await;
    value(json!("${row.a}")).await;
    open.end().await;
}
