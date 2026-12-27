//! Pausing and stepping through runs in Chrome (ARC-3, DBG-1, DBG-2).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use rado_bot::Bot;
use rado_run::{
    Breakpoint, Capture, Control, Debugger, Error, Event, Next, Options, Plan, Reason, Replaced,
    Resume,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// Lists that are too long to show, with groups and without.
static LONG: LazyLock<String> = LazyLock::new(|| {
    let items = (0..1000).map(|i| format!("<li><a href=/{i}>Item {i}</a> {}", "x".repeat(300)));
    let texts = (0..1000).map(|i| format!("<p>Text {i} is long enough to fill some space.</p>"));
    format!(
        "<ul>{}</ul>{}",
        items.collect::<String>(),
        texts.collect::<String>()
    )
});

/// Two lists of two items. A click fails in all, and is absorbed but for the last `try`.
fn steps() -> Value {
    json!([
        { "id": "open", "do": "goto", "url": "BASE/" },
        { "id": "lists", "do": "each", "at": "ul", "steps": [
            { "id": "items", "do": "each", "at": "li", "steps": [
                { "id": "name", "do": "extract", "fields": { "name": {} } },
                { "id": "more", "do": "visit", "url": "BASE/more", "steps": [
                    { "id": "title", "do": "extract", "fields": { "title": { "at": "h1" } } } ] },
                { "id": "save", "do": "emit" } ] } ] },
        { "id": "or", "do": "try", "any": [
            [{ "id": "no", "do": "click", "at": "#no", "timeout": 50 }],
            [{ "id": "yes", "do": "set", "fields": { "name": "yes" } }] ] },
        { "id": "lost", "do": "click", "at": "#lost", "timeout": 50 },
        { "id": "last", "do": "emit" },
    ])
}

/// What a run under a debugger told.
#[derive(Debug, PartialEq)]
enum Told {
    /// It paused: why, and at which step, with its position.
    Paused(Reason, String),
    Ended {
        rows: usize,
        error: Option<String>,
    },
}

struct Session {
    control: Control,
    /// The bot, but for its steps.
    bot: Value,
    base: String,
    told: mpsc::UnboundedReceiver<Told>,
    /// The milliseconds that steps took, by id.
    times: mpsc::UnboundedReceiver<(String, f64)>,
}

impl Session {
    async fn start(steps: Value) -> Self {
        Self::with_file(steps, None).await
    }

    /// With the bot written to `file`.
    async fn with_file(steps: Value, file: Option<&Path>) -> Self {
        let pages = [
            ("/", 200, "<ul><li>a<li>b</ul><ul><li>c<li>d</ul>"),
            ("/more", 200, "<h1>More</h1>"),
            ("/long", 200, &LONG),
            (
                "/sizes",
                200,
                "<h1>Sizes</h1><ul><li>x</ul><p id=p></p><select onchange='p.textContent = this.value'>
                <option value=''>Choose<option value=s>Small<option value=l>Large</select>",
            ),
            (
                "/frame",
                200,
                "<iframe id=in src=/shop></iframe><div id=host></div>",
            ),
            (
                "/shop",
                200,
                "<h1>Shop</h1><ul><li><b>Lamp</b><i>5</i><li><b title=hunter22>Desk hunter22</b><i>7</i></ul>",
            ),
        ];
        let base = common::serve(&pages).await;
        let text = json!({ "type": "string" });
        let json = json!({
            "rado": 1, "name": "test", "output": { "name": text, "title": text }, "steps": steps,
            "inputs": { "key": { "type": "string", "secret": true }, "tag": { "type": "string", "default": "b" } },
        });
        let source = json.to_string().replace("BASE", &base);
        let bot = Bot::parse(&source).unwrap();
        let (control, debugger) = match file {
            Some(file) => {
                std::fs::write(file, &source).unwrap();
                Debugger::with_file(&bot, file, &source)
            }
            None => Debugger::new(&bot),
        };
        let (tell, told) = mpsc::unbounded_channel();
        let (time, times) = mpsc::unbounded_channel();
        let page = common::page().await.unwrap();
        tokio::spawn(async move {
            let options = Options {
                capture: Capture::Never,
                debugger: Some(debugger),
                ..Default::default()
            };
            let mut on_event = |event: Event<'_>| {
                match event {
                    Event::Paused(pause) => {
                        assert_eq!(pause.error.is_some(), pause.reason == Reason::Error);
                        let at = format!("{} {}", pause.step, pause.position);
                        let _ = tell.send(Told::Paused(pause.reason, at.trim().into()));
                    }
                    Event::Ended(end) => {
                        let end = end.to_json();
                        let id = end["step"].as_str().unwrap().to_owned();
                        let _ = time.send((id, end["ms"].as_f64().unwrap()));
                    }
                    _ => {}
                }
                Next::Continue(())
            };
            let plan = Plan::new(&bot, json!({ "key": "hunter22" }).as_object().unwrap()).unwrap();
            let summary = plan.run(&page, &options, &mut on_event).await;
            let error = summary.error.and_then(|error| error.step.clone());
            let rows = summary.rows;
            let _ = tell.send(Told::Ended { rows, error });
        });
        Self {
            control,
            bot: json,
            base,
            told,
            times,
        }
    }

    async fn told(&mut self) -> Told {
        let told = tokio::time::timeout(Duration::from_secs(20), self.told.recv()).await;
        told.expect("the run says something").unwrap()
    }

    async fn paused(&mut self, reason: Reason, at: &str) {
        assert_eq!(self.told().await, Told::Paused(reason, at.into()));
        assert!(self.control.is_paused());
    }

    async fn ended(&mut self, rows: usize, error: Option<&str>) {
        let error = error.map(Into::into);
        assert_eq!(self.told().await, Told::Ended { rows, error });
    }

    fn go(&self, how: Resume) {
        self.control.resume(how).unwrap();
    }

    /// Gives the run new steps.
    fn replace(&self, steps: Value) -> Replaced {
        let mut bot = self.bot.clone();
        bot["steps"] = steps;
        self.replace_bot(&bot)
    }

    fn replace_bot(&self, bot: &Value) -> Replaced {
        let source = bot.to_string().replace("BASE", &self.base);
        self.control.replace(&Bot::parse(&source).unwrap()).unwrap()
    }

    fn to(&self, id: &str) {
        self.go(Resume::To(id.into()));
    }

    fn break_at(&self, step: &str, at: Option<&str>) -> Result<(), Error> {
        self.control.add_breakpoint(breakpoint(step, at))
    }
}

