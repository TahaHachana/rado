//! The reference of the documentation, made from what `rado steps` and `--help` print (DOC-3).
//!
//! `crates/rado/tests/reference.rs` uses this file too, to find pages that are not up to date.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

use rado_bot::{Bot, Flow, stage_docs, stage_list, step_docs, step_list};
use serde_json::{Value, json};

/// Where the pages are.
const FOLDER: &str = "docs/guide/src";
/// Everything in these folders is made here.
const MADE: [&str; 3] = ["steps", "stages", "commands"];
const NOTE: &str = "<!-- Made by `cargo xtask docs`. Changes here are lost. -->\n\n";
const REFERENCE: &str = "# Reference\n";

/// The pages as they should be, by their path in the guide. `rado` gives what the command prints.
pub fn pages(
    root: &Path,
    rado: impl Fn(&[&str]) -> Result<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let read = |file: &str| {
        let text = std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))?;
        Ok::<_, String>(text.replace("\r\n", "\n"))
    };
    let examples = "docs/guide/examples.json";
    let examples: Value =
        serde_json::from_str(&read(examples)?).map_err(|e| format!("{examples}: {e}"))?;

    let mut pages = BTreeMap::new();
    let mut reference = format!("{REFERENCE}\n- [Steps](steps.md)\n");
    let mut list = String::new();
    let steps = step_list();
    let names = || items(&steps).map(|step| text(step, "name"));
    no_others(&examples["steps"], names().collect())?;
    for step in items(&steps) {
        let name = text(step, "name");
        let docs = step_docs(name).ok_or_else(|| format!("no step {name}"))?;
        let page = type_page(&STEP, &docs, &examples["steps"][name], steps_text)?;
        pages.insert(format!("steps/{name}.md"), page);
        let _ = writeln!(reference, "  - [{name}](steps/{name}.md)");
        let help = prose(text(step, "help"));
        let _ = writeln!(list, "| [`{name}`](steps/{name}.md) | {help} |");
    }
    let goto = step_docs("goto").ok_or("no step goto")?;
    pages.insert("steps.md".into(), steps_page(&list, &goto["commonKeys"]));

    reference.push_str("- [Stages of flows](stages.md)\n");
    let mut list = String::new();
    let stages = stage_list();
    let stage_names = || items(&stages).map(|stage| text(stage, "name"));
    no_others(&examples["stages"], stage_names().collect())?;
    for stage in items(&stages) {
        let name = text(stage, "name");
        let docs = stage_docs(name).ok_or_else(|| format!("no stage {name}"))?;
        let page = type_page(&STAGE, &docs, &examples["stages"][name], stages_text)?;
        pages.insert(format!("stages/{name}.md"), page);
        let _ = writeln!(reference, "  - [{name}](stages/{name}.md)");
        let help = prose(text(stage, "help"));
        let _ = writeln!(list, "| [`{name}`](stages/{name}.md) | {help} |");
    }
    let bot = stage_docs("bot").ok_or("no stage bot")?;
    pages.insert("stages.md".into(), stages_page(&list, &bot["commonKeys"]));

    let docs = names().map(step_docs);
    let docs = docs.chain(stage_names().map(stage_docs));
    pages.insert("values.md".into(), values_page(docs.flatten())?);
    reference.push_str("- [Selectors, values and conditions](values.md)\n");

    reference.push_str("- [Commands](commands.md)\n");
    let help = rado(&["--help"])?;
    let commands: Vec<_> = section(&help, "Commands:")
        .into_iter()
        .filter(|(name, _)| *name != "help")
        .collect();
    if commands.is_empty() {
        return Err("`rado --help` names no commands".into());
    }
    let mut list = String::new();
    no_others(
        &examples["commands"],
        commands.iter().map(|c| c.0).collect(),
    )?;
    for (name, about) in commands {
        let page = command_page(name, &rado(&[name, "--help"])?, &examples["commands"][name])?;
        pages.insert(format!("commands/{name}.md"), page);
        let _ = writeln!(reference, "  - [{name}](commands/{name}.md)");
        let _ = writeln!(
            list,
            "| [`rado {name}`](commands/{name}.md) | {}. |",
            prose(about)
        );
    }
    pages.insert("commands.md".into(), commands_page(&list));

    let summary = read(&format!("{FOLDER}/SUMMARY.md"))?;
    let (guides, _) = summary
        .split_once(REFERENCE)
        .ok_or("SUMMARY.md has no reference")?;
    pages.insert("SUMMARY.md".into(), format!("{guides}{reference}"));
    Ok(pages)
}

