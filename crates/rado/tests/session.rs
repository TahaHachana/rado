//! Logins that are kept from one run to the next, with a real Chrome (STP-14).
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::Command;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, bot: &Value) -> Self {
        let path = std::env::temp_dir().join(format!("rado-login-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("bot.json"), bot.to_string()).unwrap();
        Self(path)
    }

    /// Runs the bot. Gives the exit code, the rows, and all that was said.
    async fn run(&self, args: &[&str]) -> (i32, Vec<Value>, String) {
        let run = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(["run", "bot.json"])
            .args(args)
            .env("RADO_SECRET_PASSWORD", "rado")
            .current_dir(&self.0)
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(60), run);
        let out = out.await.expect("it ends").unwrap();
        let rows = String::from_utf8(out.stdout).unwrap();
        let rows = rows.lines().map(|row| serde_json::from_str(row).unwrap());
        let said = String::from_utf8(out.stderr).unwrap();
        (out.status.code().unwrap(), rows.collect(), said)
    }

    /// Everything that rado keeps of the runs.
    fn traces(&self) -> String {
        let mut all = String::new();
        let mut folders = vec![self.0.join(".rado")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => folders.push(path),
                    false => all += &String::from_utf8_lossy(&std::fs::read(path).unwrap()),
                }
            }
        }
        all
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The example login, and a bot that signs in if it has to. On the way it is on another site,
/// which keeps something in local storage.
async fn login() -> Value {
    let page = |name: &str| {
        let pages = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pages");
        std::fs::read_to_string(format!("{pages}/{name}")).unwrap()
    };
    let site = common::serve(&[
        ("/members.html", 200, &page("members.html")),
        ("/login.html", 200, &page("login.html")),
    ])
    .await;
    let count = "<b></b><script>
        const count = Number(localStorage.token?.slice(6) ?? 0) + 1;
        localStorage.token = 'tok' + 'en-' + count;
        document.querySelector('b').textContent = count;
    </script>";
    let other = common::serve(&[("/", 200, count)]).await;
    json!({
        "rado": 1,
        "name": "members",
        "inputs": { "password": { "type": "string", "secret": true } },
        "output": {
            "visits": { "type": "integer" },
            "signedIn": { "type": "boolean" },
            "welcome": { "type": "string" },
        },
        "settings": { "timeout": 5000 },
        "steps": [
            { "id": "load", "do": "session", "action": "load" },
            { "id": "other", "do": "goto", "url": other },
            { "id": "visits", "do": "extract", "fields": { "visits": { "at": "b" } } },
            { "id": "members", "do": "goto", "url": format!("{site}/members.html") },
            { "id": "was-in", "do": "set", "fields": { "signedIn": true } },
            { "id": "sign-in", "do": "if", "when": { "exists": "[name=password]" }, "steps": [
                { "id": "was-out", "do": "set", "fields": { "signedIn": false } },
                { "id": "user", "do": "fill", "at": "[name=user]", "value": "Ada" },
                { "id": "password", "do": "fill", "at": "[name=password]", "value": "${input.password}" },
                { "id": "enter", "do": "click", "at": "button" },
            ] },
            { "id": "welcome", "do": "extract", "fields": { "welcome": { "at": "#welcome" } } },
            { "id": "save", "do": "session", "action": "save" },
            { "id": "row", "do": "emit" },
        ],
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn stp_14_a_login_lasts_for_the_next_run() {
    let mut bot = login().await;
    let folder = Folder::new("lasts", &bot);
    let file = folder.0.join("login.json");
    let args = ["--session", "login.json", "--trace", "full"];
    for (visits, signed_in) in [(1, false), (2, true), (3, true)] {
        let (code, rows, said) = folder.run(&args).await;
        assert_eq!(code, 0, "{said}");
        let row = json!({ "visits": visits, "signedIn": signed_in, "welcome": "Welcome, Ada" });
        assert_eq!(rows, [row]);
        assert!(!said.contains("warning"), "{said}");
        let kept = std::fs::read_to_string(&file).unwrap();
        assert!(kept.contains("\"member\"") && kept.contains(&format!("token-{visits}")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
    // SAF-7: the trace says that there was a login, and not what it is.
    let traces = folder.traces();
    assert!(!traces.contains("token-"), "it is in a trace");
    assert!(traces.contains("\"cookies\":1") && traces.contains("no file yet"));

    // Without a file, it signs in each time and says that nothing is kept.
    let before = std::fs::read(&file).unwrap();
    let (code, rows, said) = folder.run(&[]).await;
    assert_eq!((code, &rows[0]["signedIn"]), (0, &json!(false)), "{said}");
    assert!(said.contains("only if --session names a file"), "{said}");

    // `clear` signs out, also of sites that no page is on.
    let clear = json!({ "id": "clear", "do": "session", "action": "clear" });
    let steps = bot["steps"].as_array_mut().unwrap();
    steps.retain(|step| step["id"] != "save");
    steps.insert(1, clear);
    std::fs::write(folder.0.join("bot.json"), bot.to_string()).unwrap();
    let (code, rows, said) = folder.run(&args).await;
    assert_eq!((code, &rows[0]["signedIn"]), (0, &json!(false)), "{said}");
    assert_eq!(rows[0]["visits"], 1);
    assert_eq!(std::fs::read(&file).unwrap(), before);

    // It would sign a person out of everything.
    let (code, _, said) = folder.run(&["--profile", "own"]).await;
    assert_eq!(code, 1);
    assert!(said.contains("out of every site"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn saf_7_a_session_file_is_only_that() {
    let bot = login().await;
    let folder = Folder::new("only", &bot);
    for other in [["--connect", "http://127.0.0.1:1"], ["--profile", "own"]] {
        let args = [&["--session", "login.json"][..], &other].concat();
        let (code, _, said) = folder.run(&args).await;
        assert_eq!(code, 2, "{said}");
        assert!(said.contains("cannot be used with"), "{said}");
    }
    // Another file, named by mistake, is neither shown nor replaced.
    let bot_file = std::fs::read(folder.0.join("bot.json")).unwrap();
    std::fs::write(
        folder.0.join("broken.json"),
        r#"{ "cookies": ["hidden"], "origins": [] }"#,
    )
    .unwrap();
    for file in ["bot.json", "broken.json"] {
        let (code, _, said) = folder.run(&["--session", file]).await;
        assert_eq!(code, 2, "{said}");
        assert!(
            said.contains("is not a file that `session` saved"),
            "{said}"
        );
        assert!(!said.contains("hidden"), "{said}");
    }
    assert_eq!(std::fs::read(folder.0.join("bot.json")).unwrap(), bot_file);
    assert!(!folder.0.join("own").exists() && !folder.0.join("login.json").exists());

    // Rows must not replace it.
    std::fs::write(
        folder.0.join("login.json"),
        r#"{ "cookies": [], "origins": [] }"#,
    )
    .unwrap();
    let (code, _, said) = folder
        .run(&["--session", "login.json", "--out", "login.json"])
        .await;
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("which this run reads"), "{said}");
}
