//! Runs bots in Chrome, emitting rows and events.
//!
//! [`Plan::new`] checks a bot's inputs before a browser is needed, and [`Plan::run`] runs it.

mod action;
mod alter;
mod branch;
mod browser;
mod capture;
mod clean;
mod command;
mod condition;
mod convert;
mod cookies;
mod debug;
mod download;
mod edit;
mod error;
mod event;
mod explain;
mod extract;
mod files;
mod flow;
pub mod history;
mod login;
pub mod look;
mod manners;
mod pages;
mod pick;
mod picture;
mod place;
mod repeat;
mod replace;
mod robots;
mod rows;
mod run;
mod script;
mod secret;
pub mod select;
mod table;
mod trace;
mod upload;

pub use browser::{Kept, Session, SessionOptions, SharedBrowser};
pub use capture::{Capture, PageFiles};
pub use command::{COMMANDS, Command, CommandError};
pub use debug::{Breakpoint, Control, Debugger, Pause, Reason, Replaced, Resume};
pub use error::{Code, Error};
pub use event::{Event, Outcome, StepEnd, StepStart, is_at};
pub use files::FILES;
pub use flow::{
    Again, BotRun, FlowEvent, FlowHistory, FlowPlan, Origin, ReadBy, StageCount, StageState, Way,
    bots_in, empty_store, needs_store, store_rows,
};
pub use login::{is_session, needs_session, read_session};
pub use manners::Manners;
pub use pages::LoopEnd;
pub use replace::{replace_file, replace_same};
pub use rows::{RowsFormat, csv_head, csv_row};
pub use run::{Next, Options, Plan, Summary, new_id};
pub use secret::{Secrets, read_secrets, variable as secret_variable};
pub use table::Table;
pub use trace::{INPUTS, PASSED_ROWS, RUNS, Trace, delete_old_runs};
