//! Finds elements by the selectors of a bot (section 3 of the spec).

use std::sync::LazyLock;

use rado_bot::selector::{Combinator, Op, Query, Segment, TextTest};
use rado_cdp::{ElementHandle, Frame, Page, Selected};
use serde_json::{Value, json};

static SELECT: LazyLock<String> = LazyLock::new(|| with_query(include_str!("select.js")));

/// `script` with the code that runs selectors in it.
pub(crate) fn with_query(script: &str) -> String {
    let visible = format!("({})", rado_cdp::locator::IS_VISIBLE);
    let query = include_str!("query.js").replace("(VISIBLE)", &visible);
    script.replace("/* QUERY */", &query)
}

/// Where selectors search: a document, or an element in it.
#[derive(Debug, Clone)]
pub struct Scope {
    pub frame: Frame,
    /// The current element; the whole document when there is none.
    pub element: Option<ElementHandle>,
}

impl Scope {
    /// The whole of `page`.
    pub fn page(page: &Page) -> Self {
        Self {
            frame: page.main_frame(),
            element: None,
        }
    }
}

/// An element that was found.
#[derive(Debug, Clone)]
pub struct Element {
    /// The frame it is in.
    pub frame: Frame,
    pub handle: ElementHandle,
}

impl Element {
    /// The scope for selectors relative to this element (SEL-3).
    pub fn scope(&self) -> Scope {
        Scope {
            frame: self.frame.clone(),
            element: Some(self.handle.clone()),
        }
    }
}

/// What a selector matched.
#[derive(Debug, Default)]
pub struct Found {
    /// Which of the selectors matched (SEL-1). The last when none did.
    pub selector: usize,
    /// The elements, in the order of the page, up to the limit.
    pub elements: Vec<Element>,
    /// How many elements match in all (SEL-5).
    pub total: usize,
}

/// Why elements could not be looked for.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The browser does not accept a selector.
    #[error("invalid selector: {message}")]
    Invalid {
        /// Which of the selectors.
        selector: usize,
        message: String,
    },
    #[error(transparent)]
    Browser(#[from] rado_cdp::Error),
}

/// Looks once for what the first of `selectors` that matches anything matches (SEL-1). Returns
/// at most `limit` elements, since each one costs time.
pub async fn find(scope: &Scope, selectors: &[Query], limit: usize) -> Result<Found, Error> {
    let mut found = Found::default();
    for (i, query) in selectors.iter().enumerate() {
        found = find_one(scope, query, limit).await.map_err(|e| match e {
            Error::Invalid { message, .. } => Error::Invalid {
                selector: i,
                message,
            },
            other => other,
        })?;
        found.selector = i;
        if found.total > 0 {
            break;
        }
    }
    Ok(found)
}

async fn find_one(scope: &Scope, query: &Query, limit: usize) -> Result<Found, Error> {
    let mut found = Found::default();
    let Some((last, crossings)) = query.segments.split_last() else {
        return Ok(found);
    };
    let mut scopes = vec![if query.page {
        Scope::page(scope.frame.page())
    } else {
        scope.clone()
    }];
    for (i, segment) in crossings.iter().enumerate() {
        let mut inner = Vec::new();
        for scope in &scopes {
            for host in select(scope, segment, true, usize::MAX).await?.elements {
                inner.extend(enter(scope, host).await?);
            }
        }
        // The first scope belongs to the caller; the others were made here.
        let done = std::mem::replace(&mut scopes, inner);
        if i > 0 {
            release(done).await;
        }
    }
    for scope in &scopes {
        let left = limit - found.elements.len();
        // Without any element, the answer has no room for their number.
        let mut selected = select(scope, last, false, left.max(1)).await?;
        found.total += selected.total;
        for extra in selected.elements.drain(left.min(selected.elements.len())..) {
            let _ = extra.dispose().await;
        }
        let elements = selected.elements.into_iter().map(|handle| Element {
            frame: scope.frame.clone(),
            handle,
        });
        found.elements.extend(elements);
    }
    if !crossings.is_empty() {
        release(scopes).await;
    }
    Ok(found)
}

/// The scope inside `host`, a shadow root or an iframe. `None` for an iframe that has not loaded.
async fn enter(scope: &Scope, host: ElementHandle) -> Result<Option<Scope>, Error> {
    let page = scope.frame.page();
    let is_shadow_root: bool = host
        .evaluate("function() { return this.nodeType === 11; }", &[])
        .await?;
    if is_shadow_root {
        return Ok(Some(Scope {
            frame: scope.frame.clone(),
            element: Some(host),
        }));
    }
    let frame = host.content_frame(page).await?;
    let _ = host.dispose().await;
    Ok(frame.map(|frame| Scope {
        frame,
        element: None,
    }))
}

/// Lets the browser forget elements. It is no loss when it has already.
async fn release(scopes: Vec<Scope>) {
    for element in scopes.into_iter().filter_map(|scope| scope.element) {
        let _ = element.dispose().await;
    }
}

async fn select(
    scope: &Scope,
    segment: &Segment,
    enter: bool,
    limit: usize,
) -> Result<Selected, Error> {
    let args = [to_json(segment), json!(enter), json!(limit)];
    let selected = match &scope.element {
        Some(element) => element.select(&SELECT, &args).await?,
        None => scope.frame.select(&SELECT, &args).await?,
    };
    match selected.problem {
        Some(message) => Err(Error::Invalid {
            selector: 0,
            message,
        }),
        None => Ok(selected),
    }
}

/// A segment in the form `query.js` takes.
pub(crate) fn to_json(segment: &Segment) -> Value {
    let selectors = match segment {
        Segment::XPath(xpath) => return json!({ "xpath": xpath }),
        Segment::Css(selectors) => selectors,
    };
    let selectors: Vec<Vec<_>> = selectors
        .iter()
        .map(|ops| ops.iter().map(op_to_json).collect())
        .collect();
    json!({ "css": selectors })
}

fn op_to_json(op: &Op) -> Value {
    match op {
        Op::Css(css) => json!(["css", css]),
        Op::Go(combinator, css) => {
            let combinator = match combinator {
                Combinator::Descendant => " ",
                Combinator::Child => ">",
                Combinator::Adjacent => "+",
                Combinator::Sibling => "~",
            };
            json!(["go", combinator, css])
        }
        Op::Filter(css) => json!(["filter", css]),
        Op::Parent => json!(["parent"]),
        Op::Next => json!(["next"]),
        Op::Prev => json!(["prev"]),
        Op::Closest(css) => json!(["closest", css]),
        Op::Eq(index) => json!(["eq", index]),
        Op::Last => json!(["last"]),
        Op::Visible => json!(["visible"]),
        Op::Text(test, text) => {
            let test = match test {
                TextTest::Is => "is",
                TextTest::Contains => "contains",
                TextTest::Start => "start",
                TextTest::End => "end",
                TextTest::Matches => "matches",
            };
            json!(["text", test, text])
        }
    }
}
