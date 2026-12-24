//! Assertions that retry until they hold, with the names agito's `expect` has, so the tests
//! copied from it read the same.

use std::time::{Duration, Instant};

use rado_cdp::{Error, ErrorKind, Locator, Page, Response, Result, UrlMatcher};
use regex::Regex;

pub fn expect<T>(subject: &T) -> Expect<'_, T> {
    Expect {
        subject,
        negated: false,
        timeout: Duration::from_secs(5),
    }
}

pub struct Expect<'a, T> {
    subject: &'a T,
    negated: bool,
    timeout: Duration,
}

/// A whole text, ignoring how its whitespace is laid out, or a pattern.
pub enum Text {
    Is(String),
    Matches(Regex),
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        Text::Is(s.to_owned())
    }
}

impl From<Regex> for Text {
    fn from(r: Regex) -> Self {
        Text::Matches(r)
    }
}

fn other(message: impl Into<String>) -> Error {
    ErrorKind::Other(message.into()).into()
}

fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl<T> Expect<'_, T> {
    /// Expects the opposite.
    pub fn not(mut self) -> Self {
        self.negated = !self.negated;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Reads a value until `holds` accepts it. An error is never accepted, negated or not.
    async fn poll<V: std::fmt::Debug>(
        &self,
        what: String,
        read: impl AsyncFn() -> Result<V>,
        holds: impl Fn(&V) -> bool,
    ) -> Result<()> {
        let deadline = Instant::now() + self.timeout;
        loop {
            let last = read().await;
            if last.as_ref().is_ok_and(|v| holds(v) != self.negated) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                let not = if self.negated { "not " } else { "" };
                return Err(other(format!("expected {not}{what}; last: {last:?}")));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Expect<'_, Locator> {
    /// Reads from the first match. No match is an error, so it never satisfies an assertion.
    async fn first<V: std::fmt::Debug>(
        &self,
        what: String,
        read: impl AsyncFn(Locator) -> Result<V>,
        holds: impl Fn(&V) -> bool,
    ) -> Result<()> {
        let locator = self.subject.with_timeout(Duration::from_millis(500));
        self.poll(
            format!("{} {what}", locator.description()),
            async || {
                if locator.count().await? == 0 {
                    return Err(other("<element not found>"));
                }
                read(locator.clone()).await
            },
            holds,
        )
        .await
    }

    async fn text(&self, what: String, holds: impl Fn(&String) -> bool) -> Result<()> {
        self.first(
            what,
            async |l| Ok(l.text_content().await?.unwrap_or_default()),
            holds,
        )
        .await
    }

    pub async fn to_have_text(&self, text: impl Into<Text>) -> Result<()> {
        match text.into() {
            Text::Is(s) => {
                self.text(format!("has text {s:?}"), |t| squeeze(t) == squeeze(&s))
                    .await
            }
            Text::Matches(r) => {
                self.text(format!("has text matching /{r}/"), |t| r.is_match(t))
                    .await
            }
        }
    }

    pub async fn to_contain_text(&self, text: &str) -> Result<()> {
        self.text(format!("contains text {text:?}"), |t| {
            squeeze(t).contains(&squeeze(text))
        })
        .await
    }

    pub async fn to_be_empty(&self) -> Result<()> {
        self.text("is empty".into(), |t| t.trim().is_empty()).await
    }

    pub async fn to_have_value(&self, value: &str) -> Result<()> {
        self.first(
            format!("has value {value:?}"),
            async |l| l.input_value().await,
            |v| v == value,
        )
        .await
    }

    pub async fn to_have_attribute(&self, name: &str, value: &str) -> Result<()> {
        self.first(
            format!("has {name}={value:?}"),
            async |l| l.get_attribute(name).await,
            |v| v.as_deref() == Some(value),
        )
        .await
    }

    pub async fn to_have_class(&self, class: &str) -> Result<()> {
        self.to_have_attribute("class", class).await
    }

    pub async fn to_be_checked(&self) -> Result<()> {
        self.first("is checked".into(), async |l| l.is_checked().await, |c| *c)
            .await
    }

    pub async fn to_be_disabled(&self) -> Result<()> {
        self.first(
            "is disabled".into(),
            async |l| l.is_disabled().await,
            |d| *d,
        )
        .await
    }

    pub async fn to_be_visible(&self) -> Result<()> {
        self.first("is visible".into(), async |l| l.is_visible().await, |v| *v)
            .await
    }

    /// Hidden, or not there at all.
    pub async fn to_be_hidden(&self) -> Result<()> {
        let what = format!("{} is hidden", self.subject.description());
        self.poll(what, async || self.subject.is_hidden().await, |h| *h)
            .await
    }

    pub async fn to_have_count(&self, count: usize) -> Result<()> {
        let what = format!("{} matches {count}", self.subject.description());
        self.poll(what, async || self.subject.count().await, |n| *n == count)
            .await
    }

    pub async fn to_be_attached(&self) -> Result<()> {
        let what = format!("{} is attached", self.subject.description());
        self.poll(what, async || self.subject.count().await, |n| *n > 0)
            .await
    }

    pub async fn to_be_detached(&self) -> Result<()> {
        self.to_have_count(0).await
    }
}

impl Expect<'_, Page> {
    pub async fn to_have_url(&self, url: impl Into<UrlMatcher>) -> Result<()> {
        let url = url.into();
        let what = format!("the page's URL matches {}", url.describe());
        self.poll(what, async || Ok(self.subject.url()), |u| url.matches(u))
            .await
    }

    pub async fn to_have_title(&self, title: &str) -> Result<()> {
        let what = format!("the page's title is {title:?}");
        self.poll(what, async || self.subject.title().await, |t| t == title)
            .await
    }
}

impl Expect<'_, Response> {
    #[allow(clippy::useless_conversion)]
    pub fn to_have_status(&self, status: i64) -> Result<()> {
        let actual = i64::from(self.subject.status());
        if actual == status {
            return Ok(());
        }
        Err(other(format!("expected {status}, got {actual}")))
    }

    #[allow(clippy::useless_conversion)]
    pub fn to_be_ok(&self) -> Result<()> {
        let actual = i64::from(self.subject.status());
        if (200..300).contains(&actual) {
            return Ok(());
        }
        Err(other(format!("expected a 2xx status, got {actual}")))
    }
}
