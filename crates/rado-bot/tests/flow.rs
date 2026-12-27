//! Reading, writing and checking flows.

use rado_bot::stage::Work;
use rado_bot::{Checked, Flow, Problem, schema, stage_docs, stage_list};
use serde_json::{Value, json};

/// The bots that the flows here can run.
fn load(path: &str) -> Result<String, String> {
    let bot = |inputs: Value, output: Value| json!({ "rado": 1, "name": "b", "inputs": inputs, "output": output, "steps": [] });
    let (text, number) = (json!({ "type": "string" }), json!({ "type": "number" }));
    let url = json!({ "type": "url" });
    let bot = match path {
        "product-list.json" => bot(json!({}), json!({ "url": url })),
        "product.json" => bot(
            json!({ "url": { "type": "url", "required": true }, "q": text }),
            json!({ "name": text, "price": number }),
        ),
        "shops/other.json" => bot(
            json!({}),
            json!({ "code": text, "url": text, "cost": number }),
        ),
        "login.json" => bot(
            json!({
                "password": { "type": "string", "secret": true },
                "name": text,
                "photo": { "type": "file" },
            }),
            json!({ "saved": { "type": "file" }, "found": text }),
        ),
        "broken.json" => json!({ "rado": 1, "name": "b", "steps": [{ "id": "a" }, 1] }),
        "flow.json" => json!({ "rado": 1, "name": "f", "stages": [] }),
        _ => return Err("not found".into()),
    };
    Ok(bot.to_string())
}

fn parse(flow: &Value) -> Result<Checked, Vec<Problem>> {
    Flow::parse(&flow.to_string(), &mut load)
}

fn flow(stages: Value) -> Value {
    json!({
        "rado": 1,
        "name": "test",
        "inputs": {
            "f": { "type": "file" },
            "n": { "type": "integer", "default": 3 },
            "word": { "type": "string" },
            "secret": { "type": "string", "secret": true },
        },
        "stages": stages,
    })
}

/// The problems in a flow with these stages, as text.
fn problems(stages: Value) -> Vec<String> {
    let problems = parse(&flow(stages)).expect_err("the flow has problems");
    problems.iter().map(Problem::to_string).collect()
}

/// The problems of `stage` after one that gives rows with some fields.
fn after_read(stage: Value) -> Vec<String> {
    match parse(&flow(json!([read(), stage]))) {
        Ok(_) => Vec::new(),
        Err(problems) => problems.iter().map(Problem::to_string).collect(),
    }
}

fn read() -> Value {
    json!({ "id": "rows", "do": "read", "file": "${input.f}", "fields": {
        "sku": { "type": "string" },
        "price": { "type": "number" },
        "tags": { "type": "list", "items": { "type": "string" } },
        "offers": { "type": "list", "items": {
            "type": "object", "fields": { "shop": { "type": "string" } } } },
    } })
}

/// The flow in section 11 of the specification, as text.
fn example() -> &'static str {
    let spec = include_str!("../../../docs/spec.md");
    let (_, rest) = spec.split_once("## 11. Flows").unwrap();
    let (_, rest) = rest.split_once("```json\n").unwrap();
    rest.split_once("```").unwrap().0
}

