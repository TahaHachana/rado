//! Files that bots save, with a real Chrome (RUN-8, STP-11).
#![cfg(feature = "integration")]

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

const PAGES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pages");

/// Serves the example pages, and `routes` with an answer each as it goes over the wire. After one
/// for a path with `open`, the connection stays open.
async fn serve(routes: Vec<(&'static str, Vec<u8>)>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let n = socket.read(&mut request).await.unwrap_or_default();
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
                let route = routes.iter().find(|(p, _)| *p == path);
                let answer = match route {
                    Some((_, answer)) => answer.clone(),
                    None => page(&path),
                };
                let _ = socket.write_all(&answer).await;
                if path.contains("open") {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                }
            });
        }
    });
    base
}

fn page(path: &str) -> Vec<u8> {
    let kind = match path.rsplit('.').next() {
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        _ => "text/html",
    };
    match std::fs::read(format!("{PAGES}{path}")) {
        Ok(file) => sized(kind, &file),
        Err(_) => b"HTTP/1.1 404 No\r\nContent-Length: 4\r\n\r\ngone".to_vec(),
    }
}

fn sized(kind: &str, body: &[u8]) -> Vec<u8> {
    let length = format!("Content-Length: {}", body.len());
    answer(&format!("Content-Type: {kind}\r\n{length}"), body)
}

fn answer(headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!("HTTP/1.1 200 OK\r\n{headers}\r\nConnection: close\r\n\r\n");
    [head.as_bytes(), body].concat()
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rado-save-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// Runs a bot with these steps after opening `page`. Gives the exit code, the rows and the
    /// summary.
    async fn run(&self, page: &str, steps: Value, args: &[&str]) -> (i32, Vec<Value>, Value) {
        let mut all = vec![json!({ "id": "open", "do": "goto", "url": page })];
        all.extend(steps.as_array().unwrap().iter().cloned());
        let bot = json!({
            "rado": 1,
            "name": "files",
            "output": {
                "name": { "type": "string" },
                "file": { "type": "file" },
            },
            "settings": { "timeout": 3000 },
            "steps": all,
        });
        std::fs::write(self.0.join("bot.json"), bot.to_string()).unwrap();
        let run = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(["run", "bot.json", "--json"])
            .args(args)
            .current_dir(&self.0)
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(60), run);
        let out = out.await.expect("it ends").unwrap();
        let lines = |text: &[u8]| -> Vec<Value> {
            let lines = String::from_utf8_lossy(text).into_owned();
            let lines = lines.lines().map(serde_json::from_str);
            lines.map(|line| line.expect("JSON")).collect()
        };
        let mut told = lines(&out.stderr);
        let summary = told.pop().expect("a summary");
        (out.status.code().unwrap(), lines(&out.stdout), summary)
    }

    /// All files in a folder and those in it, by path, with what is in them.
    fn files(&self, name: &str) -> Vec<(String, Vec<u8>)> {
        fn collect(at: &Path, root: &Path, files: &mut Vec<(String, Vec<u8>)>) {
            for entry in std::fs::read_dir(at).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect(&path, root, files);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_string_lossy();
                    files.push((name.replace('\\', "/"), std::fs::read(&path).unwrap()));
                }
            }
        }
        let (root, mut files) = (self.0.join(name), Vec::new());
        collect(&root, &root, &mut files);
        files.sort();
        files
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stp_11_pictures_links_and_what_scripts_make_are_saved() {
    let base = serve(Vec::new()).await;
    let folder = Folder::new("all");
    let steps = json!([
        { "id": "items", "do": "each", "at": ".item", "steps": [
            { "id": "read", "do": "extract", "fields": { "name": { "at": "h2" } } },
            { "id": "picture", "do": "download", "at": "img", "name": "${row.name}", "to": "row.file" },
            { "id": "manual", "do": "download", "at": "a" },
            { "id": "save", "do": "emit" },
        ] },
        { "id": "list", "do": "download", "at": "#export", "click": true, "to": "row.file" },
        { "id": "save-list", "do": "emit" },
        { "id": "again", "do": "download", "url": "/lamp.pdf" },
    ]);
    let page = format!("{base}/catalogue.html");
    let (code, rows, summary) = folder.run(&page, steps, &[]).await;
    assert_eq!(code, 0, "{summary}");
    let run = summary["run"].as_str().unwrap();
    assert_eq!(
        rows,
        [
            json!({ "name": "Lamp", "file": format!("{run}/Lamp.svg") }),
            json!({ "name": "Chair", "file": format!("{run}/Chair.svg") }),
            json!({ "name": null, "file": format!("{run}/catalogue.csv") }),
        ]
    );
    let own = |name: &str| std::fs::read(format!("{PAGES}/{name}")).unwrap();
    let mut expected = [
        ("Chair.svg", own("chair.svg")),
        ("Lamp.svg", own("lamp.svg")),
        ("catalogue.csv", b"name\nLamp\nChair\n".to_vec()),
        ("chair.pdf", own("chair.pdf")),
        ("lamp-2.pdf", own("lamp.pdf")),
        ("lamp.pdf", own("lamp.pdf")),
    ]
    .map(|(name, file)| (format!("{run}/{name}"), file));
    expected.sort();
    assert!(
        folder.files("files") == expected,
        "{:?}",
        names(&folder.files("files"))
    );
    assert_eq!(summary["files"]["saved"], 6);
    let told = Path::new(summary["files"]["folder"].as_str().unwrap());
    assert_eq!(told, Path::new("files").join(run));

    // The trace has the path and size.
    let events = folder.0.join(".rado/runs").join(run).join("events.jsonl");
    let events = std::fs::read_to_string(events).unwrap();
    let mut events = events
        .lines()
        .map(|line| serde_json::from_str(line).unwrap());
    let event: Value = events
        .find(|event: &Value| event["step"] == "list")
        .unwrap();
    let facts = event["facts"].as_object().unwrap();
    assert_eq!(facts["file"], json!(format!("{run}/catalogue.csv")));
    assert_eq!(facts["bytes"], 16);
}

