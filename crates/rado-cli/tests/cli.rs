use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn version_names_the_command() {
    let out = Command::new(env!("CARGO_BIN_EXE_rado"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        concat!("rado ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn bad_arguments_exit_with_2() {
    let out = Command::new(env!("CARGO_BIN_EXE_rado"))
        .arg("--nonsense")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// Runs `rado` with `input` on standard input. Returns its exit code and output.
fn rado(args: &[&str], input: &str) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rado"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

const BROKEN: &str = r#"{
  "rado": 1,
  "name": "broken",
  "steps": [
    { "id": "open", "do": "goto", "link": "https://example.com" },
    { "id": "open", "do": "clik", "at": "a" },
    { "id": "read", "do": "back", "onError": "skip" }
  ]
}"#;

#[test]
fn bot_4_check_lists_every_problem() {
    let (code, out) = rado(&["check", "-"], BROKEN);
    assert_eq!(code, Some(2));
    assert_eq!(
        out,
        r#"-:5:5: steps[0]: missing key "url"
-:5:35: steps[0].link: unknown key "link"; expected url, note, onError, retry, timeout
-:6:7: steps[1].id: the id "open" is already used by steps[0]
-:6:21: steps[1].do: unknown step type "clik"; did you mean "click"?
-:7:35: steps[2].onError: "skip" is only for steps in a loop
5 problems
"#
    );
}

#[test]
fn agt_1_check_prints_json() {
    let (code, out) = rado(&["check", "--json", "-"], BROKEN);
    assert_eq!(code, Some(2));
    let out: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["ok"], false);
    assert_eq!(out["errors"].as_array().unwrap().len(), 5);
    assert_eq!(
        out["errors"][3],
        serde_json::json!({
            "code": "invalid_bot",
            "message": "unknown step type \"clik\"",
            "path": "steps[1].do",
            "line": 6,
            "column": 21,
            "suggestion": "click",
        })
    );

    let (code, out) = rado(&["check", "--json", "no-such-file.json"], "");
    assert_eq!(code, Some(2));
    assert!(out.contains("invalid_arguments"), "{out}");
}

#[test]
fn check_accepts_a_valid_bot() {
    let bot = r#"{ "rado": 1, "name": "a", "steps": [] }"#;
    assert_eq!(rado(&["check", "-"], bot), (Some(0), "-: ok\n".into()));
    let (code, out) = rado(&["check", "-", "--json"], bot);
    assert_eq!((code, out.trim()), (Some(0), r#"{"ok":true,"errors":[]}"#));
}
