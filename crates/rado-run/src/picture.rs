//! The `screenshot` and `pdf` steps (STP-12).

use std::time::Duration;

use rado_bot::{Paper, Selector, Step, Target, Text};
use rado_cdp::{PdfOptions, ScreenshotOptions, WaitUntil};
use tokio::time::Instant;

use crate::error::{Code, Error};
use crate::files::named;
use crate::run::{Next, Result, Run, Wait, written};

/// How long an element may take to be drawn once it is ready.
const PICTURE: Duration = Duration::from_secs(10);

impl Run<'_> {
    pub(crate) async fn screenshot(
        &mut self,
        step: &Step,
        screenshot: &rado_bot::Screenshot,
        timeout: Duration,
    ) -> Result<Next> {
        let rado_bot::Screenshot { at, full, name, to } = screenshot;
        self.loaded(timeout).await?;
        let deadline = Instant::now() + timeout;
        let picture = async {
            match at {
                Some(at) => self.picture_of(at, deadline).await,
                None => {
                    let options = ScreenshotOptions {
                        full_page: *full,
                        ..Default::default()
                    };
                    in_time(timeout, self.page.screenshot(options)).await
                }
            }
        };
        let picture = picture.await?;
        self.no_secret().await?;
        self.keep_made(picture, step, name.as_ref(), ".png", to.as_ref())
            .await
    }

    pub(crate) async fn pdf(
        &mut self,
        step: &Step,
        pdf: &rado_bot::Pdf,
        timeout: Duration,
    ) -> Result<Next> {
        self.loaded(timeout).await?;
        let (width, height) = inches(pdf.paper);
        let options = PdfOptions {
            landscape: pdf.landscape,
            print_background: true,
            paper_width: Some(width),
            paper_height: Some(height),
            ..Default::default()
        };
        let printed = in_time(timeout, self.page.pdf(options)).await?;
        self.no_secret().await?;
        self.keep_made(printed, step, pdf.name.as_ref(), ".pdf", pdf.to.as_ref())
            .await
    }

    /// The element `at` finds, once it is visible and still.
    async fn picture_of(&mut self, at: &Selector, deadline: Instant) -> Result<Vec<u8>> {
        let description = written(at).join(" or ");
        let mut wait = Wait::new(deadline.saturating_duration_since(Instant::now()));
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let element = self.find(at, 1, left).await?.elements.remove(0);
            let locator = element
                .frame
                .locator_of(element.handle.clone(), &description)
                .with_timeout(left);
            // The element has `left` to be ready; the picture itself takes a while too.
            let picture = in_time(left + PICTURE, locator.screenshot()).await;
            let _ = element.handle.dispose().await;
            let error = match picture {
                Ok(picture) => return Ok(picture),
                Err(e) => e
                    .fact("selector", written(at))
                    .fact("url", element.frame.url()),
            };
            // The page may have put another in its place.
            if error.code != Code::NotFound || !wait.again().await {
                return Err(error);
            }
        }
    }

    /// Waits for the pictures and fonts of the page, since `goto` does not. One that never comes
    /// must not hold back all others, so after `timeout` it goes on.
    async fn loaded(&mut self, timeout: Duration) -> Result<()> {
        self.no_secret().await?;
        let deadline = Instant::now() + timeout;
        let page = self.page.clone();
        let loaded = async {
            page.wait_for_load_state(WaitUntil::Load, Some(timeout))
                .await?;
            page.evaluate::<bool>("document.fonts.ready.then(() => true)")
                .await
        };
        match tokio::time::timeout_at(deadline, loaded).await {
            Ok(Ok(_)) => {}
            _ => self.note("loaded", false),
        }
        Ok(())
    }

    async fn no_secret(&mut self) -> Result<()> {
        if self.plan.secrets.is_empty() {
            return Ok(());
        }
        let page = self.page.clone();
        if !self.shows_secret(&page).await {
            return Ok(());
        }
        let message = "a secret is on the page, and would be in the file";
        Err(Error::new(Code::SecretVisible, message).fact("url", page.url()))
    }

    async fn keep_made(
        &mut self,
        bytes: Vec<u8>,
        step: &Step,
        name: Option<&Text>,
        ending: &str,
        to: Option<&Target>,
    ) -> Result<Next> {
        let name = match name {
            Some(name) => self.text(name)?,
            None => step.common.id.0.clone(),
        };
        let files = self.files_folder.clone();
        let new = files.write(bytes).await?;
        self.keep_file(new, &named(&name, ending), to)
    }
}

/// Fails if the browser takes longer than `limit`, such as with a page that hangs.
async fn in_time(
    limit: Duration,
    made: impl Future<Output = rado_cdp::Result<Vec<u8>>>,
) -> Result<Vec<u8>> {
    match tokio::time::timeout(limit, made).await {
        Ok(made) => Ok(made?),
        Err(_) => {
            let message = format!("the page was not drawn within {} ms", limit.as_millis());
            Err(Error::new(Code::Timeout, message))
        }
    }
}

/// The width and height of a paper, upright.
fn inches(paper: Paper) -> (f64, f64) {
    let mm = |width: f64, height: f64| (width / 25.4, height / 25.4);
    match paper {
        Paper::A3 => mm(297.0, 420.0),
        Paper::A4 => mm(210.0, 297.0),
        Paper::A5 => mm(148.0, 210.0),
        Paper::Letter => (8.5, 11.0),
        Paper::Legal => (8.5, 14.0),
    }
}
