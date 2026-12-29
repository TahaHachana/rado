//! What the editor looks like (EDT-15).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::{expect, serve};
use open::Open;
use rado_bot::Action;
use serde_json::{Value, json};

const IDLE: Duration = Duration::from_secs(60);

/// What does not stand out enough from what is behind it (WCAG 2, AA): 4.5 for text, and 3 for icons
/// and for the edges of what can be typed in.
const FAINT: &str = "(() => {
    const pen = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
    const rgba = (color) => { pen.clearRect(0, 0, 1, 1); pen.fillStyle = color; pen.fillRect(0, 0, 1, 1); const [r, g, b, a] = pen.getImageData(0, 0, 1, 1).data; return [r, g, b, a / 255]; };
    const over = ([r, g, b, a], under) => [r, g, b].map((c, i) => c * a + under[i] * (1 - a));
    const behind = (e) => {
        const layers = [];
        for (; e; e = e.parentElement) { const c = rgba(getComputedStyle(e).backgroundColor); layers.unshift(c); }
        return layers.reduce((under, layer) => over(layer, under), [255, 255, 255]);
    };
    const light = (c) => { const [r, g, b] = c.map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
    const contrast = (a, b) => { const [x, y] = [light(a), light(b)].sort((x, y) => y - x); return (x + 0.05) / (y + 0.05); };
    const faint = new Set();
    let count = 0;
    const check = (what, e, color, back, least) => {
        count++;
        const is = contrast(over(rgba(color), back), back);
        if (is < least) faint.add(`${what} ${e.tagName}.${e.className?.baseVal ?? e.className}#${e.id} ${e.textContent.slice(0, 30)}: ${is.toFixed(2)}`);
    };
    for (const e of document.querySelectorAll('body *')) {
        if (!e.checkVisibility() || e.closest(':disabled, canvas, #site-keys, option')) continue;
        const style = getComputedStyle(e);
        const has = [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim());
        const typed = e.matches('input:not([type=checkbox], [type=radio]), textarea, select');
        if (has || typed) check('text', e, style.color, behind(e), 4.5);
        if (typed) check('edge', e, style.borderTopColor, behind(e.parentElement), 3);
        if (typed && e.placeholder) check('placeholder', e, getComputedStyle(e, '::placeholder').color, behind(e), 4.5);
        if (e.matches('.icon:not(:empty)')) check('icon', e, style.color, behind(e), 3);
    }
    return [count, [...faint]];
})()";

impl Open {
    async fn runs_until(&self, text: &str) {
        let state = self.tab.locator("#run-state");
        let state = expect(&state).with_timeout(Duration::from_secs(20));
        state.to_contain_text(text).await.unwrap();
    }

    async fn click(&self, selector: &str) {
        self.tab.locator(selector).click().await.unwrap();
    }

    /// The buttons of the run that show.
    async fn buttons(&self) -> String {
        let script = "[...document.querySelectorAll('#run-bar button')].filter((b) => b.checkVisibility()).map((b) => b.ariaLabel ?? b.textContent).join(', ')";
        self.tab.evaluate(script).await.unwrap()
    }

    /// Checks both looks, and leaves the one there was.
    async fn stands_out(&self, what: &str) {
        for _ in 0..2 {
            let look: String = self
                .tab
                .evaluate("document.getElementById('look').textContent")
                .await
                .unwrap();
            let (count, faint): (usize, Vec<String>) = self.tab.evaluate(FAINT).await.unwrap();
            assert!(count > 40, "{count}");
            assert!(faint.is_empty(), "{what}, not the {look}: {faint:#?}");
            let turn = "document.getElementById('look').click()";
            self.tab.evaluate::<Value>(turn).await.unwrap();
        }
    }

    async fn end(self) {
        self.stop.notify_one();
        self.ended().await;
    }
}