/// The pages that are missing, differ, or are of something that is gone.
pub fn stale(root: &Path, pages: &BTreeMap<String, String>) -> Vec<String> {
    let folder = root.join(FOLDER);
    let differs = |(name, page): &(&String, &String)| {
        let now = std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        now.replace("\r\n", "\n") != **page
    };
    let mut stale: Vec<_> = pages.iter().filter(differs).map(|p| p.0.clone()).collect();
    for made in MADE {
        for file in std::fs::read_dir(folder.join(made))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = format!("{made}/{}", file.file_name().to_string_lossy());
            if !pages.contains_key(&name) {
                stale.push(name);
            }
        }
    }
    stale
}

/// Writes the pages that are not up to date, and removes those of what is gone.
#[allow(dead_code, reason = "the test only looks")]
pub fn write(root: &Path, pages: &BTreeMap<String, String>) -> std::io::Result<Vec<String>> {
    let folder = root.join(FOLDER);
    for made in MADE {
        std::fs::create_dir_all(folder.join(made))?;
    }
    let stale = stale(root, pages);
    for name in &stale {
        match pages.get(name) {
            Some(page) => std::fs::write(folder.join(name), page)?,
            None => std::fs::remove_file(folder.join(name))?,
        }
    }
    Ok(stale)
}

/// An example of something that is gone would never be seen.
fn no_others(examples: &Value, names: Vec<&str>) -> Result<(), String> {
    let mut examples = examples.as_object().into_iter().flatten();
    match examples.find(|(name, _)| !names.contains(&name.as_str())) {
        Some((name, _)) => Err(format!("examples.json: there is no {name:?}")),
        None => Ok(()),
    }
}

/// What the page of a step differs in from that of a stage.
struct Kind {
    name: &'static str,
    page: &'static str,
}

const STEP: Kind = Kind {
    name: "step",
    page: "steps.md",
};
const STAGE: Kind = Kind {
    name: "stage",
    page: "stages.md",
};

/// The page of a type of step or stage. `written` gives the example as it stands in a file.
fn type_page(
    kind: &Kind,
    docs: &Value,
    example: &Value,
    written: fn(&Value) -> Result<String, String>,
) -> Result<String, String> {
    let Kind {
        name: kind,
        page: all,
    } = kind;
    let name = text(docs, "name");
    let mut page = format!("# {name}\n\n{NOTE}{}\n\n", prose(text(docs, "help")));
    let about = example[0]
        .as_str()
        .ok_or_else(|| format!("examples.json: no example for the {kind} {name:?}"))?;
    let steps = written(&example[1]).map_err(|e| format!("example of {name}: {e}"))?;
    if !steps.contains(&format!("\"do\": \"{name}\"")) {
        return Err(format!("example of {name}: it has no such {kind}"));
    }
    let _ = write!(
        page,
        "## Example\n\n{about}\n\n```json\n{steps}\n```\n\n## Keys\n\n"
    );
    if items(&docs["keys"]).next().is_none() {
        page.push_str("It has none of its own.\n");
    } else {
        keys_table(&docs["keys"], "../", &mut page);
    }
    if let Some(keys) = docs.get("exactlyOneOf") {
        let keys: Vec<_> = items(keys).filter_map(Value::as_str).collect();
        let _ = write!(
            page,
            "\nIt needs exactly one of `{}`.\n",
            keys.join("` and `")
        );
    }
    let _ = write!(
        page,
        "\nIt also has the [keys of every {kind}](../{all}#keys-of-every-{kind}).\n"
    );
    Ok(page)
}

