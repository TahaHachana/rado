//! Files that bots upload, with a real Chrome (STP-13, SAF-7).
#![cfg(feature = "integration")]

use std::path::PathBuf;
use std::process::Output;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

/// A plain field with a form, a styled button that opens a hidden field and sends at once, and
/// others that take nothing.
const PAGE: &str = r#"<!doctype html><title>send</title>
<form action="/plain" method="post" enctype="multipart/form-data">
  <input type="file" name="plain" id="plain"><button id="send">Send</button></form>
<form action="/styled" method="post" enctype="multipart/form-data">
  <input type="file" name="styled" id="styled" multiple hidden onchange="this.form.submit()">
  <button type="button" id="choose" onclick="styled.click()">Choose files</button></form>
<input type="file" id="off" disabled><p id="text">nothing</p>"#;

type Received = Arc<Mutex<Vec<(String, String)>>>;

/// Serves the page, and keeps the path and body of everything that is posted.
async fn serve() -> (String, Received) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let received = Received::default();
    let keep = received.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let keep = keep.clone();
            tokio::spawn(async move {
                let mut request = Vec::new();
                loop {
                    let mut part = [0; 8192];
                    match socket.read(&mut part).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&part[..n]),
                    }
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head.lines().find_map(|line| {
                        let (name, value) = line.split_once(": ")?;
                        let is_length = name.eq_ignore_ascii_case("content-length");
                        is_length.then(|| value.parse::<usize>().unwrap())
                    });
                    if body.len() < length.unwrap_or_default() {
                        continue;
                    }
                    let path = head.split(' ').nth(1).unwrap().to_owned();
                    if head.starts_with("POST") {
                        keep.lock().unwrap().push((path, body.to_owned()));
                    }
                    break;
                }
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close";
                let length = PAGE.len();
                let answer = format!("{head}\r\nContent-Length: {length}\r\n\r\n{PAGE}");
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    (base, received)
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rado-upload-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    async fn run(&self, base: &str, steps: Value, args: &[&str]) -> Output {
        let mut all = vec![json!({ "id": "open", "do": "goto", "url": base })];
        all.extend(steps.as_array().unwrap().iter().cloned());
        let bot = json!({
            "rado": 1,
            "name": "upload",
            "inputs": { "photo": { "type": "file" } },
            "output": { "file": { "type": "string" } },
            "settings": { "timeout": 2000 },
            "steps": all,
        });
        std::fs::write(self.0.join("bot.json"), bot.to_string()).unwrap();
        let run = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(["run", "bot.json", "--json"])
            .args(args)
            .current_dir(&self.0)
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(60), run).await;
        out.expect("it ends").unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stp_13_given_and_saved_files_reach_the_server() {
    let (base, received) = serve().await;
    let folder = Folder::new("sent");
    std::fs::write(folder.0.join("cat.txt"), "a given cat").unwrap();
    let steps = json!([
        { "id": "page", "do": "download", "url": "/note.txt", "name": "note.txt", "to": "row.file" },
        { "id": "given", "do": "upload", "at": "#plain", "files": "${input.photo}" },
        { "id": "send", "do": "click", "at": "#send" },
        { "id": "saved", "do": "upload", "at": "#plain", "files": ["${row.file}"] },
        { "id": "send-2", "do": "click", "at": "#send" },
        // This sends by itself, and the next step is in the page that it opened.
        { "id": "both", "do": "upload", "at": "#choose", "files": ["${input.photo}", "${row.file}"] },
        { "id": "hidden", "do": "upload", "at": "#styled", "files": "${input.photo}" },
        // A file that was saved can be used in the iterations beside each other, too.
        { "id": "all", "do": "each", "at": "form", "parallel": 2, "steps": [
            { "id": "tab", "do": "visit", "url": "/", "steps": [
                { "id": "each", "do": "upload", "at": "#styled", "files": "${row.file}" }] }] },
    ]);
    let out = folder
        .run(&base, steps, &["--input", "photo=cat.txt"])
        .await;
    let told = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{told}");
    let received = received.lock().unwrap();
    let paths: Vec<_> = received.iter().map(|(path, _)| path.as_str()).collect();
    let expected = [
        "/plain", "/plain", "/styled", "/styled", "/styled", "/styled",
    ];
    assert_eq!(paths, expected, "{told}");
    let has = |i: usize, name: &str, text: &str| {
        let body = &received[i].1;
        body.contains(&format!("filename=\"{name}\"")) && body.contains(text)
    };
    let cat = |i| has(i, "cat.txt", "a given cat");
    let note = |i| has(i, "note.txt", "<title>send</title>");
    assert!(cat(0) && !note(0));
    assert!(note(1) && !cat(1));
    assert!(cat(2) && note(2));
    assert!(cat(3) && !note(3));
    assert!(note(4) && note(5));
}

