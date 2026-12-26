//! The `cookies` step, with a real Chrome (STP-15).
#![cfg(feature = "integration")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

type Sent = Arc<Mutex<Vec<(String, String, String)>>>;

/// Sets cookies on every page but `/plain`, and keeps the host, path and cookies of each request. Returns the port.
async fn serve() -> (u16, Sent) {
    // It answers for 127.0.0.1 and localhost, which are two sites.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let sent = Sent::default();
    let keep = sent.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let keep = keep.clone();
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let n = socket.read(&mut request).await.unwrap_or_default();
                if n == 0 {
                    // Chrome opens connections that it may not use.
                    return;
                }
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let header = |name: &str| {
                    let mut lines = request.lines().filter_map(|line| line.split_once(": "));
                    let found = lines.find(|(key, _)| key.eq_ignore_ascii_case(name));
                    found.map(|(_, value)| value.to_owned()).unwrap_or_default()
                };
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                if path.contains("favicon") {
                    return;
                }
                let host = header("host").split(':').next().unwrap().to_owned();
                let set = match &*path {
                    "/plain" => "",
                    _ => {
                        "Set-Cookie: hidden=from-server; HttpOnly\r\nSet-Cookie: deep=one; Path=/deep\r\nSet-Cookie: seen=yes; Path=/\r\n"
                    }
                };
                keep.lock().unwrap().push((host, path, header("cookie")));
                let page = "<p></p><script>document.querySelector('p').textContent = 'js:' + document.cookie</script>";
                let length = page.len();
                let answer = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{set}Content-Length: {length}\r\nConnection: close\r\n\r\n{page}"
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    (port, sent)
}

/// Runs a bot with these steps. Gives whether it worked, its rows and what it said.
async fn run(name: &str, steps: Value) -> (bool, Vec<Value>, String) {
    let folder = std::env::temp_dir().join(format!("rado-cookies-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir(&folder).unwrap();
    let field = json!({ "type": "string" });
    let bot = json!({
        "rado": 1,
        "name": "cookies",
        "output": { "hidden": field, "deep": field, "none": field, "js": field },
        "settings": { "timeout": 3000 },
        "steps": steps,
    });
    std::fs::write(folder.join("bot.json"), bot.to_string()).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_rado"))
        .args(["run", "bot.json"])
        .current_dir(&folder)
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(60), run).await;
    let out = out.expect("it ends").unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let rows = String::from_utf8(out.stdout).unwrap();
    let rows = rows.lines().map(|row| serde_json::from_str(row).unwrap());
    let said = String::from_utf8(out.stderr).unwrap();
    (out.status.success(), rows.collect(), said)
}

#[tokio::test(flavor = "multi_thread")]
async fn stp_15_cookies_are_read_set_and_removed_for_one_site() {
    let (port, sent) = serve().await;
    let here = format!("http://127.0.0.1:{port}");
    let other = format!("http://localhost:{port}");
    let goto = |id: &str, url: String| json!({ "id": id, "do": "goto", "url": url });
    let steps = json!([
        // Before any page.
        { "id": "set", "do": "cookies", "set": { "consent": "yes", "n": "${run.id}" }, "url": here },
        goto("first", format!("{here}/plain")),
        goto("open", format!("{here}/")),
        goto("other", format!("{other}/")),
        { "id": "own", "do": "cookies", "set": { "own": "stays", "consent": "too" } },
        // Of the site that is not open now.
        { "id": "read", "do": "cookies", "read": "hidden", "url": here, "to": "row.hidden" },
        goto("back", format!("{here}/plain")),
        { "id": "deep", "do": "cookies", "read": "deep", "to": "row.deep" },
        { "id": "none", "do": "cookies", "read": "own", "to": "row.none" },
        { "id": "js", "do": "extract", "fields": { "js": { "at": "p" } } },
        { "id": "row", "do": "emit" },
        // It takes the place of the one that the server set.
        { "id": "over", "do": "cookies", "set": { "seen": "mine" } },
        { "id": "remove", "do": "cookies", "remove": "consent" },
        { "id": "again", "do": "cookies", "remove": "consent" },
        goto("removed", format!("{here}/plain")),
        { "id": "clear", "do": "cookies", "clear": true },
        goto("cleared", format!("{here}/plain")),
        goto("deep-too", format!("{here}/deep")),
        goto("kept", format!("{other}/plain")),
    ]);
    let (ok, rows, said) = run("site", steps).await;
    assert!(ok, "{said}");
    let js = rows[0]["js"].as_str().unwrap();
    assert!(js.contains("consent=yes") && !js.contains("hidden"), "{js}");
    assert_eq!(rows[0]["hidden"], "from-server");
    assert_eq!(rows[0]["deep"], "one");
    assert_eq!(rows[0]["none"], Value::Null);

    let sent = sent.lock().unwrap();
    let cookies: Vec<Vec<_>> = sent
        .iter()
        .map(|(_, _, cookies)| {
            let mut all: Vec<_> = cookies
                .split("; ")
                .filter(|c| !c.starts_with("n="))
                .collect();
            all.sort_unstable();
            all
        })
        .collect();
    let expected: [&[&str]; 8] = [
        &["consent=yes"],
        &["consent=yes"],
        &[""],
        &["consent=yes", "hidden=from-server", "seen=yes"],
        &["hidden=from-server", "seen=mine"],
        &[""],
        &[""],
        &["consent=too", "hidden=from-server", "own=stays", "seen=yes"],
    ];
    assert_eq!(cookies, expected, "{sent:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn stp_15_mistakes_with_cookies_are_told() {
    let set = |value: &str, url: Value| {
        let mut step = json!({ "id": "set", "do": "cookies", "set": { "a": value } });
        if !url.is_null() {
            step["url"] = url;
        }
        step
    };
    for (step, why) in [
        (set("b", Value::Null), "says of which site"),
        (set("b", json!("file:///etc")), "--allow-file"),
        (
            set("b\nc", json!("https://x.test")),
            "cannot set the cookie",
        ),
    ] {
        let (ok, _, said) = run("wrong", json!([step])).await;
        assert!(!ok && said.contains(why), "{step}: {said}");
    }
}
