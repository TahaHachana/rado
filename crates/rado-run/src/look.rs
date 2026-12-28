//! Shows a page as a compact tree, with selectors for what is in it (AGT-4).

use std::fmt::Write;
use std::sync::LazyLock;

use rado_cdp::ElementHandle;
use serde::Deserialize;

use crate::history::clean;

/// How long a tree can be, in bytes (AGT-5). What it is sent in takes some more.
const LENGTH: usize = 6000;
/// How many lines are read beyond the first that is shown. More do not fit.
const LINES: usize = 400;
/// How much of a text is shown, and of one in a part of the page that was asked for.
const TEXT: usize = 100;
const MORE_TEXT: usize = 500;
/// How much of an address, or of the text of an item that is not shown in full.
const SHORT: usize = 60;
/// How many options of a field are shown.
const OPTIONS: usize = 6;

static TREE: LazyLock<String> = LazyLock::new(|| with_selectors(include_str!("tree.js")));

/// `script` with the code that makes selectors in it.
pub(crate) fn with_selectors(script: &str) -> String {
    script
        .replace("/* SELECTORS */", include_str!("selectors.js"))
        .replace("/* TEXTS */", include_str!("texts.js"))
}

/// What can be seen in an element.
#[derive(Debug, Deserialize)]
pub struct Tree {
    pub lines: Vec<Line>,
    /// How many elements were left out since they are hidden, without those inside of them.
    pub hidden: usize,
    /// Whether there is more than was read.
    pub more: bool,
}

/// An element, or a group of them.
#[derive(Debug, Deserialize)]
pub struct Line {
    pub depth: usize,
    /// The number of the line of the innermost group that it is in. Its selector starts from the
    /// group's first item then.
    pub group: Option<usize>,
    /// What it is, such as `link`, `button`, `group` or the tag.
    pub kind: String,
    pub tag: String,
    pub text: String,
    /// Matches only this element, or all of the group.
    pub selector: String,
    /// Where it leads, or comes from.
    pub to: Option<String>,
    pub value: Option<String>,
    pub checked: Option<bool>,
    pub options: Option<Vec<String>>,
    /// How many elements are in the group.
    pub count: Option<usize>,
    /// How many of those are hidden.
    #[serde(default)]
    pub unseen: usize,
    /// Which of them is shown, from 0: the first that is not hidden.
    #[serde(default)]
    pub first: usize,
    /// Classes that only some of those that are not hidden have, and how many.
    #[serde(default)]
    pub kinds: Vec<(String, usize)>,
    /// The texts of some of the others.
    #[serde(default)]
    pub others: Vec<String>,
}

impl Tree {
    /// Reads what is in `shown`, up to `limit` lines. The selectors start from `root`, an element
    /// in the same frame, or without one from the document or shadow root.
    pub async fn read(
        shown: &ElementHandle,
        root: Option<&ElementHandle>,
        limit: usize,
    ) -> Result<Self, rado_cdp::Error> {
        let root: Vec<_> = root.into_iter().collect();
        shown.evaluate_with(&TREE, &[limit.into()], &root).await
    }

    /// How many lines to read to show those from number `from`.
    pub(crate) fn lines_for(from: usize) -> usize {
        from.saturating_add(LINES)
    }

    /// The lines from number `from`, counting from 1, as text, and the number of the next if not
    /// all fit. `is_part` shows more of each. `mask` hides secrets in a text.
    pub(crate) fn show(
        &self,
        from: usize,
        is_part: bool,
        mask: impl Fn(&str) -> String,
    ) -> (String, Option<usize>) {
        let start = from.max(1) - 1;
        let length = if is_part { MORE_TEXT } else { TEXT };
        let mut out = String::new();
        // Where the selectors of the first line start from is told again.
        let mut above = Vec::new();
        let mut group = self.lines.get(start).and_then(|line| line.group);
        while let Some(line) = group.and_then(|at| self.lines.get(at)) {
            above.push(line);
            group = line.group;
        }
        for line in above.iter().rev() {
            line.write(length, &mask, &mut out);
        }
        for (i, line) in self.lines.iter().enumerate().skip(start) {
            let before = out.len();
            line.write(length, &mask, &mut out);
            if out.len() > LENGTH && i > start {
                out.truncate(before);
                return (out, Some(i + 1));
            }
        }
        let next = self.more.then_some(self.lines.len() + 1);
        (out, next.filter(|&next| next > start + 1))
    }
}

impl Line {
    fn write(&self, length: usize, mask: &impl Fn(&str) -> String, out: &mut String) {
        // Before it is cut, since a part of a secret would not be recognized.
        let short = |text: &str, length: usize| {
            let text = mask(text);
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            match text.char_indices().nth(length) {
                Some((end, _)) => clean(&format!("{}...", &text[..end])),
                None => clean(&text),
            }
        };
        let _ = write!(out, "{:1$}", "", self.depth * 2);
        let selector = clean(&mask(&self.selector));
        if let Some(count) = self.count {
            let _ = write!(out, "{count} × {} `{selector}`", self.tag);
            if self.unseen > 0 {
                let _ = write!(out, ", {} hidden", self.unseen);
            }
            let kinds = self.kinds.iter();
            let kinds: Vec<_> = kinds
                .map(|(class, count)| format!("{count} with `{}`", clean(&mask(class))))
                .collect();
            if !kinds.is_empty() {
                let _ = write!(out, ", {}", kinds.join(", "));
            }
            let others = self.others.iter().filter(|text| !text.is_empty());
            let others: Vec<_> = others.map(|s| format!("\"{}\"", short(s, SHORT))).collect();
            if !others.is_empty() {
                let _ = write!(out, ", others: {}", others.join(", "));
            }
            out.push('\n');
            return;
        }
        out.push_str(&clean(&self.kind));
        if !self.text.is_empty() {
            let _ = write!(out, " \"{}\"", short(&self.text, length));
        }
        if let Some(to) = self.to.as_deref().filter(|to| !to.is_empty()) {
            let _ = write!(out, " ({})", short(to, SHORT));
        }
        if let Some(value) = self.value.as_deref().filter(|value| !value.is_empty()) {
            let _ = write!(out, " = \"{}\"", short(value, SHORT));
        }
        if self.checked == Some(true) {
            out.push_str(" checked");
        }
        if let Some(options) = &self.options {
            let shown = options.iter().take(OPTIONS);
            let shown: Vec<_> = shown.map(|s| format!("\"{}\"", short(s, 30))).collect();
            let _ = write!(out, " of {}", shown.join(", "));
            if options.len() > OPTIONS {
                let _ = write!(out, " and {} more", options.len() - OPTIONS);
            }
        }
        let _ = writeln!(out, " `{selector}`");
    }
}
