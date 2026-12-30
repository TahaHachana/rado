//! Iterations of a loop that run side by side (RUN-7). Each is a run of its own that keeps what it
//! would tell. The run around them tells it in the order of the list, so that nobody can see from
//! the rows, errors and trace that it was not one by one.

use std::collections::HashSet;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::stream::FuturesOrdered;
use rado_cdp::{BrowserContext, Page};
use serde_json::{Map, Value};
use tokio::sync::RwLock;

use crate::capture::{Capture, ERRORS, PageFiles};
use crate::error::{Code, Error};
use crate::event::{Event, From, Outcome, Row, StepEnd, StepStart};
use crate::files::Files;
use crate::pages::LoopEnd;
use crate::place::{Here, Place};
use crate::robots::Sites;
use crate::run::{Flow, Loop, Next, Result, Run, Turn};
use crate::select::Element;

/// An iteration that ended.
struct Branch {
    told: Vec<Told>,
    result: Result<Flow>,
    row: Row,
    message: Option<String>,
    sites: Sites,
    uncounted: Duration,
}

/// An event to tell of later.
enum Told {
    Started(Start),
    Reached(Start),
    Ended(Box<End>),
    Row {
        row: Map<String, Value>,
        step: usize,
        from: From,
    },
    Saved(Saved),
    Absorbed(Box<Error>),
    Warning(String),
    LoopEnded {
        step: String,
        position: String,
        reason: LoopEnd,
        times: usize,
    },
}

struct Start {
    n: usize,
    parent: Option<usize>,
    step: String,
    action: &'static str,
    position: String,
    at: Duration,
}

struct End {
    start: Start,
    time: Duration,
    outcome: Outcome,
    attempts: u32,
    facts: Map<String, Value>,
    error: Option<Error>,
    files: Option<Arc<PageFiles>>,
}

/// A file that was saved. If nobody is told of it, one by one there would be none.
struct Saved {
    path: String,
    bytes: u64,
    file: PathBuf,
    is_told: bool,
}

impl Drop for Saved {
    fn drop(&mut self) {
        if !self.is_told {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

impl Told {
    fn of(event: &Event<'_>, files: &Files) -> Option<Self> {
        Some(match event {
            // Only the run itself tells of it, at its start.
            Event::Loads(_) => return None,
            Event::Started(start) => Self::Started(Start::of(start)),
            Event::Reached(start) => Self::Reached(Start::of(start)),
            Event::Ended(end) => Self::Ended(Box::new(End {
                start: Start::of(end.start),
                time: end.time,
                outcome: end.outcome,
                attempts: end.attempts,
                facts: end.facts.clone(),
                error: end.error.cloned(),
                files: end.files.cloned(),
            })),
            Event::Row {
                row, step, from, ..
            } => Self::Row {
                row: (*row).clone(),
                step: *step,
                from: (*from).clone(),
            },
            Event::Saved { path, bytes } => Self::Saved(Saved {
                path: (*path).to_owned(),
                bytes: *bytes,
                file: files.at(path),
                is_told: false,
            }),
            Event::Absorbed(error) => Self::Absorbed(Box::new((*error).clone())),
            Event::Warning(message) => Self::Warning((*message).to_owned()),
            Event::LoopEnded {
                step,
                position,
                reason,
                times,
            } => Self::LoopEnded {
                step: (*step).to_owned(),
                position: (*position).to_owned(),
                reason: *reason,
                times: *times,
            },
            // Only a debugger pauses, and it has no branches.
            Event::Paused(_) | Event::Picked(_) | Event::Resumed => return None,
        })
    }
}

impl Start {
    fn of(start: &StepStart<'_>) -> Self {
        Self {
            n: start.n,
            parent: start.parent,
            step: start.step.to_owned(),
            action: start.action,
            position: start.position.clone(),
            at: start.at,
        }
    }

    /// The step, with the numbers it has in the whole run.
    fn event(&self, number: impl Fn(usize) -> usize) -> StepStart<'_> {
        StepStart {
            n: number(self.n),
            parent: self.parent.map(number),
            step: &self.step,
            action: self.action,
            position: self.position.clone(),
            at: self.at,
        }
    }
}

/// The tabs that the iterations of one loop opened, to close them if the loop ends early.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tabs {
    open: Arc<Mutex<Open>>,
    /// Each tab that is about to open holds this, until it is in `open` or closed again.
    opening: Arc<RwLock<()>>,
}

#[derive(Debug, Default)]
struct Open {
    pages: Vec<Page>,
    is_over: bool,
}

impl Tabs {
    pub async fn open(&self, context: BrowserContext) -> Result<Page> {
        let tabs = self.clone();
        let held = self.opening.clone().read_owned().await;
        // It goes on if the iteration is dropped, so that no tab is left without an owner.
        let opening = tokio::spawn(async move {
            let _held = held;
            let page = context.new_page().await?;
            let is_over = {
                let mut open = tabs.open.lock().unwrap();
                open.pages.retain(|page| !page.is_closed());
                open.pages.push(page.clone());
                open.is_over
            };
            if is_over {
                let _ = page.close().await;
            }
            Ok(page)
        });
        let gone = |e| {
            Err(Error::new(
                Code::BrowserError,
                format!("no tab opened: {e}"),
            ))
        };
        opening.await.unwrap_or_else(gone)
    }

