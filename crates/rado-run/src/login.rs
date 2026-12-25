//! The `session` step, which keeps a login from one run to the next (STP-14).

use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use rado_bot::{Action, Bot, SessionAction};
use rado_cdp::storage::StorageState;
use serde_json::Value;

use crate::edit::all_steps;
use crate::error::{Code, Error};
use crate::run::{Result, Run};

/// Whether a text is what the step `session` saved: logins, which nobody is to be shown.
pub fn is_session(text: &str) -> bool {
    parse(text).is_ok()
}

/// Whether a bot loads or saves a login, for which it needs a file.
pub fn needs_session(bot: &Bot) -> bool {
    all_steps(bot).iter().any(|step| match &step.action {
        Action::Session(session) => session.action != SessionAction::Clear,
        _ => false,
    })
}

/// Reads the file of a login, or nothing if there is none yet. Errors do not say what is in it.
pub fn read_session(path: &Path) -> std::result::Result<Option<StorageState>, String> {
    let shown = path.display();
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text)
            .map(Some)
            .map_err(|()| format!("{shown} is not a file that `session` saved")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {shown}: {e}")),
    }
}

fn parse(text: &str) -> std::result::Result<StorageState, ()> {
    let json: Value = serde_json::from_str(text).map_err(drop)?;
    // Both can be left out for the driver, but then it could be any other file.
    match json["cookies"].is_array() && json["origins"].is_array() {
        true => serde_json::from_value(json).map_err(drop),
        false => Err(()),
    }
}

impl Run<'_> {
    pub(crate) async fn session(&mut self, action: SessionAction, timeout: Duration) -> Result<()> {
        let failed = |message: String| Error::new(Code::SessionFailed, message);
        let context = self.page.context().clone();
        let options = self.options;
        let file = options.session.as_deref();
        let work = async {
            let (file, state) = match (action, file) {
                (SessionAction::Clear, _) if context.is_adopted() => {
                    let message = "this would sign the browser of --connect or --profile out of every site, so `clear` works without them only";
                    return Err(failed(message.into()));
                }
                (SessionAction::Clear, _) => {
                    context.clear_storage().await?;
                    return Ok(None);
                }
                (_, None) => return Ok(Some("no --session")),
                (_, Some(file)) => (file, read_session(file).map_err(failed)?),
            };
            let state = match action {
                SessionAction::Save => {
                    let state = context.whole_storage_state().await?;
                    let shown = file.display();
                    let saved = state.save(file);
                    saved.map_err(|e| failed(format!("cannot write {shown}: {e}")))?;
                    state
                }
                _ => {
                    let Some(state) = state else {
                        return Ok(Some("no file yet"));
                    };
                    context.set_storage_state(&state).await?;
                    state
                }
            };
            self.note("cookies", state.cookies.len());
            self.note("sites", state.origins.len());
            Ok(None)
        };
        let done = tokio::time::timeout(timeout, work).await;
        let nothing = done.map_err(|_| {
            let waited = timeout.as_millis();
            let message = format!("the browser did not answer within {waited} ms");
            Error::new(Code::Timeout, message)
        })??;
        if let Some(why) = nothing {
            self.note("nothing", why);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stp_14_other_files_are_no_logins() {
        assert!(is_session(r#"{ "cookies": [], "origins": [] }"#));
        let bot = r#"{ "rado": 1, "name": "x", "steps": [] }"#;
        for text in ["", "{}", "[]", bot, r#"{ "cookies": [], "origins": [7] }"#] {
            assert!(!is_session(text), "{text}");
        }
    }
}