fn breakpoint(step: &str, at: Option<&str>) -> Breakpoint {
    Breakpoint {
        step: step.into(),
        at: at.map(Into::into),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_1_a_run_goes_step_by_step() {
    use Reason::{Error, Start, Step};

    let mut run = Session::start(steps()).await;
    run.paused(Start, "open").await;
    // Into loops and other tabs.
    for at in [
        "lists",
        "items lists[0]",
        "name lists[0].items[0]",
        "more lists[0].items[0]",
        "title lists[0].items[0]",
        "save lists[0].items[0]",
        "name lists[0].items[1]",
        "more lists[0].items[1]",
    ] {
        run.go(Resume::Step);
        run.paused(Step, at).await;
    }
    // Not into this one, and at the end of the iteration to the next.
    run.go(Resume::Over);
    run.paused(Step, "save lists[0].items[1]").await;
    run.go(Resume::Over);
    run.paused(Step, "items lists[1]").await;
    run.to("title");
    run.paused(Step, "title lists[1].items[0]").await;
    run.go(Resume::Out);
    run.paused(Step, "save lists[1].items[0]").await;
    // The rest of the inner loop, with which the outer one ends.
    run.go(Resume::Out);
    run.paused(Step, "or").await;
    // An error that `try` absorbs is no reason to pause; the one that ends the run is.
    run.go(Resume::Over);
    run.paused(Step, "lost").await;
    run.go(Resume::Continue);
    run.paused(Error, "lost").await;
    run.go(Resume::Continue);
    run.ended(4, Some("lost")).await;
    let error = run.control.resume(Resume::Step).unwrap_err();
    assert_eq!(error.message, "the run has ended");
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_2_breakpoints_and_errors() {
    use Reason::{Breakpoint, Error, Start, Step};

    let mut run = Session::start(steps()).await;
    run.paused(Start, "open").await;
    run.break_at("title", Some("items[1]")).unwrap();
    run.break_at("save", Some("lists[1].items[0]")).unwrap();
    run.go(Resume::Continue);
    run.paused(Breakpoint, "title lists[0].items[1]").await;
    // They hold for every way to go on.
    run.go(Resume::To("last".into()));
    run.paused(Breakpoint, "save lists[1].items[0]").await;
    let title = breakpoint("title", Some("items[1]"));
    assert!(run.control.remove_breakpoint(&title));
    assert!(!run.control.remove_breakpoint(&title));
    assert_eq!(run.control.breakpoints().len(), 1);

    run.control.break_at_errors(true);
    run.go(Resume::Continue);
    run.paused(Error, "no").await;
    // Out of the `try`, not to its next alternative.
    run.go(Resume::Out);
    run.paused(Step, "lost").await;
    run.go(Resume::Over);
    run.paused(Error, "lost").await;
    run.control.stop();
    run.ended(4, Some("lost")).await;

    for (step, at, message) in [
        ("none", None, "the bot has no step \"none\""),
        ("save", Some("none[1]"), "the bot has no step \"none\""),
        ("save", Some("more[1]"), "the step \"more\" is not a loop"),
        (
            "save",
            Some("items"),
            "\"items\" is not a position, such as `books[4]`",
        ),
        (
            "save",
            Some("items[x]"),
            "\"items[x]\" is not a position, such as `books[4]`",
        ),
    ] {
        assert_eq!(run.break_at(step, at).unwrap_err().message, message);
    }
    assert!(run.control.resume(Resume::To("none".into())).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_2_a_page_that_does_not_open_is_paused_at_once() {
    let steps = json!([
        { "id": "open", "do": "goto", "url": "BASE/" },
        { "id": "try", "do": "visit", "url": "BASE/none", "retry": 1, "onError": "continue", "steps": [] },
        { "id": "end", "do": "visit", "url": "BASE/none", "retry": 1, "steps": [] },
    ]);
    let mut run = Session::start(steps).await;
    run.paused(Reason::Start, "open").await;
    run.control.break_at_errors(true);
    // Neither the first of two attempts nor closing the tab pauses it.
    run.go(Resume::Continue);
    run.paused(Reason::Error, "try").await;
    run.go(Resume::Continue);
    run.paused(Reason::Error, "end").await;
    run.go(Resume::Continue);
    run.ended(0, Some("end")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_1_running_bots_can_be_paused_and_stopped() {
    let wait = |id: &str, ms: u32| json!({ "id": id, "do": "wait", "ms": ms });
    let steps = json!([
        { "id": "open", "do": "goto", "url": "BASE/" },
        { "id": "in", "do": "within", "at": "ul", "timeout": 300, "steps": [
            wait("short", 300),
            { "id": "name", "do": "extract", "timeout": 100, "fields": { "name": { "at": "li" } } },
            wait("long", 60_000) ] },
    ]);
    let mut run = Session::start(steps.clone()).await;
    run.paused(Reason::Start, "open").await;
    run.to("short");
    run.paused(Reason::Step, "short").await;
    let error = |run: &Session| run.control.resume(Resume::Step).unwrap_err();
    run.go(Resume::Continue);
    assert_eq!(error(&run).message, "the bot is running; `pause` it first");
    run.control.pause();
    run.paused(Reason::Pause, "name").await;
    // Longer than any timeout here.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    run.go(Resume::Continue);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let stopped = Instant::now();
    run.control.stop();
    run.ended(0, None).await;
    assert!(stopped.elapsed() < Duration::from_secs(10));
    // The pause was no time that a step took.
    let mut took = Vec::new();
    while let Ok(time) = run.times.try_recv() {
        took.push(time);
    }
    let within = took.iter().find(|(id, _)| id == "in").unwrap().1;
    let inner = took
        .iter()
        .filter(|(id, _)| ["short", "name", "long"].contains(&&**id));
    let inner: f64 = inner.map(|(_, ms)| ms).sum();
    assert!(within >= inner && within < inner + 900.0, "{took:?}");

    // Nobody could let it go on.
    let mut run = Session::start(steps).await;
    run.paused(Reason::Start, "open").await;
    let (_, other) = (
        run.control.clone(),
        std::mem::replace(&mut run.control, {
            let bot = Bot::parse(r#"{ "rado": 1, "name": "other", "steps": [] }"#);
            Debugger::new(&bot.unwrap_or_else(|e| panic!("{e:?}"))).0
        }),
    );
    drop(other);
    run.ended(0, None).await;
}

/// Reads the items of a shop, with a mistake in the selector of `price`.
fn shop() -> Value {
    json!([
        { "id": "open", "do": "goto", "url": "BASE/shop" },
        { "id": "items", "do": "each", "at": "li", "steps": [
            { "id": "name", "do": "extract", "fields": { "name": { "at": "${input.tag}" } } },
            { "id": "count", "do": "set", "vars": { "n": 1, "key": "${input.key}!" } },
            { "id": "price", "do": "extract", "timeout": 50, "fields": { "title": { "at": "b > i" } } },
            { "id": "save", "do": "emit" } ] },
    ])
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_3_a_paused_run_can_be_looked_at() {
    let mut run = Session::start(shop()).await;
    run.paused(Reason::Start, "open").await;
    run.break_at("price", Some("items[1]")).unwrap();
    run.go(Resume::Continue);
    run.paused(Reason::Error, "price items[0]").await;
    let place = run.control.location().await.unwrap();
    assert_eq!(place["step"], "price");
    assert_eq!(place["reason"], "error");
    assert_eq!(place["error"]["code"], "not_found");
    assert_eq!(place["element"]["text"], "Lamp5");
    run.go(Resume::Skip);
    run.paused(Reason::Step, "save items[0]").await;
    run.go(Resume::Continue);
    run.paused(Reason::Breakpoint, "price items[1]").await;

    // The secret is in none of the answers (SAF-1).
    assert_eq!(
        run.control.row().await.unwrap(),
        json!({ "name": "Desk ***" })
    );
    let vars = run.control.vars().await.unwrap();
    assert_eq!(
        vars,
        json!({ "vars": { "n": 1, "key": "***!" }, "inputs": { "key": "***", "tag": "b" } })
    );
    let found = run
        .control
        .find(json!(["h6", "${input.tag}"]))
        .await
        .unwrap();
    let element = json!({ "html": "<b title=\"***\">Desk ***</b>", "text": "Desk ***" });
    assert_eq!(
        found,
        json!({ "matched": 1, "selector": "${input.tag}", "elements": [element] })
    );
    let none = run.control.find(json!("b > i")).await.unwrap();
    assert_eq!(
        none["message"],
        "nothing matched: b matched 1, > i matched 0"
    );
    assert_eq!(none["tried"][0]["parts"][0]["matched"], 1);
    let all = run.control.find(json!(":page li")).await.unwrap();
    assert_eq!(all["matched"], 2);
    for wrong in ["b[", "${row.none}", ""] {
        assert!(run.control.find(json!(wrong)).await.is_err(), "{wrong}");
    }

    // A step that is not in the bot. It pauses at nothing, and can change the row.
    run.control.break_at_errors(true);
    let step = json!({ "id": "save", "do": "extract", "fields": { "title": { "at": "i" } } });
    let end = run.control.run(step).await.unwrap();
    assert_eq!(
        (&end["step"], &end["outcome"]),
        (&json!("run"), &json!("ok"))
    );
    assert_eq!(run.control.row().await.unwrap()["title"], "7");
    let end = run
        .control
        .run(json!({ "do": "click", "at": "h6", "timeout": 50 }))
        .await;
    assert_eq!(end.unwrap()["error"]["code"], "not_found");
    let error = run.control.run(json!({ "do": "clik" })).await.unwrap_err();
    assert!(error.message.contains("click"), "{}", error.message);
    assert!(run.control.resume(Resume::Retry).is_err());
    assert_eq!(run.control.location().await.unwrap()["step"], "price");

    run.control.break_at_errors(false);
    run.go(Resume::Over);
    run.paused(Reason::Error, "price items[1]").await;
    run.go(Resume::Continue);
    run.ended(1, Some("price")).await;
    assert_eq!(
        run.control.row().await.unwrap_err().message,
        "the run has ended"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_4_a_broken_step_is_mended_on_the_live_page() {
    let file = std::env::temp_dir().join(format!("rado-debug-{}.json", std::process::id()));
    let mut run = Session::with_file(shop(), Some(&file)).await;
    run.paused(Reason::Start, "open").await;
    assert!(!run.control.save().unwrap());
    run.go(Resume::Continue);
    run.paused(Reason::Error, "price items[0]").await;
    // What was tried meanwhile does not stay.
    let step = json!({ "do": "set", "fields": { "name": "x" }, "vars": { "n": 5 } });
    run.control.run(step).await.unwrap();
    assert_eq!(run.control.row().await.unwrap()["name"], "x");
    let edit = |id: &str, step: Value| run.control.edit(id, &step);
    assert!(edit("price", json!({ "do": "extract" })).is_err());
    edit(
        "price",
        json!({ "do": "extract", "timeout": 50, "fields": { "title": { "at": "b > u" } } }),
    )
    .unwrap();
    // Still wrong.
    run.go(Resume::Retry);
    run.paused(Reason::Error, "price items[0]").await;
    let mended = json!({ "do": "extract", "fields": { "title": { "at": "i" } } });
    run.control.edit("price", &mended).unwrap();
    run.go(Resume::Retry);
    run.paused(Reason::Step, "save items[0]").await;
    let row = run.control.row().await.unwrap();
    assert_eq!(row, json!({ "name": "Lamp", "title": "5" }));
    assert_eq!(run.control.vars().await.unwrap()["vars"]["n"], 1);

    // A step before it, from the next iteration on.
    let name = json!({ "id": "name", "do": "set", "fields": { "name": "edited" } });
    run.control.edit("name", &name).unwrap();
    run.to("save");
    run.paused(Reason::Step, "save items[1]").await;
    let row = run.control.row().await.unwrap();
    assert_eq!(row, json!({ "name": "edited", "title": "7" }));

    // Somebody else's change is not overwritten.
    let source = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{source}\n")).unwrap();
    let error = run.control.save().unwrap_err();
    assert!(
        error.message.contains("has changed since"),
        "{}",
        error.message
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        format!("{source}\n")
    );
    std::fs::write(&file, &source).unwrap();
    assert!(run.control.save().unwrap());
    let saved = std::fs::read_to_string(&file).unwrap();
    let bot = Bot::parse(&saved).unwrap();
    assert_eq!(bot.to_text(), saved);
    assert!(
        saved.contains("edited") && !saved.contains("b > i"),
        "{saved}"
    );
    assert!(!run.control.save().unwrap());
    std::fs::remove_file(&file).unwrap();

    run.go(Resume::Continue);
    run.ended(2, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agt_4_a_paused_run_shows_its_page() {
    let mut run = Session::start(json!([
        { "id": "open", "do": "goto", "url": "BASE/shop" },
        { "id": "items", "do": "each", "at": "li", "steps": [
            { "id": "name", "do": "extract", "fields": { "name": { "at": "b" } } } ] },
        { "id": "frame", "do": "goto", "url": "BASE/frame" },
        { "id": "end", "do": "wait", "ms": 1 },
    ]))
    .await;
    run.paused(Reason::Start, "open").await;
    run.to("items");
    run.paused(Reason::Step, "items").await;
    let page = run.control.look(None, 1).await.unwrap();
    assert_eq!(
        page["tree"],
        "h1 \"Shop\" `h1`\n2 × li `ul > li`, others: \"Desk ***7\"\n  b \"Lamp\" `b`\n  i \"5\" `i`\n",
    );
    assert!(page["url"].as_str().unwrap().ends_with("/shop"));
    assert_eq!((&page["hidden"], page.get("next")), (&json!(0), None));

    // Inside a loop, from the current element.
    run.break_at("name", Some("items[1]")).unwrap();
    run.go(Resume::Continue);
    run.paused(Reason::Breakpoint, "name items[1]").await;
    let look = async |selector: Value| run.control.look(Some(selector), 1).await;
    let item = run.control.look(None, 1).await.unwrap();
    assert_eq!(item["tree"], "b \"Desk ***\" `b`\ni \"7\" `i`\n");
    assert_eq!(
        look(json!("b")).await.unwrap()["tree"],
        "b \"Desk ***\" `b`\n"
    );
    let whole = look(json!(":page body")).await.unwrap();
    let whole = whole["tree"].as_str().unwrap();
    assert!(
        whole.starts_with("h1 \"Shop\" `:page h1`\n2 × li `:page ul > li`"),
        "{whole}"
    );
    let error = look(json!("em")).await.unwrap_err();
    assert_eq!(error.message, "nothing matched");
    assert!(look(json!("b:eq(")).await.is_err());

    run.to("end");
    run.paused(Reason::Step, "end").await;
    let look = async |selector: Value| run.control.look(Some(selector), 1).await;
    let outer = run.control.look(None, 1).await.unwrap();
    assert_eq!(outer["tree"], "iframe (/shop) `#in`\n");
    let inner = look(json!("#in >> body")).await.unwrap();
    let inner = inner["tree"].as_str().unwrap();
    assert!(
        inner.starts_with("h1 \"Shop\" `#in >> h1`\n2 × li `#in >> ul > li`"),
        "{inner}"
    );
    let found = run.control.find(json!("#in >> li")).await.unwrap();
    assert_eq!(found["matched"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn agt_5_long_pages_are_shown_in_parts() {
    let mut run = Session::start(json!([
        { "id": "open", "do": "goto", "url": "BASE/long" },
        { "id": "end", "do": "wait", "ms": 1 },
    ]))
    .await;
    run.paused(Reason::Start, "open").await;
    run.to("end");
    run.paused(Reason::Step, "end").await;
    let since = Instant::now();
    let (mut from, mut parts, mut lines) = (1, 0, Vec::new());
    loop {
        let part = run.control.look(None, from).await.unwrap();
        assert!(part.to_string().len() < 8000, "{}", part.to_string().len());
        lines.extend(part["tree"].as_str().unwrap().lines().map(str::to_owned));
        parts += 1;
        let Some(next) = part["next"].as_u64() else {
            break;
        };
        from = next as usize;
    }
    println!("{parts} parts in {:?}", since.elapsed());
    assert!(
        lines[0].starts_with("1000 × li `ul > li`, others: \"Item 1 xxx"),
        "{}",
        lines[0]
    );
    let texts = lines
        .iter()
        .filter(|line| line.starts_with("p \"Text "))
        .count();
    assert_eq!(texts, 1000);
    assert!(lines.last().unwrap().contains("Text 999 "));
    assert!(parts > 5, "{parts}");
}

fn start_again(why: &str) -> Replaced {
    Replaced::StartAgain(why.into())
}

fn set(id: &str, value: &str) -> Value {
    json!({ "id": id, "do": "set", "fields": { "title": value } })
}

/// A loop over the shop's items, with these steps in it.
fn items(steps: Value) -> Value {
    json!([
        { "id": "open", "do": "goto", "url": "BASE/shop" },
        { "id": "items", "do": "each", "at": "li", "steps": steps },
        { "id": "last", "do": "stop" },
    ])
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_8_steps_are_added_moved_and_removed() {
    use Reason::{Start, Step};

    let name = json!({ "id": "name", "do": "extract", "fields": { "name": { "at": "b" } } });
    let save = json!({ "id": "save", "do": "emit" });
    let mut run = Session::start(items(json!([name, save]))).await;
    run.paused(Start, "open").await;
    run.to("name");
    run.paused(Step, "name items[0]").await;

    // After the current step, in the loop and after the loop.
    let mut steps = items(json!([name, set("new", "1"), save]));
    steps.as_array_mut().unwrap().insert(2, set("after", "x"));
    assert_eq!(run.replace(steps), Replaced::GoesOn);
    run.go(Resume::Over);
    run.paused(Step, "new items[0]").await;

    // What was after it is before it now, and has run already or not at all.
    let mut steps = items(json!([save, name, set("new", "2"), set("more", "3")]));
    steps.as_array_mut().unwrap().insert(2, set("after", "x"));
    assert_eq!(run.replace(steps.clone()), Replaced::GoesOn);
    run.go(Resume::Over);
    run.paused(Step, "more items[0]").await;
    assert_eq!(run.control.row().await.unwrap()["title"], "2");
    // The row has it under its old name now.
    let mut bot = run.bot.clone();
    let renamed = steps.to_string().replace("\"title\"", "\"heading\"");
    bot["steps"] = serde_json::from_str(&renamed).unwrap();
    let field = bot["output"].as_object_mut().unwrap().remove("title");
    bot["output"]["heading"] = field.unwrap();
    let gone = r#"the field "title" is gone"#;
    assert_eq!(run.replace_bot(&bot), start_again(gone));
    // The next iteration has the new steps from its start, and the same list of elements.
    run.go(Resume::Over);
    run.paused(Step, "save items[1]").await;
    run.go(Resume::Over);
    run.paused(Step, "name items[1]").await;

    // Others are removed. What does not fit changes nothing.
    let gone = r#"the step "name", where the run is, is gone"#;
    assert_eq!(run.replace(items(json!([save]))), start_again(gone));
    let moved = r#"the step "name", where the run is, is in other steps now"#;
    let within = json!({ "id": "in", "do": "within", "at": "b", "steps": [name] });
    assert_eq!(run.replace(items(json!([within]))), start_again(moved));
    let mut other = steps.clone();
    other[1] = json!({ "id": "items", "do": "within", "at": "ul", "steps": [name] });
    assert_eq!(run.replace(other), start_again(moved));
    let mut bot = run.bot.clone();
    bot["steps"] = steps.clone();
    bot["settings"] = json!({ "timeout": 1 });
    let changed = start_again("the bot's settings changed");
    assert_eq!(run.replace_bot(&bot), changed);
    assert!(run.control.step("more").is_ok());

    run.break_at("more", None).unwrap();
    run.break_at("after", None).unwrap();
    steps[1]["steps"] = json!([name]);
    assert_eq!(run.replace(steps), Replaced::GoesOn);
    assert_eq!(run.control.breakpoints(), [breakpoint("after", None)]);
    run.go(Resume::Over);
    run.paused(Reason::Breakpoint, "after").await;
    let error = run.control.step("more").unwrap_err();
    assert!(error.message.contains("more"), "{}", error.message);
    run.go(Resume::Continue);
    run.ended(1, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_8_new_steps_in_every_kind_of_step() {
    use Reason::{Start, Step};

    let run_in = |kind: &str, steps: Value| match kind {
        "within" => json!({ "do": "within", "at": "ul", "steps": steps }),
        "visit" => json!({ "do": "visit", "url": "BASE/more", "steps": steps }),
        "paginate" => json!({ "do": "paginate", "next": "#no", "max": 1, "steps": steps }),
        "while" => {
            json!({ "do": "while", "when": { "exists": "h1" }, "max": 1, "steps": steps })
        }
        "each_option" => json!({ "do": "each_option", "at": "select", "max": 1, "steps": steps }),
        "if" => json!({ "do": "if", "when": { "exists": "h1" }, "steps": steps }),
        "else" => {
            json!({ "do": "if", "when": { "exists": "h6" }, "steps": [], "else": steps })
        }
        _ => {
            json!({ "do": "try", "any": [[{ "id": "no", "do": "click", "at": "#no", "timeout": 50 }], steps] })
        }
    };
    let kinds = [
        "within",
        "visit",
        "paginate",
        "while",
        "each_option",
        "if",
        "else",
        "try",
    ];
    let runs = kinds.map(|kind| {
        tokio::spawn(async move {
            let bot = |steps: Value, last: Value| {
                let mut holder = run_in(kind, steps);
                holder["id"] = "in".into();
                let open = json!({ "id": "open", "do": "goto", "url": "BASE/sizes" });
                json!([open, holder, last])
            };
            let last = json!({ "id": "last", "do": "emit" });
            let mut run = Session::start(bot(json!([set("a", "a")]), last.clone())).await;
            run.paused(Start, "open").await;
            run.to("a");
            let Told::Paused(Step, at) = run.told().await else {
                panic!("{kind}");
            };
            assert!(at.starts_with('a'), "{kind} {at}");
            let steps = bot(json!([set("a", "a"), set("b", "b")]), set("c", "c"));
            assert_eq!(run.replace(steps), Replaced::GoesOn, "{kind}");
            for next in ["b", "c"] {
                run.go(Resume::Over);
                let Told::Paused(Step, at) = run.told().await else {
                    panic!("{kind}");
                };
                assert!(at.starts_with(next), "{kind} {at}");
            }
            run.go(Resume::Continue);
            run.ended(0, None).await;
        })
    });
    for run in runs {
        run.await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_2_breakpoints_in_while_and_each_option() {
    use Reason::{Start, Step};

    let steps = |more: Value| {
        json!([
            { "id": "open", "do": "goto", "url": "BASE/sizes" },
            { "id": "again", "do": "while", "when": { "exists": "h1" }, "max": 3, "steps": [set("n", "${loop.index}")] },
            { "id": "sizes", "do": "each_option", "at": "select", "steps": more },
        ])
    };
    let size = set("size", "${loop.option}");
    let mut run = Session::start(steps(json!([size]))).await;
    run.paused(Start, "open").await;
    run.break_at("n", Some("again[2]")).unwrap();
    run.break_at("size", Some("sizes[1]")).unwrap();
    run.go(Resume::Continue);
    run.paused(Reason::Breakpoint, "n again[2]").await;
    run.go(Resume::Out);
    run.paused(Step, "sizes").await;
    run.go(Resume::Step);
    run.paused(Step, "size sizes[0]").await;
    // The new step runs for this option and the next.
    let save = json!({ "id": "save", "do": "emit" });
    assert_eq!(run.replace(steps(json!([size, save]))), Replaced::GoesOn);
    run.go(Resume::Over);
    run.paused(Step, "save sizes[0]").await;
    assert_eq!(run.control.row().await.unwrap()["title"], "Small");
    run.go(Resume::Continue);
    run.paused(Reason::Breakpoint, "size sizes[1]").await;
    run.go(Resume::Over);
    run.paused(Step, "save sizes[1]").await;
    assert_eq!(run.control.row().await.unwrap()["title"], "Large");
    run.go(Resume::Continue);
    run.ended(2, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_8_a_bot_grows_at_its_end() {
    use Reason::{End, Error, Start, Step};

    let open = json!({ "id": "open", "do": "goto", "url": "BASE/shop" });
    let mut run = Session::start(json!([open])).await;
    run.control.pause_at_end(true);
    run.paused(Start, "open").await;
    run.go(Resume::Over);
    run.paused(End, "open").await;
    // The page is there to try things.
    let found = run.control.find(json!("li")).await.unwrap();
    assert_eq!(found["matched"], 2);

    // With a field that the bot did not have.
    let mut bot = run.bot.clone();
    bot["output"] = json!({ "price": { "type": "integer" } });
    let price = |at: &str| json!({ "id": "price", "do": "extract", "timeout": 50, "fields": { "price": { "at": at } } });
    bot["steps"] = json!([open, price("u")]);
    assert_eq!(run.replace_bot(&bot), Replaced::GoesOn);
    run.go(Resume::Continue);
    run.paused(Error, "price").await;
    let save = json!({ "id": "save", "do": "emit" });
    bot["steps"] = json!([open, price("i"), save]);
    assert_eq!(run.replace_bot(&bot), Replaced::GoesOn);
    run.go(Resume::Retry);
    run.paused(Step, "save").await;
    run.go(Resume::Over);
    run.paused(End, "save").await;
    assert_eq!(run.control.row().await.unwrap(), json!({ "price": "5" }));
    // Nothing was added.
    run.go(Resume::Continue);
    run.ended(1, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_8_starting_again_keeps_the_cookies() {
    let base = common::serve(&[("/", 200, "<h1>Shop</h1>")]).await;
    let bot = |code: &str, settings: Value| {
        let bot = json!({
            "rado": 1, "name": "test", "output": { "cookie": { "type": "string" } },
            "settings": settings,
            "steps": [
                { "id": "open", "do": "goto", "url": base },
                { "id": "js", "do": "js", "code": code, "to": "row.cookie" },
                { "id": "save", "do": "emit" },
            ],
        });
        Bot::parse(&bot.to_string()).unwrap()
    };
    let none = serde_json::Map::new();
    let first = bot(
        "window.open('/'); return document.cookie = 'a=1'",
        json!({}),
    );
    let second = bot(
        "return document.cookie + window.set",
        json!({ "initScript": "window.set = 'once'", "locale": "fr-FR" }),
    );
    let (first, second) = (
        Plan::new(&first, &none).unwrap(),
        Plan::new(&second, &none).unwrap(),
    );
    let mut session = rado_run::Session::open(&first, &Default::default())
        .await
        .unwrap();
    let mut rows = Vec::new();
    let mut on_event = |event: Event<'_>| {
        if let Event::Row { row, .. } = event {
            rows.push(row["cookie"].clone());
        }
        Next::Continue(())
    };
    let options = Options::default();
    let summary = first.run(session.page(), &options, &mut on_event).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    let old = session.page().clone();
    session.start_again(&second).await.unwrap();
    assert!(old.is_closed());
    assert_eq!(session.page().context().pages().len(), 1);
    assert_eq!(session.ignored_settings, ["locale"]);
    let summary = second.run(session.page(), &options, &mut on_event).await;
    assert!(summary.error.is_none(), "{:?}", summary.error);
    assert_eq!(rows, ["a=1", "a=1once"]);
    session.close().await;
}

/// A step that was just added holds no steps, and those to come are tried in it.
#[tokio::test(flavor = "multi_thread")]
async fn dbg_8_a_bot_grows_inside_an_empty_step() {
    use Reason::{End, Inside, Start, Step};

    let steps = |inner: Value| {
        json!([
            { "id": "open", "do": "goto", "url": "BASE/" },
            { "id": "items", "do": "each", "at": "ul:first-of-type li", "steps": [
                { "id": "more", "do": "visit", "url": "BASE/more", "steps": inner },
                { "id": "save", "do": "emit" } ] },
        ])
    };
    let mut run = Session::start(steps(json!([]))).await;
    run.control.pause_at_end(true);
    run.paused(Start, "open").await;
    run.go(Resume::To("more".into()));
    run.paused(Step, "more items[0]").await;
    run.go(Resume::Step);
    run.paused(Inside, "more items[0]").await;
    let title = json!({ "id": "title", "do": "extract", "fields": { "title": { "at": "h1" } } });
    let wait = json!({ "id": "wait", "do": "wait", "for": { "exists": "h1" } });
    let mut bot = run.bot.clone();
    bot["steps"] = steps(json!([title, wait]));
    assert!(!run.control.passed("title").unwrap(), "it is not there yet");
    assert_eq!(run.replace_bot(&bot), Replaced::GoesOn);
    // It is on the page that was opened.
    run.control.run(title).await.unwrap();
    assert!(!run.control.passed("wait").unwrap(), "another is next");
    assert!(run.control.passed("title").unwrap());
    run.go(Resume::Step);
    run.paused(Step, "wait items[0]").await;
    run.go(Resume::Over);
    run.paused(Step, "save items[0]").await;
    let row = run.control.row().await.unwrap();
    assert!(row["title"].is_string(), "{row}");
    run.go(Resume::Continue);
    run.paused(End, "items").await;
    run.go(Resume::Continue);
    run.ended(2, None).await;

    // It is not stepped into by going over it, and not at all without being asked to.
    for at_end in [true, false] {
        let mut run = Session::start(steps(json!([]))).await;
        run.control.pause_at_end(at_end);
        run.paused(Start, "open").await;
        run.go(Resume::To("more".into()));
        run.paused(Step, "more items[0]").await;
        run.go(if at_end { Resume::Over } else { Resume::Step });
        run.paused(Step, "save items[0]").await;
    }
}
