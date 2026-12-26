//! Reading a bot's file, and reporting what is wrong with it.

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use rado_bot::{Bot, Checked, Flow, Problem};
use serde_json::{Value, json};

use crate::INVALID;

/// What a file can hold.
pub enum Document {
    Bot(Bot),
    /// A flow, checked together with its bots.
    Flow(Checked),
}

/// Which bot, and how to print the result.
#[derive(clap::Args)]
#[group(id = "bot")]
pub struct Args {
    /// The bot's or flow's file, or `-` for standard input.
    pub file: String,
    /// Print the result as JSON.
    #[arg(long)]
    pub json: bool,
    /// Whether standard output is for something else, so errors in JSON go to standard error.
    #[arg(skip)]
    pub errors_to_stderr: bool,
}

impl Args {
    /// Reads the bot, and returns it with its source. Prints what is wrong when it cannot, and
    /// returns the exit code.
    pub fn read(&self) -> Result<(Bot, String), ExitCode> {
        match self.read_any()? {
            (Document::Bot(bot), source) => Ok((bot, source)),
            (Document::Flow(_), _) => {
                let message = format!("{} is a flow, and this takes a bot", self.file);
                Err(self.fail("invalid_arguments", &message))
            }
        }
    }

    /// The same for a bot or a flow.
    pub fn read_any(&self) -> Result<(Document, String), ExitCode> {
        let source = self.source().map_err(|e| {
            self.fail(
                "invalid_arguments",
                &format!("cannot read {}: {e}", self.file),
            )
        })?;
        let read = if Flow::is_in(&source) {
            // One from standard input has its bots in the current folder.
            let folder = Path::new(&self.file).parent().unwrap_or(Path::new(""));
            Flow::parse(&source, &mut rado_run::bots_in(folder)).map(Document::Flow)
        } else {
            Bot::parse(&source).map(Document::Bot)
        };
        match read {
            Ok(document) => Ok((document, source)),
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
        self.print_errors(&[json!({ "code": code, "message": message })], || {
            eprintln!("error: {message}");
        });
        ExitCode::from(INVALID)
    }

    fn report(&self, problems: &[Problem]) {
        let errors: Vec<_> = problems.iter().map(Problem::to_json).collect();
        self.print_errors(&errors, || {
            for problem in problems {
                let (line, column) = problem.position.unwrap_or((1, 1));
                eprintln!("{}:{line}:{column}: {problem}", self.file);
            }
            let s = if problems.len() == 1 { "" } else { "s" };
            eprintln!("{} problem{s}", problems.len());
        });
    }

    /// Prints `errors` as JSON if asked for, and calls `for_people` otherwise.
    pub fn print_errors(&self, errors: &[Value], for_people: impl FnOnce()) {
        let json = json!({ "ok": false, "errors": errors });
        match (self.json, self.errors_to_stderr) {
            (false, _) => for_people(),
            (true, false) => crate::output::print(format_args!("{json}\n")),
            (true, true) => eprintln!("{json}"),
        }
    }
}

/// Prints an error, and returns the exit code for invalid arguments.
pub fn fail(json: bool, code: &str, message: &str) -> ExitCode {
    if json {
        let error = json!({ "code": code, "message": message });
        crate::output::print(format_args!(
            "{}\n",
            json!({ "ok": false, "errors": [error] })
        ));
    } else {
        eprintln!("error: {message}");
    }
    ExitCode::from(INVALID)
}
