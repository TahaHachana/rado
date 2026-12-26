//! The loops `while` and `each_option` (STP-17, STP-18), and the rows of loops (ROW-2, ROW-4).

use std::time::Duration;

use rado_bot as bot;
use rado_bot::{Format, Selector, Step};
use rado_cdp::ElementHandle;
use serde_json::{Value, json};

use crate::action::OnElement;
use crate::error::{Code, Error};
use crate::event::Row;
use crate::pages::LoopEnd;
use crate::place::{Here, Start};
use crate::run::{Flow, Result, Run, Turn, Wait, written};
use crate::select::Element;

const OPTIONS: &str = include_str!("options.js");

/// How often `while` repeats without a `max`.
const MOST: usize = 1000;

/// The rows of a loop.
pub(crate) struct Rows<'r> {
    /// The row around the loop.
    pub outer: Row,
    /// The list field that the loop fills instead of changing the row.
    into: Option<&'r str>,
    pub items: Vec<Value>,
}

/// An option of a `<select>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// Its place among all options.
    place: u64,
    pub text: String,
    pub value: String,
}

impl Choice {
    fn read((place, text, value): (u64, String, String)) -> Self {
        Self { place, text, value }
    }

    /// Chooses it in `select`.
    pub(crate) async fn choose(&self, select: &ElementHandle) -> Result<()> {
        let args = [json!(self.place), json!(self.text), json!(self.value)];
        let left: Option<Vec<(u64, String, String)>> = select.evaluate(OPTIONS, &args).await?;
        let Some(left) = left else { return Ok(()) };
        let left: Vec<_> = left.into_iter().map(|(_, text, _)| text).collect();
        let message = format!("the option {:?} is gone or disabled", self.text);
        Err(Error::new(Code::NotFound, message).fact("options", left))
    }
}

