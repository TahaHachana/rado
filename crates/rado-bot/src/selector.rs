//! Reads selectors: CSS with the extensions of SEL-2, `xpath=`, and `>>`.
//!
//! CSS itself is left to the browser, so a mistake in it only shows when the bot runs.

use crate::reader::closest;
use crate::value::{Part, Reference, Text};

/// One selector, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// Whether it starts from the whole page, and not from the current element (`:page`).
    pub page: bool,
    /// The parts between `>>`. Each but the first searches in the iframes and shadow roots that
    /// the one before it matches.
    pub segments: Vec<Segment>,
}

/// A part of a selector that stays in one document or shadow root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    XPath(String),
    /// The selectors between commas, each as operations to do in order, starting from the
    /// document or current element.
    Css(Vec<Vec<Op>>),
}

/// Turns the elements matched so far into others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// Finds what a plain CSS selector matches, anywhere below.
    Css(String),
    /// Goes to related elements that match a CSS selector without combinators.
    Go(Combinator, String),
    /// Keeps those that match a CSS selector.
    Filter(String),
    /// Goes to the parent.
    Parent,
    /// Goes to the next sibling.
    Next,
    /// Goes to the previous sibling.
    Prev,
    /// Goes to the nearest element that matches a CSS selector: itself or one that holds it.
    Closest(String),
    /// Keeps the one at an index.
    Eq(usize),
    /// Keeps the last.
    Last,
    /// Keeps those that can be seen.
    Visible,
    /// Keeps those with a text.
    Text(TextTest, String),
}

/// How two parts of a CSS selector are related.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    /// `a b`
    Descendant,
    /// `a > b`
    Child,
    /// `a + b`
    Adjacent,
    /// `a ~ b`
    Sibling,
}

/// How to compare an element's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTest {
    Is,
    Contains,
    Start,
    End,
    Matches,
}

/// The pseudo-classes that CSS does not have.
pub const EXTENSIONS: [&str; 16] = [
    "self",
    "parent",
    "next",
    "prev",
    "closest",
    "first",
    "last",
    "eq",
    "visible",
    "text",
    "text_is",
    "text_contains",
    "text_start",
    "text_end",
    "text_matches",
    "page",
];

impl Query {
    /// Reads a selector, asking `value` for what its references refer to. A value inside quotes
    /// stays inside them, whatever it holds.
    pub fn fill(
        selector: &Text,
        value: impl FnMut(&Reference) -> Result<String, String>,
    ) -> Result<Self, String> {
        Self::parse(&Self::fill_text(selector, value)?)
    }

    /// The selector as [`Query::fill`] reads it.
    pub fn fill_text(
        selector: &Text,
        mut value: impl FnMut(&Reference) -> Result<String, String>,
    ) -> Result<String, String> {
        let mut filled = String::new();
        let mut quote = None;
        for part in &selector.parts {
            let reference = match part {
                Part::Literal(text) => {
                    quote = open_quote(text, quote);
                    filled.push_str(text);
                    continue;
                }
                Part::Reference(reference) => reference,
            };
            let value = value(reference)?;
            let Some(quote) = quote else {
                filled.push_str(&value);
                continue;
            };
            let segment = filled.rsplit(">>").next().unwrap_or_default().trim_start();
            let segment = segment.strip_prefix(":page").unwrap_or(segment);
            if !segment.trim_start().starts_with("xpath=") {
                for c in value.chars() {
                    if c == '\\' || c == quote {
                        filled.push('\\');
                    }
                    filled.push(c);
                }
            } else if value.contains(quote) {
                // XPath has no way to write it.
                return Err(format!(
                    "${{{reference}}} has a {quote}, which ends the text in XPath"
                ));
            } else {
                filled.push_str(&value);
            }
        }
        Ok(filled)
    }

    /// The start of a selector up to its last `>>`, and a space. None if there is no `>>`.
    pub fn before_last(selector: &str) -> Option<String> {
        let last = split(selector, ">>").ok()?.pop()?;
        let start = selector.strip_suffix(last)?;
        (!start.is_empty()).then(|| format!("{start} "))
    }

