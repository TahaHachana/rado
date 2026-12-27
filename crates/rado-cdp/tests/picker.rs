//! Choosing elements with the mouse (EDT-4).
#![cfg(feature = "integration")]

mod common;

use std::time::Duration;

use common::serve;
use rado_cdp::{Page, Picker};

const PAGE: &str = "<!doctype html><title>a</title>
<style>iframe { width: 200px; height: 60px; border: 0; display: block } a, button { display: inline-block; height: 30px }</style>
<script>
  heard = [];
  for (const type of ['mousemove', 'mouseover', 'mousedown', 'mouseup', 'click', 'pointerdown', 'pointermove', 'focusin', 'auxclick', 'contextmenu'])
    addEventListener(type, () => heard.push(type), true);
  new MutationObserver((changes) => { if (window.ready) heard.push('changed'); }).observe(document, { subtree: true, childList: true, attributes: true });
</script>
<a id=link href=/elsewhere>Link</a> <button id=button>Button</button> <button id=off disabled>Off</button>
<div id=open></div><div id=closed></div>";

async fn pick(page: &Page, picker: &mut Picker, x: f64, y: f64) -> (String, String) {
    page.mouse().click(x, y, Default::default()).await.unwrap();
    let picked = tokio::time::timeout(Duration::from_secs(10), picker.next()).await;
    let picked = picked.expect("it is picked").element(page).await.unwrap();
    let (frame, element) = picked.expect("it is there");
    let id = element
        .evaluate("function() { return this.id; }", &[])
        .await
        .unwrap();
    (frame.url(), id)
}

/// The middle of the element that an expression gives, inside its frame.
async fn middle(page: &Page, element: &str) -> (f64, f64) {
    let script = format!(
        "(() => {{ const r = ({element}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()"
    );
    page.evaluate(&script).await.unwrap()
}

/// What `::before` draws, such as the arrow of a font of icons, is no element of the document.
#[tokio::test(flavor = "multi_thread")]
async fn edt_4_an_icon_is_picked_by_its_element() {
    let icon = "<!doctype html><style>body { margin: 0 } i::before { content: '>'; font-size: 40px } i::after { content: ''; display: inline-block; width: 40px; height: 40px }</style>";
    let inner = format!("{icon}<a href=/2><i id=inner></i></a>");
    let html = format!(
        "{icon}<div style='height: 900px'></div><a href=/2><i id=next></i></a><iframe id=in src=/inner style='border: 0; display: block; height: 80px'></iframe>"
    );
    let base = serve(&[("/", 200, &html), ("/inner", 200, &inner)]).await;
    let page = common::page().await.unwrap();
    page.goto(&base).await.unwrap();
    page.evaluate::<()>("scrollTo(0, 500)").await.unwrap();
    let mut picker = page.pick().await.unwrap();
    let (x, y): (f64, f64) = page
        .evaluate("(() => { const r = document.querySelector('a').getBoundingClientRect(); return [r.x, r.y + r.height / 2]; })()")
        .await
        .unwrap();
    for x in [x + 8.0, x + 45.0] {
        let (_, picked) = pick(&page, &mut picker, x, y).await;
        assert_eq!(picked, "next", "{x}");
    }
    let (_, y) = middle(&page, "document.getElementById('in')").await;
    let (frame, picked) = pick(&page, &mut picker, 8.0, y - 10.0).await;
    assert_eq!((picked.as_str(), frame), ("inner", format!("{base}/inner")));
    picker.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edt_4_elements_are_picked_without_the_page_noticing() {
    let inner = "<!doctype html><style>body { margin: 0 } button { width: 200px; height: 60px }</style><button id=inner onclick='this.textContent = 1'>I</button>";
    let base = serve(&[("/", 200, PAGE), ("/inner", 200, inner)]).await;
    let other = base.replace("127.0.0.1", "other.localhost");
    let page = common::page().await.unwrap();
    page.goto(&base).await.unwrap();
    page.evaluate::<()>(&format!(
        "(async () => {{
            for (const [id, mode] of [['open', 'open'], ['closed', 'closed']]) {{
                document.getElementById(id).attachShadow({{ mode }}).innerHTML = `<button id=in-${{id}}>S</button>`;
            }}
            for (const [id, base] of [['same', '{base}'], ['other', '{other}']]) {{
                const f = document.createElement('iframe');
                [f.id, f.src] = [id, base + '/inner'];
                document.body.append(f);
                await new Promise((r) => f.onload = r);
            }}
            window.ready = true;
        }})()"
    ))
    .await
    .unwrap();
    // An iframe in a process of its own takes part a moment after it is there. Until then, clicks in
    // it still reach the site.
    let inner = page.frame_locator("#other").locator("#inner");
    assert_eq!(inner.text_content().await.unwrap().as_deref(), Some("I"));
    let mut picker = page.pick().await.unwrap();
    let shadow = "document.getElementById('open').shadowRoot.firstChild";
    for (element, id, url) in [
        ("link", "link", &base),
        ("button", "button", &base),
        ("off", "off", &base),
        (shadow, "in-open", &base),
        ("document.getElementById('closed')", "closed", &base),
        ("same", "inner", &format!("{base}/inner")),
        ("other", "inner", &format!("{other}/inner")),
    ] {
        let expression = match element.starts_with("document") {
            true => element.to_owned(),
            false => format!("document.getElementById('{element}')"),
        };
        let (x, y) = middle(&page, &expression).await;
        // At the start, where the button in the closed root is.
        let x = if id == "closed" { 15.0 } else { x };
        let (found, picked) = pick(&page, &mut picker, x, y).await;
        assert_eq!(
            (picked.as_str(), found.trim_end_matches('/')),
            (id, url.as_str()),
            "{element}"
        );
    }
    let heard: Vec<String> = page.evaluate("heard").await.unwrap();
    assert_eq!(heard, Vec::<String>::new());
    assert_eq!(inner.text_content().await.unwrap().as_deref(), Some("I"));

    // The page has the mouse again afterwards.
    picker.stop().await;
    inner.click().await.unwrap();
    assert_eq!(inner.text_content().await.unwrap().as_deref(), Some("1"));
    page.locator("#button").click().await.unwrap();
    let heard: Vec<String> = page.evaluate("heard").await.unwrap();
    assert!(heard.contains(&"click".to_owned()), "{heard:?}");
}
