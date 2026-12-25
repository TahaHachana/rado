//! The guides that work with files: each bot in them runs, and gives what they show (DOC-4). The guide
//! to a broken bot is followed in `examples.rs`, and those to the editor in `rado-editor`.
#![cfg(feature = "integration")]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Where the guides have the example pages.
const SITE: &str = "http://localhost:8000";

async fn serve_pages() -> String {
    let files = std::fs::read_dir(format!("{ROOT}/examples/pages")).unwrap();
    let pages = files.map(|file| {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        (format!("/{name}"), std::fs::read_to_string(&path).unwrap())
    });
    let pages: Vec<_> = pages.collect();
    let mut routes: Vec<_> = pages
        .iter()
        .map(|(at, page)| (&**at, 200, &**page))
        .collect();
    routes.push(("/refused", 403, "no"));
    let late = std::fs::read_to_string(format!("{ROOT}/examples/pages/late.html")).unwrap();
    assert!(late.contains("1000"));
    let later = late.replace("1000", "60000");
    routes.push(("/later.html", 200, &later));
    common::serve(&routes).await
}

fn guide(name: &str) -> String {
    let guide = std::fs::read_to_string(format!("{ROOT}/docs/guide/src/{name}")).unwrap();
    guide.replace("\r\n", "\n")
}

/// The blocks of code, each with its language.
fn blocks(guide: &str) -> Vec<(&str, &str)> {
    let mut blocks = Vec::new();
    let mut rest = guide;
    while let Some((_, after)) = rest.split_once("\n```") {
        let (language, after) = after.split_once('\n').unwrap();
        let (block, after) = after.split_once("```").unwrap();
        blocks.push((language, block));
        rest = after;
    }
    blocks
}

struct Folder {
    path: PathBuf,
    site: String,
}

impl Folder {
    fn new(name: &str, site: &str) -> Self {
        let name = format!("rado-guide-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self {
            path,
            site: site.to_owned(),
        }
    }

    /// Writes a bot that goes to the pages served here.
    fn write(&self, file: &str, bot: &str) {
        std::fs::write(self.path.join(file), bot.replace(SITE, &self.site)).unwrap();
    }

