//! Runs flows in the background (AGT-10).

use std::path::{Path, PathBuf};
use std::time::Instant;

use rado_bot::{Checked, Flow, Problem, Type};
use rado_run::{Capture, FILES, FlowEvent, FlowPlan, Next, Options, StageCount, bots_in};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use crate::runs::{Active, Job, KEEP, Started, inputs};

/// Reads a flow whose bots are in `folder`. One of them cannot be a file with logins.
pub fn parse(source: &str, folder: &Path) -> Result<Checked, Vec<Problem>> {
    let mut load = bots_in(folder);
    let mut load = |path: &str| {
        let text = load(path)?;
        match rado_run::is_session(&text) {
            true => Err("it has logins, which are not shown".to_owned()),
            false => Ok(text),
        }
    };
    Flow::parse(source, &mut load)
}

/// Runs a flow to its end. Tells its id once it is sure to have a trace.
pub async fn execute(job: Job, folder: PathBuf, active: Active, started: oneshot::Sender<Started>) {
    let _done = active.done.drop_guard();
    let checked = match parse(&job.source, &job.folder) {
        Ok(checked) => checked,
        Err(problems) => return drop(started.send(Err(problems.into()))),
    };
    let options = Options {
        files: Some(folder.join(FILES)),
        session: job.session.clone(),
        ..Default::default()
    };
    let plan = inputs(&checked.flow.inputs, &job.inputs, &folder).and_then(|inputs| {
        for (name, input) in &checked.flow.inputs {
            let file = inputs.get(name).and_then(Value::as_str).map(Path::new);
            let file = file.filter(|_| input.r#type == Type::File);
            // It would be read, and shown.
            if file.is_some_and(|file| matches!(rado_run::read_session(file), Ok(Some(_)))) {
                return Err(
                    format!("input {name}: this file has logins, which are not shown").into(),
                );
            }
        }
        let store = job.store.as_deref();
        let session = Default::default();
        Ok(FlowPlan::new(&checked, &inputs, session, options, store)?)
    });
    let mut plan = match plan {
        Ok(plan) => plan,
        Err(failure) => return drop(started.send(Err(failure))),
    };
    plan.tell_all_rows();
    let file = job.file.as_deref();
    let trace = plan.trace(&folder, &job.source, file, &job.folder, Capture::Errors);
    let trace = match trace {
        Ok(trace) => trace,
        Err(e) => {
            let message = format!("cannot keep the run: {e}");
            return drop(started.send(Err(message.into())));
        }
    };
    // Nobody may wait for it any more.
    if started.send(Ok((plan.id().to_owned(), None))).is_err() {
        active.stop.cancel();
    }

    let since = Instant::now();
    let (mut rows, mut saved, mut absorbed) = (0, 0, 0);
    let mut warnings: Vec<_> = plan.warnings.iter().cloned().map(Value::from).collect();
    let mut on_event = |event: FlowEvent<'_>| {
        trace.flow_event(&event);
        match event {
            FlowEvent::Row { .. } => rows += 1,
            FlowEvent::Absorbed(_) => absorbed += 1,
            FlowEvent::Warning(message) => warnings.push(message.into()),
            FlowEvent::Saved => saved += 1,
            _ => {}
        }
        match job.max_rows.is_some_and(|max| rows >= max) {
            true => Next::Break(()),
            false => Next::Continue(()),
        }
    };
    let ended = tokio::select! {
        biased;
        () = active.stop.cancelled() => None,
        ended = plan.run(&mut on_event) => Some(ended),
    };
    let mut error = ended.as_ref().and_then(|ended| ended.error.clone());
    if let Err(e) = plan.save() {
        match error {
            Some(_) => warnings.push(e.to_string().into()),
            None => error = Some(e),
        }
    }
    let stages: Vec<_> = plan.counts().iter().map(StageCount::to_json).collect();
    plan.close().await;

    let mut summary = Map::new();
    let is_ok = ended.is_some() && error.is_none();
    summary.insert("ok".into(), is_ok.into());
    summary.insert("rows".into(), rows.into());
    summary.insert("absorbed".into(), absorbed.into());
    summary.insert("stages".into(), stages.into());
    let seconds = since.elapsed().as_millis() as f64 / 1000.0;
    summary.insert("seconds".into(), seconds.into());
    if saved > 0 {
        let folder = Path::new(FILES).join(plan.id());
        let files = json!({ "saved": saved, "folder": folder.to_string_lossy() });
        summary.insert("files".into(), files);
    }
    if !warnings.is_empty() {
        summary.insert("warnings".into(), warnings.into());
    }
    let mut bots = checked.bots.values().map(|(bot, _)| bot);
    if job.session.is_none() && bots.any(rado_run::needs_session) {
        let message = "not kept, since there was no `session_file`";
        summary.insert("login".into(), message.into());
    }
    if ended.is_none() {
        summary.insert("interrupted".into(), true.into());
    }
    if let Some(error) = error {
        summary.insert("error".into(), error.to_json());
    }
    // Without its end it is told as a run that did not end properly.
    let _ = trace.end(&summary, KEEP);
}