    /// Reads a selector, or says what is wrong with it.
    pub fn parse(selector: &str) -> Result<Self, String> {
        let selector = selector.trim();
        let after_page = selector
            .strip_prefix(":page")
            .filter(|rest| rest.starts_with(|c: char| c.is_whitespace() || c == '>'))
            .map(str::trim_start);
        let segments = split(after_page.unwrap_or(selector), ">>")?
            .into_iter()
            .map(|segment| Segment::parse(segment.trim()))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            page: after_page.is_some(),
            segments,
        })
    }
}

/// A selector in pieces, to tell which of them finds nothing (ERR-2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pieces {
    /// The whole selector; of one with commas, the part between two.
    pub selector: String,
    /// Each piece, with a query for everything up to its end.
    pub pieces: Vec<(String, Query)>,
}

impl Pieces {
    /// Takes a selector apart at its combinators, extensions and crossings, and one with commas
    /// into several. Empty if it is not valid.
    pub fn of(selector: &str) -> Vec<Self> {
        Self::try_of(selector.trim()).unwrap_or_default()
    }

    fn try_of(selector: &str) -> Result<Vec<Self>, String> {
        let segments = split(selector, ">>")?;
        let Some((last, crossings)) = segments.split_last() else {
            return Ok(Vec::new());
        };
        let mut start = Self {
            selector: String::new(),
            pieces: Vec::new(),
        };
        for segment in crossings {
            start.push(segment.trim());
        }
        // Commas in XPath are inside of functions.
        let choices = if last.trim_start().starts_with("xpath=") {
            vec![*last]
        } else {
            split(last, ",")?
        };
        let choice = |choice: &&str| {
            let mut pieces = start.clone();
            pieces.push(choice.trim());
            pieces
        };
        Ok(choices.iter().map(choice).collect())
    }

    /// Adds a segment.
    fn push(&mut self, segment: &str) {
        let crossing = if self.selector.is_empty() { "" } else { " >> " };
        let before = format!("{}{crossing}", self.selector);
        let mut from = 0;
        for cut in cuts(segment) {
            // Not every start of a selector is one.
            if let Ok(query) = Query::parse(&format!("{before}{}", &segment[..cut])) {
                let crossing = if from == 0 { crossing.trim_start() } else { "" };
                let piece = format!("{crossing}{}", segment[from..cut].trim());
                self.pieces.push((piece, query));
                from = cut;
            }
        }
        self.selector = format!("{before}{segment}");
    }
}

/// Where the pieces of a segment end.
fn cuts(segment: &str) -> Vec<usize> {
    let mut cuts = Vec::new();
    if let Some(xpath) = segment.strip_prefix("xpath=") {
        let at = segment.len() - xpath.len();
        // A | would leave one side whole.
        if let Ok(marks) = marks(xpath)
            && marks.iter().all(|(_, c)| *c != '|')
        {
            let steps = marks.iter().filter(|(i, c)| {
                let before = xpath[..*i].trim();
                *c == '/' && !before.is_empty() && !before.ends_with('/')
            });
            cuts.extend(steps.map(|(i, _)| at + i));
        }
    } else if let (Ok(marks), Ok(pseudos)) = (marks(segment), pseudos(segment)) {
        let is_combinator = |c: char| c.is_whitespace() || ">+~".contains(c);
        let whole = marks.iter().any(|(_, c)| *c == ',');
        let starts = marks.iter().filter(|(_, c)| is_combinator(*c));
        let extensions = pseudos.iter().filter(|p| EXTENSIONS.contains(&p.name));
        cuts.extend(starts.map(|(i, _)| *i));
        cuts.extend(extensions.map(|pseudo| pseudo.start));
        // Not inside of what separates two parts, such as ` > `.
        cuts.retain(|&cut| cut > 0 && !whole && !segment[..cut].ends_with(is_combinator));
        cuts.sort_unstable();
        cuts.dedup();
    }
    cuts.push(segment.len());
    cuts
}

