//! Finding the way back to the elements of a loop after a step left their page (NAV-2).

use std::time::Duration;

use rado_bot::selector::Query;
use rado_cdp::{DocumentId, Frame, HistoryEntry, NavigateOptions, WaitUntil};
use serde_json::json;

use crate::error::{Code, Error};
use crate::pages::{Look, look};
use crate::run::{Result, Run, Wait, check_status};
use crate::select::{self, Element, Scope};

/// One of the elements a selector found.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub list: List,
    pub index: usize,
}

/// All the elements a selector found.
#[derive(Debug, Clone)]
pub(crate) struct List {
    /// The selector as it is written in the bot.
    pub written: String,
    pub query: Query,
    pub total: usize,
}

/// How the current element was found: from the document in `frame`, one place in the other.
#[derive(Debug, Clone)]
pub(crate) struct Trail {
    pub frame: Frame,
    pub places: Vec<Place>,
}

/// Where steps were before others moved them.
#[derive(Debug, Clone)]
pub(crate) struct Here {
    scope: Scope,
    document: Option<DocumentId>,
    pub trail: Trail,
}

/// The page a loop runs in.
#[derive(Debug)]
pub(crate) struct Start {
    /// Where to go back to; `None` to stay.
    entry: Option<HistoryEntry>,
    /// What the page shows, if going back may not bring it back.
    look: Option<Look>,
    seen: Seen,
}

/// What tells a page from the one it was: its documents and its URL.
#[derive(Debug, PartialEq)]
struct Seen {
    url: String,
    documents: Vec<(Frame, Option<DocumentId>)>,
}

impl Run<'_> {
    pub(crate) fn here(&self) -> Here {
        Here {
            scope: self.scope.clone(),
            document: self.scope.frame.document_id(),
            trail: self.trail.clone(),
        }
    }

    /// Makes the whole document in `frame` the scope.
    pub(crate) fn start_in(&mut self, frame: Frame) {
        self.trail = Trail {
            frame: frame.clone(),
            places: Vec::new(),
        };
        self.scope = Scope {
            frame,
            element: None,
        };
    }

    /// Goes back to an earlier scope, or to the page as it is now if that scope is gone.
    pub(crate) fn put_back(&mut self, here: &Here) {
        let frame = &here.scope.frame;
        let whole = here.scope.element.is_none() && !frame.is_detached();
        if whole || frame.document_id() == here.document {
            self.scope = here.scope.clone();
            self.trail = here.trail.clone();
        } else {
            self.start_in(self.page.main_frame());
        }
    }

    pub(crate) async fn start(&mut self, elements: &[Element], back: bool) -> Result<Start> {
        let entry = match back {
            true => Some(self.page.history_entry().await?),
            false => None,
        };
        let look = match self.drawn {
            true => Some(look(&self.page.main_frame()).await?),
            false => None,
        };
        let seen = self.seen(elements);
        Ok(Start { entry, look, seen })
    }

    /// Whether the documents of the loop are still those of `start`.
    pub(crate) fn is_open(&self, start: &Start) -> bool {
        let mut documents = start.seen.documents.iter();
        documents.all(|(frame, document)| frame.document_id() == *document)
    }

    /// Makes the page as it is now the one to go back to. It is the same but for what was changed
    /// in place.
    pub(crate) async fn stay(&mut self, start: &mut Start, elements: &[Element]) -> Result<()> {
        start.entry = Some(self.page.history_entry().await?);
        start.seen = self.seen(elements);
        Ok(())
    }

    fn seen(&self, elements: &[Element]) -> Seen {
        let mut frames = vec![self.page.main_frame()];
        for element in elements {
            // Elements of one frame follow each other.
            if frames.last() != Some(&element.frame) {
                frames.push(element.frame.clone());
            }
        }
        Seen {
            url: self.page.url(),
            documents: frames
                .into_iter()
                .map(|frame| (frame.clone(), frame.document_id()))
                .collect(),
        }
    }

    /// Goes back to the page of a loop if an iteration left it, and finds the loop's `elements`
    /// and the element around it again. Without `list`, only the latter.
    pub(crate) async fn come_back(
        &mut self,
        start: &mut Start,
        here: &mut Here,
        list: Option<&List>,
        elements: &mut Vec<Element>,
        timeout: Duration,
    ) -> Result<()> {
        let now = Seen {
            url: self.page.url(),
            documents: (start.seen.documents.iter())
                .map(|(frame, _)| (frame.clone(), frame.document_id()))
                .collect(),
        };
        if now == start.seen {
            return Ok(());
        }
        if let Some(entry) = &start.entry {
            let limit = self.plan.bot.settings.navigation_timeout;
            let options = NavigateOptions {
                wait_until: WaitUntil::DomContentLoaded,
                timeout: Some(Duration::from_millis(limit.into())),
                ..Default::default()
            };
            check_status(self.page.return_to(entry, options).await?)?;
        }
        let mut wait = Wait::new(timeout);
        let (scope, found) = loop {
            // The page may still be adding elements, or replacing them.
            let found = match self.same_look(start).await {
                Ok(()) => self.retrace(&here.trail, list).await,
                Err(e) => Err(e),
            };
            let error = match found {
                Ok(found) => break found,
                Err(e) if e.is_final() || e.code == Code::InvalidValue => return Err(e),
                Err(e) => e,
            };
            if !wait.again().await {
                return Err(error.fact("url", self.page.url()));
            }
        };
        here.document = scope.frame.document_id();
        here.trail.frame = self.base(&here.trail);
        here.scope = scope;
        *elements = found;
        start.seen = self.seen(elements);
        Ok(())
    }

    /// An error if a page that was changed in place shows something else in a new document.
    async fn same_look(&mut self, start: &Start) -> Result<()> {
        let main = self.page.main_frame();
        let Some(before) = &start.look else {
            return Ok(());
        };
        let same_document = start.seen.documents[0].1 == main.document_id();
        if same_document || look(&main).await? == *before {
            return Ok(());
        }
        let message = "the page shows other content after going back, since it had been changed \
                       in place; open its links with `visit` instead";
        Err(Error::new(Code::LoopChanged, message))
    }

    fn base(&self, trail: &Trail) -> Frame {
        if trail.frame.is_detached() {
            self.page.main_frame()
        } else {
            trail.frame.clone()
        }
    }

    /// Finds the element at the end of `trail` again, and the elements of `list` from there.
    async fn retrace(
        &mut self,
        trail: &Trail,
        list: Option<&List>,
    ) -> Result<(Scope, Vec<Element>)> {
        let mut scope = Scope {
            frame: self.base(trail),
            element: None,
        };
        for place in &trail.places {
            let mut elements = place.list.find(&scope, place.index + 1).await?;
            scope = elements.swap_remove(place.index).scope();
        }
        let elements = match list {
            Some(list) => list.find(&scope, usize::MAX).await?,
            None => Vec::new(),
        };
        Ok((scope, elements))
    }
}

impl List {
    /// Finds the elements again, up to `limit`; an error unless there are as many as before.
    async fn find(&self, scope: &Scope, limit: usize) -> Result<Vec<Element>> {
        let found = select::find(scope, std::slice::from_ref(&self.query), limit).await?;
        if found.total == self.total {
            return Ok(found.elements);
        }
        let message = format!(
            "{} matched {} elements when the loop started, and {} after going back",
            self.written, self.total, found.total
        );
        Err(Error::new(Code::LoopChanged, message)
            .fact("selector", json!([self.written]))
            .fact("expected", self.total)
            .fact("found", found.total))
    }
}
