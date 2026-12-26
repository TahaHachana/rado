//! `rado run` with a list of inputs (RUN-6).

use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use futures::StreamExt;
use rado_bot::Bot;
use rado_run::{Event, Manners, Plan, SharedBrowser, new_id};
use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::inputs::Entry;
use crate::output::Output;
use crate::run::{Args, Counter, FAILED, INTERRUPTED, Outcome, Report, Rows, interruptions};

/// Whether entries are to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Go {
    On,
    /// There are enough rows, or they cannot be written.
    Enough,
    Interrupted,
}

/// How all entries went.
#[derive(Default)]
struct Total {
    ran: usize,
    failed: usize,
    absorbed: usize,
    saved: usize,
    warnings: Vec<Value>,
    /// The last run with a trace.
    traced: Option<String>,
}

/// Runs the bot for each of the entries, which were checked, and returns the exit code.
pub async fn execute(
    args: &Args,
    bot: &Bot,
    source: &str,
    entries: Vec<Entry>,
    output: &mut Output,
) -> u8 {
    let started = Instant::now();
    let counter = Counter::new(args);
    let mut report = Report::new(&args.common, counter.clone());
    let batch = new_id().0;
    let count = entries.len();
    let browser = SharedBrowser::new(args.common.session(args.headed));
    let manners = Manners::default();
    let rows = Mutex::new(Rows::new(output, args.max_rows));
    let total = Mutex::new(Total::default());
    let (go, going) = watch::channel(Go::On);

    let run = async |number: usize, entry: Entry| {
        if *going.borrow() != Go::On {
            return;
        }
        let started = Instant::now();
        let plan = Plan::new(bot, &entry.inputs).expect("all entries were checked");
        let plan = plan.in_batch(&batch, number);
        let mut report = Report::new(&args.common, counter.clone());
        report.entry = Some(number);
        report.strict = args.strict;
        report.start_trace(&args.common, &plan, source);
        let mut stopped = going.clone();
        let mut stopped = std::pin::pin!(async move {
            let stopped = stopped.wait_for(|go| *go != Go::On).await;
            match stopped.is_ok_and(|go| *go == Go::Enough) {
                true => Outcome::Enough,
                false => Outcome::Interrupted,
            }
        });
        let session = tokio::select! {
            biased;
            outcome = &mut stopped => Err(outcome),
            session = browser.session(&plan) => session.map_err(Outcome::Failed),
        };
        let mut outcome = match session {
            Err(outcome) => outcome,
            Ok(session) => {
                if number == 0 {
                    report.warn_of(&args.common, &plan, &session);
                }
                let mut options = args.common.options(&report);
                options.manners = manners.clone();
                let mut on_event = |event: Event<'_>| {
                    let next = report.hear(&event, &rows);
                    if rows.lock().unwrap().is_full() {
                        let _ = go.send_if_modified(|go| {
                            let is_first = *go == Go::On;
                            if is_first {
                                *go = Go::Enough;
                            }
                            is_first
                        });
                    }
                    next
                };
                let outcome = tokio::select! {
                    biased;
                    // The entry that has the last row ends by itself.
                    summary = plan.run(session.page(), &options, &mut on_event) => {
                        Outcome::Ended(summary)
                    }
                    outcome = &mut stopped => outcome,
                };
                session.close().await;
                outcome
            }
        };
        if let Some(error) = report.write_error.take() {
            outcome = Outcome::NotWritten(error);
        }
        let has_trace = report.has_trace();
        let code = report.end(plan.id(), started, outcome);
        let mut total = total.lock().unwrap();
        total.ran += 1;
        total.failed += usize::from(code == FAILED);
        total.absorbed += report.absorbed;
        total.saved += report.saved;
        total.warnings.append(&mut report.warnings);
        if has_trace {
            total.traced = Some(plan.id().to_owned());
        }
    };
    let entries = futures::stream::iter(entries.into_iter().enumerate());
    let entries = entries.for_each_concurrent(usize::from(args.parallel), |(number, entry)| {
        run(number, entry)
    });
    let mut interruptions = interruptions();
    {
        let mut entries = std::pin::pin!(async {
            entries.await;
            browser.close().await;
        });
        loop {
            tokio::select! {
                biased;
                _ = interruptions.recv() => {
                    // Asked again, it does not wait for the browser.
                    if go.send_replace(Go::Interrupted) == Go::Interrupted {
                        break;
                    }
                }
                () = &mut entries => break,
            }
        }
    }

    let total = total.into_inner().unwrap();
    if let Some(id) = &total.traced {
        rado_run::delete_old_runs(Path::new(""), id, args.common.keep());
    }
    let is_interrupted = *going.borrow() == Go::Interrupted;
    let code = match total.failed {
        _ if is_interrupted => INTERRUPTED,
        0 => 0,
        _ => FAILED,
    };
    let left = count - total.ran;
    let seconds = started.elapsed().as_secs_f64();
    let rows = counter.rows();
    if args.common.bot.json {
        let mut summary = json!({
            "event": "summary",
            "ok": code == 0,
            "batch": batch,
            "entries": { "total": count, "failed": total.failed, "left": left },
            "rows": rows,
            "absorbed": total.absorbed,
            "seconds": (seconds * 1000.0).round() / 1000.0,
        });
        if total.saved > 0 {
            let folder = args.common.files.to_string_lossy();
            summary["files"] = json!({ "saved": total.saved, "folder": folder });
        }
        if !total.warnings.is_empty() {
            summary["warnings"] = total.warnings.into();
        }
        if is_interrupted {
            summary["interrupted"] = true.into();
        }
        report.line(&summary.to_string());
        return code;
    }
    let mut parts = vec![match count {
        1 => "1 entry".to_owned(),
        n => format!("{n} entries"),
    }];
    if total.failed > 0 {
        parts.push(format!("{} failed", total.failed));
    }
    if left > 0 {
        parts.push(format!("{left} not run"));
    }
    parts.push(crate::run::rows(rows));
    parts.extend(crate::run::passed_over(total.absorbed));
    let how = match is_interrupted {
        true => "interrupted after ",
        false => "",
    };
    report.line(&format!("{how}{} in {seconds:.1} s", parts.join(", ")));
    if total.saved > 0 {
        report.line(&crate::run::files(total.saved, &args.common.files));
    }
    if total.failed > 0 && total.traced.is_some() {
        report.line("`rado trace --list` shows how each entry went");
    }
    code
}

