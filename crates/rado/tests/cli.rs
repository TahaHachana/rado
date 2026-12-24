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

/// Runs `rado` with `input` on standard input. Returns its exit code, and what it printed: to
/// standard output, then to standard error.
fn rado(args: &[&str], input: &str) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rado"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let printed = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code(), printed)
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
-:5:35: steps[0].link: unknown key "link"; the other keys are url, note, onError, retry, timeout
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
    assert_eq!(
        (code, out.trim()),
        (Some(0), r#"{"ok":true,"errors":[],"warnings":[]}"#)
    );
}

#[test]
fn bot_5_fmt_rewrites_the_file_once() {
    let file = std::env::temp_dir().join(format!("rado-fmt-{}.json", std::process::id()));
    let path = file.to_str().unwrap();
    let source = r#"{"name":"a","rado":1,"steps":[]}"#;
    let formatted = "{\n  \"rado\": 1,\n  \"name\": \"a\",\n  \"steps\": []\n}\n";
    std::fs::write(&file, source).unwrap();

    assert_eq!(rado(&["fmt", "--check", path], "").0, Some(1));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), source);
    let (code, out) = rado(&["fmt", "--json", path], "");
    assert_eq!(
        (code, out.trim()),
        (Some(0), r#"{"ok":true,"changed":true}"#)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), formatted);
    assert_eq!(
        rado(&["fmt", "--check", path], ""),
        (Some(0), String::new())
    );
    assert_eq!(rado(&["fmt", "-"], source), (Some(0), formatted.into()));

    // A bot with problems is left as it is.
    std::fs::write(&file, BROKEN).unwrap();
    assert_eq!(rado(&["fmt", path], "").0, Some(2));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), BROKEN);
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn bot_6_schema_prints_json() {
    let (code, out) = rado(&["schema"], "");
    assert_eq!(code, Some(0));
    let schema: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(schema["properties"]["rado"]["const"], 1);
}

#[test]
fn agt_2_steps_lists_and_describes() {
    let (code, out) = rado(&["steps"], "");
    assert_eq!(code, Some(0));
    assert!(out.contains("\nload_more  Click a button"), "{out}");

    let (code, out) = rado(&["steps", "wait"], "");
    assert_eq!(code, Some(0));
    for part in [
        "for: Condition (optional)",
        "Needs exactly one of for, ms.",
        "onError: \"fail\" or \"continue\" or \"skip\" (default \"fail\")",
        "{ \"matches\": [text; may contain ${...}, regular expression] }",
    ] {
        assert!(out.contains(part), "{part}\n{out}");
    }
    let (_, json) = rado(&["steps", "wait", "--json"], "");
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["keys"][0]["name"], "for");

    assert_eq!(rado(&["steps", "nothing"], "").0, Some(2));
}

/// As in `rado schema | head`. The exit code still tells the result.
#[test]
fn output_that_nobody_reads_is_no_error() {
    use std::process::{Command, Stdio};

    let commands = [
        (&["schema"][..], Some(0)),
        (&["steps"], Some(0)),
        (&["check", "--json", "no-such-bot.json"], None),
    ];
    for (args, expected) in commands {
        let expected = expected.or_else(|| rado(args, "").0);
        let mut child = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), expected, "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
    }
    assert_ne!(rado(commands[2].0, "").0, Some(0));
}

#[test]
fn val_4_check_warns_of_what_is_never_output() {
    let bot = r#"{ "rado": 1, "name": "x", "output": { "a": { "type": "string" } },
  "steps": [{ "id": "a", "do": "set", "fields": { "a": "1" } }] }"#;
    let (code, out) = rado(&["check", "--json", "-"], bot);
    let out: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, &out["ok"]), (Some(0), &true.into()));
    let warning = &out["warnings"][0];
    assert_eq!(
        (&warning["path"], &warning["line"]),
        (&"steps[0]".into(), &2.into())
    );
    assert!(warning.get("code").is_none(), "{warning}");
}