/// A flow that uses every stage type and most of the format.
fn everything() -> Value {
    json!({
        "rado": 1,
        "name": "everything",
        "inputs": { "f": { "type": "file" }, "n": { "type": "integer" } },
        "output": { "sku": { "type": "string" }, "shops": { "type": "integer" } },
        "stages": [
            { "id": "both", "do": "merge", "sources": [
                [{ "id": "rows", "do": "read", "file": "${input.f}", "fields": {
                    "sku": { "type": "string", "required": true }, "url": { "type": "string" } } }],
                [{ "id": "other", "do": "bot", "bot": "shops/other.json",
                   "fields": { "sku": "code", "url": "url" } }],
            ] },
            { "id": "once", "do": "unique", "by": ["sku"], "note": "why" },
            { "id": "detail", "do": "bot", "bot": "product.json", "with": { "url": "${row.url}" },
              "into": "found", "parallel": 4, "onError": "continue", "retry": 2 },
            { "id": "each", "do": "split", "field": "found" },
            { "id": "clean", "do": "set", "fields": {
                "sku": { "value": "${row.sku}", "clean": ["trim"] },
                "label": "${row.name} ${run.id}",
                "sale": { "js": "row.price < 5", "type": "boolean" },
                "list": { "value": [1, "${input.n}"], "type": "list", "items": { "type": "integer" } },
            } },
            { "id": "some", "do": "filter", "when": { "all": [
                { "at_most": ["${row.price}", 10] }, { "not": { "equals": ["${row.sale}", true] } },
                { "any": [{ "at_least": ["${row.price}", 1] }, { "js": "row.sale" }] },
                { "matches": ["${row.sku}", "^a"] }] } },
            { "id": "prices", "do": "join", "by": { "sku": "code" }, "fields": ["cost"],
              "only": "matched", "stages": [
                { "id": "costs", "do": "bot", "bot": "shops/other.json" }] },
            { "id": "order", "do": "sort", "by": ["sku", { "price": "desc" }] },
            { "id": "sum", "do": "group", "by": ["sku"], "fields": {
                "shops": "count", "lowest": { "min": "price" }, "all": { "list": "cost" } } },
            { "id": "few", "do": "limit", "max": "${input.n}" },
            { "id": "keep", "do": "store", "by": ["sku"], "only": ["new", "changed"], "to": "is",
              "ignore": ["all"] },
        ],
    })
}

#[test]
fn flw_1_the_example_is_valid_and_formatted() {
    let checked = Flow::parse(example(), &mut load).unwrap();
    assert_eq!(
        checked.flow.to_json(),
        serde_json::from_str::<Value>(example()).unwrap()
    );
    let again = Flow::parse(&checked.flow.to_text(), &mut load).unwrap();
    assert_eq!(again.flow, checked.flow);
    assert_eq!(again.flow.to_text(), checked.flow.to_text());
    // Its bots come with it, each once.
    let bots: Vec<_> = checked.bots.keys().collect();
    assert_eq!(bots, ["product-list.json", "product.json"]);
    assert!(Flow::is_in(example()));
    assert!(!Flow::is_in(&load("product.json").unwrap()));
}

#[test]
fn flw_1_every_stage_survives_a_round_trip() {
    let json = everything();
    let checked = parse(&json).unwrap();
    assert_eq!(checked.flow.to_json(), json);
    assert_eq!(checked.warnings, []);
    let text = json.to_string();
    for def in Work::defs() {
        assert!(
            text.contains(&format!("\"do\":\"{}\"", def.name)),
            "{}",
            def.name
        );
    }
    // Nested stages come last, and each is on a line of its own.
    let text = checked.flow.to_text();
    assert!(
        text.contains("\n        { \"id\": \"costs\", \"do\": \"bot\""),
        "{text}"
    );
}

#[test]
fn flw_1_the_shortest_form_is_written() {
    let mut json = flow(json!([read(), { "id": "a", "do": "set", "fields": {
        "a": { "value": "x", "clean": [] },
    } }, { "id": "b", "do": "sort", "by": [{ "a": "asc" }] },
       { "id": "c", "do": "join", "by": { "a": "url" }, "fields": { "url": "url" }, "stages": [
        { "id": "d", "do": "bot", "bot": "product-list.json" }] }]));
    let stages = parse(&json).unwrap().flow.to_json()["stages"].take();
    json = stages;
    assert_eq!(json[1]["fields"], json!({ "a": "x" }));
    assert_eq!(json[2]["by"], json!(["a"]));
    assert_eq!(json[3]["by"], json!({ "a": "url" }));
    assert_eq!(json[3]["fields"], json!(["url"]));
}