/// Checks all entries, and prints what is wrong with them.
pub fn check(args: &Args, bot: &Bot, entries: &mut [Entry]) -> Result<(), std::process::ExitCode> {
    /// More would only hide the first.
    const SHOWN: usize = 20;
    let mut errors = Vec::new();
    for (number, entry) in entries.iter_mut().enumerate() {
        let mut found = |message: String, mut json: Map<String, Value>| {
            let message = format!("{}: {message}", entry.place);
            json.insert("message".into(), message.into());
            json.insert("entry".into(), number.into());
            errors.push(Value::from(json));
        };
        match args
            .common
            .complete(&bot.inputs, std::mem::take(&mut entry.inputs))
        {
            Err(message) => {
                let code = [("code".to_owned(), "invalid_arguments".into())];
                found(message, code.into_iter().collect());
            }
            Ok(inputs) => {
                for error in Plan::new(bot, &inputs).err().into_iter().flatten() {
                    let json = error.to_json().as_object().cloned().unwrap_or_default();
                    let message = json["message"].as_str().unwrap_or_default().to_owned();
                    found(message, json);
                }
                entry.inputs = inputs;
            }
        }
        if errors.len() >= SHOWN {
            break;
        }
    }
    if errors.is_empty() {
        return Ok(());
    }
    args.common.bot.print_errors(&errors, || {
        for error in &errors {
            eprintln!("error: {}", error["message"].as_str().unwrap_or_default());
        }
    });
    Err(crate::INVALID.into())
}
