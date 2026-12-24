//! `rado debug`, with a real Chrome (DBG-1 to DBG-7).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// A folder for one test, removed at its end.
struct Folder(PathBuf);

impl Folder {
    /// With a bot whose step `price` has a mistake.
    async fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rado-debug-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let page = "<ul><li><b>Lamp</b><i>5</i><li><b>Desk\u{1b}[31m</b><i>7</i></ul>";
        let base = common::serve(&[("/", 200, page)]).await;
        let bot = json!({
            "rado": 1,
            "name": "test",
            "output": { "name": { "type": "string" }, "price": { "type": "number" } },
            "steps": [
                { "id": "open", "do": "goto", "url": base },
                { "id": "items", "do": "each", "at": "li", "steps": [
                    { "id": "name", "do": "extract", "fields": { "name": { "at": "b" } } },
                    { "id": "price", "do": "extract", "timeout": 50, "fields": { "price": { "at": "b > i" } } },
                    { "id": "save", "do": "emit" } ] },
                { "id": "rest", "do": "wait", "ms": 60000 },
            ],
        });
        std::fs::write(path.join("bot.json"), bot.to_string()).unwrap();
        Self(path)
    }

    fn bot(&self) -> String {
        std::fs::read_to_string(self.0.join("bot.json")).unwrap()
    }

    fn debug(&self, args: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_rado"))
            .current_dir(&self.0)
            .args(["debug", "bot.json", "--headless"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    }

    /// Whether there is a trace of one run, with `summary` in it.
    fn has_trace(&self, summary: &str) -> bool {
        let mut runs = std::fs::read_dir(self.0.join(".rado/runs")).unwrap();
        let run = runs.next().unwrap().unwrap().path();
        let text = std::fs::read_to_string(run.join("summary.json")).unwrap();
        runs.next().is_none() && text.contains(summary)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Whether the Chrome of a rado process runs.
#[cfg(unix)]
async fn has_chrome(pid: u32) -> bool {
    let found = Command::new("pgrep")
        .args(["-f", &format!("rado-profile-{pid}-")])
        .stdout(Stdio::null())
        .status()
        .await;
    found.unwrap().success()
}

/// Gives all `commands` at once, and returns the exit code and all that was printed.
async fn script(folder: &Folder, commands: &str) -> (i32, String) {
    let mut child = folder.debug(&[]);
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(commands.as_bytes()).await.unwrap();
    drop(stdin);
    let out = child.wait_with_output().await.unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        out.status.code().unwrap(),
        text(out.stdout) + &text(out.stderr),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_1_people_mend_a_bot() {
    let folder = Folder::new("people").await;
    let commands = r#"
        row
        s
        break save items[1]
        c
        where
        find b > i
        find i
        edit price
        edit price { "do": "extract", "timeout": 50, "fields": { "price": { "at": "i" } } }
        retry
        row
        c
        vars
        run { "do": "js", "code": "document.title" }
        find b
        nonsense
        save
        stop
    "#;
    let (code, out) = script(&folder, commands).await;
    assert_eq!(code, 0, "{out}");
    let mut from = 0;
    for expected in [
        "at open (goto)  about:blank\n",
        "the row is empty\n",
        "open (goto) #1",
        "at items (each)  http://",
        "break save items[1]\n",
        "failed at price (extract) in items[0]  http://",
        "price: nothing matched b > i within 50 ms: b matched 1, > i matched 0\n",
        "current element: <li><b>Lamp</b><i>5</i></li>\n",
        "nothing matched: b matched 1, > i matched 0\n",
        "i matched 1\n  <i>5</i>\n",
        r#""at":"b > i""#,
        "it applies the next time the step runs",
        "price=\"5\"",
        "at save (emit) in items[0]",
        "  name = \"Lamp\"\n  price = \"5\"",
        "row 1: {",
        "breakpoint at save (emit) in items[1]",
        "vars:\ninputs:\n",
        "run (js) #",
        "b matched 1\n  <b>Desk [31m</b>\n",
        "error: no command \"nonsense\"; `help` lists them\n",
        "saved\n",
        "1 row in ",
    ] {
        let at = out[from..].find(expected);
        from += at.unwrap_or_else(|| panic!("no {expected:?} after {from} in {out}"));
    }
    assert!(!out.contains('\u{1b}'), "{out}");
    assert!(!folder.bot().contains("b > i"), "{}", folder.bot());
    assert!(folder.has_trace("\"rows\": 1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_4_dbg_7_edits_can_be_saved_after_the_run() {
    let folder = Folder::new("after").await;
    let commands =
        "edit rest {\"do\":\"wait\",\"ms\":1}\nedit price {\"do\":\"wait\",\"ms\":1}\nc\nsave\n";
    let (code, out) = script(&folder, commands).await;
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("the edited bot is not saved"), "{out}");
    assert!(
        out.ends_with("saved\n") || out.contains("\nsaved\n"),
        "{out}"
    );
    assert!(!folder.bot().contains("60000"));
}

/// A program that debugs a bot.
struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    calls: u32,
}

impl Client {
    fn new(folder: &Folder) -> Self {
        let mut child = folder.debug(&["--json"]);
        Self {
            stdin: child.stdin.take(),
            lines: BufReader::new(child.stdout.take().unwrap()).lines(),
            child,
            calls: 0,
        }
    }

    async fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn message(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line()).await;
        let line = line.expect("there is a message").unwrap().unwrap();
        let message: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(message["jsonrpc"], "2.0");
        message
    }

    /// The next notification, which must be a `method`.
    async fn told(&mut self, method: &str) -> Value {
        let message = self.message().await;
        assert_eq!(message["method"], method, "{message}");
        assert!(message.get("id").is_none());
        message["params"].clone()
    }

    /// Calls a method, and returns the result or the error.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        self.calls += 1;
        let id = self.calls;
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send(&request.to_string()).await;
        let answer = self.message().await;
        assert_eq!(answer["id"], id, "{answer}");
        match answer.get("error") {
            Some(error) => Err(error.clone()),
            None => Ok(answer["result"].clone()),
        }
    }

    /// Goes on with `method` until the run pauses, and returns where.
    async fn go(&mut self, method: &str, params: Value) -> Value {
        assert_eq!(self.call(method, params).await, Ok(json!({})));
        assert_eq!(self.told("resumed").await, json!({}));
        self.told("paused").await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dbg_6_dbg_7_programs_use_json_rpc() {
    let folder = Folder::new("rpc").await;
    let mut client = Client::new(&folder);
    let place = client.told("paused").await;
    assert_eq!(
        (&place["step"], &place["reason"]),
        (&json!("open"), &json!("start"))
    );

    let at = client.go("step", json!({})).await;
    assert_eq!(at["step"], "items");
    let at = client.go("to", json!({ "id": "name" })).await;
    assert_eq!(at["position"], "items[0]");
    let breaks = client
        .call("break", json!({ "id": "save", "at": "items[1]" }))
        .await;
    let list = json!({ "breakpoints": [{ "id": "save", "at": "items[1]" }], "errors": false });
    assert_eq!(breaks, Ok(list));
    let breaks = client
        .call("break", json!({ "errors": true }))
        .await
        .unwrap();
    assert_eq!(breaks["errors"], true);
    let at = client.go("over", json!({})).await;
    assert_eq!(at["step"], "price");
    let at = client.go("continue", json!({})).await;
    assert_eq!(
        (&at["reason"], &at["error"]["code"]),
        (&json!("error"), &json!("not_found"))
    );
    assert_eq!(
        client.call("where", json!({})).await.unwrap()["element"]["text"],
        "Lamp5"
    );
    let found = client
        .call("find", json!({ "selector": "i" }))
        .await
        .unwrap();
    assert_eq!(found["matched"], 1);
    let step = json!({ "do": "set", "vars": { "x": 1 } });
    let end = client.call("run", json!({ "step": step })).await.unwrap();
    assert_eq!(end["outcome"], "ok");
    let vars = client.call("vars", json!({})).await.unwrap();
    assert_eq!(vars, json!({ "vars": { "x": 1 }, "inputs": {} }));

    let error = client
        .call("edit", json!({ "id": "price", "step": { "do": "x" } }))
        .await;
    let error = error.unwrap_err();
    assert_eq!(
        (&error["code"], &error["data"]["code"]),
        (&json!(1), &json!("invalid_arguments"))
    );
    let mut step = client.call("edit", json!({ "id": "price" })).await.unwrap();
    step["fields"]["price"]["at"] = "i".into();
    let edited = client
        .call("edit", json!({ "id": "price", "step": step }))
        .await;
    assert_eq!(edited, Ok(json!({})));
    let at = client.go("retry", json!({})).await;
    assert_eq!(at["step"], "save");
    let row = client.call("row", json!({})).await.unwrap();
    assert_eq!(row, json!({ "name": "Lamp", "price": "5" }));

    // The row comes between the answer and the pause.
    assert!(client.call("continue", json!({})).await.is_ok());
    client.told("resumed").await;
    assert_eq!(client.told("row").await["number"], 1);
    assert_eq!(client.told("paused").await["position"], "items[1]");
    let at = client
        .call("clear", json!({ "id": "save", "at": "items[1]" }))
        .await
        .unwrap();
    assert_eq!(at["breakpoints"], json!([]));
    assert_eq!(
        client.call("save", json!({})).await,
        Ok(json!({ "saved": true }))
    );
    assert_eq!(client.call("skip", json!({})).await.unwrap_err()["code"], 1);

    // What is not a proper request.
    for (line, code) in [
        ("{", -32700),
        ("[]", -32600),
        (r#"{"id":1,"method":"row"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":1,"method":"rows"}"#, -32601),
        (r#"{"jsonrpc":"2.0","id":1,"method":"to"}"#, -32602),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"to","params":{"step":"open"}}"#,
            -32602,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"row","params":[]}"#,
            -32602,
        ),
    ] {
        client.send(line).await;
        assert_eq!(client.message().await["error"]["code"], code, "{line}");
    }
    // No answer to a notification.
    client.send(r#"{"jsonrpc":"2.0","method":"out"}"#).await;
    client.told("resumed").await;
    assert_eq!(client.told("row").await["row"]["price"], 7);
    assert_eq!(client.told("paused").await["step"], "rest");

    assert_eq!(client.call("continue", json!({})).await, Ok(json!({})));
    client.told("resumed").await;
    let error = client.call("row", json!({})).await.unwrap_err();
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("the bot is running")
    );
    assert_eq!(client.call("pause", json!({})).await, Ok(json!({})));

    // Nobody is there any more, in the middle of a long step.
    #[cfg(unix)]
    let pid = client.child.id().unwrap();
    #[cfg(unix)]
    assert!(has_chrome(pid).await);
    client.stdin = None;
    let summary = client.told("ended").await;
    assert_eq!(
        (&summary["rows"], &summary["unsaved"]),
        (&json!(2), &json!(false))
    );
    let status = tokio::time::timeout(Duration::from_secs(20), client.child.wait()).await;
    assert!(status.expect("it ends").unwrap().success());
    #[cfg(unix)]
    assert!(!has_chrome(pid).await, "Chrome is still running");
    assert!(folder.has_trace("\"rows\": 2"));
}

/// Ctrl-C pauses a running bot, and ends a paused one.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn dbg_1_ctrl_c_pauses() {
    let folder = Folder::new("key").await;
    let bot = folder.bot().replace("60000", "1500").replace("b > i", "i");
    let last = r#"{"do":"wait","id":"last","ms":1}"#;
    let mut bot: Value = serde_json::from_str(&bot).unwrap();
    bot["steps"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::from_str(last).unwrap());
    std::fs::write(folder.0.join("bot.json"), bot.to_string()).unwrap();

    let mut child = folder.debug(&[]);
    let pid = child.id().unwrap().to_string();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut wait_for = async |start: &str| {
        loop {
            let line = tokio::time::timeout(Duration::from_secs(30), lines.next_line()).await;
            let line = line.expect("it says something").unwrap().expect("it runs");
            if line.starts_with(start) {
                break;
            }
        }
    };
    let press = async || {
        let kill = Command::new("kill").args(["-INT", &pid]).status().await;
        assert!(kill.unwrap().success());
    };
    stdin.write_all(b"to rest\nc\n").await.unwrap();
    wait_for("at rest").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    press().await;
    wait_for("pausing").await;
    wait_for("at last").await;
    press().await;
    let status = tokio::time::timeout(Duration::from_secs(20), child.wait()).await;
    assert_eq!(status.expect("it ends").unwrap().code(), Some(130));
}
