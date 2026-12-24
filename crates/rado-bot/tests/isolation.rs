//! ARC-1: rado-bot does no I/O and does not depend on the browser.

use std::path::Path;
use std::process::Command;

/// Direct dependencies rado-bot may have. Before adding one, check that it does no I/O.
const ALLOWED_DEPENDENCIES: &[&str] = &["indexmap", "regex", "serde_json"];

/// Ways to do I/O with the standard library alone.
const FORBIDDEN_IN_SOURCE: &[&str] = &[
    "fs",
    "net",
    "process",
    "env",
    "io",
    "os",
    "println!",
    "print!",
    "eprintln!",
    "eprint!",
    "dbg!",
    "include_str!",
    "include_bytes!",
];

#[test]
fn arc_1_dependencies_are_on_the_allowed_list() {
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let package = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "rado-bot")
        .unwrap();
    for dependency in package["dependencies"].as_array().unwrap() {
        let name = dependency["name"].as_str().unwrap();
        // Tests may use anything; what ships may not.
        assert!(
            dependency["kind"] == "dev" || ALLOWED_DEPENDENCIES.contains(&name),
            "rado-bot depends on {name}, which is not on the allowed list"
        );
    }
}

#[test]
fn arc_1_source_does_no_io() {
    let mut checked = 0;
    check_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut checked,
    );
    assert!(checked > 0);
}

fn check_dir(dir: &Path, checked: &mut usize) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            check_dir(&path, checked);
        } else if path.extension().is_some_and(|e| e == "rs") {
            *checked += 1;
            let source = std::fs::read_to_string(&path).unwrap();
            for (number, line) in source.lines().enumerate() {
                if let Some(found) = io_in(line) {
                    panic!("{}:{} uses {found}: {line}", path.display(), number + 1);
                }
            }
        }
    }
}

fn io_in(line: &str) -> Option<&'static str> {
    let code = line.split("//").next().unwrap_or_default();
    FORBIDDEN_IN_SOURCE.iter().copied().find(|name| {
        if name.ends_with('!') {
            code.contains(name)
        } else {
            // `std::fs` directly, or inside `use std::{fs, ...}`.
            code.split_once("std::").is_some_and(|(_, rest)| {
                rest.split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|word| word == *name)
            })
        }
    })
}

#[test]
fn the_source_check_recognises_io() {
    assert_eq!(io_in("use std::fs;"), Some("fs"));
    assert_eq!(io_in("use std::{collections::HashMap, net};"), Some("net"));
    assert_eq!(io_in("    println!(\"x\");"), Some("println!"));
    assert_eq!(io_in("use std::collections::HashMap;"), None);
    assert_eq!(io_in("// std::fs is not allowed here"), None);
}
