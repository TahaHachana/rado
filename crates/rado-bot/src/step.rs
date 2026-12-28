//! The steps of a bot (spec section 4).

use std::num::NonZeroU32;

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::format::{Format, ObjectDef, Shape};
use crate::reader::Reader;
use crate::scope::Use;
use crate::value::{
    Address, Data, Files, Get, JavaScript, Parallel, Pattern, Selector, StepId, Target, Templated,
    Text,
};

/// One, for loops that take every element unless told otherwise.
const ONE: NonZeroU32 = NonZeroU32::MIN;

/// The megabytes that a file may have unless told otherwise.
const HUNDRED: NonZeroU32 = NonZeroU32::new(100).unwrap();

object! {
    /// The keys every step has.
    pub struct StepCommon {
        /// The step's name in logs, breakpoints and errors. Unique in the bot.
        id: StepId,
        /// A comment. It has no effect.
        note: Option<String> = None,
        /// What happens when the step fails.
        on_error: OnError = OnError::Fail,
        /// Extra attempts before `onError` applies.
        retry: u32 = 0,
        /// Milliseconds to wait for what the step needs; the bot's setting when left out.
        timeout: Option<u32> = None,
    }
}

words! {
    /// What happens when a step fails.
    pub enum OnError {
        /// End the run.
        Fail = "fail",
        /// Go to the next step.
        Continue = "continue",
        /// End this iteration of the loop.
        Skip = "skip",
    }
}

/// A step: the keys every step has, and what it does.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The keys every step has.
    pub common: StepCommon,
    /// What it does.
    pub action: Action,
}

impl Format for Step {
    fn shape() -> Shape {
        Shape::Step
    }

    fn read(json: &Value, reader: &mut Reader) -> Option<Self> {
        let step = reader.object(json)?;
        reader.step(step, |reader| Self::read_in_scope(step, reader))
    }

    fn write(&self) -> Value {
        let (action, common) = (&self.action, self.common.write());
        write_step(common, action.def(), action.write_keys())
    }
}

/// Writes a step or stage. `id` and `do` come first and nested steps last, so the outline of the
/// file stays readable.
pub(crate) fn write_step(common: Value, def: ObjectDef, keys: Value) -> Value {
    let mut step = Map::new();
    let mut common = object_of(common);
    step.extend(common.remove_entry("id"));
    step.insert("do".into(), def.name.into());
    let nested = def.keys.into_iter().filter(|key| holds_steps(&key.shape));
    let nested: Vec<_> = nested.map(|key| key.name).collect();
    let (last, first): (Vec<_>, Vec<_>) = object_of(keys)
        .into_iter()
        .partition(|(key, _)| nested.contains(key));
    step.extend(first);
    step.extend(common);
    step.extend(last);
    Value::Object(step)
}

