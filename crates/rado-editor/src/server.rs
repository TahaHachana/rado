//! Serves the editor's page, and talks with it (SAF-4).

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State as Shared};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{StatusCode, Uri};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rado_cdp::FilePayload;
use rado_run::{FlowHistory, SessionOptions};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::ask::MOST;
use crate::bots;
use crate::past::{self, Past};
use crate::run::Wanted;
use crate::state::{Failure, State, Tab};

/// How many pictures may be on their way to a tab. A slow one gets fewer, rather than old ones.
const AHEAD: usize = 2;

/// The name of the messages' form, for the WebSocket.
const PROTOCOL: &str = "rado";

/// Who may use the editor.
#[derive(Debug, Clone)]
pub struct Access {
    port: u16,
    token: String,
}

impl Access {
    pub fn new(port: u16) -> Result<Self, String> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|e| format!("there are no random numbers: {e}"))?;
        let token = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(Self { port, token })
    }

    /// Browsers send what is after the `#` to nobody.
    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}/#{}", self.port, self.token)
    }

    /// Whether a request is for the editor, and not from the page of another site. A site can have
    /// a name that leads here, so the `Host` counts too.
    fn is_ours(&self, headers: &HeaderMap) -> bool {
        let host = format!("127.0.0.1:{}", self.port);
        let origin = format!("http://{host}");
        let is = |name: HeaderName, expected: &str| {
            let mut values = headers.get_all(name).iter();
            values
                .next()
                .map(|first| first == expected && values.next().is_none())
        };
        is(header::HOST, &host) == Some(true) && is(header::ORIGIN, &origin) != Some(false)
    }

    /// Whether a WebSocket has the token. It comes as a protocol, since pages can set no other
    /// header.
    fn has_token(&self, headers: &HeaderMap) -> bool {
        let protocols = headers.get(header::SEC_WEBSOCKET_PROTOCOL);
        let protocols = protocols.and_then(|value| value.to_str().ok());
        let mut protocols = protocols.unwrap_or_default().split(',').map(str::trim);
        protocols.any(|protocol| {
            // The time this takes says nothing about the token.
            let pairs = protocol.bytes().zip(self.token.bytes());
            protocol.len() == self.token.len() && pairs.fold(0, |all, (a, b)| all | (a ^ b)) == 0
        })
    }
}

type Served = Shared<Editor>;

#[derive(Clone)]
struct Editor {
    access: Arc<Access>,
    state: Arc<State>,
    /// Where runs are kept.
    folder: Arc<Path>,
    past: Past,
    /// How browsers are started.
    browser: Arc<SessionOptions>,
    /// The rows after stages that were worked out last.
    made: bots::MadeLast,
}

pub fn router(
    access: Access,
    state: Arc<State>,
    folder: &Path,
    browser: &SessionOptions,
) -> Router {
    let shared = Editor {
        access: Arc::new(access),
        state,
        folder: folder.into(),
        past: Past::default(),
        browser: Arc::new(browser.clone()),
        made: bots::MadeLast::default(),
    };
    Router::new()
        .route("/socket", get(socket))
        .fallback(file)
        .layer(from_fn_with_state(shared.clone(), guard))
        .with_state(shared)
}

