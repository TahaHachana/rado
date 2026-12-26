//! The tools: what agents are told of them, and what they do (AGT-3).

use std::fmt::Write;
use std::path::PathBuf;
use std::sync::LazyLock;

use rado_bot::{Bot, Problem, step_docs, step_list};
use rado_run::history::Filter;
use rado_run::{COMMANDS, Error};
use rmcp::ErrorData;
use rmcp::model::{CallToolResult, ContentBlock, Tool, ToolAnnotations};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use crate::Server;
use crate::marks;
use crate::runs::{Job, Part};

/// The step that a session without a bot is paused before.
const HERE: &str = "here";

/// What `steps` adds to the list of step types: enough to write a first bot.
const FORMAT: &str = r#"A bot: { "rado": 1, "name": "books", "inputs": { "pages": { "type": "integer", "default": 2 } }, "output": { "title": { "type": "string", "required": true }, "price": { "type": "number" } }, "steps": [ { "id": "open", "do": "goto", "url": "https://books.toscrape.com" }, { "id": "books", "do": "each", "at": "article", "steps": [ { "id": "card", "do": "extract", "fields": { "title": { "at": "h3 a", "get": "attr:title" }, "price": { "at": ".price_color", "clean": [{ "replace": ["[^0-9.]", ""] }] } } }, { "id": "save", "do": "emit" } ] } ] }
Every step has an `id` of its own and its type in `do`. Rows are only output by `emit`. Fields must be declared in `output`; types are string, integer, number, boolean, date, datetime, url, file, list and object.
Selectors are CSS, relative to the current element of `each`, `within` or `visit`. A list of selectors means the first that matches. Also: `:page h1` starts from the whole page, `li:text('new')` contains a text, `td:text_is('Price')` is that text, and `td:text_is('Price'):next` the element after it; `:prev`, `:self`, `:closest(div)`, `:visible`, `:first`, `:last`, `:parent`, `iframe >> a` goes into a frame or shadow root, `xpath=//a`.
Texts can have ${input.name}, ${row.field}, ${var.name} and ${loop.index} in them, and in `each_option` ${loop.option} and ${loop.value}."#;

/// What agents are told of `debug`.
static DEBUG: LazyLock<String> = LazyLock::new(|| {
    let mut help = "Gives a session a command, and returns its answer, or where it pauses next with what the steps did. Without a command, waits for a bot that still runs. The commands:".to_owned();
    for command in COMMANDS {
        let params = command.params.join(", ");
        let params = if params.is_empty() {
            params
        } else {
            format!(" ({params})")
        };
        let _ = write!(help, "\n{}{params}: {}", command.name, command.help);
    }
    help
});

