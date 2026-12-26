//! `rado edit`: the editor (EDT-1).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use rado_editor::Editor;
use rado_run::SessionOptions;

use crate::output::print;
use crate::run::interruptions;
use crate::{INVALID, file};

#[derive(clap::Args)]
pub struct Args {
    /// The bot's or flow's file. If there is none, the editor asks which to start.
    file: String,
    /// Only print the editor's address, and do not open it.
    #[arg(long)]
    no_open: bool,
    /// Show the site in a Chrome window of its own, rather than in the editor.
    #[arg(long, conflicts_with = "connect")]
    window: bool,
    // What it does without `--window` anyway. It was needed before.
    #[arg(long, hide = true, conflicts_with_all = ["connect", "window"])]
    headless: bool,
    /// Join a running browser, such as http://127.0.0.1:9222, and share its logins.
    #[arg(long, value_name = "URL", conflicts_with = "profile")]
    connect: Option<String>,
    /// Use this Chrome profile directory, and keep its logins.
    #[arg(long, value_name = "DIR")]
    profile: Option<PathBuf>,
    /// How many seconds after its last tab was closed the editor ends.
    #[arg(long, value_name = "SECONDS", default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..))]
    idle: u64,
}

pub fn run(args: Args) -> Result<ExitCode, ExitCode> {
    let fail = |message: &str| file::fail(false, "invalid_arguments", message);
    let path = PathBuf::from(&args.file);
    if args.file == "-" {
        return Err(fail("the editor needs a file that it can write"));
    }
    let document = match path.try_exists() {
        Ok(false) => None,
        _ => {
            let file = file::Args {
                file: args.file.clone(),
                json: false,
                errors_to_stderr: true,
            };
            Some(file.read_any()?)
        }
    };
    let runtime = tokio::runtime::Runtime::new()
        .map_err(|e| fail(&format!("cannot start the runtime: {e}")))?;
    let served = runtime.block_on(async {
        // From the start, so that no browser is left behind.
        let mut interruptions = interruptions();
        let editor = Editor::new(path, document).await?;
        let address = editor.address();
        print(format_args!(
            "The editor is at {address}\nIt ends with Ctrl-C, or {} seconds after its last tab was closed.\n",
            args.idle
        ));
        if !args.no_open && !open(&address) {
            eprintln!("There is no browser to open it with. Open the address yourself.");
        }
        let browser = SessionOptions {
            headed: args.window,
            connect: args.connect,
            profile: args.profile,
            ..Default::default()
        };
        let stop = async move {
            interruptions.recv().await;
        };
        editor
            .serve(Path::new("."), &browser, Duration::from_secs(args.idle), stop)
            .await
    });
    runtime.shutdown_background();
    match served {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(message) => {
            eprintln!("error: {message}");
            Err(ExitCode::from(INVALID))
        }
    }
}

/// Opens an address in the default browser. Returns whether there is a way to.
fn open(address: &str) -> bool {
    let (program, args): (_, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let mut command = std::process::Command::new(program);
    command.args(args).arg(address);
    let quiet = std::process::Stdio::null;
    command.stdin(quiet()).stdout(quiet()).stderr(quiet());
    command.spawn().is_ok()
}
