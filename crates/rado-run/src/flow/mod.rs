//! Flows: bots, and work on their rows (spec section 11).
//!
//! Rows are pulled through the stages from the end, so nothing is read or run that nobody needs.

mod order;
mod rows;
mod work;

use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

use rado_bot::stage::{OnRowError, Read, Stage, Work as Defined};
use rado_bot::{Checked, Flow, Type};
use serde_json::{Map, Value, json};

use self::rows::{FileRows, Given};
use self::work::{Row, Took, Values, Work, has_script};
use crate::convert::{self, Mismatch, convert};
use crate::error::{Code, Error};
use crate::run::{Next, Result, Summary, new_id};
use crate::secret::Secrets;

/// How often it tells how far it is.
const PAUSE: Duration = Duration::from_millis(100);

/// Gives [`rado_bot::Flow::parse`] the bots of a flow whose file is in `folder`. None can be
/// elsewhere, also not by a link (FLW-4).
pub fn bots_in(folder: &Path) -> impl FnMut(&str) -> std::result::Result<String, String> {
    // The folder of `flow.json` has an empty path.
    let folder = match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    };
    let folder = folder.to_owned();
    move |path| {
        let within = folder.canonicalize().map_err(|e| e.to_string())?;
        let file = within.join(path).canonicalize();
        let file = file.map_err(|e| e.to_string())?;
        if !file.starts_with(&within) {
            return Err("it is a link to a file outside the flow's folder".into());
        }
        std::fs::read_to_string(file).map_err(|e| e.to_string())
    }
}

/// What a flow tells while it runs.
#[derive(Debug)]
pub enum FlowEvent<'e> {
    /// A row came to the end.
    Row(&'e Map<String, Value>),
    /// An error that `onError` passed over.
    Absorbed(&'e Error),
    /// How far it is. It comes now and then.
    Progress(&'e [StageCount]),
}

/// How many rows a stage had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageCount {
    /// The stage's id.
    pub stage: String,
    /// The rows that came in; `None` for one that makes them.
    pub came: Option<u64>,
    /// The rows that went on.
    pub went: u64,
    /// The rows that were dropped after an error.
    pub dropped: u64,
}

impl StageCount {
    /// The count as `--json` prints it.
    pub fn to_json(&self) -> Value {
        let mut json = json!({ "stage": self.stage });
        if let Some(came) = self.came {
            json["in"] = came.into();
        }
        json["out"] = self.went.into();
        json["dropped"] = self.dropped.into();
        json
    }
}

/// One run of a flow, ready to start.
pub struct FlowPlan<'f> {
    flow: &'f Flow,
    values: Values,
    secrets: Secrets,
    chain: Chain<'f>,
}

impl<'f> FlowPlan<'f> {
    /// Checks `inputs` against what the flow declares, and opens the files that it reads. Reports
    /// everything that is wrong with them.
    pub fn new(
        checked: &'f Checked,
        inputs: &Map<String, Value>,
    ) -> std::result::Result<Self, Vec<Error>> {
        let flow = &checked.flow;
        let inputs = convert::inputs(&flow.inputs, inputs)?;
        let secrets = Secrets::new(&flow.inputs, &inputs);
        let (id, time) = new_id();
        let values = Values { inputs, id, time };
        let chain = Chain::new(&flow.stages, &values)?;
        Ok(Self {
            flow,
            values,
            secrets,
            chain,
        })
    }

    /// The run's id.
    pub fn id(&self) -> &str {
        &self.values.id
    }

    /// How many rows each stage had so far.
    pub fn counts(&self) -> Vec<StageCount> {
        self.chain.counts()
    }

