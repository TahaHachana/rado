//! `rado check`: reports everything wrong with a bot.

use std::io::Read;
use std::process::ExitCode;

use rado_bot::{Bot, Problem};
use serde_json::{Value, json};

use crate::INVALID;

#[derive(clap::Args)]
pub struct Args {
    /// The bot's file, or `-` for standard input.
    file: String,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub fn run(args: &Args) -> ExitCode {
    let source = match read(&args.file) {
        Ok(source) => source,
        Err(e) => {
            let message = format!("cannot read {}: {e}", args.file);
            if args.json {
                let error = json!({ "code": "invalid_arguments", "message": message });
                println!("{}", json!({ "ok": false, "errors": [error] }));
            } else {
                eprintln!("error: {message}");
            }
            return ExitCode::from(INVALID);
        }
    };
    let problems = Bot::parse(&source).err().unwrap_or_default();
    if args.json {
        let errors: Vec<_> = problems.iter().map(to_json).collect();
        println!("{}", json!({ "ok": problems.is_empty(), "errors": errors }));
    } else if problems.is_empty() {
        println!("{}: ok", args.file);
    } else {
        for problem in &problems {
            let (line, column) = problem.position.unwrap_or((1, 1));
            println!("{}:{line}:{column}: {problem}", args.file);
        }
        let s = if problems.len() == 1 { "" } else { "s" };
        println!("{} problem{s}", problems.len());
    }
    if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(INVALID)
    }
}

fn read(file: &str) -> std::io::Result<String> {
    if file != "-" {
        return std::fs::read_to_string(file);
    }
    let mut source = String::new();
    std::io::stdin().read_to_string(&mut source)?;
    Ok(source)
}

/// A problem in the form all errors have (ERR-1).
fn to_json(problem: &Problem) -> Value {
    let mut error = json!({
        "code": "invalid_bot",
        "message": problem.message,
        "path": problem.path,
    });
    if let Some((line, column)) = problem.position {
        error["line"] = line.into();
        error["column"] = column.into();
    }
    if let Some(suggestion) = &problem.suggestion {
        error["suggestion"] = suggestion.as_str().into();
    }
    error
}