#[test]
fn flw_1_the_schema_agrees_with_the_reader() {
    let schema = jsonschema::draft202012::new(&schema()).unwrap();
    for flow in [serde_json::from_str(example()).unwrap(), everything()] {
        let errors: Vec<_> = schema.iter_errors(&flow).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{errors:?}");
    }
    let broken = [
        ("/rado", json!(2)),
        ("/settings", json!({})),
        ("/stages/0/sources/0/0/file", json!("a.csv")),
        ("/stages/1/by", json!("sku")),
        ("/stages/1/timeout", json!(1)),
        ("/stages/1/do", json!("goto")),
        ("/stages/2/bot", json!("../product.json")),
        ("/stages/2/bot", json!("/product.json")),
        ("/stages/2/bot", json!("a/../product.json")),
        ("/stages/2/bot", json!("C:product.json")),
        ("/stages/2/parallel", json!(17)),
        ("/stages/5/when", json!({ "exists": "a" })),
        ("/stages/7/by/1", json!({ "price": "down" })),
        ("/stages/8/fields/shops", json!("many")),
        ("/stages/10/only", json!(["old"])),
    ];
    for (path, value) in broken {
        let mut flow = everything();
        let (parent, key) = path.rsplit_once('/').unwrap();
        match flow.pointer_mut(parent).unwrap() {
            Value::Array(items) => items[key.parse::<usize>().unwrap()] = value.clone(),
            parent => parent[key] = value.clone(),
        }
        assert!(parse(&flow).is_err(), "reader: {path} {value}");
        assert!(!schema.is_valid(&flow), "schema: {path} {value}");
    }
}

#[test]
fn flw_1_the_stages_are_documented() {
    let list = stage_list();
    assert_eq!(list.as_array().unwrap().len(), Work::defs().len());
    for def in Work::defs() {
        assert!(def.help.ends_with('.'), "{}", def.name);
        let docs = stage_docs(def.name).unwrap();
        for key in docs["keys"].as_array().unwrap() {
            assert!(!key["help"].as_str().unwrap().is_empty(), "{key}");
        }
    }
    let types: Vec<_> = stage_docs("filter").unwrap()["types"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(types[0]["name"], "Test");
}

#[test]
fn flw_2_the_first_stage_makes_rows() {
    let not_first = "stages[0].do: the first stage must make rows; expected bot, read or merge";
    assert_eq!(
        problems(json!([{ "id": "a", "do": "unique", "by": ["x"] }])),
        [not_first]
    );
    assert_eq!(problems(json!([])), ["stages: there must be a stage"]);
    let mut again = read();
    again["id"] = "b".into();
    assert_eq!(
        after_read(again),
        [
            "stages[1].do: \"read\" can only be the first of its stages; \"join\" adds the fields \
          of a file's rows"
        ]
    );
    // The same holds for the lists inside, and ids are unique in all of them.
    assert_eq!(
        after_read(json!({ "id": "j", "do": "join", "by": ["sku"], "stages": [
            { "id": "rows", "do": "limit", "max": 1 }] })),
        [
            "stages[1].stages[0].id: the id \"rows\" is already used by stages[0]",
            "stages[1].stages[0].do: the first stage must make rows; expected bot, read or merge",
        ]
    );
}

#[test]
fn flw_3_a_field_must_come_from_a_stage_before() {
    let gives =
        |at: &str, name: &str| format!("stages[1].{at}: no stage before gives the field {name:?}");
    let known = "; there are sku, price, tags, offers";
    for (stage, at) in [
        (json!({ "do": "unique", "by": ["sku", "x"] }), "by[1]"),
        (json!({ "do": "sort", "by": [{ "x": "desc" }] }), "by[0]"),
        (json!({ "do": "split", "field": "x" }), "field"),
        (json!({ "do": "group", "by": ["x"], "fields": {} }), "by[0]"),
        (
            json!({ "do": "group", "fields": { "a": { "first": "x" } } }),
            "fields.a.first",
        ),
        (
            json!({ "do": "store", "by": ["sku"], "ignore": ["x"] }),
            "ignore[0]",
        ),
        (
            json!({ "do": "set", "fields": { "a": "${row.x}" } }),
            "fields.a",
        ),
        (
            json!({ "do": "set", "fields": { "a": { "value": "-${row.x}" } } }),
            "fields.a.value",
        ),
        (
            json!({ "do": "filter", "when": { "equals": [1, "${row.x}"] } }),
            "when.equals[1]",
        ),
        (
            json!({ "do": "bot", "bot": "product.json", "with": { "url": "${row.x}" }, "into": "a" }),
            "with.url",
        ),
    ] {
        let mut stage = stage;
        stage["id"] = "b".into();
        assert_eq!(after_read(stage), [gives(at, "x") + known]);
    }
    // A set works from the row as it came in, and a stage sees nothing of those after it.
    assert_eq!(
        after_read(json!({ "id": "b", "do": "set", "fields": { "a": "x", "b": "${row.a}" } })),
        [gives("fields.b", "a") + known]
    );
    // A group has only what it names.
    assert_eq!(
        problems(
            json!([read(), { "id": "b", "do": "group", "by": ["sku"], "fields": { "n": "count" } },
            { "id": "c", "do": "unique", "by": ["pric"] }])
        ),
        ["stages[2].by[0]: no stage before gives the field \"pric\"; there are sku, n"]
    );
    let suggested = after_read(json!({ "id": "b", "do": "unique", "by": ["prise"] }));
    assert_eq!(
        suggested,
        [gives("by[0]", "prise") + "; did you mean \"price\"?"]
    );
}

#[test]
fn flw_3_the_output_comes_from_the_stages() {
    let mut json = flow(json!([read()]));
    json["output"] = json!({ "sku": { "type": "string" }, "prices": { "type": "number" } });
    let problems = parse(&json).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].path, "output.prices");
    assert_eq!(problems[0].suggestion.as_deref(), Some("price"));
}

