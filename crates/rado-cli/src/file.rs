//! Reading a bot's file, and reporting what is wrong with it.

use std::io::Read;
use std::process::ExitCode;

use rado_bot::{Bot, Problem};
use serde_json::{Value, json};

use crate::INVALID;

/// Which bot, and how to print the result.
#[derive(clap::Args)]
pub struct Args {
    /// The bot's file, or `-` for standard input.
    pub file: String,
    /// Print the result as JSON.
    #[arg(long)]
    pub json: bool,
}

impl Args {
    /// Reads the bot, and returns it with its source. Prints what is wrong when it cannot, and
    /// returns the exit code.
    pub fn read(&self) -> Result<(Bot, String), ExitCode> {
        let source = self.source().map_err(|e| {
            self.fail(
                "invalid_arguments",
                &format!("cannot read {}: {e}", self.file),
            )
        })?;
        match Bot::parse(&source) {
            Ok(bot) => Ok((bot, source)),
            Err(problems) => {
                self.report(&problems);
                Err(ExitCode::from(INVALID))
            }
        }
    }

    fn source(&self) -> std::io::Result<String> {
        if self.file != "-" {
            return std::fs::read_to_string(&self.file);
        }
        let mut source = String::new();
        std::io::stdin().read_to_string(&mut source)?;
        Ok(source)
    }

    /// Prints an error that is not in the bot, and returns the exit code.
    pub fn fail(&self, code: &str, message: &str) -> ExitCode {
        fail(self.json, code, message)
    }

    fn report(&self, problems: &[Problem]) {
        if self.json {
            let errors: Vec<_> = problems.iter().map(to_json).collect();
            println!("{}", json!({ "ok": false, "errors": errors }));
            return;
        }
        for problem in problems {
            let (line, column) = problem.position.unwrap_or((1, 1));
            eprintln!("{}:{line}:{column}: {problem}", self.file);
        }
        let s = if problems.len() == 1 { "" } else { "s" };
        eprintln!("{} problem{s}", problems.len());
    }
}

/// Prints an error, and returns the exit code for invalid arguments.
pub fn fail(json: bool, code: &str, message: &str) -> ExitCode {
    if json {
        let error = json!({ "code": code, "message": message });
        println!("{}", json!({ "ok": false, "errors": [error] }));
    } else {
        eprintln!("error: {message}");
    }
    ExitCode::from(INVALID)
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
