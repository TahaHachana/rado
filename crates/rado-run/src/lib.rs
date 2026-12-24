//! Runs bots in Chrome, emitting rows and events.
//!
//! [`Plan::new`] checks a bot's inputs before a browser is needed, and [`Plan::run`] runs it.

mod action;
mod browser;
mod clean;
mod condition;
mod convert;
mod error;
mod extract;
mod pages;
mod place;
mod run;
mod script;
mod secret;
pub mod select;

pub use browser::{Session, SessionOptions};
pub use error::{Code, Error};
pub use pages::LoopEnd;
pub use run::{Event, Next, Options, Plan, Summary};
pub use secret::{read_secrets, variable as secret_variable};
