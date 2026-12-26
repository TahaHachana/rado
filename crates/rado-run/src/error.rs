//! What went wrong in a run (ERR-1).

use std::fmt;

use rado_cdp::ErrorKind;
use serde_json::{Map, Value, json};

use crate::select;

macro_rules! codes {
    ($($(#[doc = $help:literal])* $code:ident = $name:literal,)*) => {
        /// The kinds of error. Their names are stable.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Code {
            $($(#[doc = $help])* $code,)*
        }

        impl fmt::Display for Code {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self { $(Self::$code => $name,)* })
            }
        }
    };
}

codes! {
    /// No element matches a selector.
    NotFound = "not_found",
    /// An element cannot be clicked or filled.
    NotActionable = "not_actionable",
    /// Something took too long.
    Timeout = "timeout",
    /// A page could not be opened.
    NavigationFailed = "navigation_failed",
    /// The server answered with an error.
    HttpError = "http_error",
    /// A value is missing or has the wrong type.
    InvalidValue = "invalid_value",
    /// The elements of a loop changed while it ran.
    LoopChanged = "loop_changed",
    /// A loop without a `max` did not end.
    LoopLimit = "loop_limit",
    /// Every alternative of a `try` failed.
    AllFailed = "all_failed",
    /// JavaScript failed.
    ScriptError = "script_error",
    /// The page or browser went away.
    BrowserLost = "browser_lost",
    /// A file could not be saved, or not all of it came.
    DownloadFailed = "download_failed",
    /// A file is larger than the bot allows.
    TooLarge = "too_large",
    /// The file of a login could not be read or written, or is something else.
    SessionFailed = "session_failed",
    /// The file of `--store` could not be written.
    StoreFailed = "store_failed",
    /// The site asks bots not to open the page, and the bot obeys.
    RobotsDisallowed = "robots_disallowed",
    /// A picture or PDF would show a secret.
    SecretVisible = "secret_visible",
    /// Any other error from the browser.
    BrowserError = "browser_error",
    /// A `fail` step.
    BotFailed = "bot_failed",
    /// The bot cannot be run.
    InvalidBot = "invalid_bot",
    /// The bot cannot be run with these inputs.
    InvalidArguments = "invalid_arguments",
}

/// An error in a run. One pointer wide, since most results have none.
#[derive(Debug, Clone, PartialEq)]
pub struct Error(Box<Details>);

/// What is known of an error.
#[derive(Debug, Clone, PartialEq)]
pub struct Details {
    pub code: Code,
    /// The id of the step that failed.
    pub step: Option<String>,
    /// Where in the loops it failed, such as `pages[1].books[4]`. Empty outside loops.
    pub position: String,
    pub message: String,
    /// More about it, by name, such as `url` and `selector`.
    pub facts: Map<String, Value>,
}

impl Error {
    pub(crate) fn new(code: Code, message: impl Into<String>) -> Self {
        Self(Box::new(Details {
            code,
            step: None,
            position: String::new(),
            message: message.into(),
            facts: Map::new(),
        }))
    }

    pub(crate) fn invalid_value(message: impl Into<String>) -> Self {
        Self::new(Code::InvalidValue, message)
    }

    /// Adds a fact.
    pub(crate) fn fact(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.0.facts.insert(name.to_owned(), value.into());
        self
    }

    /// Says where it happened, unless a step nested deeper already did.
    pub(crate) fn at(mut self, step: &str, position: impl FnOnce() -> String) -> Self {
        if self.0.step.is_none() {
            self.0.step = Some(step.to_owned());
            self.0.position = position();
        }
        self
    }

    /// Changes the message and the facts.
    pub(crate) fn map(
        mut self,
        text: impl FnOnce(&str) -> String,
        facts: impl FnOnce(&mut Map<String, Value>),
    ) -> Self {
        self.0.message = text(&self.0.message);
        facts(&mut self.0.facts);
        self
    }

    /// Whether it ends the run whatever `onError` says.
    pub(crate) fn is_final(&self) -> bool {
        matches!(self.0.code, Code::BotFailed | Code::BrowserLost)
    }

    /// The error as `--json` prints it.
    pub fn to_json(&self) -> Value {
        let mut json = json!({ "code": self.0.code.to_string(), "message": self.0.message });
        if let Some(step) = &self.0.step {
            json["step"] = step.as_str().into();
        }
        if !self.0.position.is_empty() {
            json["position"] = self.0.position.as_str().into();
        }
        if !self.0.facts.is_empty() {
            json["facts"] = self.0.facts.clone().into();
        }
        json
    }
}

impl std::ops::Deref for Error {
    type Target = Details;

    fn deref(&self) -> &Details {
        &self.0
    }
}

/// The step, the loop position and the message.
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(step) = &self.0.step {
            write!(f, "{step}")?;
            if !self.0.position.is_empty() {
                write!(f, " in {}", self.0.position)?;
            }
            write!(f, ": ")?;
        }
        write!(f, "{} ({})", self.0.message, self.0.code)
    }
}

impl std::error::Error for Error {}

impl From<rado_cdp::Error> for Error {
    fn from(error: rado_cdp::Error) -> Self {
        let code = match error.kind() {
            ErrorKind::NavigationTimeout { .. }
            | ErrorKind::WaitTimeout { .. }
            | ErrorKind::CommandTimeout { .. } => Code::Timeout,
            ErrorKind::ActionTimeout { failed_check, .. } if failed_check == "resolve" => {
                Code::NotFound
            }
            ErrorKind::ActionTimeout { .. } => Code::NotActionable,
            ErrorKind::ElementNotFound { .. } => Code::NotFound,
            // What Chrome says of an error status without a page to show.
            ErrorKind::Navigation { error_code, .. }
                if error_code == "net::ERR_HTTP_RESPONSE_CODE_FAILURE" =>
            {
                Code::HttpError
            }
            ErrorKind::Navigation { .. } => Code::NavigationFailed,
            ErrorKind::TargetClosed { .. } => Code::BrowserLost,
            ErrorKind::InvalidArgument(_) => Code::InvalidValue,
            ErrorKind::Evaluation { .. } => Code::ScriptError,
            _ => Code::BrowserError,
        };
        if let ErrorKind::ActionTimeout {
            selector,
            element_state: Some(state),
            ..
        } = error.kind()
        {
            // The driver also names the frame, by an id that tells nobody anything.
            let selector = match selector.split_once("] >> ") {
                Some((frame, rest)) if frame.starts_with("frame[") => rest,
                _ => selector,
            };
            let state = state.replace("element was found but is ", "it is ");
            let state = state.replace("element was ", "it was ");
            let message = format!("{selector} was not ready in time: {state}");
            return Self::new(code, message);
        }
        Self::new(code, error.to_string())
    }
}

impl From<select::Error> for Error {
    fn from(error: select::Error) -> Self {
        match error {
            select::Error::Browser(error) => error.into(),
            invalid => Self::invalid_value(invalid.to_string()),
        }
    }
}