    /// Runs the flow, reporting to `on_event` as it goes. What it did stays if it is dropped.
    pub async fn run(
        &mut self,
        on_event: &mut (dyn FnMut(FlowEvent<'_>) -> Next + Send),
    ) -> Summary {
        let mut summary = Summary {
            id: self.values.id.clone(),
            error: None,
            message: None,
            rows: 0,
            absorbed: 0,
        };
        let mut tell = Tell {
            secrets: &self.secrets,
            on_event,
            absorbed: 0,
            told: Instant::now(),
        };
        loop {
            let row = match self.chain.next(&self.values, &mut tell).await {
                Ok(Some(row)) => self.output(row, summary.rows),
                Ok(None) => break,
                Err(e) => Err(e),
            };
            match row {
                Ok(row) => {
                    summary.rows += 1;
                    if (tell.on_event)(FlowEvent::Row(&row)).is_break() {
                        break;
                    }
                }
                Err(e) => {
                    summary.error = Some(self.secrets.mask_error(e));
                    break;
                }
            }
        }
        summary.absorbed = tell.absorbed;
        summary
    }

    /// A row as the flow declares it (FLW-5).
    fn output(&self, mut row: Row, number: usize) -> Result<Row> {
        let fields = &self.flow.output;
        row.retain(|name, _| fields.contains_key(name));
        let mut row = convert::row(&row, fields)
            .map_err(mismatch)
            .map_err(|e| e.at("output", || format!("row {number}")))?;
        self.secrets.mask_all(&mut row);
        Ok(row)
    }
}

/// The error for a value that does not have its type.
fn mismatch(e: Mismatch) -> Error {
    Error::invalid_value(format!("{}: {}", e.path, e.message))
        .fact("field", e.path)
        .fact("value", e.value)
}

/// Tells of what happens.
struct Tell<'t> {
    secrets: &'t Secrets,
    on_event: &'t mut (dyn FnMut(FlowEvent<'_>) -> Next + Send),
    absorbed: usize,
    /// When it last told how far the flow is.
    told: Instant,
}

/// Stages that rows go through, from one that makes them.
struct Chain<'f> {
    source: Source<'f>,
    /// Those after the source.
    stages: Vec<Running<'f>>,
}

/// A first stage.
struct Source<'f> {
    stage: &'f Stage,
    read: &'f Read,
    /// `None` once there are no more rows, or nobody needs them.
    rows: Option<FileRows>,
    /// How many rows it read.
    number: u64,
    went: u64,
    dropped: u64,
    ready: VecDeque<Row>,
}

/// A stage at work.
struct Running<'f> {
    stage: &'f Stage,
    work: Work<'f>,
    came: u64,
    went: u64,
    dropped: u64,
    /// Rows that the next stage has not taken yet.
    ready: VecDeque<Row>,
    /// Whether no more rows will come out of it.
    is_over: bool,
}

impl<'f> Chain<'f> {
    fn new(stages: &'f [Stage], values: &Values) -> std::result::Result<Self, Vec<Error>> {
        let mut errors = Vec::new();
        let mut found = |stage: &Stage, error: Error| {
            errors.push(error.at(&stage.common.id.0, String::new));
        };
        let unsupported = |what: &str| {
            Error::new(
                Code::InvalidArguments,
                format!("rado cannot run {what} yet"),
            )
        };
        let mut source = None;
        let mut running = Vec::new();
        for (i, stage) in stages.iter().enumerate() {
            if has_script(&stage.work) {
                found(stage, unsupported("scripts in flows"));
            }
            if i > 0 {
                match Work::new(&stage.work, values) {
                    Ok(work) => running.push(Running {
                        stage,
                        work,
                        came: 0,
                        went: 0,
                        dropped: 0,
                        ready: VecDeque::new(),
                        is_over: false,
                    }),
                    Err(e) => found(stage, e),
                }
                continue;
            }
            let Defined::Read(read) = &stage.work else {
                found(
                    stage,
                    unsupported(&format!("the stage {:?}", stage.work.name())),
                );
                continue;
            };
            let name = &read.file.0;
            let rows = match values.inputs.get(name).and_then(Value::as_str) {
                Some(path) => FileRows::open(Path::new(path), &read.fields),
                None => Err(format!(
                    "it needs a file; give one with --input {name}=FILE"
                )),
            };
            match rows {
                Ok(rows) => {
                    source = Some(Source {
                        stage,
                        read,
                        rows: Some(rows),
                        number: 0,
                        went: 0,
                        dropped: 0,
                        ready: VecDeque::new(),
                    });
                }
                Err(e) => found(stage, Error::new(Code::InvalidArguments, e)),
            }
        }
        match source {
            Some(source) if errors.is_empty() => Ok(Self {
                source,
                stages: running,
            }),
            _ => Err(errors),
        }
    }

    fn counts(&self) -> Vec<StageCount> {
        let source = StageCount {
            stage: self.source.stage.common.id.0.clone(),
            came: None,
            went: self.source.went,
            dropped: self.source.dropped,
        };
        let stages = self.stages.iter().map(|running| StageCount {
            stage: running.stage.common.id.0.clone(),
            came: Some(running.came),
            went: running.went,
            dropped: running.dropped,
        });
        std::iter::once(source).chain(stages).collect()
    }

