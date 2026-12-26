//! Steps that act on the page: clicks, form fields, keys and history.

use std::path::PathBuf;
use std::time::Duration;

use rado_bot::{Button, Selector, Step};
use rado_cdp::{
    ClickOptions, DocumentId, ElementHandle, Frame, Locator, MouseButton, NavigateOptions,
    WaitUntil,
};
use serde_json::{Value, json};
use tokio::time::Instant;
use url::Url;

use crate::error::{Code, Error};
use crate::repeat::Choice;
use crate::run::{Result, Run, Wait, check_status, written};
use crate::upload::put;

/// Something to do to an element.
#[derive(Debug)]
pub enum OnElement {
    Click {
        button: Button,
        js: bool,
    },
    Fill(String),
    Select {
        option: String,
        closest: bool,
    },
    /// One of the options that `each_option` found, by its place, text and value.
    Choose(Choice),
    Check(bool),
    Press(String),
    Scroll,
    Hover,
    Upload(Vec<PathBuf>),
}

/// The documents that an action may replace, from before it.
pub(crate) struct Documents {
    main: Option<DocumentId>,
    /// The frame acted in, when it is not the main one.
    inner: Option<(Frame, Option<DocumentId>)>,
}

impl Run<'_> {
    /// Does something to the element `selector` finds, once it is ready for it (STP-2).
    pub(crate) async fn on_element(
        &mut self,
        selector: &Selector,
        act: OnElement,
        step: &Step,
    ) -> Result<()> {
        let timeout = step
            .common
            .timeout
            .unwrap_or(self.plan.bot.settings.timeout);
        let timeout = Duration::from_millis(timeout.into());
        let description = written(selector).join(" or ");
        let mut wait = Wait::new(timeout);
        let documents = loop {
            let left = wait.deadline.saturating_duration_since(Instant::now());
            let mut found = self.find(selector, 1, left).await?;
            let element = found.elements.remove(0);
            if matches!(act, OnElement::Click { .. }) {
                self.pace_link(&element.handle).await?;
            }
            let documents = self.documents(&element.frame);
            let locator = element
                .frame
                .locator_of(element.handle.clone(), &description)
                .with_timeout(left);
            let result = match &act {
                OnElement::Upload(files) => {
                    let page = &self.page;
                    put(page, &locator, &element.handle, files, wait.deadline).await
                }
                act => act.perform(&locator, &element.handle).await,
            };
            let _ = element.handle.dispose().await;
            let error = match result {
                Ok(()) => break documents,
                Err(e) => e
                    .fact("selector", written(selector))
                    .fact("url", element.frame.url()),
            };
            // A page may replace an element, or add an option, while it loads.
            if error.code != Code::NotFound || !wait.again().await {
                return Err(error);
            }
        };
        self.follow(documents, step).await
    }

    /// Waits before a click on a link to another page, as the setting `delay` says. Where other
    /// clicks lead is not known.
    async fn pace_link(&mut self, element: &ElementHandle) -> Result<()> {
        if self.plan.bot.settings.delay == 0 {
            return Ok(());
        }
        let script = "function() {
            const { href, protocol } = this.closest?.('a[href], area[href]') ?? {};
            const here = location.href.split('#')[0];
            return protocol?.startsWith('http') && href.split('#')[0] !== here ? href : null;
        }";
        // One that is gone by now is dealt with by the click.
        let link: Option<String> = element.evaluate(script, &[]).await.unwrap_or_default();
        if let Some(url) = link.and_then(|link| Url::parse(&link).ok()) {
            self.pace(&url).await;
        }
        Ok(())
    }

    /// Presses a key wherever the focus is.
    pub(crate) async fn press(&mut self, key: &str, step: &Step) -> Result<()> {
        let documents = self.documents(&self.scope.frame);
        self.page.keyboard().press(key).await?;
        self.follow(documents, step).await
    }

    pub(crate) fn documents(&self, frame: &Frame) -> Documents {
        Documents {
            main: self.page.main_frame().document_id(),
            inner: (!frame.is_main()).then(|| (frame.clone(), frame.document_id())),
        }
    }

    /// Waits for the page that an action opened, if it did, and goes on in it.
    pub(crate) async fn follow(&mut self, before: Documents, step: &Step) -> Result<()> {
        let timeout = step
            .common
            .timeout
            .unwrap_or(self.plan.bot.settings.navigation_timeout);
        let timeout = Duration::from_millis(timeout.into());
        if let Some((frame, document)) = before.inner {
            let response = frame
                .finish_navigation_from(document.clone(), timeout)
                .await?;
            if !frame.is_detached() && frame.document_id() != document {
                if self.scope.frame == frame {
                    self.start_in(frame.clone());
                }
                self.note("url", frame.url());
                check_status(response)?;
            }
        }
        let main = self.page.main_frame();
        let response = main
            .finish_navigation_from(before.main.clone(), timeout)
            .await?;
        if main.document_id() == before.main {
            return Ok(());
        }
        self.opened(response).await
    }

    pub(crate) async fn back(&mut self, timeout: Duration) -> Result<()> {
        let page = self.page.clone();
        let before = page.history_entry().await?;
        let response = page.go_back_with(until_parsed(timeout)).await?;
        if page.history_entry().await? == before {
            let message = "there is no page to go back to";
            return Err(Error::new(Code::NavigationFailed, message).fact("url", page.url()));
        }
        self.opened(response).await
    }

    pub(crate) async fn forward(&mut self, timeout: Duration) -> Result<()> {
        let page = self.page.clone();
        let before = page.history_entry().await?;
        let response = page.go_forward_with(until_parsed(timeout)).await?;
        if page.history_entry().await? == before {
            let message = "there is no page to go forward to";
            return Err(Error::new(Code::NavigationFailed, message).fact("url", page.url()));
        }
        self.opened(response).await
    }

    pub(crate) async fn reload(&mut self, timeout: Duration) -> Result<()> {
        let response = self.page.reload_with(until_parsed(timeout)).await?;
        self.opened(response).await
    }
}