fn bot(url: &str) -> Value {
    let kinds = ["click", "scroll", "wait", "js"];
    let mut steps = vec![
        json!({ "id": "open", "do": "goto", "url": url }),
        json!({ "id": "all", "do": "each", "at": "li", "steps": [
            { "id": "maybe", "do": "extract", "fields": { "a": { "at": "em" } }, "timeout": 100, "onError": "continue" },
            { "id": "read", "do": "extract", "fields": { "a": { "at": "b" } }, "timeout": 100 },
            { "id": "out", "do": "emit" },
        ] }),
        json!({ "id": "when", "do": "if", "when": { "all": [{ "exists": "p" }, { "not": { "missing": "li" } }] }, "steps": [] }),
    ];
    steps.extend(kinds.map(|kind| match kind {
        "click" => json!({ "id": kind, "do": kind, "at": "a" }),
        "wait" => json!({ "id": kind, "do": kind, "ms": 5 }),
        "js" => json!({ "id": kind, "do": kind, "code": "return 1" }),
        _ => json!({ "id": kind, "do": kind, "until": "end" }),
    }));
    json!({ "rado": 1, "name": "looks", "output": { "a": { "type": "string" } }, "steps": steps })
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_15_both_looks_have_enough_contrast() {
    let page = "<ul><li><b>1</b></li><li><i>2</i></li></ul>";
    let url = serve(&[("/", 200, page)]).await;
    let open = Open::new("contrast", Some(bot(&url)), IDLE).await;
    open.has_chrome().await;
    open.stands_out("the list").await;
    let summary = "#tree > :nth-child(6) .summary";
    open.has(summary, "p exists and not: li is missing").await;
    open.click("#as-graph").await;
    open.start("").await;
    open.runs_until("Failed at read").await;
    open.stands_out("a failed step in the graph").await;
    for view in ["debug", "values", "log", "past"] {
        open.click(&format!("[data-view={view}]")).await;
        open.stands_out(view).await;
    }
    open.click("#as-graph").await;
    open.click("[data-command=stop]").await;
    expect(&open.tab.locator("#again"))
        .to_be_hidden()
        .await
        .unwrap();
    open.stands_out("a failed run in the list").await;
    open.click("[data-view=rows]").await;
    open.select("Output").await;
    open.stands_out("the output").await;
    open.select("open").await;
    open.click("#form .more summary").await;
    open.set("in:steps[0].timeout", "soon").await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.stands_out("a problem").await;
    open.act("add").await;
    open.stands_out("the step types").await;
    open.press(&["Escape"]).await;
    open.click("#tree [aria-selected=true] > .menu").await;
    open.stands_out("the menu of a step").await;
    open.press(&["Escape"]).await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_15_forms_are_short_and_the_bar_shows_what_can_be_done() {
    let page = "<ul><li><b>1</b></li><li><i>2</i></li></ul>";
    let url = serve(&[("/", 200, page)]).await;
    let open = Open::new("short", Some(bot(&url)), IDLE).await;
    open.has_chrome().await;
    let fields = "[...document.querySelectorAll('#form .field > :is(label, .label)')].filter((e) => e.checkVisibility()).map((e) => e.textContent).join(', ')";
    open.select("click").await;
    assert_eq!(open.tab.evaluate::<String>(fields).await.unwrap(), "id, at");
    // What is set shows, and what is wrong is never folded away.
    open.select("maybe").await;
    let shown: String = open.tab.evaluate(fields).await.unwrap();
    assert!(shown.ends_with("onError, timeout"), "{shown}");
    let more = open.tab.locator("#form > .more");
    expect(&more).to_have_count(1).await.unwrap();
    open.click("#form > .more > summary").await;
    open.set("in:steps[1].steps[0].retry", "x").await;
    open.has("#saved", "Not saved: 1 problem").await;
    open.select("open").await;
    open.click("#problems button").await;
    let focused = "document.activeElement.id";
    let focused: String = open.tab.evaluate(focused).await.unwrap();
    assert_eq!(focused, "in:steps[1].steps[0].retry");
    open.set("in:steps[1].steps[0].retry", "").await;
    open.saved().await;

    assert_eq!(open.buttons().await, "Run, Run to selected, Start paused");
    open.start("paused").await;
    open.runs_until("Paused before open").await;
    let paused = "Continue, Step, Over, Out, Stop, Pick, Run again, Other ways to run again";
    assert_eq!(open.buttons().await, paused);
    // The keyboard stays where it is, as steps go by.
    open.tab
        .locator("[data-command=step]")
        .focus()
        .await
        .unwrap();
    for place in ["all", "maybe in all[0]"] {
        open.press(&["Enter"]).await;
        open.runs_until(&format!("Paused before {place}")).await;
        let command = "document.activeElement.dataset.command";
        let command: String = open.tab.evaluate(command).await.unwrap();
        assert_eq!(command, "step");
    }
    open.click("[data-command=continue]").await;
    open.runs_until("Failed at read").await;
    let failed =
        "Continue, Retry, Skip, Step, Over, Out, Stop, Pick, Run again, Other ways to run again";
    assert_eq!(open.buttons().await, failed);
    open.click("#again").await;
    expect(&open.tab.locator("[data-start=to]"))
        .to_be_visible()
        .await
        .unwrap();
    open.press(&["Escape"]).await;
    open.click("[data-command=stop]").await;
    // The text is the same as before, but the menu goes.
    expect(&open.tab.locator("#again"))
        .to_be_hidden()
        .await
        .unwrap();
    assert_eq!(open.buttons().await, "Run, Run to selected, Start paused");
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_15_the_keyboard_comes_back_after_a_slow_step() {
    let url = serve(&[("/", 200, "<p>1</p>")]).await;
    let slow = |id: &str| json!({ "id": id, "do": "wait", "ms": 1000 });
    let bot = json!({ "rado": 1, "name": "slow", "steps": [
        { "id": "open", "do": "goto", "url": url },
        slow("first"),
        { "id": "when", "do": "if", "when": { "exists": "p" }, "steps": [slow("inner"), slow("last")] },
        slow("second"),
        slow("third"),
        slow("fourth"),
        slow("fifth"),
    ] });
    let open = Open::new("slow", Some(bot), IDLE).await;
    open.has_chrome().await;
    open.start("paused").await;
    open.runs_until("Paused before open").await;
    let focused = "document.activeElement.dataset.command ?? document.activeElement.id";
    let focused = async || open.tab.evaluate::<String>(focused).await.unwrap();
    let focus = async |selector: &str| open.tab.locator(selector).focus().await.unwrap();
    let pause = open.tab.locator("[data-command=pause]");
    for (command, is_slow, place) in [
        ("step", false, "first"),
        ("step", true, "when"),
        ("step", false, "inner"),
        ("out", true, "second"),
        ("over", true, "third"),
    ] {
        focus(&format!("[data-command={command}]")).await;
        open.press(&["Enter"]).await;
        if is_slow {
            expect(&pause).to_be_visible().await.unwrap();
            assert_eq!(focused().await, "pause");
        }
        open.runs_until(&format!("Paused before {place}")).await;
        assert_eq!(focused().await, command);
    }
    // Who goes elsewhere meanwhile stays there, also before the bar changes.
    focus("[data-command=step]").await;
    open.press(&["Enter"]).await;
    expect(&pause).to_be_visible().await.unwrap();
    focus("[data-command=stop]").await;
    open.runs_until("Paused before fourth").await;
    assert_eq!(focused().await, "stop");
    focus("[data-command=step]").await;
    open.press(&["Enter"]).await;
    let leave = "new Promise((go) => { const look = () => document.querySelector('[data-command=step]').disabled ? go(document.getElementById('look').focus()) : setTimeout(look, 5); look(); })";
    open.tab.evaluate::<Value>(leave).await.unwrap();
    expect(&pause).to_be_visible().await.unwrap();
    assert_eq!(focused().await, "look");
    open.runs_until("Paused before fifth").await;
    assert_eq!(focused().await, "look");
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_15_every_step_type_has_its_own_icon() {
    let open = Open::new(
        "icons",
        Some(json!({ "rado": 1, "name": "a", "steps": [] })),
        IDLE,
    )
    .await;
    open.act("add").await;
    let script = "[...document.querySelectorAll('#type-list button')].map((b) => [b.querySelector('code').textContent, b.querySelector('path').getAttribute('d'), b.querySelector('.kind').textContent])";
    let types: Vec<(String, String, String)> = open.tab.evaluate(script).await.unwrap();
    assert_eq!(types.len(), Action::defs().len());
    let mut drawings: Vec<_> = types.iter().map(|(_, drawing, _)| drawing).collect();
    drawings.sort();
    drawings.dedup();
    assert_eq!(drawings.len(), types.len());
    // That is what a type without one has.
    assert!(!drawings.iter().any(|drawing| *drawing == "M7 8h2"));
    assert!(types.iter().all(|(_, _, kind)| !kind.is_empty()));
    open.press(&["Escape"]).await;
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_17_a_step_has_a_menu_and_the_bot_has_tabs() {
    let url = serve(&[("/", 200, "<ul><li><b>1</b></li></ul>")]).await;
    let open = Open::new("menu", Some(bot(&url)), IDLE).await;
    open.has_chrome().await;
    let menu = open.tab.locator("#step-menu");
    let is_shown = async |is: bool| {
        let menu = expect(&menu);
        if is {
            menu.to_be_visible().await.unwrap();
        } else {
            menu.to_be_hidden().await.unwrap();
        }
    };
    // A right click selects the step too, and the menu stays when the button is let go.
    for graph in [false, true] {
        if graph {
            open.click("#as-graph").await;
        }
        open.select("open").await;
        let at = "(() => { const b = [...document.querySelectorAll('#tree > *')].find((e) => e.querySelector('.id').textContent === 'all').getBoundingClientRect(); return [b.left + 60, b.top + b.height / 2]; })()";
        let (x, y): (f64, f64) = open.tab.evaluate(at).await.unwrap();
        let mouse = open.tab.mouse();
        mouse.move_to(x, y, 1).await.unwrap();
        let right = rado_cdp::ClickOptions {
            button: rado_cdp::MouseButton::Right,
            ..Default::default()
        };
        mouse.down(right).await.unwrap();
        mouse.up(right).await.unwrap();
        is_shown(true).await;
        open.has("#tree [aria-selected=true] .id", "all").await;
        let is_whole = "(() => { const b = document.getElementById('step-menu').getBoundingClientRect(); return b.top >= 0 && b.left >= 0 && b.right <= innerWidth && b.bottom <= innerHeight; })()";
        assert!(open.tab.evaluate::<bool>(is_whole).await.unwrap());
        // A click elsewhere closes it.
        open.click("#name").await;
        is_shown(false).await;
    }
    open.click("#as-graph").await;

    // With the keyboard, which goes back to the step.
    open.select("wait").await;
    open.press(&["Shift+F10"]).await;
    is_shown(true).await;
    open.press(&["End"]).await;
    let chosen = "document.activeElement.dataset.act ?? document.activeElement.querySelector('.id').textContent";
    let focus = async || open.tab.evaluate::<String>(chosen).await.unwrap();
    assert_eq!(focus().await, "remove");
    open.press(&["ArrowDown"]).await;
    assert_eq!(focus().await, "add");
    open.press(&["Escape"]).await;
    is_shown(false).await;
    assert_eq!(focus().await, "wait");
    open.act("break").await;
    open.has("#tree [aria-selected=true] .break", "●").await;
    open.select("all").await;
    open.act("here").await;
    open.runs_until("Paused before all").await;
    open.click("[data-command=stop]").await;

    // The parts of the bot are beside the step, which stays selected.
    open.select("Output").await;
    let field = open.tab.locator("[id='name:output.a']");
    expect(&field).to_be_visible().await.unwrap();
    open.has("#tree [aria-selected=true] .id", "all").await;
    open.set("name:output.a", "b").await;
    // Undoing shows where that was changed.
    open.click("[data-form=step]").await;
    open.has("#form h2", "each").await;
    open.click("[data-act=undo]").await;
    expect(&field).to_be_visible().await.unwrap();
    open.tab
        .locator("[data-form='/output']")
        .focus()
        .await
        .unwrap();
    open.press(&["ArrowRight"]).await;
    let chosen = open.tab.locator("#forms [aria-selected=true]");
    expect(&chosen).to_have_text("Settings").await.unwrap();
    open.select("read").await;
    expect(&chosen).to_have_text("Step").await.unwrap();
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_17_a_button_adds_a_step() {
    let page = "<ul><li><b>1</b></li><li><i>2</i></li></ul>";
    let url = serve(&[("/", 200, page)]).await;
    let open = Open::new("add", Some(bot(&url)), IDLE).await;
    // It takes no line of its own in the bar. In a narrow graph, only the lines have a + for it.
    let bar = "(() => { const [bar, tools, add] = ['bar', 'toolbar', 'add-step'].map((id) => document.getElementById(id)); return [bar.scrollWidth <= bar.clientWidth && tools.scrollWidth <= tools.clientWidth && bar.offsetHeight < 60, add.checkVisibility()]; })()";
    for (width, in_graph) in [(1024, false), (1600, true)] {
        let size = rado_cdp::Viewport { width, height: 768 };
        open.tab.set_viewport(size).await.unwrap();
        for shows in [true, in_graph] {
            let fits: (bool, bool) = open.tab.evaluate(bar).await.unwrap();
            assert_eq!(fits, (true, shows), "{width}");
            open.click("#as-graph").await;
        }
    }

    // The step goes after the selected one, as with the menu.
    open.select("click").await;
    open.has("#add-step", "Add a step").await;
    open.click("#add-step").await;
    open.write("emit").await;
    open.press(&["Enter"]).await;
    open.has("#tree [aria-selected=true] .id", "emit").await;
    open.saved().await;
    let after = "(() => { const ids = [...document.querySelectorAll('#tree .id')].map((e) => e.textContent); return ids[ids.indexOf('click') + 1]; })()";
    assert_eq!(open.tab.evaluate::<String>(after).await.unwrap(), "emit");
    open.end().await;
}

/// What people came for is seen at once, also on a small screen.
#[tokio::test(flavor = "multi_thread")]
async fn edt_15_the_first_key_is_seen_without_scrolling() {
    let page = "<ul><li><b>1</b></li><li><i>2</i></li></ul>";
    let url = serve(&[("/", 200, page)]).await;
    let long = "main > section.offers ul.list > li.item".repeat(6);
    let bot = json!({ "rado": 1, "name": "small", "output": { "name": { "type": "string" } }, "steps": [
        { "id": "open", "do": "goto", "url": url },
        { "id": "go", "do": "click", "at": "b", "retry": 2 },
        { "id": "all", "do": "each", "at": "li", "steps": [
            { "id": "read", "do": "extract", "fields": { "name": { "at": "b" } } },
            { "id": "out", "do": "emit" },
        ] },
    ] });
    let open = Open::new("small", Some(bot), IDLE).await;
    let size = rado_cdp::Viewport {
        width: 1366,
        height: 768,
    };
    open.tab.set_viewport(size).await.unwrap();
    let live = open.tab.locator("#bot.live");
    expect(&live).to_have_count(1).await.unwrap();
    for (id, path) in [
        ("open", "steps[0].url"),
        ("go", "steps[1].at"),
        ("all", "steps[2].at"),
        ("read", "steps[2].steps[0].fields.name.at"),
    ] {
        open.select(id).await;
        let seen = format!(
            "(() => {{ const part = document.getElementById('of-step'); const [box, input] = [part, document.getElementById('in:{path}')].map((e) => e.getBoundingClientRect()); return [part.scrollTop, input.bottom - box.top - part.clientHeight]; }})()"
        );
        let (scrolled, over): (f64, f64) = open.tab.evaluate(&seen).await.unwrap();
        assert!(
            scrolled == 0.0 && over <= 0.0,
            "{id}: {over} below the edge"
        );
    }

    // F2 leads to the id, whose rule is only said when it is wrong.
    let rule = "a lowercase letter";
    open.select("go").await;
    let form = open.tab.locator("#form");
    let text = form.text_content().await.unwrap().unwrap();
    assert!(!text.contains(rule), "{text}");
    open.press(&["F2", "Control+a"]).await;
    let focused: String = open
        .tab
        .evaluate("document.activeElement.id")
        .await
        .unwrap();
    assert_eq!(focused, "in:steps[1].id");
    open.write("Go").await;
    open.press(&["Enter"]).await;
    expect(&open.tab.locator("#form .title .wrong-here"))
        .to_contain_text(rule)
        .await
        .unwrap();
    open.press(&["Control+a"]).await;
    open.write("press").await;
    open.press(&["Enter"]).await;
    assert_eq!(open.saved().await["steps"][1]["id"], "press");

    // Ids and numbers have one line, and a long selector has several without a grip.
    let kinds = "['id', 'retry', 'at'].map((key) => document.getElementById(`in:steps[1].${key}`).tagName).join(' ')";
    let kinds: String = open.tab.evaluate(kinds).await.unwrap();
    assert_eq!(kinds, "INPUT INPUT TEXTAREA");
    let height = "document.getElementById('in:steps[1].at').offsetHeight";
    let before: u32 = open.tab.evaluate(height).await.unwrap();
    open.set("in:steps[1].at", &long).await;
    let (after, resize): (u32, String) = open
        .tab
        .evaluate(&format!(
            "[{height}, getComputedStyle(document.getElementById('in:steps[1].at')).resize]"
        ))
        .await
        .unwrap();
    assert!(after > before * 2, "{before} {after}");
    assert_eq!(resize, "none");
    open.end().await;
}
