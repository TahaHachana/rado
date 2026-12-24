//! Selectors on real pages (section 3 of the spec).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::selector::Query;
use rado_cdp::Page;
use rado_run::select::{Error, Found, Scope, find};

const PAGE: &str = r##"
<h1 id="title">Laptops</h1>
<table>
  <tr id="r1"><td id="l1"><span id="s1">CPU</span></td><td id="v1"><span id="x1">8 cores</span></td></tr>
  <tr id="r2"><td id="l2"><span id="s2">Installed
     ram</span></td><td id="v2"><span id="x2">16 GB</span><b><span id="x3">fast</span></b></td></tr>
</table>
<ul id="list">
  <li id="a" class="on"><a id="a1" href="#">One</a></li>
  <li id="b" style="display:none"><a id="b1" href="#">Two</a></li>
  <li id="c" class="on"><a id="c1" href="#">Three (3)</a><div id="deep"><a id="c2" href="#">it's "Four"</a></div></li>
</ul>
"##;

async fn look(scope: &Scope, selectors: &[&str], limit: usize) -> Result<Found, Error> {
    let queries: Vec<_> = selectors.iter().map(|s| Query::parse(s).unwrap()).collect();
    find(scope, &queries, limit).await
}

/// The ids of what `selector` matches.
async fn ids(scope: &Scope, selector: &str) -> String {
    let found = look(scope, &[selector], usize::MAX).await.unwrap();
    assert_eq!(found.total, found.elements.len(), "{selector}");
    let mut ids = Vec::new();
    for element in &found.elements {
        let id: String = element
            .handle
            .evaluate("function() { return this.id || this.tagName; }", &[])
            .await
            .unwrap();
        ids.push(id);
    }
    ids.join(" ")
}

async fn check(scope: &Scope, cases: &[(&str, &str)]) {
    for (selector, expected) in cases {
        assert_eq!(ids(scope, selector).await, *expected, "{selector}");
    }
}

async fn page(html: &str) -> Page {
    let page = common::page().await.unwrap();
    page.goto(&common::html(html)).await.unwrap();
    page
}

#[tokio::test]
async fn sel_1_the_first_selector_that_matches_wins() {
    let page = page(PAGE).await;
    let scope = Scope::page(&page);
    check(
        &scope,
        &[
            ("li.on > a", "a1 c1"),
            ("xpath=//li[@class='on']/a", "a1 c1"),
            ("xpath=(//li)[2]", "b"),
            ("#c, #a, li.on", "a c"),
            ("nothing", ""),
        ],
    )
    .await;

    let found = look(&scope, &["#no", "xpath=//no", "li", "h1"], 10).await;
    let found = found.unwrap();
    assert_eq!((found.selector, found.total), (2, 3));
    let found = look(&scope, &["#no", "#neither"], 10).await.unwrap();
    assert_eq!((found.total, found.elements.len()), (0, 0));
}

