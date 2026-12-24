//! `rado mcp`, as a client sees it (section 7 of the spec).

use std::io::{BufRead, BufReader, Lines, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    calls: u32,
    folder: PathBuf,
}

impl Client {
    /// Starts the server in a folder of its own.
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("rado-mcp-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(["mcp", "--dir", folder.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut client = Self {
            stdin: child.stdin.take(),
            lines: BufReader::new(child.stdout.take().unwrap()).lines(),
            child,
            calls: 0,
            folder,
        };
        let info = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "1" },
            }),
        );
        let info = &info["result"];
        assert_eq!(info["serverInfo"]["name"], "rado");
        assert!(info["instructions"].as_str().unwrap().contains("`steps`"));
        client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        client
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        let id = self.calls;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let answer: Value = serde_json::from_str(&self.lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    /// Calls a tool. Returns its text, or that of its error.
    fn call(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        let params = json!({ "name": tool, "arguments": arguments });
        let answer = self.request("tools/call", params);
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str();
        let text = text.unwrap_or_else(|| panic!("{answer}")).to_owned();
        match result["isError"] == true {
            true => Err(text),
            false => Ok(text),
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn agt_3_agents_learn_the_format_and_check_bots() {
    let mut client = Client::new("check");
    let tools = client.request("tools/list", json!({}));
    let tools = tools["result"]["tools"].as_array().unwrap().clone();
    let names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["steps", "check"]);
    for tool in &tools {
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert!(!tool["description"].as_str().unwrap().is_empty());
    }

    // The bot that the format is shown with is a valid one.
    let format = client.call("steps", json!({})).unwrap();
    let bot = format
        .lines()
        .next()
        .unwrap()
        .strip_prefix("A bot: ")
        .unwrap();
    let mut bot = json_of(bot);
    let checked = client.call("check", json!({ "bot": bot })).unwrap();
    assert_eq!(json_of(&checked), json!({ "ok": true }));
    // Every step type is listed, and its documentation is not too long (AGT-5).
    let types = format.split("Step types:\n").nth(1).unwrap();
    assert!(types.lines().count() > 20);
    for line in types.lines() {
        let name = line.split(':').next().unwrap();
        let docs = client.call("steps", json!({ "name": name })).unwrap();
        assert!(docs.len() < 8000, "{name}: {}", docs.len());
    }
    assert!(client.call("steps", json!({ "name": "none" })).is_err());

    let written = client
        .call("check", json!({ "bot": bot, "file": "books.json" }))
        .unwrap();
    assert_eq!(json_of(&written)["written"], "books.json");
    assert!(
        client
            .call("check", json!({ "file": "books.json" }))
            .is_ok()
    );
    let file = client.folder.join("books.json");
    let before = std::fs::read_to_string(&file).unwrap();
    bot["name"] = "other".into();
    let again = json!({ "bot": bot, "file": "books.json" });
    assert!(
        client
            .call("check", again.clone())
            .unwrap_err()
            .contains("`replace`")
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    let mut replace = again;
    replace["replace"] = true.into();
    assert!(client.call("check", replace.clone()).is_ok());
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(after.contains("\"other\""));

    // An invalid bot is not written, and all that is wrong with it is told.
    replace["bot"]["steps"][0]["do"] = "gotoo".into();
    replace["bot"]["nme"] = 1.into();
    let errors = json_of(&client.call("check", replace).unwrap_err());
    let errors = errors["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors
            .iter()
            .all(|e| e["code"] == "invalid_bot" && e.get("line").is_none())
    );
    assert!(errors.iter().any(|e| e["suggestion"] == "goto"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after);

    for wrong in [json!({}), json!({ "fil": "a.json" }), json!({ "file": 1 })] {
        assert!(client.call("check", wrong.clone()).is_err(), "{wrong}");
    }
    let none = client.request("tools/call", json!({ "name": "none", "arguments": {} }));
    assert!(
        none["error"]["message"].as_str().unwrap().contains("none"),
        "{none}"
    );
}

#[test]
fn agt_7_bots_stay_in_one_folder() {
    let mut client = Client::new("folder");
    let outside = client.folder.with_extension("json");
    let bot = json!({ "rado": 1, "name": "x", "steps": [] });
    let up = Path::new("..").join(outside.file_name().unwrap());
    for file in [&outside, &up] {
        let file = file.to_str().unwrap();
        let error = client
            .call("check", json!({ "bot": bot, "file": file }))
            .unwrap_err();
        assert!(error.contains("the only folder"), "{error}");
        assert!(client.call("check", json!({ "file": file })).is_err());
    }
    assert!(!outside.exists());
}

#[test]
fn agt_9_the_server_ends_with_its_client() {
    let mut client = Client::new("end");
    client.stdin = None;
    assert!(client.child.wait().unwrap().success());
    assert!(client.lines.next().is_none());
}
