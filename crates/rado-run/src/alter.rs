//! The steps `remove` and `style`, which change every element that matches (STP-16).

use std::time::Duration;

use indexmap::IndexMap;
use rado_bot::{Selector, Text};
use rado_cdp::ElementHandle;
use serde_json::{Value, json};

use crate::error::Error;
use crate::run::{Result, Run, written};
use crate::select::{self, Element};

const REMOVE: &str = "function(_, ...others) {
    for (const element of [this, ...others]) element.remove();
}";

/// Gives the first property that Chrome does not take, and then changes nothing.
const STYLE: &str = "function(properties, ...others) {
    const wrong = properties.find(([name, value]) => !CSS.supports(name, value));
    if (wrong) return wrong;
    for (const element of [this, ...others]) {
        for (const [name, value] of properties) element.style?.setProperty(name, value, 'important');
    }
    return null;
}";

impl Run<'_> {
    pub(crate) async fn remove(
        &mut self,
        at: &Selector,
        optional: bool,
        timeout: Duration,
    ) -> Result<()> {
        let elements = self.all(at, optional, timeout).await?;
        for (first, others) in by_frame(&elements) {
            first
                .evaluate_with::<()>(REMOVE, &[Value::Null], &others)
                .await?;
        }
        release(elements).await;
        Ok(())
    }

    pub(crate) async fn style(
        &mut self,
        at: &Selector,
        set: &IndexMap<String, Text>,
        optional: bool,
        timeout: Duration,
    ) -> Result<()> {
        let mut properties = Vec::new();
        for (name, value) in set {
            let value = self.text(value)?;
            // It is so in any case.
            let value = value.trim().trim_end_matches("!important").trim_end();
            properties.push(json!([name.trim(), value]));
        }
        let properties = [Value::from(properties)];
        let elements = self.all(at, optional, timeout).await?;
        let mut wrong = None;
        for (first, others) in by_frame(&elements) {
            // The first call finds what is wrong, before anything is changed.
            wrong = first.evaluate_with(STYLE, &properties, &others).await?;
            if wrong.is_some() {
                break;
            }
        }
        release(elements).await;
        match wrong {
            None => Ok(()),
            Some::<(String, String)>((name, value)) => {
                let message = format!("CSS has no property {name:?} with the value {value:?}");
                Err(Error::invalid_value(message).fact("selector", written(at)))
            }
        }
    }

    /// Everything that `at` matches. Only waits if there must be something.
    async fn all(
        &mut self,
        at: &Selector,
        optional: bool,
        timeout: Duration,
    ) -> Result<Vec<Element>> {
        if optional {
            let queries = self.queries(at)?;
            if select::find(&self.scope, &queries, 1).await?.total == 0 {
                self.note("matched", 0);
                return Ok(Vec::new());
            }
        }
        Ok(self.find(at, usize::MAX, timeout).await?.elements)
    }
}

/// The first element of each frame, with the others there. A call can only take those of one frame.
fn by_frame(elements: &[Element]) -> Vec<(&ElementHandle, Vec<&ElementHandle>)> {
    let groups = elements.chunk_by(|a, b| a.frame == b.frame);
    groups
        .filter_map(|group| {
            let (first, others) = group.split_first()?;
            Some((&first.handle, others.iter().map(|e| &e.handle).collect()))
        })
        .collect()
}

/// Lets the browser forget elements. It is no loss when it has already.
async fn release(elements: Vec<Element>) {
    for element in elements {
        let _ = element.handle.dispose().await;
    }
}
