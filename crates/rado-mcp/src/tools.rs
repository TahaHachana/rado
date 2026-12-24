//! The tools: what agents are told of them, and what they do (AGT-3).

use rado_bot::{Bot, Problem, step_docs, step_list};
use rmcp::ErrorData;
use rmcp::model::{CallToolResult, ContentBlock, Tool, ToolAnnotations};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::Server;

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

/// A call that did not work: the errors in the ERR-1 form.
struct Failure(Vec<Value>);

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
    pub fn call(&self, name: &str, arguments: Value) -> Result<CallToolResult, ErrorData> {
        let done = match name {
            "steps" => read(arguments).and_then(steps),
            "check" => read(arguments).and_then(|arguments| self.check(arguments)),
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
