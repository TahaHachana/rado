//! Changing the steps of a bot during a run (DBG-4).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rado_bot::{Bot, Step};
use serde_json::{Map, Value, json};

use crate::debug::invalid;
use crate::error::Error;

/// Bots that live as long as the run, which holds references to their steps.
#[derive(Debug, Default)]
pub(crate) struct Versions(OnceLock<Box<Version>>);

#[derive(Debug)]
struct Version {
    bot: Bot,
    next: Versions,
}

impl Versions {
    /// Keeps `bot`, and returns its number.
    pub fn add(&self, bot: Bot) -> usize {
        let mut new = Box::new(Version {
            bot,
            next: Self::default(),
        });
        let mut at = (self, 0);
        while let Err(back) = at.0.0.set(new) {
            new = back;
            let taken = at.0.0.get().expect("it was not free");
            at = (&taken.next, at.1 + 1);
        }
        at.1
    }

    pub fn get(&self, number: usize) -> Option<&Bot> {
        let mut version = self.0.get()?;
        for _ in 0..number {
            version = version.next.0.get()?;
        }
        Some(&version.bot)
    }
}

/// The bot with the edits so far, and where it came from.
#[derive(Debug)]
pub(crate) struct Draft {
    json: Value,
    /// Its file, and what that had in it.
    file: Option<(PathBuf, String)>,
    /// The steps that were replaced since it was saved.
    changed: BTreeSet<String>,
}

impl Draft {
    pub fn new(bot: &Bot, file: Option<(&Path, &str)>) -> Self {
        Self {
            json: bot.to_json(),
            file: file.map(|(path, source)| (path.to_owned(), source.to_owned())),
            changed: BTreeSet::new(),
        }
    }

    /// Takes a new version of the whole bot, which its file has already.
    pub fn replace(&mut self, bot: &Bot) {
        self.json = bot.to_json();
        self.changed.clear();
        if let Some((_, source)) = &mut self.file {
            *source = bot.to_text();
        }
    }

    /// Whether `bot` has the same value for a key.
    pub fn has_same(&self, bot: &Bot, key: &str) -> bool {
        bot.to_json().get(key) == self.json.get(key)
    }

    /// Whether the output field `name` is not in `bot` any more.
    pub fn loses(&self, name: &str, bot: &Bot) -> bool {
        self.json["output"].get(name).is_some() && !bot.output.contains_key(name)
    }

    /// Replaces the step `id`, and returns the new bot if it is valid.
    pub fn edit(&mut self, id: &str, step: &Value) -> Result<Bot, Error> {
        let mut step = object(step)?;
        if step.get("id").is_some_and(|new| new != id) {
            return Err(invalid(&format!("the new step must have the id {id:?}")));
        }
        step.insert("id".into(), id.into());
        let mut json = self.json.clone();
        *self
            .place(id)
            .and_then(|at| json.pointer_mut(&at))
            .ok_or_else(|| gone(id))? = step.into();
        let bot = parse(&json)?;
        self.json = json;
        self.changed.insert(id.to_owned());
        Ok(bot)
    }

    /// The bot with one more step before the step `id`, and the id it was given.
    pub fn with(&self, id: &str, step: &Value) -> Result<(Bot, String), Error> {
        let mut step = object(step)?;
        let mut json = self.json.clone();
        let place = self.place(id).ok_or_else(|| gone(id))?;
        let (list, index) = place.rsplit_once('/').ok_or_else(|| gone(id))?;
        // It may be a copy of a step of the bot.
        let names = (1..).map(|n| match n {
            1 => "run".to_owned(),
            n => format!("run{n}"),
        });
        let given = step.get("id").and_then(Value::as_str).map(str::to_owned);
        let mut names = given.into_iter().chain(names);
        let name = names.find(|name| self.place(name).is_none());
        let name = name.unwrap_or_default();
        step.insert("id".into(), name.as_str().into());
        let mut taken = BTreeSet::from([name.clone()]);
        for (_, value) in step.iter_mut() {
            self.name_steps_in(value, &mut taken);
        }
        // A bot without output is for looking around, so any field will do.
        if json
            .get("output")
            .and_then(Value::as_object)
            .is_none_or(Map::is_empty)
        {
            let mut fields = BTreeSet::new();
            fields_in(&Value::from(step.clone()), &mut fields);
            let fields = fields.into_iter();
            let output: Map<_, _> = fields
                .map(|name| (name, json!({ "type": "string" })))
                .collect();
            if !output.is_empty() {
                json["output"] = output.into();
            }
        }
        if let (Some(Value::Array(steps)), Ok(index)) = (json.pointer_mut(list), index.parse()) {
            steps.insert(index, step.into());
        }
        Ok((parse(&json)?, name))
    }

