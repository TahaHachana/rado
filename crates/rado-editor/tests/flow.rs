//! Flows in the editor (EDT-19).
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
    for hidden in ["#site", "#run", "#run-bar", "#as-graph", "#open-window"] {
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

    // The stages have all the height, since there is no site above them.
    let heights = "['steps', 'step', 'bot'].map((id) => document.getElementById(id).clientHeight)";
    let heights: Vec<u32> = open.tab.evaluate(heights).await.unwrap();
    assert!(
        heights.iter().all(|height| *height == heights[2]),
        "{heights:?}"
    );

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
