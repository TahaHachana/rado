//! The reference in the documentation (DOC-3).

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../xtask/src/docs.rs"]
mod docs;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rado(args: &[&str]) -> Result<String, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_rado")).args(args).output();
    let text = String::from_utf8(out.unwrap().stdout).unwrap();
    // As it is on Windows.
    Ok(text.replace("\r\n", "\n").replace("rado.exe", "rado"))
}

#[test]
fn doc_3_the_reference_is_up_to_date() {
    let pages = docs::pages(&root(), rado).unwrap();
    let stale = docs::stale(&root(), &pages);
    assert!(stale.is_empty(), "run `cargo xtask docs`: {stale:?}");
    // Each type of step and stage, and each command has a page.
    for step in rado_bot::step_list().as_array().unwrap() {
        let page = format!("steps/{}.md", step["name"].as_str().unwrap());
        assert!(pages.contains_key(&page), "{page}");
    }
    for stage in rado_bot::stage_list().as_array().unwrap() {
        let page = format!("stages/{}.md", stage["name"].as_str().unwrap());
        assert!(pages[&page].contains("## Example"), "{page}");
    }
    for command in ["run", "edit", "steps"] {
        assert!(pages.contains_key(&format!("commands/{command}.md")));
    }
}

#[test]
fn doc_3_a_change_of_a_definition_is_noticed() {
    let changed = |args: &[&str]| {
        let help = rado(args)?;
        Ok(help.replace("Show the browser", "Show Chrome"))
    };
    let mut pages = docs::pages(&root(), changed).unwrap();
    assert_eq!(docs::stale(&root(), &pages), ["commands/run.md"]);
    // One that is gone.
    pages.remove("steps/emit.md");
    let stale = docs::stale(&root(), &pages);
    assert_eq!(stale, ["commands/run.md", "steps/emit.md"]);
}

#[test]
fn doc_9_the_reference_explains_what_selectors_can_do() {
    use rado_bot::selector::{EXTENSIONS, Query};

    let page = std::fs::read_to_string(root().join("docs/guide/src/values.md")).unwrap();
    let part = page.split("\n## Selector\n").nth(1).unwrap();
    let part = part.split("\n## ").next().unwrap();
    for name in EXTENSIONS {
        assert!(part.contains(&format!(":{name}")), ":{name}");
    }
    let mut count = 0;
    for row in part.lines().filter(|line| line.starts_with("| `")) {
        let examples = row.split(" | ").next().unwrap();
        for example in examples.split('`').skip(1).step_by(2) {
            Query::parse(example).unwrap_or_else(|problem| panic!("{example}: {problem}"));
            count += 1;
        }
    }
    assert!(count > 15, "{count}");
}