fn until_parsed(timeout: Duration) -> NavigateOptions {
    NavigateOptions {
        wait_until: WaitUntil::DomContentLoaded,
        timeout: Some(timeout),
        ..Default::default()
    }
}

impl OnElement {
    async fn perform(&self, locator: &Locator, element: &ElementHandle) -> Result<()> {
        match self {
            Self::Click { js: true, .. } => {
                element
                    .evaluate::<()>("function() { this.click(); }", &[])
                    .await?;
            }
            Self::Click { button, js: false } => {
                let button = match button {
                    Button::Left => MouseButton::Left,
                    Button::Middle => MouseButton::Middle,
                    Button::Right => MouseButton::Right,
                };
                let options = ClickOptions {
                    button,
                    ..Default::default()
                };
                locator.click_with(options).await?;
            }
            Self::Fill(value) => {
                locator.fill(value).await?;
                // Fields for numbers and dates drop what they do not understand.
                let kept = "function(value) { return value === '' || this.value !== ''; }";
                let kept = element
                    .evaluate::<bool>(kept, &[value.as_str().into()])
                    .await;
                if let Ok(false) = kept {
                    let message = format!("the field does not accept {value:?}");
                    return Err(Error::invalid_value(message).fact("value", value.as_str()));
                }
            }
            Self::Select { option, closest } => {
                let element = locator.wait_enabled().await?;
                let args = [json!(option), json!(closest)];
                let options: Value = element.evaluate(include_str!("choose.js"), &args).await?;
                if options.is_null() {
                    return Ok(());
                }
                if options.is_string() {
                    let message = format!("{} is not a <select>", locator.selector());
                    return Err(Error::invalid_value(message));
                }
                let message = format!("{} has no option {option:?}", locator.selector());
                return Err(Error::new(Code::NotFound, message).fact("options", options));
            }
            Self::Choose(choice) => {
                let element = locator.wait_enabled().await?;
                choice.choose(&element).await?;
            }
            Self::Check(checked) => {
                locator.set_checked(*checked).await.map_err(|e| {
                    let error = Error::from(e);
                    match error.code {
                        // The page undid the click.
                        Code::BrowserError => Error::new(Code::NotActionable, &*error.message),
                        _ => error,
                    }
                })?;
            }
            Self::Press(key) => locator.press(key).await?,
            Self::Scroll => locator.scroll_into_view().await?,
            Self::Hover => locator.hover().await?,
            // This needs more than the element.
            Self::Upload(_) => {}
        }
        Ok(())
    }
}
