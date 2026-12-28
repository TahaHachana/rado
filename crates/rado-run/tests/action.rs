//! Steps that act on the page, and conditions, in Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::time::Instant;

use rado_bot::Bot;
use rado_run::{Code, Error, Event, Next, Options, Plan, Summary};
use serde_json::{Value, json};

/// Runs `steps`, then emits a row; `timeout` is 2 s unless a step sets its own.
async fn run_at(base: &str, mut steps: Vec<Value>) -> (Vec<Value>, Summary) {
    steps.push(json!({ "do": "emit" }));
    for (i, step) in steps.iter_mut().enumerate() {
        step["id"] = json!(format!("s{i}"));
    }
    let bot = json!({
        "rado": 1,
        "name": "test",
        "inputs": { "base": { "type": "string", "default": "" } },
        "output": { "a": { "type": "string" }, "b": { "type": "string" } },
        "settings": { "timeout": 2000 },
        "steps": steps,
    });
    let bot = Bot::parse(&bot.to_string()).unwrap();
    let inputs = json!({ "base": base });
    let plan = Plan::new(&bot, inputs.as_object().unwrap()).unwrap();
    let page = common::page().await.unwrap();
    let mut rows = Vec::new();
    let mut on_event = |event: Event<'_>| {
        if let Event::Row { row, .. } = event {
            rows.push(Value::Object(row.clone()));
        }
        Next::Continue(())
    };
    let summary = plan.run(&page, &Options::default(), &mut on_event).await;
    (rows, summary)
}

/// Runs `steps` on a page holding `body`, and gives the row.
async fn row(body: &str, steps: Vec<Value>) -> Value {
    let (rows, summary) = run_on(body, steps).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    rows[0].clone()
}

/// Runs `steps` on a page holding `body`, and gives the error.
async fn error(body: &str, steps: Vec<Value>) -> Error {
    let (_, summary) = run_on(body, steps).await;
    summary.error.expect("the run should have failed")
}

async fn run_on(body: &str, mut steps: Vec<Value>) -> (Vec<Value>, Summary) {
    let base = common::serve(&[("/", 200, &format!("<!doctype html>{body}"))]).await;
    steps.insert(0, json!({ "do": "goto", "url": "${input.base}/" }));
    run_at(&base, steps).await
}

/// Reads the text of `at` into field `a`.
fn read(at: &str) -> Value {
    json!({ "do": "extract", "fields": { "a": { "at": at } } })
}

fn wait(condition: Value) -> Value {
    json!({ "do": "wait", "for": condition })
}

const FORM: &str = r#"
  <form action="/echo">
    <input name="name" value="old">
    <textarea name="notes"></textarea>
    <input name="day" type="date">
    <select name="size"><option value="s">Small<option value="l">Large (in stock)</select>
    <input type="checkbox" name="news" value="yes" checked>
    <input type="checkbox" name="terms" value="yes">
    <input type="radio" name="pay" value="card" checked><input type="radio" name="pay" value="cash">
    <button>Send</button>
  </form>"#;

#[tokio::test]
async fn stp_2_a_form_is_filled_and_submitted() {
    let base = common::serve(&[("/", 200, FORM)]).await;
    let steps = |submit: Value| {
        vec![
            json!({ "do": "goto", "url": "${input.base}/" }),
            json!({ "do": "fill", "at": "[name=name]", "value": "Ann Lee" }),
            json!({ "do": "fill", "at": "[name=notes]", "value": "two\nlines" }),
            json!({ "do": "fill", "at": "[name=day]", "value": "2026-12-24" }),
            json!({ "do": "select", "at": "select", "option": "l" }),
            json!({ "do": "check", "at": "[name=news]", "checked": false }),
            json!({ "do": "check", "at": "[name=terms]" }),
            json!({ "do": "check", "at": "[value=cash]" }),
            submit,
            // No wait: the step before waits for the page it opens.
            read("body"),
        ]
    };
    let click = steps(json!({ "do": "click", "at": "button" }));
    let press = steps(json!({ "do": "press", "key": "Enter", "at": "[name=name]" }));
    let ((clicked, a), (pressed, b)) = tokio::join!(run_at(&base, click), run_at(&base, press));
    assert!(a.error.is_none() && b.error.is_none(), "{a:?} {b:?}");
    let echo: Value = serde_json::from_str(clicked[0]["a"].as_str().unwrap()).unwrap();
    assert_eq!(
        echo["path"],
        "/echo?name=Ann+Lee&notes=two%0D%0Alines&day=2026-12-24&size=l&terms=yes&pay=cash"
    );
    assert_eq!(clicked, pressed);
}

