//! The `rado` command.

mod batch;
mod debug;
mod edit;
mod file;
mod flow;
mod inputs;
mod output;
mod run;
mod steps;
mod trace;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::json;

use crate::file::Document;

/// A web scraping tool for humans and AI agents.
#[derive(Parser)]
#[command(name = "rado", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a bot or flow.
    Run(run::Args),
    /// Run a bot step by step, look around in it and mend it.
    Debug(debug::Args),
    /// Build and debug a bot in an editor, beside the site in Chrome.
    Edit(edit::Args),
    /// Show what happened in a run.
    Trace(trace::Args),
    /// Let AI agents build, run and debug bots: an MCP server on standard input and output.
    Mcp {
        /// The only folder in which agents can read and write bots.
        #[arg(long, value_name = "DIR", default_value = ".")]
        dir: std::path::PathBuf,
        /// How many seconds a tool waits for a bot before it answers that it still runs.
        #[arg(long, value_name = "SECONDS", default_value_t = 25, value_parser = clap::value_parser!(u64).range(1..))]
        wait: u64,
        /// How many seconds a debug session can go unused before it is closed.
        #[arg(long, value_name = "SECONDS", default_value_t = 600, value_parser = clap::value_parser!(u64).range(1..))]
        idle: u64,
    },
    /// Report everything wrong with a bot or flow, without running it.
    Check(file::Args),
    /// Write a bot or flow in canonical form.
    Fmt {
        #[command(flatten)]
        bot: file::Args,
        /// Change nothing; exit with 1 if the file is not in canonical form.
        #[arg(long)]
        check: bool,
    },
    /// Print the JSON Schema of bots and flows.
    Schema,
    /// Describe the types of steps, or of the stages of flows.
    Steps(steps::Args),
}

/// The exit code for an invalid bot or invalid arguments (RUN-4). clap uses it too.
const INVALID: u8 = 2;

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Run(args) => run::run(args),
        Command::Debug(args) => debug::run(args),
        Command::Edit(args) => edit::run(args),
        Command::Mcp { dir, wait, idle } => Ok(mcp(&dir, wait, idle)),
        Command::Trace(args) => Ok(trace::run(&args)),
        Command::Check(bot) => check(&bot),
        Command::Fmt { bot, check } => fmt(&bot, check),
        Command::Schema => {
            crate::output::print(format_args!("{:#}\n", rado_bot::schema()));
            Ok(ExitCode::SUCCESS)
        }
        Command::Steps(args) => Ok(steps::run(&args)),
    };
    result.unwrap_or_else(|code| code)
}

fn mcp(folder: &std::path::Path, wait: u64, idle: u64) -> ExitCode {
    let served = tokio::runtime::Runtime::new()
        .map_err(|e| format!("cannot start the runtime: {e}"))
        .and_then(|runtime| {
            let served = runtime.block_on(rado_mcp::serve(
                folder,
                std::time::Duration::from_secs(wait),
                std::time::Duration::from_secs(idle),
            ));
            // It may still wait for standard input.
            runtime.shutdown_background();
            served
        });
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => file::fail(false, "invalid_arguments", &message),
    }
}

fn check(bot: &file::Args) -> Result<ExitCode, ExitCode> {
    let warnings = match bot.read_any()? {
        (Document::Bot(bot), source) => bot.warnings(&source),
        (Document::Flow(flow), _) => flow.warnings,
    };
    if bot.json {
        let warnings: Vec<_> = warnings.iter().map(rado_bot::Problem::to_warning).collect();
        let checked = json!({ "ok": true, "errors": [], "warnings": warnings });
        crate::output::print(format_args!("{checked}\n"));
    } else {
        for warning in &warnings {
            let (line, column) = warning.position.unwrap_or((1, 1));
            eprintln!("{}:{line}:{column}: warning: {warning}", bot.file);
        }
        crate::output::print(format_args!("{}: ok\n", bot.file));
    }
    Ok(ExitCode::SUCCESS)
}

fn fmt(args: &file::Args, check: bool) -> Result<ExitCode, ExitCode> {
    let (document, source) = args.read_any()?;
    let formatted = match document {
        Document::Bot(bot) => bot.to_text(),
        Document::Flow(checked) => checked.flow.to_text(),
    };
    let changed = formatted != source;
    if check {
        if args.json {
            crate::output::print(format_args!(
                "{}\n",
                json!({ "ok": !changed, "changed": changed })
            ));
        } else if changed {
            crate::output::print(format_args!("{}: not in canonical form\n", args.file));
        }
        return Ok(ExitCode::from(u8::from(changed)));
    }
    if args.file == "-" {
        // It is JSON already, with or without --json.
        crate::output::print(format_args!("{formatted}"));
        return Ok(ExitCode::SUCCESS);
    }
    if changed {
        let file = std::path::Path::new(&args.file);
        let why = match rado_run::replace_same(file, &source, &formatted) {
            Ok(true) => None,
            Ok(false) => Some("it has changed since it was read".to_owned()),
            Err(e) => Some(e.to_string()),
        };
        if let Some(why) = why {
            let message = format!("cannot write {}: {why}", args.file);
            return Err(args.fail("invalid_arguments", &message));
        }
    }
    if args.json {
        crate::output::print(format_args!(
            "{}\n",
            json!({ "ok": true, "changed": changed })
        ));
    }
    Ok(ExitCode::SUCCESS)
}
