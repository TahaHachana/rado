//! Conditions, for `wait` and `if` (STP-5).

use std::pin::Pin;
use std::time::Duration;

use rado_bot::{Condition, Selector};
use serde_json::{Value, json};

use crate::error::{Code, Error};
use crate::run::{Result, Run, Wait};
use crate::select;

impl Run<'_> {
    /// Waits until `condition` holds.
    pub(crate) async fn wait_for(
        &mut self,
        condition: &Condition,
        timeout: Duration,
    ) -> Result<()> {
        let mut wait = Wait::new(timeout);
        loop {
            let error = match self.holds(condition).await {
                Ok(true) => return Ok(()),
                Ok(false) => None,
                Err(e) => Some(self.passing(e)?),
            };
            if !wait.again().await {
                let error = error.unwrap_or_else(|| {
                    let condition = rado_bot::Format::write(condition);
                    let ms = timeout.as_millis();
                    let message = format!("{condition} did not hold within {ms} ms");
                    Error::new(Code::Timeout, message).fact("condition", condition)
                });
                return Err(error.fact("url", self.scope.frame.url()));
            }
        }
    }

    /// Whether `condition` holds now. Boxed, since conditions hold conditions.
    pub(crate) fn holds<'f>(
        &'f mut self,
        condition: &'f Condition,
    ) -> Pin<Box<dyn Future<Output = Result<bool>> + Send + 'f>> {
        Box::pin(async move {
            Ok(match condition {
                Condition::Exists(selector) => self.exists(selector).await?,
                Condition::Missing(selector) => !self.exists(selector).await?,
                Condition::Equals((a, b)) => equal(&self.data(a)?, &self.data(b)?),
                Condition::Matches((text, pattern)) => pattern.0.is_match(&self.text(text)?),
                Condition::Js(code) => self.is_true(&code.0).await?,
                Condition::All(conditions) => {
                    for condition in conditions {
                        if !self.holds(condition).await? {
                            return Ok(false);
                        }
                    }
                    true
                }
                Condition::Any(conditions) => {
                    for condition in conditions {
                        if self.holds(condition).await? {
                            return Ok(true);
                        }
                    }
                    false
                }
                Condition::Not(condition) => !self.holds(condition).await?,
            })
        })
    }

    async fn exists(&mut self, selector: &Selector) -> Result<bool> {
        let queries = self.queries(selector)?;
        Ok(select::find(&self.scope, &queries, 0).await?.total > 0)
    }

    async fn is_true(&mut self, code: &str) -> Result<bool> {
        let expression = format!("async () => (\n{code}\n)");
        let result = self.call_true(&expression).await;
        // An expression may hold a function with a `return` of its own, so it is tried first.
        match result {
            Err(e) if code.contains("return") && e.message.contains("SyntaxError") => {
                self.call_true(&format!("async () => {{\n{code}\n}}")).await
            }
            result => result,
        }
    }

    async fn call_true(&mut self, function: &str) -> Result<bool> {
        let function =
            format!("async function(input, row, vars) {{ return !!(await ({function})()); }}");
        let args = [json!(self.plan.inputs()), json!(self.row), json!(self.vars)];
        Ok(match &self.scope.element {
            Some(element) => element.evaluate(&function, &args).await?,
            None => self.scope.frame.call(&function, &args).await?,
        })
    }
}

/// Whether two values are equal. Values from a page are texts, so a text equals a number or
/// boolean that is written like it.
fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::String(text), other @ (Value::Number(_) | Value::Bool(_)))
        | (other @ (Value::Number(_) | Value::Bool(_)), Value::String(text)) => {
            let written = other.to_string();
            text.trim() == written
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stp_5_texts_equal_what_they_are_written_like() {
        for (a, b, same) in [
            (json!("5"), json!(5), true),
            (json!(5.0), json!(5), true),
            (json!(true), json!(" true "), true),
            (json!("a"), json!("A"), false),
            (json!(null), json!(""), false),
            (json!(null), json!(null), true),
            (json!(["5"]), json!(["5"]), true),
        ] {
            assert_eq!(equal(&a, &b), same, "{a} {b}");
        }
    }
}