/// Refuses requests that are not for the editor, and restricts what its page can do.
async fn guard(Shared(Editor { access, .. }): Served, request: Request, next: Next) -> Response {
    let mut response = match access.is_ours(request.headers()) {
        true => next.run(request).await,
        false => StatusCode::FORBIDDEN.into_response(),
    };
    let policy = format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src blob:; connect-src ws://127.0.0.1:{}; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        access.port
    );
    let policy = HeaderValue::from_str(&policy).expect("it is ASCII");
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
        (
            HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ),
        (
            HeaderName::from_static("cross-origin-resource-policy"),
            "same-origin",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

/// The files of the page. They are the same for every bot.
async fn file(uri: Uri) -> Response {
    let (kind, text) = match uri.path() {
        "/" => ("text/html", include_str!("../page/index.html")),
        "/editor.js" => ("text/javascript", include_str!("../page/editor.js")),
        "/model.js" => ("text/javascript", include_str!("../page/model.js")),
        "/after.js" => ("text/javascript", include_str!("../page/after.js")),
        "/cells.js" => ("text/javascript", include_str!("../page/cells.js")),
        "/fields.js" => ("text/javascript", include_str!("../page/fields.js")),
        "/make.js" => ("text/javascript", include_str!("../page/make.js")),
        "/merge.js" => ("text/javascript", include_str!("../page/merge.js")),
        "/pick.js" => ("text/javascript", include_str!("../page/pick.js")),
        "/past.js" => ("text/javascript", include_str!("../page/past.js")),
        "/run.js" => ("text/javascript", include_str!("../page/run.js")),
        "/form.js" => ("text/javascript", include_str!("../page/form.js")),
        "/beside.js" => ("text/javascript", include_str!("../page/beside.js")),
        "/ask.js" => ("text/javascript", include_str!("../page/ask.js")),
        "/site.js" => ("text/javascript", include_str!("../page/site.js")),
        "/icons.js" => ("text/javascript", include_str!("../page/icons.js")),
        "/list-drag.js" => ("text/javascript", include_str!("../page/list-drag.js")),
        "/menu.js" => ("text/javascript", include_str!("../page/menu.js")),
        "/tabs.js" => ("text/javascript", include_str!("../page/tabs.js")),
        "/split.js" => ("text/javascript", include_str!("../page/split.js")),
        "/graph.js" => ("text/javascript", include_str!("../page/graph.js")),
        "/tree.js" => ("text/javascript", include_str!("../page/tree.js")),
        "/editor.css" => ("text/css", include_str!("../page/editor.css")),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let kind = format!("{kind}; charset=utf-8");
    ([(header::CONTENT_TYPE, kind)], text).into_response()
}

async fn socket(Shared(editor): Served, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    if !editor.access.has_token(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    upgrade
        .protocols([PROTOCOL])
        .on_upgrade(move |socket| async move {
            // Most of the time an error says that the tab was closed.
            let _ = talk(socket, &editor).await;
        })
}

/// Tells a tab everything, then what changes, and does what it asks for.
async fn talk(mut socket: WebSocket, editor: &Editor) -> Result<(), axum::Error> {
    let state = &editor.state;
    let tab = Arc::new(state.tab());
    let mut told = state.listen();
    // Commands can wait for the page, while the tab hears of other things.
    let (answers, mut answered) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mut pictures = state.site.pictures();
    let mut ahead = 0;
    let mut uploads = Uploads::default();
    socket.send(Message::text(state.message())).await?;
    loop {
        let message = tokio::select! {
            () = state.ended() => return Ok(()),
            message = told.recv() => match message {
                Ok(told) if told.but == Some(tab.id) => continue,
                Ok(told) => told.message.to_string(),
                Err(RecvError::Lagged(_)) => state.message(),
                Err(RecvError::Closed) => return Ok(()),
            },
            Some(answer) = answered.recv() => answer,
            Ok(()) = pictures.changed(), if ahead < AHEAD => {
                let picture = pictures.borrow_and_update().clone();
                if let Some(picture) = picture {
                    ahead += 1;
                    socket.send(Message::Binary(picture)).await?;
                }
                continue;
            }
            asked = socket.recv() => match asked {
                Some(Ok(Message::Text(text))) => match request(&text) {
                    Ok(Some(request)) if request["method"] == "answer" => {
                        let files = std::mem::take(&mut uploads).done();
                        let (editor, answers) = (editor.clone(), answers.clone());
                        tokio::spawn(async move {
                            let questions = &editor.state.site.questions;
                            let done = questions.answer(&request["params"], files).await;
                            let _ = answers.send(answer(&request["id"], done));
                        });
                        continue;
                    }
                    Ok(Some(request)) if waits_for_page(&request) => {
                        let (editor, answers) = (editor.clone(), answers.clone());
                        let is_typed = request["method"] == "copy" || request["method"] == "paste";
                        let mut turn = is_typed.then(|| state.site.take_turn());
                        tokio::spawn(async move {
                            if let Some(turn) = &mut turn {
                                turn.comes().await;
                            }
                            let done = with_page(&editor.state, &request).await;
                            let _ = answers.send(answer(&request["id"], done));
                        });
                        continue;
                    }
                    Ok(Some(request)) if is_about_runs(&request) => {
                        let (editor, answers) = (editor.clone(), answers.clone());
                        // It reads files, which can be large.
                        tokio::task::spawn_blocking(move || {
                            let done = look_back(&editor, &request);
                            let _ = answers.send(answer(&request["id"], done));
                        });
                        continue;
                    }
                    Ok(Some(request)) => answer(&request["id"], act(editor, &tab, &request)),
                    Ok(None) => {
                        // These are many, and there is nothing to answer.
                        match told_by(&text) {
                            Some(Told::Shown) => ahead = ahead.saturating_sub(1),
                            Some(Told::Act(act)) => state.site.act(&act),
                            Some(Told::File(name)) => uploads.start(name),
                            None => {}
                        }
                        continue;
                    }
                    Err(answer) => answer,
                },
                Some(Ok(Message::Binary(part))) => {
                    uploads.add(&part);
                    continue;
                }
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(e),
                None => return Ok(()),
            },
        };
        socket.send(Message::text(message)).await?;
    }
}

/// What a tab tells without asking for an answer.
enum Told {
    /// It shows a picture that it got.
    Shown,
    /// The person did something in the page (EDT-11).
    Act(Value),
    /// The parts of a file with this name come next, and then the answer that they are for.
    File(String),
}

/// Files on their way to the site. They are kept in memory until it gets them.
#[derive(Default)]
struct Uploads {
    files: Vec<FilePayload>,
    size: usize,
}

impl Uploads {
    fn start(&mut self, name: String) {
        self.files.push(FilePayload::new(name, Vec::new()));
    }

    fn add(&mut self, part: &[u8]) {
        self.size += part.len();
        match self.files.last_mut() {
            Some(file) if self.size <= MOST => file.contents.extend_from_slice(part),
            _ => {}
        }
    }

    fn done(self) -> Result<Vec<FilePayload>, String> {
        match self.size <= MOST {
            true => Ok(self.files),
            false => Err("files of more than 100 MB cannot be given at once".into()),
        }
    }
}

fn told_by(text: &str) -> Option<Told> {
    let mut told: Value = serde_json::from_str(text).ok()?;
    match told["method"].as_str()? {
        "shown" => Some(Told::Shown),
        "act" => Some(Told::Act(told["params"].take())),
        "file" => Some(Told::File(told["params"]["name"].as_str()?.to_owned())),
        _ => None,
    }
}

fn waits_for_page(request: &Value) -> bool {
    let methods = ["command", "browse", "copy", "paste"];
    methods.iter().any(|method| request["method"] == *method)
}

async fn with_page(state: &State, request: &Value) -> Result<Value, Failure> {
    let params = &request["params"];
    match request["method"].as_str().unwrap_or_default() {
        "browse" => state.site.browse(params).await,
        "copy" => state.site.copy(params).await,
        "paste" => state.site.paste(params).await,
        _ => {
            let name = params["name"].as_str().unwrap_or_default();
            state.command(name, &params["params"]).await
        }
    }
}

fn is_about_runs(request: &Value) -> bool {
    let methods = [
        "runs",
        "steps",
        "event",
        "rows",
        "rowsFile",
        "origin",
        "did",
        "saved",
        "samples",
        "after",
        "flowOrigin",
    ];
    methods.iter().any(|method| request["method"] == *method)
}

fn look_back(editor: &Editor, request: &Value) -> Result<Value, Failure> {
    let params = &request["params"];
    let method = request["method"].as_str().unwrap_or_default();
    if method == "origin" {
        let id = params["run"].as_str().unwrap_or_default();
        let history = editor.past.open(&editor.folder, id)?;
        let row = params["row"].as_u64().unwrap_or_default();
        let field = params["field"].as_str().unwrap_or_default();
        return editor.state.origin(&history, row, field);
    }
    if method == "rowsFile" {
        let given = |name: &str| params[name].as_str().unwrap_or_default();
        let id = given("run");
        let least = editor.state.rows_of(id);
        return past::rows_file(&editor.folder, id, given("format"), least);
    }
    if method == "saved" {
        let path = params["path"].as_str().unwrap_or_default();
        return editor.state.saved(&editor.folder, path);
    }
    let file = editor.state.file();
    if method == "samples" {
        return Ok(bots::samples(&editor.folder, &file));
    }
    if method == "after" {
        let stage = params["stage"].as_str().unwrap_or_default();
        let flow = editor.state.flow_and_source();
        let flow = flow.map(|(flow, _)| flow);
        let given = editor.state.now().kept.values.clone();
        let after = bots::after(
            &editor.folder,
            &file,
            flow.as_deref(),
            &given,
            stage,
            &editor.browser,
            &editor.made,
        );
        // This is a thread for what takes time.
        return Ok(tokio::runtime::Handle::current().block_on(after));
    }
    if method == "flowOrigin" {
        let run = Past::folder_of(&editor.folder, params["run"].as_str().unwrap_or_default())?;
        let row = params["row"].as_u64().unwrap_or_default();
        let field = params["field"].as_str().unwrap_or_default();
        let open = |run: &str, row: u64, field: &str| {
            let history = editor.past.open(&editor.folder, run)?;
            editor.state.origin(&history, row, field)
        };
        let stage = params["stage"].as_str();
        let run = match (params["made"].as_u64(), stage) {
            (Some(made), _) => editor.made.get(made)?.history()?,
            (None, Some(_)) => FlowHistory::read_stages(run)?,
            (None, None) => FlowHistory::read(run)?,
        };
        return bots::origins(&run, stage, row, field, open);
    }
    editor.past.answer(&editor.folder, &file, method, params)
}

/// Reads a JSON-RPC request, as `rado debug --json` does (DBG-6). There is none in a notification.
fn request(text: &str) -> Result<Option<Value>, String> {
    match serde_json::from_str::<Value>(text) {
        Ok(request) if request.get("id").is_some() => Ok(Some(request)),
        Ok(_) => Ok(None),
        Err(_) => Err(error(&Value::Null, -32700, "not valid JSON")),
    }
}

fn error(id: &Value, code: i32, message: &str) -> String {
    let error = json!({ "code": code, "message": message });
    json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string()
}

fn answer(id: &Value, done: Result<Value, Failure>) -> String {
    match done {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string(),
        Err(Failure::Other(message)) => error(id, 1, &message),
        Err(Failure::Outdated) => error(id, 2, "the bot was changed elsewhere"),
    }
}

/// Does what a tab asks for, but for commands of the debugger.
fn act(editor: &Editor, tab: &Tab<'_>, request: &Value) -> Result<Value, Failure> {
    let state = &editor.state;
    let params = &request["params"];
    let given = |name: &str| params[name].as_str().unwrap_or_default();
    match request["method"].as_str().unwrap_or_default() {
        "create" => {
            match given("kind") {
                "flow" => state.create_flow(given("name"))?,
                _ => state.create(given("name"), given("url"))?,
            }
            Ok(json!({}))
        }
        "change" => {
            let version = params["version"].as_u64().unwrap_or_default();
            let replaces = params["replace"] == true;
            state.change(tab, &params["bot"], version, replaces)
        }
        "bots" => Ok(state.bots()),
        "inputFiles" => Ok(state.files()),
        "store" => state.set_store(given("file")),
        "emptyStore" => state.empty_store(),
        "newBot" => Ok(state.create_bot(given("name"), given("url"), given("from"))?),
        "openBot" => {
            let run = params["run"].as_str();
            let run = run.map(|run| Past::folder_of(&editor.folder, run));
            state.open_bot(
                &editor.folder,
                &params["flow"],
                given("stage"),
                given("bot"),
                params["row"].as_u64(),
                run.transpose()?.as_deref(),
            )?;
            Ok(json!({}))
        }
        "back" => {
            state.leave_bot()?;
            Ok(json!({}))
        }
        "row" => state.choose_row(params["row"].as_u64().unwrap_or_default() as usize),
        "openWindow" => {
            state.want(Wanted::Window);
            Ok(json!({}))
        }
        "move" => {
            let to_window = params["window"] == true;
            state.want(Wanted::Move { to_window });
            Ok(json!({}))
        }
        "run" => state.start(params),
        "value" => state.set_value(given("name"), &params["value"]),
        "session" => state.set_session(given("file")),
        other => Err(Failure::Other(format!("there is no method {other:?}"))),
    }
}