    /// Gives the steps in `json` ids that no other step has, if they have none of their own. This is
    /// only for trying them.
    fn name_steps_in(&self, json: &mut Value, taken: &mut BTreeSet<String>) {
        match json {
            Value::Array(items) => {
                for item in items {
                    self.name_steps_in(item, taken);
                }
            }
            Value::Object(object) => {
                if let Some(Value::String(action)) = object.get("do") {
                    let given = object.get("id").and_then(Value::as_str);
                    let base = given.unwrap_or(action).to_owned();
                    let more = (2..).map(|n| format!("{base}-{n}"));
                    let mut names = std::iter::once(base.clone()).chain(more);
                    let is_free = |id: &String| self.place(id).is_none() && !taken.contains(id);
                    let name = names.find(is_free).unwrap_or_default();
                    object.insert("id".into(), name.as_str().into());
                    taken.insert(name);
                }
                for (_, value) in object.iter_mut() {
                    self.name_steps_in(value, taken);
                }
            }
            _ => {}
        }
    }

    /// The step `id` as it is now.
    pub fn step(&self, id: &str) -> Result<Value, Error> {
        let step = self.place(id).and_then(|at| self.json.pointer(&at));
        step.cloned().ok_or_else(|| gone(id))
    }

    pub fn is_changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// The steps that were replaced and not saved, by id.
    pub fn changes(&self) -> Map<String, Value> {
        let steps = self.changed.iter();
        // One may be gone with another that held it.
        steps
            .filter_map(|id| Some((id.clone(), self.step(id).ok()?)))
            .collect()
    }

    /// Writes the bot to its file. Returns whether there was something to write.
    pub fn save(&mut self) -> Result<bool, Error> {
        let Some((path, source)) = &mut self.file else {
            return Err(invalid("the bot did not come from a file"));
        };
        if self.changed.is_empty() {
            return Ok(false);
        }
        let shown = path.display();
        let now = std::fs::read_to_string(&*path)
            .map_err(|e| invalid(&format!("cannot read {shown}: {e}")))?;
        let changed = || {
            let message = format!("{shown} has changed since it was read; nothing was written");
            invalid(&message)
        };
        if now != *source {
            return Err(changed());
        }
        let text = parse(&self.json)?.to_text();
        let replaced = crate::replace_same(path, source, &text)
            .map_err(|e| invalid(&format!("cannot write {shown}: {e}")))?;
        if !replaced {
            return Err(changed());
        }
        *source = text;
        self.changed.clear();
        Ok(true)
    }

    /// Where the step `id` is, as a JSON pointer.
    fn place(&self, id: &str) -> Option<String> {
        let mut left = vec![("/steps".to_owned(), self.json.get("steps")?)];
        while let Some((at, json)) = left.pop() {
            for (i, item) in json.as_array().into_iter().flatten().enumerate() {
                let at = format!("{at}/{i}");
                if item.get("id").is_some_and(|found| found == id) {
                    return Some(at);
                }
                if item.is_array() {
                    left.push((at, item));
                    continue;
                }
                for key in ["steps", "else", "any"] {
                    if let Some(steps) = item.get(key) {
                        left.push((format!("{at}/{key}"), steps));
                    }
                }
            }
        }
        None
    }
}

/// The step with this id.
pub(crate) fn step_of<'b>(bot: &'b Bot, id: &str) -> Option<&'b Step> {
    all_steps(bot)
        .into_iter()
        .find(|step| step.common.id.0 == id)
}

/// A list of steps around the current one: the id and type of the step that holds it, and which
/// of its lists it is.
pub(crate) type Around<'a> = (&'a str, &'static str, usize);

/// The list of steps that is in all of `around`, outermost first.
pub(crate) fn list_in<'b, 'a>(
    bot: &'b Bot,
    around: impl IntoIterator<Item = Around<'a>>,
) -> Option<&'b [Step]> {
    let mut steps = &bot.steps[..];
    for (id, action, list) in around {
        let holder = steps.iter().find(|step| step.common.id.0 == id)?;
        if holder.action.name() != action {
            return None;
        }
        steps = holder.action.children().get(list).copied()?;
    }
    Some(steps)
}