/// The tools, as agents see them.
pub fn list() -> Vec<Tool> {
    let tool = |name: &'static str, help: &str, keys: Value, needed: &[&str]| {
        let schema = json!({
            "type": "object", "properties": keys, "required": needed, "additionalProperties": false,
        });
        let schema = schema.as_object().cloned().unwrap_or_default();
        Tool::new(name, help.to_owned(), schema)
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
                "inputs": { "type": "object", "description": "Values for the bot's inputs. Secrets are not taken. Files are paths in the server's folder" },
                "session_file": { "type": "string", "description": "A .json file for the bot's `session` steps, which keep a login for later runs. What is in it is not shown" },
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
            "open",
            "Starts a session, a run that pauses for you, and returns where it is paused. Give a bot's `file` to debug it; it is paused before the first step. Or give a `url` to explore a page without a bot.",
            json!({
                "file": { "type": "string", "description": "The bot's .json file" },
                "url": { "type": "string", "description": "The page to explore" },
                "inputs": { "type": "object", "description": "Values for the bot's inputs. Secrets are not taken. Files are paths in the server's folder" },
                "session_file": { "type": "string", "description": "A .json file for the bot's `session` steps, which keep a login for later runs. What is in it is not shown" },
            }),
            &[],
        )
        .with_annotations(ToolAnnotations::new().read_only(false).open_world(true)),
        tool(
            "debug",
            &DEBUG,
            json!({
                "session": { "type": "string", "description": "The session's id; not needed if only one is open" },
                "command": { "type": "string", "enum": COMMANDS.iter().map(|c| c.name).collect::<Vec<_>>() },
                "id": { "type": "string", "description": "A step's id, for `to`, `edit`, `break` and `clear`" },
                "at": { "type": "string", "description": "For `break` and `clear`: only at this loop position, such as `books[4]`" },
                "errors": { "type": "boolean", "description": "For `break` and `clear`, instead of `id`: all errors, also those the bot would go on after" },
                "selector": { "type": ["string", "array"], "items": { "type": "string" }, "description": "For `find`" },
                "step": { "type": "object", "description": "For `run` and `edit`: a step as in a bot. For `edit`, leave it out to see the step" },
            }),
            &[],
        )
        .with_annotations(ToolAnnotations::new().read_only(false).open_world(true)),
        tool(
            "look",
            "Shows the page of a paused session as a tree: `kind \"text\" (address) `selector``. Each selector matches only that element. `20 × li` is a group of elements that repeat: use its selector for `each`; the lines below it show the first, with selectors for the steps in the `each`. In a loop, it shows the current element.",
            json!({
                "session": { "type": "string", "description": "The session's id; not needed if only one is open" },
                "selector": { "type": "string", "description": "Show only the first element that this matches, with more of its text. `:page body` is the whole page" },
                "from": { "type": "integer", "minimum": 1, "description": "The first line to show, as `next` said" },
            }),
            &[],
        )
        .with_annotations(ToolAnnotations::new().read_only(true).open_world(true)),
        tool(
            "close",
            "Ends a session, or a bot that still runs, and its browser. Its rows and trace stay for `results`.",
            json!({ "id": { "type": "string", "description": "The id of the run or session" } }),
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
    session_file: Option<String>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    file: Option<String>,
    url: Option<String>,
    #[serde(default)]
    inputs: Map<String, Value>,
    session_file: Option<String>,
}

