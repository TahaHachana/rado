//! What a bot does with the `robots.txt` of sites, with a real Chrome (RUN-10).
#![cfg(feature = "integration")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

/// This computer has no `robots.txt`, so the sites are behind a proxy: every address leads here.
struct Sites {
    proxy: String,
    /// The addresses that were asked for.
    asked: Arc<Mutex<Vec<String>>>,
}

const ROBOTS: &str = "User-agent: *\nDisallow: /\n\nUser-agent: rado\nDisallow: /private\n";

async fn sites() -> Sites {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let n = socket.read(&mut request).await.unwrap_or_default();
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let url = request.split(' ').nth(1).unwrap_or_default().to_owned();
                // Chrome asks for some things of its own.
                if url.contains(".test/") {
                    log.lock().unwrap().push(url.clone());
                }
                let page = "<a id=in href=/private/a>in</a><a id=go href=/go>go</a><a id=ok href=/ok>ok</a>";
                let (status, headers, body) = match url.as_str() {
                    "http://broken.test/robots.txt" => ("500 No", "", ""),
                    "http://silent.test/robots.txt" => {
                        tokio::time::sleep(Duration::from_secs(30)).await;
                        return;
                    }
                    "http://free.test/robots.txt" => ("404 No", "", ROBOTS),
                    url if url.ends_with("/robots.txt") => ("200 OK", "", ROBOTS),
                    url if url.ends_with("/go") => ("302 Go", "Location: /private/b\r\n", ""),
                    _ => ("200 OK", "Content-Type: text/html\r\n", page),
                };
                let length = body.len();
                let answer = format!(
                    "HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    Sites { proxy, asked }
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Sites {
    /// Runs a bot with these steps, and gives what it said, the summary last.
    async fn run(&self, name: &str, robots: Option<&str>, steps: Value) -> Vec<Value> {
        let path = std::env::temp_dir().join(format!("rado-robots-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        let folder = Folder(path);
        let mut bot = json!({
            "rado": 1,
            "name": "robots",
            "settings": { "proxy": self.proxy, "timeout": 3000, "navigationTimeout": 3000 },
            "steps": steps,
        });
        if let Some(robots) = robots {
            bot["settings"]["robots"] = robots.into();
        }
        std::fs::write(folder.0.join("bot.json"), bot.to_string()).unwrap();
        self.asked.lock().unwrap().clear();
        let run = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(["run", "bot.json", "--json"])
            .current_dir(&folder.0)
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(60), run);
        let out = out.await.expect("it ends").unwrap();
        let said = String::from_utf8(out.stderr).unwrap();
        let said = said.lines().map(|line| serde_json::from_str(line).unwrap());
        said.collect()
    }

    fn times(&self, what: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|url| url.contains(what)).count()
    }
}

fn goto(id: &str, url: &str) -> Value {
    json!({ "id": id, "do": "goto", "url": url })
}

#[tokio::test(flavor = "multi_thread")]
async fn run_10_a_disallowed_page_is_told_once_for_each_site() {
    let sites = sites().await;
    let steps = json!([
        goto("ok", "http://one.test/ok"),
        goto("a", "http://one.test/private/a"),
        goto("b", "http://one.test/private/b"),
        goto("two", "http://two.test/ok"),
        { "id": "in", "do": "click", "at": "#in" },
        goto("free", "http://free.test/private"),
        goto("broken", "http://broken.test/private"),
        goto("silent", "http://silent.test/private"),
    ]);
    let said = sites.run("warn", None, steps.clone()).await;
    let summary = said.last().unwrap();
    assert_eq!(summary["ok"], true, "{summary}");
    let warnings: Vec<_> = summary["warnings"].as_array().unwrap().iter().collect();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    for (warning, site) in warnings.iter().zip(["one", "two"]) {
        let url = format!("not to open http://{site}.test/private/a;");
        assert!(warning.as_str().unwrap().contains(&url), "{warning}");
    }
    let told = said.iter().filter(|line| line["event"] == "warning");
    assert_eq!(told.count(), 2, "{said:?}");
    assert_eq!(sites.times("one.test/robots.txt"), 1);
    // A file that does not come holds up only the end, and not for long.
    assert!(summary["seconds"].as_f64().unwrap() < 10.0, "{summary}");

    let said = sites.run("ignore", Some("ignore"), steps).await;
    let summary = said.last().unwrap();
    assert_eq!((said.len(), &summary["ok"]), (1, &json!(true)), "{said:?}");
    assert_eq!(sites.times("robots.txt"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_10_a_bot_that_obeys_does_not_ask() {
    let sites = sites().await;
    let go_on = |mut step: Value| {
        step["onError"] = "continue".into();
        step
    };
    let steps = json!([
        goto("ok", "http://one.test/ok"),
        go_on(goto("goto", "http://one.test/private/a?b")),
        go_on(json!({ "id": "visit", "do": "visit", "at": "#in", "steps": [] })),
        go_on(json!({ "id": "link", "do": "download", "at": "#in" })),
        go_on(json!({ "id": "file", "do": "download", "url": "/private/c" })),
        goto("free", "http://free.test/private"),
        go_on(goto("broken", "http://broken.test/ok")),
        go_on(goto("silent", "http://silent.test/ok")),
    ]);
    let said = sites.run("obey", Some("obey"), steps).await;
    let summary = said.last().unwrap();
    assert_eq!(
        (&summary["ok"], &summary["absorbed"]),
        (&json!(true), &json!(6)),
        "{said:?}"
    );
    let errors: Vec<_> = said
        .iter()
        .filter(|line| line["event"] == "error")
        .collect();
    for error in &errors {
        assert_eq!(error["error"]["code"], "robots_disallowed", "{error}");
    }
    let last = errors.last().unwrap()["error"]["message"].as_str().unwrap();
    assert!(last.contains("cannot be read"), "{last}");
    assert!(summary.get("warnings").is_none());
    let asked = sites.asked.lock().unwrap().clone();
    let expected = [
        "http://one.test/robots.txt",
        "http://one.test/ok",
        "http://free.test/robots.txt",
        "http://free.test/private",
        "http://broken.test/robots.txt",
        "http://silent.test/robots.txt",
    ];
    let asked: Vec<_> = asked
        .iter()
        .filter(|url| !url.ends_with("favicon.ico"))
        .collect();
    assert_eq!(asked, expected);

    // Where a click or a redirect leads is known only then.
    for (id, at) in [("click", "#in"), ("redirect", "#go")] {
        let steps = json!([
            goto("ok", "http://one.test/ok"),
            { "id": id, "do": "click", "at": at },
        ]);
        let said = sites.run(id, Some("obey"), steps).await;
        let error = &said.last().unwrap()["error"];
        assert_eq!(
            (&error["code"], &error["step"]),
            (&json!("robots_disallowed"), &json!(id)),
            "{error}"
        );
    }
}

/// RUN-7: tabs side by side ask once too, and what they open is told once.
#[tokio::test(flavor = "multi_thread")]
async fn run_10_pages_opened_side_by_side_are_looked_at_too() {
    let sites = sites().await;
    let visit = |site: &str| json!({ "id": site, "do": "visit", "url": format!("http://{site}.test/private/a"), "onError": "continue", "steps": [] });
    let steps = json!([
        goto("ok", "http://one.test/ok"),
        { "id": "links", "do": "each", "at": "a", "parallel": 3, "steps": [visit("one"), visit("two")] },
    ]);
    let said = sites.run("beside", None, steps.clone()).await;
    let warnings = said.last().unwrap()["warnings"].to_string();
    for site in ["one", "two"] {
        let url = format!("not to open http://{site}.test/private/a;");
        assert_eq!(warnings.matches(&url).count(), 1, "{warnings}");
        assert_eq!(sites.times(&format!("{site}.test/robots.txt")), 1);
    }
    let said = sites.run("beside-obey", Some("obey"), steps).await;
    assert_eq!(said.last().unwrap()["absorbed"], 6, "{said:?}");
    assert_eq!(sites.times("/private/a"), 0);
}

/// "Common problems" shows the warning as it is (DOC-7).
#[tokio::test(flavor = "multi_thread")]
async fn doc_7_the_guide_shows_the_warning() {
    let guide = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/guide/src/problems.md"
    );
    let guide = std::fs::read_to_string(guide)
        .unwrap()
        .replace("\r\n", "\n");
    let sites = sites().await;
    let steps = json!([goto("open", "http://example.com/private/a")]);
    let said = sites.run("guide", None, steps.clone()).await;
    let warning = said[0]["message"].as_str().unwrap();
    let warning = warning.replace("http://", "https://");
    assert!(
        guide.contains(&format!("```\nwarning: {warning}\n```")),
        "{warning}"
    );
    assert!(guide.contains("\"settings\": { \"robots\": \"obey\" }"));
    let said = sites.run("guide-obey", Some("obey"), steps).await;
    assert_eq!(said.last().unwrap()["error"]["code"], "robots_disallowed");
}
