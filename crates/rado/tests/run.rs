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
    let slow = json!({ "id": "slow", "do": "goto", "url": "/slow", "timeout": 200, "retry": 1000 });
    steps.as_array_mut().unwrap().push(slow);
    let file = folder.write("bot.json", &bot(&base, steps));

    for signal in ["-INT", "-TERM"] {
        let mut child = start(&[&file, "--json"]);
        let pid = child.id().unwrap();
        let mut rows = BufReader::new(child.stdout.take().unwrap()).lines();
        let Some(row) = rows.next_line().await.unwrap() else {
            let out = child.wait_with_output().await.unwrap();
            panic!("no row: {}", String::from_utf8_lossy(&out.stderr));
        };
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
        ("/rows", 200, "ATTACHMENT:rows.csv:a,b"),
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

    // A file with an address can be saved; one that the page offers is the person's.
    let mut saving = self::bot(&base, emit_all());
    saving["steps"] = json!([
        { "id": "open", "do": "goto", "url": base },
        { "id": "rows", "do": "download", "url": "/rows" },
        { "id": "offered", "do": "download", "at": "li", "click": true },
    ]);
    let file = folder.write("saving.json", &saving);
    let files = folder.path("files");
    let (code, _, err) = rado(&[&file, "--connect", &address, "--files", &files]).await;
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("offered: in a browser joined with --connect"),
        "{err}"
    );
    assert!(err.contains("1 file in "), "{err}");
    let run = std::fs::read_dir(&files).unwrap().next().unwrap().unwrap();
    let saved = std::fs::read_to_string(run.path().join("rows.csv")).unwrap();
    assert_eq!(saved, "a,b");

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
        for file in std::fs::read_dir(run.join("files")).unwrap() {
            // A picture cannot be searched, so there is none: the password is on every page.
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            assert!(!text.contains("hunter"), "{text}");
        }
        let events = lines(&std::fs::read_to_string(run.join("events.jsonl")).unwrap());
        let failed = events.iter().filter(|e| e["error"].is_object());
        let why: Vec<_> = failed.map(|e| &e["noScreenshot"]).collect();
        assert_eq!(why, [&json!("a secret is on the page"); 4]);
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
    let (_, tree) = trace(&folder, &[]).await;
    assert!(tree.contains("test: did not end\n"), "{tree}");
    assert!(tree.contains("items (each) #2  did not end"), "{tree}");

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

/// Runs a bot, and gives the folder of its run and its events that ended a step.
async fn traced(folder: &Folder, bot: &Value, args: &[&str]) -> (PathBuf, Vec<Value>) {
    let file = folder.write("bot.json", bot);
    let mut all = vec![file.as_str(), "--keep", "1"];
    all.extend(args);
    let (_, _, err) = rado(&all).await;
    let run = folder.runs().pop().unwrap_or_else(|| panic!("{err}"));
    let mut events = lines(&std::fs::read_to_string(run.join("events.jsonl")).unwrap());
    events.retain(|event| event["event"] == "step");
    (run, events)
}

