//! The tools: what agents are told of them, and what they do (AGT-3).

use rado_bot::{Bot, Problem, step_docs, step_list};
use rado_run::Error;
use rado_run::history::Filter;
use rmcp::ErrorData;
use rmcp::model::{CallToolResult, ContentBlock, Tool, ToolAnnotations};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use crate::Server;
use crate::runs::{Job, Part};

/// What `steps` adds to the list of step types: enough to write a first bot.
const FORMAT: &str = r#"A bot: { "rado": 1, "name": "books", "inputs": { "pages": { "type": "integer", "default": 2 } }, "output": { "title": { "type": "string", "required": true }, "price": { "type": "number" } }, "steps": [ { "id": "open", "do": "goto", "url": "https://books.toscrape.com" }, { "id": "books", "do": "each", "at": "article", "steps": [ { "id": "card", "do": "extract", "fields": { "title": { "at": "h3 a", "get": "attr:title" }, "price": { "at": ".price_color", "clean": [{ "replace": ["[^0-9.]", ""] }] } } }, { "id": "save", "do": "emit" } ] } ] }
Every step has an `id` of its own and its type in `do`. Rows are only output by `emit`. Fields must be declared in `output`; types are string, integer, number, boolean, date, datetime, url, list and object.
Selectors are CSS, relative to the current element of `each`, `within` or `visit`. A list of selectors means the first that matches. Also: `:page h1` starts from the whole page, `li:text('new')` contains a text, `:visible`, `:first`, `:last`, `:parent`, `iframe >> a` goes into a frame or shadow root, `xpath=//a`.
Texts can have ${input.name}, ${row.field}, ${var.name} and ${loop.index} in them."#;

