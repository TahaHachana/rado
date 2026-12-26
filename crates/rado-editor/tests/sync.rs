//! The editor and its file, when both change (EDT-2).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::expect;
use open::Open;
use rado_bot::Bot;
use serde_json::{Value, json};

const IDLE: Duration = Duration::from_secs(60);

fn click(id: &str, at: &str) -> Value {
    json!({ "id": id, "do": "click", "at": at })
}

fn bot(steps: Value) -> Value {
    json!({ "rado": 1, "name": "a", "steps": steps })
}

/// Four steps, two of them in the third.
fn steps() -> Value {
    json!([
        click("a", "a"),
        click("b", "b"),
        { "id": "loop", "do": "each", "at": "li", "steps": [click("c", "c"), click("d", "d")] },
    ])
}

impl Open {
    /// Changes the file as another program does.
    fn elsewhere(&self, change: impl FnOnce(&mut Value)) {
        let source = std::fs::read_to_string(&self.file).unwrap();
        let mut json = serde_json::from_str(&source).unwrap();
        change(&mut json);
        // In another form than the editor's.
        std::fs::write(&self.file, json.to_string()).unwrap();
    }

    /// Waits until the draft has this selector in a step's summary.
    async fn shows(&self, id: &str, at: &str) {
        let script = "id => [...document.querySelectorAll('#tree > *')].find(e => e.querySelector('.id').textContent === id)?.querySelector('.summary').textContent ?? 'gone'";
        let script = format!("({script})({})", Value::from(id));
        let mut shown = String::new();
        for _ in 0..100 {
            shown = self.tab.evaluate(&script).await.unwrap();
            if shown == at {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{id} shows {shown}, not {at}");
    }

    async fn file_has(&self, steps: Value) {
        let mut found = Value::Null;
        for _ in 0..60 {
            let source = std::fs::read_to_string(&self.file).unwrap();
            found = serde_json::from_str::<Value>(&source).unwrap_or_default()["steps"].take();
            if found == steps {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(found, steps);
    }

    async fn end(self) {
        self.stop.notify_one();
        self.ended().await;
    }
}

async fn start(name: &str) -> Open {
    let open = Open::new(name, Some(bot(steps())), IDLE).await;
    open.has("#saved", "Saved").await;
    open
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_2_changes_made_elsewhere_show_within_a_second() {
    let open = start("elsewhere").await;
    open.select("d").await;
    let started = std::time::Instant::now();
    open.elsewhere(|bot| {
        bot["steps"][2]["steps"][1]["at"] = "new".into();
        bot["steps"]
            .as_array_mut()
            .unwrap()
            .insert(0, click("first", "x"));
    });
    open.shows("d", "new").await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    // The form too, for the same step.
    let field = open.tab.locator("[id='in:steps[3].steps[1].at']");
    expect(&field).to_have_value("new").await.unwrap();
    // Taking it over writes nothing.
    let source = std::fs::read_to_string(&open.file).unwrap();
    assert_ne!(source, Bot::parse(&source).unwrap().to_text());
    // Another tab learns of it too, and of what this one changes.
    let other = common::page().await.unwrap();
    other.goto(&open.address).await.unwrap();
    let count = other.locator("#tree > *");
    expect(&count).to_have_count(6).await.unwrap();
    open.press(&["Delete"]).await;
    expect(&count).to_have_count(5).await.unwrap();
    open.end().await;
}

/// What is not saved yet stays, beside a change of another step.
#[tokio::test(flavor = "multi_thread")]
async fn edt_2_an_unfinished_change_goes_on_beside_another() {
    let open = start("beside").await;
    // Not valid, so not saved.
    open.select("c").await;
    open.set("in:steps[2].steps[0].at", "c[").await;
    open.has("#saved", "Not saved: 1 problem").await;
    // And one that is still being typed.
    open.unfold().await;
    open.tab
        .locator("[id='in:steps[2].steps[0].timeout']")
        .click()
        .await
        .unwrap();
    open.write("12").await;
    open.elsewhere(|bot| {
        bot["steps"][0]["at"] = "new".into();
        bot["steps"].as_array_mut().unwrap().remove(1);
    });
    open.shows("b", "gone").await;
    open.shows("a", "new").await;
    open.shows("c", "c[").await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.write("3").await;
    open.press(&["Enter"]).await;
    open.set("in:steps[1].steps[0].at", "c[x]").await;
    let mut done = click("c", "c[x]");
    done["timeout"] = 123.into();
    let each = json!({ "id": "loop", "do": "each", "at": "li", "steps": [done, click("d", "d")] });
    let expected = json!([click("a", "new"), each]);
    assert_eq!(open.saved().await["steps"], expected);
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_2_the_person_chooses_between_changes_of_one_step() {
    let open = start("choose").await;
    let dialog = open.tab.locator("#conflicts");
    for (round, mine) in [(0, true), (1, false)] {
        open.select("a").await;
        open.set("in:steps[0].at", "mine[").await;
        open.has("#saved", "Not saved: 1 problem").await;
        let theirs = format!("theirs{round}");
        open.elsewhere(|bot| {
            bot["steps"][0]["at"] = theirs.as_str().into();
            bot["steps"][1]["at"] = theirs.as_str().into();
        });
        expect(&dialog).to_be_visible().await.unwrap();
        let shown = dialog.text_content().await.unwrap().unwrap();
        assert!(
            shown.contains("mine[") && shown.contains(&theirs),
            "{shown}"
        );
        // It has to be answered, and nothing is written until then.
        open.press(&["Escape", "Escape"]).await;
        expect(&dialog).to_be_visible().await.unwrap();
        // Even when the file changes again.
        let latest = format!("latest{round}");
        open.elsewhere(|bot| bot["steps"][0]["at"] = latest.as_str().into());
        expect(&dialog).to_contain_text(&latest).await.unwrap();
        let value = if mine { "mine" } else { "theirs" };
        open.tab
            .locator(&format!("#conflicts [value={value}]"))
            .click()
            .await
            .unwrap();
        open.tab.locator("#conflicts button").click().await.unwrap();
        expect(&dialog).to_be_hidden().await.unwrap();
        if mine {
            open.shows("a", "mine[").await;
            open.has("#saved", "Not saved: 1 problem").await;
            let source = std::fs::read_to_string(&open.file).unwrap();
            assert!(source.contains(&latest) && !source.contains("mine"));
            open.set("in:steps[0].at", "mine").await;
            assert_eq!(open.saved().await["steps"][0]["at"], "mine");
        } else {
            open.shows("a", &latest).await;
        }
        open.shows("b", &theirs).await;
        open.has("#saved", "Saved").await;
    }
    open.end().await;
}

/// The other side may take its change back while the person is asked.
#[tokio::test(flavor = "multi_thread")]
async fn edt_2_a_conflict_can_go_away_on_its_own() {
    let open = start("settled").await;
    let dialog = open.tab.locator("#conflicts");
    open.select("a").await;
    open.set("in:steps[0].at", "mine[").await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.elsewhere(|bot| bot["steps"][0]["at"] = "theirs".into());
    expect(&dialog).to_be_visible().await.unwrap();
    open.elsewhere(|bot| bot["steps"][0]["at"] = "a".into());
    expect(&dialog).to_be_hidden().await.unwrap();
    open.set("in:steps[0].at", "mine").await;
    assert_eq!(open.saved().await["steps"][0]["at"], "mine");
    open.end().await;
}

/// A step that one side deleted and the other changed is not lost unseen, and neither are two
/// different orders.
#[tokio::test(flavor = "multi_thread")]
async fn edt_2_the_person_chooses_between_lists_of_steps() {
    let open = start("order").await;
    let dialog = open.tab.locator("#conflicts");
    open.select("d").await;
    open.set("in:steps[2].steps[1].at", "d[").await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.elsewhere(|bot| {
        bot["steps"].as_array_mut().unwrap().remove(2);
        bot["steps"][0]["at"] = "new".into();
    });
    expect(&dialog).to_be_visible().await.unwrap();
    expect(&dialog)
        .to_contain_text("d (changed)")
        .await
        .unwrap();
    open.tab
        .locator("#conflicts [value=mine]")
        .click()
        .await
        .unwrap();
    open.tab.locator("#conflicts button").click().await.unwrap();
    // The change that both can have is there too.
    open.shows("a", "new").await;
    open.set("in:steps[2].steps[1].at", "d[y]").await;
    let each = json!({ "id": "loop", "do": "each", "at": "li", "steps": [click("c", "c"), click("d", "d[y]")] });
    assert_eq!(
        open.saved().await["steps"],
        json!([click("a", "new"), click("b", "b"), each])
    );
    open.end().await;
}

/// The news of the other change comes while the page's own is on its way.
#[tokio::test(flavor = "multi_thread")]
async fn edt_2_a_change_that_crosses_another_is_sent_again() {
    let open = start("cross").await;
    let slow = "(() => { const send = WebSocket.prototype.send; WebSocket.prototype.send = function (data) { setTimeout(() => send.call(this, data), 800); }; })()";
    open.tab.evaluate::<Value>(slow).await.unwrap();
    open.select("a").await;
    open.set("in:steps[0].at", "mine").await;
    open.elsewhere(|bot| bot["steps"][1]["at"] = "theirs".into());
    let mut expected = steps();
    expected[0]["at"] = "mine".into();
    expected[1]["at"] = "theirs".into();
    open.file_has(expected).await;
    open.has("#saved", "Saved").await;
    open.end().await;
}

/// The page's change and one elsewhere at the same moment.
#[tokio::test(flavor = "multi_thread")]
async fn edt_2_changes_at_the_same_moment_are_both_kept() {
    let open = start("race").await;
    open.select("a").await;
    for i in 0..15 {
        let (mine, theirs) = (format!("mine{i}"), format!("theirs{i}"));
        open.elsewhere(|bot| bot["steps"][1]["at"] = theirs.as_str().into());
        tokio::time::sleep(Duration::from_millis(i * 23 % 330)).await;
        open.set("in:steps[0].at", &mine).await;
        let mut expected = steps();
        expected[0]["at"] = mine.into();
        expected[1]["at"] = theirs.into();
        open.file_has(expected).await;
        open.has("#problem", "").await;
    }
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_2_a_file_that_is_no_bot_is_not_overwritten_unasked() {
    let open = start("broken").await;
    let outside = open.tab.locator("#outside");
    open.select("a").await;
    std::fs::write(&open.file, "{ \"rado\": 1, ").unwrap();
    open.set("in:steps[0].at", "mine").await;
    expect(&outside)
        .to_contain_text("no valid bot now")
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&open.file).unwrap(),
        "{ \"rado\": 1, "
    );
    // Mended elsewhere, and what was not saved comes in too.
    let mut there = steps();
    there[1]["at"] = "mended".into();
    std::fs::write(&open.file, bot(there.clone()).to_string()).unwrap();
    expect(&outside).to_be_hidden().await.unwrap();
    there[0]["at"] = "mine".into();
    open.file_has(there.clone()).await;

    // Gone, and written again when the person says so.
    std::fs::remove_file(&open.file).unwrap();
    expect(&outside).to_contain_text("is gone").await.unwrap();
    open.set("in:steps[0].at", "again").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!open.file.exists());
    open.tab.locator("#outside button").click().await.unwrap();
    expect(&outside).to_be_hidden().await.unwrap();
    there[0]["at"] = "again".into();
    open.file_has(there).await;
    open.has("#saved", "Saved").await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_2_changes_are_undone_and_redone() {
    let open = start("undo").await;
    open.select("a").await;
    open.set("in:steps[0].at", "one").await;
    open.set("in:steps[0].at", "two").await;
    open.select("loop").await;
    open.press(&["Delete"]).await;
    open.has("#tree [aria-selected=true] .id", "b").await;
    // One made before this is saved would be of another version.
    open.saved().await;
    // Somebody else's change is no part of it.
    let mut expected = steps();
    expected[1]["at"] = "theirs".into();
    open.elsewhere(|bot| bot["steps"][1]["at"] = "theirs".into());
    open.shows("b", "theirs").await;
    open.press(&["Control+z"]).await;
    open.has("#tree [aria-selected=true] .id", "loop").await;
    expected[0]["at"] = "two".into();
    assert_eq!(open.saved().await["steps"], expected);
    open.press(&["Control+z", "Control+z", "Control+z"]).await;
    expected[0]["at"] = "a".into();
    assert_eq!(open.saved().await["steps"], expected);
    open.press(&["Control+Shift+z"]).await;
    open.tab.locator("[data-act=redo]").click().await.unwrap();
    expected[0]["at"] = "two".into();
    assert_eq!(open.saved().await["steps"], expected);

    // What is being typed is for the browser to undo.
    open.select("a").await;
    open.tab
        .locator("[id='in:steps[0].at']")
        .click()
        .await
        .unwrap();
    open.write(" typed").await;
    open.press(&["Control+z"]).await;
    let field = open.tab.locator("[id='in:steps[0].at']");
    expect(&field).to_have_value("two").await.unwrap();
    assert_eq!(open.saved().await["steps"], expected);

    // Not when that would undo somebody else's change.
    open.elsewhere(|bot| bot["steps"][0]["at"] = "theirs".into());
    open.shows("a", "theirs").await;
    open.tab.locator("[data-act=undo]").click().await.unwrap();
    open.has("#problem", "This cannot be undone: step a changed since.")
        .await;
    open.shows("a", "theirs").await;
    open.end().await;
}
