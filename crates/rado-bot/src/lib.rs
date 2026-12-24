//! The bot format: types, step definitions and validation.
//!
//! This crate does no I/O and knows nothing about the browser (ARC-1), so a bot can be validated
//! anywhere. `tests/isolation.rs` enforces that.
