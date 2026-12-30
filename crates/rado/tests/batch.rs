//! `rado run` with a list of inputs, with a real Chrome (RUN-6, RUN-9).
#![cfg(feature = "integration")]

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

/// What the site was asked for.
#[derive(Debug, Clone)]
struct Asked {
    has_cookie: bool,
    at: Instant,
}

/// A site on which `/N` lists two items of N, `/bad` fails and `/slow` takes long. It gives a
/// cookie with each page.
struct Site {
    base: String,
    asked: Arc<Mutex<Vec<Asked>>>,
    /// How many requests it had at the same time, at most.
    at_once: Arc<Mutex<(usize, usize)>>,
}

async fn site() -> Site {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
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
                log.lock().unwrap().push(Asked {
                    has_cookie: request.to_lowercase().contains("\r\ncookie:"),
                    at: Instant::now(),
                });
                {
                    let mut count = count.lock().unwrap();
                    count.0 += 1;
                    count.1 = count.1.max(count.0);
                }
                let wait = if path == "/slow" { 30_000 } else { 150 };
                tokio::time::sleep(Duration::from_millis(wait)).await;
                count.lock().unwrap().0 -= 1;
                let status = if path == "/bad" { "500 No" } else { "200 OK" };
                let name = &path[1..];
                let body = format!("<ul><li>{name}a<li>{name}b</ul><a href=/next>next</a>");
                let length = body.len();
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nSet-Cookie: seen=1\r\n\
                     Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    Site {
        base,
        asked,
        at_once,
    }
}

struct Folder(PathBuf);

