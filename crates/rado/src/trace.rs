//! `rado trace`: shows what happened in a run (TRC-4).

use std::path::Path;
use std::process::ExitCode;

use rado_run::history::{self, Filter, History};

use crate::file;
use crate::output::print;

#[derive(clap::Args)]
pub struct Args {
    /// The run: its id, the start of it, or its folder. The latest when left out.
    run: Option<String>,
    /// Show the steps with this id.
    #[arg(long, value_name = "ID")]
    step: Option<String>,
    /// Show the steps at a loop position, such as `books[4]` or `pages[1].books[4]`.
    #[arg(long, value_name = "POSITION")]
    at: Option<String>,
    /// Show the steps that failed.
    #[arg(long)]
    failed: bool,
    /// Show the steps that filled this row, counting from 1.
    #[arg(long, value_name = "N")]
    row: Option<u64>,
    /// Show all about the event with this number, and where its files are.
    #[arg(long, value_name = "N", conflicts_with_all = ["step", "at", "failed", "row"])]
    event: Option<u64>,
    /// List the runs, newest first.
    #[arg(long, conflicts_with_all = ["run", "step", "at", "failed", "row", "event"])]
    list: bool,
    /// Print the events as JSON, one per line; with --list, the runs.
    #[arg(long)]
    json: bool,
}

pub fn run(args: &Args) -> ExitCode {
    let shown = if args.list {
        Ok(history::list(Path::new(""), args.json))
    } else {
        show(args)
    };
    match shown {
        Ok(text) => {
            print(format_args!("{text}"));
            ExitCode::SUCCESS
        }
        Err(message) => file::fail(args.json, "invalid_arguments", &message),
    }
}

fn show(args: &Args) -> Result<String, String> {
    let given = args.run.as_deref().map(Path::new);
    let folder = match given.filter(|folder| folder.join("summary.json").is_file()) {
        Some(folder) => folder.to_owned(),
        None => history::find(Path::new(""), args.run.as_deref())?,
    };
    let run = History::read(folder)?;
    let filter = Filter {
        step: args.step.clone(),
        at: args.at.clone(),
        failed: args.failed,
        row: args.row,
    };
    let events = match args.event {
        Some(n) if args.json => run.events_of(n)?,
        Some(n) => return run.event_text(n),
        None if args.json => run.events(&filter)?,
        None => return run.tree(&filter),
    };
    Ok(events.iter().map(|event| format!("{event}\n")).collect())
}
