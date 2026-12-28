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
    open.has_chrome().await;
    open.start("").await;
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
    open.is("All steps ran").await;
    open.count(4).await;
    open.command("stop").await;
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
async fn edt_15_the_end_of_a_run_says_what_can_be_done() {
    let open = Open::new("at-end", Some(bot(&shop().await, "b")), IDLE).await;
    let buttons = "[...document.querySelectorAll('#run-bar button')].filter((b) => b.checkVisibility()).map((b) => `${b.ariaLabel ?? b.textContent}${b.classList.contains('main') ? '*' : ''}`).join(', ')";
    let at_end = "Stop, Pick, Run again*, Other ways to run again";
    open.start("").await;
    open.has("#run-state", "All steps ran: 4 rows. Pick can add more")
        .await;
    let shown: String = open.tab.evaluate(buttons).await.unwrap();
    assert_eq!(shown, at_end);

    // What was added after the last step can still be run.
    let mut more = open.saved().await;
    let steps = more["steps"].as_array_mut().unwrap();
    steps.push(json!({ "id": "last", "do": "emit" }));
    std::fs::write(&open.file, more.to_string()).unwrap();
    open.has("#run-state", "Paused before last").await;
    let shown: String = open.tab.evaluate(buttons).await.unwrap();
    assert_eq!(
        shown,
        "Continue*, Stop, Pick, Run again, Other ways to run again"
    );
    open.press(&["F8"]).await;
    open.has("#run-state", "All steps ran: 5 rows. Pick can add more")
        .await;

    // It only starts anew then, from the start.
    let runs = open.folder.join(".rado/runs");
    let count = || std::fs::read_dir(&runs).unwrap().count();
    assert_eq!(count(), 1);
    open.press(&["F8"]).await;
    for _ in 0..200 {
        if count() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(count(), 2);
    open.has("#run-state", "All steps ran: 5 rows. Pick can add more")
        .await;
    open.click("#again").await;
    let shown: String = open.tab.evaluate("[...document.querySelectorAll('#starts button')].filter((b) => b.checkVisibility()).map((b) => b.textContent).join(', ')").await.unwrap();
    assert_eq!(shown, "Run to selected, Start paused");
    open.press(&["Escape"]).await;
    open.command("stop").await;
    open.is("Ended (5 rows").await;
    open.end().await;
}

/// Only what there is something to say of shows (EDT-1, EDT-7, EDT-9).
#[tokio::test(flavor = "multi_thread")]
async fn edt_7_what_is_empty_says_why_or_is_not_there() {
    let mut without = bot(&shop().await, "b");
    let steps = without["steps"][1]["steps"].as_array_mut().unwrap();
    let out = steps.pop().unwrap();
    assert_eq!(out["do"], "emit");
    let open = Open::new("empty", Some(without), IDLE).await;
    open.has_chrome().await;
    let tabs = "[...document.querySelectorAll('#views [role=tab]')].filter((tab) => tab.checkVisibility()).map((tab) => tab.textContent).join(', ')";
    let tabs: String = open.tab.evaluate(tabs).await.unwrap();
    assert_eq!(tabs, "Rows, Debug, Values, Log, Runs");
    open.contains("#rows-none", "No step gives out a row yet")
        .await;
    open.view("debug").await;
    open.contains("#here-none", "While the run is paused").await;

    // It follows the bot.
    open.select("read").await;
    open.view("rows").await;
    open.act("add").await;
    open.tab.locator("#type-filter").fill("emit").await.unwrap();
    open.press(&["Enter"]).await;
    open.has("#rows-none", "Run fills this with the rows of the bot.")
        .await;
    open.start("paused").await;
    open.is("Paused before open").await;
    open.has("#rows-none", "No rows yet.").await;
    open.view("debug").await;
    open.contains("#here [data-command=row]", "Nothing is in the row yet")
        .await;
    for (key, step) in [("F11", "books"), ("F11", "read"), ("F10", "emit")] {
        open.press(&[key]).await;
        open.is(&format!("Paused before {step}")).await;
    }
    open.contains("#here [data-command=row]", "Book 0").await;
    open.press(&["F8"]).await;
    open.is("All steps ran").await;
    open.view("rows").await;
    open.count(4).await;
    let none = open.tab.locator("#rows-none");
    expect(&none).to_be_hidden().await.unwrap();
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_7_every_command_has_a_control() {
    let open = Open::new("commands", Some(bot(&shop().await, "b")), IDLE).await;
    open.start("paused").await;
    open.is("Paused before open").await;
    open.view("debug").await;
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
        // That is in the menu of a step.
        let control = match command.name {
            "to" => "#step-menu [data-act=here]".to_owned(),
            name => format!("[data-command={name}]"),
        };
        let control = open.tab.locator(&control);
        assert_eq!(control.count().await.unwrap(), 1, "{}", command.name);
    }

    // With the keyboard.
    open.press(&["F11"]).await;
    open.is("Paused before books").await;
    open.press(&["F11"]).await;
    open.is("Paused before read in books[0]").await;
    open.view("debug").await;
    open.contains("#here [data-command=where] dl", "books[0]")
        .await;
    open.press(&["F10"]).await;
    open.is("Paused before out in books[0]").await;
    open.contains("#here [data-command=row] dl", "Book 0").await;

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
    open.contains("#here [data-command=row] dl", "tried").await;

    open.press(&["F8"]).await;
    open.is("Paused before out in books[2]").await;
    open.view("debug").await;
    open.click("#break-list [data-command=clear]").await;
    expect(&open.tab.locator("#break-list li"))
        .to_have_count(0)
        .await
        .unwrap();
    open.select("read").await;
    open.act("here").await;
    open.is("Paused before read in books[3]").await;
    open.press(&["Shift+F11"]).await;
    open.is("All steps ran").await;
    open.command("stop").await;
    open.is("Ended (4 rows").await;
    open.view("rows").await;
    open.has("#rows tbody tr:nth-child(1) td", "tried").await;

    // Skipping a step that failed, and a breakpoint from the list of steps.
    open.select("read").await;
    open.set("in:steps[1].steps[0].fields.title.at", "em").await;
    open.click("#tree [aria-selected=true] .break").await;
    open.has("#tree [aria-label=Breakpoint]", "●").await;
    open.start("").await;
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
    open.start("to").await;
    open.is("Paused before books").await;
    open.end().await;
}

/// Steps are added where the run is, and those that cannot be taken over are told.
#[tokio::test(flavor = "multi_thread")]
async fn edt_7_a_paused_run_gets_what_is_changed() {
    let open = Open::new("grows", Some(bot(&shop().await, "b")), IDLE).await;
    open.select("books").await;
    open.start("to").await;
    open.is("Paused before books").await;
    // Changed by somebody else.
    let source = std::fs::read_to_string(&open.file).unwrap();
    let changed = source.replace("\"li\"", "\"li:first-child\"");
    std::fs::write(&open.file, changed).unwrap();
    open.has("#tree [aria-selected=true] .summary", "li:first-child")
        .await;
    open.command("continue").await;
    open.is("All steps ran").await;
    open.count(1).await;
    open.select("Inputs").await;
    let mut now: Value = open.saved().await;
    now["inputs"] = json!({ "word": { "type": "string", "default": "x" } });
    std::fs::write(&open.file, now.to_string()).unwrap();
    open.is("since the bot's inputs changed").await;
    open.start("paused").await;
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
    open.start("").await;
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
    open.start("paused").await;
    open.is("Paused before open").await;
    open.view("debug").await;
    open.contains("#here [data-command=vars] dl", "input.count7")
        .await;
    open.command("continue").await;
    open.is("All steps ran").await;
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
    open.start("").await;
    open.is("All steps ran").await;
    open.has("[data-view=rows]", "Rows (1500)").await;
    open.count(1000).await;
    // Text of a site stays text.
    open.has("#rows tbody tr:last-child td", "<b>1499").await;
    open.has("#rows tbody tr:first-child td", "<b>500").await;

    // The file has all of them.
    let (name, text) = open.saves("csv").await;
    assert!(name.ends_with("-rows.csv"), "{name}");
    let all: String = (0..1500).map(|i| format!("<b>{i}\r\n")).collect();
    assert_eq!(text, format!("text\r\n{all}"));
    open.has(
        "#origin",
        &format!("Your browser saves 1,500 rows as {name}."),
    )
    .await;
    let (_, text) = open.saves("json").await;
    let list: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(list.len(), 1500);
    let (_, text) = open.saves("jsonl").await;
    assert_eq!(text.lines().next(), Some(r#"{"text":"<b>0"}"#));
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_9_rows_of_other_runs_are_saved() {
    let page = "<li><b>One</b><i>1</i></li><li><b>Two, too</b><i>2</i></li><li><i>3</i></li>";
    let url = serve(&[("/", 200, page)]).await;
    let open = Open::new("some-rows", Some(bot(&url, "b")), IDLE).await;
    let save = open.tab.locator("#save-rows");
    expect(&save).to_be_hidden().await.unwrap();

    // One that is not over has rows already.
    open.start("").await;
    open.is("Failed at read in books[2]").await;
    open.count(2).await;
    let two = "title,price\r\nOne,1\r\n\"Two, too\",2\r\n";
    assert_eq!(open.saves("csv").await.1, two);
    open.contains("#origin", "The run is not over, so there may be more.")
        .await;

    // The one before is still there after another without rows.
    open.start("paused").await;
    open.is("Paused before open").await;
    expect(&save).to_be_hidden().await.unwrap();
    open.view("past").await;
    let before = "(() => { const runs = document.querySelector('#past-run'); if (runs.options.length < 2) return false; runs.selectedIndex = 1; runs.dispatchEvent(new Event('change')); return true; })()";
    while !open.tab.evaluate::<bool>(before).await.unwrap() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    open.click("#past-rows").await;
    open.count(2).await;
    assert_eq!(open.saves("csv").await.1, two);
    open.contains("#origin", "Your browser saves 2 rows").await;
    let shown = open.tab.locator("#origin");
    let shown = shown.text_content().await.unwrap().unwrap();
    assert!(!shown.contains("not over"), "{shown}");
    open.end().await;
}

/// What went wrong is found with what the run left behind.
#[tokio::test(flavor = "multi_thread")]
async fn edt_7_a_failed_run_shows_its_cause() {
    let items = "<li><b>One</b></li><li><b>Two</b></li><li><i>Three</i></li><li><b>Four</b></li>";
    let page =
        format!("<body><h1>Shop</h1><ul>{items}</ul><script>console.log('was here')</script>");
    let url = serve(&[("/", 200, &page)]).await;
    let mut bot = bot(&url, "b");
    let steps = &mut bot["steps"][1]["steps"];
    steps[0]["fields"].as_object_mut().unwrap().remove("price");
    let open = Open::new("cause", Some(bot), IDLE).await;
    open.view("past").await;
    expect(&open.tab.locator("#past-none"))
        .to_be_visible()
        .await
        .unwrap();
    open.start("").await;
    open.is("Failed at read in books[2]").await;
    open.command("stop").await;
    open.is("Failed at read").await;

    // It opens where it failed.
    open.has("#past-tree [aria-selected=true] .word", "books[2]")
        .await;
    open.contains("#past-tree [aria-selected=true] .id", "read (extract)")
        .await;
    open.contains("#past-step .bad", "nothing matched b").await;
    let image = "document.querySelector('#past-step img')?.naturalWidth ?? 0";
    let mut width = 0;
    for _ in 0..100 {
        width = open.tab.evaluate::<u32>(image).await.unwrap();
        if width > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(width > 300, "{width}");
    // The page's HTML is text.
    let inside = open.tab.locator("#past-step details pre");
    let texts: Vec<String> = open
        .tab
        .evaluate(
            "[...document.querySelectorAll('#past-step details pre')].map(e => e.textContent)",
        )
        .await
        .unwrap();
    assert!(
        texts.iter().any(|text| text.contains("<i>Three</i>")),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("was here")),
        "{texts:?}"
    );
    assert_eq!(inside.count().await.unwrap(), texts.len());

    // All of its steps, with the keyboard.
    open.click("#past-failed").await;
    let items = open.tab.locator("#past-tree [role=treeitem]");
    expect(&items).to_have_count(2).await.unwrap();
    items.nth(1).click().await.unwrap();
    open.press(&["ArrowRight"]).await;
    expect(&items).to_have_count(7).await.unwrap();
    open.press(&["ArrowDown", "ArrowDown", "ArrowDown"]).await;
    open.has("#past-tree [aria-selected=true] .word", "books[1]")
        .await;
    open.contains("#past-step details pre", "\"Two\"").await;
    open.press(&["ArrowLeft", "ArrowLeft"]).await;
    expect(&items).to_have_count(2).await.unwrap();

    // With pages after every step this time, and with the rows of the run before.
    open.click("#keep-pages").await;
    open.set("in:steps[1].steps[0].fields.title.at", "b, i")
        .await;
    open.start("").await;
    open.is("All steps ran").await;
    open.command("stop").await;
    open.is("Ended (4 rows").await;
    expect(&open.tab.locator("#past-run option"))
        .to_have_count(2)
        .await
        .unwrap();
    expect(&items).to_have_count(2).await.unwrap();
    items.first().click().await.unwrap();
    expect(&open.tab.locator("#past-step img"))
        .to_be_visible()
        .await
        .unwrap();
    let older = "(() => { const s = document.getElementById('past-run'); s.selectedIndex = 1; s.dispatchEvent(new Event('change')); })()";
    open.tab.evaluate::<Value>(older).await.unwrap();
    open.contains("#past-step .bad", "nothing matched b").await;
    open.click("#past-rows").await;
    open.count(2).await;
    open.click("#rows tbody tr:nth-child(2) td:nth-of-type(1)")
        .await;
    open.contains("#origin", "title of row 2: read in books[1] with b ")
        .await;
    open.click("#origin [title^='Show what']").await;
    open.contains("#past-step p", "read (extract)").await;
    open.contains("#past-step details pre", "\"Two\"").await;
    open.end().await;
}

/// The list says when runs were on the person's clock and how they went, and only errors are red.
#[tokio::test(flavor = "multi_thread")]
async fn edt_7_the_list_of_runs_says_how_they_went() {
    let mut bot = bot(&format!("{}/?q=${{input.what}}", shop().await), "b");
    bot["inputs"] = json!({ "what": { "type": "string", "default": "b" } });
    let open = Open::new("said", Some(bot), IDLE).await;
    let said = "[...document.querySelectorAll('#past-said p')].map((p) => `${p.className}: ${p.textContent}`).join('; ')";
    let red = "(() => { const probe = document.createElement('p'); probe.className = 'bad'; document.body.append(probe); const { color } = getComputedStyle(probe); probe.remove(); return [...document.querySelectorAll('#past-said, #past-said p')].filter((e) => getComputedStyle(e).color === color).map((e) => e.textContent).join('; '); })()";

    // The run under way is called that, and then how it ended.
    open.start("paused").await;
    open.is("Paused before open").await;
    open.view("past").await;
    let run = "#past-run option:first-child";
    open.contains(run, "  under way").await;
    open.command("continue").await;
    open.is("All steps ran").await;
    open.command("stop").await;
    open.contains(run, "  ok, 4 rows").await;
    // Its inputs are no error.
    open.has("#past-said", r#"Inputs: what="b""#).await;
    assert_eq!(open.tab.evaluate::<String>(red).await.unwrap(), "");

    // One that fails has both.
    open.select("read").await;
    open.set("in:steps[1].steps[0].fields.price.at", "em").await;
    open.start("").await;
    open.is("Failed at read in books[0]").await;
    open.command("stop").await;
    open.contains(run, "  ended early, 0 rows").await;
    open.contains("#past-said .bad", "nothing matched em").await;
    let shown: String = open.tab.evaluate(said).await.unwrap();
    assert!(shown.ends_with(r#"; : Inputs: what="b""#), "{shown}");
    let shown: String = open.tab.evaluate(red).await.unwrap();
    assert!(!shown.is_empty() && !shown.contains("Inputs"), "{shown}");

    // In India, it is another day by then.
    let runs = rado_run::history::runs(&open.folder);
    let (folder, mut summary) = runs.into_iter().next().unwrap();
    let started = summary["started"].as_str().unwrap();
    assert!(started.ends_with('Z'), "{started}");
    summary["started"] = "2026-12-27T19:50:07.123Z".into();
    std::fs::write(folder.join("summary.json"), summary.to_string()).unwrap();
    let options = rado_cdp::ContextOptions {
        timezone_id: Some("Asia/Kolkata".into()),
        ..Default::default()
    };
    let browser = common::browser().await.unwrap();
    let context = browser.new_context(options).await.unwrap();
    let there = context.new_page().await.unwrap();
    there.goto(&open.address).await.unwrap();
    there.locator("[data-view=past]").click().await.unwrap();
    expect(&there.locator(run))
        .to_contain_text("2026-12-28 01:20:07  ended early")
        .await
        .unwrap();
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_7_a_run_with_10000_steps_opens_within_a_second() {
    let page = "<body><script>for (let i = 0; i < 5000; i++) document.body.append(document.createElement('p'))</script>";
    let url = serve(&[("/", 200, page)]).await;
    let bot = json!({ "rado": 1, "name": "long", "output": { "text": { "type": "string" } }, "steps": [
        { "id": "open", "do": "goto", "url": url },
        { "id": "all", "do": "each", "at": "p", "steps": [
            { "id": "read", "do": "extract", "fields": { "text": {} } },
            { "id": "out", "do": "emit" },
        ] },
    ] });
    let open = Open::new("long", Some(bot), IDLE).await;
    open.start("").await;
    // Only how soon it opens is timed. Shared computers can take long to run it.
    let state = open.tab.locator("#run-state");
    let state = expect(&state).with_timeout(Duration::from_secs(90));
    state.to_contain_text("All steps ran").await.unwrap();
    open.command("stop").await;
    open.is("Ended (5000 rows").await;
    let timed = "(async () => {
        const items = () => document.querySelectorAll('#past-tree [role=treeitem]');
        const until = async (count) => { while (items().length !== count) await new Promise((r) => setTimeout(r, 5)); };
        const start = performance.now();
        document.querySelector('[data-view=past]').click();
        await until(2);
        items()[1].querySelector('.fold').click();
        await until(203);
        const opened = performance.now() - start;
        items()[202].click();
        await until(403);
        return opened;
    })()";
    // The best of three, since other tests run at the same time.
    let run = std::fs::read_dir(open.folder.join(".rado/runs")).unwrap();
    let events = run.last().unwrap().unwrap().path().join("events.jsonl");
    let mut best = f64::MAX;
    for _ in 0..3 {
        let time: f64 = open.tab.evaluate(timed).await.unwrap();
        println!("opened in {time:.0} ms");
        best = best.min(time);
        if best < 1000.0 {
            break;
        }
        // A trace that grew is read anew.
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&events)
            .unwrap();
        std::io::Write::write_all(&mut file, b"\n").unwrap();
        open.tab.reload().await.unwrap();
        let first = open.tab.locator("#tree > :first-child");
        expect(&first).to_be_visible().await.unwrap();
    }
    assert!(best < 1000.0, "{best}");
    open.has("#past-tree > :last-child .id", "9600 more").await;
    open.end().await;
}
