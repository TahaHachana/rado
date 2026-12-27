//! How quick the editor is (EDT-10, EDT-11). These have a program of their own, since nothing else may
//! run at the same time.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;
mod open;

use std::time::Duration;

use common::serve;
use open::Open;
use serde_json::{Value, json};

const IDLE: Duration = Duration::from_secs(60);

/// Held by the test that runs.
static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Computers that are shared, such as those of CI, are slower than that of a person.
fn slack() -> f64 {
    if std::env::var_os("CI").is_some() {
        4.0
    } else {
        1.0
    }
}

impl Open {
    /// Where a place in the site is in the editor.
    async fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let script = format!(
            "(() => {{ const c = document.getElementById('picture'), b = c.getBoundingClientRect(), s = b.width / c.width;
                return [b.left + {x} * s, b.top + {y} * s]; }})()"
        );
        self.tab.evaluate(&script).await.unwrap()
    }

    /// Waits until an expression in the editor's page is true.
    async fn until(&self, expression: &str) {
        for _ in 0..200 {
            if self.tab.evaluate::<bool>(expression).await.unwrap() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never true: {expression}");
    }

    /// Waits for the title of the page that shows.
    async fn is_titled(&self, title: &str) {
        let title = Value::from(title);
        self.until(&format!(
            "(() => {{ const e = document.getElementById('site-tabs'); return e.selectedOptions[0]?.text === {title}; }})()"
        ))
        .await;
    }

    async fn end(self) {
        self.stop.notify_one();
        self.ended().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_11_the_picture_is_quick() {
    let _alone = ALONE.lock().await;
    let body = "<!doctype html><title>start</title><body style='margin:0;height:9000px;background:linear-gradient(#fff,#8cf)'>
        <div id=light style='position:absolute;top:350px;left:0;width:1280px;height:300px;background:#000'></div>
        <script>light.onmousedown = () => light.style.background = light.style.background === 'white' ? '#000' : 'white';</script>";
    let site = serve(&[("/", 200, body)]).await;
    let open = Open::new(
        "live-quick",
        Some(json!({ "rado": 1, "name": "quick", "steps": [] })),
        IDLE,
    )
    .await;
    open.has("#window", "Chrome is open").await;
    open.tab.locator("#address").fill(&site).await.unwrap();
    open.press(&["Enter"]).await;
    open.is_titled("start").await;
    // The title can come before the picture, and a place in the site is only known with that.
    let shows = "(() => {
        const picture = document.getElementById('picture');
        const small = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
        const light = (y) => { small.drawImage(picture, 640, y, 1, 1, 0, 0, 1, 1); return small.getImageData(0, 0, 1, 1).data[0] > 128; };
        return picture.width === 1280 && light(100) && !light(500);
    })()";
    open.until(shows).await;
    let (x, y) = open.at(640.0, 500.0).await;
    // From the press in the editor to the frame that has its result.
    let watch = "(() => {
        window.times = [];
        const picture = document.getElementById('picture');
        const small = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
        const light = () => { small.drawImage(picture, 640, 500, 1, 1, 0, 0, 1, 1); return small.getImageData(0, 0, 1, 1).data[0] > 128; };
        picture.addEventListener('mousedown', () => {
            const [since, was] = [performance.now(), light()];
            const look = () => light() === was ? requestAnimationFrame(look) : times.push(performance.now() - since);
            look();
        }, true);
        window.frames_ = 0;
        const { transferFromImageBitmap } = ImageBitmapRenderingContext.prototype;
        ImageBitmapRenderingContext.prototype.transferFromImageBitmap = function (b) { frames_++; return transferFromImageBitmap.call(this, b); };
        return true;
    })()";
    assert!(open.tab.evaluate::<bool>(watch).await.unwrap());
    for i in 1..=15 {
        let click = open.tab.mouse().click(x, y, Default::default());
        click.await.unwrap();
        open.until(&format!("times.length === {i}")).await;
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    let mut times: Vec<f64> = open.tab.evaluate("times").await.unwrap();
    times.sort_by(f64::total_cmp);
    eprintln!("a change shows after {times:.0?} ms");

    let before: usize = open.tab.evaluate("frames_").await.unwrap();
    let since = std::time::Instant::now();
    // Wheels do not wait for the page, so neither does this.
    let mut turns = tokio::task::JoinSet::new();
    let mut often = tokio::time::interval(Duration::from_millis(12));
    while since.elapsed() < Duration::from_secs(2) {
        often.tick().await;
        let mouse = open.tab.mouse().clone();
        turns.spawn(async move { mouse.wheel(0.0, 20.0).await.unwrap() });
    }
    turns.join_all().await;
    let count: usize = open.tab.evaluate("frames_").await.unwrap();
    let rate = (count - before) as f64 / since.elapsed().as_secs_f64();
    eprintln!("{rate:.0} pictures a second");
    let slack = slack();
    assert!(times[times.len() / 2] < 100.0 * slack, "{times:?}");
    assert!(rate >= 30.0 / slack, "{rate}");
    open.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_10_a_change_shows_at_once_with_300_steps() {
    let _alone = ALONE.lock().await;
    let steps = (0..60).map(|i| {
        let inner = (0..4).map(|j| json!({ "id": format!("s{i}-{j}"), "do": "extract", "fields": { "a": { "at": "b" } } }));
        json!({ "id": format!("s{i}"), "do": "each", "at": "li", "steps": inner.collect::<Vec<_>>() })
    });
    let bot = json!({ "rado": 1, "name": "a", "output": { "a": { "type": "string" } }, "steps": steps.collect::<Vec<_>>() });
    let open = Open::new("large", Some(bot), IDLE).await;
    open.has("#saved", "Saved").await;
    open.select("s30-2").await;
    // Until it is drawn. The best of several, since a computer has other things to do too.
    let script = "(async () => {
        const times = [];
        document.querySelector('[data-act=copy]').click();
        for (let i = 0; i < 8; i++) {
            await new Promise(requestAnimationFrame);
            const start = performance.now();
            document.querySelector(i % 2 ? '[data-act=paste]' : '[data-act=up]').click();
            document.querySelector('#tree').getBoundingClientRect();
            times.push(performance.now() - start);
        }
        return Math.min(...times);
    })()";
    // As a list, and as a graph (EDT-13).
    for shown in ["list", "graph"] {
        let time: f64 = open.tab.evaluate(script).await.unwrap();
        assert!(time < 100.0 * slack(), "{shown}: {time} ms");
        println!("a change in the {shown} takes {time} ms");
        open.tab.locator("#as-graph").click().await.unwrap();
    }
    open.saved().await;
    open.stop.notify_one();
    open.ended().await;
}

