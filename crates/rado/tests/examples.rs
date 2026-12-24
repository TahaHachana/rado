//! The bots in `examples`: valid, formatted, and giving the right rows on their pages.

use std::path::{Path, PathBuf};
use std::process::Command;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn rado(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_rado"))
        .args(args)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

#[test]
fn the_examples_are_valid_and_formatted() {
    let files = std::fs::read_dir(examples()).unwrap();
    let paths = files.map(|file| file.unwrap().path());
    let bots: Vec<_> = paths
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(bots.len(), 7);
    for bot in bots {
        let bot = bot.to_str().unwrap();
        for args in [&["check", bot][..], &["fmt", "--check", bot]] {
            let (code, out, err) = rado(args);
            assert_eq!(code, Some(0), "{args:?} {out} {err}");
        }
    }
}

/// The bot that the spec shows is the one in `examples`, which runs on the real site.
#[test]
fn the_spec_shows_the_books_bot() {
    let spec = std::fs::read_to_string(examples().join("../docs/spec.md")).unwrap();
    let spec = spec.replace("\r\n", "\n");
    let mut blocks = spec.split("```json\n").skip(1);
    let shown = blocks.find(|block| block.contains("books.toscrape.com"));
    let shown = shown.unwrap().split("```").next().unwrap();
    let kept = std::fs::read_to_string(examples().join("books.json")).unwrap();
    let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    assert_eq!(json(shown), json(&kept));
}

#[cfg(feature = "integration")]
#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

/// Milestone 1 is done when these run: a table, a list with detail pages, pagination, load more,
/// infinite scroll and a form.
#[cfg(feature = "integration")]
#[tokio::test(flavor = "multi_thread")]
async fn the_examples_give_the_right_rows() {
    use serde_json::{Value, json};

    let files = std::fs::read_dir(examples().join("pages")).unwrap();
    let pages: Vec<_> = files
        .map(|file| {
            let path = file.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            (format!("/{name}"), std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    let routes: Vec<_> = pages
        .iter()
        .map(|(path, body)| (path.as_str(), 200, body.as_str()))
        .collect();
    let site = common::serve(&routes).await;

    let country = |name: &str, capital: &str, population: u32, languages: &[&str], id: &str| {
        json!({ "name": name, "capital": capital, "population": population,
                "languages": languages, "link": format!("{site}/table.html#{id}") })
    };
    let quote = |text: &str, author: &str, page: u32| json!({ "text": text, "author": author, "page": page });
    let stories: Vec<_> = (1..=7)
        .map(|i| json!({ "title": format!("Story {i}"), "day": format!("2026-12-{}", 25 - i) }))
        .collect();
    let train = |time: &str, price: f64| {
        json!({ "trip": "Basel to Zürich", "options": "2026-12-24, class 1, with a bicycle",
                "time": time, "price": price })
    };
    let expected = [
        (
            "table",
            vec![
                country(
                    "Switzerland",
                    "Bern",
                    9_050_000,
                    &["German", "French", "Italian", "Romansh"],
                    "ch",
                ),
                country("Iceland", "Reykjavík", 390_000, &["Icelandic"], "is"),
                country("Nauru", "", 12_000, &["Nauruan", "English"], "nr"),
            ],
        ),
        (
            "list-detail",
            vec![
                json!({ "name": "Lamp", "price": 49.0, "description": "A lamp for the desk.",
                        "variants": [{ "sku": "L1-1", "name": "White" }, { "sku": "L1-2", "name": "Black" }] }),
                json!({ "name": "Chair", "price": 120.5, "description": "Sits four hours without a creak.",
                        "variants": [{ "sku": "C2-1", "name": "Oak" }] }),
                json!({ "name": "Clock", "price": 18.0, "description": null, "variants": null }),
            ],
        ),
        (
            "pagination",
            vec![
                quote("Well begun is half done.", "Aristotle", 1),
                quote("Simplicity is the ultimate sophistication.", "Unknown", 1),
                quote("Measure twice, cut once.", "Proverb", 2),
                quote("The map is not the territory.", "Alfred Korzybski", 2),
                quote("Make haste slowly.", "Augustus", 3),
            ],
        ),
        ("load-more", stories.clone()),
        ("infinite-scroll", stories),
        (
            "form",
            vec![
                train("07:02", 74.0),
                train("09:32", 58.0),
                train("12:15", 39.0),
            ],
        ),
    ];
    let runs = expected.map(|(name, expected)| {
        let site = format!("site={site}");
        tokio::task::spawn_blocking(move || {
            let bot = examples().join(format!("{name}.json"));
            let mut args = vec!["run", bot.to_str().unwrap(), "--strict", "--input", &site];
            if name == "form" {
                args.extend(["--input", "from=Basel"]);
            }
            let (code, out, err) = rado(&args);
            assert_eq!(code, Some(0), "{name}: {err}");
            let rows = out.lines().map(|line| serde_json::from_str(line).unwrap());
            assert_eq!(rows.collect::<Vec<Value>>(), expected, "{name}: {err}");
        })
    });
    for run in runs {
        run.await.unwrap();
    }
}