    /// Closes those that are left, and those that are about to open.
    async fn close(&self) {
        let pages = {
            let mut open = self.open.lock().unwrap();
            open.is_over = true;
            std::mem::take(&mut open.pages)
        };
        let open = pages.iter().filter(|page| !page.is_closed());
        futures::future::join_all(open.map(Page::close)).await;
        // rado may end right after the run, and would leave them in a browser that it joined.
        let _ = self.opening.write().await;
    }
}

impl<'r> Run<'r> {
    /// Runs the iterations of a loop, `most` at a time. Puts the rows they end with in `items`.
    pub(crate) async fn side_by_side(
        &mut self,
        each: &Loop<'r>,
        elements: &[Element],
        here: &Here,
        most: usize,
        items: &mut Vec<Value>,
    ) -> Result<Flow> {
        // Numbers after this one are given by the iterations, each on its own.
        let last = self.started;
        let tabs = Tabs::default();
        let mut running = FuturesOrdered::new();
        let mut rest = each.picked.iter().enumerate();
        let mut result = Ok(Flow::Next);
        let mut n = 0;
        loop {
            while running.len() < most
                && let Some(at) = rest.next()
            {
                running.push_back(self.branch(each, at, elements, here, last, &tabs));
            }
            let Some(branch) = running.next().await else {
                break;
            };
            n += 1;
            self.note("times", n);
            self.sites.join(branch.sites);
            // They did it at the same time.
            self.uncounted += branch.uncounted / most as u32;
            let go_on = self.tell(branch.told, last, branch.result.is_err());
            self.tell_robots();
            if go_on.is_break() {
                result = Ok(Flow::Stop);
                break;
            }
            match branch.result {
                Ok(Flow::Next) => items.push(branch.row.into_value()),
                Ok(Flow::Skip) => {}
                other => {
                    self.message = branch.message;
                    result = other;
                    break;
                }
            }
        }
        drop(running);
        tabs.close().await;
        result
    }

