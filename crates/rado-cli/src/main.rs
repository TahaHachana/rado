//! The `rado` command.

use clap::Parser;

/// Build, run and debug web scraping bots.
#[derive(Parser)]
#[command(name = "rado", version, arg_required_else_help = true)]
struct Cli {}

fn main() {
    Cli::parse();
}