#[tokio::test(flavor = "multi_thread")]
async fn trc_3_the_page_is_kept_at_errors() {
    let folder = Folder::new("page");
    let item = "<h1>Item</h1><div id=host></div><script>
        host.attachShadow({ mode: 'open' }).innerHTML = '<i>shade</i>';
        console.warn('careful', 5); fetch('/gone'); setTimeout(() => { throw new Error('oops') })
        </script>";
    let base = common::serve(&[
        ("/", 200, "<h1>List</h1><a href=/item>x</a>"),
        ("/item", 200, item),
        ("/gone", 404, "<h1>No such page</h1>"),
    ])
    .await;
    let mut bot = bot(&base, json!([]));
    bot["settings"] = json!({ "timeout": 400 });
    bot["steps"] = json!([
        { "id": "open", "do": "goto", "url": base },
        { "id": "look", "do": "visit", "at": "a", "onError": "continue", "steps": [
            { "id": "title", "do": "extract", "fields": { "tags": { "at": "h1", "all": true } } },
            { "id": "buy", "do": "click", "at": "#buy", "retry": 1 } ] },
        { "id": "dead", "do": "visit", "url": "/gone", "onError": "continue", "steps": [
            { "id": "never", "do": "wait", "ms": 1 }] },
        { "id": "end", "do": "fail" },
    ]);
    let (run, events) = traced(&folder, &bot, &[]).await;
    let event = |id: &str| events.iter().find(|e| e["step"] == id).unwrap();
    let read = |id: &str, kind: &str| {
        let name = event(id)["files"][kind]
            .as_str()
            .unwrap_or_else(|| panic!("{}", event(id)));
        std::fs::read(run.join(name)).unwrap()
    };
    let text = |id: &str, kind: &str| String::from_utf8(read(id, kind)).unwrap();

    // The visited tab, though it closed soon after.
    assert!(read("buy", "screenshot").starts_with(b"\x89PNG"));
    assert!(text("buy", "html").contains("<h1>Item</h1>"));
    let log: Value = serde_json::from_str(&text("buy", "log")).unwrap();
    assert_eq!(log["url"], format!("{base}/item"));
    let requests = log["requests"].as_array().unwrap();
    assert_eq!(requests[0]["url"], format!("{base}/item"));
    let gone = requests.iter().find(|r| r["url"] == format!("{base}/gone"));
    assert_eq!(gone.unwrap()["status"], 404, "{log}");
    let console = log["console"].to_string();
    assert!(
        console.contains("careful") && console.contains("oops"),
        "{log}"
    );
    // The page of a visit that failed itself, and the first page at the end.
    assert!(text("dead", "html").contains("No such page"));
    assert!(text("end", "html").contains("<h1>List</h1>"));
    // Only those that failed themselves have files.
    for id in ["open", "title", "look"] {
        assert_eq!(event(id).get("files"), None, "{id}");
    }
    assert_eq!(std::fs::read_dir(run.join("files")).unwrap().count(), 9);

    let (run, events) = traced(&folder, &bot, &["--trace", "full"]).await;
    for event in &events {
        assert!(event["files"]["screenshot"].is_string(), "{event}");
        let name = event["files"]["html"].as_str().unwrap();
        assert!(run.join(name).is_file(), "{event}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn trc_3_only_the_first_errors_of_a_step_have_files() {
    let folder = Folder::new("limit");
    let base = common::serve(&[("/", 200, &"<li>x".repeat(12))]).await;
    let bad =
        |on_error: &str| json!({ "id": "bad", "do": "click", "at": "b", "onError": on_error });
    let mut bot = bot(&base, json!([bad("continue")]));
    bot["settings"] = json!({ "timeout": 20 });
    // It fails 14 more times, and only the last ends the run.
    let last = json!({ "id": "last", "do": "within", "at": "li", "retry": 13, "steps": [
        { "id": "worse", "do": "click", "at": "b" }] });
    bot["steps"].as_array_mut().unwrap().push(last);
    let (_, events) = traced(&folder, &bot, &[]).await;
    let kept = |id: &str| -> Vec<_> {
        let events = events.iter().filter(|e| e["step"] == id);
        events.map(|e| e.get("files").is_some()).collect()
    };
    let first = |n: usize, all: usize| -> Vec<_> { (0..all).map(|i| i < n).collect() };
    assert_eq!(kept("bad"), first(10, 12));
    let mut worse = first(10, 14);
    worse[13] = true;
    assert_eq!(kept("worse"), worse);
}

/// A password that is only in a field, or in a frame, is not in the page's HTML.
#[tokio::test(flavor = "multi_thread")]
async fn saf_1_no_screenshot_while_a_secret_is_on_the_page() {
    let folder = Folder::new("screenshot");
    let base = common::serve(&[
        ("/", 200, "<input type=password><iframe src=/frame></iframe><button onclick=\"document.querySelector('input').value = ''\">x</button>"),
        ("/frame", 200, "<input id=in>"),
    ])
    .await;
    let mut bot = bot(&base, json!([]));
    bot["inputs"] = json!({ "p": { "type": "string", "secret": true } });
    bot["output"] = json!({});
    bot["settings"] = json!({ "timeout": 100 });
    let bad = |id: &str| json!({ "id": id, "do": "click", "at": "b", "onError": "continue" });
    bot["steps"] = json!([
        { "id": "open", "do": "goto", "url": base },
        bad("before"),
        { "id": "fill", "do": "fill", "at": "input", "value": "${input.p}" },
        bad("field"),
        { "id": "clear", "do": "click", "at": "button" },
        bad("cleared"),
        { "id": "inner", "do": "fill", "at": "iframe >> #in", "value": "${input.p}", "timeout": 5000 },
        bad("frame"),
    ]);
    let (_, events) = traced(&folder, &bot, &["--input", "p=hunter22"]).await;
    for (id, shown) in [
        ("before", true),
        ("field", false),
        ("cleared", true),
        ("frame", false),
    ] {
        let event = events.iter().find(|e| e["step"] == id).unwrap();
        assert_eq!(event["files"]["screenshot"].is_string(), shown, "{event}");
        assert_eq!(event["noScreenshot"].is_string(), !shown, "{event}");
    }
}

/// Runs `rado trace` in `folder`. Returns the exit code and what it printed.
async fn trace(folder: &Folder, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_rado"))
        .current_dir(&folder.0)
        .arg("trace")
        .args(args)
        .output()
        .await
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        out.status.code().unwrap(),
        text(out.stdout) + &text(out.stderr),
    )
}

/// The steps in a tree, with their indents and without what they did.
fn outline(tree: &str) -> Vec<String> {
    let lines = tree
        .lines()
        .filter(|l| l.contains(") #") || l.trim().starts_with(['[', '.']));
    lines
        .map(|l| l.split(" (").next().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn trc_4_a_run_is_shown_as_a_tree() {
    let folder = Folder::new("tree");
    // Two of 1,000 items have no price, and one tries to change the terminal.
    let items = (0..1000).map(|i| match i {
        500 | 700 => format!("<li><i>{i}</i>"),
        _ => format!("<li><i>{i}\u{1b}]0;x\u{7}</i><b>{i}.5</b>"),
    });
    let base = common::serve(&[("/", 200, &items.collect::<String>())]).await;
    let mut bot = bot(&base, json!([]));
    bot["output"] = json!({ "name": { "type": "string" }, "price": { "type": "number" } });
    bot["settings"] = json!({ "timeout": 50 });
    bot["steps"][1]["steps"] = json!([
        { "id": "name", "do": "extract", "fields": { "name": { "at": "i" } } },
        { "id": "price", "do": "extract", "onError": "skip", "fields": { "price": { "at": "b" } } },
        { "id": "save", "do": "emit" },
    ]);
    let file = folder.write("bot.json", &bot);
    let (code, _, err) = rado(&[&file, "--trace", "basic"]).await;
    assert_eq!(code, 0, "{err}");

    let (code, tree) = trace(&folder, &[]).await;
    assert_eq!(code, 0, "{tree}");
    assert!(
        tree.lines()
            .next()
            .unwrap()
            .contains("test: ok, 998 rows, 2 errors passed over")
    );
    assert!(
        !tree.contains('\u{1b}') && !tree.contains('\u{7}'),
        "{tree}"
    );
    let iteration = |i: usize, steps: &[&str]| {
        let mut lines = vec![format!("  [{i}]")];
        lines.extend(steps.iter().map(|id| format!("    {id}")));
        lines
    };
    let all = ["name", "price", "save"];
    let expected = [
        vec!["open".into(), "items".into()],
        iteration(0, &all),
        iteration(1, &all),
        iteration(2, &all),
        vec!["  ... 497 more".into()],
        iteration(500, &all[..2]),
        vec!["  ... 199 more".into()],
        iteration(700, &all[..2]),
        vec!["  ... 299 more".into()],
    ];
    assert_eq!(outline(&tree), expected.concat(), "{tree}");
    assert!(
        tree.contains("ABSORBED: price: nothing matched b within 50 ms"),
        "{tree}"
    );

    let (_, failed) = trace(&folder, &["--failed"]).await;
    let expected = ["items", "  [500]", "    price", "  [700]", "    price"];
    assert_eq!(outline(&failed), expected, "{failed}");
    let (_, at) = trace(&folder, &["--at", "items[40]", "--step", "price"]).await;
    assert_eq!(outline(&at), ["items", "  [40]", "    price"], "{at}");
    // The 501st item gave no row.
    let (_, row) = trace(&folder, &["--row", "501"]).await;
    let expected = ["items", "  [501]", "    name", "    price", "    save"];
    assert_eq!(outline(&row), expected, "{row}");
    assert!(row.contains("\n  price: 501.5  from price #"), "{row}");
    let (_, none) = trace(&folder, &["--step", "nothing"]).await;
    assert!(none.ends_with("no step is like that\n"), "{none}");

    // For programs.
    let (_, json) = trace(&folder, &["--row", "501", "--json"]).await;
    let kinds: Vec<_> = lines(&json).iter().map(|e| e["event"].clone()).collect();
    assert_eq!(Value::from(kinds), json!(["step", "step", "row", "step"]));
    let (_, json) = trace(&folder, &["--failed", "--json"]).await;
    let n = lines(&json)[0]["n"].to_string();
    let (_, event) = trace(&folder, &["--event", &n]).await;
    assert!(event.contains("\"code\": \"not_found\""), "{event}");
    let picture = event.lines().find(|line| line.ends_with(".png")).unwrap();
    assert!(folder.0.join(picture.trim()).is_file(), "{event}");
    let (_, json) = trace(&folder, &["--list", "--json"]).await;
    let id = lines(&json)[0]["run"].as_str().unwrap().to_owned();

    // A run by the start of its id, or its folder.
    for run in [&id[..10], &format!(".rado/runs/{id}")] {
        assert_eq!(trace(&folder, &[run]).await, (0, tree.clone()));
    }
    let (_, list) = trace(&folder, &["--list"]).await;
    assert!(
        list.starts_with(&format!("{id}  test: ok, 998 rows")),
        "{list}"
    );
    for wrong in [&["x"][..], &["--row", "999"], &["--event", "99999"]] {
        let (code, message) = trace(&folder, wrong).await;
        assert_eq!(code, 2, "{message}");
        assert!(message.starts_with("error: "), "{message}");
    }
    let (code, message) = trace(&folder, &["x", "--json"]).await;
    assert_eq!((code, &lines(&message)[0]["ok"]), (2, &json!(false)));
}
