//! Checks that what a bot refers to exists (VAL-2).

use serde_json::{Map, Value};

use crate::reader::Reader;
use crate::value::Reference;

/// What a part of the bot can refer to.
#[derive(Debug, Clone)]
pub struct Scope {
    /// Whether it is a step, and not a setting.
    in_steps: bool,
    /// Whether it is in a loop.
    in_loop: bool,
    /// Whether it is in an `each_option`.
    in_options: bool,
    /// The list fields that the surrounding loops with `into` add to, outermost first.
    into: Vec<String>,
    /// Whether a loop runs it for several elements at the same time, in one page.
    is_parallel: bool,
}

impl Scope {
    /// The scope of settings.
    pub fn settings() -> Self {
        Self {
            in_steps: false,
            in_loop: false,
            in_options: false,
            into: Vec::new(),
            is_parallel: false,
        }
    }

    /// The scope of the bot's own steps.
    pub fn steps() -> Self {
        Self {
            in_steps: true,
            ..Self::settings()
        }
    }

    /// The scope of the steps nested in `step`, which is in this scope.
    pub fn inside(&self, step: &Map<String, Value>) -> Self {
        let mut scope = self.clone();
        let kind = step.get("do").and_then(Value::as_str);
        scope.in_loop |= matches!(kind, Some("each" | "paginate" | "while" | "each_option"));
        scope.in_options |= kind == Some("each_option");
        match kind {
            Some("each") => scope.is_parallel |= step.contains_key("parallel"),
            // It has a tab of its own.
            Some("visit") => scope.is_parallel = false,
            _ => {}
        }
        if let (Some("each" | "while" | "each_option"), Some(Value::String(into))) =
            (kind, step.get("into"))
        {
            scope.into.push(into.clone());
        }
        scope
    }
}

/// Something a bot uses that must exist.
#[derive(Debug, Clone, PartialEq)]
pub enum Use {
    /// A `${...}` reference.
    Reads(Reference),
    /// Uploads the file given as this input.
    Uploads(String),
    /// Puts a value in a field of the row.
    FillsField(String),
    /// Adds objects to a list field of the row.
    FillsList(String),
    /// Gives a variable a value.
    SetsVariable(String),
    /// Ends the iteration of the surrounding loop.
    Skips,
    /// Outputs the row.
    Emits,
    /// Does more than read the page: a step of this type.
    Acts(&'static str),
}

/// A use, and where it is.
pub struct UseIn {
    pub path: String,
    pub scope: Scope,
    pub what: Use,
}

impl UseIn {
    /// Reports to `reader` when what is used does not exist. Looks names up in the JSON, so that
    /// problems elsewhere in the bot do not stand in the way.
    pub fn check(&self, bot: &Value, uses: &[UseIn], reader: &mut Reader) {
        let scope = &self.scope;
        match &self.what {
            Use::Reads(reference) => match reference {
                Reference::RunId | Reference::RunTime => {}
                Reference::Input(name) => {
                    known("input", name, names(bot.get("inputs")), reader);
                }
                _ if !scope.in_steps => reader.problem(format!(
                    "${{{reference}}} has no value here; settings can use input.NAME, run.id \
                     and run.time"
                )),
                Reference::LoopIndex if !scope.in_loop => {
                    reader.problem("${loop.index} is only for steps in a loop");
                }
                Reference::LoopOption | Reference::LoopValue if !scope.in_options => {
                    reader.problem(format!(
                        "${{{reference}}} is only for steps in an \"each_option\""
                    ));
                }
                Reference::LoopIndex | Reference::LoopOption | Reference::LoopValue => {}
                Reference::Row(name) => self.field(name, bot, reader),
                Reference::Var(name) => {
                    let mut set: Vec<_> = uses
                        .iter()
                        .filter_map(|u| match &u.what {
                            Use::SetsVariable(name) => Some(name.clone()),
                            _ => None,
                        })
                        .collect();
                    set.sort();
                    set.dedup();
                    known("variable", name, Some(set), reader);
                }
            },
            Use::Uploads(name) => {
                // One that is not declared is reported as a reference.
                let input = bot.get("inputs").and_then(|inputs| inputs.get(name));
                let Some(input) = input else { return };
                if input.get("type").and_then(Value::as_str) != Some("file") {
                    reader.problem(format!("the input {name:?} must have the type \"file\""));
                } else if input.get("default").is_some() {
                    reader.problem(format!(
                        "the input {name:?} cannot have a default if it is uploaded, since the \
                         bot would then choose the file"
                    ));
                }
            }
            Use::FillsField(name) => self.field(name, bot, reader),
            Use::FillsList(name) => {
                self.field(name, bot, reader);
                let field = self.fields(bot).and_then(|fields| fields.get(name));
                if let Some(field) = field
                    && field.pointer("/items/fields").is_none()
                {
                    reader.problem(format!(
                        "{name:?} must be declared as a list whose items are objects"
                    ));
                }
            }
            Use::SetsVariable(_) => {}
            Use::Skips if !scope.in_loop => {
                reader.problem("\"skip\" is only for steps in a loop");
            }
            Use::Skips => {}
            Use::Acts(kind) if scope.is_parallel => reader.problem(format!(
                "{kind:?} cannot be in a loop with \"parallel\", since the elements share one \
                 page; put it in a \"visit\", or leave out \"parallel\""
            )),
            Use::Acts(_) => {}
            Use::Emits => {
                if let Some(list) = scope.into.last() {
                    reader.problem(format!(
                        "the row here is an item of {list:?}; emit after the loop instead"
                    ));
                }
            }
        }
    }

    fn field(&self, name: &str, bot: &Value, reader: &mut Reader) {
        // A list field that is wrong itself is reported where it is used.
        if self.scope.into.is_empty() || self.fields(bot).is_some() {
            known("output field", name, names(self.fields(bot)), reader);
        }
    }

    /// The declared fields of the row in this scope.
    fn fields<'b>(&self, bot: &'b Value) -> Option<&'b Value> {
        self.scope
            .into
            .iter()
            .try_fold(bot.get("output")?, |fields, list| {
                fields.get(list)?.pointer("/items/fields")
            })
    }
}

/// The names declared in `object`: none when it is missing, `None` when it is not an object.
fn names(object: Option<&Value>) -> Option<Vec<String>> {
    match object {
        None => Some(Vec::new()),
        Some(object) => Some(object.as_object()?.keys().cloned().collect()),
    }
}

/// Reports `name` unless it is in `names`, when those are known.
fn known(what: &str, name: &str, names: Option<Vec<String>>, reader: &mut Reader) {
    if let Some(names) = names
        && !names.iter().any(|n| n == name)
    {
        reader.unknown(what, &name.into(), &names);
    }
}
