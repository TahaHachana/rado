//! Says how far a selector got that found nothing (ERR-2).

use std::time::Duration;

use rado_bot::Selector;
use rado_bot::selector::{Pieces, Query, Segment};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::error::{Code, Error};
use crate::run::Run;
use crate::select::{self, Scope};

/// How long this may take. It is a help, and not worth waiting for.
const LIMIT: Duration = Duration::from_secs(2);

impl Run<'_> {
    /// Adds to a `not_found` error how far each selector gets now.
    pub(crate) async fn explain(&mut self, error: Error, selector: &Selector) -> Error {
        if error.code != Code::NotFound {
            return error;
        }
        let texts = selector.0.iter();
        let texts = texts.filter_map(|s| Query::fill_text(s, |r| self.value_text(r)).ok());
        // A part of a secret would not be recognized, so one is not taken apart.
        let texts = texts.filter(|text| !self.plan.secrets.are_in(text));
        let pieces: Vec<_> = texts.flat_map(|text| Pieces::of(&text)).collect();
        let scope = self.scope.clone();
        let mut said = Vec::new();
        let mut tried = Vec::new();
        let looked = timeout(LIMIT, async {
            for pieces in &pieces {
                let (one, fact) = look(&scope, pieces).await;
                said.extend(one);
                tried.push(fact);
            }
        });
        // What was found out in time is said.
        let _ = looked.await;
        let said = said.join("; ");
        let error = match tried.is_empty() {
            true => error,
            false => error.fact("tried", tried),
        };
        if said.is_empty() {
            return error;
        }
        error.map(|message| format!("{message}: {said}"), |_| {})
    }
}

/// How far one selector gets, for people if there is something to say, and as a fact.
async fn look(scope: &Scope, pieces: &Pieces) -> (Option<String>, Value) {
    let count = async |scope: &Scope, query: &Query| {
        let query = std::slice::from_ref(query);
        let found = select::find(scope, query, 0).await;
        found.map(|found| found.total).ok()
    };
    let mut said = Vec::new();
    let mut parts = Vec::new();
    let mut last = None;
    for (piece, query) in &pieces.pieces {
        // The browser may not accept it.
        last = count(scope, query).await;
        let Some(matched) = last else { break };
        parts.push(json!({ "selector": piece, "matched": matched }));
        said.push(format!("{piece} matched {matched}"));
        if matched == 0 {
            break;
        }
    }
    let selector = &pieces.selector;
    let mut fact = json!({ "selector": selector, "parts": parts });
    match last {
        Some(1..) => {
            said = vec![format!(
                "{selector} matches now, just after the time was up"
            )]
        }
        // Nothing more than the message says already.
        _ if pieces.pieces.len() == 1 => said.clear(),
        _ => {}
    }
    if let (Some(0), Some((_, query))) = (last, pieces.pieces.last())
        && scope.element.is_some()
        && !starts_from_element(query)
    {
        let page = Scope {
            frame: scope.frame.clone(),
            element: None,
        };
        if let Some(elsewhere) = count(&page, query).await {
            fact["elsewhere"] = elsewhere.into();
            if elsewhere > 0 {
                said.push(format!(
                    "{selector} matches {elsewhere} elsewhere on the page"
                ));
            }
        }
    }
    ((!said.is_empty()).then(|| said.join(", ")), fact)
}

/// Whether a selector means nothing without the current element, such as `> a` or `:next`, or
/// searches the whole page anyway.
fn starts_from_element(query: &Query) -> bool {
    use rado_bot::selector::Op;

    query.page
        || match query.segments.first() {
            Some(Segment::Css(selectors)) => selectors
                .iter()
                .any(|ops| !matches!(ops.first(), Some(Op::Css(_)))),
            _ => false,
        }
}
