//! A page as a person sees and uses it.
#![cfg(feature = "integration")]

mod common;

use std::time::{Duration, Instant};

use common::{html, serve};
use rado_cdp::{Act, Page};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// A person at a page.
struct Person {
    page: Page,
    acts: UnboundedSender<Act>,
}

impl Person {
    async fn at(url: &str) -> Self {
        let page = common::page().await.unwrap();
        page.goto(url).await.unwrap();
        let (acts, mut done) = unbounded_channel();
        let used = page.clone();
        tokio::spawn(async move { used.follow(&mut done, || {}).await });
        // Drags are taken over first.
        tokio::time::sleep(Duration::from_millis(100)).await;
        Self { page, acts }
    }

    fn does(&self, act: Act) {
        self.acts.send(act).unwrap();
    }

    fn moves(&self, x: f64, y: f64, buttons: i64) {
        self.does(Act::Move {
            x,
            y,
            buttons,
            modifiers: 0,
        });
    }

    fn button(&self, x: f64, y: f64, button: i64, is_down: bool) {
        let (count, modifiers) = (1, 0);
        let buttons = match (is_down, button) {
            (false, _) => 0,
            (true, 0) => 1,
            (true, _) => 2,
        };
        self.does(match is_down {
            true => Act::Down {
                x,
                y,
                button,
                buttons,
                count,
                modifiers,
            },
            false => Act::Up {
                x,
                y,
                button,
                buttons,
                count,
                modifiers,
            },
        });
    }

    fn clicks(&self, x: f64, y: f64) {
        self.moves(x, y, 0);
        self.button(x, y, 0, true);
        self.button(x, y, 0, false);
    }

    fn drags(&self, from: (f64, f64), to: (f64, f64)) {
        self.moves(from.0, from.1, 0);
        self.button(from.0, from.1, 0, true);
        for i in 1..=10 {
            let t = f64::from(i) / 10.0;
            let at = |a: f64, b: f64| a + (b - a) * t;
            self.moves(at(from.0, to.0), at(from.1, to.1), 1);
        }
        self.button(to.0, to.1, 0, false);
    }

    fn presses(&self, key: &str, code: &str, key_code: i64, modifiers: i64) {
        for is_down in [true, false] {
            self.does(Act::Key {
                is_down,
                key: key.into(),
                code: code.into(),
                key_code,
                location: 0,
                is_repeat: false,
                modifiers,
            });
        }
    }