/// Steps as they stand in the file of a bot. They must be valid.
fn steps_text(steps: &Value) -> Result<String, String> {
    let bot = json!({
        "rado": rado_bot::FORMAT_VERSION,
        "name": "example",
        "inputs": { "query": { "type": "string" }, "password": { "type": "string", "secret": true }, "photo": { "type": "file" } },
        "output": {
            "title": { "type": "string" },
            "price": { "type": "number" },
            "url": { "type": "url" },
            "description": { "type": "string" },
        },
        "steps": steps,
    });
    let bot = Bot::parse(&bot.to_string()).map_err(|problems| {
        let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
        problems.join("; ")
    })?;
    list_text(&bot.to_text(), "steps")
}

/// Stages as they stand in the file of a flow. They must be valid, with these bots beside it.
fn stages_text(stages: &Value) -> Result<String, String> {
    let bot = |inputs: Value, output: Value| json!({ "rado": rado_bot::FORMAT_VERSION, "name": "example", "inputs": inputs, "output": output, "steps": [] });
    let list = json!({
        "title": { "type": "string" },
        "url": { "type": "url" },
        "tags": { "type": "list", "items": { "type": "string" } },
        "shop": { "type": "string" },
        "price": { "type": "number" },
    });
    let mut load = |path: &str| match path {
        "product.json" => {
            let inputs = json!({ "url": { "type": "url" } });
            Ok(bot(inputs, json!({ "description": { "type": "string" } })).to_string())
        }
        _ => Ok(bot(json!({}), list.clone()).to_string()),
    };
    // A first stage is needed, and those of most examples come after one.
    let is_first = ["read", "merge"]
        .map(Value::from)
        .contains(&stages[0]["do"]);
    let mut all = Vec::new();
    if !is_first {
        all.push(json!({ "id": "before", "do": "bot", "bot": "before.json" }));
    }
    all.extend(items(stages).cloned());
    let flow = json!({
        "rado": rado_bot::FORMAT_VERSION,
        "name": "example",
        "inputs": { "list": { "type": "file" } },
        "stages": all,
    });
    let checked = Flow::parse(&flow.to_string(), &mut load).map_err(|problems| {
        let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
        problems.join("; ")
    })?;
    let text = list_text(&checked.flow.to_text(), "stages")?;
    if is_first {
        return Ok(text);
    }
    let (_, rest) = text.split_once('\n').ok_or("no stage after the first")?;
    Ok(rest.to_owned())
}

/// The items of a list of steps or stages in a file, without what is around them.
fn list_text(text: &str, name: &str) -> Result<String, String> {
    let start = format!("\n  \"{name}\": [");
    let (_, steps) = text.split_once(&*start).ok_or("no steps")?;
    let steps = steps.trim_end().trim_end_matches('}').trim_end();
    let steps = steps.strip_suffix(']').ok_or("no end of the steps")?;
    let lines = steps.trim_matches('\n').trim_end().lines();
    let lines: Vec<_> = lines
        .map(|line| line.strip_prefix("    ").unwrap_or(line.trim_start()))
        .collect();
    Ok(lines.join("\n"))
}

fn steps_page(list: &str, common: &Value) -> String {
    let mut page = format!(
        "# Steps\n\n{NOTE}A bot is a list of steps, and `do` says of which type each one is. `rado steps` prints this list too, \
         and `rado steps each` describes one of them.\n\n| Step | What it does |\n|---|---|\n{list}\n## Keys of every step\n\n"
    );
    keys_table(common, "", &mut page);
    page
}

fn stages_page(list: &str, common: &Value) -> String {
    let mut page = format!(
        "# Stages of flows\n\n{NOTE}A flow is a list of stages, through which rows go from the first to the last. `do` says of which type each \
         one is. `rado steps --flow` prints this list too, and `rado steps --flow join` describes one of them.\n\n\
         | Stage | What it does |\n|---|---|\n{list}\n## Keys of every stage\n\n"
    );
    keys_table(common, "", &mut page);
    page
}

