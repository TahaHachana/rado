//! Pages as compact trees (AGT-4, AGT-5).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::Path;

use rado_bot::selector::Query;
use rado_cdp::Page;
use rado_run::look::{Line, Tree};
use rado_run::select::{Element, Scope, find};

async fn first(scope: &Scope, selector: &str) -> (Element, usize) {
    let query = Query::parse(selector).unwrap_or_else(|e| panic!("{selector}: {e}"));
    let mut found = find(scope, &[query], usize::MAX).await.unwrap();
    assert!(found.total > 0, "{selector} matches nothing");
    (found.elements.remove(0), found.total)
}

/// Reads the tree of `shown`, and checks that rado finds with each selector what it was given for.
async fn read(scope: &Scope, shown: &Element) -> Tree {
    let tree = Tree::read(&shown.handle, scope.element.as_ref(), 500).await;
    let tree = tree.unwrap();
    // The scopes of what is in groups, by the line of the group.
    let mut items = std::collections::HashMap::new();
    for (i, line) in tree.lines.iter().enumerate() {
        let scope = match line.group {
            Some(group) => &items[&group],
            None => scope,
        };
        let query = Query::parse(&line.selector).unwrap_or_else(|e| panic!("{line:?}: {e}"));
        let mut found = find(scope, &[query], usize::MAX).await.unwrap();
        assert_eq!(found.total, line.count.unwrap_or(1), "{line:?}");
        let element = found.elements.remove(line.first);
        let own: (String, String) = element
            .handle
            .evaluate(
                "function() { return [this.localName, this.textContent.replace(/\\s+/g, '')]; }",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(own.0, line.tag, "{line:?}");
        if line.kind == line.tag && line.value.is_none() && !own.1.is_empty() {
            let word = line.text.split_whitespace().next().unwrap_or_default();
            assert!(own.1.contains(word), "{line:?} {}", own.1);
        }
        if line.count.is_some() {
            items.insert(i, element.scope());
        }
    }
    tree
}

async fn read_page(page: &Page) -> Tree {
    let scope = Scope::page(page);
    let (body, _) = first(&scope, "body").await;
    read(&scope, &body).await
}

async fn read_html(html: &str) -> Tree {
    let page = common::page().await.unwrap();
    page.goto(&common::html(html)).await.unwrap();
    read_page(&page).await
}

fn line<'t>(tree: &'t Tree, kind: &str, text: &str) -> &'t Line {
    let found = tree
        .lines
        .iter()
        .find(|line| line.kind == kind && line.text.contains(text));
    found.unwrap_or_else(|| panic!("no {kind} {text:?} in {:#?}", tree.lines))
}

fn groups(tree: &Tree) -> Vec<(&str, usize)> {
    let groups = tree
        .lines
        .iter()
        .filter_map(|line| Some((&line.selector[..], line.count?)));
    groups.collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn agt_4_selectors_fit_on_the_example_pages() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pages");
    let page = common::page().await.unwrap();
    let mut read = 0;
    for file in std::fs::read_dir(folder).unwrap() {
        let file = file.unwrap().path();
        if file.extension().is_some_and(|end| end == "html") {
            let html = std::fs::read_to_string(&file).unwrap();
            page.goto(&common::html(&html)).await.unwrap();
            let tree = read_page(&page).await;
            assert!(!tree.lines.is_empty(), "{}", file.display());
            read += 1;
        }
    }
    assert!(read >= 10, "{read}");
}

