//! Says what an element is that a person chose in the page, and how to find it again (EDT-4, EDT-6).

use std::sync::LazyLock;

use rado_cdp::{ElementHandle, Frame, Picker};
use serde_json::Value;

use crate::error::Error;
use crate::event::Event;
use crate::look::with_selectors;
use crate::run::Run;
use crate::select::Scope;

static PICK: LazyLock<String> = LazyLock::new(|| {
    let script = include_str!("pick.js").replace("/* FIELDS */", include_str!("fields.js"));
    with_selectors(&script)
});

impl Run<'_> {
    /// Turns picking on or off.
    pub(crate) async fn pick(
        &mut self,
        picker: &mut Option<Picker>,
        on: bool,
    ) -> Result<(), Error> {
        if let Some(old) = picker.take() {
            old.stop().await;
        }
        if on {
            *picker = Some(self.page.pick().await?);
        }
        Ok(())
    }

    /// Tells of an element that was chosen.
    pub(crate) async fn picked(&mut self, picked: rado_cdp::Picked) {
        // The page may be another by now, and then there is nothing to tell.
        if let Ok(Some((frame, element))) = picked.element(&self.page).await
            && let Ok(mut about) =
                about(&self.scope.clone(), !self.loops.is_empty(), frame, element).await
        {
            // One with a secret in it could not be written, and when masked it finds nothing.
            let secrets = &self.plan.secrets;
            let has_none = |selector: &Value| !secrets.are_in(selector.as_str().unwrap_or(""));
            if let Some(selectors) = about["selectors"].as_array_mut() {
                selectors.retain(has_none);
            }
            if let Some(lists) = about["lists"].as_array_mut() {
                lists.retain(|list| has_none(&list["selector"]) && has_none(&list["inner"]));
            }
            secrets.mask_value(&mut about);
            let _ = (self.on_event)(Event::Picked(&about));
        }
    }
}

/// What an element is, with selectors for it from `scope`, which may be in a loop.
async fn about(
    scope: &Scope,
    is_in_loop: bool,
    frame: Frame,
    element: ElementHandle,
) -> Result<Value, rado_cdp::Error> {
    // The element and the iframes that it is in, the outermost last, with the frames of these.
    let mut path = vec![(frame.clone(), element)];
    let mut inner = frame;
    while let Some(outer) = inner.parent_frame() {
        path.push((outer.clone(), inner.owner_element(&outer).await?));
        inner = outer;
    }
    let args = [Value::from(is_in_loop)];
    let edges = edges(&path).await?;
    let from = path.iter().position(|(f, _)| f.id() == scope.frame.id());
    let mut from_scope = None;
    if let Some(at) = from {
        let (_, first) = &path[at];
        let root: Vec<_> = scope.element.iter().collect();
        let about: Value = first.evaluate_with(&PICK, &args, &root).await?;
        if root.is_empty() || about["isInside"] == true {
            from_scope = Some((at, about));
        }
    }
    let (mut at, mut about, mut prefix) = match from_scope {
        Some((at, about)) => (at, about, String::new()),
        None => {
            let (_, first) = path.last().expect("it has the element");
            (
                path.len() - 1,
                first.evaluate(&PICK, &args).await?,
                ":page ".to_owned(),
            )
        }
    };
    while at > 0 {
        prefix.push_str(about["selectors"][0].as_str().unwrap_or_default());
        prefix.push_str(" >> ");
        at -= 1;
        about = path[at].1.evaluate(&PICK, &args).await?;
    }
    about["box"] = edges.into();
    let selectors = about["selectors"].as_array_mut().into_iter().flatten();
    prepend(selectors, &prefix);
    let lists = about["lists"].as_array_mut().into_iter().flatten();
    prepend(lists.map(|list| &mut list["selector"]), &prefix);
    Ok(about)
}

/// Where the element is in the page: left, top, right and bottom.
async fn edges(path: &[(Frame, ElementHandle)]) -> Result<Vec<f64>, rado_cdp::Error> {
    let script = "function() { const { left, top, right, bottom } = this.getBoundingClientRect(); return [left, top, right, bottom]; }";
    let mut edges: Vec<f64> = path[0].1.evaluate(script, &[]).await?;
    let inside = "function() {
        const { left, top } = this.getBoundingClientRect();
        const { paddingLeft, paddingTop } = getComputedStyle(this);
        return [left + this.clientLeft + parseFloat(paddingLeft), top + this.clientTop + parseFloat(paddingTop)];
    }";
    for (_, iframe) in &path[1..] {
        let from: Vec<f64> = iframe.evaluate(inside, &[]).await?;
        for (edge, from) in edges.iter_mut().zip(from.iter().cycle()) {
            *edge += from;
        }
    }
    Ok(edges)
}

fn prepend<'v>(selectors: impl Iterator<Item = &'v mut Value>, prefix: &str) {
    for selector in selectors {
        *selector = format!("{prefix}{}", selector.as_str().unwrap_or_default()).into();
    }
}
