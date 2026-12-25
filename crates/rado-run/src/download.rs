//! The `download` step (STP-11).

use std::pin::Pin;
use std::time::Duration;

use rado_bot::{Button, Selector, Step, Target};
use rado_cdp::{Download, ErrorKind};
use serde_json::{Value, json};
use url::Url;

use crate::action::OnElement;
use crate::error::{Code, Error};
use crate::event::Event;
use crate::files::{NewFile, name};
use crate::run::{Next, Result, Run, status_error, written};

/// The bytes in the megabytes of `max`.
const MEGA: u64 = 1_000_000;

impl Run<'_> {
    /// Saves a file, and says what to do next.
    pub(crate) async fn download(
        &mut self,
        step: &Step,
        download: &rado_bot::Download,
        timeout: Duration,
    ) -> Result<Next> {
        let most = u64::from(self.setting(&download.max)?.get()) * MEGA;
        let wanted = download.name.as_ref().map(|name| self.text(name));
        let wanted = wanted.transpose()?;
        let saving = match (&download.at, &download.url) {
            (Some(at), _) if download.click => self.offered(at, step, timeout).await?,
            (Some(at), _) => {
                let (url, given) = self.source(at, timeout).await?;
                let own = Url::parse(&url).ok();
                match own.filter(|url| matches!(url.scheme(), "data" | "blob")) {
                    Some(url) => {
                        let given = given.unwrap_or_else(|| step.common.id.0.clone());
                        self.made_here(url.as_str(), &given, timeout).await?
                    }
                    None => self.address(&url)?.into(),
                }
            }
            (None, Some(url)) => {
                let url = self.text(url)?;
                self.address(&url)?.into()
            }
            (None, None) => Err(Error::invalid_value("there is no address"))?,
        };
        let file = match saving {
            Saving::Begun(download) => download,
            Saving::At(url) if url.scheme() == "file" => {
                self.note("url", url.as_str());
                let path = url.to_file_path();
                let path = path.map_err(|()| Error::invalid_value(format!("{url} is no file")))?;
                let size = std::fs::metadata(&path).map_or(0, |about| about.len());
                if size > most {
                    return Err(too_large(url.as_str(), most));
                }
                let files = self.files_folder.clone();
                let given = path.file_name().unwrap_or_default().to_string_lossy();
                let new = files.copy(path.clone()).await?;
                return self.keep_file(new, &name(wanted.as_deref(), &given), download.to.as_ref());
            }
            Saving::At(url) => self.fetch(url, timeout).await?,
        };
        self.note("url", file.url());
        // One that a click offered is known only now.
        let may = match Url::parse(file.url()) {
            Ok(url) => self.may_open(&url).await,
            Err(_) => Ok(()),
        };
        let arrived = match may {
            Ok(()) => arrive(&file, most, timeout).await,
            Err(error) => Err(error),
        };
        if let Err(error) = arrived {
            let _ = file.cancel().await;
            let _ = file.delete().await;
            return Err(error.fact("url", file.url()));
        }
        let files = self.files_folder.clone();
        let new = files.copy(file.path().await?).await;
        // Chrome's copy would stay until the browser is closed.
        let _ = file.delete().await;
        let name = name(wanted.as_deref(), file.suggested_filename());
        self.keep_file(new?, &name, download.to.as_ref())
    }

    /// Gives a new file its name, and puts its path where the bot wants it.
    pub(crate) fn keep_file(
        &mut self,
        new: NewFile,
        name: &str,
        to: Option<&Target>,
    ) -> Result<Next> {
        let (path, bytes) = new.keep(name)?;
        self.note("file", path.as_str());
        self.note("bytes", bytes);
        self.give(to, Value::from(path.as_str()));
        Ok((self.on_event)(Event::Saved { path: &path, bytes }))
    }

    /// Asks for a file as a link to it would.
    async fn fetch(&mut self, url: Url, timeout: Duration) -> Result<Download> {
        let from = Url::parse(&self.page.url()).ok();
        let referrer = from.filter(|from| from.scheme().starts_with("http"));
        let referrer = referrer.map(String::from);
        self.may_open(&url).await?;
        self.pace(&url).await;
        let context = self.page.context().clone();
        let asked = context.download(url.as_str(), referrer.as_deref(), timeout);
        let answer = asked
            .await
            .map_err(|e| Error::from(e).fact("url", url.as_str()))?;
        if answer.status >= 400 {
            return Err(status_error(&answer.url, answer.status));
        }
        answer.download.ok_or_else(|| {
            let message = format!("{} answered without a file", answer.url);
            Error::new(Code::DownloadFailed, message)
                .fact("url", answer.url)
                .fact("status", answer.status)
        })
    }

    /// Clicks `at`, and gives the file that the page then offers.
    async fn offered(&mut self, at: &Selector, step: &Step, timeout: Duration) -> Result<Saving> {
        self.takes_offers()?;
        let begins = self.next_offer(timeout);
        let click = OnElement::Click {
            button: Button::Left,
            js: false,
        };
        self.on_element(at, click, step).await?;
        let begun = begins.await;
        self.begun(begun, timeout)
    }

    /// Saves what the page itself has under a `data:` or `blob:` address.
    async fn made_here(&mut self, url: &str, name: &str, timeout: Duration) -> Result<Saving> {
        self.takes_offers()?;
        let begins = self.next_offer(timeout);
        let script = "([href, download]) => { Object.assign(document.createElement('a'), { href, download }).click(); }";
        let frame = self.scope.frame.clone();
        frame
            .evaluate_with::<Option<()>, _>(script, &json!([url, name]))
            .await?;
        let begun = begins.await;
        self.begun(begun, timeout)
    }

    /// The next file that the page offers. Must be called before what makes it do so.
    fn next_offer(
        &self,
        timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = rado_cdp::Result<Download>> + Send>> {
        match self.tabs {
            // The tabs beside it may offer some too.
            Some(_) => Box::pin(self.page.wait_for_own_download(timeout)),
            None => Box::pin(self.page.context().wait_for_download(timeout)),
        }
    }

    fn begun(&self, begun: rado_cdp::Result<Download>, timeout: Duration) -> Result<Saving> {
        let download = begun.map_err(|e| match e.kind() {
            ErrorKind::WaitTimeout { .. } => {
                let waited = timeout.as_millis();
                let message = format!("the page offered no file within {waited} ms");
                Error::new(Code::Timeout, message).fact("url", self.page.url())
            }
            _ => e.into(),
        })?;
        Ok(Saving::Begun(download))
    }

    /// Files that a page offers go where a person's own browser saves them.
    fn takes_offers(&self) -> Result<()> {
        if self.page.context().takes_downloads() {
            return Ok(());
        }
        let message = "in a browser joined with --connect, only files with an address of their own can be saved";
        Err(Error::new(Code::DownloadFailed, message))
    }

    /// Where the file that an element shows or links to is, and its name if the page gives one.
    async fn source(
        &mut self,
        at: &Selector,
        timeout: Duration,
    ) -> Result<(String, Option<String>)> {
        let found = self.find(at, 1, timeout).await?;
        let script = "function() {
            const link = this.closest('a[href], area[href]');
            const own = this === link ? null : this.currentSrc || this.src || this.data;
            const href = own || link?.href;
            return href ? [String(href), link?.getAttribute('download') || null] : null;
        }";
        let source: Option<(String, Option<String>)> =
            found.elements[0].handle.evaluate(script, &[]).await?;
        source.ok_or_else(|| {
            let written = written(at);
            let message = format!(
                "{} neither shows a file nor links to one",
                written[found.selector]
            );
            Error::invalid_value(message)
                .fact("selector", written)
                .fact("url", self.page.url())
        })
    }
}