#[tokio::test(flavor = "multi_thread")]
async fn agt_4_selectors_last() {
    let tree = read_html(
        r#"
        <nav><a href="/">Home</a> <a href="/about" class="active">About</a></nav>
        <h1 class="css-1x2y3z">Shop</h1>
        <div class="css-9a8b7c"><p id="intro">Hello <b>you</b></p></div>
        <form><label>Name <input name="who" value="Ann"></label>
          <label for="pw">Password</label><input id="pw" type="password" value="hunter22">
          <select name="size"><option>S<option selected>M</select><button>Send</button></form>
        <table><tr><th>Price<td>5 €<tr><th>Weight<td>2 kg</table>
        <div class="x1234"><span>loose</span><span>end</span></div>
        <div id="item-84213">numbered</div>
        <div class="Label-wfsCbG note">made</div><div class="Box__TIbnmb">by</div>"#,
    )
    .await;
    for (kind, text, selector) in [
        ("link", "Home", "a:text_is('Home')"),
        ("h1", "Shop", "h1"),
        ("p", "Hello you", "#intro"),
        ("text", "Name", "input[name='who']"),
        ("password", "Password", "#pw"),
        ("select", "", "select[name='size']"),
        ("button", "Send", "button"),
        ("div", "numbered", "#item-84213"),
        ("div", "made", "div.note"),
        ("div", "by", "div.Box__TIbnmb"),
    ] {
        assert_eq!(line(&tree, kind, text).selector, selector);
    }
    assert_eq!(line(&tree, "text", "Name").value.as_deref(), Some("Ann"));
    assert_eq!(line(&tree, "password", "").value, None);
    assert_eq!(line(&tree, "select", "").value.as_deref(), Some("M"));
}

#[tokio::test(flavor = "multi_thread")]
async fn agt_4_repeats_are_one_group() {
    let tree = read_html(
        r#"
        <ul id="menu"><li><a href="/a">A</a><li><a href="/b">B</a><li><a href="/c">C</a></ul>
        <div class="ad">Buy!</div>
        <div class="list">
          <div class="head">Products</div>
          <div class="card" style="display:none"><h2>Template</h2><i class="p"></i></div>
          <div class="card new"><h2>Lamp</h2><i class="p">5</i><a href="/lamp">More</a></div>
          <div class="card"><h2>Desk</h2><i class="p">7</i></div>
          <div class="card"><h2>Chair</h2><i class="p">9</i></div>
        </div>
        <table><tr><th>Name<th>Age</tr><tr><td>Ann<td>30</tr><tr><td>Bob<td>40</tr></table>
        <form><div class="f"><input name="a"></div><div class="f"><input name="b"></div></form>
        <p>One.</p><p>Two.</p><p>Three.</p>
        <div id="pg"><a href="1">1</a><a href="2">2</a><a href="3">3</a><a href="2">Older &raquo;</a></div>"#,
    )
    .await;
    let found = groups(&tree);
    let expected = [("#menu > li", 3), ("div.card", 4), ("tr:has(> td)", 2)];
    let last = |s: &str| s.rsplit(" > tr").next().unwrap().to_owned();
    assert_eq!(found.len(), 3, "{found:?}");
    // The one that `paginate` needs.
    assert_eq!(
        line(&tree, "link", "Older").selector,
        "a:text_is('Older »')"
    );
    assert_eq!(found[..2], expected[..2]);
    assert!(
        found[2].0.ends_with(&last("tr:has(> td)")) && found[2].1 == 2,
        "{found:?}"
    );
    let cards = tree
        .lines
        .iter()
        .find(|line| line.selector == "div.card")
        .unwrap();
    assert_eq!((cards.unseen, cards.first), (1, 1));
    assert_eq!(cards.kinds, [(".new".to_owned(), 1)]);
    assert_eq!(cards.others, ["Desk\n7", "Chair\n9"]);
    // Relative to the item.
    assert_eq!(line(&tree, "h2", "Lamp").selector, "h2");
    assert_eq!(line(&tree, "i", "5").selector, "i.p");
    for text in ["Two.", "Three."] {
        line(&tree, "p", text);
    }
    line(&tree, "th", "Age");
}

