//! Loops whose steps leave the page, and `within`, in Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use rado_bot::Bot;
use rado_run::{Code, Error, Event, Next, Options, Plan};
use serde_json::{Value, json};

const LIST: &str = "<h1>list</h1><ul>
    <li><a href=/one>1</a><li><a href=/two>2</a><li><a href=/three>3</a></ul>";

/// Runs `steps` on a site, and gives the rows, or the error.
async fn run(routes: &[(&str, u16, &str)], steps: Value) -> Result<Vec<Value>, Error> {
    let mut all = vec![
        ("/one", 200, "<h1>one</h1>"),
        ("/two", 200, "<h1>two</h1>"),
        ("/three", 200, "<h1>three</h1>"),
    ];
    all.extend_from_slice(routes);
    let base = common::serve(&all).await;
    let mut all = vec![json!({ "id": "open", "do": "goto", "url": "${input.base}/" })];
    all.extend(steps.as_array().unwrap().clone());
    let bot = json!({
        "rado": 1,
        "name": "test",
        "inputs": { "base": { "type": "string" } },
        "output": {
            "a": { "type": "string" },
            "b": { "type": "string" },
            "items": { "type": "list", "items": {
                "type": "object", "fields": { "t": { "type": "string" } } } },
        },
        "settings": { "timeout": 1000 },
        "steps": all,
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
    summary.error.map_or(Ok(rows), Err)
}

fn column(rows: &[Value], name: &str) -> Vec<Value> {
    rows.iter().map(|row| row[name].clone()).collect()
}

fn read(id: &str, field: &str, at: &str) -> Value {
    json!({ "id": id, "do": "extract", "fields": { field: { "at": at } } })
}

fn emit(id: &str) -> Value {
    json!({ "id": id, "do": "emit" })
}

#[tokio::test]
async fn nav_2_a_loop_goes_back_to_its_page() {
    let rows = run(
        &[("/", 200, LIST)],
        json!([
            { "id": "items", "do": "each", "at": "li", "steps": [
                read("name", "a", "a"),
                { "id": "open_item", "do": "click", "at": "a" },
                read("title", "b", "h1"),
                emit("save"),
            ] },
            // The loop goes back after its last iteration too.
            read("after", "a", "h1"),
            emit("end"),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(column(&rows, "a"), ["1", "2", "3", "list"]);
    assert_eq!(
        column(&rows, "b"),
        [json!("one"), json!("two"), json!("three"), json!(null)]
    );
}

#[tokio::test]
async fn nav_2_going_back_takes_as_many_pages_as_it_needs() {
    let rows = run(
        &[
            ("/", 200, "<a href=/mid>1</a><a href=/mid>2</a>"),
            (
                "/mid",
                200,
                "<b><a href='javascript:location.replace(\"/one\")'>go</a></b>",
            ),
        ],
        json!([
            { "id": "links", "do": "each", "at": "a", "steps": [
                read("name", "a", ":self"),
                { "id": "first", "do": "click", "at": ":self" },
                { "id": "goto", "do": "goto", "url": "/two" },
                { "id": "again", "do": "reload" },
                read("title", "b", "h1"),
                emit("save"),
            ] },
        ]),
    )
    .await
    .unwrap();
    assert_eq!(column(&rows, "a"), ["1", "2"]);
    assert_eq!(column(&rows, "b"), ["two", "two"]);
}

#[tokio::test]
async fn nav_2_loops_in_loops_find_the_outer_element_again() {
    let page = "<section><h2>A</h2><a href=/one>1</a><a href=/two>2</a></section>
        <section><h2>B</h2><div><a href=/three>3</a></div></section>";
    let rows = run(
        &[("/", 200, page)],
        json!([
            { "id": "sections", "do": "each", "at": "section", "steps": [
                { "id": "links", "do": "each", "at": "a", "into": "items", "steps": [
                    { "id": "open_item", "do": "click", "at": ":self" },
                    read("title", "t", "h1"),
                ] },
                read("name", "a", "h2"),
                emit("save"),
            ] },
        ]),
    )
    .await
    .unwrap();
    assert_eq!(column(&rows, "a"), ["A", "B"]);
    assert_eq!(rows[0]["items"], json!([{ "t": "one" }, { "t": "two" }]));
    assert_eq!(rows[1]["items"], json!([{ "t": "three" }]));
}

#[tokio::test]
async fn nav_2_pages_that_change_without_loading() {
    // Draws the list again, a moment after going back.
    let app = "<div id=app></div><script>
        const list = () => app.innerHTML = '<li>1</li><li>2</li><li>3</li>';
        app.onclick = (e) => { const n = e.target.textContent;
            history.pushState(0, '', '/item' + n); app.innerHTML = '<h1>item ' + n + '</h1>' };
        onpopstate = () => { app.innerHTML = ''; setTimeout(list, 150) }; list()</script>";
    let rows = run(
        &[("/", 200, app)],
        json!([
            { "id": "items", "do": "each", "at": "li", "steps": [
                { "id": "open_item", "do": "click", "at": ":self" },
                read("title", "a", ":page h1"),
                emit("save"),
            ] },
        ]),
    )
    .await
    .unwrap();
    assert_eq!(column(&rows, "a"), ["item 1", "item 2", "item 3"]);
}

#[tokio::test]
async fn nav_2_a_list_in_an_iframe() {
    let rows = run(
        &[
            ("/", 200, "<h2>outer</h2><iframe src=/list></iframe>"),
            ("/list", 200, LIST),
        ],
        json!([
            { "id": "items", "do": "each", "at": "iframe >> li", "steps": [
                { "id": "open_item", "do": "click", "at": "a" },
                read("title", "a", ":page iframe >> h1"),
                emit("save"),
            ] },
            read("after", "a", "h2"),
            emit("end"),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(column(&rows, "a"), ["one", "two", "three", "outer"]);
}

#[tokio::test]
async fn nav_3_a_list_that_changed_is_an_error() {
    let shrinking = "<ul id=u><li><a href=/one>1</a><li><a href=/two>2</a></ul><script>
        if (sessionStorage.seen) u.lastElementChild.remove(); sessionStorage.seen = 1</script>";
    let error = run(
        &[("/", 200, shrinking)],
        json!([
            { "id": "items", "do": "each", "at": "li", "restore": "none", "steps": [
                { "id": "open_item", "do": "goto", "url": "/one" },
                { "id": "back", "do": "goto", "url": "/" },
            ] },
        ]),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, Code::LoopChanged, "{error:?}");
    assert_eq!(
        (&error.facts["expected"], &error.facts["found"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(error.step.as_deref(), Some("items"));
}

#[tokio::test]
async fn nav_4_restore_none_stays() {
    let rows = run(
        &[("/", 200, LIST)],
        json!([
            { "id": "items", "do": "each", "at": "li", "restore": "none", "steps": [
                { "id": "open_item", "do": "click", "at": "a" },
                read("title", "a", "h1"),
                emit("save"),
                { "id": "return", "do": "back" },
            ] },
            { "id": "last", "do": "each", "at": "li", "max": 1, "restore": "none", "steps": [
                { "id": "open_last", "do": "click", "at": "a" },
            ] },
            read("after", "a", "h1"),
            emit("end"),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(column(&rows, "a"), ["one", "two", "three", "one"]);
}

#[tokio::test]
async fn row_3_within_writes_to_the_row_around_it() {
    let page = "<h1>top</h1><div><h1>in</h1><p><i>deep</i></p><a href=/one>go</a></div>";
    let rows = run(
        &[("/", 200, page)],
        json!([
            { "id": "box", "do": "within", "at": "div", "steps": [
                read("inner", "a", "h1"),
                { "id": "deeper", "do": "within", "at": "p", "steps": [read("i", "b", "i")] },
                emit("one"),
                read("top", "b", ":page h1"),
            ] },
            read("outer", "a", "h1"),
            emit("two"),
            // Steps after `within` go on in the page that its steps opened.
            { "id": "leave", "do": "within", "at": "div", "steps": [
                { "id": "go", "do": "click", "at": "a" },
            ] },
            read("next", "a", "h1"),
            emit("three"),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(column(&rows, "a"), ["in", "top", "one"]);
    assert_eq!(column(&rows, "b"), ["deep", "top", "top"]);
}
