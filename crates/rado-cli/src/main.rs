//! The `rado` command.

mod check;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Build, run and debug web scraping bots.
#[derive(Parser)]
#[command(name = "rado", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Report everything wrong with a bot, without running it.
    Check(check::Args),
}

/// The exit code for an invalid bot or invalid arguments (RUN-4). clap uses it too.
const INVALID: u8 = 2;

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Check(args) => check::run(&args),
    }
}