#[tokio::test]
async fn stp_2_actions_wait_until_the_element_is_ready() {
    let late = "<p id=out></p><div id=place></div><script>setTimeout(() => {
        place.innerHTML = '<button onclick=\"out.textContent = 1\">b</button>' }, 300)</script>";
    let covered = "<p id=out></p><button onclick='out.textContent = 1'>b</button>
        <div id=cover style='position:fixed;inset:0'></div>
        <script>setTimeout(() => cover.remove(), 300)</script>";
    let moving = "<p id=out></p><style>@keyframes m { from { margin-left: 400px } }
        button { animation: m .4s linear }</style>
        <button onclick='out.textContent = 1'>b</button>";
    let disabled = "<p id=out></p><button disabled onclick='out.textContent = 1'>b</button>
        <script>setTimeout(() => document.querySelector('button').disabled = false, 300)</script>";
    let replaced = "<p id=out></p><div id=place><button disabled>b</button></div>
        <script>setTimeout(() => { place.innerHTML =
        '<button onclick=\"out.textContent = 1\">b</button>' }, 300)</script>";
    let click = || vec![json!({ "do": "click", "at": "button" }), read("#out")];
    let rows = tokio::join!(
        row(late, click()),
        row(covered, click()),
        row(moving, click()),
        row(disabled, click()),
        row(replaced, click()),
    );
    for row in [rows.0, rows.1, rows.2, rows.3, rows.4] {
        assert_eq!(row["a"], "1");
    }
}

/// What moves does so only when Chrome draws, which can take a while on a busy computer.
#[tokio::test]
async fn stp_2_a_moving_element_is_not_still_when_nothing_is_drawn() {
    // A page that is drawn five times a second, and when the mouse moves.
    let page = "<p id=out></p><button style='position:absolute;left:800px' onclick='out.textContent = 1'>b</button><script>
        const button = document.querySelector('button');
        let [left, waiting] = [800, []];
        window.requestAnimationFrame = (call) => waiting.push(call);
        const draw = () => {
            left = Math.max(0, left - 100);
            button.style.left = `${left}px`;
            const calls = waiting;
            waiting = [];
            for (const call of calls) call(performance.now());
        };
        setInterval(draw, 200);
        onmousemove = draw;</script>";
    let row = row(
        page,
        vec![json!({ "do": "click", "at": "button" }), read("#out")],
    )
    .await;
    assert_eq!(row["a"], "1");
}

#[tokio::test]
async fn stp_2_an_element_that_never_gets_ready_is_an_error() {
    let click = json!({ "do": "click", "at": "button", "timeout": 400 });
    let covered = "<button>b</button><div style='position:fixed;inset:0'></div>";
    let (covered, missing) =
        tokio::join!(error(covered, vec![click.clone()]), error("", vec![click]));
    assert_eq!(covered.code, Code::NotActionable, "{covered:?}");
    let message = "button was not ready in time: it is covered by <div>";
    assert_eq!(covered.message, message);
    assert_eq!(covered.facts["selector"], json!(["button"]));
    assert_eq!(missing.code, Code::NotFound, "{missing:?}");
}

#[tokio::test]
async fn stp_2_an_action_waits_for_the_page_it_opens() {
    let links = "<a id=slow href=/slow>s</a>
        <button id=timer onclick=\"setTimeout(() => location = '/slow')\">t</button>
        <a id=gone href=/slow-gone>g</a> <a id=hash href='#x'>h</a><a id=file href=/file>f</a>";
    let base = common::serve(&[
        ("/", 200, links),
        ("/slow", 200, "<h1>slow page</h1>"),
        ("/slow-gone", 410, "<h1>gone</h1>"),
        ("/file", 200, "ATTACHMENT:a.csv:x"),
    ])
    .await;
    let steps = |id: &str, then: &str| {
        vec![
            json!({ "do": "goto", "url": "${input.base}/" }),
            json!({ "do": "click", "at": id }),
            json!({ "do": "extract", "timeout": 100, "fields": { "a": { "at": then } } }),
        ]
    };
    let (slow, timer, gone, hash, file) = tokio::join!(
        run_at(&base, steps("#slow", "h1")),
        run_at(&base, steps("#timer", "h1")),
        run_at(&base, steps("#gone", "h1")),
        run_at(&base, steps("#hash", "#hash")),
        run_at(&base, steps("#file", "#file")),
    );
    assert_eq!(slow.0[0]["a"], "slow page");
    assert_eq!(timer.0[0]["a"], "slow page");
    assert_eq!(hash.0[0]["a"], "h");
    assert_eq!(file.0[0]["a"], "f");
    let gone = gone.1.error.unwrap();
    assert_eq!(gone.code, Code::HttpError, "{gone:?}");
    assert_eq!(gone.facts["status"], 410);
}

