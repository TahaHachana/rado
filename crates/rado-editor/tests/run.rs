//! Running and debugging from the editor (EDT-7 to EDT-9).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::path::Path;
use std::time::Duration;

use common::{expect, serve};
use open::Open;
use rado_run::COMMANDS;
use serde_json::{Value, json};

const IDLE: Duration = Duration::from_secs(60);

async fn shop() -> String {
    let books: String = (0..4)
        .map(|i| format!("<li><b>Book {i}</b><i>{i}.50</i></li>"))
        .collect();
    let body = format!("<h1>Shop</h1><ul>{books}</ul>");
    serve(&[("/", 200, &body)]).await
}

fn bot(url: &str, title: &str) -> Value {
    json!({
        "rado": 1,
        "name": "books",
        "output": { "title": { "type": "string" }, "price": { "type": "number" } },
        "steps": [
            { "id": "open", "do": "goto", "url": url },
            { "id": "books", "do": "each", "at": "li", "steps": [
                { "id": "read", "do": "extract", "fields": { "title": { "at": title }, "price": { "at": "i" } }, "timeout": 300 },
                { "id": "out", "do": "emit" },
            ] },
        ],
    })
}

impl Open {
    async fn click(&self, selector: &str) {
        let button = self.tab.locator(selector);
        button.click().await.unwrap();
    }

    /// Waits until the state of the run contains `text`.
    async fn is(&self, text: &str) {
        let state = self.tab.locator("#run-state");
        let state = expect(&state).with_timeout(Duration::from_secs(20));
        state.to_contain_text(text).await.unwrap();
    }

    async fn command(&self, name: &str) {
        self.click(&format!("#run-bar [data-command={name}]")).await;
    }

    async fn view(&self, name: &str) {
        self.click(&format!("[data-view={name}]")).await;
    }

    async fn count(&self, rows: usize) {
        let lines = self.tab.locator("#rows tbody tr");
        expect(&lines).to_have_count(rows).await.unwrap();
    }

    async fn contains(&self, selector: &str, text: &str) {
        let shown = self.tab.locator(selector);
        expect(&shown).to_contain_text(text).await.unwrap();
    }

    async fn end(self) {
        self.stop.notify_one();
        self.ended().await;
    }
}