impl Segment {
    fn parse(segment: &str) -> Result<Self, String> {
        if let Some(xpath) = segment.strip_prefix("xpath=") {
            return match xpath.trim() {
                "" => Err("nothing after xpath=".into()),
                xpath => Ok(Self::XPath(xpath.to_owned())),
            };
        }
        let selectors = split(segment, ",")?;
        let selectors = selectors.into_iter().map(|s| parse_css(s.trim()));
        Ok(Self::Css(selectors.collect::<Result<_, _>>()?))
    }
}

/// The characters of `s` that are not in quotes or brackets, with where they are. Of brackets, the
/// outermost are included.
fn marks(s: &str) -> Result<Vec<(usize, char)>, String> {
    let mut marks = Vec::new();
    let mut open: Vec<char> = Vec::new();
    let mut quote = None;
    let mut chars = s.char_indices();
    while let Some((at, c)) = chars.next() {
        if c == '\\' {
            chars.next();
            continue;
        }
        if quote.is_some() {
            if quote == Some(c) {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                continue;
            }
            ')' | ']' if open.pop() != Some(c) => {
                return Err(format!("{c} without an opening bracket in {s:?}"));
            }
            _ => {}
        }
        if open.is_empty() {
            marks.push((at, c));
        }
        match c {
            '(' => open.push(')'),
            '[' => open.push(']'),
            _ => {}
        }
    }
    if let Some(quote) = quote {
        return Err(format!("{quote} without a closing one in {s:?}"));
    }
    match open.pop() {
        Some(close) => Err(format!("missing {close} in {s:?}")),
        None => Ok(marks),
    }
}

/// The quote that is open after `text`, given the one open before it.
fn open_quote(text: &str, mut quote: Option<char>) -> Option<char> {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' | '\'' if quote.is_none() => quote = Some(c),
            c if quote == Some(c) => quote = None,
            _ => {}
        }
    }
    quote
}

/// Splits `s` at each `separator` that is not in quotes or brackets.
fn split<'s>(s: &'s str, separator: &str) -> Result<Vec<&'s str>, String> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (at, _) in marks(s)? {
        if at >= start && s[at..].starts_with(separator) {
            parts.push(&s[start..at]);
            start = at + separator.len();
        }
    }
    parts.push(&s[start..]);
    if parts.iter().any(|part| part.trim().is_empty()) {
        return Err(match parts.len() {
            1 => "a selector cannot be empty".into(),
            _ => format!("nothing on one side of {separator} in {s:?}"),
        });
    }
    Ok(parts)
}

/// A `:name` or `:name(argument)` in a selector.
struct Pseudo<'s> {
    name: &'s str,
    argument: Option<&'s str>,
    start: usize,
    end: usize,
}

/// The pseudo-classes in `s` that are not inside others.
fn pseudos(s: &str) -> Result<Vec<Pseudo<'_>>, String> {
    let marks = marks(s)?;
    let mut found = Vec::new();
    for (i, &(start, c)) in marks.iter().enumerate() {
        // `::before` is a pseudo-element.
        if c != ':' || s[start + 1..].starts_with(':') || s[..start].ends_with(':') {
            continue;
        }
        let rest = &s[start + 1..];
        let length = rest
            .find(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .unwrap_or(rest.len());
        let mut end = start + 1 + length;
        let mut argument = None;
        if s[end..].starts_with('(')
            && let Some((close, _)) = marks[i..].iter().find(|(_, c)| *c == ')')
        {
            argument = Some(&s[end + 1..*close]);
            end = close + 1;
        }
        found.push(Pseudo {
            name: &rest[..length],
            argument,
            start,
            end,
        });
    }
    Ok(found)
}

/// Reports an extension anywhere in `css`, which goes to the browser as it is.
fn plain(css: &str, inside: &str) -> Result<(), String> {
    for pseudo in pseudos(css)? {
        if EXTENSIONS.contains(&pseudo.name) {
            return Err(format!(":{} cannot be inside :{inside}(...)", pseudo.name));
        }
        if let Some(argument) = pseudo.argument {
            plain(argument, inside)?;
        }
    }
    Ok(())
}

