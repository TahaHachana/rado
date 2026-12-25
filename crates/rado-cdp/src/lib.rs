//! Drives Chrome over the DevTools Protocol.
//!
//! [`launch()`] or [`connect()`] gives a [`Browser`], which holds [`BrowserContext`]s: isolated
//! profiles with their own cookies and storage. A context holds [`Page`]s, and a page holds
//! [`Frame`]s. A [`Locator`] describes how to find elements and finds them afresh every time it
//! is used; its actions wait until the element can be used. All of these are cheap to clone.
//!
//! [`cdp`] holds bindings for the protocol domains rado uses, generated from the vendored
//! `protocol/*.json` files by `cargo xtask codegen`. To use another domain, add it to `DOMAINS`
//! in `xtask/src/main.rs`.
//!
//! Copied from agito; see `NOTICE.md`.

use serde::Serialize;
use serde::de::DeserializeOwned;

mod bindings;
pub mod browser;
pub mod cdp;
pub mod context;
pub mod error;
pub mod files;
pub mod frame;
pub mod handles;
pub mod input;
pub mod launch;
pub mod live;
pub mod locator;
pub mod network;
pub mod page;
pub mod picker;
pub mod remote;
pub mod selectors;
pub mod storage;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod transport;

pub use browser::Browser;
pub use context::{BrowserContext, ColorScheme, ContextOptions, Cookie, HttpCredentials, Viewport};
pub use error::{Error, ErrorKind, Result};
pub use files::{Download, FileChooser, FilePayload, InputFiles};
pub use frame::{DocumentId, Frame, FrameLocator};
pub use handles::{BoundingBox, ElementHandle, Selected};
pub use input::{ClickOptions, Keyboard, Mouse, MouseButton};
pub use launch::{BrowserChannel, ConnectOptions, LaunchOptions, connect, launch};
pub use live::{Act, OpenPicker, Pictures, Taken, Turn};
pub use locator::{ElementState, Locator};
pub use network::{ContinueOptions, FulfillOptions, Request, Route, RouteId};
pub use page::{
    ConsoleMessage, Dialog, DialogOutcome, HistoryEntry, ImageFormat, NavigateOptions, Page,
    PdfOptions, Place, Response, ScreenshotOptions, UrlMatcher, WaitUntil,
};
pub use picker::{Picked, Picker};
pub use remote::{Answer, Text};

/// A CDP command: the parameters type, tied to its method name and response type.
pub trait Command: Serialize {
    /// The wire method name, such as `Page.navigate`.
    const METHOD: &'static str;
    /// What the browser answers with.
    type Response: DeserializeOwned;
}

/// A CDP event payload, tied to its wire name.
pub trait Event: DeserializeOwned {
    /// The wire event name, such as `Page.frameNavigated`.
    const NAME: &'static str;
}