#[tokio::test]
async fn sel_1_the_browser_rejects_bad_selectors() {
    let page = page(PAGE).await;
    let scope = Scope::page(&page);
    for (selector, problem) in [
        ("a:nonsense", "a:nonsense"),
        ("li:first..b", "..b"),
        ("xpath=//a[@]", "//a[@]"),
        ("xpath=//a/@href", "must select elements"),
        ("xpath=count(//a)", "node set"),
        ("a:text_matches(\"(\")", "regular expression"),
    ] {
        let query = Query::parse(selector).unwrap();
        let good = Query::parse("#no").unwrap();
        match find(&scope, &[good, query], 1).await {
            Err(Error::Invalid {
                selector: 1,
                message,
            }) => {
                assert!(message.contains(problem), "{selector}: {message}");
            }
            other => panic!("{selector}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn sel_2_extensions_work_alone_and_chained() {
    let page = page(PAGE).await;
    check(
        &Scope::page(&page),
        &[
            // Move.
            ("#a1:self", "a1"),
            ("li > a:parent", "a b c"),
            ("#a:next", "b"),
            ("#c:next", ""),
            ("#c:prev", "b"),
            ("a:closest(li.on)", "a c"),
            // Pick.
            ("li:first", "a"),
            ("li a:first", "a1"),
            ("li:last", "c"),
            ("li:eq(1)", "b"),
            ("li:eq(9)", ""),
            ("li:visible", "a c"),
            // Text.
            ("li a:text(ONE)", "a1"),
            ("a:text_is(three (3))", "c1"),
            ("a:text_is(three)", ""),
            ("span:text_contains(\"installed ram\")", "s2"),
            ("span:text_start(16)", "x2"),
            ("span:text_end(gb)", "x2"),
            ("span:text_matches(\"^\\d+ (gb|cores)$\")", "x1 x2"),
            ("a:text(\"it's \\\"four\\\"\")", "c2"),
            // Chained, and going on in CSS.
            ("span:text_contains(\"RAM\"):parent:next > span", "x2"),
            ("span:text_contains(\"RAM\"):parent:next span", "x2 x3"),
            ("li:visible:last a:first", "c1"),
            ("li:visible.on:eq(1) > div a", "c2"),
            ("#a:self ~ li", "b c"),
            ("#a:self + li", "b"),
            ("#a:self + #c", ""),
            ("a:parent:parent", "list c"),
            ("li:first, li:last", "a c"),
            ("ul :last", "c2"),
        ],
    )
    .await;
}

#[tokio::test]
async fn sel_3_selectors_are_relative_to_the_current_element() {
    let page = page(PAGE).await;
    let found = look(&Scope::page(&page), &["#c"], 1).await.unwrap();
    let scope = found.elements[0].scope();
    check(
        &scope,
        &[
            ("a", "c1 c2"),
            // `ul` is outside the element, so nothing in it is inside a `ul`.
            ("ul a", ""),
            ("> a", "c1"),
            (":self", "c"),
            (":self.on > div", "deep"),
            (":parent", "list"),
            (":prev a", "b1"),
            ("xpath=//a", "c1 c2"),
            ("xpath=(//a)[1] | ./div", "c1 deep"),
            ("xpath=a", "c1"),
            (":page h1", "title"),
            (":page li:first", "a"),
            (":page xpath=//h1", "title"),
        ],
    )
    .await;
}

#[tokio::test]
async fn sel_4_crossing_enters_shadow_roots_and_iframes() {
    // Another site, so Chrome runs the iframe in a process of its own.
    let inner = common::serve(&[(
        "/pay",
        200,
        "<form id=form><input id=card><x-box><template shadowrootmode=open><i id=deep></i></template></x-box></form>",
    )])
    .await;
    let inner = inner.replace("127.0.0.1", "localhost");
    let outer = format!(
        "<h1 id=top></h1><input id=outside>\
         <div class=host><template shadowrootmode=open><p id=p1><b id=b1></b></p></template></div>\
         <div class=host><template shadowrootmode=open><p id=p2></p>\
         <iframe id=nested srcdoc='<u id=u></u>'></iframe></template></div>\
         <iframe id=pay src='{inner}/pay'></iframe>"
    );
    let base = common::serve(&[("/", 200, &outer)]).await;
    let page = common::page().await.unwrap();
    page.goto(&base).await.unwrap();
    let scope = Scope::page(&page);
    check(
        &scope,
        &[
            ("input", "outside"),
            ("p", ""),
            (".host >> p", "p1 p2"),
            (".host:last >> p", "p2"),
            (".host >> p > b:parent", "p1"),
            (".host >> > p", "p1 p2"),
            ("iframe#pay >> input", "card"),
            ("iframe#pay >> xpath=//input", "card"),
            ("xpath=//iframe >> x-box >> i", "deep"),
            (".host >> iframe >> u", "u"),
            ("h1 >> a", ""),
        ],
    )
    .await;

    let found = look(&scope, &["#pay >> form"], 1).await.unwrap();
    let form = &found.elements[0];
    assert!(form.frame.is_out_of_process());
    check(&form.scope(), &[("input", "card"), (":page h1", "top")]).await;

    let error = look(&scope, &[".host >> xpath=//p"], 1).await.unwrap_err();
    assert!(error.to_string().contains("shadow root"), "{error}");
}

#[tokio::test]
async fn sel_5_all_matches_are_counted() {
    let page = page(PAGE).await;
    let found = look(&Scope::page(&page), &["li a"], 1).await.unwrap();
    assert_eq!((found.total, found.elements.len()), (4, 1));
    let found = look(&Scope::page(&page), &["li a"], 0).await.unwrap();
    assert_eq!((found.total, found.elements.len()), (4, 0));

    // Matches in the second shadow root count too.
    let host = "<div><template shadowrootmode=open><p></p><p></p></template></div>";
    page.goto(&common::html(&host.repeat(2))).await.unwrap();
    let found = look(&Scope::page(&page), &["div >> p"], 1).await.unwrap();
    assert_eq!((found.total, found.elements.len()), (4, 1));
}