impl Step {
    fn read_in_scope(step: &Map<String, Value>, reader: &mut Reader) -> Option<Self> {
        let common = StepCommon::read_keys(step, reader);
        if let Some(common) = &common {
            reader.step_id(&common.id.0);
        }
        let Some(name) = step.get("do") else {
            reader.problem("missing key \"do\"");
            return None;
        };
        let Some(def) = Action::defs()
            .into_iter()
            .find(|def| name.as_str() == Some(def.name))
        else {
            let known: Vec<_> = Action::defs().iter().map(|d| d.name).collect();
            reader.key("do", |r| r.unknown("step type", name, &known));
            return None;
        };
        if !matches!(
            def.name,
            "extract" | "set" | "emit" | "visit" | "if" | "try"
        ) {
            reader.key("do", |r| r.uses(Use::Acts(def.name)));
        }
        let mut known = vec!["do".to_owned()];
        known.extend(def.keys.into_iter().map(|k| k.name));
        known.extend(StepCommon::def().keys.into_iter().map(|k| k.name));
        reader.unknown_keys(step, &known);
        if step.get("onError").and_then(Value::as_str) == Some("skip") {
            reader.key("onError", |r| r.uses(Use::Skips));
        }
        let names = |key: &str| {
            let object = step.get(key).and_then(Value::as_object);
            object.into_iter().flat_map(Map::keys).cloned()
        };
        if matches!(def.name, "extract" | "set") {
            for name in names("fields") {
                reader.key("fields", |r| {
                    r.key(&name, |r| r.uses(Use::FillsField(name.clone())))
                });
            }
        }
        if def.name == "extract" {
            for name in names("fields") {
                let read = &step["fields"][&name];
                let is_range = read["get"] == "range";
                let problem = match (is_range, read.get("until").is_some()) {
                    (true, false) => ("get", "this needs \"until\""),
                    (false, true) => ("until", "only for \"get\": \"range\""),
                    _ => continue,
                };
                reader.key("fields", |r| {
                    r.key(&name, |r| r.key(problem.0, |r| r.problem(problem.1)))
                });
            }
        }
        if def.name == "download"
            && step.contains_key("url")
            && step.get("click") == Some(&true.into())
        {
            reader.key("click", |r| {
                r.problem("only an element can be clicked, so this needs \"at\"")
            });
        }
        if def.name == "screenshot"
            && step.contains_key("at")
            && step.get("full") == Some(&true.into())
        {
            reader.key("full", |r| {
                r.problem("this takes either the whole page or the element \"at\"")
            });
        }
        if def.name == "cookies" {
            if step.get("clear") == Some(&false.into()) {
                reader.key("clear", |r| r.problem("must be true, or left out"));
            }
            match (step.contains_key("read"), step.contains_key("to")) {
                (true, false) => reader.key("read", |r| r.problem("this needs \"to\"")),
                (false, true) => reader.key("to", |r| r.problem("only for \"read\"")),
                _ => {}
            }
        }
        if def.name == "emit" {
            reader.uses(Use::Emits);
        }
        if def.name == "set" {
            for name in names("vars") {
                reader.key("vars", |r| {
                    r.key(&name, |r| r.uses(Use::SetsVariable(name.clone())))
                });
            }
        }
        if let Some(name) = step.get("into").and_then(Value::as_str) {
            reader.key("into", |r| r.uses(Use::FillsList(name.to_owned())));
        }
        let action = Action::read_keys(def.name, step, reader);
        Some(Self {
            common: common?,
            action: action?,
        })
    }
}

fn object_of(json: Value) -> Map<String, Value> {
    match json {
        Value::Object(object) => object,
        _ => unreachable!("objects are written as objects"),
    }
}

/// Whether a key holds steps, directly or in lists.
fn holds_steps(shape: &Shape) -> bool {
    match shape {
        Shape::Step | Shape::Stage => true,
        Shape::List(item) => holds_steps(item),
        _ => false,
    }
}