/// The tools, as agents see them.
pub fn list() -> Vec<Tool> {
    let tool = |name: &'static str, help: &'static str, keys: Value, needed: &[&str]| {
        let schema = json!({
            "type": "object", "properties": keys, "required": needed, "additionalProperties": false,
        });
        let schema = schema.as_object().cloned().unwrap_or_default();
        Tool::new(name, help, schema)
    };
    vec![
        tool(
            "steps",
            "Documents the bot format. Without `name`: the format in short and all step types. With it: one step type in full.",
            json!({ "name": { "type": "string", "description": "A step type, such as `each`" } }),
            &[],
        )
        .with_annotations(ToolAnnotations::new().read_only(true).open_world(false)),
        tool(
            "check",
            "Reports everything wrong with a bot, without running it. Give a `file`, or the bot itself as `bot`. With both, a valid bot is written to the file.",
            json!({
                "file": { "type": "string", "description": "A .json file, relative to the server's folder" },
                "bot": { "type": "object", "description": "The bot" },
                "replace": { "type": "boolean", "description": "Whether `bot` may replace a file that exists" },
            }),
            &[],
        )
        .with_annotations(
            ToolAnnotations::new()
                .read_only(false)
                .destructive(true)
                .idempotent(true)
                .open_world(false),
        ),
        tool(
            "run",
            "Runs a bot in Chrome, and returns how it went, its first rows, and the id of the run. If it takes long, the answer comes before the end, and says so.",
            json!({
                "file": { "type": "string", "description": "The bot's .json file" },
                "inputs": { "type": "object", "description": "Values for the bot's inputs. Secrets are not taken" },
                "max_rows": { "type": "integer", "minimum": 1, "description": "End after this many rows, such as 5 to try a bot" },
            }),
            &["file"],
        )
        .with_annotations(ToolAnnotations::new().read_only(false).open_world(true)),
        tool(
            "results",
            "Shows the rows of a run, or its trace: what each step did, how long it took, and why it failed. `step`, `at`, `failed`, `row` and `event` mean the trace.",
            json!({
                "run": { "type": "string", "description": "The run's id or the start of it; the latest when left out" },
                "from": { "type": "integer", "minimum": 1, "description": "The first row, or line of the trace, to show" },
                "wait": { "type": "boolean", "description": "Whether to wait for a bot that still runs" },
                "trace": { "type": "boolean", "description": "Show the trace as a tree. Long loops are shortened" },
                "step": { "type": "string", "description": "Show the steps with this id" },
                "at": { "type": "string", "description": "Show the steps at a loop position, such as `books[4]`" },
                "failed": { "type": "boolean", "description": "Show the steps that failed" },
                "row": { "type": "integer", "minimum": 1, "description": "Show the steps that filled this row, and where each value came from" },
                "event": { "type": "integer", "minimum": 1, "description": "Show all about the step with this number, the one after # in the tree" },
            }),
            &[],
        )
        .with_annotations(ToolAnnotations::new().read_only(true).open_world(false)),
        tool(
            "close",
            "Ends a bot that still runs, and its browser. Its rows and trace stay.",
            json!({ "id": { "type": "string", "description": "The run's id" } }),
            &["id"],
        )
        .with_annotations(ToolAnnotations::new().read_only(false).open_world(false)),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Steps {
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    file: Option<String>,
    bot: Option<Value>,
    #[serde(default)]
    replace: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    file: String,
    #[serde(default)]
    inputs: Map<String, Value>,
    max_rows: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Results {
    run: Option<String>,
    #[serde(default)]
    from: usize,
    #[serde(default)]
    wait: bool,
    #[serde(default)]
    trace: bool,
    step: Option<String>,
    at: Option<String>,
    #[serde(default)]
    failed: bool,
    row: Option<u64>,
    event: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Close {
    id: String,
}

/// A call that did not work: the errors in the ERR-1 form.
#[derive(Debug)]
pub struct Failure(Vec<Value>);

impl From<Vec<Error>> for Failure {
    fn from(errors: Vec<Error>) -> Self {
        Self(errors.iter().map(Error::to_json).collect())
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self(vec![
            json!({ "code": "invalid_arguments", "message": message }),
        ])
    }
}

impl From<Vec<Problem>> for Failure {
    fn from(problems: Vec<Problem>) -> Self {
        Self(problems.iter().map(Problem::to_json).collect())
    }
}

impl Server {
    /// Calls a tool. What an agent can mend is a result, not a protocol error, since only those
    /// are sure to reach it.
    pub async fn call(
        &self,
        name: &str,
        arguments: Value,
        cancelled: &CancellationToken,
    ) -> Result<CallToolResult, ErrorData> {
        let done = match name {
            "steps" => read(arguments).and_then(steps),
            "check" => read(arguments).and_then(|arguments| self.check(arguments)),
            "run" => match read(arguments) {
                Ok(arguments) => self.run(arguments, cancelled).await,
                Err(failure) => Err(failure),
            },
            "results" => match read(arguments) {
                Ok(arguments) => self.results(arguments, cancelled).await,
                Err(failure) => Err(failure),
            },
            "close" => match read(arguments) {
                Ok(Close { id }) => self.close(&id).await,
                Err(failure) => Err(failure),
            },
            _ => {
                let message = format!("no tool {name:?}");
                return Err(ErrorData::invalid_params(message, None));
            }
        };
        let text = |text: String| vec![ContentBlock::text(text)];
        Ok(match done {
            Ok(answer) => CallToolResult::success(text(answer)),
            Err(Failure(errors)) => {
                let errors = json!({ "ok": false, "errors": errors });
                CallToolResult::error(text(errors.to_string()))
            }
        })
    }

    async fn run(&self, run: Run, cancelled: &CancellationToken) -> Result<String, Failure> {
        let id = self.runs.start(Job {
            source: self.folder.read(&run.file)?,
            file: self.folder.existing(&run.file)?,
            inputs: run.inputs,
            max_rows: run.max_rows,
        });
        let id = id.await?;
        tokio::select! {
            _ = self.runs.wait(&id, self.patience) => {}
            () = cancelled.cancelled() => {
                self.runs.stop(&id).await;
            }
        }
        Ok(self.runs.summary(&id)?.to_string())
    }

    async fn results(
        &self,
        results: Results,
        cancelled: &CancellationToken,
    ) -> Result<String, Failure> {
        let id = self.runs.id(results.run.as_deref())?;
        if results.wait {
            tokio::select! {
                _ = self.runs.wait(&id, self.patience) => {}
                () = cancelled.cancelled() => {}
            }
        }
        let filter = Filter {
            step: results.step,
            at: results.at,
            failed: results.failed,
            row: results.row,
        };
        let has_filter =
            filter.step.is_some() || filter.at.is_some() || filter.failed || filter.row.is_some();
        let part = Part {
            trace: results.trace || has_filter,
            filter,
            event: results.event,
            from: results.from,
        };
        Ok(self.runs.results(&id, &part)?.to_string())
    }

    async fn close(&self, id: &str) -> Result<String, Failure> {
        let id = self.runs.id(Some(id))?;
        match self.runs.stop(&id).await {
            true => Ok(self.runs.summary(&id)?.to_string()),
            false => Err(format!("the run {id} has ended already").into()),
        }
    }

    fn check(&self, Check { file, bot, replace }: Check) -> Result<String, Failure> {
        let source = match (&bot, &file) {
            (Some(bot), _) => bot.to_string(),
            (None, Some(file)) => self.folder.read(file)?,
            (None, None) => return Err("give a `file` or a `bot`".to_owned().into()),
        };
        let mut problems = match Bot::parse(&source) {
            Ok(checked) => {
                return match (bot, file) {
                    (Some(_), Some(file)) => {
                        self.folder.write(&file, &checked.to_text(), replace)?;
                        Ok(json!({ "ok": true, "written": file }).to_string())
                    }
                    _ => Ok(json!({ "ok": true }).to_string()),
                };
            }
            Err(problems) => problems,
        };
        if bot.is_some() {
            // The agent did not see the text that the lines are of.
            problems.iter_mut().for_each(|p| p.position = None);
        }
        Err(problems.into())
    }
}

fn steps(Steps { name }: Steps) -> Result<String, Failure> {
    let Some(name) = name else {
        let mut out = format!("{FORMAT}\n\nStep types:\n");
        for step in step_list().as_array().into_iter().flatten() {
            let text = |key: &str| step[key].as_str().unwrap_or_default();
            out.push_str(&format!("{}: {}\n", text("name"), text("help")));
        }
        return Ok(out);
    };
    let docs = step_docs(&name);
    let docs =
        docs.ok_or_else(|| format!("no step type {name:?}; `steps` without a name lists them"))?;
    Ok(docs.to_string())
}

fn read<T: DeserializeOwned>(arguments: Value) -> Result<T, Failure> {
    serde_json::from_value(arguments).map_err(|e| e.to_string().into())
}