impl<'r> Run<'r> {
    pub(crate) fn begin_rows(&mut self, into: Option<&'r str>) -> Rows<'r> {
        if let Some(list) = into {
            self.lists.push(list);
            self.fields = self.fields_here();
        }
        Rows {
            outer: std::mem::take(&mut self.row),
            into,
            items: Vec::new(),
        }
    }

    /// Runs the steps of a loop once, with a row of their own.
    pub(crate) async fn turn(
        &mut self,
        step: &'r Step,
        turn: Turn<'r>,
        rows: &mut Rows<'r>,
    ) -> Result<Flow> {
        self.row = match rows.into {
            Some(_) => Row::default(),
            None => rows.outer.clone(),
        };
        self.note("times", turn.index + 1);
        self.loops.push(turn);
        let result = self.inside(step, 0).await;
        self.loops.pop();
        let row = std::mem::take(&mut self.row);
        Ok(match result? {
            Flow::Next => {
                if rows.into.is_some() {
                    rows.items.push(row.into_value());
                }
                Flow::Next
            }
            Flow::Skip => Flow::Next,
            Flow::Stop => Flow::Stop,
        })
    }

    /// Goes back to the row around a loop, and adds what the loop made if it went well.
    pub(crate) fn end_rows(&mut self, rows: Rows<'r>, is_ok: bool) {
        self.row = rows.outer;
        if let Some(list) = rows.into {
            self.lists.pop();
            self.fields = self.fields_here();
            if is_ok {
                // A second loop into the same field adds to it.
                self.row.add(list, rows.items, self.current);
            }
        }
    }

    /// Runs the steps of `while`.
    pub(crate) async fn repeat(
        &mut self,
        step: &'r Step,
        repeat: &'r bot::While,
        max: Option<usize>,
    ) -> Result<Flow> {
        let mut rows = self.begin_rows(repeat.into.as_deref());
        let mut times = 0;
        let result = loop {
            if max == Some(times) {
                break Ok(Some(LoopEnd::Max));
            }
            if times > 0 || !repeat.first {
                // It sees the row around the loop.
                self.row.clone_from(&rows.outer);
                match self.holds(&repeat.when).await {
                    Ok(true) => {}
                    Ok(false) => break Ok(Some(LoopEnd::Condition)),
                    Err(e) => break Err(e),
                }
            }
            if max.is_none() && times == MOST {
                let message = format!(
                    "the condition still holds after {MOST} times; set \"max\" if the loop is to \
                     go on for longer, or to end there"
                );
                let error = Error::new(Code::LoopLimit, message);
                break Err(error.fact("condition", repeat.when.write()));
            }
            match self.turn(step, Turn::new(step, times), &mut rows).await {
                Ok(Flow::Stop) => break Ok(None),
                Ok(_) => times += 1,
                Err(e) => break Err(e),
            }
        };
        self.end_rows(rows, result.is_ok());
        Ok(match result? {
            Some(end) => self.ended(step, end, times),
            None => Flow::Stop,
        })
    }

    /// Runs the steps of `each_option`.
    pub(crate) async fn each_option(
        &mut self,
        step: &'r Step,
        each: &'r bot::EachOption,
        skip: usize,
        max: usize,
    ) -> Result<Flow> {
        let (select, choices) = self.choices(&each.at, self.timeout(step)).await?;
        let mut start = self.start(&[select], true).await?;
        let mut here = self.here();
        let mut rows = self.begin_rows(each.into.as_deref());
        let mut result = Ok(Flow::Next);
        for (n, choice) in choices.into_iter().skip(skip).take(max).enumerate() {
            let one = self.one_option(
                step,
                &each.at,
                (n, choice),
                &mut rows,
                &mut start,
                &mut here,
            );
            result = one.await;
            if !matches!(result, Ok(Flow::Next)) {
                break;
            }
        }
        self.put_back(&here);
        self.end_rows(rows, result.is_ok());
        result
    }

    /// Chooses an option, runs the steps for it, and returns to the page of the loop.
    async fn one_option(
        &mut self,
        step: &'r Step,
        at: &Selector,
        (n, choice): (usize, Choice),
        rows: &mut Rows<'r>,
        start: &mut Start,
        here: &mut Here,
    ) -> Result<Flow> {
        // The selector can refer to the row around the loop.
        self.row.clone_from(&rows.outer);
        let timeout = self.timeout(step);
        let chosen = self.choose(step, at, &choice, start, timeout).await;
        chosen.map_err(|e| gone(e, &choice))?;
        let turn = Turn {
            choice: Some(choice),
            ..Turn::new(step, n)
        };
        if let Flow::Stop = self.turn(step, turn, rows).await? {
            return Ok(Flow::Stop);
        }
        self.come_back(start, here, None, &mut Vec::new(), timeout)
            .await?;
        self.put_back(here);
        Ok(Flow::Next)
    }

    /// Chooses an option, and waits for what the page makes of it.
    async fn choose(
        &mut self,
        step: &Step,
        at: &Selector,
        choice: &Choice,
        start: &mut Start,
        timeout: Duration,
    ) -> Result<()> {
        let mut found = self.find(at, 1, timeout).await?;
        let select = [found.elements.remove(0)];
        let _ = select[0].handle.clone().dispose().await;
        self.stay(start, &select).await?;
        let act = OnElement::Choose(choice.clone());
        self.change(at, act, &select[0].frame, step, Duration::ZERO)
            .await?;
        if self.is_open(start) {
            // Its URL may be another.
            self.stay(start, &select).await?;
        }
        Ok(())
    }

    /// The `<select>` that `at` finds, and its options. Waits for a first one.
    async fn choices(
        &mut self,
        at: &Selector,
        timeout: Duration,
    ) -> Result<(Element, Vec<Choice>)> {
        let mut wait = Wait::new(timeout);
        loop {
            let left = wait
                .deadline
                .saturating_duration_since(tokio::time::Instant::now());
            let mut found = self.find(at, 1, left).await?;
            let select = found.elements.remove(0);
            let args = [Value::Null, Value::Null, Value::Null];
            let options = select.handle.evaluate::<Value>(OPTIONS, &args).await;
            let _ = select.handle.clone().dispose().await;
            let error = match options {
                Ok(Value::String(_)) => {
                    let message = format!("{} is not a <select>", written(at)[found.selector]);
                    return Err(Error::invalid_value(message).fact("selector", written(at)));
                }
                Ok(options) => {
                    let options: Vec<_> = serde_json::from_value(options).unwrap_or_default();
                    if !options.is_empty() {
                        return Ok((select, options.into_iter().map(Choice::read).collect()));
                    }
                    let message = format!(
                        "{} has no option to choose within {} ms",
                        written(at)[found.selector],
                        timeout.as_millis()
                    );
                    Error::new(Code::NotFound, message)
                }
                Err(e) => self.passing(e.into())?,
            };
            if !wait.again().await {
                return Err(error
                    .fact("selector", written(at))
                    .fact("url", select.frame.url()));
            }
        }
    }
}

/// The error for an option that was there when the loop started.
fn gone(error: Error, choice: &Choice) -> Error {
    if error.code != Code::NotFound {
        return error;
    }
    let message = format!(
        "the option {:?} was there when the loop started, but not any more: {}",
        choice.text, error.message
    );
    let facts = error.facts.iter();
    facts.fold(
        Error::new(Code::LoopChanged, message),
        |error, (name, fact)| error.fact(name, fact.clone()),
    )
}
