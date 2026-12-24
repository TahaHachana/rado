//! Runs bots in Chrome, emitting rows and events.
//!
//! [`Plan::new`] checks a bot's inputs before a browser is needed, and [`Plan::run`] runs it.

mod convert;
mod error;
mod run;
pub mod select;

pub use error::{Code, Error};
pub use run::{Event, Options, Plan, Summary};
