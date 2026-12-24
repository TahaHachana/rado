//! Editing a bot in the editor's page (EDT-3, EDT-8).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::expect;
use open::Open;
use rado_bot::{Action, KeyDef, Shape, StepCommon};
use serde_json::{Value, json};

const IDLE: Duration = Duration::from_secs(60);

/// Applies every control in the form as it is, and returns how many there were.
const APPLY_ALL: &str = "(() => {
    const controls = () => document.querySelectorAll('#form :is(input, select, textarea)');
    let i = 0;
    for (; i < controls().length; i++) controls()[i].dispatchEvent(new Event('change'));
    return i;
})()";

fn goto() -> Value {
    json!({ "id": "open", "do": "goto", "url": "https://example.com" })
}

/// A bot that uses what the examples do not.
fn unusual() -> Value {
    json!({
        "rado": 1, "name": "unusual\nname",
        "inputs": {
            "tags": { "type": "list", "items": { "type": "string" }, "default": ["a", "5"] },
            "five": { "type": "string", "default": "5", "required": true },
            "key": { "type": "string", "secret": true },
        },
        "output": {
            "my field": { "type": "object", "fields": { "a": { "type": "list", "items": { "type": "object", "fields": { "b": { "type": "url" } } } } } },
            "text": { "type": "string" },
        },
        "settings": {
            "viewport": { "width": 800 }, "headers": { "X-A": "${input.five}", "": "" }, "timeout": 0,
            "block": { "types": ["font", "image"] }, "initScript": "a\n  b", "proxy": "",
        },
        "steps": [
            { "id": "a", "do": "set", "note": "", "retry": 2, "timeout": 0,
              "fields": { "text": "5", "my field": { "a": [null, 5, "x\n"] } }, "vars": { "n": 5, "t": "true", "b": true, "z": null } },
            { "id": "b", "do": "extract", "fields": { "text": { "at": ["a", " b "], "get": "attr:title", "optional": true, "clean": [
                "trim", { "replace": ["a", ""] }, { "number": "," }, { "round": 0 }, { "date": "%d" }, { "suffix": " " } ] } } },
            { "id": "c", "do": "if", "when": { "all": [ { "not": { "exists": ["a", "b"] } }, { "equals": [5, "5"] }, { "matches": ["${row.text}", "^\\d"] }, { "any": [{ "js": "1" }] } ] },
              "steps": [], "else": [{ "id": "d", "do": "check", "at": "a", "checked": "${input.five}" }, { "id": "e", "do": "check", "at": "a", "checked": false }] },
            { "id": "f", "do": "each", "at": "x", "skip": "${var.n}", "max": 5, "onError": "continue", "steps": [{ "id": "g", "do": "wait", "ms": 0 }] },
            { "id": "h", "do": "try", "any": [[], [{ "id": "i", "do": "fail", "message": "" }], []] },
            { "id": "j", "do": "scroll", "until": "end", "pause": "${var.n}" },
        ],
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_3_forms_leave_a_bot_as_it_is() {
    let mut bots = vec![("unusual".to_owned(), unusual())];
    let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    for file in std::fs::read_dir(examples).unwrap() {
        let path = file.unwrap().path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let bot = std::fs::read_to_string(&path).unwrap();
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            bots.push((name, serde_json::from_str(&bot).unwrap()));
        }
    }
    assert!(bots.len() > 5);
    let runs = bots.into_iter().map(|(name, bot)| async move {
        let open = Open::new(&format!("all-{name}"), Some(bot), IDLE).await;
        let before = std::fs::read_to_string(&open.file).unwrap();
        let items = open.tab.locator("#tree > *");
        expect(&items).not().to_have_count(0).await.unwrap();
        let count = items.count().await.unwrap();
        for i in 0..count {
            let click = format!("document.querySelectorAll('#tree > *')[{i}].click()");
            open.tab.evaluate::<Value>(&click).await.unwrap();
            let applied: usize = open.tab.evaluate(APPLY_ALL).await.unwrap();
            let form = open.tab.locator("#form").text_content().await.unwrap();
            assert!(applied > 0 || form.unwrap().contains("Add"), "{name} {i}");
            open.saved().await;
            let after = std::fs::read_to_string(&open.file).unwrap();
            assert_eq!(after, before, "{name}, row {i}");
        }
        open.stop.notify_one();
        open.ended().await;
    });
    futures::future::join_all(runs).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_3_every_key_of_every_step_type_has_a_control() {
    let bot = json!({ "rado": 1, "name": "a", "steps": [goto()] });
    let open = Open::new("keys", Some(bot), IDLE).await;
    open.has("#saved", "Saved").await;
    let is_steps = |key: &KeyDef| match &key.shape {
        Shape::List(item) => matches!(**item, Shape::Step),
        _ => false,
    };
    for def in Action::defs() {
        open.select("Settings").await;
        open.tab
            .evaluate::<Value>("document.querySelector('#tree [aria-selected=true]').focus()")
            .await
            .unwrap();
        open.press(&["+"]).await;
        open.write(def.name).await;
        open.press(&["Enter"]).await;
        open.has("#form h2", def.name).await;
        let common = StepCommon::def().keys;
        for key in def.keys.iter().chain(&common).filter(|key| !is_steps(key)) {
            let control = format!(
                "#form .field[data-path$='.{}'] :is(input, select, textarea, button)",
                key.name
            );
            let count = open.tab.locator(&control).count().await.unwrap();
            assert!(count > 0, "{} {}", def.name, key.name);
        }
        let help = open
            .tab
            .locator("#form")
            .text_content()
            .await
            .unwrap()
            .unwrap();
        for key in &def.keys {
            assert!(
                is_steps(key) || help.contains(&key.help),
                "{} {}",
                def.name,
                key.name
            );
        }
    }
    open.stop.notify_one();
    open.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_3_a_bot_is_built_with_the_keyboard() {
    let bot = json!({ "rado": 1, "name": "a", "output": { "name": { "type": "string" } }, "steps": [goto()] });
    let open = Open::new("keyboard", Some(bot), IDLE).await;
    open.has("#saved", "Saved").await;
    open.tab
        .evaluate::<Value>("document.querySelector('#tree [aria-selected=true]').focus()")
        .await
        .unwrap();
    // A loop, whose selector is asked for at once.
    open.press(&["+"]).await;
    open.write("each").await;
    open.press(&["Enter"]).await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.write("li").await;
    open.press(&["Enter"]).await;
    open.has("#saved", "Saved").await;
    // Its first step, and one after that.
    open.press(&["Escape", "ArrowDown", "Insert"]).await;
    open.write("emit").await;
    open.press(&["Enter", "Escape", "+"]).await;
    open.write("reload").await;
    open.press(&["Enter", "Escape", "Alt+ArrowUp"]).await;
    let bot = open.saved().await;
    let emit = json!({ "id": "emit", "do": "emit" });
    let reload = json!({ "id": "reload", "do": "reload" });
    let each = |steps: Value| json!({ "id": "each", "do": "each", "at": "li", "steps": steps });
    assert_eq!(bot["steps"], json!([goto(), each(json!([reload, emit]))]));
    // Out, back in, a copy, and another name for it.
    open.press(&["Alt+ArrowLeft"]).await;
    assert_eq!(
        open.saved().await["steps"],
        json!([goto(), each(json!([emit])), reload])
    );
    open.press(&["Alt+ArrowRight", "Control+d", "F2", "Control+a"])
        .await;
    open.write("again").await;
    open.press(&["Enter", "Escape"]).await;
    let again = json!({ "id": "again", "do": "reload" });
    assert_eq!(
        open.saved().await["steps"],
        json!([goto(), each(json!([emit, reload, again]))])
    );
    // The loop with all in it, whose copy has ids of its own. Then the first is gone.
    open.press(&["ArrowLeft", "Control+d", "ArrowUp"]).await;
    open.has("#tree [aria-selected=true] .id", "again").await;
    open.press(&["ArrowLeft", "Delete"]).await;
    let copied = json!({ "id": "each-2", "do": "each", "at": "li", "steps": [
        { "id": "emit-2", "do": "emit" }, { "id": "reload-2", "do": "reload" }, { "id": "again-2", "do": "reload" } ] });
    assert_eq!(open.saved().await["steps"], json!([goto(), copied]));
    // An id that is taken is refused.
    open.press(&["F2", "Control+a"]).await;
    open.write("open").await;
    open.press(&["Enter"]).await;
    open.has("#problem", "There is a step open already").await;
    assert_eq!(open.saved().await["steps"], json!([goto(), copied]));
    open.stop.notify_one();
    open.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_3_steps_move_between_the_lists_of_a_step() {
    let stop = |id: &str| json!({ "id": id, "do": "stop" });
    let either = |steps: Value, other: Value| json!({ "id": "if", "do": "if", "when": { "exists": "a" }, "steps": steps, "else": other });
    let bot = json!({ "rado": 1, "name": "a", "steps": [
        either(json!([stop("a")]), json!([stop("b")])),
        { "id": "try", "do": "try", "any": [[stop("c")], []] },
    ] });
    let open = Open::new("lists", Some(bot), IDLE).await;
    open.has("#saved", "Saved").await;
    open.select("a").await;
    open.press(&["Alt+ArrowDown"]).await;
    let bot = open.saved().await;
    assert_eq!(
        bot["steps"][0],
        either(json!([]), json!([stop("a"), stop("b")]))
    );
    open.press(&[
        "Alt+ArrowDown",
        "Alt+ArrowDown",
        "Alt+ArrowUp",
        "Alt+ArrowUp",
    ])
    .await;
    let mut only = either(json!([stop("a")]), json!([stop("b")]));
    assert_eq!(open.saved().await["steps"][0], only);
    open.select("b").await;
    open.press(&["Delete"]).await;
    only.as_object_mut().unwrap().remove("else");
    assert_eq!(open.saved().await["steps"][0], only);

    // Alternatives are added in the form, and empty ones are deleted like steps.
    open.select("c").await;
    open.press(&["Alt+ArrowDown"]).await;
    assert_eq!(
        open.saved().await["steps"][1]["any"],
        json!([[], [stop("c")]])
    );
    open.press(&["ArrowUp", "Delete"]).await;
    open.has("#tree [aria-selected=true] .id", "try").await;
    assert_eq!(open.saved().await["steps"][1]["any"], json!([[stop("c")]]));
    open.tab
        .locator("#form button[title='Add an alternative']")
        .first()
        .click()
        .await
        .unwrap();
    assert_eq!(
        open.saved().await["steps"][1]["any"],
        json!([[stop("c")], []])
    );
    open.stop.notify_one();
    open.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_3_renaming_changes_the_references() {
    let bot = json!({
        "rado": 1, "name": "a",
        "inputs": { "city": { "type": "string" }, "cityName": { "type": "string" } },
        "output": {
            "title": { "type": "string" },
            "books": { "type": "list", "items": { "type": "object", "fields": { "title": { "type": "string" } } } },
        },
        "settings": { "locale": "${input.city}" },
        "steps": [
            { "id": "open", "do": "goto", "url": "https://${input.city}/$${input.city}/${input.cityName}" },
            { "id": "js", "do": "js", "code": "return input.city + input.cityName + my.input.city + row.title", "to": "row.title" },
            { "id": "books", "do": "each", "at": "li", "into": "books", "steps": [
                { "id": "title", "do": "extract", "fields": { "title": {} } },
                { "id": "more", "do": "goto", "url": "${row.title}" } ] },
            { "id": "last", "do": "set", "fields": { "title": "${row.title}" } },
        ],
    });
    let open = Open::new("rename", Some(bot.clone()), IDLE).await;
    open.has("#saved", "Saved").await;
    open.select("Inputs").await;
    open.set("name:inputs.city", "town").await;
    let mut expected = bot;
    let edit = |json: &mut Value, from: &str, to: &str| {
        *json = json.as_str().unwrap().replacen(from, to, 1).into();
    };
    expected["inputs"] = json!({ "town": { "type": "string" }, "cityName": { "type": "string" } });
    expected["settings"]["locale"] = "${input.town}".into();
    edit(&mut expected["steps"][0]["url"], "input.city", "input.town");
    edit(
        &mut expected["steps"][1]["code"],
        "input.city",
        "input.town",
    );
    assert_eq!(open.saved().await, expected);

    // In the list, and only there.
    open.select("Output").await;
    open.set("name:output.books.items.fields.title", "name")
        .await;
    let books = "books";
    expected["output"][books]["items"]["fields"] = json!({ "name": { "type": "string" } });
    expected["steps"][2]["steps"][0]["fields"] = json!({ "name": {} });
    expected["steps"][2]["steps"][1]["url"] = "${row.name}".into();
    assert_eq!(open.saved().await, expected);

    // Elsewhere, and only there.
    open.set("name:output.title", "head").await;
    expected["output"] =
        json!({ "head": { "type": "string" }, "books": expected["output"][books] });
    edit(&mut expected["steps"][1]["code"], "row.title", "row.head");
    expected["steps"][1]["to"] = "row.head".into();
    expected["steps"][3]["fields"] = json!({ "head": "${row.head}" });
    assert_eq!(open.saved().await, expected);
    open.set("name:output.books", "items").await;
    assert_eq!(open.saved().await["steps"][2]["into"], "items");
    // One that is taken is refused.
    open.set("name:output.items", "head").await;
    open.has("#problem", "There is a head already").await;
    assert!(open.saved().await["output"]["items"].is_object());
    open.stop.notify_one();
    open.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_2_nothing_is_written_until_the_bot_is_valid() {
    let bot = json!({ "rado": 1, "name": "a", "steps": [
        goto(), { "id": "items", "do": "each", "at": "li", "steps": [{ "id": "go", "do": "click", "at": "a" }] } ] });
    let open = Open::new("invalid", Some(bot.clone()), IDLE).await;
    open.has("#saved", "Saved").await;
    open.select("go").await;
    open.set("in:steps[1].steps[0].at", "a[").await;
    open.set("in:steps[1].steps[0].retry", "two").await;
    open.has("#saved", "Not saved: 2 problems").await;
    let wrong = open
        .tab
        .locator("#form [data-path='steps[1].steps[0].at'] .wrong-here");
    expect(&wrong).to_be_visible().await.unwrap();
    // The steps around it say so too, and the list leads there.
    expect(&open.tab.locator("#tree .wrong"))
        .to_have_count(2)
        .await
        .unwrap();
    open.select("open").await;
    open.tab
        .locator("#problems button")
        .first()
        .click()
        .await
        .unwrap();
    open.has("#tree [aria-selected=true] .id", "go").await;
    let source = std::fs::read_to_string(&open.file).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&source).unwrap(), bot);

    open.set("in:steps[1].steps[0].at", "a[href]").await;
    open.set("in:steps[1].steps[0].retry", "2").await;
    let saved = open.saved().await;
    assert_eq!(
        saved["steps"][1]["steps"][0],
        json!({ "id": "go", "do": "click", "at": "a[href]", "retry": 2 })
    );
    expect(&open.tab.locator(".wrong, .wrong-here, [aria-invalid=true]"))
        .to_have_count(0)
        .await
        .unwrap();

    // As JSON.
    open.tab.locator("#as-json").click().await.unwrap();
    open.tab.locator("#json").fill("{ \"id\": ").await.unwrap();
    open.tab.locator("text=Apply").click().await.unwrap();
    expect(&open.tab.locator("#problem"))
        .to_contain_text("That is not a step")
        .await
        .unwrap();
    open.tab
        .locator("#json")
        .fill(r#"{ "id": "new", "do": "reload" }"#)
        .await
        .unwrap();
    open.tab.locator("text=Apply").click().await.unwrap();
    open.has("#tree [aria-selected=true] .id", "new").await;
    let saved = open.saved().await;
    assert_eq!(
        saved["steps"][1]["steps"],
        json!([{ "id": "new", "do": "reload" }])
    );
    open.stop.notify_one();
    open.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_10_a_change_shows_at_once_with_300_steps() {
    let steps = (0..60).map(|i| {
        let inner = (0..4).map(|j| json!({ "id": format!("s{i}-{j}"), "do": "extract", "fields": { "a": { "at": "b" } } }));
        json!({ "id": format!("s{i}"), "do": "each", "at": "li", "steps": inner.collect::<Vec<_>>() })
    });
    let bot = json!({ "rado": 1, "name": "a", "output": { "a": { "type": "string" } }, "steps": steps.collect::<Vec<_>>() });
    let open = Open::new("large", Some(bot), IDLE).await;
    open.has("#saved", "Saved").await;
    open.select("s30-2").await;
    // Until it is drawn. The best of several, since other tests run meanwhile.
    let script = "(async () => {
        const times = [];
        for (let i = 0; i < 8; i++) {
            await new Promise(requestAnimationFrame);
            const start = performance.now();
            document.querySelector(i % 2 ? '[data-act=copy]' : '[data-act=up]').click();
            document.querySelector('#tree').getBoundingClientRect();
            times.push(performance.now() - start);
        }
        return Math.min(...times);
    })()";
    let time: f64 = open.tab.evaluate(script).await.unwrap();
    assert!(time < 100.0, "{time} ms");
    println!("a change takes {time} ms");
    open.saved().await;
    open.stop.notify_one();
    open.ended().await;
}

/// Rows of nulls came from this, and nothing said why.
#[tokio::test(flavor = "multi_thread")]
async fn val_4_an_early_emit_is_warned_of_until_it_is_moved() {
    let bot = json!({ "rado": 1, "name": "early", "output": { "t": { "type": "string" } }, "steps": [
        { "id": "all", "do": "each", "at": "li", "steps": [
            { "id": "out", "do": "emit" },
            { "id": "read", "do": "extract", "fields": { "t": {} } },
        ] },
    ] });
    let open = Open::new("early", Some(bot), IDLE).await;
    let warning = "out: the row is output before \"t\" is put in it; move this step after \"read\"";
    open.has("#problems .warning", warning).await;
    open.tab
        .locator("#problems .warning")
        .click()
        .await
        .unwrap();
    open.has("#tree [aria-selected=true] .id", "out").await;
    open.tab.locator("[data-act=down]").click().await.unwrap();
    expect(&open.tab.locator("#problems li"))
        .to_have_count(0)
        .await
        .unwrap();
    // It is valid either way.
    assert_eq!(open.saved().await["steps"][0]["steps"][1]["id"], "out");
    open.tab.locator("[data-act=up]").click().await.unwrap();
    open.has("#problems .warning", warning).await;
    open.has("#saved", "Saved").await;
    open.stop.notify_one();
    open.ended().await;
}

/// A person made fields in one place and missed them in the other.
#[tokio::test(flavor = "multi_thread")]
async fn edt_3_fields_of_steps_and_of_the_output_are_the_same() {
    let bot = json!({ "rado": 1, "name": "fields", "steps": [
        { "id": "read", "do": "extract", "fields": {} },
        { "id": "all", "do": "each", "at": "li", "steps": [{ "id": "inner", "do": "set", "fields": {} }] },
        { "id": "out", "do": "emit" },
    ] });
    let open = Open::new("fields", Some(bot), IDLE).await;
    let click = async |selector: &str| open.tab.locator(selector).first().click().await.unwrap();
    let output = async || open.saved().await["output"].clone();
    let string = json!({ "type": "string" });

    // One that is made in a step is in the output, also under its new name.
    open.select("read").await;
    click("#form [aria-label='Add to fields']").await;
    assert_eq!(output().await, json!({ "new": string }));
    open.set("name:steps[0].fields.new", "price").await;
    assert_eq!(output().await, json!({ "price": string }));
    // Its type fits how it is read, until somebody chooses one.
    click("[id='in:steps[0].fields.price.all']").await;
    let list = json!({ "type": "list", "items": string });
    assert_eq!(output().await, json!({ "price": list }));
    click("[id='in:steps[0].fields.price.all']").await;
    assert_eq!(output().await, json!({ "price": string }));
    open.select("Output").await;
    open.set("in:output.price.type", "datetime").await;
    open.select("read").await;
    open.set("in:steps[0].fields.price.get", "attr:href").await;
    assert_eq!(output().await, json!({ "price": { "type": "datetime" } }));

    // One that is made in the output can be chosen in a step.
    open.select("Output").await;
    open.has("#form .filled button", "read").await;
    click("#form [aria-label='Add to output']").await;
    open.set("name:output.new", "title").await;
    let filled = open.tab.locator("#form .filled").nth(1);
    expect(&filled)
        .to_have_text("No step fills it")
        .await
        .unwrap();
    click("#form .filled button").await;
    open.has("#tree [aria-selected=true] .id", "read").await;
    let choose = "(() => { const s = document.querySelector('#form .known'); const all = [...s.options].map(o => o.value); s.value = 'title'; s.dispatchEvent(new Event('change')); return all; })()";
    let offered: Vec<String> = open.tab.evaluate(choose).await.unwrap();
    assert_eq!(offered, ["", "title"]);
    let bot = open.saved().await;
    assert_eq!(
        bot["steps"][0]["fields"],
        json!({ "price": { "get": "attr:href" }, "title": {} })
    );

    // The items of a list have fields of their own.
    open.select("all").await;
    open.set("in:steps[1].into", "parts").await;
    open.select("inner").await;
    click("#form [aria-label='Add to fields']").await;
    open.set("name:steps[1].steps[0].fields.new", "size").await;
    let parts =
        json!({ "type": "list", "items": { "type": "object", "fields": { "size": string } } });
    assert_eq!(output().await["parts"], parts);

    // What is dropped from the output stays so, and is a problem while a step fills it.
    open.select("Output").await;
    click("#form [aria-label='Remove title']").await;
    let problem = open.tab.locator("#problems");
    expect(&problem).to_contain_text("title").await.unwrap();
    // One change, one undo.
    click("[data-act=undo]").await;
    assert_eq!(output().await["title"], string);
    open.stop.notify_one();
    open.ended().await;
}