impl Folder {
    /// With a bot that outputs the items of the page `n`.
    fn new(name: &str, site: &Site) -> Self {
        let path = std::env::temp_dir().join(format!("rado-batch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        let folder = Self(path);
        let bot = json!({
            "rado": 1,
            "name": "batch",
            "inputs": {
                "n": { "type": "string", "required": true },
                "tags": { "type": "list", "items": { "type": "string" } },
                "size": { "type": "integer", "default": 7 },
            },
            "output": { "item": { "type": "string" }, "size": { "type": "integer" } },
            "steps": [
                { "id": "open", "do": "goto", "url": format!("{}/${{input.n}}", site.base) },
                { "id": "items", "do": "each", "at": "li", "steps": [
                    { "id": "item", "do": "extract", "fields": { "item": {} } },
                    { "id": "size", "do": "set", "fields": { "size": "${input.size}" } },
                    { "id": "save", "do": "emit" },
                ] },
            ],
        });
        folder.write("bot.json", &bot.to_string());
        folder
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rado"));
        command
            .args(args)
            .current_dir(&self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command
    }

    /// Runs rado. Gives the exit code and what it printed.
    async fn rado(&self, args: &[&str]) -> (i32, String, String) {
        let out = self.command(args).output();
        let out = tokio::time::timeout(Duration::from_secs(60), out).await;
        let out = out.expect("it ends").unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            out.status.code().unwrap(),
            text(out.stdout),
            text(out.stderr),
        )
    }

    /// The summaries of the runs that are kept.
    async fn runs(&self) -> Vec<Value> {
        lines(&self.rado(&["trace", "--list", "--json"]).await.1)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lines(text: &str) -> Vec<Value> {
    let lines = text.lines();
    lines
        .map(|line| serde_json::from_str(line).expect(line))
        .collect()
}

fn items(rows: &[Value]) -> Vec<&str> {
    let mut items: Vec<_> = rows
        .iter()
        .map(|row| row["item"].as_str().unwrap())
        .collect();
    items.sort_unstable();
    items
}

#[tokio::test(flavor = "multi_thread")]
async fn run_6_a_bot_runs_for_each_entry_of_a_list() {
    let site = site().await;
    let folder = Folder::new("list", &site);
    let entries: Vec<_> = (0..10).map(|n| json!({ "n": n.to_string() })).collect();
    folder.write("in.json", &Value::from(entries).to_string());
    let args = [
        "run", "bot.json", "--inputs", "in.json", "--json", "--input", "size=3",
    ];
    let (code, one_by_one, err) = folder.rado(&args).await;
    assert_eq!(code, 0, "{err}");
    let rows = lines(&one_by_one);
    let expected: Vec<_> = (0..10)
        .flat_map(|n| [format!("{n}a"), format!("{n}b")])
        .collect();
    let in_order: Vec<_> = rows
        .iter()
        .map(|row| row["item"].as_str().unwrap())
        .collect();
    assert_eq!(in_order, expected);
    assert!(rows.iter().all(|row| row["size"] == 3));
    assert_eq!(site.at_once.lock().unwrap().1, 1);

    let (code, out, err) = folder
        .rado(&[&args[..], &["--parallel", "4"]].concat())
        .await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(items(&lines(&out)), items(&rows));
    let at_once = site.at_once.lock().unwrap().1;
    assert!((2..=4).contains(&at_once), "{at_once}");

    // Each has cookies of its own.
    let asked = site.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 20);
    assert!(asked.iter().all(|asked| !asked.has_cookie));

    // Each is a run of its own, and all know that they belong together.
    let said = lines(&err);
    let summary = said.last().unwrap();
    assert_eq!(summary["event"], "summary");
    assert_eq!(
        summary["entries"],
        json!({ "total": 10, "failed": 0, "left": 0 })
    );
    assert_eq!(
        (&summary["ok"], &summary["rows"]),
        (&json!(true), &json!(20))
    );
    let mut ended: Vec<_> = said
        .iter()
        .filter(|line| line["event"] == "entry")
        .collect();
    ended.sort_by_key(|line| line["entry"].as_u64());
    let runs = folder.runs().await;
    assert_eq!((ended.len(), runs.len()), (10, 20));
    for (n, ended) in ended.iter().enumerate() {
        assert_eq!((&ended["entry"], &ended["rows"]), (&json!(n), &json!(2)));
        let run = runs.iter().find(|run| run["run"] == ended["run"]).unwrap();
        assert_eq!(
            (&run["entry"], &run["batch"]),
            (&json!(n), &summary["batch"])
        );
        assert_eq!(run["inputs"]["n"], n.to_string());
    }
    let (_, list, _) = folder.rado(&["trace", "--list"]).await;
    let batch = summary["batch"].as_str().unwrap();
    assert!(list.contains(&format!("entry 9 of {batch}")), "{list}");

    // TRC-5: together they count as one.
    let args = ["run", "bot.json", "--input", "n=1", "--keep", "2"];
    assert_eq!(folder.rado(&args).await.0, 0);
    let kept = folder.runs().await;
    assert_eq!(kept.len(), 11);
    assert!(
        kept.iter()
            .all(|run| run["batch"].is_null() || run["batch"] == batch)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_6_an_entry_that_fails_does_not_stop_the_others() {
    let site = site().await;
    let folder = Folder::new("fails", &site);
    folder.write(
        "in.csv",
        "n,size,tags\r\n1,,\r\nbad,2,\"[\"\"x\"\"]\"\r\n3,4,\r\n",
    );
    let args = [
        "run",
        "bot.json",
        "--inputs",
        "in.csv",
        "--parallel",
        "2",
        "--out",
        "all.csv",
    ];
    let (code, _, err) = folder.rado(&args).await;
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("entry 1: error: open: ") && err.contains("entry 1: trace: "),
        "{err}"
    );
    assert!(err.contains("3 entries, 1 failed, 4 rows in "), "{err}");
    let out = std::fs::read_to_string(folder.0.join("all.csv")).unwrap();
    let mut rows: Vec<_> = out.lines().skip(1).collect();
    rows.sort_unstable();
    assert_eq!(rows, ["1a,7", "1b,7", "3a,4", "3b,4"]);

    // `--max-rows` counts for all.
    let args = [
        "run",
        "bot.json",
        "--inputs",
        "in.csv",
        "--max-rows",
        "1",
        "--json",
    ];
    let (code, out, err) = folder.rado(&args).await;
    assert_eq!((code, lines(&out).len()), (0, 1), "{err}");
    assert_eq!(lines(&err).last().unwrap()["entries"]["left"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_6_all_entries_are_checked_before_the_first_runs() {
    let site = site().await;
    let folder = Folder::new("checked", &site);
    folder.write("in.csv", "n,size\n1,2\n,3\n4,x\n");
    let run = ["run", "bot.json", "--inputs", "in.csv", "--out", "out.csv"];
    let (code, _, err) = folder.rado(&run).await;
    assert_eq!(code, 2);
    assert!(err.contains("line 3: input n: required"), "{err}");
    assert!(err.contains("line 4: input size: "), "{err}");
    let (_, _, err) = folder.rado(&[&run[..], &["--json"]].concat()).await;
    let errors = &lines(&err)[0]["errors"];
    assert_eq!(
        (&errors[0]["entry"], &errors[0]["code"]),
        (&json!(1), &json!("invalid_arguments"))
    );
    assert!(!folder.0.join("out.csv").exists());

    folder.write("one.json", r#"{ "n": "1" }"#);
    folder.write("none.json", "[]");
    folder.write("list.json", r#"[{ "n": "1" }]"#);
    for (args, why) in [
        (
            &["run", "bot.json", "--inputs", "none.json"][..],
            "has no entries",
        ),
        (
            &["run", "bot.json", "--inputs", "one.json", "--parallel", "2"],
            "is for --inputs with a list",
        ),
        (
            &[
                "run",
                "bot.json",
                "--inputs",
                "list.json",
                "--parallel",
                "17",
            ],
            "17 is not in 1..=16",
        ),
        (
            &[
                "run",
                "bot.json",
                "--inputs",
                "list.json",
                "--parallel",
                "2",
                "--profile",
                "p",
            ],
            "cannot be used with",
        ),
        (
            &[
                "run",
                "bot.json",
                "--inputs",
                "list.json",
                "--parallel",
                "2",
                "--connect",
                "http://127.0.0.1:1",
            ],
            "cannot be used with",
        ),
        (
            &["debug", "bot.json", "--inputs", "list.json", "--headless"],
            "a list of inputs is for `rado run`",
        ),
        (
            &[
                "run",
                "bot.json",
                "--inputs",
                "list.json",
                "--out",
                "list.json",
            ],
            "which this run reads",
        ),
    ] {
        let (code, _, err) = folder.rado(args).await;
        assert_eq!(code, 2, "{args:?}: {err}");
        assert!(err.contains(why), "{args:?}: {err}");
    }
    assert!(site.asked.lock().unwrap().is_empty());

    // With a profile, one after the other works, and logins are shared.
    folder.write("in.csv", "n\n1\n2\n");
    let args = ["run", "bot.json", "--inputs", "in.csv", "--profile", "own"];
    let (code, _, err) = folder.rado(&args).await;
    assert_eq!(code, 0, "{err}");
    let asked = site.asked.lock().unwrap().clone();
    let cookies: Vec<_> = asked.iter().map(|asked| asked.has_cookie).collect();
    assert_eq!(cookies, [false, true]);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_9_together_entries_are_as_polite_as_one() {
    let site = site().await;
    let folder = Folder::new("polite", &site);
    let bot = std::fs::read_to_string(folder.0.join("bot.json")).unwrap();
    let mut bot: Value = serde_json::from_str(&bot).unwrap();
    bot["settings"] = json!({ "delay": 400 });
    bot["steps"] = json!([
        bot["steps"][0].clone(),
        { "id": "next", "do": "click", "at": "a" },
        { "id": "file", "do": "download", "url": "/file" },
    ]);
    folder.write("bot.json", &bot.to_string());
    folder.write("in.csv", "n\n1\n2\n3\n");
    let args = ["run", "bot.json", "--inputs", "in.csv", "--parallel", "3"];
    let (code, _, err) = folder.rado(&args).await;
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("3 files in files"), "{err}");
    let asked = site.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 9, "{asked:?}");
    // Nine requests are eight delays apart, and it would be two if each entry counted for itself.
    // A slow Chrome sends some of them late, so the time between two says little; that rado gives
    // them turns is tested with `Manners`.
    let all = asked[8].at - asked[0].at;
    assert!(all.as_millis() >= 5 * 400, "{all:?}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn run_6_an_interruption_ends_all_and_keeps_the_rows() {
    let site = site().await;
    let folder = Folder::new("ctrl-c", &site);
    folder.write("in.csv", "n\n1\nslow\nslow\n4\n");
    let args = [
        "run",
        "bot.json",
        "--inputs",
        "in.csv",
        "--parallel",
        "3",
        "--json",
        "--out",
        "out.json",
    ];
    let mut child = folder.command(&args).spawn().unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut said = Vec::new();
    // Both that are quick are done, and both slow ones are under way.
    while said.len() < 2 {
        let line = err.next_line().await.unwrap().expect("two entries end");
        said.push(serde_json::from_str::<Value>(&line).unwrap());
    }
    let pid = child.id().unwrap().to_string();
    let started = Instant::now();
    std::process::Command::new("kill")
        .args(["-INT", &pid])
        .status()
        .unwrap();
    while let Some(line) = err.next_line().await.unwrap() {
        said.push(serde_json::from_str(&line).unwrap());
    }
    assert_eq!(child.wait().await.unwrap().code(), Some(130));
    assert!(started.elapsed().as_secs() < 10);
    let summary = said.last().unwrap();
    assert_eq!(
        (&summary["interrupted"], &summary["rows"]),
        (&json!(true), &json!(4))
    );
    let rows = std::fs::read_to_string(folder.0.join("out.json")).unwrap();
    let rows: Vec<Value> = serde_json::from_str(&rows).unwrap();
    assert_eq!(items(&rows), ["1a", "1b", "4a", "4b"]);
    let runs = folder.runs().await;
    let interrupted = runs.iter().filter(|run| run["interrupted"] == true);
    assert_eq!((runs.len(), interrupted.clone().count()), (4, 2));
    // What those loaded is known too (TRC-6).
    for run in interrupted {
        let id = run["run"].as_str().unwrap();
        let (code, out, _) = folder.rado(&["trace", id, "--requests"]).await;
        assert!(code == 0 && out.contains("document"), "{out}");
    }
}