/// The objects and choices that the keys of steps and stages mention.
fn values_page(all: impl Iterator<Item = Value>) -> Result<String, String> {
    let mut page = format!(
        "# Selectors, values and conditions\n\n{NOTE}Some keys of [steps](steps.md) and of the [stages of flows](stages.md) take one of these.\n{SELECTORS}"
    );
    let mut seen = Vec::new();
    for docs in all {
        for kind in items(&docs["types"]) {
            let name = text(kind, "name");
            if seen.iter().any(|known| known == name) {
                continue;
            }
            seen.push(name.to_owned());
            if link(name).is_none() {
                return Err(format!("{name} has no link: add it to `KINDS`"));
            }
            let _ = write!(page, "\n## {name}\n\n");
            if kind.get("forms").is_none() {
                let _ = write!(page, "{}\n\n", prose(text(kind, "help")));
                keys_table(&kind["keys"], "", &mut page);
                continue;
            }
            page.push_str("One of these:\n\n| Form | Takes | What it means |\n|---|---|---|\n");
            for form in items(&kind["forms"]) {
                let name = text(form, "name");
                let written = match form.get("type").and_then(Value::as_str) {
                    Some(kind) => format!("`{{ \"{name}\": … }}` | {}", type_text(kind, "")),
                    None => format!("`\"{name}\"` |"),
                };
                let _ = writeln!(page, "| {written} | {} |", prose(text(form, "help")));
            }
        }
    }
    Ok(page)
}

fn keys_table(keys: &Value, up: &str, page: &mut String) {
    page.push_str("| Key | Takes | What it means |\n|---|---|---|\n");
    for key in items(keys) {
        let needed = match (key["required"] == true, key.get("default")) {
            (true, _) => "**Required.**".to_owned(),
            (false, Some(default)) => format!("Default: `{default}`."),
            (false, None) => "Optional.".to_owned(),
        };
        let mut help = prose(text(key, "help"));
        for value in items(&key["values"]) {
            let (name, about) = (text(value, "name"), prose(text(value, "help")));
            let _ = write!(help, "<br>`\"{name}\"`: {about}");
        }
        let (name, kind) = (text(key, "name"), type_text(text(key, "type"), up));
        let _ = writeln!(page, "| `{name}` | {kind} | {needed} {help} |");
    }
}

/// What selectors can do. A test compares it with the parser.
const SELECTORS: &str = r#"
## Selector

Which element a step is about. **Pick** in the editor writes these. They are CSS selectors, as in style sheets, and there is more that CSS does not have.

| Selector | Matches |
|---|---|
| `h2` | Every `<h2>` |
| `.price` | What has the class `price` |
| `#top` | What has the id `top` |
| `ul li` | Every `<li>` in a `<ul>` |
| `ul > li` | Those directly in it |
| `a[rel=next]` | Links with that attribute |
| `h1, h2` | What either of the two matches |
| `li:first`, `li:eq(2)`, `li:last` | The first, the third and the last `<li>` |
| `li:visible` | Those that can be seen |
| `td:text(Price)` | What has this in its text. `:text_contains(Price)` is the same |
| `td:text_is(Price)` | What has just this text |
| `td:text_start(Price)`, `td:text_end(EUR)` | What has this at the start or the end of its text |
| `td:text_matches(^\d+$)` | What has a text that matches a regular expression |
| `td:text_is(Price):next`, `h2:prev` | The element after it, and the one before it |
| `h2:parent`, `h2:closest(.product)` | What it is in: directly, or the nearest that matches |
| `iframe#pay >> input` | An `<input>` in that frame. `>>` leads into shadow roots too |
| `xpath=//h2` | An XPath |

- Upper and lower case are the same in texts. A text can be in quotes, as in `td:text("Price (EUR)")`.
- In a loop such as [`each`](steps/each.md), selectors look only within the current element. `:self` is that element, and `:page h1` looks in the whole page.
- If a selector matches several elements, the step takes the first, unless it is about all of them, as `each` is.
- In a list of selectors, the next one is tried when the ones before match nothing.
"#;

/// The types with a part of their own in `values.md`, and the steps.
const KINDS: [(&str, &str); 10] = [
    ("selector", "values.md#selector"),
    ("Read", "values.md#read"),
    ("Clean", "values.md#clean"),
    ("Condition", "values.md#condition"),
    ("Field", "values.md#field"),
    ("SetField", "values.md#setfield"),
    ("Test", "values.md#test"),
    ("Summary", "values.md#summary"),
    ("step", "steps.md"),
    ("stage", "stages.md"),
];

fn link(name: &str) -> Option<&'static str> {
    Some(KINDS.iter().find(|kind| kind.0 == name)?.1)
}