/// A file to save.
enum Saving {
    /// It is on its way.
    Begun(Download),
    /// It is to be asked for.
    At(Url),
}

impl From<Url> for Saving {
    fn from(url: Url) -> Self {
        Self::At(url)
    }
}

/// Waits until the whole file is there.
async fn arrive(download: &Download, most: u64, timeout: Duration) -> Result<()> {
    loop {
        let more = download.grows(timeout).await;
        let (received, total) = download.progress();
        if received > most || total > most {
            return Err(too_large(download.url(), most));
        }
        match more {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(e) => {
                let url = download.url();
                let (code, message) = match e.kind() {
                    ErrorKind::WaitTimeout { .. } => {
                        let waited = timeout.as_millis();
                        let message = format!("nothing more of {url} arrived within {waited} ms");
                        (Code::Timeout, message)
                    }
                    ErrorKind::TargetClosed { .. } => return Err(e.into()),
                    _ => (
                        Code::DownloadFailed,
                        format!("the download of {url} broke off"),
                    ),
                };
                return Err(Error::new(code, message).fact("received", received));
            }
        }
    }
}

fn too_large(url: &str, most: u64) -> Error {
    let most = most / MEGA;
    let message = format!("{url} is larger than {most} MB; \"max\" allows more");
    Error::new(Code::TooLarge, message).fact("url", url)
}
