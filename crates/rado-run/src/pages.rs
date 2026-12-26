//! Steps that repeat until there is no more: `paginate`, `load_more` and `scroll` (STP-7).

use std::collections::HashSet;
use std::time::Duration;

use rado_bot::{Button, Selector, Step};
use rado_cdp::{Frame, Page};
use serde_json::Value;
use tokio::time::Instant;

use crate::action::OnElement;
use crate::error::Error;
use crate::event::Event;
use crate::run::{Flow, Next, Result, Run, Turn};
use crate::select::{self, Scope};

/// How often a page is looked at.
const POLL: Duration = Duration::from_millis(50);
/// How long nothing may load before a page counts as finished.
const QUIET: Duration = Duration::from_secs(1);
/// How long requests from before are waited for when nothing new appears. They may bring it, or be
/// connections that stay open.
const EARLIER: Duration = Duration::from_secs(5);

/// Waits until the page was drawn twice, but no longer than `most` milliseconds: what is hidden may
/// never be. What watches for the end of a page to come into view is told between the two.
const DRAWN: &str = "(most) => new Promise((done) => {
    setTimeout(done, most);
    requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(done)));
})";

/// Why a `paginate`, `load_more`, `scroll` or `while` step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoopEnd {
    /// There is no button any more.
    Missing,
    Hidden,
    Disabled,
    /// The step's `max` was reached.
    Max,
    /// Nothing new appeared.
    Unchanged,
    /// The condition of `while` does not hold.
    Condition,
}

impl LoopEnd {
    /// The name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Hidden => "hidden",
            Self::Disabled => "disabled",
            Self::Max => "max",
            Self::Unchanged => "unchanged",
            Self::Condition => "condition",
        }
    }
}

/// What a document shows, summed up.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Look(Value);

pub(crate) async fn look(frame: &Frame) -> Result<Look> {
    Ok(Look(frame.call(include_str!("look.js"), &[]).await?))
}

/// Tells when a page has finished what it was doing.
struct Quiet {
    since: Instant,
    /// Until when requests from before count.
    earlier: Instant,
    deadline: Instant,
    /// Requests from before.
    ignored: HashSet<String>,
}

impl Quiet {
    fn new(timeout: Duration, ignored: HashSet<String>) -> Self {
        let since = Instant::now();
        Self {
            since,
            earlier: since + EARLIER,
            deadline: since + timeout,
            ignored,
        }
    }

    /// Whether anything loads that was not there before.
    fn loading(&mut self, page: &Page) -> bool {
        let loading = page.loading().iter().any(|id| !self.ignored.contains(id));
        if loading {
            self.since = Instant::now();
        }
        loading
    }

    /// Whether nothing has loaded for a while, or time is up.
    fn is_over(&mut self, page: &Page) -> bool {
        if !self.loading(page) && Instant::now() < self.earlier && !page.loading().is_empty() {
            self.since = Instant::now();
        }
        self.since.elapsed() >= QUIET || Instant::now() >= self.deadline
    }
}

impl<'r> Run<'r> {
    pub(crate) async fn paginate(
        &mut self,
        step: &'r Step,
        next: &'r Selector,
        max: usize,
    ) -> Result<Flow> {
        let outer = self.here();
        let outer_row = self.row.clone();
        let mut page = 0;
        let result = loop {
            match self.one_page(step, page).await {
                Ok(Flow::Next) => {}
                other => break other,
            }
            page += 1;
            let end = match page == max {
                true => Ok(Some(LoopEnd::Max)),
                false => self.click_for_more(next, step, Duration::ZERO).await,
            };
            match end {
                Ok(None) => self.row.clone_from(&outer_row),
                Ok(Some(end)) => break Ok(self.ended(step, end, page)),
                Err(e) => break Err(e),
            }
        };
        self.put_back(&outer);
        self.row = outer_row;
        result
    }