#[tokio::test]
async fn stp_2_a_step_goes_on_in_the_page_its_frame_opened() {
    let base = common::serve(&[
        ("/", 200, "<h1>outer</h1><iframe src=/in></iframe>"),
        ("/in", 200, "<a href=/slow>go</a>"),
        ("/slow", 200, "<h1>inner</h1>"),
    ])
    .await;
    let steps = vec![
        json!({ "do": "goto", "url": "${input.base}/" }),
        json!({ "do": "click", "at": "iframe >> a" }),
        json!({ "do": "extract", "timeout": 100, "fields": {
            "a": { "at": "iframe >> h1" }, "b": { "at": "h1" } } }),
    ];
    let (rows, summary) = run_at(&base, steps).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    assert_eq!(
        (&rows[0]["a"], &rows[0]["b"]),
        (&json!("inner"), &json!("outer"))
    );
}

#[tokio::test]
async fn stp_2_back_and_reload() {
    let count = "<p id=n></p><a href=/two>two</a><script>
        n.textContent = sessionStorage.n = +(sessionStorage.n || 0) + 1</script>";
    let base = common::serve(&[("/", 200, count), ("/two", 200, "two")]).await;
    let steps = vec![
        json!({ "do": "goto", "url": "${input.base}/" }),
        json!({ "do": "reload" }),
        json!({ "do": "extract", "fields": { "a": { "at": "#n" } } }),
        json!({ "do": "click", "at": "a" }),
        json!({ "do": "back" }),
        json!({ "do": "extract", "fields": { "b": { "at": "a" } } }),
    ];
    let (rows, summary) = run_at(&base, steps).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    assert_eq!((&rows[0]["a"], &rows[0]["b"]), (&json!("2"), &json!("two")));
}

#[tokio::test]
async fn stp_8_back_needs_a_page_to_go_back_to() {
    let (_, summary) = run_at("", vec![json!({ "do": "back" })]).await;
    let error = summary.error.unwrap();
    assert_eq!(error.code, Code::NavigationFailed, "{error:?}");
}

#[tokio::test]
async fn stp_8_select_finds_the_option() {
    let page = "<p id=out></p><select onchange='out.textContent = this.value'>
        <option value=''>Choose<option value=s>Small<option value=l>Large (in stock)</select>";
    let select = |option: &str, closest: bool| {
        vec![
            json!({ "do": "select", "at": "select", "option": option, "closest": closest,
                    "timeout": 400 }),
            read("#out"),
        ]
    };
    let late = "<p id=out></p><select onchange='out.textContent = this.value'></select><script>
        setTimeout(() => document.querySelector('select').innerHTML = '<option>a<option>b', 200)
        </script>";
    let (label, similar, late, none) = tokio::join!(
        row(page, select("Small", false)),
        row(page, select("large", true)),
        row(late, select("b", false)),
        error(page, select("large", false)),
    );
    assert_eq!(label["a"], "s");
    assert_eq!(similar["a"], "l");
    assert_eq!(late["a"], "b");
    assert_eq!(none.code, Code::NotFound, "{none:?}");
    assert_eq!(
        none.facts["options"],
        json!(["Choose", "Small", "Large (in stock)"])
    );
}

#[tokio::test]
async fn stp_8_click_with_js_reaches_hidden_elements() {
    let page = "<p id=out></p><button hidden onclick='out.textContent = 1'>b</button>";
    let click = json!({ "do": "click", "at": "button", "js": true });
    assert_eq!(row(page, vec![click, read("#out")]).await["a"], "1");
}

#[tokio::test]
async fn stp_2_fill_works_like_typing() {
    // As React does: a setter on the element itself hides changes made by scripts.
    let framework = "<p id=out></p><input id=f><script>
        let known = '';
        const own = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
        Object.defineProperty(f, 'value', { get() { return own.get.call(this) },
            set(v) { known = v; own.set.call(this, v) } });
        f.addEventListener('input', () => { if (f.value !== known) out.textContent = f.value });
        </script>";
    let fill = |value: &str| json!({ "do": "fill", "at": "input", "value": value });
    let (seen, number) = tokio::join!(
        row(framework, vec![fill("typed"), read("#out")]),
        error("<input type=number>", vec![fill("many")]),
    );
    assert_eq!(seen["a"], "typed");
    assert_eq!(number.code, Code::InvalidValue, "{number:?}");
}

