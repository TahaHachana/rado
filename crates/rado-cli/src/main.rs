//! The `rado` command.

mod file;
mod output;
mod run;
mod steps;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::json;

/// Build, run and debug web scraping bots.
#[derive(Parser)]
#[command(name = "rado", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a bot.
    Run(run::Args),
    /// Report everything wrong with a bot, without running it.
    Check(file::Args),
    /// Write a bot in canonical form.
    Fmt {
        #[command(flatten)]
        bot: file::Args,
        /// Change nothing; exit with 1 if the bot is not in canonical form.
        #[arg(long)]
        check: bool,
    },
    /// Print the JSON Schema of the bot format.
    Schema,
    /// Describe the step types.
    Steps(steps::Args),
}

/// The exit code for an invalid bot or invalid arguments (RUN-4). clap uses it too.
const INVALID: u8 = 2;

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Run(args) => run::run(args),
        Command::Check(bot) => check(&bot),
        Command::Fmt { bot, check } => fmt(&bot, check),
        Command::Schema => {
            println!("{:#}", rado_bot::schema());
            Ok(ExitCode::SUCCESS)
        }
        Command::Steps(args) => Ok(steps::run(&args)),
    };
    result.unwrap_or_else(|code| code)
}

fn check(bot: &file::Args) -> Result<ExitCode, ExitCode> {
    bot.read()?;
    if bot.json {
        println!("{}", json!({ "ok": true, "errors": [] }));
    } else {
        println!("{}: ok", bot.file);
    }
    Ok(ExitCode::SUCCESS)
}

fn fmt(args: &file::Args, check: bool) -> Result<ExitCode, ExitCode> {
    let (bot, source) = args.read()?;
    let formatted = bot.to_text();
    let changed = formatted != source;
    if check {
        if args.json {
            println!("{}", json!({ "ok": !changed, "changed": changed }));
        } else if changed {
            println!("{}: not in canonical form", args.file);
        }
        return Ok(ExitCode::from(u8::from(changed)));
    }
    if args.file == "-" {
        // The bot is JSON already, with or without --json.
        print!("{formatted}");
        return Ok(ExitCode::SUCCESS);
    }
    if changed {
        std::fs::write(&args.file, &formatted).map_err(|e| {
            args.fail(
                "invalid_arguments",
                &format!("cannot write {}: {e}", args.file),
            )
        })?;
    }
    if args.json {
        println!("{}", json!({ "ok": true, "changed": changed }));
    }
    Ok(ExitCode::SUCCESS)
}
