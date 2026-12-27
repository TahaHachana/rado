//! `rado run` with flows over the rows of files. Nothing here needs a browser.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rado-flow-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }

    /// Runs the command in this folder. Returns the exit code, the rows and standard error.
    fn rado(&self, args: &[&str]) -> (i32, Vec<Value>, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap();
        let rows = String::from_utf8(out.stdout).unwrap();
        let rows = rows.lines().map(|l| serde_json::from_str(l).unwrap());
        let err = String::from_utf8(out.stderr).unwrap();
        (out.status.code().unwrap(), rows.collect(), err)
    }

    /// Runs these stages after one that reads `rows.jsonl`.
    fn flow(&self, stages: Value, output: Value, args: &[&str]) -> (i32, Vec<Value>, String) {
        self.write("flow.json", &flow(stages, output).to_string());
        let mut all = vec!["run", "flow.json", "--input", "f=rows.jsonl", "--json"];
        all.extend(args);
        self.rado(&all)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The fields that the rows here have.
fn fields() -> Value {
    json!({
        "name": { "type": "string" },
        "price": { "type": "number" },
        "day": { "type": "datetime" },
        "tags": { "type": "list", "items": { "type": "string" } },
        "offers": { "type": "list", "items": { "type": "object", "fields": {
            "shop": { "type": "string" }, "cost": { "type": "number" } } } },
    })
}

fn flow(stages: Value, output: Value) -> Value {
    let mut all = vec![json!({
        "id": "rows", "do": "read", "file": "${input.f}", "fields": fields() })];
    all.extend(stages.as_array().unwrap().iter().cloned());
    json!({
        "rado": 1,
        "name": "test",
        "inputs": { "f": { "type": "file", "required": true }, "n": { "type": "integer", "default": 2 } },
        "output": output,
        "stages": all,
    })
}

fn lines(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

/// What the stages give for these rows, as lists of the fields that `output` declares.
fn through(name: &str, rows: &[Value], stages: Value, output: Value) -> Vec<Value> {
    let folder = Folder::new(name);
    folder.write("rows.jsonl", &lines(rows));
    let (code, rows, err) = folder.flow(stages, output, &[]);
    assert_eq!(code, 0, "{err}");
    let list = |row: Value| match row {
        Value::Object(row) => row.into_iter().map(|(_, value)| value).collect(),
        other => other,
    };
    rows.into_iter().map(list).collect()
}

/// The counts of a stage without how long it took.
fn without_time(stage: &Value) -> Value {
    let mut stage = stage.clone();
    assert!(
        stage
            .as_object_mut()
            .unwrap()
            .remove("ms")
            .unwrap()
            .is_u64()
    );
    stage
}

fn string() -> Value {
    json!({ "type": "string" })
}

fn number() -> Value {
    json!({ "type": "number" })
}

#[test]
fn flw_7_files_of_all_kinds_give_the_same_rows() {
    let folder = Folder::new("kinds");
    folder.write("flow.json", &flow(json!([]), fields()).to_string());
    folder.write(
        "a.csv",
        "extra,price,name,day,tags,offers\r\n1, 2.5 ,\"a, \"\"b\"\"\",2026-01-31,\"[\"\"x\"\"]\",\r\n\r\n,,c,,,\"[{\"\"shop\"\": \"\"s\"\"}]\"\r\n",
    );
    let rows = [
        json!({ "price": "2.5", "name": "a, \"b\"", "day": "2026-01-31", "tags": ["x"], "extra": 1 }),
        json!({ "name": "c", "price": null, "offers": [{ "shop": "s" }] }),
    ];
    folder.write("a.jsonl", &format!("{}\n\n{}", rows[0], rows[1]));
    folder.write("a.JSON", &format!("{:#}\n", json!(rows)));
    let expected = [
        json!({ "name": "a, \"b\"", "price": 2.5, "day": "2026-01-31", "tags": ["x"], "offers": null }),
        json!({ "name": "c", "price": null, "day": null, "tags": null,
                "offers": [{ "shop": "s", "cost": null }] }),
    ];
    for file in ["a.csv", "a.jsonl", "a.JSON"] {
        let (code, rows, err) = folder.rado(&["run", "flow.json", "--input", &format!("f={file}")]);
        assert_eq!(code, 0, "{file}: {err}");
        assert_eq!(rows, expected, "{file}");
    }
}

#[test]
fn flw_7_a_file_that_does_not_fit_is_known_before_the_start() {
    let folder = Folder::new("unfit");
    folder.write("flow.json", &flow(json!([]), json!({})).to_string());
    folder.write("a.csv", "name,prise\n");
    folder.write("a.txt", "");
    for (file, why) in [
        ("a.csv", "a.csv has no column \"price\"; it has name, prise"),
        ("a.txt", "a.txt is not a .csv, .json or .jsonl file"),
        ("b.csv", "cannot read b.csv"),
    ] {
        let (code, _, err) = folder.rado(&["run", "flow.json", "--input", &format!("f={file}")]);
        assert_eq!(code, 2, "{file}");
        assert!(err.contains(&format!("error: rows: {why}")), "{err}");
    }
    let (code, _, err) = folder.rado(&["run", "flow.json"]);
    assert_eq!(code, 2);
    assert!(err.contains("input f: required"), "{err}");
}

#[test]
fn flw_7_what_is_wrong_in_a_file_has_a_place() {
    let folder = Folder::new("wrong");
    folder.write(
        "flow.json",
        &flow(json!([]), json!({ "name": string() })).to_string(),
    );
    let good = json!({ "name": "a" });
    for (file, text, why) in [
        (
            "a.jsonl",
            format!("{good}\n[1]\n"),
            "a.jsonl: line 2 is not an object",
        ),
        (
            "b.jsonl",
            format!("{good}\n\n{{\n"),
            "b.jsonl: line 3 is not valid JSON",
        ),
        (
            "a.json",
            format!("[{good},\n 1]"),
            "a.json: item 1 of the list is not an object",
        ),
        (
            "b.json",
            format!("[{good}"),
            "b.json: EOF while parsing a list at line 1",
        ),
        (
            "c.json",
            good.to_string(),
            "c.json: invalid type: map, expected a list of objects",
        ),
        (
            "a.csv",
            "name,price,day,tags,offers\na,,,,\nb\n".into(),
            "a.csv: line 3 has 1 cells",
        ),
    ] {
        folder.write(file, &text);
        let (code, rows, err) = folder.rado(&["run", "flow.json", "--input", &format!("f={file}")]);
        assert_eq!(code, 1, "{file}");
        assert!(err.contains(why), "{err}");
        // What came before is kept.
        assert_eq!(rows.len(), usize::from(file != "c.json"), "{file}");
    }
}

#[test]
fn flw_8_set_works_from_the_row_as_it_came() {
    let row = json!({ "name": " A ", "price": 3, "tags": ["1.2 m", "x 3"] });
    let found = through(
        "set",
        &[row],
        json!([{ "id": "s", "do": "set", "fields": {
            "name": { "value": "${row.name}", "clean": ["trim", "lower"] },
            "was": "${row.name}!",
            "price": { "value": "${row.price}", "type": "string" },
            "same": "${row.price}",
            "tags": { "value": "${row.tags}", "clean": [{ "number": "." }] },
            "list": { "value": ["${input.n}", "7"], "type": "list", "items": { "type": "integer" } },
            "none": { "value": "${row.day}", "clean": ["trim"] },
            "yes": true,
        } }]),
        json!({
            "name": string(), "was": string(), "price": string(), "same": number(),
            "tags": { "type": "list", "items": number() },
            "list": { "type": "list", "items": { "type": "integer" } },
            "none": string(), "yes": { "type": "boolean" },
        }),
    );
    assert_eq!(
        found,
        [json!(["a", " A !", "3", 3, [1.2, 3], [2, 7], null, true])]
    );
}

#[test]
fn flw_9_filter_knows_numbers_dates_and_null() {
    let rows = [
        json!({ "name": "a", "price": 1, "day": "2026-01-31T23:00:00Z" }),
        json!({ "name": "b", "price": 10, "day": "2026-02-01T00:30:00+02:00" }),
        json!({ "name": "c", "price": null, "day": "2026-03-01" }),
    ];
    let names = |test: Value| -> String {
        let stages = json!([{ "id": "f", "do": "filter", "when": test }]);
        let found = through("filter", &rows, stages, json!({ "name": string() }));
        found.iter().map(|row| row[0].as_str().unwrap()).collect()
    };
    for (test, kept) in [
        (json!({ "at_most": ["${row.price}", 9] }), "a"),
        (json!({ "at_least": ["${row.price}", "${input.n}"] }), "b"),
        (json!({ "not": { "at_least": ["${row.price}", 1] } }), "c"),
        (
            json!({ "at_most": ["${row.day}", "2026-01-31T22:30:00Z"] }),
            "b",
        ),
        (json!({ "equals": ["${row.price}", null] }), "c"),
        (json!({ "matches": ["${row.name}", "[ab]"] }), "ab"),
        (
            json!({ "any": [{ "equals": ["${row.name}", "a"] }, { "equals": ["${row.name}", "c"] }] }),
            "ac",
        ),
        (
            json!({ "all": [{ "matches": ["${row.name}", "[ab]"] }, { "equals": ["${row.price}", 1] }] }),
            "a",
        ),
    ] {
        assert_eq!(names(test.clone()), kept, "{test}");
    }
}

#[test]
fn flw_11_unique_and_split() {
    let rows = [
        json!({ "name": "a", "price": 1, "tags": ["x", "y"], "offers": [{ "shop": "s", "cost": 5 }, null] }),
        json!({ "name": "a", "price": 1.0, "tags": ["z"] }),
        json!({ "name": "a", "price": null, "tags": [] }),
        json!({ "name": "a", "price": null, "tags": ["w"] }),
        json!({ "name": "b", "price": 1, "tags": null }),
    ];
    let unique = json!({ "id": "u", "do": "unique", "by": ["name", "price"] });
    let output = json!({ "name": string(), "price": number() });
    assert_eq!(
        through("unique", &rows, json!([unique]), output),
        [json!(["a", 1]), json!(["a", null]), json!(["b", 1])]
    );
    let split = json!([{ "id": "s", "do": "split", "field": "tags" }]);
    let output = json!({ "name": string(), "tags": string() });
    assert_eq!(
        through("split", &rows, split, output),
        [
            json!(["a", "x"]),
            json!(["a", "y"]),
            json!(["a", "z"]),
            json!(["a", "w"])
        ]
    );
    let split = json!([{ "id": "s", "do": "split", "field": "offers" }]);
    let output = json!({ "name": string(), "shop": string(), "cost": number() });
    assert_eq!(
        through("objects", &rows, split, output),
        [json!(["a", "s", 5]), json!(["a", null, null])]
    );
}

#[test]
fn flw_11_sort_puts_null_last_and_keeps_equal_rows_in_order() {
    let row = |name: &str, price: Value| json!({ "name": name, "price": price });
    let rows = [
        row("e", json!(null)),
        row("d", json!(10)),
        row("c", json!(9)),
        row("a", json!(10)),
        row("b", json!(null)),
        row("f", json!(9.5)),
    ];
    let names = |by: Value| -> String {
        let stages = json!([{ "id": "s", "do": "sort", "by": by }]);
        let found = through("sort", &rows, stages, json!({ "name": string() }));
        found.iter().map(|row| row[0].as_str().unwrap()).collect()
    };
    assert_eq!(names(json!(["price"])), "cfdaeb");
    assert_eq!(names(json!([{ "price": "desc" }])), "dafceb");
    assert_eq!(names(json!([{ "price": "desc" }, "name"])), "adfcbe");
}

#[test]
fn flw_11_group_works_out_values() {
    let rows = [
        json!({ "name": "a", "price": 3, "day": "2026-02-01" }),
        json!({ "name": "b", "price": null }),
        json!({ "name": "a", "price": null, "day": "2026-01-01" }),
        json!({ "name": "a", "price": 1.5 }),
    ];
    let whole = json!({ "type": "integer" });
    let fields = json!({
        "n": "count", "sum": { "sum": "price" }, "low": { "min": "price" }, "last": { "max": "day" },
        "mid": { "average": "price" }, "first": { "first": "day" }, "all": { "list": "price" },
    });
    let output = json!({
        "name": string(), "n": whole, "sum": number(), "low": number(), "last": { "type": "datetime" },
        "mid": number(), "first": { "type": "datetime" }, "all": { "type": "list", "items": number() },
    });
    assert_eq!(
        through(
            "group",
            &rows,
            json!([{ "id": "g", "do": "group", "by": ["name"], "fields": fields }]),
            output
        ),
        [
            json!(["a", 3, 4.5, 1.5, "2026-02-01", 2.25, "2026-02-01", [3, 1.5]]),
            json!(["b", 1, 0, null, null, null, null, []]),
        ]
    );
    // Without `by`, all rows are one group.
    let all = json!([{ "id": "g", "do": "group", "fields": { "n": "count" } }]);
    assert_eq!(
        through("all", &rows, all, json!({ "n": whole })),
        [json!([4])]
    );
}

/// The file is broken near its end. A flow that waited for all of it would give nothing.
#[test]
fn flw_14_rows_stream_and_limit_ends_what_comes_before() {
    let folder = Folder::new("stream");
    let good: Vec<_> = (0..5000)
        .map(|i| json!({ "name": format!("n{i}") }))
        .collect();
    folder.write("rows.jsonl", &format!("{}broken\n", lines(&good)));
    let output = json!({ "name": string() });
    let once = json!({ "id": "once", "do": "unique", "by": ["name"] });

    let (code, rows, err) = folder.flow(json!([once]), output.clone(), &[]);
    assert_eq!((code, rows.len()), (1, 5000), "{err}");
    assert_eq!(rows[4999]["name"], "n4999");

    // It never gets there.
    let limit = json!({ "id": "few", "do": "limit", "max": "${input.n}" });
    let (code, rows, err) = folder.flow(json!([once, limit]), output.clone(), &[]);
    assert_eq!((code, rows.len()), (0, 2), "{err}");
    let summary: Value = serde_json::from_str(err.lines().last().unwrap()).unwrap();
    assert_eq!(
        without_time(&summary["stages"][1]),
        json!({ "stage": "once", "in": 2, "out": 2, "dropped": 0 })
    );
    let (code, rows, _) = folder.flow(json!([once]), output.clone(), &["--max-rows", "3"]);
    assert_eq!((code, rows.len()), (0, 3));

    // Sorting needs them all.
    let sort = json!({ "id": "sort", "do": "sort", "by": ["name"] });
    let (code, rows, _) = folder.flow(json!([sort]), output, &[]);
    assert_eq!((code, rows.len()), (1, 0));
}

#[test]
fn flw_16_errors_end_the_flow_drop_the_row_or_leave_null() {
    let folder = Folder::new("errors");
    folder.write(
        "rows.jsonl",
        &lines(&[
            json!({ "name": "1 m" }),
            json!({ "name": "x" }),
            json!({ "name": "3 m" }),
        ]),
    );
    let output = json!({ "name": string(), "n": number() });
    let run = |on_error: &str, args: &[&str]| {
        let set = json!([{ "id": "size", "do": "set", "onError": on_error, "fields": {
            "n": { "value": "${row.name}", "clean": [{ "number": "." }] } } }]);
        let (code, rows, err) = folder.flow(set, output.clone(), args);
        let told: Vec<Value> = err
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let sizes: Vec<_> = rows.iter().map(|row| row["n"].clone()).collect();
        (code, sizes, told)
    };
    let (code, sizes, told) = run("fail", &[]);
    assert_eq!((code, sizes), (1, vec![json!(1)]));
    let error = &told.last().unwrap()["error"];
    assert_eq!(error["step"], "size");
    assert_eq!(error["position"], "row 1");
    assert_eq!(error["code"], "invalid_value");
    assert_eq!(error["facts"]["field"], "n");

    let (code, sizes, told) = run("skip", &[]);
    assert_eq!((code, sizes), (0, vec![json!(1), json!(3)]));
    assert_eq!(told[0]["event"], "error");
    assert_eq!(told[1]["absorbed"], 1);
    assert_eq!(
        without_time(&told[1]["stages"][1]),
        json!({ "stage": "size", "in": 3, "out": 2, "dropped": 1 })
    );

    let (code, sizes, _) = run("continue", &["--strict"]);
    assert_eq!((code, sizes), (1, vec![json!(1), json!(null), json!(3)]));
}

/// A cell that is wrong costs the row, or just that field.
#[test]
fn flw_16_read_passes_over_what_it_cannot_convert() {
    let folder = Folder::new("cells");
    folder.write("a.csv", "name,price,day,tags,offers\na,1,,,\nb,none,,,\n");
    for (on_error, rows) in [("skip", 1), ("continue", 2)] {
        let mut flow = flow(json!([]), json!({ "name": string(), "price": number() }));
        flow["stages"][0]["onError"] = on_error.into();
        folder.write("flow.json", &flow.to_string());
        let (code, found, err) = folder.rado(&["run", "flow.json", "--input", "f=a.csv", "--json"]);
        assert_eq!((code, found.len()), (0, rows), "{err}");
        let told: Value = serde_json::from_str(err.lines().next().unwrap()).unwrap();
        assert_eq!(told["error"]["facts"]["line"], 3);
        if rows == 2 {
            assert_eq!(found[1], json!({ "name": "b", "price": null }));
        }
    }
}

#[test]
fn flw_5_rows_end_as_the_output_declares() {
    let folder = Folder::new("output");
    folder.write(
        "rows.jsonl",
        &lines(&[json!({ "name": "7", "price": 1 }), json!({ "price": 2 })]),
    );
    let output = json!({ "price": string(), "name": { "type": "integer", "required": true } });
    let (code, rows, err) = folder.flow(json!([]), output, &["--out", "out.csv"]);
    assert_eq!((code, rows.len()), (1, 0));
    assert_eq!(folder.read("out.csv"), "price,name\r\n1,7\r\n");
    let summary: Value = serde_json::from_str(err.lines().last().unwrap()).unwrap();
    assert_eq!(
        summary["error"]["message"],
        "name: required, but has no value"
    );
    assert_eq!(summary["error"]["position"], "row 1");
}

#[test]
fn flw_17_the_options_that_do_not_fit_say_so() {
    let folder = Folder::new("options");
    let row = lines(&[json!({ "name": "a" })]);
    folder.write("rows.jsonl", &row);
    folder.write("many.json", r#"[{ "f": "rows.jsonl" }]"#);
    folder.write("one.json", r#"{ "f": "rows.jsonl" }"#);
    folder.write(
        "flow.json",
        &flow(json!([]), json!({ "name": string() })).to_string(),
    );
    let (code, _, err) = folder.rado(&["run", "flow.json", "--inputs", "many.json"]);
    assert_eq!(code, 2);
    assert!(err.contains("can be a `read`"), "{err}");
    let (code, _, err) = folder.rado(&["run", "flow.json", "--parallel", "2"]);
    assert_eq!(code, 2);
    assert!(err.contains("with \"parallel\""), "{err}");

    // The rows must not replace what they come from.
    let args = [
        "run",
        "flow.json",
        "--inputs",
        "one.json",
        "--out",
        "rows.jsonl",
    ];
    let (code, _, err) = folder.rado(&args);
    assert_eq!(code, 2, "{err}");
    assert_eq!(folder.read("rows.jsonl"), row);

    let (code, rows, err) = folder.rado(&args[..4]);
    assert_eq!((code, rows), (0, vec![json!({ "name": "a" })]));
    assert!(err.starts_with("  rows   -> 1\n1 row in "), "{err}");
}

/// A row of a group leads back to the rows in it, and `set` to what it was made of.
#[test]
fn flw_18_a_row_leads_back_through_groups_and_lists() {
    let folder = Folder::new("back");
    let row = |name: &str, costs: &[u32]| {
        let offers = costs
            .iter()
            .map(|cost| json!({ "shop": "s", "cost": cost }));
        json!({ "name": name, "offers": offers.collect::<Vec<_>>() })
    };
    let rows = [
        row("a", &[1, 2]),
        row("b", &[3]),
        row("a", &[4, 5]),
        row("c", &[]),
    ];
    folder.write("rows.jsonl", &lines(&rows));
    let stages = json!([
        { "id": "each", "do": "split", "field": "offers" },
        { "id": "tax", "do": "set", "fields": { "cost": { "value": "${row.cost}", "type": "number" } } },
        { "id": "all", "do": "group", "by": ["name"], "fields": { "sum": { "sum": "cost" }, "n": "count" } },
        { "id": "last", "do": "sort", "by": ["sum"] },
    ]);
    let output = json!({ "name": string(), "sum": number(), "n": { "type": "integer" } });
    let (code, rows, err) = folder.flow(stages, output, &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(rows[1], json!({ "name": "a", "sum": 12, "n": 4 }));
    let show = |args: &[&str]| {
        let mut out = Command::new(env!("CARGO_BIN_EXE_rado"));
        let out = out.arg("trace").args(args).current_dir(&folder.0).output();
        String::from_utf8(out.unwrap().stdout).unwrap()
    };
    let said = show(&["--row", "2"]);
    let shown: Vec<_> = said.lines().skip(3).map(str::trim).collect();
    assert_eq!(
        shown,
        [
            "row 2",
            "way: all of 4 rows > last row 0",
            "name: \"a\"  from rows row 0",
            "sum: 12  from all of 4 rows: tax, from rows row 0 and tax, from rows row 2 and more",
            "n: 4  from all of 4 rows",
        ]
    );
    let said = show(&[]);
    for stage in [
        "rows (read)  -> 4, ",
        "each (split)  4 -> 5, ",
        "last (sort)  2 -> 2, ",
    ] {
        assert!(said.contains(stage), "{said}");
    }
    assert!(show(&["--step", "nothing"]).contains("no stage is like that"));
}

/// Rows that only pass through leave nothing in the trace, so that it stays small.
#[test]
fn flw_18_only_rows_at_the_end_and_errors_are_noted() {
    let folder = Folder::new("noted");
    let rows: Vec<_> = (0..500).map(|n| json!({ "price": n })).collect();
    folder.write(
        "rows.jsonl",
        &format!("{}{}", lines(&rows), json!({ "price": "x" })),
    );
    let mut flow = flow(
        json!([{ "id": "high", "do": "filter", "when": { "at_least": ["${row.price}", 498] } }]),
        json!({ "price": number() }),
    );
    flow["stages"][0]["onError"] = "skip".into();
    folder.write("flow.json", &flow.to_string());
    let (code, rows, err) = folder.rado(&["run", "flow.json", "--input", "f=rows.jsonl"]);
    assert_eq!((code, rows.len()), (0, 2), "{err}");
    assert!(err.contains("trace: .rado"), "{err}");
    let (_, events, _) = folder.rado(&["trace", "--json"]);
    assert_eq!(events.len(), 3, "{events:?}");
    assert_eq!(events[0]["way"][1], json!({ "stage": "high", "row": 498 }));
    assert_eq!(events[2]["error"]["position"], "row 500");
}

/// Runs stages with two files of shops: what they sell, and what it costs there.
fn with_costs(name: &str, stages: Value, output: Value) -> (Folder, Vec<Value>, String) {
    let folder = Folder::new(name);
    folder.write("items.csv", "sku,n\na,1\nb,2\n,3\nc,4\na,5\n");
    folder.write(
        "costs.csv",
        "code,cost,shop\na,10,x\nd,1,x\n,7,x\na,8,y\nb,3,y\n",
    );
    let flow = json!({
        "rado": 1, "name": "costs", "output": output, "stages": stages,
        "inputs": { "items": { "type": "file" }, "costs": { "type": "file" } },
    });
    folder.write("flow.json", &flow.to_string());
    let (code, rows, err) = folder.rado(&[
        "run",
        "flow.json",
        "--json",
        "--input",
        "items=items.csv",
        "--input",
        "costs=costs.csv",
    ]);
    assert_eq!(code, 0, "{err}");
    let list = |row: Value| row.as_object().unwrap().values().cloned().collect();
    (folder, rows.into_iter().map(list).collect(), err)
}

fn items() -> Value {
    json!({ "id": "items", "do": "read", "file": "${input.items}",
        "fields": { "sku": string(), "n": { "type": "integer" } } })
}

fn costs() -> Value {
    json!({ "id": "costs", "do": "read", "file": "${input.costs}",
        "fields": { "code": string(), "cost": number(), "shop": string() } })
}

#[test]
fn flw_12_join_adds_what_matches() {
    let join = |name: &str, more: Value, output: Value| {
        let mut stage =
            json!({ "id": "join", "do": "join", "by": { "sku": "code" }, "stages": [costs()] });
        stage
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        with_costs(name, json!([items(), stage]), output)
    };
    let integer = json!({ "type": "integer" });
    let cost = json!({ "n": integer, "cost": number(), "shop": string() });
    // The first match, or null; an empty cell is null, which matches nothing.
    let (folder, rows, _) = join("join", json!({}), cost.clone());
    let expected = json!([
        [1, 10, "x"],
        [2, 3, "y"],
        [3, null, null],
        [4, null, null],
        [5, 10, "x"]
    ]);
    assert_eq!(json!(rows), expected);
    let show = |args: &[&str]| {
        let mut out = Command::new(env!("CARGO_BIN_EXE_rado"));
        let out = out.arg("trace").args(args).current_dir(&folder.0).output();
        String::from_utf8(out.unwrap().stdout).unwrap()
    };
    let said = show(&["--row", "2"]);
    for line in [
        "way: items row 1 > join row 1",
        "n: 2  from items row 1",
        "cost: 3  from costs row 4",
    ] {
        assert!(said.contains(line), "{said}");
    }
    let said = show(&["--row", "4"]);
    assert!(
        said.contains("shop: null  from join row 3, which has no match"),
        "{said}"
    );
    let said = show(&[]);
    let at = |stage: &str| said.find(stage).unwrap_or_else(|| panic!("{said}"));
    assert!(at("items (read)  -> 5") < at("costs (read)  -> 5"));
    assert!(at("costs (read)  -> 5") < at("join (join)  5 -> 5"));

    let (_, rows, _) = join(
        "matched",
        json!({ "only": "matched", "fields": { "price": "cost" } }),
        json!({ "n": integer, "price": number() }),
    );
    assert_eq!(json!(rows), json!([[1, 10], [2, 3], [5, 10]]));
    let (_, rows, _) = join(
        "unmatched",
        json!({ "only": "unmatched" }),
        json!({ "sku": string(), "n": integer }),
    );
    assert_eq!(json!(rows), json!([[null, 3], ["c", 4]]));
    let all = json!({ "n": integer, "all": { "type": "list", "items": { "type": "object",
        "fields": { "cost": number(), "shop": string() } } } });
    let (_, rows, _) = join("into", json!({ "into": "all" }), all);
    assert_eq!(
        rows[0][1],
        json!([{ "cost": 10, "shop": "x" }, { "cost": 8, "shop": "y" }])
    );
    assert_eq!(rows[3][1], json!([]));
}

#[test]
fn flw_12_merge_gives_all_rows_of_a_source_and_then_of_the_next() {
    let sources = json!([
        [items()],
        [costs(), { "id": "name", "do": "set", "fields": { "sku": "${row.code}" } },
         { "id": "dear", "do": "filter", "when": { "at_least": ["${row.cost}", 7] } }],
    ]);
    let both = json!({ "id": "both", "do": "merge", "sources": sources });
    let kind = json!({ "id": "last", "do": "limit", "max": 7 });
    let output = json!({ "sku": string(), "n": { "type": "integer" }, "cost": number() });
    let (folder, rows, err) = with_costs("merge", json!([both, kind]), output);
    let expected = json!([
        ["a", 1, null],
        ["b", 2, null],
        [null, 3, null],
        ["c", 4, null],
        ["a", 5, null],
        ["a", null, 10],
        [null, null, 7]
    ]);
    assert_eq!(json!(rows), expected);
    let summary: Value = serde_json::from_str(err.lines().last().unwrap()).unwrap();
    let stages = summary["stages"].as_array().unwrap().iter();
    let stages: Vec<_> = stages
        .map(|s| (s["stage"].as_str().unwrap(), s["out"].as_u64().unwrap()))
        .collect();
    assert_eq!(stages[0], ("items", 5));
    assert_eq!(stages[4..], [("both", 7), ("last", 7)]);
    let out = Command::new(env!("CARGO_BIN_EXE_rado"))
        .args(["trace", "--row", "6"])
        .current_dir(&folder.0)
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(
        said.contains("way: costs row 0 > name row 0 > dear row 0 > both row 5 > last row 5"),
        "{said}"
    );
    assert!(
        said.contains("sku: \"a\"  from name, from costs row 0"),
        "{said}"
    );
}

#[test]
fn flw_12_a_source_without_its_file_is_known_before_the_start() {
    let folder = Folder::new("nofile");
    let flow = json!({ "rado": 1, "name": "x", "inputs": { "items": { "type": "file" }, "costs": { "type": "file" } },
        "stages": [{ "id": "both", "do": "merge", "sources": [[items()], [costs()]] }] });
    folder.write("flow.json", &flow.to_string());
    let (code, _, err) = folder.rado(&["run", "flow.json"]);
    assert_eq!(code, 2);
    for name in ["items", "costs"] {
        assert!(
            err.contains(&format!(
                "{name}: it needs a file; give one with --input {name}=FILE"
            )),
            "{err}"
        );
    }
}

/// Runs a flow whose stage `keep` has `store` with these options, over rows with a name and a price.
fn stored(folder: &Folder, rows: &[Value], how: Value, more: &[Value]) -> (i32, Value, String) {
    folder.write("rows.jsonl", &lines(rows));
    let mut keep = json!({ "id": "keep", "do": "store", "by": ["name"], "to": "is" });
    let how = how.as_object().unwrap().clone();
    keep.as_object_mut().unwrap().extend(how);
    let stages = [&[keep], more].concat();
    let output = json!({ "name": string(), "is": string() });
    let (code, rows, err) = folder.flow(json!(stages), output, &["--store", "seen.jsonl"]);
    let list = |row: Value| match row {
        Value::Object(row) => row.into_iter().map(|(_, value)| value).collect(),
        other => other,
    };
    (code, rows.into_iter().map(list).collect(), err)
}

fn at(name: &str, price: f64) -> Value {
    json!({ "name": name, "price": price })
}

#[test]
fn flw_13_a_second_run_says_what_is_new() {
    let folder = Folder::new("store");
    let all = json!({});
    let first = [at("a", 1.0), at("b", 0.1), at("a", 2.0), at("a", 2.0)];
    let (code, rows, err) = stored(&folder, &first, all.clone(), &[]);
    let expected = json!([["a", "new"], ["b", "new"], ["a", "changed"], ["a", "same"]]);
    assert_eq!((code, rows), (0, expected), "{err}");
    let warning = "keep: rows of this run have the same name, but are not the same otherwise";
    // When it happens, and in the summary.
    assert_eq!(err.matches(warning).count(), 2, "{err}");
    let text = folder.read("seen.jsonl");
    let kept: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(kept[0], json!({ "rado": "store", "version": 1 }));
    assert_eq!((kept.len(), &kept[1]["stage"]), (3, &json!("keep")));
    assert_eq!(
        (&kept[1]["row"]["name"], &kept[1]["row"]["price"]),
        (&json!("a"), &json!(2.0))
    );

    // Those that do not come stay: `b` is not new after a run without it.
    let only = json!({ "only": ["new", "changed"] });
    let next = [at("a", 2.0), at("c", 0.1 + 0.2)];
    let (_, rows, err) = stored(&folder, &next, only.clone(), &[]);
    assert!(!err.contains("but are not the same"), "{err}");
    assert_eq!(rows, json!([["c", "new"]]));
    let (_, rows, _) = stored(&folder, &[at("b", 0.1), at("c", 0.1 + 0.2)], only, &[]);
    assert_eq!(rows, json!([]));
    let ignore = json!({ "ignore": ["price"] });
    let (_, rows, _) = stored(&folder, &[at("b", 9.0), at("b", 9.0)], ignore, &[]);
    assert_eq!(rows, json!([["b", "same"], ["b", "same"]]));
    // It was kept all the same.
    let (_, rows, _) = stored(&folder, &[at("b", 9.0)], json!({}), &[]);
    assert_eq!(rows, json!([["b", "same"]]));

    // Another stage has rows of its own, and leaves those of the first.
    let (_, rows, _) = stored(&folder, &[at("b", 9.0)], json!({ "id": "other" }), &[]);
    assert_eq!(rows, json!([["b", "new"]]));
    let (_, rows, _) = stored(&folder, &[at("a", 2.0)], json!({}), &[]);
    assert_eq!(rows, json!([["a", "same"]]));

    // Without the file, all are new, and it says so.
    let stages = json!([{ "id": "keep", "do": "store", "by": ["name"], "to": "is" }]);
    let (code, rows, err) = folder.flow(stages, json!({ "is": string() }), &[]);
    assert_eq!((code, rows), (0, vec![json!({ "is": "new" })]));
    assert!(
        err.contains("no file is named for the stage `store`"),
        "{err}"
    );
}

#[test]
fn flw_13_a_row_is_kept_once_it_is_through_the_flow() {
    let folder = Folder::new("through");
    let only = json!({ "only": ["new"] });
    let rows = [at("a", 1.0), at("b", 2.0), at("c", 3.0)];
    // `b` fails after the store, so it and those after it come again.
    let fails = json!({ "id": "number", "do": "set", "fields": {
        "name": { "value": "${row.name}", "clean": [{ "match": "[^b]" }] } } });
    let (code, given, err) = stored(&folder, &rows, only.clone(), std::slice::from_ref(&fails));
    assert_eq!((code, given), (1, json!([["a", "new"]])), "{err}");
    let kept = folder.read("seen.jsonl");
    assert_eq!(kept.lines().count(), 2, "{kept}");
    // One that is dropped is through, as is one of a group. A row that `limit` leaves out is not.
    let mut skips = fails.clone();
    skips["onError"] = json!("skip");
    let few = json!({ "id": "few", "do": "limit", "max": 1 });
    let (code, given, _) = stored(&folder, &rows, only.clone(), &[skips, few]);
    assert_eq!((code, given), (0, json!([["c", "new"]])));
    let group = json!({ "id": "all", "do": "group", "by": ["is"], "fields": { "name": { "first": "name" } } });
    let more = [at("b", 2.0), at("d", 1.0), at("e", 1.0)];
    let few = json!({ "id": "few", "do": "limit", "max": 1 });
    let sort = json!({ "id": "order", "do": "sort", "by": ["name"] });
    let (_, given, _) = stored(&folder, &more, only.clone(), &[sort, few]);
    assert_eq!(given, json!([["d", "new"]]));
    let (_, given, _) = stored(&folder, &more, only.clone(), std::slice::from_ref(&group));
    assert_eq!(given, json!([["e", "new"]]));
    let (_, given, _) = stored(&folder, &more, only, &[group]);
    assert_eq!(given, json!([]));
}

#[test]
fn saf_8_a_file_that_store_did_not_write_stays_as_it_is() {
    let folder = Folder::new("foreign");
    let rows = [at("a", 1.0)];
    let head = "{\"rado\":\"store\",\"version\":1}\n";
    for (text, why) in [
        ("", "is no store of rado"),
        ("my notes\n", "is no store of rado"),
        ("{\"name\":\"a\"}\n", "is no store of rado"),
        ("{\"rado\":\"store\",\"version\":2}\n", "a newer rado"),
        (
            &format!("{head}{{\"stage\":\"keep\",\"se"),
            "line 2 of the store",
        ),
    ] {
        folder.write("seen.jsonl", text);
        let (code, _, err) = stored(&folder, &rows, json!({}), &[]);
        assert_eq!(code, 2, "{err}");
        assert!(err.contains(why), "{err}");
        assert_eq!(folder.read("seen.jsonl"), text);
    }
    let run = |args: &[&str]| {
        let (code, _, err) = folder.flow(
            json!([{ "id": "keep", "do": "store", "by": ["name"] }]),
            json!({ "name": string() }),
            args,
        );
        (code, err)
    };
    let (code, err) = run(&["--store", "none/seen.jsonl"]);
    assert_eq!(code, 2);
    assert!(err.contains("cannot use the store"), "{err}");
    folder.write("seen.jsonl", head);
    let (code, err) = run(&["--store", "seen.jsonl", "--out", "seen.jsonl"]);
    assert_eq!(code, 2);
    assert!(err.contains("--out would replace"), "{err}");
    let (code, _, err) = folder.flow(json!([]), json!({}), &["--store", "seen.jsonl"]);
    assert_eq!(code, 2);
    assert!(err.contains("no stage `store`"), "{err}");
}