/// What is left are the parameters of the command.
#[derive(Deserialize)]
struct Debug {
    session: Option<String>,
    command: Option<String>,
    #[serde(flatten)]
    params: Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Look {
    session: Option<String>,
    selector: Option<Value>,
    #[serde(default)]
    from: usize,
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
        if name == "steps"
            && let Ok(docs) = read(arguments.clone()).and_then(steps)
        {
            // All of it is rado's own.
            return Ok(CallToolResult::success(vec![ContentBlock::text(docs)]));
        }
        let done = match name {
            "steps" => read(arguments).and_then(steps).map(Value::from),
            "check" => read(arguments).and_then(|arguments| self.check(arguments)),
            "run" => match read(arguments) {
                Ok(arguments) => self.run(arguments, cancelled).await,
                Err(failure) => Err(failure),
            },
            "results" => match read(arguments) {
                Ok(arguments) => self.results(arguments, cancelled).await,
                Err(failure) => Err(failure),
            },
            "open" => match read(arguments) {
                Ok(arguments) => self.open(arguments, cancelled).await,
                Err(failure) => Err(failure),
            },
            "debug" => match read(arguments) {
                Ok(arguments) => self.debug(arguments, cancelled).await,
                Err(failure) => Err(failure),
            },
            "look" => match read(arguments) {
                Ok(arguments) => self.look(arguments).await,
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
        let text = |answer: Value| {
            let texts = marks::texts(answer).into_iter();
            texts.map(ContentBlock::text).collect::<Vec<_>>()
        };
        Ok(match done {
            Ok(answer) => CallToolResult::success(text(answer)),
            Err(Failure(errors)) => {
                CallToolResult::error(text(json!({ "ok": false, "errors": errors })))
            }
        })
    }

    fn session_file(&self, file: Option<&str>) -> Result<Option<PathBuf>, Failure> {
        let session = file.map(|file| self.folder.session(file)).transpose();
        Ok(session?)
    }

    async fn run(&self, run: Run, cancelled: &CancellationToken) -> Result<Value, Failure> {
        let id = self.runs.start(Job {
            source: self.folder.read(&run.file)?,
            file: Some(self.folder.existing(&run.file)?),
            inputs: run.inputs,
            session: self.session_file(run.session_file.as_deref())?,
            max_rows: run.max_rows,
            debug: false,
        });
        let id = id.await?;
        tokio::select! {
            _ = self.runs.wait(&id, self.patience) => {}
            () = cancelled.cancelled() => {
                self.runs.stop(&id).await;
            }
        }
        self.runs.summary(&id)
    }

    async fn results(
        &self,
        results: Results,
        cancelled: &CancellationToken,
    ) -> Result<Value, Failure> {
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
        self.runs.results(&id, &part)
    }

    async fn close(&self, id: &str) -> Result<Value, Failure> {
        let id = self.runs.id(Some(id))?;
        self.runs.close(&id).await
    }

    async fn open(&self, open: Open, cancelled: &CancellationToken) -> Result<Value, Failure> {
        let (source, file) = match (&open.file, &open.url) {
            (Some(file), None) => (self.folder.read(file)?, Some(self.folder.existing(file)?)),
            (None, Some(url)) => {
                let steps = json!([
                    { "id": "open", "do": "goto", "url": url },
                    { "id": HERE, "do": "wait", "ms": 1 },
                ]);
                let bot = json!({ "rado": 1, "name": "explore", "steps": steps });
                (bot.to_string(), None)
            }
            _ => return Err("give a `file` or a `url`".to_owned().into()),
        };
        let explores = file.is_none();
        let id = self.runs.start(Job {
            source,
            file,
            inputs: open.inputs,
            session: self.session_file(open.session_file.as_deref())?,
            max_rows: None,
            debug: true,
        });
        let id = id.await?;
        let (id, session) = self.runs.session(Some(&id))?;
        let opened = async {
            let said = self.runs.settle(&id, &session, self.patience).await?;
            if !explores || said.get("paused").is_none() {
                return Ok(said);
            }
            let to = json!({ "id": HERE });
            let to = to.as_object().cloned().unwrap_or_default();
            session.command("to", &to).await?;
            self.runs.settle(&id, &session, self.patience).await
        };
        let said: Result<Value, Failure> = tokio::select! {
            said = opened => said,
            () = cancelled.cancelled() => self.runs.close(&id).await,
        };
        said
    }

    async fn debug(&self, debug: Debug, cancelled: &CancellationToken) -> Result<Value, Failure> {
        let (id, session) = self.runs.session(debug.session.as_deref())?;
        let answer = match &debug.command {
            Some(command) => {
                let answer = session.command(command, &debug.params);
                tokio::time::timeout(self.patience, answer)
                    .await
                    .map_err(|_| {
                        Failure::from("the page takes too long; it goes on with it".to_owned())
                    })??
            }
            None => match debug.params.keys().next() {
                Some(key) => return Err(format!("{key:?} needs a `command`").into()),
                None => None,
            },
        };
        let said = match answer {
            Some(answer) => json!({ "session": id, "answer": answer }),
            None => tokio::select! {
                said = self.runs.settle(&id, &session, self.patience) => said?,
                () = cancelled.cancelled() => json!({ "session": id }),
            },
        };
        Ok(said)
    }

    async fn look(&self, look: Look) -> Result<Value, Failure> {
        let (id, session) = self.runs.session(look.session.as_deref())?;
        session.touch();
        let looked = session.control.look(look.selector, look.from).await;
        let mut said = looked.map_err(|error| Failure::from(vec![error]))?;
        said["session"] = id.into();
        if let Some(next) = said["next"].as_u64() {
            said["next"] = format!("\"from\": {next}").into();
        }
        Ok(said)
    }

    fn check(&self, Check { file, bot, replace }: Check) -> Result<Value, Failure> {
        let source = match (&bot, &file) {
            (Some(bot), _) => bot.to_string(),
            (None, Some(file)) => self.folder.read(file)?,
            (None, None) => return Err("give a `file` or a `bot`".to_owned().into()),
        };
        let mut problems = match Bot::parse(&source) {
            Ok(checked) => {
                let mut said = json!({ "ok": true });
                let mut warnings = checked.warnings(&source);
                if bot.is_some() {
                    warnings.iter_mut().for_each(|w| w.position = None);
                }
                if !warnings.is_empty() {
                    said["warnings"] = warnings.iter().map(Problem::to_warning).collect();
                }
                if let (Some(_), Some(file)) = (bot, file) {
                    self.folder.write(&file, &checked.to_text(), replace)?;
                    said["written"] = file.into();
                }
                return Ok(said);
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
