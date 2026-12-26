//! Flows that run bots, with a real Chrome (FLW-6, FLW-15, FLW-16).
#![cfg(feature = "integration")]

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

/// What the site was asked for, and when.
type Asked = Arc<Mutex<Vec<(String, Instant)>>>;

struct Site {
    base: String,
    asked: Asked,
    /// How many products it was asked for at the same time: now, and at most.
    at_once: Arc<Mutex<(usize, usize)>>,
}

impl Site {
    /// `/list` links to six products, `/p/N`, of which the first take longest. `/p/bad` always
    /// fails and `/p/flaky` once. `/seen` says whether the browser was there before.
    async fn new() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Asked::default();
        let at_once = Arc::new(Mutex::new((0, 0)));
        let (log, count) = (asked.clone(), at_once.clone());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (log, count) = (log.clone(), count.clone());
                tokio::spawn(async move {
                    let mut request = vec![0; 8192];
                    let n = socket.read(&mut request).await.unwrap_or_default();
                    let request = String::from_utf8_lossy(&request[..n]).into_owned();
                    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                    if path.is_empty() || path == "/favicon.ico" {
                        return;
                    }
                    let is_first = {
                        let mut log = log.lock().unwrap();
                        log.push((path.clone(), Instant::now()));
                        log.iter().filter(|(asked, _)| *asked == path).count() == 1
                    };
                    let product = path.strip_prefix("/p/");
                    if let Some(name) = product {
                        {
                            let mut count = count.lock().unwrap();
                            count.0 += 1;
                            count.1 = count.1.max(count.0);
                        }
                        let ms = match name.parse::<u64>() {
                            Ok(n) => 50 + (6 - n.min(6)) * 80,
                            Err(_) if name == "slow" => 60_000,
                            Err(_) => 20,
                        };
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                        count.lock().unwrap().0 -= 1;
                    }
                    let fails = path == "/p/bad" || path == "/p/flaky" && is_first;
                    let status = if fails { "500 No" } else { "200 OK" };
                    let body = match (path.as_str(), product) {
                        ("/list", _) => (1..=6)
                            .map(|n| format!("<li><a href=/p/{n}>{n}</a>"))
                            .collect(),
                        ("/seen", _) => {
                            let seen = request.to_lowercase().contains("\r\ncookie: seen=1");
                            format!("<b>{seen}</b><a href=note.txt download>note</a>")
                        }
                        ("/form", _) => "<input type=file>".to_owned(),
                        (_, Some(name)) => format!("<h1>Product {name}</h1><i>red</i><i>blue</i>"),
                        _ => "a note".to_owned(),
                    };
                    let kind = if path.ends_with(".txt") {
                        "text/plain"
                    } else {
                        "text/html"
                    };
                    let length = body.len();
                    let answer = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nSet-Cookie: seen=1; Max-Age=900\r\n\
                         Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                    );
                    let _ = socket.write_all(answer.as_bytes()).await;
                });
            }
        });
        Self {
            base,
            asked,
            at_once,
        }
    }

    /// The products that were asked for, in order.
    fn products(&self) -> Vec<String> {
        let asked = self.asked.lock().unwrap();
        let products = asked
            .iter()
            .filter_map(|(path, _)| path.strip_prefix("/p/"));
        products.map(str::to_owned).collect()
    }
}

struct Folder(PathBuf);

