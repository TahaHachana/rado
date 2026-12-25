//! Files that bots save, with a real Chrome (RUN-8, STP-11).
#![cfg(feature = "integration")]

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

const PAGES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pages");

/// Serves the example pages, and `routes` with an answer each as it goes over the wire. After one
/// for a path with `open`, the connection stays open, and one with `slow` takes half a second.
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
                if path.contains("slow") {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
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
            "inputs": { "key": { "type": "string", "secret": true } },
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
            .env("RADO_SECRET_KEY", "hunter2-secret")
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

fn inflated(bytes: &[u8]) -> Vec<u8> {
    let mut plain = Vec::new();
    let mut reader = flate2::read::ZlibDecoder::new(bytes);
    std::io::Read::read_to_end(&mut reader, &mut plain).unwrap();
    plain
}

/// A PNG as Chrome makes them: 8 bits for each of red, green and blue, not interlaced.
struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Picture {
    fn read(png: &[u8]) -> Self {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let number = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let (width, height) = (number(16), number(20));
        assert_eq!(png[24..29], [8, 2, 0, 0, 0], "another kind of PNG");
        let (mut at, mut data) = (8, Vec::new());
        while at < png.len() {
            let body = &png[at + 8..at + 8 + number(at)];
            if &png[at + 4..at + 8] == b"IDAT" {
                data.extend_from_slice(body);
            }
            at += body.len() + 12;
        }
        // Each row starts with how it differs from what is left of it and above it.
        let mut pixels: Vec<u8> = Vec::new();
        let mut above = vec![0; width * 3];
        for row in inflated(&data).chunks(width * 3 + 1) {
            let mut line = row[1..].to_vec();
            for i in 0..line.len() {
                let up = i32::from(above[i]);
                let (left, corner) = match i {
                    0..3 => (0, 0),
                    _ => (i32::from(line[i - 3]), i32::from(above[i - 3])),
                };
                let guess = match row[0] {
                    0 => 0,
                    1 => left,
                    2 => up,
                    3 => (left + up) / 2,
                    _ => {
                        let sum = left + up - corner;
                        let nearest = [left, up, corner];
                        nearest.into_iter().min_by_key(|v| (sum - v).abs()).unwrap()
                    }
                };
                line[i] = line[i].wrapping_add(guess as u8);
            }
            pixels.extend(&line);
            above = line;
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn color(&self, x: usize, y: usize) -> [u8; 3] {
        let at = (y * self.width + x) * 3;
        self.pixels[at..at + 3].try_into().unwrap()
    }
}

/// The text of a PDF by Chrome with one font.
fn pdf_text(pdf: &[u8]) -> String {
    let find = |from: usize, what: &[u8]| {
        let mut parts = pdf[from..].windows(what.len());
        parts.position(|part| part == what).map(|at| from + at)
    };
    let (mut at, mut streams) = (0, Vec::new());
    while let Some(start) = find(at, b"stream\n") {
        let end = find(start, b"endstream").unwrap();
        // Those of the font and of pictures are not text.
        if pdf[start + 7] == 0x78 {
            let plain = inflated(&pdf[start + 7..end]);
            streams.push(String::from_utf8_lossy(&plain).into_owned());
        }
        at = end + 9;
    }
    let code = |hex: &str| u32::from_str_radix(hex, 16).unwrap();
    let map = streams.iter().find(|s| s.contains("begincmap")).unwrap();
    let mut letters = std::collections::HashMap::new();
    let codes = regex::Regex::new(r"(?m)^<(\w+)>(?: <(\w+)>)? <(\w+)>$").unwrap();
    let (_, map) = map.split_once("endcodespacerange").unwrap();
    for found in codes.captures_iter(map) {
        let first = code(&found[1]);
        let last = found.get(2).map_or(first, |last| code(last.as_str()));
        for i in first..=last {
            letters.insert(i, char::from_u32(code(&found[3]) + i - first).unwrap());
        }
    }
    let shown = regex::Regex::new(r"<(\w+)>").unwrap();
    let pages = streams.iter().filter(|s| s.contains("BT\n"));
    let glyphs = pages.flat_map(|page| shown.captures_iter(page));
    let glyphs = glyphs.flat_map(|found| {
        let hex = found[1].to_owned();
        let codes = (0..hex.len()).step_by(4).map(|i| code(&hex[i..i + 4]));
        codes.collect::<Vec<_>>()
    });
    glyphs.filter_map(|glyph| letters.get(&glyph)).collect()
}

/// A blue window with a red box below it.
const COLORS: &[u8] = b"<!doctype html><style>
    body { margin: 0; background: #00f; font-family: sans-serif }
    #box { position: absolute; left: 40.5px; top: 1500px; width: 300px; height: 900px; background: #f00 }
    #end { position: absolute; top: 2990px; height: 10px; width: 10px; background: #0f0 }
    </style><h1>Hello paper</h1><div id=box></div><div id=end></div><div id=none hidden>x</div>";

#[tokio::test(flavor = "multi_thread")]
async fn stp_12_pictures_and_pdfs_show_the_page() {
    let base = serve(vec![("/", sized("text/html", COLORS))]).await;
    let folder = Folder::new("pictures");
    let steps = json!([
        { "id": "window", "do": "screenshot", "to": "row.file" },
        { "id": "save", "do": "emit" },
        { "id": "full", "do": "screenshot", "full": true, "name": "a/b" },
        { "id": "box", "do": "screenshot", "at": "#box" },
        { "id": "again", "do": "screenshot", "at": "#box" },
        { "id": "a4", "do": "pdf" },
        { "id": "side", "do": "pdf", "paper": "letter", "landscape": true, "name": "side.pdf" },
        { "id": "none", "do": "screenshot", "at": "#none", "timeout": 500, "onError": "continue" },
    ]);
    let (code, rows, summary) = folder.run(&base, steps, &[]).await;
    assert_eq!((code, &summary["absorbed"]), (0, &json!(1)), "{summary}");
    let run = summary["run"].as_str().unwrap();
    assert_eq!(rows[0]["file"], json!(format!("{run}/window.png")));
    let files = folder.files(&format!("files/{run}"));
    let expected = [
        "a4.pdf",
        "a_b.png",
        "again.png",
        "box.png",
        "side.pdf",
        "window.png",
    ];
    assert_eq!(names(&files), expected);
    let file = |name: &str| &files.iter().find(|(n, _)| n == name).unwrap().1;

    let (blue, red, green) = ([0, 0, 255], [255, 0, 0], [0, 255, 0]);
    let window = Picture::read(file("window.png"));
    assert_eq!(window.size(), (1280, 720));
    assert_eq!(window.color(600, 600), blue);
    let full = Picture::read(file("a_b.png"));
    assert_eq!(full.height, 3000);
    let at = [(10, 1600), (100, 1600), (100, 2399), (100, 2401), (5, 2995)];
    assert_eq!(
        at.map(|(x, y)| full.color(x, y)),
        [blue, red, red, blue, green]
    );
    // It is larger than the window, and starts in the middle of a pixel.
    for name in ["box.png", "again.png"] {
        let part = Picture::read(file(name));
        assert_eq!(part.size(), (301, 900), "{name}");
        let at = [(2, 0), (298, 0), (2, 899), (298, 899), (150, 450)];
        assert_eq!(at.map(|(x, y)| part.color(x, y)), [red; 5], "{name}");
    }

    // The sizes are in 1/72 inch, and Chrome rounds them.
    let media = regex::Regex::new(r"/MediaBox ?\[0 0 ([\d.]+) ([\d.]+)\]").unwrap();
    for (name, width, height) in [("a4.pdf", 595.3, 841.9), ("side.pdf", 792.0, 612.0)] {
        let pdf = file(name);
        let plain = String::from_utf8_lossy(pdf);
        let paper = media.captures(&plain).expect("the size of the paper");
        let size = [1, 2].map(|i| paper[i].parse::<f64>().unwrap());
        assert!(
            (size[0] - width).abs() < 1.0 && (size[1] - height).abs() < 1.0,
            "{size:?}"
        );
        assert_eq!(pdf_text(pdf).replace(' ', ""), "Hellopaper", "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stp_12_a_secret_is_in_no_file() {
    let page = b"<input id=key><iframe srcdoc='<input>'></iframe>";
    let base = serve(vec![("/", sized("text/html", page))]).await;
    for (i, step) in [json!({ "do": "screenshot" }), json!({ "do": "pdf" })]
        .into_iter()
        .enumerate()
    {
        let folder = Folder::new(&format!("secret-{i}"));
        let mut steps = vec![
            json!({ "id": "fill", "do": "fill", "at": "#key", "value": "${input.key}" }),
            step,
        ];
        steps[1]["id"] = json!("get");
        let (code, _, summary) = folder.run(&base, json!(steps), &[]).await;
        assert_eq!(
            (code, &summary["error"]["code"]),
            (1, &json!("secret_visible")),
            "{summary}"
        );
        assert!(summary.get("files").is_none());
        assert!(
            !folder
                .0
                .join("files")
                .join(summary["run"].as_str().unwrap())
                .exists()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stp_12_pictures_of_the_page_are_waited_for() {
    // One comes half a second later, and one never does.
    let page = |src: &str| {
        let page = format!("<body style='margin:0'><img id=i width=200 height=200 src='{src}'>");
        sized("text/html", page.as_bytes())
    };
    let red = b"<svg xmlns='http://www.w3.org/2000/svg' width='200' height='200'><rect width='200' height='200' fill='#f00'/></svg>";
    let base = serve(vec![
        ("/late", page("/slow.svg")),
        ("/never", page("/open.svg")),
        ("/slow.svg", sized("image/svg+xml", red)),
        (
            "/open.svg",
            answer(
                "Content-Type: image/svg+xml\r\nContent-Length: 500",
                b"<svg",
            ),
        ),
    ])
    .await;
    let folder = Folder::new("waiting");
    let steps = json!([
        { "id": "late", "do": "screenshot", "at": "#i" },
        { "id": "open-never", "do": "goto", "url": "/never" },
        { "id": "never", "do": "screenshot", "at": "#i", "timeout": 800 },
    ]);
    let (code, _, summary) = folder.run(&format!("{base}/late"), steps, &[]).await;
    assert_eq!(code, 0, "{summary}");
    let run = summary["run"].as_str().unwrap();
    let files = folder.files(&format!("files/{run}"));
    assert_eq!(names(&files), ["late.png", "never.png"]);
    assert_eq!(Picture::read(&files[0].1).color(100, 100), [255, 0, 0]);
    let events = folder.0.join(".rado/runs").join(run).join("events.jsonl");
    let events = std::fs::read_to_string(events).unwrap();
    let events = events
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    let ends: Vec<_> = events.filter(|e| !e["facts"].is_null()).collect();
    let loaded = |id: &str| {
        let event = ends.iter().find(|e| e["step"] == id).unwrap();
        event["facts"]["loaded"].clone()
    };
    assert_eq!(
        (loaded("late"), loaded("never")),
        (Value::Null, json!(false))
    );
}
