//! The `upload` step (STP-13).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rado_bot::{Files, Reference, Selector, Step};
use rado_cdp::{ElementHandle, ErrorKind, Locator, Page};
use tokio::time::Instant;

use crate::action::OnElement;
use crate::error::{Code, Error};
use crate::login::is_session;
use crate::run::{Result, Run};

/// How often to look whether a field is enabled.
const POLL: Duration = Duration::from_millis(50);

impl Run<'_> {
    pub(crate) async fn upload(&mut self, at: &Selector, files: &Files, step: &Step) -> Result<()> {
        let files = files.0.iter().map(|file| self.file(file));
        let (names, paths): (Vec<_>, _) = files.collect::<Result<Vec<_>>>()?.into_iter().unzip();
        self.note("files", names);
        self.on_element(at, OnElement::Upload(paths), step).await
    }

    /// A file that the bot may upload, as it is named and where it is (SAF-7).
    fn file(&self, reference: &Reference) -> Result<(String, PathBuf)> {
        let name = self.value_text(reference).map_err(Error::invalid_value)?;
        let path = match reference {
            // `Bot::parse` made sure that its type is `file`, and that the bot does not choose it.
            Reference::Input(_) => PathBuf::from(&name),
            _ => self.files_folder.saved(&name).ok_or_else(|| {
                let message =
                    format!("{reference} is {name:?}, which is no file that this run saved");
                Error::invalid_value(message)
            })?,
        };
        if !path.is_file() {
            let message = format!("{reference}: there is no file {}", path.display());
            return Err(Error::invalid_value(message));
        }
        match has_logins(&path) {
            Ok(false) => Ok((name, path)),
            Ok(true) => {
                let message = format!(
                    "{reference}: {} has logins, which are not uploaded",
                    path.display()
                );
                Err(Error::invalid_value(message))
            }
            Err(e) => {
                let message = format!("{reference}: cannot read {}: {e}", path.display());
                Err(Error::invalid_value(message))
            }
        }
    }
}

/// Whether `session` saved the file. Large files of other kinds are not read for this.
fn has_logins(path: &Path) -> std::io::Result<bool> {
    let mut first = Vec::new();
    File::open(path)?.take(1).read_to_end(&mut first)?;
    if first != b"{" {
        return Ok(false);
    }
    Ok(is_session(&String::from_utf8_lossy(&std::fs::read(path)?)))
}

/// Puts files in the field `element`, or in the one that opens when it is clicked.
pub(crate) async fn put(
    page: &Page,
    locator: &Locator,
    element: &ElementHandle,
    files: &[PathBuf],
    deadline: Instant,
) -> Result<()> {
    let is_enabled = "function() {
        return this.matches('input[type=file]') ? !this.matches(':disabled') : null;
    }";
    loop {
        match element.evaluate::<Option<bool>>(is_enabled, &[]).await? {
            Some(true) => return Ok(locator.set_input_files(files).await?),
            Some(false) if Instant::now() >= deadline => {
                let message = format!("{} is disabled", locator.selector());
                return Err(Error::new(Code::NotActionable, message));
            }
            Some(false) => tokio::time::sleep(POLL).await,
            None => break,
        }
    }
    let left = deadline.saturating_duration_since(Instant::now());
    let opens = page.wait_for_file_chooser(Some(left));
    locator.click().await?;
    let field = opens.await.map_err(|e| match e.kind() {
        ErrorKind::WaitTimeout { .. } => {
            let message = format!(
                "{} is no file field, and a click on it opened none in time",
                locator.selector()
            );
            Error::new(Code::Timeout, message)
        }
        _ => e.into(),
    })?;
    Ok(field.set_files(files).await?)
}