#[test]
fn flw_3_bots_must_be_valid_and_get_their_inputs() {
    let run = |bot: &str, with: Value| {
        problems(json!([{ "id": "a", "do": "bot", "bot": bot, "with": with }]))
    };
    assert_eq!(
        run("none.json", json!({})),
        ["stages[0].bot: cannot read none.json: not found"]
    );
    let broken = &run("broken.json", json!({}))[0];
    assert!(
        broken.starts_with("stages[0].bot: broken.json is not valid: 1:")
            && broken.ends_with("steps[0]: missing key \"do\" (1 more)"),
        "{broken}"
    );
    assert_eq!(
        run("flow.json", json!({})),
        ["stages[0].bot: flow.json is a flow, and this stage runs a bot"]
    );
    assert_eq!(
        run("product.json", json!({ "ulr": "x" })),
        [
            "stages[0]: the bot needs a value for its input \"url\"; give it in \"with\"",
            "stages[0].with.ulr: unknown input of the bot \"ulr\"; did you mean \"url\"?",
        ]
    );
    // What comes after a bot that cannot be used is still checked, as far as it can be.
    let after = json!([{ "id": "a", "do": "bot", "bot": "none.json" },
        { "id": "b", "do": "unique", "by": ["x"] },
        { "id": "c", "do": "filter", "when": { "equals": ["${input.wrod}", "${loop.index}"] } }]);
    let found = problems(after);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(
        found[1].ends_with("unknown input \"wrod\"; did you mean \"word\"?"),
        "{found:?}"
    );
    assert!(
        found[2].contains("${loop.index} is only for bots"),
        "{found:?}"
    );
}

#[test]
fn flw_3_only_set_changes_a_field() {
    let twice = |at: &str, name: &str, hint: &str| {
        [format!(
            "stages[1]{at}: a stage before gives the field {name:?} already; {hint}"
        )]
    };
    let rename = "give it another name with \"fields\"";
    let mut run = json!({ "id": "b", "do": "bot", "bot": "product.json", "with": { "url": "x" } });
    assert_eq!(after_read(run.clone()), twice("", "price", rename));
    run["fields"] = json!({ "cost": "price", "name": "name" });
    assert_eq!(after_read(run.clone()), [""; 0]);
    run["fields"] = json!(["prices"]);
    assert_eq!(
        after_read(run.clone()),
        [
            "stages[1].fields[0]: unknown output field of the bot \"prices\"; did you mean \"price\"?"
        ]
    );
    run["fields"] = Value::Null;
    run.as_object_mut().unwrap().remove("fields");
    run["into"] = "sku".into();
    assert_eq!(
        after_read(run),
        twice(".into", "sku", "choose another name")
    );
    assert_eq!(
        after_read(json!({ "id": "b", "do": "store", "by": ["sku"], "to": "price" })),
        twice(".to", "price", "choose another name")
    );
    assert_eq!(
        after_read(json!({ "id": "b", "do": "set", "fields": { "price": 1 } })),
        [""; 0]
    );
}