/// The aim of the milestone: the broken step is mended where it failed.
#[tokio::test(flavor = "multi_thread")]
async fn edt_7_a_broken_bot_is_mended_and_goes_on() {
    let open = Open::new("mend", Some(bot(&shop().await, "em")), IDLE).await;
    open.has("#window", "Chrome is open").await;
    open.click("[data-start='']").await;
    open.is("Failed at read in books[0]").await;
    open.has("#tree [aria-current] .id", "read").await;
    open.has("#tree [aria-selected=true] .id", "read").await;
    let runs = open.folder.join(".rado/runs");
    assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 1);

    // What is still being typed counts too.
    let field = "[id='in:steps[1].steps[0].fields.title.at']";
    open.click(field).await;
    open.press(&["Control+a"]).await;
    open.write("b").await;
    open.command("retry").await;
    open.is("Paused before out in books[0]").await;
    open.command("continue").await;
    open.is("At the end").await;
    open.count(4).await;
    open.command("continue").await;
    open.is("Ended (4 rows").await;
    // The same run did it all.
    assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 1);
    assert_eq!(
        open.saved().await["steps"][1]["steps"][0]["fields"]["title"]["at"],
        "b"
    );

    // Where a value came from.
    open.click("#rows tbody tr:nth-child(3) td:nth-of-type(1)")
        .await;
    open.contains("#origin", "title of row 3: read in books[2] with b")
        .await;
    open.press(&["ArrowRight", "ArrowUp"]).await;
    open.contains("#origin", "price of row 2: read in books[1] with i")
        .await;
    open.has("#rows td[aria-selected=true]", "1.5").await;
    open.select("open").await;
    open.click("#origin button").await;
    open.has("#tree [aria-selected=true] .id", "read").await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_7_every_command_has_a_control() {
    let open = Open::new("commands", Some(bot(&shop().await, "b")), IDLE).await;
    open.click("[data-start=paused]").await;
    open.is("Paused before open").await;
    open.view("breaks").await;
    open.select("out").await;
    open.tab
        .locator("#break-add input")
        .fill("books[2]")
        .await
        .unwrap();
    open.click("#break-add button").await;
    open.has("#break-list code", "out books[2]").await;
    for command in COMMANDS {
        // Forms edit, and it is saved at once.
        if command.name == "edit" || command.name == "save" {
            continue;
        }
        let control = open
            .tab
            .locator(&format!("[data-command={}]", command.name));
        assert_eq!(control.count().await.unwrap(), 1, "{}", command.name);
    }

    // With the keyboard.
    open.press(&["F11"]).await;
    open.is("Paused before books").await;
    open.press(&["F11"]).await;
    open.is("Paused before read in books[0]").await;
    open.view("here").await;
    open.contains("[data-panel=here] [data-command=where] pre", "books[0]")
        .await;
    open.press(&["F10"]).await;
    open.is("Paused before out in books[0]").await;
    open.contains("[data-panel=here] [data-command=row] pre", "Book 0")
        .await;

    open.view("try").await;
    open.tab.locator("#find").fill("b").await.unwrap();
    open.press(&["Enter"]).await;
    open.contains("#tried", "Book 0").await;
    let step = json!({ "do": "set", "fields": { "title": "tried" } });
    open.tab
        .locator("#try-step")
        .fill(&step.to_string())
        .await
        .unwrap();
    open.click("button[data-command=run]").await;
    open.contains("[data-panel=here] [data-command=row] pre", "tried")
        .await;

    open.press(&["F8"]).await;
    open.is("Paused before out in books[2]").await;
    open.view("breaks").await;
    open.click("#break-list [data-command=clear]").await;
    expect(&open.tab.locator("#break-list li"))
        .to_have_count(0)
        .await
        .unwrap();
    open.select("read").await;
    open.command("to").await;
    open.is("Paused before read in books[3]").await;
    open.press(&["Shift+F11"]).await;
    open.is("At the end").await;
    open.command("stop").await;
    open.is("Ended (4 rows").await;
    open.view("rows").await;
    open.has("#rows tbody tr:nth-child(1) td", "tried").await;

    // Skipping a step that failed, and a breakpoint from the list of steps.
    open.select("read").await;
    open.set("in:steps[1].steps[0].fields.title.at", "em").await;
    open.click("#tree [aria-selected=true] .break").await;
    open.has("#tree [aria-label=Breakpoint]", "●").await;
    open.click("[data-start='']").await;
    open.is("Paused before read in books[0]").await;
    open.press(&["F8"]).await;
    open.is("Failed at read in books[0]").await;
    open.command("skip").await;
    open.is("Paused before out in books[0]").await;
    open.tab
        .locator("#tree [aria-selected=true]")
        .focus()
        .await
        .unwrap();
    open.select("read").await;
    open.press(&["b"]).await;
    expect(&open.tab.locator("#tree [aria-label=Breakpoint]"))
        .to_have_count(0)
        .await
        .unwrap();
    // Started again while it is paused, up to a step.
    open.select("books").await;
    open.click("[data-start=to]").await;
    open.is("Paused before books").await;
    open.end().await;
}