#[tokio::test]
async fn stp_2_scroll_brings_an_element_into_view() {
    let page = "<p id=out></p><div style='height:5000px'></div><b id=end>end</b><script>
        new IntersectionObserver((e) => { if (e[0].isIntersecting) out.textContent = 1 })
            .observe(end)</script>";
    let steps = vec![
        json!({ "do": "scroll", "at": "#end" }),
        wait(json!({ "exists": "#out:text('1')" })),
        read("#out"),
    ];
    assert_eq!(row(page, steps).await["a"], "1");
}

#[tokio::test]
async fn stp_5_wait_until_a_condition_holds() {
    let page = "<p id=old>old</p><script>setTimeout(() => {
        old.remove(); document.body.insertAdjacentHTML('beforeend', '<i>new</i>') }, 200)</script>";
    for condition in [
        json!({ "exists": "i" }),
        json!({ "missing": "#old" }),
        json!({ "js": "document.querySelector('i')" }),
        json!({ "js": "const i = document.querySelector('i'); return i && i.textContent === 'new'" }),
        json!({ "all": [{ "exists": "i" }, { "not": { "exists": "#old" } }] }),
        json!({ "any": [{ "equals": ["a", "b"] }, { "exists": "i" }] }),
    ] {
        let steps = vec![wait(condition), read("i")];
        assert_eq!(row(page, steps).await["a"], "new");
    }
}

#[tokio::test]
async fn stp_5_conditions_see_values() {
    let steps = vec![
        json!({ "do": "set", "vars": { "v": 5 }, "fields": { "a": "SKU-12" } }),
        wait(json!({ "equals": ["${var.v}", "5"] })),
        wait(json!({ "matches": ["${row.a}", "^SKU-\\d+$"] })),
        wait(
            json!({ "js": "vars.v === 5 && row.a === 'SKU-12' && input.base.startsWith('http')" }),
        ),
    ];
    assert_eq!(row("", steps).await["a"], "SKU-12");
}

#[tokio::test]
async fn stp_5_wait_ends() {
    let mut never = wait(json!({ "exists": "i" }));
    never["timeout"] = json!(300);
    let error = error("", vec![never]).await;
    assert_eq!(error.code, Code::Timeout, "{error:?}");
    assert!(error.message.contains("exists"), "{error:?}");

    let start = Instant::now();
    row("", vec![json!({ "do": "wait", "ms": 300 })]).await;
    assert!(start.elapsed().as_millis() >= 300);
}

#[tokio::test]
async fn stp_16_a_menu_stays_open_under_the_mouse() {
    let menu = "<style>ul { display: none } nav:hover ul { display: block }</style>
        <nav style='width: 200px'>Menu<ul><li><button onclick=\"out.textContent = 'chosen'\">Lamps</button></ul></nav>
        <p id=out></p>";
    let click = json!({ "do": "click", "at": "button", "timeout": 500 });
    let steps = vec![
        json!({ "do": "hover", "at": "nav" }),
        click.clone(),
        read("#out"),
    ];
    let covered = "<div style='position: fixed; inset: 0; background: red'></div><nav>Menu</nav>";
    let hover = |at: &str| vec![json!({ "do": "hover", "at": at, "timeout": 300 })];
    let (open, closed, missing, covered) = tokio::join!(
        row(menu, steps),
        error(menu, vec![click]),
        error(menu, hover("#no")),
        error(covered, hover("nav")),
    );
    assert_eq!(open["a"], "chosen");
    assert_eq!(closed.code, Code::NotActionable, "{closed:?}");
    assert_eq!(missing.code, Code::NotFound, "{missing:?}");
    // It waits for what a click waits for.
    assert_eq!(covered.code, Code::NotActionable, "{covered:?}");
}

#[tokio::test]
async fn stp_16_forward_goes_where_back_came_from() {
    let base = common::serve(&[("/", 200, "<h1>one</h1>"), ("/two", 200, "<h1>two</h1>")]).await;
    let goto = |path: &str| json!({ "do": "goto", "url": format!("${{input.base}}{path}") });
    let read = |field: &str| json!({ "do": "extract", "fields": { field: { "at": "h1" } } });
    let (back, forward) = (json!({ "do": "back" }), json!({ "do": "forward" }));
    let steps = vec![
        goto("/"),
        goto("/two"),
        back,
        read("a"),
        forward.clone(),
        read("b"),
    ];
    let (rows, summary) = run_at(&base, steps).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    assert_eq!(rows[0], json!({ "a": "one", "b": "two" }));
    let (_, summary) = run_at(&base, vec![goto("/"), forward]).await;
    let error = summary.error.unwrap();
    assert_eq!(error.code, Code::NavigationFailed, "{error:?}");
}