#[tokio::test(flavor = "multi_thread")]
async fn agt_4_awkward_pages() {
    // Shadow roots, frames, odd names, hidden parts, and nothing to hold on to.
    let tree = read_html(
        r#"
        <div id="host"></div><div class="wide"><x-card></x-card><x-card></x-card></div>
        <iframe id="pay" src="about:blank" title="Pay"></iframe>
        <p id="it's">quoted</p><p id="1st.one">dotted</p><p id="${input.x}">reference</p>
        <p class="a:b c/d">classy</p><p class="${x}">more</p>
        <div><div><div>deep one</div><div>deep two</div></div><div><div>deep three</div></div></div>
        <div style="display:none">hidden <b>too</b></div>
        <div style="visibility:hidden">not seen <span style="visibility:visible">seen</span></div>
        <div style="opacity:0">clear</div><div style="display:contents"><em>contents</em></div>
        <a href="/x">Same</a><section><a href="/x">Same</a></section>
        <a href="/q?a='b'">It's "quoted"</a>
        <svg><text>drawn</text></svg><script>var no = 1;</script>
        <details><summary>Open me</summary><p>closed text</p></details>
        <form><input name="id"><input name="parentElement"></form>
        <script>
          document.querySelector('#host').attachShadow({ mode: 'open' }).innerHTML =
            '<h2>In shadow</h2><p>one</p><p>two</p><ul><li>s1<li>s2<li>s3</ul>';
          for (const card of document.querySelectorAll('x-card'))
            card.attachShadow({ mode: 'open' }).innerHTML = '<b>card</b>';
        </script>"#,
    )
    .await;
    assert_eq!(line(&tree, "h2", "In shadow").selector, "#host >> h2");
    assert!(line(&tree, "p", "two").selector.starts_with("#host >> "));
    assert_eq!(line(&tree, "iframe", "Pay").selector, "#pay");
    assert!(
        groups(&tree)
            .iter()
            .any(|(s, n)| s.starts_with("#host >> ") && *n == 3)
    );
    for (kind, text) in [
        ("p", "quoted"),
        ("p", "dotted"),
        ("p", "reference"),
        ("p", "classy"),
        ("div", "deep three"),
        ("span", "seen"),
        ("div", "contents"),
        ("button", "Open me"),
        ("link", "quoted"),
    ] {
        line(&tree, kind, text);
    }
    let shown = format!("{:?}", tree.lines);
    for unseen in ["too", "not seen", "clear", "drawn", "var no", "closed text"] {
        assert!(!shown.contains(unseen), "{unseen} {shown}");
    }
    assert!(!tree.lines.iter().any(|line| line.selector.contains("${")));
    assert!(tree.hidden >= 2, "{}", tree.hidden);
}

#[tokio::test(flavor = "multi_thread")]
async fn agt_4_selectors_start_from_the_current_element() {
    let page = common::page().await.unwrap();
    let html = "<h2>Out</h2><ul><li><h2>In</h2><b>x</b><b>y</b><li><h2>Next</h2></ul>";
    page.goto(&common::html(html)).await.unwrap();
    let (item, _) = first(&Scope::page(&page), "li").await;
    let tree = read(&item.scope(), &item).await;
    assert_eq!(line(&tree, "h2", "In").selector, "h2");
    assert!(!tree.lines.iter().any(|line| line.text == "Out"));
    let (title, _) = first(&item.scope(), "h2").await;
    assert_eq!(read(&item.scope(), &title).await.lines.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn agt_4_only_what_is_alike_is_a_group() {
    let story =
        |i| format!("<tr class=s><td><a href=/{i}>Story {i}</a><td><i class=by>me</i></tr>");
    let stories: String = (0..5).map(story).collect();
    let tree = read_html(&format!(
        "<table id=main><tr><td><a href=/>Site</a></tr><tr><td><table>{stories}</table></tr></table>
         <h1><span class=t>Title</span></h1><p><b>Lamp</b><i>5</i></p>"
    ))
    .await;
    assert_eq!(groups(&tree).len(), 1, "{:#?}", tree.lines);
    assert_eq!(groups(&tree)[0].1, 5);
    line(&tree, "link", "Site");
    line(&tree, "link", "Story 0");
    assert_eq!(line(&tree, "h1", "Title").selector, "h1");
    assert!(
        !tree
            .lines
            .iter()
            .any(|line| line.kind == "span" || line.text == "Lamp5")
    );
    line(&tree, "b", "Lamp");
}

/// Long pages leave out what is far down until it is scrolled to, and the browser has no text for it.
#[tokio::test]
async fn agt_4_texts_that_are_not_drawn_yet() {
    let item = |n| format!("<li class=item><p class=name>Lamp <b>number</b> {n}</p></li>");
    let items: String = (1..5).map(item).collect();
    let html = format!(
        "<h1>Top</h1><div style='height:9000px'></div><div style='content-visibility:auto'><h2>Far <b class=x>down</b></h2><ul>{items}</ul></div>"
    );
    let tree = read_html(&html).await;
    line(&tree, "p", "Lamp number 1");
    line(&tree, "h2", "Far");
    let group = tree.lines.iter().find(|line| line.kind == "group").unwrap();
    assert_eq!(group.others[0], "Lamp number 2", "{group:#?}");
}
