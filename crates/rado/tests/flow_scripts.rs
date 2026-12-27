//! Scripts in flows, with a real Chrome (FLW-8, FLW-9, FLW-10).
#![cfg(feature = "integration")]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Folder(PathBuf);

impl Folder {
    /// With a file of so many rows, which have their number.
    fn new(name: &str, rows: u32) -> Self {
        let path = std::env::temp_dir().join(format!("rado-script-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        let rows: String = (0..rows).map(|n| format!("{{\"n\":{n}}}\n")).collect();
        std::fs::write(path.join("rows.jsonl"), rows).unwrap();
        Self(path)
    }

    /// Runs these stages for the rows. Gives the exit code, the rows and what was told.
    fn run(&self, stages: Value, output: Value, args: &[&str]) -> (i32, Vec<Value>, Vec<Value>) {
        let mut all = vec![json!({ "id": "rows", "do": "read", "file": "${input.f}",
            "fields": { "n": { "type": "integer" } } })];
        all.extend(stages.as_array().unwrap().iter().cloned());
        let flow = json!({
            "rado": 1,
            "name": "test",
            "inputs": {
                "f": { "type": "file" },
                "by": { "type": "integer", "default": 3 },
                "key": { "type": "string", "secret": true },
            },
            "output": output,
            "stages": all,
        });
        std::fs::write(self.0.join("flow.json"), flow.to_string()).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(["run", "flow.json", "--json", "--input", "f=rows.jsonl"])
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap();
        let lines = |text: Vec<u8>| -> Vec<Value> {
            let text = String::from_utf8(text).unwrap();
            let line = |line| serde_json::from_str(line).unwrap_or_else(|_| panic!("{text}"));
            text.lines().map(line).collect()
        };
        (
            out.status.code().unwrap(),
            lines(out.stdout),
            lines(out.stderr),
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn set(fields: Value) -> Value {
    json!({ "id": "work", "do": "set", "fields": fields })
}

fn js(code: &str, kind: &str) -> Value {
    json!({ "js": code, "type": kind })
}

fn all(rows: &[Value], field: &str) -> String {
    let texts = rows.iter().map(|row| row[field].to_string());
    texts.collect::<Vec<_>>().join(" ")
}

#[test]
fn flw_10_scripts_work_out_fields_and_conditions() {
    let folder = Folder::new("work", 250);
    let (integer, string) = (json!({ "type": "integer" }), json!({ "type": "string" }));
    let (code, rows, told) = folder.run(
        json!([
            { "id": "some", "do": "filter", "when": { "any": [
                { "js": "row.n % input.by === 0" },
                { "all": [{ "equals": ["${row.n}", 1] }, { "not": { "js": "false" } }] },
            ] } },
            set(json!({
                "n": js("row.n = row.n + 1; return row.n", "integer"),
                // It has the row as it came in, whatever the others do to theirs.
                "text": js("(await Promise.resolve(`no ${row.n}`)) + ' '.repeat(2);", "string"),
                "key": js("typeof input.key", "string"),
                "nothing": js("undefined", "integer"),
                "plain": { "value": " ${row.n} ", "clean": ["trim"] },
            })),
            { "id": "list", "do": "set", "fields": {
                "sum": js("let sum = 0;\nfor (const n of [1, 2, row.n]) sum += n;\nreturn sum;", "integer") } },
        ]),
        json!({ "n": integer, "text": string, "key": string, "nothing": integer,
                "plain": string, "sum": integer }),
        &["--input", "key=hunter22"],
    );
    assert_eq!(code, 0, "{told:?}");
    assert_eq!(rows.len(), 85);
    let expected = json!({ "n": 2, "text": "no 1  ", "key": "undefined", "nothing": null,
        "plain": "1", "sum": 5 });
    assert_eq!(rows[1], expected);
    let numbers: Vec<_> = rows.iter().map(|row| row["n"].as_i64().unwrap()).collect();
    assert!(numbers.is_sorted() && numbers[84] == 250, "{numbers:?}");
}

#[test]
fn flw_10_errors_name_the_stage_the_row_and_the_line() {
    let folder = Folder::new("errors", 6);
    let output = json!({ "n": { "type": "integer" }, "x": { "type": "integer" } });
    let code = "const n = row.n;\nif (n === 2 || n === 4)\n  throw new Error('no ' + n);\nreturn n";
    let run = |on_error: &str| {
        let mut stage = set(json!({ "x": js(code, "integer") }));
        stage["onError"] = on_error.into();
        folder.run(json!([stage]), output.clone(), &[])
    };
    let (code, rows, told) = run("fail");
    assert_eq!((code, all(&rows, "x").as_str()), (1, "0 1"));
    let error = &told.last().unwrap()["error"];
    assert_eq!(
        *error,
        json!({ "code": "script_error", "message": "Error: no 2 (line 3)", "step": "work",
                "position": "row 2", "facts": { "line": 3, "field": "x" } })
    );
    let (code, rows, told) = run("skip");
    assert_eq!((code, all(&rows, "x").as_str()), (0, "0 1 3 5"));
    assert_eq!(told[1]["error"]["position"], "row 4");
    let (code, rows, _) = run("continue");
    assert_eq!((code, all(&rows, "x").as_str()), (0, "0 1 null 3 null 5"));

    // A value of the wrong type, and code that is none.
    let stage = set(json!({ "x": js("'many'", "integer") }));
    let (code, _, told) = folder.run(json!([stage]), output.clone(), &[]);
    assert_eq!(
        (code, &told[0]["error"]["code"]),
        (1, &json!("invalid_value"))
    );
    let mut stage = set(json!({ "x": js("let a = 1;\nreturn a +;", "integer") }));
    stage["onError"] = "skip".into();
    let (code, rows, told) = folder.run(json!([stage]), output.clone(), &[]);
    assert_eq!((code, rows.len(), told.len()), (1, 0, 1), "{told:?}");
    let error = &told[0]["error"];
    assert_eq!(
        (&error["step"], &error["facts"]["line"]),
        (&json!("work"), &json!(2))
    );
    assert_eq!(error.get("position"), None);

    // What is not reached does not fail.
    let output = json!({ "n": { "type": "integer" } });
    let guarded = json!([{ "id": "ok", "do": "filter", "when": { "all": [
        { "at_most": ["${row.n}", 1] }, { "js": "row.n > 1 ? no.such : true" }] } }]);
    let (code, rows, told) = folder.run(guarded, output, &[]);
    assert_eq!((code, rows.len()), (0, 2), "{told:?}");
}

/// One row whose script never ends, or leaves the page, costs that row only.
#[test]
fn flw_10_a_script_that_hangs_or_leaves_costs_its_row() {
    let folder = Folder::new("hang", 40);
    let output = json!({ "n": { "type": "integer" } });
    let code = "if (row.n === 7) while (true) {}\nif (row.n === 20) return new Promise(() => location = 'about:blank#x' + location.reload());\nreturn row.n";
    let mut stage = set(json!({ "n": js(code, "integer") }));
    stage["onError"] = "skip".into();
    let started = Instant::now();
    let (code, rows, told) = folder.run(json!([stage]), output, &[]);
    assert_eq!((code, rows.len()), (0, 38), "{told:?}");
    assert_eq!(told[0]["error"]["code"], "timeout");
    assert_eq!(told[0]["error"]["position"], "row 7");
    assert_eq!(told[1]["error"]["position"], "row 20");
    assert!(
        started.elapsed() < Duration::from_secs(50),
        "{:?}",
        started.elapsed()
    );
}

/// However a script asks for it, nothing gets out, not even to this computer.
#[test]
fn flw_10_scripts_reach_no_network() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    // One for each row, to see which got out.
    let udp = [(); 13].map(|()| std::net::UdpSocket::bind("127.0.0.1:0").unwrap());
    let stun = udp.each_ref().map(|udp| udp.local_addr().unwrap().port());
    udp.iter()
        .for_each(|udp| udp.set_nonblocking(true).unwrap());
    let folder = Folder::new("network", 13);
    let code = format!(
        "const at = 'http://127.0.0.1:{port}/' + row.n;
        const wait = () => new Promise(done => setTimeout(done, 300));
        const add = (tag, set) => {{
            const element = Object.assign(document.createElement(tag), set);
            document.documentElement.append(element);
            return element;
        }};
        const call = async (from) => {{
            const peer = new from.RTCPeerConnection({{ iceServers: [{{ urls: 'stun:127.0.0.1:' + {stun:?}[row.n] }}] }});
            peer.createDataChannel('x');
            await peer.setLocalDescription(await peer.createOffer());
        }};
        try {{
            switch (row.n) {{
                case 0: await fetch(at, {{ mode: 'no-cors' }}); break;
                case 1: add('img', {{ src: at }}); break;
                case 2: navigator.sendBeacon(at, 'x'); break;
                case 3: new WebSocket(at.replace('http', 'ws')); break;
                case 4: window.open(at); break;
                case 5: add('iframe', {{ src: at }}); break;
                case 6: add('script', {{ src: at }}); add('link', {{ rel: 'preconnect', href: at }}); break;
                case 7: await call(window); break;
                case 8: await call(add('iframe', {{}}).contentWindow); break;
                case 9: await call(add('iframe', {{ srcdoc: '<p>' }}).contentWindow); break;
                case 10: {{
                    const frame = add('iframe', {{ srcdoc: '<p>' }});
                    await wait();
                    await call(frame.contentWindow);
                    break;
                }}
                case 11: await call(window.open('about:blank')); break;
                case 12: location = at; break;
            }}
        }} catch {{}}
        await wait();
        return 1"
    );
    let mut stage = set(json!({ "n": js(&code, "integer") }));
    stage["onError"] = "continue".into();
    let output = json!({ "n": { "type": "integer" } });
    let (code, rows, told) = folder.run(json!([stage]), output, &[]);
    assert_eq!((code, rows.len()), (0, 13), "{told:?}");
    assert!(
        all(&rows[..12], "n") == ["1"; 12].join(" "),
        "{rows:?} {told:?}"
    );
    assert!(listener.accept().is_err(), "a script reached the server");
    // A late answer to somebody else can come to a port that is used again, such as one of the DNS. What
    // a call sends is a request of STUN, with its cookie.
    let is_call = |udp: &std::net::UdpSocket| {
        let mut data = [0; 64];
        while let Ok(length) = udp.recv(&mut data) {
            if length >= 20 && data[4..8] == [0x21, 0x12, 0xa4, 0x42] {
                return true;
            }
        }
        false
    };
    let out = udp.iter().enumerate();
    let out: Vec<_> = out
        .filter(|(_, udp)| is_call(udp))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(out, [0; 0], "these reached the server by UDP");
}

/// The path to Chrome leads nowhere, so a flow that needed it would fail.
#[test]
fn flw_10_only_a_flow_with_scripts_starts_chrome() {
    let folder = Folder::new("none", 3);
    let output = json!({ "n": { "type": "integer" } });
    let run = |value: Value| {
        let (code, rows, told) =
            folder.run(json!([set(json!({ "n": value }))]), output.clone(), &[]);
        (code, rows.len(), told)
    };
    let with = run(js("row.n", "integer"));
    assert_eq!((with.0, with.1), (0, 3), "{:?}", with.2);
    let started = with.2.last().unwrap()["stages"][1]["ms"].as_u64().unwrap();
    let (code, count, told) = run(json!("${row.n}"));
    assert_eq!((code, count), (0, 3));
    let without = told.last().unwrap()["stages"][1]["ms"].as_u64().unwrap();
    assert!(
        without < 20 && started > without,
        "{started} ms and {without} ms"
    );
}

/// A person's profile is not for scripts, which have a browser of their own.
#[test]
fn flw_10_scripts_do_not_use_the_profile() {
    let folder = Folder::new("profile", 300);
    let output = json!({ "n": { "type": "integer" } });
    let stages = json!([
        set(json!({ "n": js("row.n * 2", "integer") })),
        { "id": "few", "do": "limit", "max": 150 },
    ]);
    let (code, rows, told) = folder.run(stages, output, &["--profile", "me"]);
    assert_eq!((code, rows.len()), (0, 150), "{told:?}");
    assert_eq!(rows[149], json!({ "n": 298 }));
    assert!(!folder.0.join("me").exists());
}