/// A run with 10,000 steps does not slow the graph down (EDT-14).
#[tokio::test(flavor = "multi_thread")]
async fn edt_14_a_long_run_does_not_slow_the_graph() {
    let _alone = ALONE.lock().await;
    let page = "<body><script>for (let i = 0; i < 5000; i++) document.body.append(document.createElement('p'))</script>";
    let url = serve(&[("/", 200, page)]).await;
    // Many steps to draw as well.
    let after = (0..296).map(|i| json!({ "id": format!("s{i}"), "do": "wait", "ms": 0 }));
    let mut steps = vec![
        json!({ "id": "open", "do": "goto", "url": url }),
        json!({ "id": "all", "do": "each", "at": "p", "steps": [
            { "id": "read", "do": "extract", "fields": { "text": {} } },
            { "id": "out", "do": "emit" },
        ] }),
    ];
    steps.extend(after);
    let bot = json!({ "rado": 1, "name": "long", "output": { "text": { "type": "string" } }, "steps": steps });
    let open = Open::new("graph-long", Some(bot), IDLE).await;
    open.has("#window", "Chrome is open").await;
    open.tab.locator("#as-graph").click().await.unwrap();
    // How long the page is busy with one thing, from the start to the end of the run.
    let script = "(async () => {
        const state = document.getElementById('run-state');
        const sign = () => [...document.querySelectorAll('#tree > *')].find((e) => e.querySelector('.id').textContent === 'all').lastElementChild.textContent;
        const seen = new Set();
        document.querySelector('#starts [data-start=\"\"]').click();
        let worst = 0;
        let last = performance.now();
        const channel = new MessageChannel();
        while (!state.textContent.startsWith('All steps ran')) {
            await new Promise((done) => { channel.port1.onmessage = done; channel.port2.postMessage(0); });
            const now = performance.now();
            if (state.textContent === 'Running') { worst = Math.max(worst, now - last); seen.add(sign()); }
            last = now;
        }
        return [worst, seen.size, sign()];
    })()";
    let (worst, seen, sign): (f64, usize, String) = open.tab.evaluate(script).await.unwrap();
    eprintln!("busy for {worst:.0} ms at most, and showed {seen} counts");
    assert_eq!(sign, "↻ 5000");
    assert!(seen > 3, "{seen}");
    assert!(worst < 100.0 * slack(), "{worst}");
    open.end().await;
}
