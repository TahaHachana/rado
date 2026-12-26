//! `rado run` with a flow (FLW-17).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use rado_bot::{Checked, Type};
use rado_run::{FlowEvent, FlowPlan, Next, StageCount};

use crate::inputs::Given;
use crate::output::Output;
use crate::run::{Args, Counter, Outcome, Report, Rows, interruptions};

pub fn run(args: &Args, checked: &Checked, source: &str) -> Result<ExitCode, ExitCode> {
    let common = &args.common;
    let flow = &checked.flow;
    if args.parallel > 1 {
        let message = "--parallel is for a bot with a list of inputs; in a flow, a stage `bot` \
                       says how many go at the same time with \"parallel\"";
        return Err(common.invalid(message));
    }
    let inputs = match common.given(&flow.inputs)? {
        Given::One(inputs) => inputs,
        Given::Many(_) => {
            let message = "a flow runs once, so it takes no list of inputs; its first stage can \
                           be a `read`, which gives the rows of such a file";
            return Err(common.invalid(message));
        }
    };
    let inputs = common.complete(&flow.inputs, inputs);
    let inputs = inputs.map_err(|message| common.invalid(&message))?;
    let session = common.session(args.headed);
    let options = common.options(&Report::new(common, Counter::hidden()));
    let plan = FlowPlan::new(checked, &inputs, session, options, args.store.as_deref());
    let mut plan = plan.map_err(|e| common.cannot_run(&e))?;

    let folder = folder(args);
    let bots = checked.bots.keys().map(|bot| folder.join(bot));
    let files = flow.inputs.iter().filter(|(_, i)| i.r#type == Type::File);
    let files = files.filter_map(|(name, _)| inputs.get(name)?.as_str().map(PathBuf::from));
    let read: Vec<_> = bots.chain(files).chain(args.store.clone()).collect();
    let output = args.output(&flow.output, &read);
    let mut output = output.map_err(|message| common.invalid(&message))?;
    common.block_on(execute(args, checked, source, &mut plan, &mut output))
}

/// The folder of the flow, where its bots are.
fn folder(args: &Args) -> &Path {
    let folder = Path::new(&args.common.bot.file).parent();
    folder.unwrap_or(Path::new(""))
}

/// Runs the flow, and returns the exit code.
async fn execute(
    args: &Args,
    checked: &Checked,
    source: &str,
    plan: &mut FlowPlan<'_>,
    output: &mut Output,
) -> u8 {
    let started = Instant::now();
    let counter = Counter::new(args);
    let mut report = Report::new(&args.common, counter.clone());
    report.strict = args.strict;
    report.start_flow_trace(&args.common, plan, source, folder(args));
    report.warn_of_secrets(&args.common, &checked.flow.inputs);
    if args
        .common
        .lacks_session(checked.bots.values().map(|(bot, _)| bot))
    {
        report.warn_of_session();
    }
    for warning in &plan.warnings {
        report.warning(warning);
    }
    let mut rows = Rows::new(output, args.max_rows);
    let mut on_event = |event: FlowEvent<'_>| {
        if let Some(trace) = &report.trace {
            trace.flow_event(&event);
        }
        match event {
            FlowEvent::Row { row, .. } => return report.write(row, &mut rows),
            FlowEvent::Absorbed(error) => report.absorbed(error),
            FlowEvent::Warning(message) => report.warning(message),
            FlowEvent::Ran(_) | FlowEvent::Passed { .. } => {}
            FlowEvent::Saved => report.saved += 1,
            FlowEvent::Progress(stages) => counter.show(&progress(stages)),
        }
        Next::Continue(())
    };
    let mut interruptions = interruptions();
    let mut outcome = tokio::select! {
        biased;
        _ = interruptions.recv() => Outcome::Interrupted,
        summary = plan.run(&mut on_event) => Outcome::Ended(summary),
    };
    if let Some(error) = report.write_error.take() {
        outcome = Outcome::NotWritten(error);
    }
    // Not after the browser is closed, which may take long enough to be interrupted again.
    if let Err(error) = plan.save() {
        match &mut outcome {
            Outcome::Ended(summary) if summary.error.is_none() => summary.error = Some(error),
            _ => report.warning(&error.to_string()),
        }
    }
    report.stages = plan.counts();
    tokio::select! {
        biased;
        // Asked again, it does not wait for the browser.
        _ = interruptions.recv() => {}
        () = plan.close() => {}
    }
    report.end(plan.id(), started, outcome)
}

/// How far a flow is, on one line.
fn progress(stages: &[StageCount]) -> String {
    /// A line that is too long would be left on the screen.
    const WIDTH: usize = 78;
    let stages = stages.iter().map(|s| format!("{} {}", s.stage, s.went));
    let mut line = stages.collect::<Vec<_>>().join(" > ");
    if let Some((at, _)) = line.char_indices().nth(WIDTH) {
        line.truncate(at);
    }
    line
}

/// How many rows each stage had, a line for each.
pub fn table(stages: &[StageCount]) -> Vec<String> {
    let width = |texts: &mut dyn Iterator<Item = usize>| texts.max().unwrap_or(0);
    let came = |stage: &StageCount| stage.came.map_or(String::new(), |came| came.to_string());
    let names = width(&mut stages.iter().map(|s| s.stage.chars().count()));
    let ins = width(&mut stages.iter().map(|s| came(s).len()));
    let outs = width(&mut stages.iter().map(|s| s.went.to_string().len()));
    let line = |stage: &StageCount| {
        let dropped = match stage.dropped {
            0 => String::new(),
            dropped => format!(", {dropped} dropped after errors"),
        };
        format!(
            "  {:names$}  {:>ins$} -> {:>outs$}{dropped}",
            stage.stage,
            came(stage),
            stage.went
        )
    };
    stages.iter().map(line).collect()
}