    /// Runs the steps of `paginate` for one page, and returns to it if they left it.
    async fn one_page(&mut self, step: &'r Step, page: usize) -> Result<Flow> {
        let mut start = self.start(&[], true).await?;
        let mut here = self.here();
        self.loops.push(Turn::new(step, page));
        let result = self.inside(step, 0).await;
        self.loops.pop();
        if let Flow::Stop = result? {
            return Ok(Flow::Stop);
        }
        let timeout = self.timeout(step);
        self.come_back(&mut start, &mut here, None, &mut Vec::new(), timeout)
            .await?;
        self.put_back(&here);
        Ok(Flow::Next)
    }

    pub(crate) async fn load_more(
        &mut self,
        step: &'r Step,
        at: &'r Selector,
        max: usize,
        pause: Duration,
    ) -> Result<Flow> {
        let mut clicks = 0;
        let end = loop {
            if clicks == max {
                break LoopEnd::Max;
            }
            if let Some(end) = self.click_for_more(at, step, pause).await? {
                break end;
            }
            clicks += 1;
        };
        Ok(self.ended(step, end, clicks))
    }

    pub(crate) async fn scroll_to_end(
        &mut self,
        step: &'r Step,
        max: usize,
        pause: Duration,
    ) -> Result<Flow> {
        let mut scrolls = 0;
        let end = loop {
            if scrolls == max {
                break LoopEnd::Max;
            }
            let ignored = self.page.loading();
            let height = self.scroll("end").await?;
            scrolls += 1;
            // Before that, nothing new says nothing.
            self.wait_until_drawn(step).await?;
            tokio::time::sleep(pause).await;
            let mut quiet = Quiet::new(self.timeout(step), ignored.clone());
            let mut is_again = false;
            loop {
                tokio::time::sleep(POLL).await;
                if self.scroll("stay").await? > height {
                    self.drawn = true;
                    break;
                }
                if quiet.is_over(&self.page) {
                    let deadline = quiet.deadline;
                    // A page can miss that its end came into view, so it comes into view once more.
                    let is_last = is_again || Instant::now() >= deadline;
                    if is_last || self.scroll("back").await? == 0.0 {
                        return Ok(self.ended(step, LoopEnd::Unchanged, scrolls));
                    }
                    is_again = true;
                    self.wait_until_drawn(step).await?;
                    self.scroll("end").await?;
                    self.wait_until_drawn(step).await?;
                    quiet = Quiet {
                        deadline,
                        ..Quiet::new(self.timeout(step), ignored.clone())
                    };
                }
            }
        };
        Ok(self.ended(step, end, scrolls))
    }

    /// Waits until Chrome has drawn the page as it is now.
    async fn wait_until_drawn(&mut self, step: &Step) -> Result<()> {
        let most = EARLIER.min(self.timeout(step)).as_millis() as u64;
        let _: Value = self.scope.frame.call(DRAWN, &[most.into()]).await?;
        Ok(())
    }

    /// The height of what scrolls, after going to its `end`, or as it is with `stay`. With `back`, goes
    /// back a little instead, and says how far.
    async fn scroll(&mut self, go: &str) -> Result<f64> {
        let script = include_str!("scroll.js");
        let height = self.scope.call(script, &[go.into()]).await?;
        Ok(height.as_f64().unwrap_or_default())
    }

    pub(crate) fn ended(&mut self, step: &Step, reason: LoopEnd, times: usize) -> Flow {
        self.note("end", reason.name());
        self.note("times", times);
        let event = Event::LoopEnded {
            step: &step.common.id.0,
            position: &self.position(),
            reason,
            times,
        };
        match (self.on_event)(event) {
            Next::Continue(()) => Flow::Next,
            Next::Break(()) => Flow::Stop,
        }
    }

    pub(crate) fn timeout(&self, step: &Step) -> Duration {
        let timeout = step
            .common
            .timeout
            .unwrap_or(self.plan.bot.settings.timeout);
        Duration::from_millis(timeout.into())
    }