/// What a key takes, with links to the types in it.
fn type_text(kind: &str, up: &str) -> String {
    let kind = kind.replace("${...}", "`${...}`");
    let words = kind.split(' ').map(|word| {
        let name = word.trim_end_matches(',');
        match link(name) {
            Some(to) => word.replacen(name, &format!("[{name}]({up}{to})"), 1),
            None => word.to_owned(),
        }
    });
    words.collect::<Vec<_>>().join(" ").replace('|', "\\|")
}

fn commands_page(list: &str) -> String {
    format!(
        "# Commands\n\n{NOTE}`rado help` prints this list too, and `rado run --help` describes one of them.\n\n\
         | Command | What it does |\n|---|---|\n{list}\n## Exit codes\n\n\
         A script can tell from these how `rado run` ended.\n\n\
         | Code | Meaning |\n|---|---|\n| 0 | The bot finished |\n| 1 | It failed |\n\
         | 2 | The bot or the arguments are not valid |\n| 130 | It was interrupted, as with Ctrl-C |\n"
    )
}

fn command_page(name: &str, help: &str, example: &Value) -> Result<String, String> {
    let (Some(about), Some(line)) = (example[0].as_str(), example[1].as_str()) else {
        return Err(format!(
            "examples.json: no example for the command {name:?}"
        ));
    };
    let usage = help
        .lines()
        .find_map(|line| line.strip_prefix("Usage: "))
        .ok_or_else(|| format!("`rado {name} --help` has no usage"))?;
    let what = prose(help.lines().next().unwrap_or_default());
    let mut page = format!(
        "# rado {name}\n\n{NOTE}{what}.\n\n```sh\n{usage}\n```\n\n## Example\n\n{about}\n\n```sh\n{line}\n```\n"
    );
    for (title, head) in [("Arguments", "Argument"), ("Options", "Option")] {
        let rows = section(help, &format!("{title}:"));
        let rows: Vec<_> = rows
            .into_iter()
            .filter(|row| row.0 != "-h, --help")
            .collect();
        if rows.is_empty() {
            continue;
        }
        let _ = write!(
            page,
            "\n## {title}\n\n| {head} | What it means |\n|---|---|\n"
        );
        for (name, about) in rows {
            let _ = writeln!(page, "| `{name}` | {} |", option_text(about));
        }
    }
    Ok(page)
}

/// The help of an option, with its default as a sentence.
fn option_text(about: &str) -> String {
    let (about, notes) = about.split_once(" [").unwrap_or((about, ""));
    let mut out = format!("{}.", prose(about));
    for note in notes.trim_end_matches(']').split("] [") {
        if let Some((name, value)) = note.split_once(": ") {
            let name = match name {
                "default" => "Default",
                "possible values" => "One of",
                other => other,
            };
            let value = value.replace(", ", "`, `");
            let _ = write!(out, " {name}: `{value}`.");
        }
    }
    out
}

/// The names and explanations in a part of what `--help` prints.
fn section<'h>(help: &'h str, title: &str) -> Vec<(&'h str, &'h str)> {
    let lines = help.lines().skip_while(|line| *line != title).skip(1);
    lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.trim().split_once("  "))
        .map(|(name, about)| (name, about.trim()))
        .collect()
}

/// Help as Markdown for a table: what is not marked as code there must not be taken for something
/// else, such as `<select>` for HTML and `--out` for a dash.
fn prose(help: &str) -> String {
    let mut out = String::new();
    for (i, part) in help.split('`').enumerate() {
        if i % 2 == 1 {
            let _ = write!(out, "`{part}`");
            continue;
        }
        let words = part.split(' ').map(|word| {
            let end = word.trim_end_matches([',', '.', ';', ':']).len();
            let (name, rest) = word.split_at(end);
            match name.starts_with("--") {
                true => format!("`{name}`{rest}"),
                false => word.replace('<', "&lt;"),
            }
        });
        out.push_str(&words.collect::<Vec<_>>().join(" "));
    }
    out.replace('|', "\\|")
}

fn items(json: &Value) -> impl Iterator<Item = &Value> {
    json.as_array().into_iter().flatten()
}

fn text<'j>(json: &'j Value, key: &str) -> &'j str {
    json[key].as_str().unwrap_or_default()
}
