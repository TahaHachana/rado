//! Reading and writing bots.

use rado_bot::{
    Action, Bot, Clean, Condition, Data, Get, OnError, Part, Problem, Reference, Shape, Templated,
    Text,
};
use serde_json::{Value, json};

/// The example bot in section 2 of the specification.
fn example() -> Value {
    let spec = include_str!("../../../docs/spec.md");
    let (_, rest) = spec.split_once("## 2. Bot format").unwrap();
    let (_, rest) = rest.split_once("```json").unwrap();
    serde_json::from_str(rest.split_once("```").unwrap().0).unwrap()
}

/// A bot with these steps, and the inputs and fields that tests refer to.
fn bot(steps: Value) -> Value {
    json!({
        "rado": 1,
        "name": "test",
        "inputs": { "x": { "type": "string" }, "n": { "type": "integer" } },
        "output": {
            "x": { "type": "string" },
            "n": { "type": "number" },
            "sizes": { "type": "list", "items": {
                "type": "object", "fields": { "size": { "type": "string" } } } },
        },
        "steps": steps,
    })
}

fn parse(json: &Value) -> Result<Bot, Vec<Problem>> {
    Bot::parse(&json.to_string())
}

/// The problems in a bot with these steps, as text.
fn problems(steps: Value) -> Vec<String> {
    let problems = parse(&bot(steps)).expect_err("the bot has problems");
    problems.iter().map(Problem::to_string).collect()
}

/// The action of the only step.
fn action(step: Value) -> Action {
    let mut bot = parse(&bot(json!([step]))).unwrap();
    bot.steps.remove(0).action
}

#[test]
fn bot_1_the_example_survives_a_round_trip() {
    let bot = parse(&example()).unwrap();
    // The example leaves out everything at its default, so it comes back as it was. Compared as
    // text, since the order of keys counts too.
    assert_eq!(
        serde_json::to_string_pretty(&bot.to_json()).unwrap(),
        serde_json::to_string_pretty(&example()).unwrap()
    );
    assert_eq!(parse(&bot.to_json()).unwrap(), bot);
}

