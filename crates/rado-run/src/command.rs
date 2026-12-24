//! The commands for a paused run, by name (DBG-6). People, programs and agents use the same.

use serde_json::{Map, Value, json};

use crate::debug::{Breakpoint, Control, Resume};
use crate::error::Error;

/// A command for a run under a debugger.
#[derive(Debug)]
#[non_exhaustive]
pub struct Command {
    /// Its name, also as a method of `rado debug --json`.
    pub name: &'static str,
    /// What people write after it.
    pub usage: &'static str,
    /// What it does.
    pub help: &'static str,
    /// The names of its parameters, as a method.
    pub params: &'static [&'static str],
    /// Whether it works while the bot runs too.
    pub any_time: bool,
}

const fn command(
    name: &'static str,
    usage: &'static str,
    help: &'static str,
    params: &'static [&'static str],
    any_time: bool,
) -> Command {
    Command {
        name,
        usage,
        help,
        params,
        any_time,
    }
}

/// All commands.
pub const COMMANDS: &[Command] = &[
    command(
        "continue",
        "",
        "run to the next breakpoint, error or the end",
        &[],
        false,
    ),
    command(
        "step",
        "",
        "run to the next step, going into loops and conditions",
        &[],
        false,
    ),
    command(
        "over",
        "",
        "run this step with everything in it",
        &[],
        false,
    ),
    command(
        "out",
        "",
        "run to the end of the steps this one is in",
        &[],
        false,
    ),
    command(
        "to",
        "<step>",
        "run until that step is next",
        &["id"],
        false,
    ),
    command("retry", "", "run the failed step again", &[], false),
    command("skip", "", "go on after the failed step", &[], false),
    command(
        "pause",
        "",
        "pause before the next step, as Ctrl-C does",
        &[],
        true,
    ),
    command("stop", "", "end the run", &[], true),
    command(
        "where",
        "",
        "show the step, page and current element",
        &[],
        false,
    ),
    command("row", "", "show the row so far", &[], false),
    command("vars", "", "show the variables and inputs", &[], false),
    command(
        "find",
        "<selector>",
        "show what a selector matches here, with its HTML",
        &["selector"],
        false,
    ),
    command(
        "run",
        "<json>",
        "run a step that is not in the bot",
        &["step"],
        false,
    ),
    command(
        "edit",
        "<step> [json]",
        "show a step, or replace it",
        &["id", "step"],
        false,
    ),
    command("save", "", "write the edited bot to its file", &[], false),
    command(
        "break",
        "[<step> [position] | errors]",
        "pause before a step, such as `break title books[4]`, or at all errors; or list these",
        &["id", "at", "errors"],
        true,
    ),
    command(
        "clear",
        "<step> [position] | errors",
        "remove a breakpoint",
        &["id", "at", "errors"],
        true,
    ),
];

/// Why a command did not work.
#[derive(Debug)]
pub enum CommandError {
    /// It was not written as it should be.
    Params(String),
    Failed(Error),
}

impl From<Error> for CommandError {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

impl Control {
    /// Does what the command `name` says. Returns its answer, which is an empty object for those
    /// that let the run go on; they do not wait for it to pause.
    pub async fn command(
        &self,
        name: &str,
        params: &Map<String, Value>,
    ) -> Result<Value, CommandError> {
        let Some(command) = COMMANDS.iter().find(|command| command.name == name) else {
            let names: Vec<_> = COMMANDS.iter().map(|command| command.name).collect();
            let message = format!("no command {name:?}; there are {}", names.join(", "));
            return Err(CommandError::Params(message));
        };
        let mut keys = params.keys();
        if let Some(key) = keys.find(|key| !command.params.contains(&key.as_str())) {
            let message = format!("{name} has no parameter {key:?}");
            return Err(CommandError::Params(message));
        }
        let needed = |key| needed(name, params, key);
        let text = |key| text(name, params, key);
        match name {
            "continue" => self.resume(Resume::Continue)?,
            "step" => self.resume(Resume::Step)?,
            "over" => self.resume(Resume::Over)?,
            "out" => self.resume(Resume::Out)?,
            "to" => self.resume(Resume::To(text("id")?))?,
            "retry" => self.resume(Resume::Retry)?,
            "skip" => self.resume(Resume::Skip)?,
            "pause" => self.pause(),
            "stop" => self.stop(),
            "where" => return Ok(self.location().await?),
            "row" => return Ok(self.row().await?),
            "vars" => return Ok(self.vars().await?),
            "find" => return Ok(self.find(needed("selector")?).await?),
            "run" => return Ok(self.run(needed("step")?).await?),
            "edit" => {
                let id = text("id")?;
                match params.get("step") {
                    None => return Ok(self.step(&id)?),
                    Some(step) => self.edit(&id, step)?,
                }
            }
            "save" => return Ok(json!({ "saved": self.save()? })),
            "break" | "clear" => return self.set_breakpoints(name, params),
            _ => return Err(CommandError::Params(format!("no command {name:?}"))),
        }
        Ok(json!({}))
    }

    /// Does `break` or `clear`, which need not wait for the run.
    pub fn set_breakpoints(
        &self,
        name: &str,
        params: &Map<String, Value>,
    ) -> Result<Value, CommandError> {
        let adds = name == "break";
        if let Some(errors) = params.get("errors") {
            if *errors != true {
                return Err(CommandError::Params("\"errors\" can only be true".into()));
            }
            self.break_at_errors(adds);
        } else if !adds || !params.is_empty() {
            let breakpoint = Breakpoint {
                step: text(name, params, "id")?,
                at: params
                    .get("at")
                    .map(|_| text(name, params, "at"))
                    .transpose()?,
            };
            if adds {
                self.add_breakpoint(breakpoint)?;
            } else if !self.remove_breakpoint(&breakpoint) {
                return Err(CommandError::Params("there is no such breakpoint".into()));
            }
        }
        let breakpoints = self.breakpoints();
        let list = breakpoints
            .iter()
            .map(|b| json!({ "id": b.step, "at": b.at }));
        Ok(json!({
            "breakpoints": list.collect::<Vec<_>>(),
            "errors": self.breaks_at_errors(),
        }))
    }
}

/// A parameter that the command `name` needs.
fn needed(name: &str, params: &Map<String, Value>, key: &str) -> Result<Value, CommandError> {
    let missing = || CommandError::Params(format!("{name} needs {key:?}"));
    params.get(key).cloned().ok_or_else(missing)
}

fn text(name: &str, params: &Map<String, Value>, key: &str) -> Result<String, CommandError> {
    match needed(name, params, key)? {
        Value::String(text) => Ok(text),
        _ => Err(CommandError::Params(format!("{key:?} must be a string"))),
    }
}