#[test]
fn flw_3_a_secret_goes_only_to_a_secret_input() {
    let with = |name: &str| {
        flow(
            json!([{ "id": "a", "do": "bot", "bot": "login.json", "with": { name: "${input.secret}" } }]),
        )
    };
    assert!(parse(&with("password")).is_ok());
    let problem = &parse(&with("name")).unwrap_err()[0];
    assert_eq!(problem.path, "stages[0].with.name");
    assert!(
        problem
            .message
            .contains("is secret, but this one of the bot is not")
    );
    let set = after_read(json!({ "id": "b", "do": "set", "fields": { "a": "x${input.secret}" } }));
    assert!(
        set[0].contains("can only go to a secret input of a bot"),
        "{set:?}"
    );
}

#[test]
fn flw_3_types_are_followed() {
    // An object in a list adds its fields; anything else takes the place of the list.
    let split = |field: &str, next: Value| {
        problems(json!([read(), { "id": "b", "do": "split", "field": field }, next]))
    };
    let next = json!({ "id": "c", "do": "unique", "by": ["x"] });
    let found = split("offers", next.clone());
    assert!(
        found[0].ends_with("there are sku, price, tags, shop"),
        "{found:?}"
    );
    let found = split("tags", next);
    assert!(
        found[0].ends_with("there are sku, price, offers, tags"),
        "{found:?}"
    );
    assert_eq!(
        after_read(json!({ "id": "b", "do": "split", "field": "sku" })),
        ["stages[1].field: \"sku\" is not a list"]
    );
    // What was cleaned to a number is one.
    let sum = |clean: Value| {
        parse(&flow(json!([read(),
            { "id": "b", "do": "set", "fields": { "n": { "value": "${row.sku}", "clean": clean } } },
            { "id": "c", "do": "group", "fields": { "sum": { "sum": "n" } } }])))
    };
    assert!(sum(json!(["trim", { "number": "." }])).is_ok());
    let problem = &sum(json!(["trim"])).unwrap_err()[0];
    assert_eq!(problem.path, "stages[2].fields.sum.sum");
    let untyped = after_read(json!({ "id": "b", "do": "set", "fields": { "a": [1] } }));
    assert!(untyped[0].contains("this needs a type"), "{untyped:?}");
    let script = after_read(json!({ "id": "b", "do": "set", "fields": { "a": { "js": "1" } } }));
    assert_eq!(
        script,
        ["stages[1].fields.a: what a script gives needs a \"type\""]
    );
}

#[test]
fn flw_4_a_bot_is_in_the_folder_of_the_flow() {
    for path in [
        "../product.json",
        "/product.json",
        "a/../product.json",
        "a//b",
        "./a",
        "a\\b",
        "C:a",
    ] {
        let mut asked = false;
        let flow = flow(json!([{ "id": "a", "do": "bot", "bot": path }])).to_string();
        let problems = Flow::parse(&flow, &mut |path| {
            asked = true;
            load(path)
        });
        let problems = problems.unwrap_err();
        assert!(
            problems[0].message.contains("is not the path of a file"),
            "{path}"
        );
        assert!(!asked, "{path} was read");
    }
    // As the editor makes one.
    let problems = parse(&flow(json!([{ "id": "a", "do": "bot", "bot": "" }]))).unwrap_err();
    assert_eq!(problems[0].message, "choose a bot, or make a new one");
}

/// `store` would call each row changed, since 5 is not "5".
#[test]
fn flw_8_a_number_that_becomes_a_text_is_warned_of() {
    let warnings = |set: Value| {
        let stages = json!([
            { "id": "a", "do": "bot", "bot": "product.json", "with": { "url": "https://a.example" } },
            { "id": "s", "do": "set", "fields": { "price": set } },
        ]);
        let checked = parse(&flow(stages)).unwrap();
        let warnings = checked.warnings.iter().map(Problem::to_string);
        warnings.collect::<Vec<_>>()
    };
    let replace = json!([{ "replace": ["5", "6"] }]);
    let found = warnings(json!({ "value": "${row.price}", "clean": replace }));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("stages[1].fields.price: \"price\" was a number, and is a text"),
        "{found:?}"
    );
    for set in [
        json!({ "value": "${row.price}", "clean": replace, "type": "number" }),
        json!({ "value": "${row.price}", "clean": replace, "type": "string" }),
        json!({ "value": "${row.price}", "clean": [{ "round": 1 }] }),
        json!("${row.price}"),
    ] {
        assert_eq!(warnings(set.clone()), [""; 0], "{set}");
    }
}