    /// The next row that comes to the end.
    async fn next(&mut self, values: &Values, tell: &mut Tell<'_>) -> Result<Option<Row>> {
        // Looks from the end for a stage that has a row ready, and takes it one stage further.
        let mut at = self.stages.len();
        loop {
            let (ready, is_over) = match at {
                0 => (&mut self.source.ready, self.source.rows.is_none()),
                _ => {
                    let stage = &mut self.stages[at - 1];
                    (&mut stage.ready, stage.is_over)
                }
            };
            if let Some(row) = ready.pop_front() {
                if at == self.stages.len() {
                    return Ok(Some(row));
                }
                at += 1;
                self.stages[at - 1].take(row, values, tell)?;
                if self.stages[at - 1].work.is_full() {
                    self.end_before(at);
                }
            } else if is_over {
                if at == self.stages.len() {
                    return Ok(None);
                }
                at += 1;
                self.stages[at - 1].finish();
            } else if at > 0 {
                at -= 1;
            } else {
                self.source.pull(tell).await?;
                if tell.told.elapsed() > PAUSE {
                    tell.told = Instant::now();
                    if (tell.on_event)(FlowEvent::Progress(&self.counts())).is_break() {
                        return Ok(None);
                    }
                }
            }
        }
    }

    /// Ends all before a stage that needs no more rows.
    fn end_before(&mut self, at: usize) {
        self.source.rows = None;
        self.source.ready.clear();
        for stage in &mut self.stages[..at - 1] {
            stage.ready.clear();
            stage.is_over = true;
        }
    }
}

impl Source<'_> {
    /// Gets a row ready, or finds that there are no more.
    async fn pull(&mut self, tell: &mut Tell<'_>) -> Result<()> {
        let Some(rows) = &mut self.rows else {
            return Ok(());
        };
        let id = &self.stage.common.id.0;
        let Given { line, mut row } = match rows.next().await {
            None => {
                self.rows = None;
                return Ok(());
            }
            Some(Ok(given)) => given,
            Some(Err(e)) => return Err(Error::invalid_value(e).at(id, String::new)),
        };
        let number = self.number;
        self.number += 1;
        let (mut out, mut errors) = (Vec::with_capacity(1), Vec::new());
        let mut took = Took {
            out: &mut out,
            errors: &mut errors,
            on_error: self.stage.common.on_error,
        };
        let result = convert_all(self.read, &mut row, &mut took);
        let place = |mut e: Error| {
            if let Some(line) = line {
                e = e.fact("line", line);
            }
            e.at(id, || format!("row {number}"))
        };
        let goes_on = result.map_err(place)?;
        tell.absorb(errors.into_iter().map(place));
        match goes_on {
            true => {
                self.went += 1;
                self.ready.push_back(row);
            }
            false => self.dropped += 1,
        }
        Ok(())
    }
}

/// Converts the fields of a row to what `read` declares. Returns whether the row goes on.
fn convert_all(read: &Read, row: &mut Row, took: &mut Took<'_>) -> Result<bool> {
    for (name, value) in row.iter_mut() {
        let field = &read.fields[name];
        // In CSV they are written as JSON.
        if let (Type::List | Type::Object, Value::String(text)) = (field.r#type, &*value)
            && let Ok(json) = serde_json::from_str(text)
        {
            *value = json;
        }
        match convert(value, field, name).map_err(mismatch) {
            Ok(converted) => *value = converted,
            Err(e) => match took.pass(e)? {
                true => *value = Value::Null,
                false => return Ok(false),
            },
        }
    }
    Ok(true)
}

impl Running<'_> {
    fn take(&mut self, row: Row, values: &Values, tell: &mut Tell<'_>) -> Result<()> {
        let (id, number) = (&self.stage.common.id.0, self.came);
        self.came += 1;
        let (mut out, mut errors) = (Vec::with_capacity(1), Vec::new());
        let on_error = self.stage.common.on_error;
        let mut took = Took {
            out: &mut out,
            errors: &mut errors,
            on_error,
        };
        let place = |e: Error| e.at(id, || format!("row {number}"));
        self.work.take(row, values, &mut took).map_err(place)?;
        if on_error == OnRowError::Skip && !errors.is_empty() {
            self.dropped += 1;
        }
        tell.absorb(errors.into_iter().map(place));
        self.went += out.len() as u64;
        self.ready.extend(out);
        Ok(())
    }

    /// No more rows come in.
    fn finish(&mut self) {
        let mut out = Vec::new();
        self.work.finish(&mut out);
        self.went += out.len() as u64;
        self.ready.extend(out);
        self.is_over = true;
    }
}

impl Tell<'_> {
    fn absorb(&mut self, errors: impl Iterator<Item = Error>) {
        for error in errors {
            self.absorbed += 1;
            let error = self.secrets.mask_error(error);
            // It ends at the next row if nobody wants to hear more.
            let _ = (self.on_event)(FlowEvent::Absorbed(&error));
        }
    }
}