    /// Clicks a button for more content and waits for it, or says why there is none.
    async fn click_for_more(
        &mut self,
        at: &Selector,
        step: &Step,
        pause: Duration,
    ) -> Result<Option<LoopEnd>> {
        let timeout = self.timeout(step);
        let mut quiet = Quiet::new(timeout, HashSet::new());
        let frame = loop {
            let end = match self.button(at).await? {
                Ok(frame) => break frame,
                Err(end) => end,
            };
            // It may be on its way, or be disabled while the page loads.
            if quiet.is_over(&self.page) {
                return Ok(Some(end));
            }
            tokio::time::sleep(POLL).await;
        };
        let click = OnElement::Click {
            button: Button::Left,
            js: false,
        };
        let changed = self.change(at, click, &frame, step, pause).await?;
        Ok((!changed).then_some(LoopEnd::Unchanged))
    }

    /// Does something to an element in `frame` that brings other content, and waits for that. Says
    /// whether it came.
    pub(crate) async fn change(
        &mut self,
        at: &Selector,
        act: OnElement,
        frame: &Frame,
        step: &Step,
        pause: Duration,
    ) -> Result<bool> {
        let documents = self.documents(frame);
        let main = self.page.main_frame();
        let ids = (main.document_id(), frame.document_id());
        let url = self.page.url();
        let before = look(frame).await?;
        let ignored = self.page.loading();
        self.on_element(at, act, step).await?;
        tokio::time::sleep(pause).await;

        let mut quiet = Quiet::new(self.timeout(step), ignored);
        let mut last = before.clone();
        loop {
            if (main.document_id(), frame.document_id()) != ids {
                self.follow(documents, step).await?;
                return Ok(true);
            }
            let now = match look(frame).await {
                Ok(now) => now,
                // Its document may be going away.
                Err(e) if e.is_final() || quiet.is_over(&self.page) => return Err(e),
                Err(_) => last.clone(),
            };
            let late = Instant::now() >= quiet.deadline;
            if now != before {
                if late || (now == last && !quiet.loading(&self.page)) {
                    self.drawn = true;
                    return Ok(true);
                }
            } else if quiet.is_over(&self.page) {
                return Ok(self.page.url() != url);
            }
            last = now;
            tokio::time::sleep(POLL).await;
        }
    }

    /// The frame of the button `at` finds, or why it cannot be clicked.
    async fn button(&mut self, at: &Selector) -> Result<std::result::Result<Frame, LoopEnd>> {
        let queries = self.queries(at)?;
        let found = match select::find(&self.scope, &queries, 1).await {
            Ok(found) => found,
            Err(e) => {
                self.passing(e.into())?;
                return Ok(Err(LoopEnd::Missing));
            }
        };
        let Some(element) = found.elements.first() else {
            return Ok(Err(LoopEnd::Missing));
        };
        let script = format!(
            "function() {{
                const off = (el) => el && el.classList.contains('disabled');
                if (this.matches(':disabled') || this.closest('[aria-disabled=true]')
                    || off(this) || off(this.parentElement)) return 'disabled';
                return ({}).call(this) ? 'ready' : 'hidden';
            }}",
            rado_cdp::locator::IS_VISIBLE
        );
        // An error means that the element was just replaced.
        let state = element.handle.evaluate::<String>(&script, &[]).await;
        let _ = element.handle.clone().dispose().await;
        Ok(match state.as_deref() {
            Ok("ready") => Ok(element.frame.clone()),
            Ok("hidden") => Err(LoopEnd::Hidden),
            Ok(_) => Err(LoopEnd::Disabled),
            Err(e) if e.is_browser_lost() => return Err(Error::from(state.unwrap_err())),
            Err(_) => Err(LoopEnd::Missing),
        })
    }
}

impl Scope {
    /// Calls a function with the current element as `this`, if there is one.
    pub(crate) async fn call(&self, function: &str, args: &[Value]) -> Result<Value> {
        Ok(match &self.element {
            Some(element) => element.evaluate(function, args).await?,
            None => self.frame.call(function, args).await?,
        })
    }
}
