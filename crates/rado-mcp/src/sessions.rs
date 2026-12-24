//! Debug sessions: runs that pause for an agent (AGT-9).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use rado_run::history::{self, describe};
use rado_run::{CommandError, Control, Event};
use serde_json::{Map, Value, json};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::runs::{FEW, ROWS, fit};
use crate::tools::Failure;

/// How many of the steps that ended are told.
const STEPS: usize = 8;

/// A run under a debugger.
pub struct Session {
    pub control: Control,
    told: Mutex<Told>,
    /// How many times it paused.
    pauses: watch::Sender<u64>,
    /// How many times it will have paused when it is done with the last command.
    expected: Mutex<u64>,
    used: Mutex<Instant>,
}

/// What happened since an agent was told last.
#[derive(Default)]
struct Told {
    place: Value,
    steps: VecDeque<String>,
    left_out: usize,
    rows: u64,
    row: Option<Value>,
}

impl Session {
    pub fn new(control: Control) -> Self {
        Self {
            control,
            told: Mutex::default(),
            pauses: watch::Sender::new(0),
            expected: Mutex::new(1),
            used: Mutex::new(Instant::now()),
        }
    }

    /// Takes note of what happens in the run.
    pub fn hear(&self, event: &Event<'_>) {
        let mut told = self.told.lock().unwrap();
        match event {
            Event::Paused(pause) => {
                told.place = json!({
                    "step": pause.step,
                    "do": pause.action,
                    "reason": pause.reason.name(),
                    "position": pause.position,
                    "url": pause.url,
                });
                if let Some(error) = pause.error {
                    told.place["error"] = fit(error.to_json(), FEW);
                }
                drop(told);
                self.touch();
                self.pauses.send_modify(|pauses| *pauses += 1);
            }
            Event::Ended(end) => {
                told.steps
                    .push_back(history::fit(&describe(&end.to_json())));
                if told.steps.len() > STEPS {
                    told.steps.pop_front();
                    told.left_out += 1;
                }
            }
            Event::Row { row, number, .. } => {
                told.rows = *number as u64;
                told.row = Some(Value::from((*row).clone()));
            }
            _ => {}
        }
    }

    /// Notes that an agent uses it.
    pub fn touch(&self) {
        *self.used.lock().unwrap() = Instant::now();
    }

    /// Returns when it has been paused for `limit` without being used.
    pub async fn idle(&self, limit: Duration) {
        loop {
            let used = *self.used.lock().unwrap();
            if used.elapsed() >= limit && self.control.is_paused() {
                return;
            }
            let next = (used + limit).max(Instant::now() + Duration::from_millis(100));
            tokio::time::sleep_until(next).await;
        }
    }

    /// Gives the run a command. `None` if it goes on, so that [`Session::paused`] is to be
    /// waited for.
    pub async fn command(
        &self,
        name: &str,
        params: &Map<String, Value>,
    ) -> Result<Option<Value>, Failure> {
        self.touch();
        let pauses = *self.pauses.borrow();
        let was_paused = self.control.is_paused();
        let answer = self.control.command(name, params).await;
        let answer = answer.map_err(|error| match error {
            CommandError::Params(message) => message.into(),
            CommandError::Failed(error) => Failure::from(vec![error]),
        })?;
        match name {
            "continue" | "step" | "over" | "out" | "to" | "retry" | "skip" => {}
            "pause" if was_paused => return Ok(None),
            "pause" => {}
            "stop" => {
                // Only its end is left to wait for.
                *self.expected.lock().unwrap() = u64::MAX;
                return Ok(None);
            }
            "run" => {
                // The answer tells of it.
                self.told.lock().unwrap().steps.clear();
                return Ok(Some(fit(answer, ROWS)));
            }
            _ => return Ok(Some(fit(answer, ROWS))),
        }
        *self.expected.lock().unwrap() = pauses + 1;
        Ok(None)
    }

    /// Returns once the last command is done, if the run does not end before.
    pub async fn paused(&self) {
        let expected = *self.expected.lock().unwrap();
        let mut pauses = self.pauses.subscribe();
        let _ = pauses.wait_for(|pauses| *pauses >= expected).await;
    }

    /// What happened since this was asked last, and where it is paused.
    pub fn news(&self) -> Value {
        let mut told = self.told.lock().unwrap();
        let mut said = json!({ "rows": told.rows });
        if !told.steps.is_empty() {
            let mut steps: Vec<_> = told.steps.drain(..).collect();
            if told.left_out > 0 {
                steps.insert(0, format!("... {} steps before these", told.left_out));
            }
            told.left_out = 0;
            said["did"] = steps.into();
        }
        if let Some(row) = told.row.take() {
            said["last_row"] = fit(row, FEW);
        }
        let is_there = *self.pauses.borrow() >= *self.expected.lock().unwrap();
        if is_there && self.control.is_paused() {
            said["paused"] = told.place.clone();
        }
        said
    }

    /// Tells of edits that were not saved.
    pub fn add_edits(&self, said: &mut Value) {
        let edits = self.control.edits();
        if !edits.is_empty() {
            said["unsaved"] = fit(edits.into(), FEW);
            said["save"] = "`debug` with the command `save` still writes these steps".into();
        }
    }
}
