//! Drives Chrome over the DevTools Protocol.
//!
//! [`cdp`] holds bindings for the protocol domains rado uses, generated from the vendored
//! `protocol/*.json` files by `cargo xtask codegen`. To use another domain, add it to `DOMAINS`
//! in `xtask/src/main.rs`.
//!
//! Copied from agito; see `NOTICE.md`.

use serde::Serialize;
use serde::de::DeserializeOwned;

pub mod cdp;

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
