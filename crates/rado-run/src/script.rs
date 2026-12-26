//! JavaScript of the bot, in the page (STP-6).

use std::time::Duration;

use rado_bot::{Selector, Step};
use rado_cdp::Frame;
use serde_json::{Value, json};

use crate::error::{Code, Error};
use crate::run::{Result, Run};
use crate::select::Scope;

/// What the code is called in stack traces, to find its lines there.
pub(crate) const NAME: &str = "rado-step.js";

/// What to do with the result of a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    Value,
    /// Only whether it is something true: an element, for one, has no value to send.
    Truth,
    Nothing,
}

impl Run<'_> {
    /// Runs the code of a `js` step.
    pub(crate) async fn js(
        &mut self,
        code: &str,
        at: Option<&Selector>,
        keep: bool,
        timeout: Duration,
        step: &Step,
    ) -> Result<Value> {
        let scope = match at {
            Some(at) => self.find(at, 1, timeout).await?.elements[0].scope(),
            None => Scope {
                frame: self.scope.frame.clone(),
                element: None,
            },
        };
        let want = if keep { Want::Value } else { Want::Nothing };
        let documents = self.documents(&scope.frame);
        let run = tokio::time::timeout(timeout, self.script(code, want, &scope));
        let value = run.await.unwrap_or_else(|_| {
            let message = format!("the script did not end within {} ms", timeout.as_millis());
            Err(Error::new(Code::Timeout, message))
        })?;
        self.follow(documents, step).await?;
        Ok(value)
    }

    /// Runs code with `input`, `row`, `vars` and the scope's element as `el`.
    pub(crate) async fn script(&mut self, code: &str, want: Want, scope: &Scope) -> Result<Value> {
        let inner = if self.is_expression(code, scope).await? {
            expression(code)
        } else {
            body(code)
        };
        let end = match want {
            Want::Value => "return await code()",
            Want::Truth => "return !!(await code())",
            Want::Nothing => "await code()",
        };
        // The bot's code starts on the second line, in a function of its own, so that it can
        // declare the same names.
        let function = format!(
            "async function(input, row, vars) {{ const el = this === document ? null : this; const code = {inner}; {end};\n//# sourceURL={NAME}\n}}"
        );
        let args = [
            json!(self.plan.inputs()),
            json!(*self.row),
            json!(self.vars),
        ];
        scope.call(&function, &args).await.map_err(with_line)
    }

    /// Whether code is an expression, rather than the body of a function.
    async fn is_expression(&mut self, code: &str, scope: &Scope) -> Result<bool> {
        if let Some(known) = self.scripts.get(code) {
            return Ok(*known);
        }
        let is_expression = is_expression(&scope.frame, code).await?;
        self.scripts.insert(code.to_owned(), is_expression);
        Ok(is_expression)
    }
}

/// Whether code is an expression, rather than the body of a function. Finds out without running it,
/// since that may change something.
pub(crate) async fn is_expression(frame: &Frame, code: &str) -> Result<bool> {
    let check = async |inner: String| {
        let script = format!("({inner})");
        frame.check_syntax(&script).await
    };
    let is_expression = check(expression(code)).await?.is_none();
    if !is_expression && let Some((message, line)) = check(body(code)).await? {
        let message = format!("{} (line {line})", first_line(&message));
        return Err(Error::invalid_value(message).fact("line", line));
    }
    Ok(is_expression)
}

pub(crate) fn expression(code: &str) -> String {
    let code = code.trim_end().trim_end_matches(';');
    format!("async () => (\n{code}\n)")
}

pub(crate) fn body(code: &str) -> String {
    format!("async () => {{\n{code}\n}}")
}

fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or_default()
}

/// Replaces the stack trace in a script's error by the line in the bot's code.
pub(crate) fn with_line(error: Error) -> Error {
    if error.code != Code::ScriptError {
        return error;
    }
    let message = error.message.trim_start_matches("Evaluation failed: ");
    let (text, trace) = message.split_once("\n    at ").unwrap_or((message, ""));
    let place = trace
        .split_once(&format!("{NAME}:"))
        .map(|(_, place)| place);
    let line = place.and_then(|place| place.split(':').next()?.parse::<u32>().ok());
    match line {
        Some(line) if line > 1 => {
            let line = line - 1;
            Error::new(Code::ScriptError, format!("{text} (line {line})")).fact("line", line)
        }
        _ => Error::new(Code::ScriptError, text),
    }
}