/// Steps are added where the run is, and those that cannot be taken over are told.
#[tokio::test(flavor = "multi_thread")]
async fn edt_7_a_paused_run_gets_what_is_changed() {
    let open = Open::new("grows", Some(bot(&shop().await, "b")), IDLE).await;
    open.select("books").await;
    open.click("[data-start=to]").await;
    open.is("Paused before books").await;
    // Changed by somebody else.
    let source = std::fs::read_to_string(&open.file).unwrap();
    let changed = source.replace("\"li\"", "\"li:first-child\"");
    std::fs::write(&open.file, changed).unwrap();
    open.has("#tree [aria-selected=true] .summary", "li:first-child")
        .await;
    open.command("continue").await;
    open.is("At the end").await;
    open.count(1).await;
    open.select("Inputs").await;
    let mut now: Value = open.saved().await;
    now["inputs"] = json!({ "word": { "type": "string", "default": "x" } });
    std::fs::write(&open.file, now.to_string()).unwrap();
    open.is("since the bot's inputs changed: run it again")
        .await;
    open.click("[data-start=paused]").await;
    open.is("Paused before open").await;
    let state = open.tab.locator("#run-state").text_content().await.unwrap();
    assert!(!state.unwrap().contains("again"));
    open.command("stop").await;
    open.is("Ended early: stopped (0 rows").await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_8_a_secret_is_found_nowhere() {
    const SECRET: &str = "correct horse/battery";
    let url = shop().await;
    let mut bot = bot(&url, "b");
    bot["inputs"] = json!({
        "password": { "type": "string", "secret": true, "required": true },
        "count": { "type": "integer", "default": 1 },
    });
    bot["steps"][0]["url"] = format!("{url}?p=${{input.password}}&n=${{input.count}}").into();
    let fill = json!({ "id": "fill", "do": "set", "fields": { "title": "${input.password} ${input.count}" } });
    let steps = bot["steps"][1]["steps"].as_array_mut().unwrap();
    steps.insert(1, fill);
    let open = Open::new("secret", Some(bot), IDLE).await;
    let heard = "const real = JSON.parse; window.heard = []; JSON.parse = (text) => { window.heard.push(text); return real(text); }";
    open.tab
        .evaluate::<Value>(&format!("(() => {{ {heard} }})()"))
        .await
        .unwrap();
    open.click("[data-start='']").await;
    open.is("Did not start: ").await;
    open.contains("#run-state", "password").await;
    // The values are shown then.
    open.click("[id='value:password']").await;
    open.write(SECRET).await;
    open.press(&["Enter"]).await;
    let field = open.tab.locator("[id='value:password']");
    let given = "typed, not shown";
    expect(&field)
        .to_have_attribute("placeholder", given)
        .await
        .unwrap();
    expect(&field).to_have_value("").await.unwrap();
    open.tab
        .locator("[id='value:count']")
        .fill("7")
        .await
        .unwrap();
    open.click("[data-start=paused]").await;
    open.is("Paused before open").await;
    open.view("here").await;
    open.contains("[data-panel=here] [data-command=vars] pre", "\"count\": 7")
        .await;
    open.view("try").await;
    open.command("continue").await;
    open.is("At the end").await;
    open.tab.locator("#find").fill("body").await.unwrap();
    open.click("[data-command=find]").await;
    open.contains("#tried", "Book 0").await;
    open.view("rows").await;
    open.has("#rows tbody tr:nth-child(1) td:nth-of-type(1)", "*** 7")
        .await;
    open.command("stop").await;
    open.is("Ended (4 rows").await;
    // Another tab gets everything that is known.
    let other = common::page().await.unwrap();
    other.goto(&open.address).await.unwrap();
    let lines = other.locator("#rows tbody tr");
    expect(&lines).to_have_count(4).await.unwrap();
    let everything = "document.documentElement.outerHTML + [...document.querySelectorAll('input, textarea')].map(e => e.value).join() + (window.heard ?? []).join()";
    let part = "horse";
    for tab in [&open.tab, &other] {
        let shown: String = tab.evaluate(everything).await.unwrap();
        assert!(
            shown.contains("***") && !shown.contains(part),
            "it is in the page"
        );
    }
    let heard: usize = open.tab.evaluate("window.heard.length").await.unwrap();
    assert!(heard > 10, "{heard}");
    assert!(!std::fs::read_to_string(&open.file).unwrap().contains(part));
    let mut files = 0;
    look(&open.folder, part, &mut files);
    assert!(files >= 4, "{files}");

    // A value that does not fit is not repeated either.
    open.view("values").await;
    open.click("[aria-label='Forget the value of password']")
        .await;
    expect(&field)
        .to_have_attribute("placeholder", "not given")
        .await
        .unwrap();
    open.end().await;
}

fn look(folder: &Path, part: &str, files: &mut usize) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            look(&path, part, files);
        } else {
            *files += 1;
            let bytes = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains(part), "it is in {}", path.display());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_9_the_last_1000_rows_are_shown() {
    let page = String::from(
        "<body><script>for (let i = 0; i < 1500; i++) document.body.append(Object.assign(document.createElement('p'), { textContent: '<b>' + i }))</script>",
    );
    let url = serve(&[("/", 200, &page)]).await;
    let bot = json!({ "rado": 1, "name": "many", "output": { "text": { "type": "string" } }, "steps": [
        { "id": "open", "do": "goto", "url": url },
        { "id": "all", "do": "each", "at": "p", "steps": [
            { "id": "read", "do": "extract", "fields": { "text": {} } },
            { "id": "out", "do": "emit" },
        ] },
    ] });
    let open = Open::new("rows", Some(bot), IDLE).await;
    open.click("[data-start='']").await;
    open.is("At the end").await;
    open.has("[data-view=rows]", "Rows (1500)").await;
    open.count(1000).await;
    // Text of a site stays text.
    open.has("#rows tbody tr:last-child td", "<b>1499").await;
    open.has("#rows tbody tr:first-child td", "<b>500").await;
    open.end().await;
}
