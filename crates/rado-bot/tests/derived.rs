//! What is made from the definitions: canonical text, the JSON Schema and the documentation.

use rado_bot::{Action, Bot, StepCommon, schema, step_docs, step_list};
use serde_json::{Value, json};

fn example() -> Value {
    let spec = include_str!("../../../docs/spec.md");
    let (_, rest) = spec.split_once("## 2. Bot format").unwrap();
    let (_, rest) = rest.split_once("```json").unwrap();
    serde_json::from_str(rest.split_once("```").unwrap().0).unwrap()
}

/// A bot that uses every step type and most of the format.
fn everything() -> Value {
    json!({
        "rado": 1,
        "name": "everything",
        "inputs": {
            "q": { "type": "string", "default": "a" },
            "n": { "type": "integer", "secret": true },
            "f": { "type": "file" },
        },
        "output": {
            "t": { "type": "string", "required": true },
            "l": { "type": "list", "items": {
                "type": "object", "fields": { "s": { "type": "number" } } } },
        },
        "settings": {
            "viewport": { "width": 800 },
            "headers": { "a": "${input.q}" },
            "block": { "types": ["image"] },
        },
        "steps": [
            { "id": "s1", "do": "goto", "url": "https://x.test/${input.q}", "note": "why" },
            { "id": "s2", "do": "visit", "at": "a", "retry": 2, "steps": [
                { "id": "s3", "do": "back" }, { "id": "s4", "do": "reload" }] },
            { "id": "s5", "do": "click", "at": ["#a", "xpath=//b"], "button": "right", "js": true },
            { "id": "s6", "do": "fill", "at": "input", "value": "" },
            { "id": "s7", "do": "select", "at": "select", "option": "b", "closest": true },
            { "id": "s8", "do": "check", "at": "input", "checked": false },
            { "id": "s9", "do": "press", "key": "Enter" },
            { "id": "s10", "do": "extract", "fields": { "t": { "get": "attr:href", "clean": [
                "trim", { "replace": ["a", "b"] }, { "round": 1 }] },
                "l": { "get": "text_nodes" } } },
            { "id": "s11", "do": "set", "fields": { "t": [1, null] }, "vars": { "v": "x" } },
            { "id": "s12", "do": "js", "code": "return 1", "to": "var.v" },
            { "id": "s13", "do": "emit" },
            { "id": "s14", "do": "each", "at": "li", "max": "${input.n}", "into": "l", "steps": [] },
            { "id": "s15", "do": "paginate", "next": "a", "max": 3, "steps": [
                { "id": "s16", "do": "emit", "onError": "skip" }] },
            { "id": "s17", "do": "load_more", "at": "a", "pause": 5 },
            { "id": "s18", "do": "scroll", "until": "end" },
            { "id": "s19", "do": "within", "at": "form", "steps": [] },
            { "id": "s20", "do": "if", "when": { "all": [
                { "exists": "a" }, { "not": { "equals": ["${var.v}", 1] } },
                { "matches": ["${input.q}", "^a"] }, { "js": "true" }] },
              "steps": [], "else": [{ "id": "s21", "do": "stop" }] },
            { "id": "s22", "do": "try", "any": [[{ "id": "s23", "do": "fail", "message": "no" }], []] },
            { "id": "s24", "do": "wait", "ms": 10 },
            { "id": "s26", "do": "screenshot", "full": true },
            { "id": "s27", "do": "pdf", "paper": "letter", "landscape": true, "name": "a" },
            { "id": "s29", "do": "upload", "at": "input", "files": ["${input.f}", "${var.v}"] },
            { "id": "s30", "do": "cookies", "set": { "a": "${input.q}" }, "url": "https://x.test" },
            { "id": "s31", "do": "hover", "at": "a" },
            { "id": "s32", "do": "forward" },
            { "id": "s33", "do": "remove", "at": "a", "optional": true },
            { "id": "s34", "do": "style", "at": "a", "set": { "color": "${input.q}" } },
            { "id": "s35", "do": "while", "when": { "exists": "a" }, "first": true, "max": 2, "into": "l", "steps": [] },
            { "id": "s36", "do": "each_option", "at": "select", "skip": 1, "steps": [
                { "id": "s37", "do": "set", "fields": { "t": "${loop.option} ${loop.value}" } }] },
            { "id": "s38", "do": "extract", "fields": { "t": { "at": "h2", "get": "range", "until": "h3" } } },
            { "id": "s28", "do": "session", "action": "load" },
            { "id": "s25", "do": "download", "at": "img", "name": "${row.t}", "max": 5, "to": "var.v" },
        ],
    })
}

#[test]
fn everything_uses_every_step_type() {
    let text = everything().to_string();
    Bot::parse(&text).unwrap();
    for def in Action::defs() {
        assert!(
            text.contains(&format!("\"do\":\"{}\"", def.name)),
            "{}",
            def.name
        );
    }
}