    /// Waits until an expression has a value.
    async fn sees(&self, expression: &str, value: &str) {
        let expression = format!("String({expression})");
        let mut now = String::new();
        for _ in 0..60 {
            now = self.page.evaluate(&expression).await.unwrap();
            if now == value {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(now, value, "{expression}");
    }
}

const FIELD: &str =
    "<body style='margin:0'><textarea id=t style='width:400px;height:100px'></textarea>";

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_the_mouse_clicks_scrolls_and_drags() {
    let body = "<body style='margin:0;height:4000px'>
        <p id=text style='position:absolute;top:100px;left:0;width:600px;margin:0;font:20px monospace'>some words to select</p>
        <div id=from draggable=true style='position:absolute;top:200px;width:80px;height:80px;background:red'></div>
        <div id=to style='position:absolute;top:200px;left:300px;width:80px;height:80px;background:blue'></div>
        <script>
        let log = [];
        addEventListener('click', (e) => log.push('click'));
        addEventListener('contextmenu', (e) => log.push('menu'));
        document.querySelector('#from').addEventListener('dragstart', (e) => e.dataTransfer.setData('text/plain', 'box'));
        const to = document.querySelector('#to');
        to.addEventListener('dragover', (e) => e.preventDefault());
        to.addEventListener('drop', (e) => { e.preventDefault(); log.push('drop ' + e.dataTransfer.getData('text/plain')); });
        </script>";
    let person = Person::at(&html(body)).await;
    person.clicks(500.0, 50.0);
    person.sees("log", "click").await;
    person.moves(500.0, 50.0, 0);
    person.button(500.0, 50.0, 2, true);
    person.button(500.0, 50.0, 2, false);
    person.sees("log", "click,menu").await;
    // The menu that Chrome would open is in nobody's way.
    person.clicks(500.0, 50.0);
    person.sees("log", "click,menu,click").await;

    person.drags((1.0, 110.0), (400.0, 110.0));
    person.sees("getSelection()", "some words to select").await;
    let copied = person.page.take_selected(false).await.unwrap();
    assert_eq!(copied, "some words to select");
    person.page.evaluate::<()>("log = []").await.unwrap();

    person.drags((40.0, 240.0), (340.0, 240.0));
    person.sees("log", "drop box").await;
    person.clicks(500.0, 50.0);
    person.sees("log", "drop box,click").await;
    // Let go sooner than the page says that there is something to drag.
    person.moves(40.0, 240.0, 0);
    person.button(40.0, 240.0, 0, true);
    person.moves(340.0, 240.0, 1);
    person.button(340.0, 240.0, 0, false);
    person
        .sees("log.filter((l) => l === 'drop box').length", "2")
        .await;

    for _ in 0..20 {
        person.does(Act::Wheel {
            x: 500.0,
            y: 300.0,
            delta_x: 0.0,
            delta_y: 50.0,
            modifiers: 0,
        });
    }
    person.sees("scrollY", "1000").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_the_keyboard_writes_in_any_language() {
    let person = Person::at(&html(FIELD)).await;
    person.clicks(50.0, 50.0);
    for (key, code, number) in [("H", "KeyH", 72), ("ä", "Quote", 222), ("я", "KeyZ", 90)] {
        person.presses(key, code, number, 0);
    }
    person.presses("Enter", "Enter", 13, 0);
    for text in ["に", "にほ", "にほん"] {
        person.does(Act::Compose { text: text.into() });
    }
    person.sees("t.value", "Häя\nにほん").await;
    person.does(Act::Insert {
        text: "日本".into(),
    });
    person.does(Act::Insert {
        text: "🙂".into()
    });
    person.sees("t.value", "Häя\n日本🙂").await;
    // One that is given up leaves nothing.
    person.does(Act::Compose { text: "x".into() });
    person.does(Act::Compose { text: "".into() });
    person.does(Act::Insert { text: "".into() });
    person.presses("Backspace", "Backspace", 8, 0);
    person.sees("t.value", "Häя\n日本").await;

    let control = if cfg!(target_os = "macos") { 4 } else { 2 };
    person.presses("a", "KeyA", 65, control);
    person.sees("t.selectionEnd - t.selectionStart", "6").await;
    let cut = person.page.take_selected(true).await.unwrap();
    assert_eq!(cut, "Häя\n日本");
    person.sees("t.value", "").await;
    person.page.paste("one\ntwo").await.unwrap();
    person.sees("t.value", "one\ntwo").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_pages_can_copy_and_paste_themselves() {
    let body = format!(
        "{FIELD}<input id=p type=password value=secret><script>
        let pasted = '';
        addEventListener('copy', (e) => {{ e.clipboardData.setData('text/plain', 'theirs'); e.preventDefault(); }});
        addEventListener('paste', (e) => {{ pasted = e.clipboardData.getData('text/plain'); e.preventDefault(); }});
        t.focus();</script>"
    );
    let person = Person::at(&html(&body)).await;
    assert_eq!(person.page.take_selected(false).await.unwrap(), "theirs");
    person.page.paste("mine").await.unwrap();
    person.sees("pasted + t.value", "mine").await;
    person
        .page
        .evaluate::<()>("(p.focus(), p.select())")
        .await
        .unwrap();
    assert_eq!(person.page.take_selected(false).await.unwrap(), "");
}

/// One of another site is in a process of its own.
#[tokio::test(flavor = "multi_thread")]
async fn edt_11_iframes_get_the_mouse_and_keyboard() {
    let inner = serve(&[("/", 200, FIELD)]).await;
    let inner = inner.replace("127.0.0.1", "localhost");
    let body = format!(
        "<body style='margin:0'><iframe src='{inner}' style='border:0;width:600px;height:300px'></iframe>"
    );
    let outer = serve(&[("/", 200, &body)]).await;
    let person = Person::at(&outer).await;
    let frame = person.page.frames().into_iter().nth(1).unwrap();
    // Chrome sends the mouse there only once it has drawn the iframe.
    for _ in 0..40 {
        person.clicks(50.0, 50.0);
        tokio::time::sleep(Duration::from_millis(50)).await;
        if frame
            .evaluate("document.activeElement === t")
            .await
            .unwrap()
        {
            break;
        }
    }
    person.presses("a", "KeyA", 65, 0);
    person.does(Act::Compose { text: "に".into() });
    person.does(Act::Insert { text: "日".into() });
    tokio::time::sleep(Duration::from_millis(500)).await;
    person.page.paste("b").await.unwrap();
    let mut value = String::new();
    for _ in 0..40 {
        value = frame.evaluate("t.value").await.unwrap();
        if value == "a日b" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(value, "a日b");
    frame.evaluate::<()>("t.select()").await.unwrap();
    assert_eq!(person.page.take_selected(false).await.unwrap(), "a日b");
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_pictures_follow_the_page() {
    let body = "<body style='margin:0;height:20000px;background:linear-gradient(red,blue)'>";
    let person = Person::at(&html(body)).await;
    let mut pictures = person.page.pictures().await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(5), pictures.next()).await;
    assert!(first.unwrap().unwrap().starts_with(&[0xff, 0xd8]));

    let acts = person.acts.clone();
    let turning = tokio::spawn(async move {
        for _ in 0..125 {
            let _ = acts.send(Act::Wheel {
                x: 100.0,
                y: 100.0,
                delta_x: 0.0,
                delta_y: 30.0,
                modifiers: 0,
            });
            tokio::time::sleep(Duration::from_millis(16)).await;
        }
    });
    let since = Instant::now();
    let mut count = 0;
    while since.elapsed() < Duration::from_secs(2) {
        let next = tokio::time::timeout(Duration::from_secs(1), pictures.next());
        next.await.expect("it is scrolling").unwrap();
        count += 1;
    }
    turning.await.unwrap();
    eprintln!("{count} pictures in 2 seconds");
    // Other tests run at the same time. How quick it must be is tested in the editor.
    assert!(count >= 10, "{count} pictures in 2 seconds");
    pictures.stop().await;
    let page = person.page.clone();
    let mut pictures = page.pictures().await.unwrap();
    assert!(pictures.next().await.is_some());
    page.close().await.unwrap();
    let ends = async { while pictures.next().await.is_some() {} };
    tokio::time::timeout(Duration::from_secs(5), ends)
        .await
        .expect("a page that is closed has no more pictures");
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_pickers_are_told_of_and_answered() {
    let body = "<body style='margin:0'><style>:is(select, input) { position:absolute; left:0; width:150px; height:30px }</style>
        <select id=s><option>a<optgroup label=more><option>b<option disabled>c</optgroup></select>
        <input id=c type=color style='top:50px'><input id=d type=date style='top:100px'>
        <select id=many multiple style='top:150px;height:80px'><option>x<option>y</select>
        <script>const log = []; onchange = (e) => log.push(e.target.id + e.target.value);</script>";
    let person = Person::at(&html(body)).await;
    let page = &person.page;
    let open = async || {
        for _ in 0..40 {
            if let Some(picker) = page.open_picker().await.unwrap() {
                return picker;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no picker is open");
    };
    assert!(page.open_picker().await.unwrap().is_none());
    person.clicks(50.0, 15.0);
    let list = open().await;
    assert_eq!(list.about["kind"], "list");
    assert_eq!(list.about["box"], serde_json::json!([0, 0, 150, 30]));
    let second = &list.about["options"][1];
    assert_eq!(
        (&second["text"], &second["group"]),
        (&"b".into(), &"more".into())
    );
    assert_eq!(list.about["options"][2]["disabled"], true);
    list.close(Some(&1.into())).await.unwrap();
    person.sees("log", "sb").await;
    assert!(page.open_picker().await.unwrap().is_none());
    // Closed without choosing.
    person.presses(" ", "Space", 32, 0);
    open().await.close(None).await.unwrap();
    person.sees("log", "sb").await;
    assert!(page.open_picker().await.unwrap().is_none());

    person.clicks(50.0, 65.0);
    let color = open().await;
    assert_eq!(color.about["value"], "#000000");
    color.close(Some(&"#ff0000".into())).await.unwrap();
    person.sees("log", "sb,c#ff0000").await;
    assert!(page.open_picker().await.unwrap().is_none());

    person.clicks(137.0, 115.0);
    let date = open().await;
    assert_eq!(date.about["kind"], "date");
    date.close(Some(&"2026-12-25".into())).await.unwrap();
    person.sees("log", "sb,c#ff0000,d2026-12-25").await;
    assert!(page.open_picker().await.unwrap().is_none());
    // One that is drawn in the page.
    person.clicks(20.0, 160.0);
    person.sees("many.value", "x").await;
    assert!(page.open_picker().await.unwrap().is_none());
}

/// Copying is no act, but keys before and after it keep their order.
#[tokio::test(flavor = "multi_thread")]
async fn edt_11_copying_and_pasting_take_their_turn() {
    // Keys that the page takes its time over.
    let body = "<textarea id=t autofocus></textarea><script>
        t.onkeydown = () => { const until = performance.now() + 100; while (performance.now() < until); }</script>";
    let person = Person::at(&html(body)).await;
    let page = &person.page;
    page.evaluate::<Option<()>>("t.focus()").await.unwrap();
    person.presses("a", "KeyA", 65, 0);
    let (turn, mut taken) = Act::turn();
    person.does(turn);
    person.presses("b", "KeyB", 66, 0);
    taken.comes().await;
    assert_eq!(page.evaluate::<String>("t.value").await.unwrap(), "a");
    page.paste("-").await.unwrap();
    drop(taken);
    person.sees("t.value", "a-b").await;
}