fn names(files: &[(String, Vec<u8>)]) -> Vec<&str> {
    files.iter().map(|(name, _)| name.as_str()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn run_8_a_site_cannot_choose_where_files_go() {
    let named = |name: &str| {
        let kind = format!("text/plain\r\nContent-Disposition: attachment; filename=\"{name}\"");
        sized(&kind, name.as_bytes())
    };
    let base = serve(vec![
        ("/", sized("text/html", b"<a id=js href='javascript:alert(1)'>x</a><a id=file href='file:///etc/hostname'>y</a><a id=data download='../../note.txt' href='data:text/plain,hi%20there'>z</a>")),
        ("/up", named("../../../up.txt")),
        ("/root", named("/etc/cron.d/root")),
        ("/back", named("..\\\\..\\\\back.txt")),
        ("/hidden", named(".bashrc")),
        ("/..%2F..%2Fcoded.txt", sized("text/plain", b"coded")),
    ])
    .await;
    let folder = Folder::new("hostile");
    let mut steps: Vec<_> = ["/up", "/root", "/back", "/hidden", "/..%2F..%2Fcoded.txt"]
        .iter()
        .enumerate()
        .map(|(i, path)| json!({ "id": format!("s{i}"), "do": "download", "url": path }))
        .collect();
    steps.push(json!({ "id": "data", "do": "download", "at": "#data" }));
    steps.push(json!({ "id": "own", "do": "download", "url": "/up", "name": "../../own.txt" }));
    let not = json!([
        { "id": "js", "do": "download", "at": "#js", "onError": "continue" },
        { "id": "file", "do": "download", "at": "#file", "onError": "continue" },
        { "id": "page", "do": "download", "at": "body", "onError": "continue" },
    ]);
    steps.extend(not.as_array().unwrap().iter().cloned());
    let (code, _, summary) = folder
        .run(&base, json!(steps), &["--files", "my files"])
        .await;
    assert_eq!(code, 0, "{summary}");
    assert_eq!(
        (&summary["files"]["saved"], &summary["absorbed"]),
        (&json!(7), &json!(3))
    );
    let run = summary["run"].as_str().unwrap();
    let saved = folder.files(&format!("my files/{run}"));
    assert_eq!(saved.len(), 7, "{:?}", names(&saved));
    for (name, _) in &saved {
        assert!(!name.contains('/') && !name.starts_with('.'), "{name}");
    }
    // Nothing is anywhere else: these, the bot and the trace.
    let outside = folder.files("");
    let mut outside = outside
        .iter()
        .filter(|(name, _)| !name.starts_with(".rado/"));
    let is_known = |name: &str| name == "bot.json" || name.starts_with(&format!("my files/{run}/"));
    assert!(outside.all(|(name, _)| is_known(name)));
}

#[tokio::test(flavor = "multi_thread")]
async fn stp_11_a_file_that_does_not_come_leaves_nothing() {
    let zip = "Content-Type: application/zip\r\n";
    let large = vec![7; 1_200_000];
    let chunk = [
        format!("{:x}\r\n", large.len()).as_bytes(),
        &large,
        b"\r\n0\r\n\r\n",
    ]
    .concat();
    let base = serve(vec![
        ("/", sized("text/html", b"<button>nothing</button>")),
        ("/large", sized("application/zip", &large)),
        (
            "/unsaid",
            answer(&format!("{zip}Transfer-Encoding: chunked"), &chunk),
        ),
        (
            "/open",
            answer(&format!("{zip}Content-Length: 100"), b"start"),
        ),
        (
            "/short",
            answer(&format!("{zip}Content-Length: 100"), b"start"),
        ),
        (
            "/cut",
            answer(
                &format!("{zip}Transfer-Encoding: chunked"),
                b"5\r\nstart\r\n",
            ),
        ),
        ("/none", b"HTTP/1.1 204 No Content\r\n\r\n".to_vec()),
    ])
    .await;
    let cases = [
        (json!({ "url": "/large", "max": 1 }), "too_large"),
        (json!({ "url": "/unsaid", "max": 1 }), "too_large"),
        (json!({ "url": "/open", "timeout": 1000 }), "timeout"),
        (json!({ "url": "/short" }), "download_failed"),
        (json!({ "url": "/cut" }), "download_failed"),
        (json!({ "url": "/none" }), "download_failed"),
        (json!({ "url": "/gone" }), "http_error"),
        (
            json!({ "at": "button", "click": true, "timeout": 1000 }),
            "timeout",
        ),
    ];
    let run = async |(i, (mut step, code)): (usize, (Value, &str))| {
        let folder = Folder::new(&format!("bad-{i}"));
        step["id"] = json!("get");
        step["do"] = json!("download");
        let (exit, _, summary) = folder.run(&base, json!([step]), &[]).await;
        let error = &summary["error"];
        assert_eq!(
            (exit, error["code"].as_str()),
            (1, Some(code)),
            "{step}: {summary}"
        );
        assert!(
            !folder
                .0
                .join("files/")
                .join(summary["run"].as_str().unwrap())
                .exists()
        );
        assert!(summary.get("files").is_none());
        eprintln!("{}", error["message"]);
    };
    // Some at a time, since each has a browser.
    let mut cases = cases.into_iter().enumerate();
    loop {
        let (a, b, c) = (cases.next(), cases.next(), cases.next());
        let one = async |case| {
            if let Some(case) = case {
                run(case).await;
            }
        };
        if a.is_none() {
            break;
        }
        tokio::join!(one(a), one(b), one(c));
    }
}
