//! Rules about the repository itself.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Every Rust file in `folder`.
fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("target") {
                sources(&path, found);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// The parts of the code that test or measure: folders for that, and the ends of other files.
fn tests() -> String {
    let mut files = Vec::new();
    for folder in ["crates", "xtask"] {
        sources(&root().join(folder), &mut files);
    }
    let mut tests = String::new();
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        let only_tests = path.iter().any(|part| part == "tests" || part == "benches");
        let from = match only_tests {
            true => 0,
            false => text.find("#[cfg(test)]").unwrap_or(text.len()),
        };
        tests.push_str(&text[from..]);
    }
    tests
}

/// A requirement is named as `STP-1` in a comment, or as `stp_1_` in the name of a test.
#[test]
fn every_requirement_of_the_finished_milestones_has_a_test() {
    let spec = read("docs/spec.md");
    let ids: Vec<_> = spec
        .split("**")
        .filter_map(|bold| {
            let mut finished = [" (M1)", " (M2)", " (M3)", " (M4)", " (M4b)"].iter();
            finished.find_map(|milestone| bold.strip_suffix(milestone))
        })
        .collect();
    assert!(ids.len() > 60, "{ids:?}");
    let tests = tests();
    let is_named = |id: &str| {
        let name = format!("fn {}_", id.to_lowercase().replace('-', "_"));
        let in_comment = tests.match_indices(id).any(|(at, _)| {
            let next = tests[at + id.len()..].chars().next();
            !next.is_some_and(|c| c.is_ascii_digit())
        });
        tests.contains(&name) || in_comment
    };
    let missing: Vec<_> = ids.into_iter().filter(|id| !is_named(id)).collect();
    assert!(missing.is_empty(), "no test names {missing:?}");
}

#[test]
fn arc_4_the_origin_of_the_driver_is_recorded() {
    let notice = read("NOTICE.md");
    let commit = notice
        .split('`')
        .find(|part| part.len() == 40 && part.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(commit.is_some(), "{notice}");
    let license = read("crates/rado-cdp/LICENSE-agito.md");
    assert!(license.contains("Permission is hereby granted, free of charge"));
    let mut manifests = read("Cargo.toml");
    manifests.push_str(&read("crates/rado-cdp/Cargo.toml"));
    assert!(!manifests.contains("agito ="), "agito is not a dependency");
}

#[test]
fn arc_6_the_protocol_types_come_from_files_in_this_repository() {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["codegen", "--check"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn arc_10_the_crates_can_be_published_together() {
    let workspace = read("Cargo.toml");
    let version = workspace.split("version = \"").nth(1).unwrap();
    let version = version.split('"').next().unwrap();
    for name in [
        "rado-cdp",
        "rado-bot",
        "rado-run",
        "rado-mcp",
        "rado-editor",
    ] {
        let line = format!("{name} = {{ version = \"{version}\", path = \"crates/{name}\" }}");
        assert!(workspace.contains(&line), "{line}");
    }
    for name in [
        "rado",
        "rado-cdp",
        "rado-bot",
        "rado-run",
        "rado-mcp",
        "rado-editor",
    ] {
        let manifest = read(&format!("crates/{name}/Cargo.toml"));
        for line in [
            &format!("name = \"{name}\"")[..],
            "version.workspace = true",
            "license",
        ] {
            assert!(manifest.contains(line), "{name}: {line}");
        }
        assert!(manifest.contains("exclude = [\"/tests\""), "{name}");
    }
    let license = read("crates/rado-cdp/LICENSE-devtools-protocol.md");
    assert!(license.contains("Redistribution and use in source and binary forms"));
}