/// The steps of a bot, those in other steps too.
pub(crate) fn all_steps(bot: &Bot) -> Vec<&Step> {
    let mut steps: Vec<&Step> = bot.steps.iter().collect();
    let mut i = 0;
    while let Some(step) = steps.get(i) {
        let children = step.action.children();
        steps.extend(children.into_iter().flatten());
        i += 1;
    }
    steps
}

/// The row fields that a step, or one in it, uses.
fn fields_in(json: &Value, found: &mut BTreeSet<String>) {
    match json {
        Value::String(text) => {
            let name = |text: &str| {
                let is_name = |c: char| c.is_alphanumeric() || c == '_';
                text.split(|c| !is_name(c))
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            };
            found.extend(text.strip_prefix("row.").map(name));
            found.extend(text.split("${row.").skip(1).map(name));
            found.remove("");
        }
        Value::Array(items) => items.iter().for_each(|item| fields_in(item, found)),
        Value::Object(object) => {
            if let Some(Value::Object(fields)) = object.get("fields") {
                found.extend(fields.keys().cloned());
            }
            object.values().for_each(|value| fields_in(value, found));
        }
        _ => {}
    }
}

fn object(step: &Value) -> Result<Map<String, Value>, Error> {
    let object = step.as_object().cloned();
    object.ok_or_else(|| invalid("a step is a JSON object"))
}

fn gone(id: &str) -> Error {
    invalid(&format!("the bot has no step {id:?}"))
}

fn parse(json: &Value) -> Result<Bot, Error> {
    Bot::parse(&json.to_string()).map_err(|problems| {
        let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
        invalid(&problems.join("; "))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn bot() -> Bot {
        let wait = |id: &str| json!({ "id": id, "do": "wait", "ms": 1 });
        let bot = json!({ "rado": 1, "name": "test", "output": { "a": { "type": "string" } }, "steps": [
            wait("a"),
            { "id": "if", "do": "if", "when": { "exists": "p" }, "steps": [wait("b")], "else": [wait("c")] },
            { "id": "try", "do": "try", "any": [[wait("d")], [wait("e"), wait("f")]] },
        ] });
        Bot::parse(&bot.to_string()).unwrap()
    }

    #[test]
    fn dbg_4_steps_are_replaced_wherever_they_are() {
        let ids = |bot: &Bot| {
            let mut ids: Vec<_> = all_steps(bot)
                .iter()
                .map(|s| s.common.id.0.clone())
                .collect();
            ids.sort();
            ids.join(" ")
        };
        let mut draft = Draft::new(&bot(), None);
        let new = json!({ "do": "set", "fields": { "a": "x" } });
        for id in ["a", "c", "f"] {
            let bot = draft.edit(id, &new).unwrap();
            assert_eq!(step_of(&bot, id).unwrap().action.name(), "set");
            assert_eq!(ids(&bot), "a b c d e f if try");
        }
        let mut fails = |id: &str, step: Value| draft.edit(id, &step).unwrap_err().message.clone();
        assert_eq!(fails("x", new.clone()), "the bot has no step \"x\"");
        assert_eq!(fails("a", json!(1)), "a step is a JSON object");
        assert_eq!(
            fails("a", json!({ "id": "z", "do": "back" })),
            "the new step must have the id \"a\""
        );
        let message = fails("b", json!({ "do": "set", "fields": { "no": "x" } }));
        assert!(message.contains("no"), "{message}");

        // Beside a step, under a name that is free.
        for (given, expected) in [(json!(null), "run"), (json!("e"), "run"), (json!("g"), "g")] {
            let mut step = new.clone();
            if given.is_string() {
                step["id"] = given;
            }
            let (bot, id) = draft.with("e", &step).unwrap();
            assert_eq!(id, expected);
            assert_eq!(all_steps(&bot).len(), 9);
        }
        assert!(draft.save().is_err());
    }

    #[test]
    fn dbg_4_versions_keep_their_place() {
        let versions = Versions::default();
        assert!(versions.get(0).is_none());
        assert_eq!(
            [bot(), bot(), bot()].map(|bot| versions.add(bot)),
            [0, 1, 2]
        );
        assert!(versions.get(2).is_some() && versions.get(3).is_none());
    }
}
