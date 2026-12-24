//! The bot format: types, step definitions and validation.
//!
//! [`Bot::parse`] reads a bot and reports every problem it finds. Each object of the format is
//! defined once, by the `object!`, `tagged!`, `words!` and `steps!` macros: its keys, their types,
//! defaults and help. Reading and writing follow from that definition, and [`Format::shape`]
//! describes it to everything else that needs it, such as the JSON Schema and the editor (ARC-2).
//!
//! This crate does no I/O and knows nothing about the browser (ARC-1), so a bot can be validated
//! anywhere. `tests/isolation.rs` enforces that.

#[macro_use]
mod define;

mod advice;
mod bot;
mod docs;
mod format;
mod position;
mod reader;
mod schema;
mod scope;
pub mod selector;
mod step;
mod text;
mod value;

pub use bot::*;
pub use docs::{step_docs, step_list};
pub use format::{Format, KeyDef, ObjectDef, Shape, StringKind, VariantDef, WordDef};
pub use reader::{Problem, Reader};
pub use schema::schema;
pub use step::*;
pub use value::*;