#[tokio::test(flavor = "multi_thread")]
async fn saf_7_a_bot_cannot_choose_a_file_of_the_computer() {
    let (base, received) = serve().await;
    let folder = Folder::new("refused");
    let private = folder.0.join("private.txt");
    std::fs::write(&private, "private").unwrap();
    let login = r#"{ "cookies": [], "origins": [] }"#;
    std::fs::write(folder.0.join("login.json"), login).unwrap();
    let whole = private.to_str().unwrap();

    // Each step is tried by itself, and says why it does not work.
    let set = |value: &str| json!({ "id": "set", "do": "set", "vars": { "f": value } });
    let up =
        |at: &str, files: Value| json!({ "id": "up", "do": "upload", "at": at, "files": files });
    let var = json!("${var.f}");
    let photo = json!("${input.photo}");
    let cases = [
        (
            set(whole),
            up("#plain", var.clone()),
            "private.txt",
            "no file that this run saved",
        ),
        (
            set("${run.id}/../../private.txt"),
            up("#plain", var.clone()),
            "private.txt",
            "no file that this run saved",
        ),
        (
            set("${input.photo}"),
            up("#plain", var.clone()),
            "private.txt",
            "no file that this run saved",
        ),
        (
            set("x"),
            up("#plain", photo.clone()),
            "login.json",
            "has logins",
        ),
        (
            set("x"),
            up("#plain", photo.clone()),
            "none.txt",
            "there is no file",
        ),
        (
            set("x"),
            up("#plain", photo.clone()),
            ".",
            "there is no file",
        ),
        (
            set("x"),
            up("#plain", json!([photo, photo])),
            "private.txt",
            "single file",
        ),
        (
            set("x"),
            up("#off", photo.clone()),
            "private.txt",
            "disabled",
        ),
        (
            set("x"),
            up("#text", photo.clone()),
            "private.txt",
            "is no file field",
        ),
    ];
    let runs = cases.iter().enumerate().map(|(i, (set, up, given, why))| {
        let (base, folder) = (&base, &folder.0);
        async move {
            let own = Folder(folder.join(format!("case-{i}")));
            std::fs::create_dir(&own.0).unwrap();
            let given = format!("photo={}", folder.join(given).display());
            let out = own.run(base, json!([set, up]), &["--input", &given]).await;
            let told = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(!out.status.success(), "{up}: {told}");
            assert!(told.contains(why), "{up}: {told}");
        }
    });
    // A few at a time, since each has a Chrome of its own.
    let mut runs: Vec<_> = runs.map(Box::pin).collect();
    while !runs.is_empty() {
        let rest = runs.split_off(runs.len().min(3));
        let mut some = std::mem::replace(&mut runs, rest).into_iter();
        let (a, b, c) = (some.next(), some.next(), some.next());
        let go = |run: Option<_>| async {
            if let Some(run) = run {
                run.await;
            }
        };
        tokio::join!(go(a), go(b), go(c));
    }
    assert!(received.lock().unwrap().is_empty());
}