/// Reads a selector without commas or `>>`.
fn parse_css(s: &str) -> Result<Vec<Op>, String> {
    if s.ends_with(['>', '+', '~']) && !s.ends_with("\\>") {
        return Err(format!("nothing after the last combinator in {s:?}"));
    }
    let mut ops = Vec::new();
    let mut extended = false;
    let mut start = 0;
    for pseudo in pseudos(s)? {
        if !EXTENSIONS.contains(&pseudo.name) {
            if let Some(argument) = pseudo.argument {
                plain(argument, pseudo.name)?;
            }
            // No pseudo-class of CSS has a _ in its name.
            if pseudo.name.contains('_') {
                let hint = closest(pseudo.name, &EXTENSIONS)
                    .map(|name| format!("; did you mean :{name}?"))
                    .unwrap_or_default();
                return Err(format!("unknown :{}{hint}", pseudo.name));
            }
            continue;
        }
        let css = &s[start..pseudo.start];
        let moves = matches!(pseudo.name, "self" | "parent" | "next" | "prev" | "closest");
        if css.is_empty() && !extended && !moves {
            // `:visible` alone means `*:visible`, but `:parent` is that of the current element.
            ops.push(Op::Css("*".into()));
        } else if css.ends_with(|c: char| c.is_whitespace() || ">+~".contains(c)) {
            css_ops(&format!("{css}*"), extended, &mut ops)?;
        } else {
            css_ops(css, extended, &mut ops)?;
        }
        ops.extend(extension(&pseudo)?);
        extended = true;
        start = pseudo.end;
    }
    css_ops(&s[start..], extended, &mut ops)?;
    Ok(ops)
}

/// Adds the operations for plain CSS, which goes on from an extension if `extended`.
fn css_ops(css: &str, extended: bool, ops: &mut Vec<Op>) -> Result<(), String> {
    let is_combinator = |c: char| c.is_whitespace() || ">+~".contains(c);
    if css.is_empty() {
        return Ok(());
    }
    if !extended && !css.starts_with(is_combinator) {
        // The browser is fastest when it gets all of it.
        ops.push(Op::Css(css.to_owned()));
        return Ok(());
    }
    // Where the parts between combinators start and end.
    let separators: Vec<_> = marks(css)?
        .into_iter()
        .filter(|(_, c)| is_combinator(*c))
        .collect();
    let first = separators.first().map_or(css.len(), |(at, _)| *at);
    if first > 0 {
        ops.push(Op::Filter(css[..first].to_owned()));
    }
    let mut i = 0;
    while i < separators.len() {
        let mut combinator = None;
        let mut start;
        loop {
            let (at, c) = separators[i];
            let found = match c {
                '>' => Some(Combinator::Child),
                '+' => Some(Combinator::Adjacent),
                '~' => Some(Combinator::Sibling),
                _ => None,
            };
            if found.is_some() && combinator.is_some() {
                return Err(format!("two combinators in a row in {css:?}"));
            }
            combinator = combinator.or(found);
            start = at + c.len_utf8();
            i += 1;
            if separators.get(i).is_none_or(|(next, _)| *next != start) {
                break;
            }
        }
        let end = separators.get(i).map_or(css.len(), |(at, _)| *at);
        ops.push(Op::Go(
            combinator.unwrap_or(Combinator::Descendant),
            css[start..end].to_owned(),
        ));
    }
    Ok(())
}

/// The operation an extension stands for; none for `:self`.
fn extension(pseudo: &Pseudo) -> Result<Option<Op>, String> {
    let name = pseudo.name;
    let argument = pseudo.argument.map(str::trim).filter(|a| !a.is_empty());
    let takes_argument =
        matches!(name, "closest" | "eq") || name == "text" || name.starts_with("text_");
    if name == "page" {
        return Err(":page can only start a selector, before a space, as in `:page h1`".into());
    }
    let argument = match (argument, takes_argument) {
        (None, true) => return Err(format!(":{name} needs a value, as in :{name}(...)")),
        (_, false) if pseudo.argument.is_some() => {
            return Err(format!(":{name} does not take a value"));
        }
        (argument, _) => argument.unwrap_or_default(),
    };
    let text = |test| Op::Text(test, unquote(argument, test == TextTest::Matches));
    Ok(Some(match name {
        "self" => return Ok(None),
        "parent" => Op::Parent,
        "next" => Op::Next,
        "prev" => Op::Prev,
        "closest" => {
            plain(argument, name)?;
            Op::Closest(argument.to_owned())
        }
        "first" => Op::Eq(0),
        "last" => Op::Last,
        "eq" => Op::Eq(argument.parse().map_err(|_| {
            format!(":eq needs a whole number, 0 for the first, and not {argument:?}")
        })?),
        "visible" => Op::Visible,
        "text_is" => text(TextTest::Is),
        "text_start" => text(TextTest::Start),
        "text_end" => text(TextTest::End),
        "text_matches" => text(TextTest::Matches),
        _ => text(TextTest::Contains),
    }))
}

