//! What can be done with the list of steps can be done with the graph too (EDT-13): the tests of the
//! list, with the graph in its place.
#![cfg(feature = "integration")]
// Each has the helpers of its own.
#![allow(clippy::duplicate_mod)]

#[path = "forms.rs"]
mod forms;
#[path = "page.rs"]
mod page;
#[path = "run.rs"]
mod run;
#[path = "sync.rs"]
mod sync;
