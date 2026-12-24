//! `rado run`, with a real Chrome.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

const LIST: &str = "<ul><li>a<li>b<li>c</ul>";

/// A folder for one test, removed at its end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rado-cli-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }

    fn write(&self, name: &str, content: &Value) -> String {
        std::fs::write(self.0.join(name), content.to_string()).unwrap();
        self.path(name)
    }

    /// The folders of the runs in this folder, oldest first.
    fn runs(&self) -> Vec<PathBuf> {
        let Ok(runs) = std::fs::read_dir(self.0.join(".rado/runs")) else {
            return Vec::new();
        };
        let mut runs: Vec<_> = runs.map(|run| run.unwrap().path()).collect();
        runs.sort();
        runs
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A bot that opens the page at `base` and runs `steps` for each item in it.
fn bot(base: &str, steps: Value) -> Value {
    json!({
        "rado": 1,
        "name": "test",
        "inputs": {
            "n": { "type": "integer", "default": 0 },
            "tags": { "type": "list", "items": { "type": "string" } },
        },
        "output": {
            "i": { "type": "integer" },
            "n": { "type": "integer" },
            "tags": { "type": "list", "items": { "type": "string" } },
        },
        "steps": [
            { "id": "open", "do": "goto", "url": base },
            { "id": "items", "do": "each", "at": "li", "steps": steps },
        ],
    })
}

fn emit_all() -> Value {
    json!([
        { "id": "set", "do": "set", "fields": {
            "i": "${loop.index}", "n": "${input.n}", "tags": "${input.tags}" } },
        { "id": "save", "do": "emit" },
    ])
}

/// Runs in the folder of the bot, the first argument, so that traces go there.
fn start(args: &[&str]) -> Child {
    let folder = Path::new(args[0]).parent().filter(|folder| folder.is_dir());
    Command::new(env!("CARGO_BIN_EXE_rado"))
        .current_dir(folder.unwrap_or(Path::new(env!("CARGO_TARGET_TMPDIR"))))
        .arg("run")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap()
}

/// Runs a bot. Returns the exit code, standard output and standard error.
async fn rado(args: &[&str]) -> (i32, String, String) {
    let out = start(args).wait_with_output().await.unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        out.status.code().unwrap(),
        text(out.stdout),
        text(out.stderr),
    )
}

