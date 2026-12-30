//! `rado trace`: shows what happened in a run (TRC-4).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rado_run::FlowHistory;
use rado_run::history::{self, Filter, History};

use serde_json::Value;

use crate::file;
use crate::output::print;

#[derive(clap::Args)]
pub struct Args {
    /// The run: its id, the start of it, or its folder. The latest when left out.
    run: Option<String>,
    /// Show the steps with this id; of a flow, the stage with it.
    #[arg(long, value_name = "ID")]
    step: Option<String>,
    /// Show the steps at a loop position, such as `books[4]` or `pages[1].books[4]`; of a flow, what
    /// happened to a row of a stage, such as "row 3".
    #[arg(long, value_name = "POSITION")]
    at: Option<String>,
    /// Show the steps or stages that failed.
    #[arg(long)]
    failed: bool,
    /// Show the steps that filled this row, counting from 1; of a flow, also the stages.
    #[arg(long, value_name = "N")]
    row: Option<u64>,
    /// Show all about the event with this number, and where its files are.
    #[arg(long, value_name = "N", conflicts_with_all = ["step", "at", "failed", "row"])]
    event: Option<u64>,
    /// Show what the pages loaded, by host and kind, to find what is worth a `block`.
    #[arg(long, conflicts_with_all = ["step", "at", "failed", "row", "event"])]
    requests: bool,
    /// List the runs, newest first.
    #[arg(long, conflicts_with_all = ["run", "step", "at", "failed", "row", "event", "requests"])]
    list: bool,
    /// Print the events as JSON, one per line; with --list, the runs, and with
    /// --requests, what was loaded.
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
    let filter = Filter {
        step: args.step.clone(),
        at: args.at.clone(),
        failed: args.failed,
        row: args.row,
    };
    if FlowHistory::is_in(&folder) {
        return show_flow(args, folder, &filter);
    }
    if args.requests {
        let loads = history::requests(&folder)?;
        return Ok(match args.json {
            true => lines(&loads.iter().collect::<Vec<_>>()),
            false => history::requests_text(&loads),
        });
    }
    let run = History::read(folder)?;
    let events = match args.event {
        Some(n) if args.json => run.events_of(n)?,
        Some(n) => return run.event_text(n),
        None if args.json => run.events(&filter)?,
        None => return run.tree(&filter),
    };
    Ok(lines(&events))
}

fn show_flow(args: &Args, folder: PathBuf, filter: &Filter) -> Result<String, String> {
    if args.event.is_some() || args.requests {
        let message = "--event and --requests are for the run of a bot; `rado trace` with the run of \
                       a flow and --step shows the runs of its bots";
        return Err(message.into());
    }
    let run = FlowHistory::read(folder)?;
    match args.json {
        true => Ok(lines(&run.events(filter)?)),
        false => run.text(filter),
    }
}

fn lines(events: &[&Value]) -> String {
    events.iter().map(|event| format!("{event}\n")).collect()
}