/// A text argument without its quotes and backslashes. A regex keeps its backslashes.
fn unquote(argument: &str, regex: bool) -> String {
    let inner = ['"', '\''].iter().find_map(|quote| {
        let inner = argument.strip_prefix(*quote)?.strip_suffix(*quote)?;
        Some(inner)
    });
    let argument = inner.unwrap_or(argument);
    if regex {
        return argument.to_owned();
    }
    let mut out = String::new();
    let mut chars = argument.chars();
    while let Some(c) = chars.next() {
        out.extend(if c == '\\' { chars.next() } else { Some(c) });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::Combinator::*;
    use super::*;

    fn css(selector: &str) -> Vec<Op> {
        let query = Query::parse(selector).unwrap();
        match &query.segments[..] {
            [Segment::Css(selectors)] if selectors.len() == 1 => selectors[0].clone(),
            other => panic!("{other:?}"),
        }
    }

    fn go(combinator: Combinator, css: &str) -> Op {
        Op::Go(combinator, css.into())
    }

    fn contains(text: &str) -> Op {
        Op::Text(TextTest::Contains, text.into())
    }

    #[test]
    fn plain_css_goes_to_the_browser_whole() {
        for selector in [
            "div > a.b:not(.c, [d=':first']) + e::before",
            "li:first-child a:hover",
            r"#a\:first",
            "a:is(b, c > d)",
        ] {
            assert_eq!(css(selector), [Op::Css(selector.into())]);
        }
    }

    #[test]
    fn sel_2_extensions_chain() {
        assert_eq!(
            css("span:text_contains(\"RAM\"):parent:next > span"),
            [
                Op::Css("span".into()),
                contains("RAM"),
                Op::Parent,
                Op::Next,
                go(Child, "span"),
            ]
        );
        assert_eq!(
            css("ul :first.on[a='x y']  b+c ~ :last d"),
            [
                Op::Css("ul *".into()),
                Op::Eq(0),
                Op::Filter(".on[a='x y']".into()),
                go(Descendant, "b"),
                go(Adjacent, "c"),
                go(Sibling, "*"),
                Op::Last,
                go(Descendant, "d"),
            ]
        );
        assert_eq!(css(":visible"), [Op::Css("*".into()), Op::Visible]);
    }

    #[test]
    fn sel_3_selectors_can_start_from_the_current_element() {
        assert_eq!(css(":self"), []);
        assert_eq!(css(":parent.a"), [Op::Parent, Op::Filter(".a".into())]);
        assert_eq!(css("> a b"), [go(Child, "a"), go(Descendant, "b")]);
        let query = Query::parse(":page h1").unwrap();
        assert!(query.page);
        assert_eq!(
            query.segments,
            [Segment::Css(vec![vec![Op::Css("h1".into())]])]
        );
    }

    #[test]
    fn text_can_be_quoted() {
        for (selector, text) in [
            (":text(a b)", "a b"),
            (":text( \"a, (b >> c\" )", "a, (b >> c"),
            (r#":text("say \"hi\" \\")"#, r#"say "hi" \"#),
            (":text('it\\'s')", "it's"),
            (":text(f(x))", "f(x)"),
        ] {
            assert_eq!(css(selector)[1], contains(text), "{selector}");
        }
        assert_eq!(
            css(r#":text_matches("^\d+ \"$")"#)[1],
            Op::Text(TextTest::Matches, r#"^\d+ \"$"#.into())
        );
    }

    #[test]
    fn val_1_values_stay_inside_quotes() {
        let fill = |selector: &str, value: &str| {
            let selector = Text::parse(selector).unwrap();
            Query::fill(&selector, |_| Ok(value.to_owned()))
        };
        assert_eq!(
            fill("a:text(\"${input.x}\")", "b\"):first \\").unwrap(),
            Query::parse(r#"a:text("b\"):first \\")"#).unwrap()
        );
        assert_eq!(
            fill("${input.x} b", "a >").unwrap(),
            Query::parse("a > b").unwrap()
        );
        let xpath = "xpath=//a[. = '${input.x}']";
        assert_eq!(
            fill(xpath, "b\"").unwrap(),
            Query::parse("xpath=//a[. = 'b\"']").unwrap()
        );
        assert!(fill(xpath, "it's").unwrap_err().contains("XPath"));
    }

    #[test]
    fn sel_4_segments_are_split_at_crossings() {
        let query = Query::parse("iframe#a, frame >> xpath=//a[. = '>>'] >> b").unwrap();
        assert_eq!(
            query.segments,
            [
                Segment::Css(vec![
                    vec![Op::Css("iframe#a".into())],
                    vec![Op::Css("frame".into())],
                ]),
                Segment::XPath("//a[. = '>>']".into()),
                Segment::Css(vec![vec![Op::Css("b".into())]]),
            ]
        );
    }

    #[test]
    fn err_2_selectors_come_apart() {
        for (selector, expected) in [
            ("div.list", "div.list"),
            ("div.list > a.item", "div.list | > a.item"),
            ("ul  li+a", "ul | li | +a"),
            ("li:first:visible b", "li | :first | :visible | b"),
            ("tr > :text('a, b > c')", "tr | > :text('a, b > c')"),
            ("a[title='x y']:not(.a .b)", "a[title='x y']:not(.a .b)"),
            (":page ul li", ":page ul | li"),
            ("> a:parent", "> a | :parent"),
            (":parent b", ":parent | b"),
            ("#pay iframe >> form b", "#pay | iframe | >> form | b"),
            ("a, b >> c", "a, b | >> c"),
            ("a b, c", "a | b; c"),
            ("i >> a, b", "i | >> a; i | >> b"),
            ("xpath=//div[a/b]/ul//li", "xpath=//div[a/b] | /ul | //li"),
            ("xpath=//a | //b/c", "xpath=//a | //b/c"),
            ("a[", ""),
        ] {
            let pieces = Pieces::of(selector);
            let written: Vec<_> = pieces
                .iter()
                .map(|p| p.pieces.iter().map(|p| p.0.as_str()).collect::<Vec<_>>())
                .map(|pieces| pieces.join(" | "))
                .collect();
            assert_eq!(written.join("; "), expected, "{selector}");
            // The last piece ends where the selector does.
            if let [one] = &pieces[..] {
                assert_eq!(
                    one.pieces.last().unwrap().1,
                    Query::parse(selector).unwrap()
                );
            }
        }
    }

    #[test]
    fn mistakes_are_explained() {
        for (selector, problem) in [
            (" ", "cannot be empty"),
            ("a, ", "one side of ,"),
            (">> a", "one side of >>"),
            ("a >", "after the last combinator"),
            ("a:first > + b", "two combinators"),
            ("a:text(b", "missing )"),
            ("a[b=\"c]", "without a closing"),
            ("a)", "without an opening"),
            ("a:not(b:has(:visible))", ":visible cannot be inside :not"),
            ("a:closest(li:first)", ":first cannot be inside :closest"),
            ("a:eq(-1)", "whole number"),
            ("a:eq", ":eq needs a value"),
            ("a:first(2)", ":first does not take a value"),
            ("a:text_contain(b)", "did you mean :text_contains?"),
            ("a :page b", ":page can only start"),
            ("xpath=", "nothing after xpath="),
        ] {
            let found = Query::parse(selector).unwrap_err();
            assert!(found.contains(problem), "{selector}: {found}");
        }
    }
}