impl Folder {
    /// With a bot that lists the products and one that reads the colors of one, a row for each.
    fn new(name: &str, site: &Site) -> Self {
        let path =
            std::env::temp_dir().join(format!("rado-flow-bots-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        let folder = Self(path);
        let string = json!({ "type": "string" });
        folder.bot("list.json", json!({}), json!({ "url": { "type": "url" }, "n": string }), json!([
            { "id": "open", "do": "goto", "url": format!("{}/list", site.base) },
            { "id": "items", "do": "each", "at": "a", "steps": [
                { "id": "item", "do": "extract", "fields": { "url": { "get": "attr:href" }, "n": {} } },
                { "id": "save", "do": "emit" }] },
        ]));
        folder.bot(
            "product.json",
            json!({ "url": { "type": "url", "required": true } }),
            json!({ "name": string, "color": string }),
            json!([
                { "id": "open", "do": "goto", "url": "${input.url}" },
                { "id": "name", "do": "extract", "fields": { "name": { "at": "h1" } } },
                { "id": "colors", "do": "each", "at": "i", "steps": [
                    { "id": "color", "do": "extract", "fields": { "color": {} } },
                    { "id": "save", "do": "emit" }] },
            ]),
        );
        folder
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn bot(&self, name: &str, inputs: Value, output: Value, steps: Value) {
        let bot =
            json!({ "rado": 1, "name": name, "inputs": inputs, "output": output, "steps": steps });
        self.write(name, &bot.to_string());
    }

    /// Writes a flow. Its output is all of `output`, as text unless it says otherwise.
    fn flow(&self, stages: Value, output: Value) {
        let flow = json!({ "rado": 1, "name": "test", "inputs": { "f": { "type": "file" } },
            "output": output, "stages": stages });
        self.write("flow.json", &flow.to_string());
    }

    /// Writes a flow that opens these products after reading them from a file.
    fn products(&self, site: &Site, names: &[&str], how: Value) {
        let rows = names
            .iter()
            .map(|n| json!({ "n": n, "url": format!("{}/p/{n}", site.base) }));
        self.write(
            "rows.jsonl",
            &rows.map(|row| format!("{row}\n")).collect::<String>(),
        );
        let mut bot = json!({ "id": "detail", "do": "bot", "bot": "product.json",
            "with": { "url": "${row.url}" } });
        bot.as_object_mut()
            .unwrap()
            .extend(how.as_object().unwrap().clone());
        let string = json!({ "type": "string" });
        let mut output = json!({ "n": string, "color": string });
        if bot.get("into").is_some() {
            output = json!({ "n": string, "all": { "type": "list", "items": {
                "type": "object", "fields": { "color": string } } } });
        }
        self.flow(
            json!([
            { "id": "rows", "do": "read", "file": "${input.f}",
              "fields": { "n": string, "url": { "type": "url" } } }, bot]),
            output,
        );
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rado"));
        command
            .args(["run", "flow.json", "--json"])
            .args(args)
            .current_dir(&self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command
    }

    /// Runs rado with other commands. Gives the exit code and all that it says.
    async fn rado(&self, args: &[&str]) -> (i32, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rado"));
        let command = command.args(args).current_dir(&self.0);
        let run = command.stdin(Stdio::null()).kill_on_drop(true).output();
        let out = tokio::time::timeout(Duration::from_secs(60), run).await;
        let out = out.expect("it ends").unwrap();
        let said = [out.stdout, out.stderr].concat();
        (out.status.code().unwrap(), String::from_utf8(said).unwrap())
    }

    /// The summaries of the runs that are kept.
    fn kept(&self) -> Vec<Value> {
        let runs = std::fs::read_dir(self.0.join(".rado/runs")).unwrap();
        let summary = |run: std::io::Result<std::fs::DirEntry>| {
            let summary = std::fs::read_to_string(run.unwrap().path().join("summary.json"));
            serde_json::from_str(&summary.unwrap()).unwrap()
        };
        runs.map(summary).collect()
    }

    /// Runs the flow. Gives the exit code, the rows, and what was told.
    async fn run(&self, args: &[&str]) -> (i32, Vec<Value>, Vec<Value>) {
        let out = tokio::time::timeout(Duration::from_secs(60), self.command(args).output());
        let out = out.await.expect("it ends").unwrap();
        (
            out.status.code().unwrap(),
            lines(&out.stdout),
            lines(&out.stderr),
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lines(text: &[u8]) -> Vec<Value> {
    let text = String::from_utf8_lossy(text);
    let line = |line| serde_json::from_str(line).unwrap_or_else(|_| panic!("{text}"));
    text.lines().map(line).collect()
}

/// The counts of a summary without how long the stages took.
fn counts(summary: &Value) -> Value {
    let mut stages = summary["stages"].clone();
    for stage in stages.as_array_mut().unwrap() {
        assert!(
            stage
                .as_object_mut()
                .unwrap()
                .remove("ms")
                .unwrap()
                .is_u64()
        );
    }
    stages
}

/// The values of a field, one after the other.
fn all(rows: &[Value], field: &str) -> String {
    let text = |row: &Value| row[field].as_str().map_or("-".to_owned(), str::to_owned);
    rows.iter().map(text).collect::<Vec<_>>().join(" ")
}

const PRODUCTS: [&str; 2] = ["--input", "f=rows.jsonl"];

#[tokio::test(flavor = "multi_thread")]
async fn flw_6_each_row_is_opened_in_parallel_and_keeps_its_place() {
    let site = Site::new().await;
    let folder = Folder::new("order", &site);
    let string = json!({ "type": "string" });
    folder.flow(
        json!([
            { "id": "list", "do": "bot", "bot": "list.json" },
            { "id": "detail", "do": "bot", "bot": "product.json", "with": { "url": "${row.url}" },
              "parallel": 4, "fields": { "title": "name", "color": "color" } },
            { "id": "red", "do": "filter", "when": { "equals": ["${row.color}", "red"] } },
        ]),
        json!({ "n": string, "title": string }),
    );
    let (code, rows, told) = folder.run(&[]).await;
    assert_eq!(code, 0, "{told:?}");
    assert_eq!(all(&rows, "n"), "1 2 3 4 5 6");
    assert_eq!(rows[5]["title"], "Product 6");
    assert_eq!(
        counts(told.last().unwrap()),
        json!([
            { "stage": "list", "out": 6, "dropped": 0 },
            { "stage": "detail", "in": 6, "out": 12, "dropped": 0 },
            { "stage": "red", "in": 12, "out": 6, "dropped": 0 },
        ])
    );
    let most = site.at_once.lock().unwrap().1;
    assert!((2..=4).contains(&most), "{most} at once");
}

/// The list is long, and only a few of its pages are wanted.
#[tokio::test(flavor = "multi_thread")]
async fn flw_14_no_bot_runs_for_a_row_that_nobody_needs() {
    let site = Site::new().await;
    let folder = Folder::new("limit", &site);
    folder.products(
        &site,
        &["1", "2", "3", "4", "5", "6"],
        json!({ "into": "all" }),
    );
    let flow = std::fs::read_to_string(folder.0.join("flow.json")).unwrap();
    let mut flow: Value = serde_json::from_str(&flow).unwrap();
    let limit = json!({ "id": "few", "do": "limit", "max": 2 });
    flow["stages"].as_array_mut().unwrap().push(limit);
    folder.write("flow.json", &flow.to_string());
    let (code, rows, told) = folder.run(&PRODUCTS).await;
    assert_eq!((code, all(&rows, "n").as_str()), (0, "1 2"), "{told:?}");
    assert_eq!(
        rows[0]["all"],
        json!([{ "color": "red" }, { "color": "blue" }])
    );
    assert_eq!(site.products(), ["1", "2"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn flw_16_a_bot_that_fails_ends_the_flow_drops_the_row_or_leaves_null() {
    let site = Site::new().await;
    let folder = Folder::new("fail", &site);
    let names = ["1", "bad", "6"];

    // Those before it are given, though they take longer.
    folder.products(&site, &names, json!({ "parallel": 3 }));
    let (code, rows, told) = folder.run(&PRODUCTS).await;
    assert_eq!((code, all(&rows, "n").as_str()), (1, "1 1"), "{told:?}");
    let error = &told.last().unwrap()["error"];
    assert_eq!(error["step"], "detail");
    assert_eq!(error["position"], "row 1");
    assert_eq!(error["code"], "http_error");
    assert_eq!(error["facts"]["bot"], "product.json");
    assert_eq!(error["facts"]["botStep"], "open");
    let message = error["message"].as_str().unwrap();
    assert!(message.starts_with("product.json: open: "), "{message}");

    folder.products(&site, &names, json!({ "parallel": 3, "onError": "skip" }));
    let (code, rows, told) = folder.run(&PRODUCTS).await;
    assert_eq!((code, all(&rows, "n").as_str()), (0, "1 1 6 6"));
    let summary = told.last().unwrap();
    assert_eq!(summary["absorbed"], 1);
    assert_eq!(
        counts(summary)[1],
        json!({ "stage": "detail", "in": 3, "out": 4, "dropped": 1 })
    );

    folder.products(&site, &names, json!({ "onError": "continue" }));
    let (code, rows, _) = folder.run(&PRODUCTS).await;
    assert_eq!((code, all(&rows, "n").as_str()), (0, "1 1 bad 6 6"));
    assert_eq!(all(&rows, "color"), "red blue - red blue");

    // The first answer fails, the second does not.
    folder.products(&site, &["flaky"], json!({ "retry": 1, "into": "all" }));
    let (code, rows, told) = folder.run(&PRODUCTS).await;
    assert_eq!((code, rows.len()), (0, 1), "{told:?}");
    assert_eq!(rows[0]["all"].as_array().unwrap().len(), 2);
    assert_eq!(told.last().unwrap()["absorbed"], 0);

    // An input that does not fit is an error of its row too.
    folder.products(
        &site,
        &["6"],
        json!({ "with": { "url": "${row.n}" }, "onError": "skip" }),
    );
    let (code, rows, told) = folder.run(&PRODUCTS).await;
    assert_eq!((code, rows.len()), (0, 0));
    let message = told[0]["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("input url: expected an absolute URL"),
        "{message}"
    );
}

/// The bot fails after some rows, which a flow that goes on has only if it is the first stage.
#[tokio::test(flavor = "multi_thread")]
async fn flw_16_a_failed_run_leaves_no_rows_behind() {
    let site = Site::new().await;
    let folder = Folder::new("half", &site);
    let string = json!({ "type": "string" });
    folder.bot(
        "half.json",
        json!({}),
        json!({ "x": string }),
        json!([
            { "id": "x", "do": "set", "fields": { "x": "found" } },
            { "id": "save", "do": "emit" },
            { "id": "end", "do": "fail", "message": "no more" },
        ]),
    );
    let half = |id: &str, more: Value| {
        let mut stage = json!({ "id": id, "do": "bot", "bot": "half.json" });
        stage
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        stage
    };
    let first = half("first", json!({ "onError": "skip" }));
    folder.flow(json!([first]), json!({ "x": string }));
    let (code, rows, _) = folder.run(&[]).await;
    assert_eq!((code, all(&rows, "x").as_str()), (0, "found"));

    let second = half(
        "second",
        json!({ "onError": "continue", "fields": { "y": "x" } }),
    );
    folder.flow(json!([first, second]), json!({ "x": string, "y": string }));
    let (code, rows, told) = folder.run(&[]).await;
    assert_eq!(
        (code, rows),
        (0, vec![json!({ "x": "found", "y": null })]),
        "{told:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn saf_8_a_bot_gets_files_that_another_saved_and_no_others() {
    let site = Site::new().await;
    let folder = Folder::new("files", &site);
    let (string, file) = (json!({ "type": "string" }), json!({ "type": "file" }));
    folder.bot(
        "save.json",
        json!({}),
        json!({ "saved": file, "found": file }),
        json!([
            { "id": "open", "do": "goto", "url": format!("{}/seen", site.base) },
            { "id": "note", "do": "download", "at": "a", "to": "row.saved" },
            { "id": "found", "do": "set", "fields": { "found": "secret.txt" } },
            { "id": "save", "do": "emit" },
        ]),
    );
    folder.bot("send.json", json!({ "file": file }), json!({ "sent": string }), json!([
        { "id": "open", "do": "goto", "url": format!("{}/form", site.base) },
        { "id": "send", "do": "upload", "at": "input", "files": "${input.file}" },
        { "id": "look", "do": "js", "code": "document.querySelector('input').files[0].text()", "to": "row.sent" },
        { "id": "save", "do": "emit" },
    ]));
    folder.write("secret.txt", "mine");
    let run = async |field: &str| {
        folder.flow(
            json!([{ "id": "save", "do": "bot", "bot": "save.json" },
                { "id": "send", "do": "bot", "bot": "send.json", "with": { "file": format!("${{row.{field}}}") } }]),
            json!({ "saved": file, "sent": string }),
        );
        folder.run(&[]).await
    };
    let (code, rows, told) = run("saved").await;
    assert_eq!(code, 0, "{told:?}");
    assert_eq!(rows[0]["sent"], "a note");
    // The files of a flow are in one folder.
    let summary = told.last().unwrap();
    let path = format!("{}/note.txt", summary["run"].as_str().unwrap());
    assert_eq!(rows[0]["saved"], path);
    assert_eq!(summary["files"]["saved"], 1);
    assert!(folder.0.join("files").join(path).is_file());

    let (code, rows, told) = run("found").await;
    assert_eq!((code, rows.len()), (1, 0));
    let message = told.last().unwrap()["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("no file that a bot of this flow saved"),
        "{message}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn flw_15_bots_have_logins_of_their_own_or_share_a_session() {
    let site = Site::new().await;
    let folder = Folder::new("login", &site);
    let boolean = json!({ "type": "boolean" });
    folder.bot(
        "visit.json",
        json!({}),
        json!({ "seen": boolean }),
        json!([
            { "id": "load", "do": "session", "action": "load" },
            { "id": "open", "do": "goto", "url": format!("{}/seen", site.base) },
            { "id": "seen", "do": "extract", "fields": { "seen": { "at": "b" } } },
            { "id": "keep", "do": "session", "action": "save" },
            { "id": "save", "do": "emit" },
        ]),
    );
    folder.flow(
        json!([{ "id": "one", "do": "bot", "bot": "visit.json", "fields": { "first": "seen" } },
            { "id": "two", "do": "bot", "bot": "visit.json", "fields": { "second": "seen" } }]),
        json!({ "first": boolean, "second": boolean }),
    );
    let (code, rows, told) = folder.run(&[]).await;
    assert_eq!(
        (code, &rows[0]),
        (0, &json!({ "first": false, "second": false })),
        "{told:?}"
    );
    let warning = told[0]["message"].as_str().unwrap();
    assert!(
        warning.contains("only if --session names a file"),
        "{warning}"
    );
    let (_, rows, _) = folder.run(&["--session", "login.json"]).await;
    assert_eq!(rows[0], json!({ "first": false, "second": true }));
    let (_, rows, _) = folder.run(&["--session", "login.json"]).await;
    assert_eq!(rows[0], json!({ "first": true, "second": true }));
}

/// With a profile, all share its logins, so they go one by one.
#[tokio::test(flavor = "multi_thread")]
async fn flw_15_a_profile_is_used_by_one_run_at_a_time() {
    let site = Site::new().await;
    let folder = Folder::new("profile", &site);
    folder.products(&site, &["4", "5", "6"], json!({ "parallel": 3 }));
    let (code, rows, told) = folder
        .run(&[&PRODUCTS[..], &["--profile", "me"]].concat())
        .await;
    assert_eq!(
        (code, all(&rows, "n").as_str()),
        (0, "4 4 5 5 6 6"),
        "{told:?}"
    );
    assert!(
        told[0]["message"].as_str().unwrap().contains("one by one"),
        "{told:?}"
    );
    assert_eq!(site.at_once.lock().unwrap().1, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn flw_15_delay_counts_for_all_bots_together() {
    let site = Site::new().await;
    let folder = Folder::new("delay", &site);
    let bot = std::fs::read_to_string(folder.0.join("product.json")).unwrap();
    let mut bot: Value = serde_json::from_str(&bot).unwrap();
    bot["settings"] = json!({ "delay": 1000 });
    folder.write("product.json", &bot.to_string());
    folder.products(&site, &["5", "6", "7"], json!({ "parallel": 3 }));
    let (code, _, told) = folder.run(&PRODUCTS).await;
    assert_eq!(code, 0, "{told:?}");
    let asked = site.asked.lock().unwrap();
    let times = asked.iter().filter(|(path, _)| path.starts_with("/p/"));
    let times: Vec<_> = times.map(|(_, at)| *at).collect();
    for pair in times.windows(2) {
        // Less, since a busy computer brings some requests to the site later than others.
        assert!(
            pair[1] - pair[0] > Duration::from_millis(500),
            "{:?}",
            pair[1] - pair[0]
        );
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn flw_17_ctrl_c_ends_all_bots_and_keeps_the_rows() {
    let site = Site::new().await;
    let folder = Folder::new("interrupt", &site);
    folder.products(&site, &["6", "slow", "slow"], json!({ "parallel": 3 }));
    let mut child = folder.command(&PRODUCTS).spawn().unwrap();
    let id = child.id().unwrap();
    let mut rows = BufReader::new(child.stdout.take().unwrap()).lines();
    let row = tokio::time::timeout(Duration::from_secs(30), rows.next_line()).await;
    let row = row
        .expect("a row comes before the slow ones")
        .unwrap()
        .unwrap();
    assert!(row.contains("red"), "{row}");
    let started = Instant::now();
    let kill = Command::new("kill")
        .args(["-INT", &id.to_string()])
        .status();
    assert!(kill.await.unwrap().success());
    let out = tokio::time::timeout(Duration::from_secs(20), child.wait_with_output());
    let out = out.await.expect("it ends").unwrap();
    assert_eq!(out.status.code(), Some(130));
    assert!(started.elapsed() < Duration::from_secs(10));
    let told = lines(&out.stderr);
    let summary = told.last().unwrap();
    assert_eq!(summary["interrupted"], true);
    assert_eq!(summary["rows"], 2);
}

/// Each field of a row leads to the step that filled it, through all stages.
#[tokio::test(flavor = "multi_thread")]
async fn flw_18_a_row_leads_back_to_the_steps_of_the_bots() {
    let site = Site::new().await;
    let folder = Folder::new("row", &site);
    let string = json!({ "type": "string" });
    folder.flow(
        json!([
            { "id": "list", "do": "bot", "bot": "list.json" },
            { "id": "detail", "do": "bot", "bot": "product.json", "with": { "url": "${row.url}" },
              "parallel": 3, "into": "all", "fields": { "title": "name", "shade": "color" } },
            { "id": "parts", "do": "split", "field": "all" },
            { "id": "blue", "do": "filter", "when": { "equals": ["${row.shade}", "blue"] } },
            { "id": "label", "do": "set", "fields": { "label": "${row.title} in ${row.shade}" } },
        ]),
        json!({ "n": string, "title": string, "label": string }),
    );
    let (code, rows, told) = folder.run(&[]).await;
    assert_eq!(
        (code, all(&rows, "n").as_str()),
        (0, "1 2 3 4 5 6"),
        "{told:?}"
    );
    let runs = folder.kept();
    let of = |stage: &str, row: Value| {
        let run = runs
            .iter()
            .find(|run| run["stage"] == stage && run["row"] == row);
        run.unwrap()["run"].as_str().unwrap().to_owned()
    };
    let (list, detail) = (of("list", Value::Null), of("detail", json!(1)));
    let flow = told.last().unwrap()["run"].as_str().unwrap();
    assert!(
        runs.iter()
            .all(|run| run["run"] == *flow || run["flow"] == *flow)
    );

    let (code, said) = folder.rado(&["trace", "--row", "2"]).await;
    assert_eq!(code, 0, "{said}");
    assert!(
        said.starts_with(flow),
        "the last run is the flow, not a bot of it: {said}"
    );
    let shown: Vec<_> = said.lines().map(str::trim).collect();
    let line = |start: &str| *shown.iter().find(|line| line.starts_with(start)).unwrap();
    assert_eq!(
        line("way: "),
        "way: list > detail row 1 > parts row 1 item 1 > blue row 3 > label row 1"
    );
    let n = line("n: ");
    assert!(n.starts_with("n: \"2\"  from list: item #"), "{n}");
    let title = line("title: ");
    assert!(
        title.starts_with("title: \"Product 2\"  from detail row 1: name #"),
        "{title}"
    );
    assert!(title.ends_with(", h1"), "{title}");
    let label = line("label: ");
    assert!(
        label.contains("from label, from detail row 1: name #"),
        "{label}"
    );
    assert!(
        label.contains("and label, from detail row 1: color #"),
        "{label}"
    );
    assert!(
        shown.contains(&&*format!("rado trace {list} --row 2")),
        "{said}"
    );
    assert!(
        shown.contains(&&*format!("rado trace {detail} --row 2")),
        "{said}"
    );
    let (code, said) = folder.rado(&["trace", &detail, "--row", "2"]).await;
    assert!(
        code == 0 && said.contains("color: \"blue\"  from color #"),
        "{said}"
    );

    // Only the flow is listed.
    let (_, said) = folder.rado(&["trace", "--list"]).await;
    assert_eq!(said.lines().count(), 1, "{said}");
    assert!(said.contains("  test: ok, 6 rows"), "{said}");
    let (_, said) = folder.rado(&["trace", "--row", "7"]).await;
    assert!(said.contains("there is no row 7: the run gave 6"), "{said}");
    let (_, said) = folder.rado(&["trace", "--row", "1", "--json"]).await;
    let event: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(
        event["way"][2],
        json!({ "stage": "parts", "row": 0, "item": 1 })
    );
    // The files of the rows are those that were printed.
    let kept = std::fs::read(folder.0.join(".rado/runs").join(flow).join("rows.jsonl"));
    assert_eq!(lines(&kept.unwrap()), rows);

    // Without a trace, nothing more is kept.
    let (code, ..) = folder.run(&["--trace", "off"]).await;
    assert_eq!((code, folder.kept().len()), (0, runs.len()));
}

#[tokio::test(flavor = "multi_thread")]
async fn flw_18_errors_have_the_command_that_debugs_the_bot() {
    let site = Site::new().await;
    let folder = Folder::new("errors", &site);
    folder.products(
        &site,
        &["6", "bad", "7", "bad"],
        json!({ "onError": "skip", "retry": 1 }),
    );
    let (code, rows, told) = folder
        .run(&[&PRODUCTS[..], &["--allow-file"]].concat())
        .await;
    assert_eq!((code, all(&rows, "n").as_str()), (0, "6 6 7 7"), "{told:?}");
    let facts = &told[0]["error"]["facts"];
    let run = facts["run"].as_str().unwrap();
    let command = facts["debug"].as_str().unwrap();
    let expected =
        format!("rado debug product.json --inputs .rado/runs/{run}/inputs.json --allow-file");
    assert_eq!(command, expected);

    let (_, said) = folder.rado(&["trace"]).await;
    let lines: Vec<_> = said.lines().collect();
    assert!(lines[1].starts_with("inputs: f="), "{said}");
    assert!(lines[2].starts_with("rows (read)  -> 4, "), "{said}");
    let stage = "detail (bot product.json)  4 -> 4, 2 dropped after errors, 6 runs, ";
    assert!(lines[3].starts_with(stage), "{said}");
    assert!(
        lines[4].starts_with("  row 1: product.json: open: "),
        "{said}"
    );
    assert_eq!(lines[5].trim(), format!("rado trace {run}"));
    assert_eq!(lines[6].trim(), command);
    assert!(lines[7].starts_with("  row 3: "), "{said}");
    assert_eq!(lines.len(), 10, "{said}");

    // One row, with its runs.
    let (_, said) = folder.rado(&["trace", "--at", "row 1"]).await;
    assert_eq!(said.matches(": failed, 0 rows, ").count(), 2, "{said}");
    assert!(!said.contains("row 3"), "{said}");
    let (_, said) = folder.rado(&["trace", "--step", "rows"]).await;
    assert!(
        said.contains("rows (read)") && !said.contains("detail"),
        "{said}"
    );
    let (_, said) = folder.rado(&["trace", "--failed", "--json"]).await;
    // Both tries of both rows, and what was passed over.
    assert_eq!(said.lines().count(), 6, "{said}");

    // The command runs the bot with the same inputs, to the same error.
    let args: Vec<_> = command.split(' ').skip(1).collect();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rado"));
    let command = command.args(args).arg("--headless").current_dir(&folder.0);
    let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut talk = child.stdin.take().unwrap();
    talk.write_all(b"continue\nstop\n").await.unwrap();
    let out = tokio::time::timeout(Duration::from_secs(30), child.wait_with_output());
    let out = out.await.expect("it ends").unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        said.contains("/p/bad"),
        "{said} {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A secret is in no file of any run, and the bot asks for it when it is debugged.
#[tokio::test(flavor = "multi_thread")]
async fn flw_18_no_trace_has_a_secret() {
    let site = Site::new().await;
    let folder = Folder::new("secret", &site);
    let secret = json!({ "type": "string", "secret": true });
    let string = json!({ "type": "string" });
    folder.bot(
        "use.json",
        json!({ "key": secret, "n": string }),
        json!({ "said": string }),
        json!([
            { "id": "say", "do": "set", "fields": { "said": "it is ${input.key}" } },
            { "id": "save", "do": "emit" },
            { "id": "end", "do": "fail", "message": "not with ${input.key}" },
        ]),
    );
    let flow = json!({ "rado": 1, "name": "test", "inputs": { "token": secret },
        "output": { "said": string }, "stages": [
            { "id": "use", "do": "bot", "bot": "use.json", "with": { "key": "${input.token}", "n": "1" } }] });
    folder.write("flow.json", &flow.to_string());
    folder.write("secrets.json", r#"{ "token": "hunter22" }"#);
    let (code, rows, told) = folder.run(&["--inputs", "secrets.json"]).await;
    assert_eq!((code, all(&rows, "said").as_str()), (1, "it is ***"));
    assert!(!format!("{told:?}").contains("hunter22"), "{told:?}");
    let run = told.last().unwrap()["error"]["facts"]["run"]
        .as_str()
        .unwrap();
    let run = folder.0.join(".rado/runs").join(run);
    let inputs = std::fs::read_to_string(run.join("inputs.json")).unwrap();
    let inputs: Value = serde_json::from_str(&inputs).unwrap();
    assert_eq!(inputs, json!({ "n": "1" }));
    let mut folders = vec![folder.0.join(".rado")];
    while let Some(path) = folders.pop() {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = std::fs::read(&path).unwrap();
            assert!(
                !String::from_utf8_lossy(&text).contains("hunter22"),
                "{path:?}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn trc_5_the_runs_of_bots_go_with_their_flow() {
    let site = Site::new().await;
    let folder = Folder::new("keep", &site);
    folder.products(&site, &["6", "7"], json!({}));
    let keep = [&PRODUCTS[..], &["--keep", "2"]].concat();
    let mut flows = Vec::new();
    for _ in 0..3 {
        let (code, _, told) = folder.run(&keep).await;
        assert_eq!(code, 0, "{told:?}");
        flows.push(told.last().unwrap()["run"].clone());
        // The bot has runs of its own, which are not counted with those of the flow.
        let url = format!("url={}/p/6", site.base);
        let (code, said) = folder
            .rado(&["run", "product.json", "--input", &url, "--keep", "2"])
            .await;
        assert_eq!(code, 0, "{said}");
    }
    let kept = folder.kept();
    for (flow, runs) in flows.iter().zip([0, 3, 3]) {
        let of = kept
            .iter()
            .filter(|run| run["run"] == *flow || run["flow"] == *flow);
        assert_eq!(of.count(), runs, "{kept:?}");
    }
    assert_eq!(kept.len(), 6 + 2);
}

/// Two shops in one list, with a third file's worth of names, and only the pages that are needed.
#[tokio::test(flavor = "multi_thread")]
async fn flw_12_bots_are_sources_of_merge_and_join() {
    let site = Site::new().await;
    let folder = Folder::new("sources", &site);
    let string = json!({ "type": "string" });
    let list = |id: &str| json!({ "id": id, "do": "bot", "bot": "list.json" });
    let bot = |id: &str, url: Value| json!({ "id": id, "do": "bot", "bot": "product.json", "with": { "url": url }, "parallel": 3 });
    let page = |n: u32| json!(format!("{}/p/{n}", site.base));
    folder.flow(
        json!([
            { "id": "both", "do": "merge", "sources": [
                [bot("one", page(1))],
                [bot("two", page(2)), { "id": "blue", "do": "filter", "when": { "equals": ["${row.color}", "blue"] } }],
                [bot("three", page(3))],
            ] },
            { "id": "few", "do": "limit", "max": 3 },
            { "id": "n", "do": "set", "fields": { "at": { "js": "row.name.split(' ')[1]", "type": "string" } } },
            { "id": "lists", "do": "join", "by": { "at": "n" }, "stages": [list("list"),
                bot("detail", json!("${row.url}"))],
              "fields": { "link": "url", "same": "name" } },
        ]),
        json!({ "name": string, "color": string, "link": string, "same": string }),
    );
    let (code, rows, told) = folder.run(&[]).await;
    assert_eq!(code, 0, "{told:?}");
    assert_eq!(all(&rows, "name"), "Product 1 Product 1 Product 2");
    assert_eq!(all(&rows, "color"), "red blue blue");
    assert_eq!(all(&rows, "same"), all(&rows, "name"));
    assert_eq!(rows[2]["link"], page(2));
    // The list, its six products, and the first two sources; the third was not needed.
    assert_eq!(site.products().len(), 6 + 2);
    let (_, said) = folder.rado(&["trace", "--row", "3"]).await;
    assert!(
        said.contains("link: ") && said.contains("from list: item #"),
        "{said}"
    );
    assert!(
        said.contains("same: \"Product 2\"  from detail row 1: name #"),
        "{said}"
    );
}

/// Puts a stage before the bot of [`Folder::products`] that lets only new rows through.
fn only_new(folder: &Folder) {
    let flow = std::fs::read_to_string(folder.0.join("flow.json")).unwrap();
    let mut flow: Value = serde_json::from_str(&flow).unwrap();
    let keep = json!({ "id": "keep", "do": "store", "by": ["n"], "only": ["new"] });
    flow["stages"].as_array_mut().unwrap().insert(1, keep);
    folder.write("flow.json", &flow.to_string());
}

/// The names of the products in the store.
fn known(folder: &Folder) -> String {
    let store = std::fs::read(folder.0.join("seen.jsonl")).unwrap();
    let rows: Vec<_> = lines(&store)[1..]
        .iter()
        .map(|l| l["row"].clone())
        .collect();
    all(&rows, "n")
}

const STORED: [&str; 4] = ["--input", "f=rows.jsonl", "--store", "seen.jsonl"];

/// A product whose page failed, and those that waited, are still new in the next run.
#[tokio::test(flavor = "multi_thread")]
async fn flw_13_only_what_went_through_the_bots_is_known() {
    let site = Site::new().await;
    let folder = Folder::new("store", &site);
    folder.products(&site, &["1", "bad", "6"], json!({ "parallel": 3 }));
    only_new(&folder);
    let (code, rows, told) = folder.run(&STORED).await;
    assert_eq!((code, all(&rows, "n").as_str()), (1, "1 1"), "{told:?}");
    assert_eq!(known(&folder), "1");
    let how = json!({ "parallel": 3, "onError": "skip" });
    folder.products(&site, &["1", "bad", "6"], how);
    only_new(&folder);
    let (code, rows, _) = folder.run(&STORED).await;
    assert_eq!((code, all(&rows, "n").as_str()), (0, "6 6"));
    assert_eq!(known(&folder), "1 bad 6");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn flw_13_ctrl_c_keeps_what_went_through_and_no_other_run_uses_the_file() {
    let site = Site::new().await;
    let folder = Folder::new("store-interrupt", &site);
    folder.products(&site, &["6", "1", "slow"], json!({ "parallel": 2 }));
    only_new(&folder);
    let mut child = folder.command(&STORED).spawn().unwrap();
    let mut rows = BufReader::new(child.stdout.take().unwrap()).lines();
    // The third is of the second product, so the run for the first is over.
    for _ in 0..3 {
        let row = tokio::time::timeout(Duration::from_secs(30), rows.next_line()).await;
        assert!(row.expect("a row comes").unwrap().is_some());
    }
    let (code, rows, told) = folder.run(&STORED).await;
    assert_eq!((code, rows.len()), (2, 0));
    assert!(
        told[0].to_string().contains("another run uses the store"),
        "{told:?}"
    );
    let id = child.id().unwrap().to_string();
    let kill = Command::new("kill").args(["-INT", &id]).status();
    assert!(kill.await.unwrap().success());
    let out = tokio::time::timeout(Duration::from_secs(20), child.wait_with_output());
    let out = out.await.expect("it ends").unwrap();
    assert_eq!(out.status.code(), Some(130));
    // The run for the second may be over too.
    let known = known(&folder);
    assert!(["6", "6 1"].contains(&known.as_str()), "{known}");
}