#[tokio::test]
async fn stp_16_remove_and_style_change_every_match() {
    let page = "<style>b { display: none !important }</style><p id=out></p>
        <i>1</i><b>x</b><b style='display: none'>y</b><i>2</i><iframe srcdoc='<i>3</i><i>4</i><u>5</u>'></iframe>";
    let texts = |at: &str| {
        json!({ "do": "js", "to": "row.a", "code": format!(
            "[...document.querySelectorAll('{at}')].map(e => e.textContent + getComputedStyle(e).display + getComputedStyle(e).color).join()") })
    };
    let count =
        |at: &str| json!({ "do": "extract", "fields": { "b": { "at": at, "get": "count" } } });
    let remove = |at: Value| json!({ "do": "remove", "at": at, "timeout": 300 });
    let style = |set: Value| json!({ "do": "style", "at": "b", "set": set, "timeout": 300 });
    let optional = |mut step: Value| {
        step["optional"] = true.into();
        step["at"] = "#no".into();
        step["timeout"] = 60_000.into();
        step
    };
    let shown = json!({ "display": "inline", "color": "rgb(1, 2, 3) !important" });
    let wrong = json!({ "color": "red", "colour": "red" });
    let started = Instant::now();
    let (removed, framed, styled, left, missing, unstyled, unknown, kept) = tokio::join!(
        row(page, vec![remove(json!("i")), count("i")]),
        row(
            page,
            vec![remove(json!("iframe >> i")), count("iframe >> *:visible")]
        ),
        row(page, vec![style(shown.clone()), texts("b")]),
        row(
            page,
            vec![
                optional(remove(json!("i"))),
                optional(style(shown)),
                count("i")
            ]
        ),
        error(page, vec![remove(json!(["#no", "#never"]))]),
        error(
            page,
            vec![json!({ "do": "style", "at": "#no", "set": {}, "timeout": 300 })]
        ),
        error(page, vec![style(wrong.clone())]),
        row(
            page,
            vec![
                json!({ "do": "try", "any": [[{ "id": "x", "do": "style", "at": "b", "set": wrong }], []] }),
                texts("b")
            ]
        ),
    );
    assert_eq!(removed["b"], "0");
    // The document, its body and the one element of another type.
    assert_eq!(framed["b"], "3");
    let one = |text: &str| format!("{text}inlinergb(1, 2, 3)");
    assert_eq!(styled["a"], format!("{},{}", one("x"), one("y")));
    assert_eq!(left["b"], "2");
    assert_eq!(missing.code, Code::NotFound, "{missing:?}");
    assert_eq!(unstyled.code, Code::NotFound, "{unstyled:?}");
    assert_eq!(unknown.code, Code::InvalidValue, "{unknown:?}");
    assert!(unknown.message.contains("colour"), "{unknown:?}");
    assert_eq!(kept["a"], "xnonergb(0, 0, 0),ynonergb(0, 0, 0)");
    assert!(
        started.elapsed().as_secs() < 30,
        "an optional one is not waited for"
    );
}

/// What is in a closed `<details>` has a box, but nobody sees it or can click it.
#[tokio::test(flavor = "multi_thread")]
async fn stp_2_what_is_folded_away_is_not_visible() {
    let page = "<details><summary>More</summary><button onclick='this.textContent = `done`'>in</button></details><button>out</button>";
    let count =
        json!({ "do": "extract", "fields": { "b": { "at": "button:visible", "get": "count" } } });
    let click = |timeout: u32| json!({ "do": "click", "at": "details button", "timeout": timeout });
    let opens = format!(
        "{page}<script>setTimeout(() => document.querySelector('details').open = true, 700)</script>"
    );
    let open = json!({ "do": "click", "at": "summary" });
    let more = json!({ "do": "load_more", "at": "details button", "max": 3, "pause": 10 });
    let text = json!({ "do": "js", "to": "row.a", "code": "document.querySelector('details button').textContent" });
    let (folded, unfolded, waited, never, loaded) = tokio::join!(
        row(page, vec![count.clone()]),
        row(page, vec![open, count]),
        row(&opens, vec![click(5000), read("details button")]),
        error(page, vec![click(300)]),
        row(page, vec![more, text]),
    );
    assert_eq!(folded["b"], "1");
    assert_eq!(unfolded["b"], "2");
    assert_eq!(waited["a"], "done");
    assert!(never.message.contains("not visible"), "{}", never.message);
    // The end of a list often hides its button.
    assert_eq!(loaded["a"], "in");
}