#[test]
fn bot_5_formatting_twice_changes_nothing() {
    for json in [example(), everything()] {
        let bot = Bot::parse(&json.to_string()).unwrap();
        let once = bot.to_text();
        let again = Bot::parse(&once).unwrap();
        assert_eq!(again, bot, "formatting keeps the meaning");
        assert_eq!(again.to_text(), once);
        assert!(once.lines().all(|l| l.chars().count() <= 100), "{once}");
    }
}

#[test]
fn bot_5_the_canonical_form_leaves_out_defaults() {
    let bot = json!({
        "steps": [
            { "onError": "fail", "retry": 0, "do": "each", "steps": [
                { "do": "click", "js": false, "at": ["a"], "button": "left", "id": "b" },
            ], "skip": 0, "every": 1, "restore": "back", "at": "li", "note": "n", "id": "a" },
            { "id": "c", "do": "extract", "fields": {
                "title": { "get": "text", "all": false, "at": "h1", "clean": [], "optional": false },
                "description": { "at": "#main article section.description", "optional": true },
            } },
        ],
        "settings": { "timeout": 10000, "viewport": { "width": 1280 }, "block": { "urls": [] } },
        "output": { "title": { "type": "string", "required": false }, "description": { "type": "string" } },
        "inputs": {},
        "name": "a",
        "rado": 1,
    });
    let text = Bot::parse(&bot.to_string()).unwrap().to_text();
    assert_eq!(
        text,
        r##"{
  "rado": 1,
  "name": "a",
  "output": { "title": { "type": "string" }, "description": { "type": "string" } },
  "steps": [
    {
      "id": "a",
      "do": "each",
      "at": "li",
      "note": "n",
      "steps": [
        { "id": "b", "do": "click", "at": "a" }
      ]
    },
    {
      "id": "c",
      "do": "extract",
      "fields": {
        "title": { "at": "h1" },
        "description": { "at": "#main article section.description", "optional": true }
      }
    }
  ]
}
"##
    );
}

#[test]
fn bot_6_the_schema_agrees_with_the_reader() {
    let schema = jsonschema::draft202012::new(&schema()).unwrap();
    for bot in [example(), everything()] {
        let errors: Vec<_> = schema.iter_errors(&bot).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{errors:?}");
    }
    // Each of these breaks the bot, and both notice.
    let broken = [
        ("/rado", json!(2)),
        ("/name", json!(null)),
        ("/extra", json!(1)),
        ("/inputs/q/type", json!("text")),
        ("/settings/timeout", json!(-1)),
        ("/settings/block/types/0", json!("images")),
        ("/steps", json!({})),
        ("/steps/0/id", json!("A")),
        ("/steps/0/do", json!("open")),
        ("/steps/0/link", json!("x")),
        ("/steps/0/retry", json!("2")),
        ("/steps/1/url", json!("both")),
        ("/steps/1/steps/0/at", json!("a")),
        ("/steps/2/at", json!([])),
        ("/steps/2/button", json!("up")),
        ("/steps/7/fields/t/get", json!("attr:")),
        ("/steps/7/fields/t/clean/0", json!("round")),
        ("/steps/7/fields/t/clean/1", json!({ "replace": ["a"] })),
        ("/steps/9/to", json!("v")),
        ("/steps/11/max", json!("3")),
        ("/steps/11/max", json!(0)),
        ("/steps/16/when", json!({ "exists": "a", "missing": "b" })),
        ("/steps/16/when/all/1/not", json!("exists")),
    ];
    for (path, value) in broken {
        let mut bot = everything();
        let (parent, key) = path.rsplit_once('/').unwrap();
        match bot.pointer_mut(parent).unwrap() {
            Value::Array(items) => items[key.parse::<usize>().unwrap()] = value.clone(),
            parent => parent[key] = value.clone(),
        }
        assert!(
            Bot::parse(&bot.to_string()).is_err(),
            "reader: {path} {value}"
        );
        assert!(!schema.is_valid(&bot), "schema: {path} {value}");
    }
}

#[test]
fn agt_2_the_documentation_covers_every_key() {
    let names: Vec<_> = Action::defs().iter().map(|d| d.name).collect();
    let list = step_list();
    let listed: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["name"])
        .collect();
    assert_eq!(listed, names);

    for def in Action::defs() {
        let docs = step_docs(def.name).unwrap();
        for (documented, defined) in [
            (&docs["keys"], def.keys),
            (&docs["commonKeys"], StepCommon::def().keys),
        ] {
            let documented = documented.as_array().unwrap();
            assert_eq!(documented.len(), defined.len());
            for (documented, key) in documented.iter().zip(defined) {
                assert_eq!(documented["name"], key.name);
                assert_eq!(documented["help"], key.help);
                assert!(!documented["type"].as_str().unwrap().is_empty());
            }
        }
    }
    // The types that keys mention are explained too.
    let types = |step: &str| -> Vec<String> {
        let docs = step_docs(step).unwrap();
        let types = docs["types"].as_array().unwrap().iter();
        types
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(types("extract"), ["Read", "Clean"]);
    assert_eq!(types("if"), ["Condition"]);
    assert!(step_docs("nothing").is_none());
}