    /// What `rado` prints: rows and problems, and then errors, as a guide shows it.
    fn rado(&self, args: &[&str]) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(args)
            .current_dir(&self.path)
            .env("RADO_SECRET_PASSWORD", "rado")
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap().replace("\r\n", "\n");
        let errors = text(out.stderr);
        let is_shown = |line: &&str| !line.contains(" in ") || line.starts_with("error: ");
        let errors = errors.lines().filter(is_shown);
        let errors: String = errors
            .filter(|line| !line.starts_with("trace: "))
            .map(|line| format!("{line}\n"))
            .collect();
        (text(out.stdout) + &errors).replace(&self.site, SITE)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(Path::new(&self.path));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_4_writing_a_bot_by_hand() {
    let folder = Folder::new("by-hand", &serve_pages().await);
    let guide = guide("by-hand.md");
    let mut blocks = blocks(&guide).into_iter();
    let (mut bot, mut runs) = ("", 0);
    tokio::task::block_in_place(|| {
        while let Some((language, block)) = blocks.next() {
            if language == "json" {
                bot = block;
                folder.write("shop.json", bot);
                assert_eq!(folder.rado(&["fmt", "--check", "shop.json"]), "", "{bot}");
                continue;
            }
            let Some(args) = block.strip_prefix("rado ") else {
                continue;
            };
            let args: Vec<_> = args.split_whitespace().collect();
            if args[0] == "check" {
                assert!(guide.contains("With `feilds` in place of `fields`"));
                let first = guide.split("```json\n").nth(1).unwrap();
                let first = first.split("```").next().unwrap();
                // The positions are those of the guide's own bot.
                let wrong = first.replace("\"fields\"", "\"feilds\"");
                std::fs::write(folder.path.join("shop.json"), wrong).unwrap();
            }
            let shown = blocks.next().unwrap().1;
            assert_eq!(folder.rado(&args), shown, "{args:?} with {bot}");
            runs += 1;
        }
    });
    assert_eq!(runs, 4);
}

/// The fields that steps read, as the output of a bot.
fn fields(json: &Value, output: &mut Map<String, Value>) {
    if let Some(names) = json.get("fields").and_then(Value::as_object) {
        for name in names.keys() {
            let kind = if name == "population" {
                "integer"
            } else {
                "string"
            };
            output.insert(name.clone(), json!({ "type": kind }));
        }
    }
    match json {
        Value::Array(items) => items.iter().for_each(|item| fields(item, output)),
        Value::Object(keys) => keys.values().for_each(|value| fields(value, output)),
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn doc_4_common_problems_happen_and_are_solved() {
    let site = serve_pages().await;
    let guide = guide("problems.md");
    let blocks = blocks(&guide);
    let mut runs = Vec::new();
    let turns = Arc::new(Semaphore::new(4));
    for (i, (language, block)) in blocks.iter().enumerate() {
        if *language != "json" {
            continue;
        }
        let part = block.trim();
        let Some(steps) = part.starts_with("{ \"id\"").then(|| format!("[{part}]")) else {
            // A part of a bot, which has to be valid in one.
            let bot = format!("{{ \"rado\": 1, \"name\": \"part\", {part}, \"steps\": [] }}");
            rado_bot::Bot::parse(&bot).unwrap_or_else(|problems| panic!("{part}: {problems:?}"));
            continue;
        };
        let steps: Value = serde_json::from_str(&steps).unwrap_or_else(|e| panic!("{e}: {part}"));
        let mut output = Map::new();
        fields(&steps, &mut output);
        // What never comes need not be waited for that long.
        let mut bot = json!({ "rado": 1, "name": "problem", "output": output, "settings": { "timeout": 3000 }, "steps": steps });
        if part.contains("${input.password}") {
            let password = json!({ "type": "string", "required": true, "secret": true });
            bot["inputs"] = json!({ "password": password });
        }
        let shown = blocks[i + 1].1.replace("10000 ms", "3000 ms");
        let folder = Folder::new(&format!("problem-{i}"), &site);
        let mut text = bot.to_string();
        if shown.contains("null") {
            // On a slow computer, the price could come before the bot looks for it.
            text = text.replace("late.html", "later.html");
        }
        folder.write("bot.json", &text);
        let turns = turns.clone();
        runs.push(tokio::spawn(async move {
            let _turn = turns.acquire_owned().await.unwrap();
            tokio::task::block_in_place(|| {
                assert_eq!(folder.rado(&["run", "bot.json"]), shown, "{bot:#}")
            });
            shown.starts_with("error: ")
        }));
    }
    let (count, mut failed) = (runs.len(), 0);
    for run in runs {
        failed += usize::from(run.await.unwrap());
    }
    assert_eq!((count, failed), (15, 5));

    // The site refuses the bot.
    let folder = Folder::new("refused", &site);
    let goto = json!({ "id": "open", "do": "goto", "url": format!("{site}/refused") });
    let bot = json!({ "rado": 1, "name": "refused", "steps": [goto] });
    folder.write("bot.json", &bot.to_string());
    let said = tokio::task::block_in_place(|| folder.rado(&["run", "bot.json"]));
    let said = said.replace(&format!("{SITE}/refused"), "https://example.com/");
    assert!(guide.contains(&format!("```\n{said}```")), "{said}");
}

/// "Do it once yourself and keep the login in a folder."
#[tokio::test(flavor = "multi_thread")]
async fn doc_4_a_login_is_kept_in_a_profile() {
    let folder = Folder::new("login", &serve_pages().await);
    let guide = guide("problems.md");
    assert!(guide.contains("`rado run members.json --profile my-login`"));
    let welcome = json!([
        { "id": "open", "do": "goto", "url": format!("{SITE}/members.html") },
        { "id": "read", "do": "extract", "fields": { "welcome": { "at": "#welcome" } } },
        { "id": "save", "do": "emit" },
    ]);
    let sign_in = json!([
        { "id": "open", "do": "goto", "url": format!("{SITE}/login.html") },
        { "id": "name", "do": "fill", "at": "[name=user]", "value": "Ann" },
        { "id": "password", "do": "fill", "at": "[name=password]", "value": "rado" },
        { "id": "in", "do": "click", "at": "button" },
    ]);
    for (file, steps) in [("login.json", sign_in), ("members.json", welcome)] {
        let output = json!({ "welcome": { "type": "string" } });
        let bot = json!({ "rado": 1, "name": "members", "output": output, "steps": steps });
        folder.write(file, &bot.to_string());
    }
    tokio::task::block_in_place(|| {
        let profile = ["--profile", "my-login"];
        folder.rado(&[&["run", "login.json"], &profile[..]].concat());
        let rows = folder.rado(&[&["run", "members.json"], &profile[..]].concat());
        assert_eq!(rows, "{\"welcome\":\"Welcome, Ann\"}\n");
    });
}