    /// An iteration that runs beside others: which it is, and for which of the elements. Its steps
    /// are numbered on from `started`.
    fn branch(
        &self,
        each: &Loop<'r>,
        (n, &index): (usize, &usize),
        elements: &[Element],
        here: &Here,
        started: usize,
        tabs: &Tabs,
    ) -> Pin<Box<dyn Future<Output = Branch> + Send + 'r>> {
        let (plan, options, step) = (self.plan, self.options, each.step);
        let page = self.page.clone();
        let first = self.first.clone();
        let (log, loads) = (self.log.clone(), self.loads.clone());
        let row = match each.into {
            Some(_) => Row::default(),
            None => self.row.clone(),
        };
        let (fields, vars) = (self.fields, self.vars.clone());
        let mut loops = self.loops.clone();
        loops.push(Turn::new(step, n));
        let (around, lists) = (self.around.clone(), self.lists.clone());
        let scope = elements[index].scope();
        let mut trail = here.trail.clone();
        trail.places.push(Place {
            list: each.list.clone(),
            index,
        });
        let (drawn, scripts, kept) = (self.drawn, self.scripts.clone(), self.kept.clone());
        let (since, current) = (self.since, self.current);
        let (depth, absorbers) = (self.depth, self.absorbers);
        let sites = self.sites.known();
        let files = self.files_folder.clone();
        let files_folder = files.clone();
        let tabs = tabs.clone();
        Box::pin(async move {
            let mut told = Vec::new();
            let mut hear = |event: Event<'_>| {
                told.extend(Told::of(&event, &files));
                Next::Continue(())
            };
            let mut run = Run::begin(plan, options, &page, log, &mut hear);
            run.first = first;
            run.loads = loads;
            run.row = row;
            run.fields = fields;
            run.vars = vars;
            run.loops = loops;
            run.around = around;
            run.lists = lists;
            run.scope = scope;
            run.trail = trail;
            run.drawn = drawn;
            run.scripts = scripts;
            run.kept = kept;
            run.since = since;
            run.started = started;
            run.current = current;
            run.depth = depth;
            run.absorbers = absorbers;
            run.sites = sites;
            run.files_folder = files_folder;
            run.tabs = Some(tabs);
            let result = run.inside(step, 0).await;
            let (row, message) = (run.row, run.message);
            let (sites, uncounted) = (run.sites, run.uncounted);
            Branch {
                told,
                result,
                row,
                message,
                sites,
                uncounted,
            }
        })
    }

    /// Tells what an iteration kept, as if it ran now. Numbers of steps up to `last` are from
    /// before the loop. If a listener ends the run, only the steps under way end.
    fn tell(&mut self, told: Vec<Told>, last: usize, has_failed: bool) -> Next {
        let before = self.started;
        let number = |n: usize| if n > last { n - last + before } else { n };
        let mut open = HashSet::new();
        let mut go_on = Next::Continue(());
        for told in told {
            if go_on.is_break() {
                if let Told::Ended(mut end) = told
                    && open.remove(&end.start.n)
                {
                    end.outcome = Outcome::Stopped;
                    end.error = None;
                    if self.options.capture != Capture::Always {
                        end.files = None;
                    }
                    let _ = self.tell_end(*end, number);
                }
                continue;
            }
            go_on = match told {
                Told::Started(start) => {
                    self.started += 1;
                    open.insert(start.n);
                    (self.on_event)(Event::Started(&start.event(number)))
                }
                Told::Reached(start) => {
                    self.started += 1;
                    open.insert(start.n);
                    (self.on_event)(Event::Reached(&start.event(number)))
                }
                Told::Ended(mut end) => {
                    open.remove(&end.start.n);
                    if end.outcome == Outcome::Absorbed {
                        self.absorbed += 1;
                    }
                    if end.files.is_some() && self.options.capture == Capture::Errors {
                        // The iteration did not know of those beside it.
                        let kept = self.kept.entry(end.start.step.clone()).or_default();
                        *kept += 1;
                        let ends_run = has_failed && end.outcome == Outcome::Failed;
                        if *kept > ERRORS && !ends_run {
                            end.files = None;
                        }
                    }
                    self.tell_end(*end, number)
                }
                Told::Row { row, step, from } => {
                    self.rows += 1;
                    let steps = |steps: Vec<usize>| steps.into_iter().map(number).collect();
                    let from = from.into_iter().map(|(name, all)| (name, steps(all)));
                    (self.on_event)(Event::Row {
                        row: &row,
                        number: self.rows,
                        step: number(step),
                        from: &from.collect(),
                    })
                }
                Told::Saved(mut saved) => {
                    saved.is_told = true;
                    let (path, bytes) = (&*saved.path, saved.bytes);
                    (self.on_event)(Event::Saved { path, bytes })
                }
                Told::Absorbed(error) => (self.on_event)(Event::Absorbed(&error)),
                Told::Warning(message) => (self.on_event)(Event::Warning(&message)),
                Told::LoopEnded {
                    step,
                    position,
                    reason,
                    times,
                } => (self.on_event)(Event::LoopEnded {
                    step: &step,
                    position: &position,
                    reason,
                    times,
                }),
            };
        }
        go_on
    }

    fn tell_end(&mut self, mut end: End, number: impl Fn(usize) -> usize) -> Next {
        if end.start.action == "emit"
            && let Some(row) = end.facts.get_mut("number")
        {
            *row = self.rows.into();
        }
        (self.on_event)(Event::Ended(&StepEnd {
            start: &end.start.event(number),
            time: end.time,
            outcome: end.outcome,
            attempts: end.attempts,
            facts: &end.facts,
            error: end.error.as_ref(),
            files: end.files.as_ref(),
        }))
    }
}