#[test]
fn bot_1_an_unknown_version_is_refused() {
    // Nothing else is reported: this version's rules do not apply to the file.
    let error = Bot::parse(r#"{ "rado": 2, "future": true }"#).unwrap_err();
    assert_eq!(error.len(), 1);
    assert_eq!(
        error[0].to_string(),
        "rado: format version 2 is not supported; expected 1"
    );
    assert!(Bot::parse(r#"{ "rado": "1", "name": "a", "steps": [] }"#).is_err());
    let missing = Bot::parse(r#"{ "name": "a", "steps": [] }"#).unwrap_err();
    assert_eq!(missing[0].to_string(), "missing key \"rado\"");
}

#[test]
fn bot_1_a_file_that_is_not_json_says_where() {
    let error = Bot::parse("{\n  \"rado\": 1,\n}").unwrap_err();
    assert!(error[0].message.contains("line 3"), "{}", error[0]);
}

#[test]
fn bot_2_steps_nest_in_the_order_written() {
    let bot = parse(&example()).unwrap();
    let Action::Paginate(pages) = &bot.steps[1].action else {
        panic!("{:?}", bot.steps[1]);
    };
    let Action::Each(books) = &pages.steps[0].action else {
        panic!("{:?}", pages.steps[0]);
    };
    let ids: Vec<_> = books.steps.iter().map(|s| &s.common.id.0[..]).collect();
    assert_eq!(ids, ["card", "detail", "save"]);
    assert_eq!(books.steps[1].common.on_error, OnError::Continue);
}

#[test]
fn bot_3_ids_are_required_well_formed_and_unique() {
    assert_eq!(
        problems(json!([{ "do": "emit" }])),
        ["steps[0]: missing key \"id\""]
    );
    for id in ["", "1a", "Save", "a b", "é"] {
        let found = problems(json!([{ "id": id, "do": "emit" }]));
        assert!(found[0].starts_with("steps[0].id: expected"), "{found:?}");
    }
    // Also between a step and one nested in another.
    assert_eq!(
        problems(json!([
            { "id": "a", "do": "each", "at": "li", "steps": [{ "id": "b", "do": "emit" }] },
            { "id": "b", "do": "emit" },
        ])),
        ["steps[1].id: the id \"b\" is already used by steps[0].steps[0]"]
    );
}

#[test]
fn bot_7_fields_have_types() {
    let types = [
        "string", "integer", "number", "boolean", "datetime", "url", "file",
    ];
    let fields: serde_json::Map<_, _> = types
        .iter()
        .map(|t| ((*t).to_owned(), json!({ "type": t })))
        .collect();
    let mut json = bot(json!([]));
    json["inputs"] = json!({
        "token": { "type": "string", "required": true, "secret": true },
        "sizes": { "type": "list", "items": { "type": "string" }, "default": ["S", "M"] },
    });
    json["output"] = json!({ "all": { "type": "object", "fields": fields } });
    let bot = parse(&json).unwrap();
    assert!(bot.inputs["token"].secret && bot.inputs["token"].required);
    assert_eq!(bot.inputs["sizes"].default, Some(json!(["S", "M"])));
    assert_eq!(bot.output["all"].fields.len(), types.len());

    json["inputs"] = json!({
        "a": { "type": "list" },
        "b": { "type": "string", "fields": { "x": { "type": "file" } } },
        "c": { "type": "integer", "default": 1.5 },
        "d": { "type": "list", "items": { "type": "number" }, "default": [1, "2"] },
        "e": { "type": "object", "fields": { "size": { "type": "url" } }, "default": { "sise": "" } },
    });
    json["output"] = json!({ "x": { "type": "strng" } });
    let found: Vec<_> = parse(&json)
        .unwrap_err()
        .iter()
        .map(Problem::to_string)
        .collect();
    assert_eq!(
        found,
        [
            "inputs.a: type \"list\" needs \"items\"",
            "inputs.b.fields: only for type \"object\"",
            "inputs.c.default: expected a whole number, found 1.5",
            "inputs.d.default[1]: expected a number, found \"2\"",
            "inputs.e.default.sise: unknown field \"sise\"; did you mean \"size\"?",
            "output.x.type: unknown \"strng\"; did you mean \"string\"?",
        ]
    );
}

#[test]
fn bot_8_settings_have_defaults() {
    let mut json = bot(json!([]));
    json["inputs"]["token"] = json!({ "type": "string" });
    let defaults = parse(&json).unwrap().settings;
    assert_eq!(defaults.timeout, 10_000);
    assert_eq!(defaults.navigation_timeout, 30_000);

    let settings = json!({
        "viewport": { "width": 800, "height": 600 },
        "userAgent": "rado",
        "locale": "fr-FR",
        "headers": { "X-Token": "${input.token}" },
        "timeout": 1,
        "navigationTimeout": 2,
        "delay": 3,
        "block": { "urls": ["**/ads/**"], "types": ["image", "font"] },
        "initScript": "window.x = `${1}`",
        "proxy": "http://proxy:3128",
    });
    json["settings"] = settings.clone();
    // Every key is read, and written again under the same name.
    assert_eq!(parse(&json).unwrap().to_json()["settings"], settings);
}

#[test]
fn bot_9_any_step_may_have_a_note() {
    for def in Action::defs() {
        let found = problems(json!([{ "id": "a", "do": def.name, "note": "why", "bad": 1 }]));
        let unknown = found.iter().find(|p| p.contains("unknown key")).unwrap();
        assert!(unknown.starts_with("steps[0].bad"), "{unknown}");
    }
}

#[test]
fn bot_4_every_problem_is_reported_in_order() {
    assert_eq!(
        problems(json!([
            { "id": "a", "do": "goto", "ulr": "x" },
            { "id": "b", "do": "visit", "url": "u", "at": "a", "steps": [
                { "id": "c", "do": "clik", "at": "a" },
                { "id": "d", "do": "extract", "fields": { "x": { "get": "attr:" } } },
            ] },
            { "id": "e", "do": "each", "at": [], "every": 0, "steps": {} },
            7,
        ])),
        [
            "steps[0]: missing key \"url\"",
            "steps[0].ulr: unknown key \"ulr\"; did you mean \"url\"?",
            "steps[1]: needs exactly one of url, at",
            "steps[1].steps[0].do: unknown step type \"clik\"; did you mean \"click\"?",
            "steps[1].steps[1].fields.x.get: expected text, html, value, count, exists, \
             text_nodes, range, attr:NAME or css:NAME, found \"attr:\"",
            "steps[2].at: a selector cannot be empty",
            "steps[2].every: expected a whole number, 1 or more, found 0",
            "steps[2].steps: expected a list, found an object",
            "steps[3]: expected an object, found 7",
        ]
    );
}

#[test]
fn bot_4_problems_have_a_line_and_column() {
    let source = r#"{
  "rado": 1, "name": "a",
  "steps": [
    { "id": "a", "do": "emit", "nam": 1 },
    { "id": "b", "do": "emit",
      "id": "c" }
  ]
}"#;
    let found = Bot::parse(source).unwrap_err();
    let found: Vec<_> = found
        .iter()
        .map(|p| (p.path.as_str(), p.position.unwrap()))
        .collect();
    assert_eq!(found, [("steps[0].nam", (4, 32)), ("steps[1].id", (6, 7))]);
}

#[test]
fn stp_1_skip_is_only_for_loops() {
    let skip = |id: &str| json!({ "id": id, "do": "back", "onError": "skip" });
    let nested = json!([
        { "id": "a", "do": "each", "at": "li", "steps": [
            skip("b"),
            { "id": "c", "do": "if", "when": { "exists": "a" }, "steps": [skip("d")] },
        ] },
        { "id": "e", "do": "paginate", "next": "a", "steps": [skip("f")] },
        { "id": "g", "do": "while", "when": { "exists": "a" }, "steps": [skip("h")] },
        { "id": "i", "do": "each_option", "at": "select", "steps": [skip("j")] },
    ]);
    assert!(parse(&bot(nested)).is_ok());
    // A loop is not in itself.
    assert_eq!(
        problems(json!([
            { "id": "a", "do": "each", "at": "li", "onError": "skip", "steps": [] },
            { "id": "b", "do": "within", "at": "li", "steps": [skip("c")] },
        ])),
        [
            "steps[0].onError: \"skip\" is only for steps in a loop",
            "steps[1].steps[0].onError: \"skip\" is only for steps in a loop",
        ]
    );
}

#[test]
fn stp_18_options_have_a_text_and_a_value() {
    let goto = |id: &str| json!({ "id": id, "do": "goto", "url": "${loop.option}/${loop.value}" });
    let options =
        |steps: Value| json!({ "id": "o", "do": "each_option", "at": "select", "steps": steps });
    let each = |steps: Value| json!({ "id": "e", "do": "each", "at": "li", "steps": steps });
    assert!(parse(&bot(json!([options(json!([each(json!([goto("a")]))]))]))).is_ok());
    assert_eq!(
        problems(json!([each(json!([goto("a")]))])),
        [
            "steps[0].steps[0].url: ${loop.option} is only for steps in an \"each_option\"",
            "steps[0].steps[0].url: ${loop.value} is only for steps in an \"each_option\"",
        ]
    );
    // The condition is not in the loop.
    let when = json!({ "equals": ["${loop.index}", 1] });
    assert_eq!(
        problems(json!([{ "id": "w", "do": "while", "when": when, "steps": [] }])).len(),
        1
    );
}

#[test]
fn val_3_there_are_no_expressions() {
    for text in [
        "${input.x + 1}",
        "${1}",
        "${input.x.length}",
        "${row.x || 1}",
        "${f()}",
    ] {
        let found = problems(json!([{ "id": "a", "do": "goto", "url": text }]));
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert!(found[0].contains("unknown reference"), "{found:?}");
    }
}

#[test]
fn val_2_references_must_be_declared() {
    assert_eq!(
        problems(json!([
            { "id": "a", "do": "goto", "url": "${input.y}${row.sizs}${var.tokn}${loop.index}" },
            { "id": "b", "do": "extract", "fields": { "xx": {} } },
            { "id": "c", "do": "set", "fields": { "n": { "a": ["${row.m}"] } }, "vars": { "token": 1 } },
            { "id": "d", "do": "js", "code": "1", "to": "row.sizs" },
            { "id": "e", "do": "load_more", "at": "a", "max": "${input.max}" },
        ])),
        [
            "steps[0].url: unknown input \"y\"; expected x, n",
            "steps[0].url: unknown output field \"sizs\"; did you mean \"sizes\"?",
            "steps[0].url: unknown variable \"tokn\"; did you mean \"token\"?",
            "steps[0].url: ${loop.index} is only for steps in a loop",
            "steps[1].fields.xx: unknown output field \"xx\"; expected x, n, sizes",
            "steps[2].fields.n.a[0]: unknown output field \"m\"; expected x, n, sizes",
            "steps[3].to: unknown output field \"sizs\"; did you mean \"sizes\"?",
            "steps[4].max: unknown input \"max\"; expected x, n",
        ]
    );
    // Declared ones are found even when something else is wrong with them.
    let mut json = bot(json!([{ "id": "a", "do": "goto", "url": "${input.x}" }]));
    json["inputs"]["x"] = json!({ "type": 1 });
    assert_eq!(parse(&json).unwrap_err().len(), 1);
}

#[test]
fn val_2_settings_can_use_inputs_and_the_run() {
    let mut json = bot(json!([]));
    json["settings"] = json!({ "userAgent": "${input.x} ${run.id}" });
    assert!(parse(&json).is_ok());
    json["settings"] = json!({ "headers": { "a": "${row.x}" } });
    let found = parse(&json).unwrap_err()[0].to_string();
    assert!(
        found.starts_with("settings.headers.a: ${row.x} has no value here"),
        "{found}"
    );
}

/// ROW-4: in a loop with `into`, the row is the new object.
#[test]
fn row_4_fields_in_a_loop_with_into_are_those_of_its_items() {
    let each = |into: &str, field: &str| {
        json!([{ "id": "a", "do": "each", "at": "li", "into": into, "steps": [
            { "id": "b", "do": "extract", "fields": { (field): {} } },
        ] }])
    };
    assert!(parse(&bot(each("sizes", "size"))).is_ok());
    assert_eq!(
        problems(each("sizes", "x")),
        ["steps[0].steps[0].fields.x: unknown output field \"x\"; expected size"]
    );
    let emit = json!([{ "id": "a", "do": "each", "at": "li", "into": "sizes", "steps": [
        { "id": "b", "do": "emit" },
    ] }]);
    assert_eq!(
        problems(emit),
        ["steps[0].steps[0]: the row here is an item of \"sizes\"; emit after the loop instead"]
    );
    assert_eq!(
        problems(each("x", "size")),
        ["steps[0].into: \"x\" must be declared as a list whose items are objects"]
    );
}

#[test]
fn text_is_split_into_references() {
    let text = Text::parse("a ${input.x}-${loop.index} $${b} $5").unwrap();
    assert_eq!(
        text.parts,
        [
            Part::Literal("a ".into()),
            Part::Reference(Reference::Input("x".into())),
            Part::Literal("-".into()),
            Part::Reference(Reference::LoopIndex),
            Part::Literal(" ${b} $5".into()),
        ]
    );
    assert_eq!(text.to_string(), "a ${input.x}-${loop.index} $${b} $5");
    assert!(text.as_reference().is_none());
    assert!(Text::parse("${row.url}").unwrap().as_reference().is_some());
    for bad in ["${", "${x}", "${input.}", "${loop.count}", "${row.a b}"] {
        assert!(Text::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn numbers_can_be_references_but_not_other_text() {
    let step = |max: Value| json!({ "id": "a", "do": "load_more", "at": "a", "max": max });
    let Action::LoadMore(more) = action(step(json!("${input.n}"))) else {
        panic!();
    };
    assert_eq!(
        more.max,
        Some(Templated::From(Reference::Input("n".into())))
    );
    for bad in ["3", "${input.n}0"] {
        assert_eq!(
            problems(json!([step(json!(bad))])),
            [format!(
                "steps[0].max: expected a whole number, 1 or more, found {bad:?}"
            )]
        );
    }
}

#[test]
fn scripts_and_patterns_are_taken_as_written() {
    let Action::Js(js) = action(json!({ "id": "a", "do": "js", "code": "`${x}`" })) else {
        panic!();
    };
    assert_eq!(js.code.0, "`${x}`");
    let step = json!({ "id": "a", "do": "extract", "fields": { "x": {
        "get": "attr:href",
        "clean": ["trim", { "replace": ["(a)", "${1}"] }, { "round": 2 }],
    } } });
    let Action::Extract(extract) = action(step) else {
        panic!();
    };
    let read = &extract.fields["x"];
    assert_eq!(read.get, Get::Attr("href".into()));
    assert!(matches!(&read.clean[1], Clean::Replace((p, r)) if p.0.is_match("a") && r == "${1}"));
    assert_eq!(read.clean[2], Clean::Round(2));
}

#[test]
fn stp_19_a_range_needs_an_end() {
    let read =
        |read: Value| problems(json!([{ "id": "a", "do": "extract", "fields": { "x": read } }]));
    assert_eq!(
        read(json!({ "at": "h2", "get": "range" })),
        ["steps[0].fields.x.get: this needs \"until\""]
    );
    assert_eq!(
        read(json!({ "at": "h2", "until": "h3" })),
        ["steps[0].fields.x.until: only for \"get\": \"range\""]
    );
    let good = json!({ "at": "h2", "get": "range", "until": [":page h2", "footer"] });
    let step = json!({ "id": "a", "do": "extract", "fields": { "x": good } });
    assert!(parse(&bot(json!([step]))).is_ok());
}

#[test]
fn clean_operations_and_conditions_say_how_they_are_written() {
    let clean = |op: Value| {
        problems(json!([{ "id": "a", "do": "extract", "fields": { "x": { "clean": [op] } } }]))
            .remove(0)
    };
    assert!(clean(json!("round")).contains("needs a value; write { \"round\": ... }"));
    assert!(clean(json!({ "trim": true })).contains("takes no value; write \"trim\""));
    assert!(clean(json!("shout")).contains("unknown \"shout\"; expected trim, strip_html"));
    assert!(clean(json!({ "match": "(" })).contains("not a regular expression"));

    let Action::Wait(wait) = action(json!({ "id": "a", "do": "wait", "for": { "any": [
        { "exists": ["#a", "xpath=//b"] },
        { "not": { "equals": ["${row.n}", 3] } },
    ] } })) else {
        panic!();
    };
    let Some(Condition::Any(any)) = wait.r#for else {
        panic!();
    };
    let Condition::Not(not) = &any[1] else {
        panic!();
    };
    assert!(matches!(&**not, Condition::Equals((Data::Text(_), Data::Plain(n))) if *n == json!(3)));
}

/// ARC-2: the definitions cover the step types and keys the specification lists, with help.
#[test]
fn arc_2_definitions_match_the_specification() {
    let spec = include_str!("../../../docs/spec.md");
    let table = |milestone: &str| {
        let heading = format!("### {milestone}\n\n| Step | Does | Keys |");
        let (_, table) = spec.split_once(&heading).expect("the table of steps");
        let rows = table.lines().skip(2);
        rows.take_while(|l| l.starts_with('|')).collect::<Vec<_>>()
    };
    let is_defined = |line: &&str| {
        let mut defs = Action::defs().into_iter();
        defs.any(|def| line.starts_with(&format!("| `{}` |", def.name)))
    };
    let first = table("Milestone 1");
    // The others are still to be built.
    let fifth = table("Milestone 5").into_iter().filter(is_defined);
    let mut listed = Vec::new();
    for line in first.into_iter().chain(fifth) {
        let cells: Vec<_> = line.split('|').map(str::trim).collect();
        let quoted = |cell: &str| -> Vec<String> {
            let parts = cell.split('`').skip(1).step_by(2);
            // `until: "end"` documents a key with its value.
            parts
                .map(|p| p.split(':').next().unwrap().to_owned())
                .collect()
        };
        for name in quoted(cells[1]) {
            let mut keys = quoted(cells[3]);
            keys.sort();
            listed.push((name, keys));
        }
    }
    let mut defined: Vec<(String, Vec<String>)> = Action::defs()
        .into_iter()
        .map(|def| {
            let mut keys: Vec<_> = def.keys.into_iter().map(|k| k.name).collect();
            keys.sort();
            (def.name.to_owned(), keys)
        })
        .collect();
    listed.sort();
    defined.sort();
    assert_eq!(defined, listed);
}

#[test]
fn arc_2_everything_defined_has_help() {
    fn check(shape: &Shape, seen: &mut Vec<String>) {
        match shape {
            Shape::List(item) | Shape::Map(item) | Shape::Templated(item) => check(item, seen),
            Shape::Pair(a, b) | Shape::Either(a, b) => {
                check(a, seen);
                check(b, seen);
            }
            Shape::Words(words) => assert!(words.iter().all(|w| !w.help.is_empty())),
            Shape::Object(def) => check_object(def(), seen),
            Shape::Tagged(name, variants) if !seen.contains(&(*name).to_owned()) => {
                seen.push((*name).to_owned());
                for variant in variants() {
                    assert!(!variant.help.is_empty(), "{name} {}", variant.name);
                    if let Some(shape) = variant.shape {
                        check(&shape, seen);
                    }
                }
            }
            _ => {}
        }
    }
    fn check_object(def: rado_bot::ObjectDef, seen: &mut Vec<String>) {
        if seen.contains(&def.name.to_owned()) {
            return;
        }
        seen.push(def.name.to_owned());
        assert!(!def.help.is_empty(), "{}", def.name);
        for key in def.keys {
            assert!(!key.help.is_empty(), "{}.{}", def.name, key.name);
            check(&key.shape, seen);
        }
    }
    let mut seen = Vec::new();
    check_object(Bot::def(), &mut seen);
    check_object(rado_bot::StepCommon::def(), &mut seen);
    for def in Action::defs() {
        check_object(def, &mut seen);
    }
}

#[test]
fn bot_4_an_empty_address_is_reported() {
    assert_eq!(
        problems(json!([
            { "id": "a", "do": "goto", "url": "" },
            { "id": "b", "do": "visit", "url": " ", "steps": [] },
            { "id": "c", "do": "download", "url": "", "to": "row.x" },
            { "id": "d", "do": "goto", "url": "${input.x}" },
            { "id": "e", "do": "goto", "url": "/next" },
        ])),
        [
            "steps[0].url: an address cannot be empty",
            "steps[1].url: an address cannot be empty",
            "steps[2].url: an address cannot be empty",
        ]
    );
}

#[test]
fn bot_4_mistakes_in_selectors_are_reported() {
    assert_eq!(
        problems(json!([
            { "id": "a", "do": "click", "at": "a:text_contain(x)" },
            { "id": "b", "do": "click", "at": ["a:first", "a:eq(x)", "${input.x}:eq("] },
        ])),
        [
            "steps[0].at: unknown :text_contain; did you mean :text_contains?",
            "steps[1].at[1]: :eq needs a whole number, 0 for the first, and not \"x\"",
        ]
    );
}

#[test]
fn saf_1_a_secret_has_no_default() {
    let mut json = bot(json!([]));
    json["inputs"] = json!({ "key": { "type": "string", "secret": true, "default": "k" } });
    let problems = parse(&json).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].path, "inputs.key.default");
}

/// The warnings for steps that work with the fields a, b and list, as `path: message`, but for those
/// of the output, since the steps here do not fill all three.
fn warnings(steps: serde_json::Value) -> Vec<String> {
    let item = json!({ "type": "object", "fields": { "a": { "type": "string" } } });
    let output = json!({ "a": { "type": "string" }, "b": { "type": "string" }, "list": { "type": "list", "items": item } });
    let bot = json!({ "rado": 1, "name": "x", "output": output, "steps": steps });
    let source = serde_json::to_string_pretty(&bot).unwrap();
    let bot = Bot::parse(&source).unwrap();
    let warnings = bot.warnings(&source);
    assert!(warnings.iter().all(|warning| warning.position.is_some()));
    let warnings = warnings.iter().map(ToString::to_string);
    warnings.filter(|w| !w.starts_with("output.")).collect()
}

#[test]
fn val_4_an_output_that_no_step_fills_is_warned_of() {
    let source = |steps: serde_json::Value| {
        let mut bot = bot(steps);
        bot["output"] = json!({ "a": { "type": "string" }, "b": { "type": "string" }, "c": { "type": "string" } });
        bot.to_string()
    };
    let warnings = |steps: serde_json::Value| {
        let source = source(steps);
        let warnings = Bot::parse(&source).unwrap().warnings(&source);
        warnings.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let deep = json!({ "id": "each", "do": "each", "at": "li", "steps": [
        { "id": "b", "do": "extract", "fields": { "b": {} } }, { "id": "emit", "do": "emit" } ] });
    let set = json!({ "id": "a", "do": "set", "fields": { "a": "x" } });
    assert_eq!(
        warnings(json!([set, deep])),
        ["output.c: no step fills \"c\", so it is null in every row"]
    );
    // It is only begun.
    let open = json!({ "id": "open", "do": "goto", "url": "https://example.com/" });
    assert_eq!(warnings(json!([open])), [""; 0]);
}

#[test]
fn val_4_values_that_are_never_output_are_warned_of() {
    let a = || json!({ "id": "a", "do": "extract", "fields": { "a": { "at": "h1" } } });
    let b = || json!({ "id": "b", "do": "set", "fields": { "b": "x" } });
    let emit = || json!({ "id": "emit", "do": "emit" });
    let each = |steps| json!({ "id": "each", "do": "each", "at": "li", "steps": steps });

    // What a person made in the editor.
    assert_eq!(
        warnings(json!([each(json!([emit(), a(), b()]))])),
        [
            r#"steps[0].steps[0]: the row is output before "a" and "b" are put in it; move this step after "b""#
        ]
    );
    let never = r#""a" is put in the row, but no "emit" outputs the row after that"#;
    assert_eq!(warnings(json!([a()])), [format!("steps[0]: {never}")]);
    // The row of an iteration ends with it.
    assert_eq!(
        warnings(json!([each(json!([a()])), emit()])),
        [format!("steps[0].steps[0]: {never}")]
    );
    let either = json!({ "id": "if", "do": "if", "when": { "exists": "p" }, "steps": [emit()], "else": [a()] });
    assert_eq!(
        warnings(json!([either])),
        [format!("steps[0].else[0]: {never}")]
    );
}

#[test]
fn val_4_bots_that_are_fine_are_not_warned_of() {
    let a = || json!({ "id": "a", "do": "extract", "fields": { "a": { "at": "h1" } } });
    let emit = |id: &str| json!({ "id": id, "do": "emit" });
    let fine = [
        json!([a(), emit("e")]),
        // More is output later, or in a loop with a copy of the row.
        json!([emit("e"), a(), emit("f")]),
        json!([a(), { "id": "each", "do": "each", "at": "li", "steps": [emit("e")] }]),
        json!([{ "id": "in", "do": "visit", "at": "a", "steps": [a()] }, emit("e")]),
        json!([{ "id": "t", "do": "try", "any": [[a()], [{ "id": "b", "do": "set", "fields": { "b": "x" } }]] }, emit("e")]),
        json!([{ "id": "each", "do": "each", "at": "li", "into": "list", "steps": [a()] }, emit("e")]),
        // Something reads it.
        json!([a(), { "id": "go", "do": "goto", "url": "${row.a}" }]),
        json!([a(), { "id": "js", "do": "js", "code": "console.log(row.a)" }]),
        json!([{ "id": "open", "do": "goto", "url": "https://example.com/" }]),
    ];
    for steps in fine {
        assert_eq!(warnings(steps.clone()), [""; 0], "{steps}");
    }
    let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    for file in std::fs::read_dir(examples).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let source = std::fs::read_to_string(&path).unwrap();
            let bot = Bot::parse(&source).unwrap();
            assert_eq!(bot.warnings(&source), [], "{}", path.display());
        }
    }
}

#[test]
fn stp_11_only_an_element_can_be_clicked_for_a_file() {
    let check = |step: &str| {
        let bot = format!(
            r#"{{ "rado": 1, "name": "x", "steps": [{{ "id": "a", "do": "download", {step} }}] }}"#
        );
        Bot::parse(&bot)
            .map(|_| ())
            .map_err(|problems| format!("{problems:?}"))
    };
    assert_eq!(check(r#""at": "a", "click": true"#), Ok(()));
    let error = check(r#""url": "/a", "click": true"#).unwrap_err();
    assert!(error.contains("needs \\\"at\\\""), "{error}");
}

#[test]
fn stp_12_a_picture_is_of_one_thing() {
    let bot = |step: &str| {
        let step = format!(r#"{{ "id": "a", "do": "screenshot"{step} }}"#);
        Bot::parse(&format!(
            r#"{{ "rado": 1, "name": "x", "steps": [{step}] }}"#
        ))
    };
    for step in ["", r#", "full": true"#, r#", "at": "a""#] {
        assert!(bot(step).is_ok(), "{step}");
    }
    let error = format!("{:?}", bot(r#", "at": "a", "full": true"#).unwrap_err());
    assert!(
        error.contains("either the whole page or the element"),
        "{error}"
    );
}

#[test]
fn run_7_only_steps_that_read_can_be_side_by_side() {
    let read = json!({ "id": "a", "do": "extract", "fields": { "x": {} } });
    let click = |id: &str| json!({ "id": id, "do": "click", "at": "b" });
    let each = |parallel: Value, steps: Value| json!([{ "id": "each", "do": "each", "at": "li", "parallel": parallel, "steps": steps }]);
    let steps = json!([
        read,
        { "id": "in", "do": "visit", "at": "a", "steps": [click("b")] },
        { "id": "if", "do": "if", "when": { "exists": "p" }, "steps": [click("c")] },
        { "id": "wait", "do": "wait", "ms": 1 },
    ]);
    let why = "cannot be in a loop with \"parallel\", since the elements share one page; put it \
               in a \"visit\", or leave out \"parallel\"";
    assert_eq!(
        problems(each(json!(4), steps)),
        [
            format!("steps[0].steps[2].steps[0].do: \"click\" {why}"),
            format!("steps[0].steps[3].do: \"wait\" {why}"),
        ]
    );
    for wrong in [json!(0), json!(17), json!("four")] {
        let found = problems(each(wrong.clone(), json!([])));
        assert!(
            found[0].contains("a whole number from 1 to 16"),
            "{found:?}"
        );
    }
    let visit = |id: &str| json!({ "id": id, "do": "visit", "at": "a", "steps": [] });
    assert_eq!(warnings(each(json!(16), json!([visit("v")]))), [""; 0]);
}

#[test]
fn val_4_parallel_that_does_nothing_is_warned_of() {
    let each = |steps: Value| json!({ "id": "each", "do": "each", "at": "li", "parallel": 4, "steps": steps });
    let read = json!({ "id": "a", "do": "extract", "fields": { "a": { "at": "h1" } } });
    let emit = json!({ "id": "e", "do": "emit" });
    assert_eq!(
        warnings(json!([each(json!([read, emit]))])),
        ["steps[0]: \"parallel\" does nothing here, since no step visits a page"]
    );
    let count = json!({ "id": "n", "do": "js", "code": "1", "to": "var.n" });
    let visit = json!({ "id": "v", "do": "visit", "at": "a", "steps": [count] });
    let log = json!({ "id": "log", "do": "goto", "url": "https://example.com/${var.n}" });
    assert_eq!(warnings(json!([each(json!([visit]))])), [""; 0]);
    let found = warnings(json!([each(json!([visit])), log]));
    assert_eq!(found.len(), 1);
    assert!(
        found[0]
            .starts_with("steps[0].steps[0].steps[0]: the variable \"n\" keeps this value only"),
        "{found:?}"
    );
}

#[test]
fn stp_13_only_given_and_saved_files_can_be_uploaded() {
    let check = |files: &str| {
        let bot = format!(
            r#"{{ "rado": 1, "name": "x",
                "inputs": {{ "f": {{ "type": "file" }}, "s": {{ "type": "string" }},
                    "d": {{ "type": "file", "default": "/etc/passwd" }} }},
                "output": {{ "r": {{ "type": "file" }} }},
                "steps": [{{ "id": "v", "do": "set", "vars": {{ "v": 1 }} }},
                    {{ "id": "a", "do": "upload", "at": "input", "files": {files} }}] }}"#
        );
        let bot = Bot::parse(&bot).map_err(|problems| {
            let problems = problems.iter().map(ToString::to_string);
            problems.collect::<Vec<_>>().join("; ")
        });
        bot.map(|bot| bot.to_json()["steps"][1]["files"].to_string())
    };
    // One is written without a list.
    for files in [r#""${input.f}""#, r#"["${input.f}","${row.r}","${var.v}"]"#] {
        assert_eq!(check(files).as_deref(), Ok(files));
    }
    assert_eq!(check(r#"["${row.r}"]"#).as_deref(), Ok(r#""${row.r}""#));
    for (files, why) in [
        (r#""/etc/passwd""#, "cannot name a file itself"),
        (r#""${input.f}/../x""#, "cannot name a file itself"),
        (r#"["${input.f}", "a.txt"]"#, "files[1]: expected one"),
        (r#""${run.id}""#, "cannot name a file itself"),
        (r#""""#, "cannot name a file itself"),
        ("[]", "there must be a file"),
        ("1", "expected a string"),
        (r#""${input.s}""#, "must have the type \"file\""),
        (r#""${input.d}""#, "cannot have a default"),
        (r#""${input.no}""#, "unknown input"),
        (r#""${row.no}""#, "unknown output field"),
    ] {
        let error = check(files).unwrap_err();
        assert!(error.contains(why), "{files}: {error}");
    }
}

#[test]
fn stp_15_a_cookies_step_does_one_thing() {
    let check = |keys: &str| {
        let bot = format!(
            r#"{{ "rado": 1, "name": "x", "steps": [{{ "id": "a", "do": "cookies", {keys} }}] }}"#
        );
        let bot = Bot::parse(&bot).map(drop);
        bot.map_err(|problems| problems[0].to_string())
    };
    for keys in [
        r#""read": "a", "to": "var.a""#,
        r#""set": { "a": "b" }, "url": "https://x.test""#,
        r#""remove": "a""#,
        r#""clear": true"#,
    ] {
        assert_eq!(check(keys), Ok(()), "{keys}");
    }
    for (keys, why) in [
        (r#""url": "https://x.test""#, "read"),
        (r#""remove": "a", "clear": true"#, "clear"),
        (r#""clear": false"#, "must be true"),
        (r#""read": "a""#, "needs \"to\""),
        (r#""clear": true, "to": "var.a""#, "only for \"read\""),
    ] {
        let error = check(keys).unwrap_err();
        assert!(error.contains(why), "{keys}: {error}");
    }
}
