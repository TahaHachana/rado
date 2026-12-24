//! Serves the editor's page, and talks with it (SAF-4).

use std::sync::Arc;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State as Shared};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{StatusCode, Uri};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::state::{Failure, State, Tab};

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

type Served = Shared<(Arc<Access>, Arc<State>)>;

pub fn router(access: Access, state: Arc<State>) -> Router {
    let shared = (Arc::new(access), state);
    Router::new()
        .route("/socket", get(socket))
        .fallback(file)
        .layer(from_fn_with_state(shared.clone(), guard))
        .with_state(shared)
}

/// Refuses requests that are not for the editor, and restricts what its page can do.
async fn guard(Shared((access, _)): Served, request: Request, next: Next) -> Response {
    let mut response = match access.is_ours(request.headers()) {
        true => next.run(request).await,
        false => StatusCode::FORBIDDEN.into_response(),
    };
    let policy = format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; connect-src ws://127.0.0.1:{}; \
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
        "/make.js" => ("text/javascript", include_str!("../page/make.js")),
        "/merge.js" => ("text/javascript", include_str!("../page/merge.js")),
        "/form.js" => ("text/javascript", include_str!("../page/form.js")),
        "/tree.js" => ("text/javascript", include_str!("../page/tree.js")),
        "/editor.css" => ("text/css", include_str!("../page/editor.css")),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let kind = format!("{kind}; charset=utf-8");
    ([(header::CONTENT_TYPE, kind)], text).into_response()
}

async fn socket(
    Shared((access, state)): Served,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    if !access.has_token(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    upgrade
        .protocols([PROTOCOL])
        .on_upgrade(move |socket| async move {
            // Most of the time an error says that the tab was closed.
            let _ = talk(socket, &state).await;
        })
}

/// Tells a tab everything, then what changes, and does what it asks for.
async fn talk(mut socket: WebSocket, state: &State) -> Result<(), axum::Error> {
    let tab = state.tab();
    let mut told = state.listen();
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
            asked = socket.recv() => match asked {
                Some(Ok(Message::Text(text))) => match answer(state, &tab, &text) {
                    Some(answer) => answer.to_string(),
                    None => continue,
                },
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(e),
                None => return Ok(()),
            },
        };
        socket.send(Message::text(message)).await?;
    }
}

/// Answers a JSON-RPC request, as `rado debug --json` does (DBG-6).
fn answer(state: &State, tab: &Tab<'_>, text: &str) -> Option<Value> {
    let error = |id: &Value, code: i32, message: &str| {
        let error = json!({ "code": code, "message": message });
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }))
    };
    let Ok(request) = serde_json::from_str::<Value>(text) else {
        return error(&Value::Null, -32700, "not valid JSON");
    };
    let id = request.get("id")?;
    let params = &request["params"];
    let given = |name: &str| params[name].as_str().unwrap_or_default();
    let done = match request["method"].as_str().unwrap_or_default() {
        "create" => state
            .create(given("name"), given("url"))
            .map(|()| json!({}))
            .map_err(Failure::Other),
        "change" => {
            let version = params["version"].as_u64().unwrap_or_default();
            let replaces = params["replace"] == true;
            state.change(tab, &params["bot"], version, replaces)
        }
        "openWindow" => {
            state.open.notify_one();
            Ok(json!({}))
        }
        other => return error(id, -32601, &format!("there is no method {other:?}")),
    };
    match done {
        Ok(result) => Some(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
        Err(Failure::Other(message)) => error(id, 1, &message),
        Err(Failure::Outdated) => error(id, 2, "the bot was changed elsewhere"),
    }
}