#[test]
fn flw_12_sources_fit_together() {
    let bot = |id: &str, bot: &str| json!([{ "id": id, "do": "bot", "bot": bot }]);
    let merge = |sources: Value| {
        parse(&flow(
            json!([{ "id": "m", "do": "merge", "sources": sources }]),
        ))
    };
    // `url` is a URL in one and a string in the other.
    let problems = merge(json!([
        bot("a", "product-list.json"),
        bot("b", "shops/other.json")
    ]));
    let problems = problems.unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].path, "stages[0].sources[1]");
    let checked = merge(json!([
        bot("a", "product-list.json"),
        bot("b", "login.json")
    ]))
    .unwrap();
    let warnings: Vec<_> = checked.warnings.iter().map(Problem::to_string).collect();
    assert_eq!(
        warnings,
        [
            "stages[0].sources[0]: \"product-list.json\" gives no \"saved\", \"found\", unlike another source, so its \
             rows will have null there",
            "stages[0].sources[1]: \"login.json\" gives no \"url\", unlike another source, so its rows will \
             have null there",
        ]
    );
    assert!(checked.warnings[1].position > checked.warnings[0].position);
    let empty = merge(json!([[], bot("b", "login.json")])).unwrap_err();
    assert_eq!(
        empty[0].to_string(),
        "stages[0].sources[0]: source 1 has no stage yet"
    );

    let join = |by: Value, more: Value| {
        let mut stage = json!({ "id": "j", "do": "join", "by": by,
            "stages": bot("a", "shops/other.json") });
        stage
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        after_read(stage)
    };
    assert_eq!(join(json!({ "sku": "code" }), json!({})), [""; 0]);
    assert_eq!(
        join(json!({ "sku": "cod" }), json!({ "fields": ["cots"] })),
        [
            "stages[1].by.sku: unknown field of the other source \"cod\"; did you mean \"code\"?",
            "stages[1].fields[0]: unknown field of the other source \"cots\"; did you mean \"cost\"?",
        ]
    );
    assert_eq!(
        join(
            json!({ "sku": "code" }),
            json!({ "only": "unmatched", "into": "x" })
        ),
        ["stages[1].into: rows without a match get no fields; leave this out"]
    );
}

#[test]
fn saf_8_a_flow_cannot_name_a_file() {
    let run = |photo: Value| {
        parse(&flow(
            json!([{ "id": "a", "do": "bot", "bot": "login.json" },
            { "id": "b", "do": "bot", "bot": "login.json", "into": "x", "with": { "photo": photo } }]),
        ))
    };
    assert!(run(json!("${input.f}")).is_ok());
    assert!(run(json!("${row.saved}")).is_ok());
    for photo in [
        "/etc/passwd",
        "${row.found}",
        "${input.word}",
        "${input.f}x",
    ] {
        let problems = run(json!(photo)).unwrap_err();
        assert_eq!(problems[0].path, "stages[1].with.photo", "{photo}");
        assert!(
            problems[0]
                .message
                .contains("a flow cannot name a file itself")
        );
    }
    let made = after_read(json!({ "id": "b", "do": "set", "fields": {
        "a": { "value": "/etc/passwd", "type": "file" } } }));
    assert!(
        made[0].contains("only an input or a bot can give a file"),
        "{made:?}"
    );

    let mut json = flow(json!([read()]));
    json["inputs"]["f"]["default"] = "/etc/passwd".into();
    assert_eq!(parse(&json).unwrap_err()[0].path, "stages[0].file");
    json["inputs"]["f"] = json!({ "type": "string" });
    assert_eq!(parse(&json).unwrap_err()[0].path, "stages[0].file");
}