fn lines(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn run_1_rows_go_to_standard_output() {
    let folder = Folder::new("stdout");
    let base = common::serve(&[("/", 200, LIST)]).await;
    let file = folder.write("bot.json", &bot(&base, emit_all()));
    let inputs = folder.write("inputs.json", &json!({ "n": 1, "tags": ["x"] }));
    let (code, out, err) = rado(&[&file, "--inputs", &inputs, "--input", "n=7"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "{\"i\":0,\"n\":7,\"tags\":[\"x\"]}\n\
         {\"i\":1,\"n\":7,\"tags\":[\"x\"]}\n\
         {\"i\":2,\"n\":7,\"tags\":[\"x\"]}\n"
    );
    assert!(err.starts_with("3 rows in "), "{err}");

    let args = [
        &file,
        "--input",
        "tags=[\"a\",\"b\"]",
        "--max-rows",
        "2",
        "--json",
    ];
    let (code, out, err) = rado(&args).await;
    assert_eq!(code, 0, "{err}");
    let rows = lines(&out);
    assert_eq!((rows.len(), &rows[1]["tags"]), (2, &json!(["a", "b"])));
    let summary = &lines(&err)[0];
    assert_eq!(summary["event"], "summary");
    assert_eq!(
        (&summary["ok"], &summary["rows"]),
        (&json!(true), &json!(2))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_2_rows_go_to_a_file() {
    let folder = Folder::new("files");
    let base = common::serve(&[("/", 200, LIST)]).await;
    let file = folder.write("bot.json", &bot(&base, emit_all()));
    for name in ["rows.jsonl", "rows.json", "rows.csv"] {
        let (code, out, err) = rado(&[&file, "--out", &folder.path(name)]).await;
        assert_eq!((code, out.as_str()), (0, ""), "{err}");
    }
    assert_eq!(lines(&folder.read("rows.jsonl")).len(), 3);
    let list: Value = serde_json::from_str(&folder.read("rows.json")).unwrap();
    assert_eq!(list[2]["i"], 2);
    assert_eq!(
        folder.read("rows.csv"),
        "i,n,tags\r\n0,0,\r\n1,0,\r\n2,0,\r\n"
    );
}

#[tokio::test]
async fn run_1_loops_say_why_they_ended() {
    let folder = Folder::new("loop-end");
    let base = common::serve(&[("/", 200, LIST)]).await;
    let mut bot = bot(&base, json!([]));
    bot["steps"] = json!([
        { "id": "open", "do": "goto", "url": base },
        { "id": "pages", "do": "paginate", "next": "#next", "max": 1, "steps": [
            { "id": "save", "do": "emit" },
        ] },
    ]);
    let (code, _, err) = rado(&[&folder.write("bot.json", &bot), "--json"]).await;
    assert_eq!(code, 0, "{err}");
    let expected = json!({
        "event": "loop_end", "step": "pages", "position": "", "reason": "max", "times": 1,
    });
    assert_eq!(lines(&err)[0], expected, "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn run_4_exit_codes() {
    let folder = Folder::new("codes");
    let base = common::serve(&[("/", 200, LIST), ("/gone", 404, "")]).await;
    let bad = |on_error: &str| json!([{ "id": "bad", "do": "goto", "url": "/gone", "onError": on_error }]);

    let fails = folder.write("fails.json", &bot(&base, bad("fail")));
    let (code, _, err) = rado(&[&fails]).await;
    assert_eq!(code, 1);
    assert!(err.contains("error: bad in items[0]: "), "{err}");
    assert!(err.contains("(http_error)"), "{err}");

    let absorbs = folder.write("absorbs.json", &bot(&base, bad("continue")));
    let (code, _, err) = rado(&[&absorbs]).await;
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("0 rows, 3 errors passed over"), "{err}");
    let (code, _, err) = rado(&[&absorbs, "--strict", "--json"]).await;
    assert_eq!(code, 1, "{err}");
    let events = lines(&err);
    assert_eq!(events.len(), 4);
    assert_eq!(events[0]["error"]["position"], "items[0]");
    assert_eq!(
        (&events[3]["ok"], &events[3]["absorbed"]),
        (&json!(false), &json!(3))
    );

    // These are found before a browser is needed.
    for args in [
        &[fails.as_str(), "--input", "n=x"][..],
        &[&fails, "--input", "m=1"],
        &[&fails, "--input", "tags=x"],
        &[&fails, "--inputs", "nothing.json"],
        &[&fails, "--out", "rows.txt"],
        &[&fails, "--out", &fails],
        &["nothing.json"],
    ] {
        let mut args = args.to_vec();
        args.push("--json");
        let (code, out, err) = rado(&args).await;
        assert_eq!((code, out.as_str()), (2, ""), "{args:?} {err}");
        assert_eq!(
            lines(&err)[0]["errors"][0]["code"],
            "invalid_arguments",
            "{args:?}"
        );
    }
    assert!(
        folder.read("fails.json").contains("goto"),
        "--out did not replace the bot"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_does_not_answer_fails_the_run() {
    let folder = Folder::new("nobrowser");
    let file = folder.write("bot.json", &bot("http://127.0.0.1:1", emit_all()));
    let (code, _, err) = rado(&[&file, "--connect", "http://127.0.0.1:1", "--json"]).await;
    assert_eq!(code, 1, "{err}");
    assert_eq!(lines(&err)[0]["error"]["code"], "timeout", "{err}");
}

/// Ctrl-C keeps the rows, ends the Chrome that rado started, and removes its profile.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn run_5_an_interrupted_run_ends_cleanly() {
    let folder = Folder::new("interrupt");
    let base = common::serve(&[("/", 200, LIST), ("/slow", 200, LIST)]).await;
    let mut steps = emit_all();
    // The server never answers in time, so the run would take long.
    let slow = json!({ "id": "slow", "do": "goto", "url": "/slow", "retry": 1000 });
    steps.as_array_mut().unwrap().push(slow);
    let mut bot = bot(&base, steps);
    bot["settings"] = json!({ "navigationTimeout": 200 });
    let file = folder.write("bot.json", &bot);

    for signal in ["-INT", "-TERM"] {
        let mut child = start(&[&file, "--json"]);
        let pid = child.id().unwrap();
        let mut rows = BufReader::new(child.stdout.take().unwrap()).lines();
        let row = rows
            .next_line()
            .await
            .unwrap()
            .expect("rows are not held back");
        assert!(row.starts_with("{\"i\":0"), "{row}");
        let profiles = || {
            let prefix = format!("rado-profile-{pid}-");
            let entries = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten();
            entries
                .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
                .count()
        };
        assert_eq!(profiles(), 1);

        let kill = Command::new("kill")
            .args([signal, &pid.to_string()])
            .status()
            .await;
        assert!(kill.unwrap().success());
        let out = child.wait_with_output().await.unwrap();
        assert_eq!(out.status.code(), Some(130));
        let summary = &lines(&String::from_utf8(out.stderr).unwrap())[0];
        assert_eq!(
            (&summary["interrupted"], &summary["rows"]),
            (&json!(true), &json!(1))
        );
        assert_eq!(profiles(), 0);
        let running = Command::new("pgrep")
            .args(["-f", &format!("rado-profile-{pid}-")])
            .status()
            .await;
        assert!(!running.unwrap().success(), "Chrome is still running");
    }
}

/// The bot gets a tab of its own in a browser that was joined, and leaves the others alone.
#[tokio::test(flavor = "multi_thread")]
async fn run_5_a_joined_browser_stays_open() {
    let folder = Folder::new("connect");
    let base = common::serve(&[
        ("/", 200, LIST),
        ("/mine", 200, "<h1>mine</h1>"),
        ("/popup", 200, "<a href=/mine target=_blank>open</a>"),
    ])
    .await;
    let chrome = rado_cdp::launch::finder::resolve(
        None,
        rado_cdp::LaunchOptions::default()
            .executable_path
            .as_deref(),
    )
    .unwrap();
    let mut chrome = Command::new(chrome)
        .args([
            "--headless=new",
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-sandbox",
        ])
        .arg(format!("--user-data-dir={}", folder.path("profile")))
        .arg(format!("{base}/mine"))
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut log = BufReader::new(chrome.stderr.take().unwrap()).lines();
    let address = loop {
        let line = log.next_line().await.unwrap().expect("an address");
        if let Some(address) = line.strip_prefix("DevTools listening on ") {
            break address.trim().to_owned();
        }
    };
    tokio::spawn(async move { while let Ok(Some(_)) = log.next_line().await {} });

    let mut bot = bot(&base, emit_all());
    bot["settings"] = json!({ "locale": "fr-FR", "block": { "types": ["image"] } });
    let file = folder.write("bot.json", &bot);
    for _ in 0..2 {
        let (code, out, err) = rado(&[&file, "--connect", &address]).await;
        assert_eq!(code, 0, "{err}");
        assert_eq!(out.lines().count(), 3);
        assert!(err.contains("--connect: locale\n"), "{err}");
    }

    // Interrupted in a tab of its own, after a click opened another.
    #[cfg(unix)]
    {
        let steps = json!([
            { "id": "open", "do": "goto", "url": "/popup" },
            { "id": "popup", "do": "click", "at": "a" },
            { "id": "tab", "do": "visit", "at": "a", "steps": [
                { "id": "save", "do": "emit" },
                { "id": "long", "do": "wait", "ms": 60000 },
            ] },
        ]);
        let mut interrupted = self::bot(&base, steps.clone());
        interrupted["steps"] = steps;
        interrupted["steps"][0]["url"] = json!(format!("{base}/popup"));
        let file = folder.write("interrupted.json", &interrupted);
        let mut child = start(&[&file, "--connect", &address]);
        let pid = child.id().unwrap().to_string();
        let mut rows = BufReader::new(child.stdout.take().unwrap()).lines();
        rows.next_line().await.unwrap().expect("a row");
        let kill = Command::new("kill").args(["-INT", &pid]).status().await;
        assert!(kill.unwrap().success());
        assert_eq!(child.wait().await.unwrap().code(), Some(130));
    }

    let browser = rado_cdp::connect(&address, Default::default())
        .await
        .unwrap();
    let context = browser.default_context(Default::default()).await.unwrap();
    let tabs: Vec<_> = context.pages().iter().map(|page| page.url()).collect();
    assert_eq!(tabs, [format!("{base}/mine")]);
    browser.disconnect().await.unwrap();
    assert!(
        chrome.try_wait().unwrap().is_none(),
        "Chrome is still running"
    );
    chrome.kill().await.unwrap();
}

/// A login bot's password appears nowhere, whether the bot works or fails.
#[tokio::test(flavor = "multi_thread")]
async fn saf_1_secrets_are_in_no_output() {
    let folder = Folder::new("secret");
    let secret = "hunter2 &\"<ü";
    let login = "<form action=/echo><input name=user><input name=password type=password>
        <button>in</button></form><p id=p></p><script>
        document.querySelector('[name=password]').oninput = (e) => p.textContent = e.target.value
        </script>";
    let base = common::serve(&[("/", 200, login)]).await;
    let mut bot = bot(&base, json!([]));
    bot["inputs"] = json!({ "password": { "type": "string", "required": true, "secret": true } });
    bot["output"] = json!({ "t": { "type": "string" }, "url": { "type": "string" } });
    bot["settings"] = json!({ "timeout": 300 });
    bot["steps"] = json!([
        { "id": "open", "do": "goto", "url": base },
        { "id": "fill", "do": "fill", "at": "[name=password]", "value": "${input.password}" },
        { "id": "read", "do": "extract", "fields": {
            "t": { "at": "#p", "get": "html" }, "url": { "at": "#p" } } },
        { "id": "one", "do": "emit" },
        { "id": "text", "do": "click", "at": "p:text_is('${input.password}!')", "onError": "continue" },
        { "id": "throw", "do": "js", "code": "throw new Error(input.password)", "onError": "continue" },
        { "id": "send", "do": "press", "key": "Enter", "at": "[name=password]" },
        { "id": "url", "do": "js", "code": "location.href + document.body.textContent", "to": "row.url" },
        { "id": "two", "do": "emit" },
        // The error has the page's URL, and that has the password.
        { "id": "gone", "do": "click", "at": "#gone", "onError": "continue" },
        { "id": "end", "do": "fail", "message": "with ${input.password}" },
    ]);
    let file = folder.write("bot.json", &bot);
    let password = folder.path("password");
    std::fs::write(&password, format!("{secret}\n")).unwrap();
    let run = async |variable: (&str, &str), args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_rado"))
            .current_dir(&folder.0)
            .args(["run", &file])
            .args(args)
            .env(variable.0, variable.1)
            .output()
            .await
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    let password = password.to_string();
    for (variable, args) in [
        (("RADO_SECRET_PASSWORD", secret), &[][..]),
        (
            ("RADO_SECRET_PASSWORD_FILE", password.as_str()),
            &["--json"],
        ),
    ] {
        let (code, out, err) = run(variable, args).await;
        assert_eq!(code, Some(1), "{err}");
        assert_eq!(out.lines().count(), 2, "{err}");
        assert!(
            out.contains("***") && err.contains("with ***"),
            "{out} {err}"
        );
        let has_url = err.contains("password=***");
        assert_eq!(has_url, args.contains(&"--json"), "{err}");
        assert!(
            !out.contains("hunter") && !err.contains("hunter"),
            "{out} {err}"
        );
    }
    let runs = folder.runs();
    assert_eq!(runs.len(), 2);
    for run in runs {
        for name in ["bot.json", "events.jsonl", "rows.jsonl", "summary.json"] {
            let text = std::fs::read_to_string(run.join(name)).unwrap();
            assert!(!text.contains("hunter"), "{name}: {text}");
        }
    }

    // Missing, and given where others can see it.
    let (code, _, err) = run(("OTHER", ""), &[]).await;
    assert_eq!(code, Some(2));
    assert!(err.contains("RADO_SECRET_PASSWORD"), "{err}");
    let given = format!("password={secret}");
    let (_, _, err) = run(("OTHER", ""), &["--input", &given]).await;
    assert!(err.contains("warning: other programs can see"), "{err}");
    assert!(!err.contains("hunter"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn trc_1_every_run_leaves_a_trace() {
    let folder = Folder::new("trace");
    let base = common::serve(&[("/", 200, LIST), ("/gone", 404, "")]).await;
    let mut steps = emit_all();
    let gone = json!({ "id": "gone", "do": "goto", "url": "/gone" });
    let last = json!({ "id": "last", "do": "if", "when": { "equals": ["${loop.index}", 1] }, "steps": [gone] });
    steps.as_array_mut().unwrap().push(last);
    let file = folder.write("bot.json", &bot(&base, steps));
    let out = folder.path("rows.csv");
    let (code, _, err) = rado(&[&file, "--out", &out, "--input", "n=4"]).await;
    assert_eq!(code, 1, "{err}");

    let runs = folder.runs();
    assert_eq!(runs.len(), 1);
    let id = runs[0].file_name().unwrap().to_str().unwrap();
    let shown = Path::new(".rado/runs").join(id);
    assert!(
        err.ends_with(&format!("trace: {}\n", shown.display())),
        "{err}"
    );
    let read = |name: &str| std::fs::read_to_string(runs[0].join(name)).unwrap();
    assert_eq!(read("bot.json"), folder.read("bot.json"));
    assert_eq!(lines(&read("rows.jsonl")).len(), 2);
    assert_eq!(
        lines(&read("rows.jsonl"))[1],
        json!({ "i": 1, "n": 4, "tags": null })
    );
    let summary: Value = serde_json::from_str(&read("summary.json")).unwrap();
    assert_eq!(
        (&summary["run"], &summary["bot"]),
        (&json!(id), &json!("test"))
    );
    assert_eq!(
        (&summary["ok"], &summary["rows"]),
        (&json!(false), &json!(2))
    );
    assert_eq!(summary["inputs"], json!({ "n": 4, "tags": null }));
    assert_eq!(summary["error"]["code"], "http_error");
    let events = lines(&read("events.jsonl"));
    let kinds = |kind: &str| events.iter().filter(|e| e["event"] == kind).count();
    // Two iterations of three steps, and what is around them.
    assert_eq!((kinds("start"), kinds("step"), kinds("row")), (3, 9, 2));
    let row = events.iter().find(|e| e["event"] == "row").unwrap();
    let set = events.iter().find(|e| e["step"] == "set").unwrap();
    assert_eq!(
        row["from"],
        json!({ "i": [set["n"]], "n": [set["n"]], "tags": [set["n"]] })
    );

    let (_, _, err) = rado(&[&file, "--trace", "off"]).await;
    assert!(!err.contains("trace"), "{err}");
    assert_eq!(folder.runs(), runs);
    // TRC-5
    rado(&[&file, "--keep", "1"]).await;
    let left = folder.runs();
    assert_eq!(left.len(), 1);
    assert_ne!(left, runs);
}

#[tokio::test(flavor = "multi_thread")]
async fn trc_1_a_killed_run_can_be_read() {
    let folder = Folder::new("killed");
    let base = common::serve(&[("/", 200, LIST)]).await;
    let mut steps = emit_all();
    let wait = json!({ "id": "wait", "do": "wait", "ms": 60000 });
    steps.as_array_mut().unwrap().push(wait);
    let file = folder.write("bot.json", &bot(&base, steps));
    let mut child = start(&[&file]);
    let pid = child.id().unwrap();
    let mut rows = BufReader::new(child.stdout.take().unwrap()).lines();
    rows.next_line().await.unwrap().unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    child.kill().await.unwrap();

    let run = folder.runs().remove(0);
    let read = |name: &str| std::fs::read_to_string(run.join(name)).unwrap();
    let events = lines(&read("events.jsonl"));
    let steps: Vec<_> = events.iter().map(|e| e["step"].clone()).collect();
    assert_eq!(
        Value::from(steps),
        json!(["open", "items", "set", null, "save"])
    );
    assert_eq!(lines(&read("rows.jsonl")).len(), 1);
    let summary: Value = serde_json::from_str(&read("summary.json")).unwrap();
    assert_eq!(summary.get("ok"), None);

    // It could not remove its profile.
    let profile = format!("rado-profile-{pid}-");
    for entry in std::fs::read_dir(std::env::temp_dir()).unwrap().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&profile) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn trc_1_a_run_goes_on_without_a_trace() {
    let folder = Folder::new("no-trace");
    let base = common::serve(&[("/", 200, LIST)]).await;
    let file = folder.write("bot.json", &bot(&base, emit_all()));
    std::fs::write(folder.path(".rado"), "").unwrap();
    let (code, out, err) = rado(&[&file]).await;
    assert_eq!((code, out.lines().count()), (0, 3), "{err}");
    assert!(
        err.starts_with("warning: cannot keep a trace of this run: "),
        "{err}"
    );
}