steps! {
    /// What a step does: the step type that `do` names, with its keys.
    pub enum Action;

    /// Open a URL in this page.
    Goto = "goto" {
        /// The URL.
        url: Address,
    },

    /// Open a link or URL in a new tab, run steps there, and close it. The page stays as it is.
    Visit = "visit" {
        /// The URL to open.
        url: Option<Address> = None,
        /// The link to open.
        at: Option<Selector> = None,
        /// What to do in the new tab.
        steps: Vec<Step>,
    } one_of [url, at],

    /// Go back in the page's history.
    Back = "back" {},

    /// Go forward in the page's history, after `back`.
    Forward = "forward" {},

    /// Load the page again.
    Reload = "reload" {},

    /// Click an element.
    Click = "click" {
        /// The element.
        at: Selector,
        /// The mouse button.
        button: Button = Button::Left,
        /// Click with JavaScript instead of the mouse, even if the element is hidden or covered.
        js: bool = false,
    },

    /// Move the mouse over an element, and leave it there. For menus that open under the mouse.
    Hover = "hover" {
        /// The element.
        at: Selector,
    },

    /// Set a text field.
    Fill = "fill" {
        /// The field.
        at: Selector,
        /// The new text, replacing what is there.
        value: Text,
    },

    /// Choose an option of a `<select>`.
    Select = "select" {
        /// The `<select>`.
        at: Selector,
        /// The option's value or label.
        option: Text,
        /// Choose the most similar option when none is equal.
        closest: bool = false,
    },

    /// Tick or untick a checkbox, or choose a radio button.
    Check = "check" {
        /// The checkbox or radio button.
        at: Selector,
        /// Whether it should be ticked.
        checked: Templated<bool> = Templated::Is(true),
    },

    /// Press a key.
    Press = "press" {
        /// The key, such as `Enter` or `Control+A`.
        key: Text,
        /// The element to focus first.
        at: Option<Selector> = None,
    },

    /// Read values from the page into fields of the row.
    Extract = "extract" {
        /// What to read, by field name.
        fields: IndexMap<String, Read>,
    },

    /// Set fields of the row, or variables.
    Set = "set" {
        /// Values for fields, by name.
        fields: IndexMap<String, Data> = IndexMap::new(),
        /// Values for variables, by name.
        vars: IndexMap<String, Data> = IndexMap::new(),
    },

    /// Run JavaScript in the page.
    Js = "js" {
        /// The body of a function. It can read `input`, `row`, `vars` and, with `at`, `el`. It can return a promise, which is awaited.
        code: JavaScript,
        /// The element to give the code as `el`.
        at: Option<Selector> = None,
        /// Where the returned value goes.
        to: Option<Target> = None,
    },

    /// Take elements out of the page, such as a banner that covers it.
    Remove = "remove" {
        /// The elements: all that match.
        at: Selector,
        /// Go on when there is no such element, without waiting for one.
        optional: bool = false,
    },

    /// Set CSS properties of elements, over what the page says.
    Style = "style" {
        /// The elements: all that match.
        at: Selector,
        /// Values, by the name of the property, such as `display`.
        set: IndexMap<String, Text>,
        /// Go on when there is no such element, without waiting for one.
        optional: bool = false,
    },

    /// Save a file that the page links to, shows or offers.
    Download = "download" {
        /// The link, picture or other element with the file.
        at: Option<Selector> = None,
        /// The address of the file.
        url: Option<Address> = None,
        /// Click the element, and save the file that the page then offers. For links that only work by JavaScript.
        click: bool = false,
        /// The name for the file; the site's when left out. Without an ending such as `.jpg`, it gets that of the file.
        name: Option<Text> = None,
        /// The most megabytes.
        max: Templated<NonZeroU32> = Templated::Is(HUNDRED),
        /// Where the path of the file goes.
        to: Option<Target> = None,
    } one_of [at, url],

    /// Save a picture of what the window shows, of the whole page, or of an element, as a PNG.
    Screenshot = "screenshot" {
        /// Take only this element.
        at: Option<Selector> = None,
        /// Take the whole page. What loads only when it is scrolled to needs a `scroll` before.
        full: bool = false,
        /// The name for the file; the step's id when left out.
        name: Option<Text> = None,
        /// Where the path of the file goes.
        to: Option<Target> = None,
    },

    /// Save the page as a PDF.
    Pdf = "pdf" {
        /// The size of the paper.
        paper: Paper = Paper::A4,
        /// Turn the paper on its side.
        landscape: bool = false,
        /// The name for the file; the step's id when left out.
        name: Option<Text> = None,
        /// Where the path of the file goes.
        to: Option<Target> = None,
    },

    /// Put files in a file field.
    Upload = "upload" {
        /// The file field, or what opens one when it is clicked.
        at: Selector,
        /// The files: inputs of the type `file`, or fields and variables with files that this run saved.
        files: Files,
    },

    /// Keep a login from one run to the next, in the file that `rado run --session` names.
    Session = "session" {
        /// What to do with the login.
        action: SessionAction,
    },

    /// Read, set, remove or clear cookies of a site.
    Cookies = "cookies" {
        /// The name of a cookie to read. Needs `to`, which gets null if there is none.
        read: Option<Text> = None,
        /// Values of cookies to set, by name. They last until the run ends.
        set: Option<IndexMap<String, Text>> = None,
        /// The name of a cookie to remove.
        remove: Option<Text> = None,
        /// Remove all cookies of the site.
        clear: bool = false,
        /// An address of the site; that of the page when left out. Needed before the first `goto`.
        url: Option<Address> = None,
        /// Where the value that was read goes.
        to: Option<Target> = None,
    } one_of [read, set, remove, clear],

    /// Output the row.
    Emit = "emit" {},

    /// Run steps for each matching element. Selectors in them are relative to the element.
    Each = "each" {
        /// The elements.
        at: Selector,
        /// How many to leave out at the start.
        skip: Templated<u32> = Templated::Is(0),
        /// How many to leave out at the end.
        skip_last: Templated<u32> = Templated::Is(0),
        /// Take every nth element.
        every: Templated<NonZeroU32> = Templated::Is(ONE),
        /// The most to take.
        max: Option<Templated<NonZeroU32>> = None,
        /// Add an object per element to this list field, instead of changing the row.
        into: Option<String> = None,
        /// What to do when steps leave the page.
        restore: Restore = Restore::Back,
        /// Run the steps for this many elements at the same time, for loops that `visit` pages. Rows keep the order of the list. The steps can only be `extract`, `set`, `emit`, `visit`, `if` and `try`; in `visit`, all can be used. Changes to variables end with each element.
        parallel: Option<Templated<Parallel>> = None,
        /// What to do for each element.
        steps: Vec<Step>,
    },

    /// Run steps on each page of results: run them, click next, repeat until there is no next.
    Paginate = "paginate" {
        /// The link or button to the next page.
        next: Selector,
        /// The most pages to take.
        max: Option<Templated<NonZeroU32>> = None,
        /// What to do on each page.
        steps: Vec<Step>,
    },

    /// Repeat steps while a condition holds.
    While = "while" {
        /// The condition, looked at before each time. It can use variables that the steps set, but not the row, which each time starts as it was.
        when: Condition,
        /// Run the steps once before looking at the condition.
        first: bool = false,
        /// The most times. Without it, more than 1,000 are an error.
        max: Option<Templated<NonZeroU32>> = None,
        /// Add an object per time to this list field, instead of changing the row.
        into: Option<String> = None,
        /// What to repeat.
        steps: Vec<Step>,
    },

    /// Choose each option of a `<select>` in turn, and run steps for it. `${loop.option}` is its text and `${loop.value}` its value.
    EachOption = "each_option" {
        /// The `<select>`. Options that are disabled or have an empty value are left out.
        at: Selector,
        /// How many options to leave out at the start.
        skip: Templated<u32> = Templated::Is(0),
        /// The most options to take.
        max: Option<Templated<NonZeroU32>> = None,
        /// Add an object per option to this list field, instead of changing the row.
        into: Option<String> = None,
        /// What to do for each option.
        steps: Vec<Step>,
    },

    /// Click a button that loads more until it is gone.
    LoadMore = "load_more" {
        /// The button.
        at: Selector,
        /// The most clicks.
        max: Option<Templated<NonZeroU32>> = None,
        /// Milliseconds to wait after each click.
        pause: Templated<u32> = Templated::Is(0),
    },

    /// Scroll to an element, or down until nothing new loads.
    Scroll = "scroll" {
        /// The element to scroll to.
        at: Option<Selector> = None,
        /// Where to stop.
        until: Option<ScrollEnd> = None,
        /// With `until`, the most times to scroll.
        max: Option<Templated<NonZeroU32>> = None,
        /// With `until`, milliseconds to wait after each scroll.
        pause: Templated<u32> = Templated::Is(0),
    } one_of [at, until],

    /// Make selectors in steps relative to an element.
    Within = "within" {
        /// The element.
        at: Selector,
        /// What to do inside it.
        steps: Vec<Step>,
    },

    /// Run steps only when a condition holds.
    If = "if" {
        /// The condition.
        when: Condition,
        /// What to do when it holds.
        steps: Vec<Step>,
        /// What to do when it does not.
        r#else: Vec<Step> = Vec::new(),
    },

    /// Run alternatives in order until one succeeds.
    Try = "try" {
        /// The alternatives, each a list of steps.
        any: Vec<Vec<Step>>,
    },

    /// Wait for a condition, or for a time.
    Wait = "wait" {
        /// The condition.
        r#for: Option<Condition> = None,
        /// Milliseconds.
        ms: Option<Templated<u32>> = None,
    } one_of [r#for, ms],

    /// End the run as failed.
    Fail = "fail" {
        /// Why.
        message: Option<Text> = None,
    },

    /// End the run as successful.
    Stop = "stop" {
        /// Why.
        message: Option<Text> = None,
    },
}

words! {
    /// A mouse button.
    pub enum Button {
        /// The left button.
        Left = "left",
        /// The middle button.
        Middle = "middle",
        /// The right button.
        Right = "right",
    }
}

words! {
    /// What `session` does.
    pub enum SessionAction {
        /// Put the cookies and local storage of the file in the browser. Nothing happens if there is no file yet.
        Load = "load",
        /// Replace the file with those that the browser has now.
        Save = "save",
        /// Sign out of everything in the browser. The file stays as it is.
        Clear = "clear",
    }
}

words! {
    /// A size of paper.
    pub enum Paper {
        /// 210 by 297 mm.
        A4 = "A4",
        /// 297 by 420 mm.
        A3 = "A3",
        /// 148 by 210 mm.
        A5 = "A5",
        /// 8.5 by 11 inches.
        Letter = "letter",
        /// 8.5 by 14 inches.
        Legal = "legal",
    }
}

words! {
    /// What `each` does when an iteration leaves the page.
    pub enum Restore {
        /// Go back and find the elements again.
        Back = "back",
        /// Nothing: the steps return to the page themselves.
        None = "none",
    }
}

words! {
    /// Where `scroll` stops.
    pub enum ScrollEnd {
        /// When nothing new loads at the end of the page.
        End = "end",
    }
}

object! {
    /// How to read a field from the page.
    pub struct Read {
        /// The element; the current one when left out.
        at: Option<Selector> = None,
        /// What to read: `text`, `html`, `value`, `count`, `exists`, `attr:NAME` or `css:NAME`; `text_nodes` for a list of the texts that stand directly in the element, not in others inside it; or `range` for the text from the element up to the one that `until` names.
        get: Get = Get::Text,
        /// With `range`, the element to stop before: the first match after `at`.
        until: Option<Selector> = None,
        /// Read every matching element, into a list.
        all: bool = false,
        /// Changes to the value, applied in order. Null is left as it is.
        clean: Vec<Clean> = Vec::new(),
        /// Give null when there is no such element, instead of failing.
        optional: bool = false,
    }
}

words! {
    /// What stands before the decimals of a number.
    pub enum DecimalMark {
        /// As in `1,136.75`.
        Point = ".",
        /// As in `1.136,75`.
        Comma = ",",
    }
}

tagged! {
    /// A change to an extracted value.
    pub enum Clean {
        /// Remove whitespace at both ends.
        Trim = "trim",
        /// Remove HTML tags.
        StripHtml = "strip_html",
        /// Replace what a regular expression matches. `$1` in the replacement is the first group. `(?i)` at the start of the expression ignores case.
        Replace((Pattern, String)) = "replace",
        /// Keep the first group a regular expression matches, or the whole match without groups. An error when nothing matches, or null in an `optional` field.
        Match(Pattern) = "match",
        /// Add text at the start.
        Prefix(Text) = "prefix",
        /// Add text at the end.
        Suffix(Text) = "suffix",
        /// Make lowercase.
        Lower = "lower",
        /// Make uppercase.
        Upper = "upper",
        /// Remove everything up to and including the first occurrence of a text.
        CutBefore(Text) = "cut_before",
        /// Remove the first occurrence of a text and everything after it.
        CutAfter(Text) = "cut_after",
        /// Read the first number in a text, given what stands before its decimals: `","` reads `1.136,75 €` as 1136.75. An error when there is none, or null in an `optional` field.
        Number(DecimalMark) = "number",
        /// Round to a number of decimals.
        Round(u32) = "round",
        /// Round down.
        Floor = "floor",
        /// Round up.
        Ceil = "ceil",
        /// Read a date written in this format, such as `%d %B %Y`.
        Date(String) = "date",
    }
}

tagged! {
    /// A condition.
    pub enum Condition {
        /// An element matches.
        Exists(Selector) = "exists",
        /// No element matches.
        Missing(Selector) = "missing",
        /// Two values are equal.
        Equals((Data, Data)) = "equals",
        /// A text matches a regular expression.
        Matches((Text, Pattern)) = "matches",
        /// JavaScript gives something true: an expression, or a function body with `return`.
        Js(JavaScript) = "js",
        /// All of these hold.
        All(Vec<Condition>) = "all",
        /// At least one of these holds.
        Any(Vec<Condition>) = "any",
        /// This does not hold.
        Not(Box<Condition>) = "not",
    }
}

impl Action {
    /// The lists of steps in this one. Empty for step types that hold none.
    pub fn children(&self) -> Vec<&[Step]> {
        match self {
            Self::Each(each) => vec![&each.steps],
            Self::Visit(visit) => vec![&visit.steps],
            Self::Within(within) => vec![&within.steps],
            Self::Paginate(paginate) => vec![&paginate.steps],
            Self::While(repeat) => vec![&repeat.steps],
            Self::EachOption(each) => vec![&each.steps],
            Self::If(either) => vec![&either.steps, &either.r#else],
            Self::Try(first) => first.any.iter().map(Vec::as_slice).collect(),
            _ => Vec::new(),
        }
    }
}
