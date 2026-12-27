//! What each step of the bot did in a run (EDT-14). It is as long as the bot, however long the run is.

use std::collections::BTreeMap;

use rado_run::history::{Filter, History, fit};
use rado_run::{Error, Event, Outcome, StageCount, StageState};
use serde_json::{Value, json};

/// How many errors of a stage are kept, beside the one that ended the flow. All are in the log.
const ERRORS: usize = 20;

#[derive(Debug, Default)]
pub struct Did {
    steps: BTreeMap<String, Step>,
    /// The steps that have started and not ended, from the outermost to the innermost.
    under_way: Vec<UnderWay>,
    /// The steps that failed, while one around them may still pass over that.
    failed: Vec<String>,
    /// What the stages did, if it is a flow, as tabs get it.
    stages: serde_json::Map<String, Value>,
    /// The first errors of each stage that the flow went on after (EDT-24).
    absorbed: BTreeMap<String, Vec<Value>>,
    /// The error that ended the flow.
    ended_by: Option<Value>,
    /// Whether tabs do not know all of it.
    pub is_new: bool,
}

#[derive(Debug, Default)]
struct Step {
    /// How often it ended.
    ran: usize,
    /// How often a loop has gone round.
    rounds: usize,
    /// Where it went round last, such as `pages[1].books[4]`.
    last: String,
    /// How often it failed, and so did what is around it.
    failed: usize,
    /// How often it failed, and the run went on.
    absorbed: usize,
    /// Why it failed last.
    error: Option<String>,
}

#[derive(Debug)]
struct UnderWay {
    n: u64,
    id: String,
    /// How many steps had failed before.
    failed: usize,
}

impl Did {
    /// What the steps did in a run that is over.
    pub fn of(history: &History) -> Result<Self, String> {
        let mut did = Self::default();
        for event in history.events(&Filter::default())? {
            let text = |name: &str| event[name].as_str().unwrap_or_default();
            let n = event["n"].as_u64().unwrap_or_default();
            let (id, position) = (text("step"), text("position"));
            match text("event") {
                "start" => did.started(n, id, position),
                "step" => {
                    let error = event["error"]["message"].as_str();
                    did.ended(n, id, position, text("outcome"), error);
                }
                _ => {}
            }
        }
        // It is over, even if it was cut.
        did.under_way.clear();
        Ok(did)
    }

    pub fn hear(&mut self, event: &Event<'_>) {
        match event {
            Event::Started(start) | Event::Reached(start) => {
                self.started(start.n as u64, start.step, &start.position);
            }
            Event::Ended(end) => {
                let start = end.start;
                let error = end.error.map(|error| error.message.as_str());
                let outcome = end.outcome.name();
                self.ended(start.n as u64, start.step, &start.position, outcome, error);
            }
            _ => return,
        }
        self.is_new = true;
    }

    /// Notes an error at a stage, which the flow went on after.
    pub fn absorbed(&mut self, error: &Error) {
        let Some(stage) = &error.step else { return };
        let errors = self.absorbed.entry(stage.clone()).or_default();
        if errors.len() < ERRORS {
            errors.push(error.to_json());
            self.is_new = true;
        }
    }

    /// Notes how many rows each stage of a flow had. `error` is what ended the flow, once it is
    /// over: a stage that was not done by then does nothing any more.
    pub fn count(&mut self, stages: &[StageCount], is_over: bool, error: Option<&Error>) {
        let about = stages.iter().map(|count| {
            let error = error.filter(|error| error.step.as_ref() == Some(&count.stage));
            let state = match (error, count.state) {
                (Some(_), _) => "failed",
                (None, StageState::Done) => "done",
                (None, _) if is_over => "ended",
                (None, state) => state.name(),
            };
            let about = json!({
                "state": state,
                "came": count.came,
                "went": count.went,
                "ran": u8::from(state == "done"),
                "failed": u8::from(error.is_some()),
                "absorbed": count.dropped,
                "error": error.map(|error| &error.message),
            });
            (count.stage.clone(), about)
        });
        let stages = about.collect();
        self.ended_by = error.map(Error::to_json);
        self.is_new |= self.stages != stages;
        self.stages = stages;
    }

    pub fn to_json(&self) -> Value {
        if !self.stages.is_empty() {
            let mut stages = self.stages.clone();
            for (id, about) in &mut stages {
                let ended_by = self.ended_by.iter().filter(|error| error["step"] == **id);
                let absorbed = self.absorbed.get(id).into_iter().flatten();
                let errors: Vec<_> = ended_by.chain(absorbed).collect();
                about["errors"] = json!(errors);
            }
            return json!({ "steps": stages });
        }
        let steps = self.steps.iter().map(|(id, step)| {
            let about = json!({
                "ran": step.ran,
                "rounds": step.rounds,
                "failed": step.failed,
                "absorbed": step.absorbed,
                "error": step.error,
            });
            (id.clone(), about)
        });
        json!({
            "steps": steps.collect::<serde_json::Map<_, _>>(),
            "at": self.under_way.last().map(|step| &step.id),
        })
    }

