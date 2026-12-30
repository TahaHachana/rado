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
    for name in ["Bot", "Flow"] {
        assert_eq!(schema["$defs"][name]["properties"]["rado"]["const"], 1);
    }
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

#[test]
fn flw_1_steps_describes_stages_too() {
    let (code, out) = rado(&["steps", "--flow"], "");
    assert_eq!(code, Some(0));
    assert!(out.contains("\nunique     Let only the first"), "{out}");
    assert!(out.contains("`rado steps --flow NAME` describes one."));

    // A name that both have means the one that was asked for.
    let (_, step) = rado(&["steps", "set"], "");
    let (_, stage) = rado(&["steps", "--flow", "set"], "");
    assert!(step.contains("Every step also has"), "{step}");
    assert!(stage.contains("Every stage also has"), "{stage}");
    let part = "fields: object with, by name, SetField; or any JSON value";
    assert!(stage.contains(part), "{stage}");

    let (code, out) = rado(&["steps", "join", "--json"], "");
    assert_eq!(code, Some(2));
    assert!(
        out.contains("there is a stage; `rado steps --flow`"),
        "{out}"
    );
}

const LIST: &str =
    r#"{ "rado": 1, "name": "list", "output": { "url": { "type": "url" } }, "steps": [] }"#;

#[test]
fn flw_1_the_commands_take_flows() {
    let folder = std::env::temp_dir().join(format!("rado-cli-flow-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("bots")).unwrap();
    std::fs::write(folder.join("bots/list.json"), LIST).unwrap();
    let flow = r#"{ "rado": 1, "name": "f", "stages": [
        { "do": "bot", "retry": 0, "id": "a", "bot": "bots/list.json" } ] }"#;
    let file = folder.join("flow.json");
    std::fs::write(&file, flow).unwrap();
    let path = file.to_str().unwrap();

    let (code, out) = rado(&["check", path], "");
    assert_eq!(
        (code, out.ends_with("flow.json: ok\n")),
        (Some(0), true),
        "{out}"
    );
    assert_eq!(rado(&["fmt", path, "--check"], "").0, Some(1));
    assert_eq!(rado(&["fmt", path], "").0, Some(0));
    assert_eq!(rado(&["fmt", path, "--check"], "").0, Some(0));
    let line = "    { \"id\": \"a\", \"do\": \"bot\", \"bot\": \"bots/list.json\" }\n";
    assert!(std::fs::read_to_string(&file).unwrap().contains(line));

    // What needs a bot says so.
    let (code, out) = rado(&["debug", path, "--json"], "");
    assert_eq!(code, Some(2), "{out}");

    std::fs::write(folder.join("bots/list.json"), "{}").unwrap();
    let (code, out) = rado(&["check", path, "--json"], "");
    let checked: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(code, Some(2));
    assert_eq!(checked["errors"][0]["path"], "stages[0].bot");
    assert_eq!(checked["errors"][0]["line"], 5);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A link would lead out of the folder, though its path does not.
#[cfg(unix)]
#[test]
fn flw_4_a_link_out_of_the_folder_is_refused() {
    let folder = std::env::temp_dir().join(format!("rado-cli-link-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("flow")).unwrap();
    std::fs::write(folder.join("list.json"), LIST).unwrap();
    std::os::unix::fs::symlink(folder.join("list.json"), folder.join("flow/list.json")).unwrap();
    let flow =
        r#"{ "rado": 1, "name": "f", "stages": [{ "id": "a", "do": "bot", "bot": "list.json" }] }"#;
    let file = folder.join("flow/flow.json");
    std::fs::write(&file, flow).unwrap();
    let (code, out) = rado(&["check", file.to_str().unwrap(), "--json"], "");
    assert_eq!(code, Some(2));
    assert!(out.contains("outside the flow's folder"), "{out}");
    std::fs::remove_dir_all(&folder).unwrap();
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

#[test]
fn trc_6_trace_shows_what_was_loaded() {
    let folder = std::env::temp_dir().join(format!("rado-requests-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("summary.json"), "{}").unwrap();
    let run = folder.to_str().unwrap();
    let (code, out) = rado(&["trace", run, "--requests"], "");
    assert_eq!(code, Some(2));
    assert!(out.contains("does not say what its pages loaded"), "{out}");

    let entries = concat!(
        r#"{"host":"cdn.test","kind":"image","requests":84,"blocked":0,"failed":0,"bytes":6200000,"ms":2100}"#,
        "\n",
        r#"{"host":"ads.test:81","kind":"script","requests":31,"blocked":3,"failed":2,"bytes":1100,"ms":40}"#,
        "\n",
    );
    let list = entries.trim().replace('\n', ",\n");
    std::fs::write(folder.join("requests.json"), format!("[{list}]")).unwrap();
    let (code, out) = rado(&["trace", run, "--requests"], "");
    assert_eq!(code, Some(0), "{out}");
    let table = "
host         kind    requests  blocked  failed    size   time
cdn.test     image         84        0       0  6.2 MB  2.1 s
ads.test:81  script        31        3       2  1.1 kB  40 ms
all                       115        3       2  6.2 MB
";
    assert!(out.ends_with(table), "{out}");
    assert!(out.starts_with("The time is how long something loaded"));

    let (code, out) = rado(&["trace", run, "--requests", "--json"], "");
    let read = |text: &str| -> Vec<serde_json::Value> {
        let lines = text.lines();
        lines
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };
    assert_eq!((code, read(&out)), (Some(0), read(entries)));
    let (code, _) = rado(&["trace", run, "--requests", "--failed"], "");
    assert_eq!(code, Some(2));

    std::fs::write(folder.join("requests.json"), "[]").unwrap();
    let (_, out) = rado(&["trace", run, "--requests"], "");
    assert_eq!(out, "The run loaded nothing from the web.\n");
    std::fs::remove_dir_all(&folder).unwrap();
}