    fn step(&mut self, id: &str) -> &mut Step {
        // Most are there already, and need no copy of the id.
        if !self.steps.contains_key(id) {
            self.steps.insert(id.to_owned(), Step::default());
        }
        self.steps.get_mut(id).unwrap()
    }

    fn started(&mut self, n: u64, id: &str, position: &str) {
        self.goes_round(position);
        // A loop that starts again is in its first round again.
        self.step(id).last.clear();
        self.under_way.push(UnderWay {
            n,
            id: id.to_owned(),
            failed: self.failed.len(),
        });
    }

    fn ended(&mut self, n: u64, id: &str, position: &str, outcome: &str, error: Option<&str>) {
        self.goes_round(position);
        let mut before = self.failed.len();
        if let Some(at) = self.under_way.iter().rposition(|step| step.n == n) {
            before = self.under_way[at].failed.min(before);
            self.under_way.truncate(at);
        }
        let step = self.step(id);
        step.ran += 1;
        if let Some(error) = error {
            step.error = Some(fit(error));
        }
        if outcome == Outcome::Failed.name() {
            step.failed += 1;
            self.failed.push(id.to_owned());
            return;
        }
        if outcome == Outcome::Absorbed.name() {
            step.absorbed += 1;
        }
        // What failed in it was passed over with that.
        for id in self.failed.split_off(before) {
            let step = self.step(&id);
            step.failed -= 1;
            step.absorbed += 1;
        }
    }

    /// Counts the rounds of the innermost loop around a step.
    fn goes_round(&mut self, position: &str) {
        let innermost = position.rsplit('.').next().unwrap_or_default();
        let Some((id, _)) = innermost.split_once('[') else {
            return;
        };
        let step = self.step(id);
        if step.last != position {
            position.clone_into(&mut step.last);
            step.rounds += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(did: &Did, id: &str) -> [usize; 4] {
        let step = &did.steps[id];
        [step.ran, step.rounds, step.failed, step.absorbed]
    }

    #[test]
    fn edt_14_rounds_are_counted_through_nested_loops() {
        let mut did = Did::default();
        let mut n = 1;
        did.started(1, "pages", "");
        for page in 0..2 {
            let page = format!("pages[{page}]");
            n += 1;
            let books = n;
            did.started(books, "books", &page);
            for book in 0..3 {
                let book = format!("{page}.books[{book}]");
                for id in ["read", "out"] {
                    n += 1;
                    did.ended(n, id, &book, "ok", None);
                }
            }
            did.ended(books, "books", &page, "ok", None);
        }
        assert_eq!(did.to_json()["at"], "pages");
        did.ended(1, "pages", "", "ok", None);
        assert_eq!(about(&did, "pages"), [1, 2, 0, 0]);
        assert_eq!(about(&did, "books"), [2, 6, 0, 0]);
        assert_eq!(about(&did, "out"), [6, 0, 0, 0]);
        assert_eq!(did.to_json()["at"], Value::Null);

        // A loop with one round that is tried again went round twice.
        for n in [100, 102] {
            did.started(n, "again", "");
            did.ended(n + 1, "in", "again[0]", "ok", None);
            did.ended(n, "again", "", "ok", None);
        }
        assert_eq!(about(&did, "again"), [2, 2, 0, 0]);
    }

    #[test]
    fn edt_14_an_error_that_is_passed_over_is_no_failure() {
        let mut did = Did::default();
        did.started(1, "try", "");
        did.ended(2, "first", "", "failed", Some("gone"));
        did.ended(3, "second", "", "ok", None);
        did.ended(1, "try", "", "ok", None);
        assert_eq!(about(&did, "first"), [1, 0, 0, 1]);
        assert_eq!(about(&did, "try"), [1, 0, 0, 0]);

        did.started(4, "each", "");
        did.ended(5, "read", "each[0]", "absorbed", Some("gone"));
        did.ended(6, "read", "each[1]", "failed", Some("lost"));
        did.ended(4, "each", "", "failed", Some("lost"));
        assert_eq!(about(&did, "read"), [2, 0, 1, 1]);
        assert_eq!(about(&did, "each"), [1, 2, 1, 0]);
        assert_eq!(did.to_json()["steps"]["read"]["error"], "lost");
        // What failed before is not passed over by what comes later.
        did.ended(7, "other", "", "ok", None);
        assert_eq!(about(&did, "each"), [1, 2, 1, 0]);
    }
}
