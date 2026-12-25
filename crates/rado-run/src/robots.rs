//! What sites ask of bots in their `robots.txt` (RUN-10), as RFC 9309 has it.

use std::collections::HashMap;
use std::time::Duration;

use rado_bot::Robots as Setting;
use rado_cdp::Page;
use tokio::task::JoinSet;
use url::{Host, Url};

use crate::error::{Code, Error};
use crate::event::Event;
use crate::manners::Robots;
use crate::run::{Result, Run};

/// The name that sites can use for rado.
const NAME: &str = "rado";
/// How much of a file counts, in bytes. The RFC asks for at least 500 KiB.
const LIMIT: usize = 500 * 1024;
/// How long the end of a run waits for files that are still on their way.
const LAST: Duration = Duration::from_secs(1);

/// What a file says for one bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rules(Vec<Rule>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    allows: bool,
    /// With `*` for anything, and `$` at the end for the end.
    pattern: String,
}

impl Rules {
    /// Reads those for the bot with this name, or else for all bots.
    fn read(text: &str, name: &str) -> Self {
        let mut own = Vec::new();
        let mut all = Vec::new();
        let mut is_named = false;
        // Whom the current group is for, and whether that was all of its names.
        let (mut for_own, mut for_all, mut has_rules) = (false, false, false);
        let text = text.trim_start_matches('\u{feff}');
        for line in text.split(['\n', '\r']) {
            let line = line.split('#').next().unwrap_or_default();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            let key = key.trim().to_ascii_lowercase();
            match key.as_str() {
                "user-agent" => {
                    if std::mem::take(&mut has_rules) {
                        (for_own, for_all) = (false, false);
                    }
                    // Some write a version after the name.
                    let is_name = |c: char| c.is_ascii_alphabetic() || matches!(c, '-' | '_');
                    let end = value.find(|c| !is_name(c)).unwrap_or(value.len());
                    if value.starts_with('*') {
                        for_all = true;
                    } else if value[..end].eq_ignore_ascii_case(name) {
                        for_own = true;
                        is_named = true;
                    }
                }
                "allow" | "disallow" => {
                    has_rules = true;
                    // `Disallow:` alone disallows nothing.
                    if value.is_empty() {
                        continue;
                    }
                    let rule = Rule {
                        allows: key == "allow",
                        pattern: normal(value, true),
                    };
                    if for_own {
                        own.push(rule.clone());
                    }
                    if for_all {
                        all.push(rule);
                    }
                }
                // Others, such as `Sitemap`, do not end a group.
                _ => {}
            }
        }
        Self(if is_named { own } else { all })
    }

    /// Whether the bot may open a path, with its query. The longest rule that fits counts.
    fn allow(&self, path: &str) -> bool {
        let path = normal(path, false);
        if path == "/robots.txt" {
            return true;
        }
        let fitting = self.0.iter().filter(|rule| fits(&rule.pattern, &path));
        fitting
            .max_by_key(|rule| (rule.pattern.len(), rule.allows))
            .is_none_or(|rule| rule.allows)
    }
}

/// Writes a path in the one way that both sides are compared in: characters are only encoded if
/// they are not plain ASCII or mean something in an address.
fn normal(path: &str, is_rule: bool) -> String {
    let mut normal = String::with_capacity(path.len());
    let bytes = path.as_bytes();
    let mut in_query = false;
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        i += 1;
        let hex = |at: usize| bytes.get(at).and_then(|b| char::from(*b).to_digit(16));
        if byte == b'%'
            && let (Some(high), Some(low)) = (hex(i), hex(i + 1))
        {
            i += 2;
            let code = (high * 16 + low) as u8;
            match code {
                b'-' | b'.' | b'_' | b'~' => normal.push(char::from(code)),
                _ if code.is_ascii_alphanumeric() => normal.push(char::from(code)),
                _ => normal.push_str(&format!("%{code:02X}")),
            }
            continue;
        }
        let is_wild = is_rule && (byte == b'*' || (byte == b'$' && i == bytes.len()));
        let is_encoded = match byte {
            b'*' | b'$' => !is_wild,
            b':' | b'/' | b'?' | b'#' | b'[' | b']' | b'@' => in_query,
            _ => !byte.is_ascii_graphic(),
        };
        in_query |= byte == b'?';
        match is_encoded {
            true => normal.push_str(&format!("%{byte:02X}")),
            false => normal.push(char::from(byte)),
        }
    }
    normal
}

/// Whether a pattern fits the start of a path, or all of it if it ends with `$`.
fn fits(pattern: &str, path: &str) -> bool {
    let (pattern, to_end) = match pattern.strip_suffix('$') {
        Some(pattern) => (pattern, true),
        None => (pattern, false),
    };
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = path.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<_> = parts.collect();
    let last = match to_end {
        true => parts.pop(),
        false => None,
    };
    // Each as early as it can be leaves most for those after it.
    for part in &parts {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    match last {
        Some(last) => rest.ends_with(last),
        None => !to_end || rest.is_empty(),
    }
}

/// The sites that a run opened.
#[derive(Debug, Default)]
pub(crate) struct Sites {
    sites: HashMap<String, Site>,
    /// Reads files while the run goes on.
    reading: JoinSet<()>,
}

impl Sites {
    /// The same sites, for an iteration that runs beside others.
    pub fn known(&self) -> Self {
        let known = self.sites.iter().map(|(name, site)| {
            let robots = site.robots.clone();
            let asked = Vec::new();
            (name.clone(), Site { robots, asked })
        });
        Self {
            sites: known.collect(),
            reading: JoinSet::new(),
        }
    }

    /// Takes over what such an iteration asked.
    pub fn join(&mut self, other: Self) {
        for (name, site) in other.sites {
            let own = self.sites.entry(name).or_insert_with(|| Site {
                robots: site.robots,
                asked: Vec::new(),
            });
            for url in site.asked {
                if !own.asked.contains(&url) {
                    own.asked.push(url);
                }
            }
        }
        let mut reading = other.reading;
        if !reading.is_empty() {
            self.reading
                .spawn(async move { while reading.join_next().await.is_some() {} });
        }
    }
}

#[derive(Debug, Default)]
struct Site {
    robots: Robots,
    /// The addresses to check once they are read.
    asked: Vec<Url>,
}

/// Reads the rules at `site`, unless another run did or does.
async fn read<'r>(
    robots: &'r Robots,
    page: &Page,
    site: &str,
    timeout: Duration,
) -> Option<&'r Option<Rules>> {
    let read = async || {
        let url = format!("{site}/robots.txt");
        let asked = tokio::time::timeout(timeout, page.read_url(&url, LIMIT)).await;
        let Ok(Ok(answer)) = asked else {
            // If it was the page that went away, this says nothing about the site.
            return if page.is_closed() { Err(()) } else { Ok(None) };
        };
        Ok(match answer.status {
            200..=299 => Some(Rules::read(&String::from_utf8_lossy(&answer.body), NAME)),
            500.. => None,
            // There is no file.
            _ => Some(Rules(Vec::new())),
        })
    };
    robots.get_or_try_init(read).await.ok()
}

/// Whether a site can have a file: not this computer.
fn is_site(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name != "localhost" && !name.ends_with(".localhost")
        }
        Some(Host::Ipv4(ip)) => !ip.is_loopback() && !ip.is_unspecified(),
        Some(Host::Ipv6(ip)) => !ip.is_loopback() && !ip.is_unspecified(),
        None => false,
    }
}

fn path(url: &Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    }
}

impl Run<'_> {
    /// Looks whether the site lets bots open `url`. An error if it does not and the bot obeys;
    /// otherwise it is told once the site's file is read.
    pub(crate) async fn may_open(&mut self, url: &Url) -> Result<()> {
        let setting = self.plan.bot.settings.robots;
        if setting == Setting::Ignore || !is_site(url) {
            return Ok(());
        }
        let name = url.origin().ascii_serialization();
        let timeout = Duration::from_millis(self.plan.bot.settings.navigation_timeout.into());
        let sites = &mut self.sites;
        let is_new = !sites.sites.contains_key(&name);
        let site = sites.sites.entry(name.clone()).or_insert_with(|| Site {
            robots: self.options.manners.robots(&name),
            asked: Vec::new(),
        });
        let robots = site.robots.clone();
        if setting == Setting::Warn {
            if !site.asked.contains(url) {
                site.asked.push(url.clone());
            }
            if is_new {
                // The tab of a `visit` may be gone before the file is read.
                let page = self.first.clone();
                sites.reading.spawn(async move {
                    let _ = read(&robots, &page, &name, timeout).await;
                });
            }
            self.tell_robots();
            return Ok(());
        }
        let rules = read(&robots, &self.page, &name, timeout).await;
        let rules = rules.cloned().flatten();
        let message = match &rules {
            Some(rules) if rules.allow(&path(url)) => return Ok(()),
            Some(_) => format!("the robots.txt of {name} asks bots not to open {url}"),
            None => {
                format!("the robots.txt of {name} cannot be read, so {url} may not be for bots")
            }
        };
        Err(Error::new(Code::RobotsDisallowed, message).fact("url", url.as_str()))
    }

    /// The same for the page that is open, which a click or redirect may have led to.
    pub(crate) async fn may_stay(&mut self) -> Result<()> {
        match Url::parse(&self.page.url()) {
            Ok(url) => self.may_open(&url).await,
            Err(_) => Ok(()),
        }
    }

    /// Tells of disallowed addresses at sites whose files were read meanwhile.
    pub(crate) fn tell_robots(&mut self) {
        if self.tabs.is_some() {
            // The run around this iteration does.
            return;
        }
        for (name, site) in &mut self.sites.sites {
            if site.asked.is_empty() {
                continue;
            }
            let Some(rules) = site.robots.get() else {
                continue;
            };
            let asked = std::mem::take(&mut site.asked);
            let is_disallowed = |url: &&Url| {
                let rules = rules.as_ref();
                rules.is_some_and(|rules| !rules.allow(&path(url)))
            };
            if let Some(url) = asked.iter().find(is_disallowed)
                && self.options.manners.tell(name)
            {
                let message = format!(
                    "the robots.txt of {name} asks bots not to open {url}; the bot's setting `robots` can be \"obey\" or \"ignore\""
                );
                let message = self.plan.secrets.mask(&message);
                let _ = (self.on_event)(Event::Warning(&message));
            }
        }
    }

    /// Does so at the end of the run, for which it waits a moment.
    pub(crate) async fn finish_robots(&mut self) {
        let is_open = |site: &Site| !site.asked.is_empty() && site.robots.get().is_none();
        if self.sites.sites.values().any(is_open) {
            let all = async { while self.sites.reading.join_next().await.is_some() {} };
            let _ = tokio::time::timeout(LAST, all).await;
        }
        self.tell_robots();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(text: &str, name: &str, path: &str) -> bool {
        Rules::read(text, name).allow(path)
    }

    /// RFC 9309, section 5.1.
    #[test]
    fn run_10_groups_are_for_the_bots_they_name() {
        let text = "User-Agent: *\nDisallow: *.gif$\nDisallow: /example/\nAllow: /publications/\n\n\
            User-Agent: foobot\nDisallow:/\nAllow:/example/page.html\nAllow:/example/allowed.gif\n\n\
            User-Agent: barbot\nUser-Agent: bazbot\nDisallow: /example/page.html\n\n\
            User-Agent: quxbot\n";
        for (name, allowed, disallowed) in [
            (
                "rado",
                &["/", "/publications/a", "/a.gif?b", "/robots.txt"][..],
                &["/a.gif", "/example/page.html", "/example/"][..],
            ),
            (
                "FooBot",
                &["/example/page.html", "/example/allowed.gif"],
                &["/", "/publications/a", "/a.gif"],
            ),
            ("barbot", &["/a.gif", "/example/"], &["/example/page.html"]),
            ("bazbot", &["/a.gif", "/example/"], &["/example/page.html"]),
            ("quxbot", &["/a.gif", "/example/page.html"], &[]),
        ] {
            for path in allowed {
                assert!(allows(text, name, path), "{name} {path}");
            }
            for path in disallowed {
                assert!(!allows(text, name, path), "{name} {path}");
            }
        }
    }

    /// Sections 2.2.1 and 5.2.
    #[test]
    fn run_10_groups_are_joined_and_the_longest_rule_counts() {
        let text = "user-agent: ExampleBot/2.1 # us\r\ndisallow: /foo\r\ndisallow: /bar\r\n\r\n\
            user-agent: *\r\ndisallow: /\r\n\r\nSitemap: https://a.test/s.xml\r\n\
            user-agent: ExampleBot\r\nCrawl-delay: 5\r\ndisallow: /baz\r\nno rule\r\n";
        for path in ["/foo", "/bar/a", "/baz"] {
            assert!(!allows(text, "examplebot", path), "{path}");
        }
        assert!(allows(text, "examplebot", "/a"));
        assert!(!allows(text, "example", "/a"));

        let text = "\u{feff}User-Agent: foobot\nAllow: /example/page/\nDisallow: /example/page/disallowed.gif\n\
            Disallow: /same\nAllow: /same\n";
        assert!(allows(text, "foobot", "/example/page/a"));
        assert!(!allows(text, "foobot", "/example/page/disallowed.gif"));
        assert!(allows(text, "foobot", "/same"));
        // Without a name before them, rules are for nobody, and an empty one says nothing.
        assert!(allows("Disallow: /\nUser-agent: *\nDisallow:\n", "a", "/b"));
        assert!(allows("User-agent: *\nDisallow: /", "a", "/robots.txt"));
    }

    /// Section 2.2.2, where both are to be compared as if they were written the same way.
    #[test]
    fn run_10_addresses_can_be_written_in_several_ways() {
        for (rule, path) in [
            ("/foo/bar?baz=quz", "/foo/bar?baz=quz"),
            (
                "/foo/bar?baz=https://foo.bar",
                "/foo/bar?baz=https%3A%2F%2Ffoo.bar",
            ),
            ("/foo/bar/\u{30c4}", "/foo/bar/%E3%83%84"),
            ("/foo/bar/%E3%83%84", "/foo/bar/%e3%83%84"),
            ("/foo/bar/%62%61%7A", "/foo/bar/baz"),
            // Section 2.2.3.
            ("/path/file-with-a-%2A.html", "/path/file-with-a-*.html"),
            ("/path/foo-%24", "/path/foo-$"),
        ] {
            let text = format!("User-agent: *\nDisallow: {rule}$");
            for path in [path, rule] {
                assert!(!allows(&text, "rado", path), "{rule} {path}");
            }
        }
        assert!(allows("User-agent: *\nDisallow: /a%2Fb", "rado", "/a/b"));
        assert!(allows("User-agent: *\nDisallow: /%2A", "rado", "/a"));
    }

    #[test]
    fn run_10_patterns_have_wildcards() {
        for (pattern, path, fit) in [
            ("/a", "/ab", true),
            ("/a$", "/ab", false),
            ("/a$", "/a", true),
            ("/*/b", "/a/c/b/d", true),
            ("/*b$", "/b/ab", true),
            ("/*b$", "/b/a", false),
            ("/a*a$", "/a", false),
            ("/*", "/", true),
            ("*$", "/a", true),
            ("/a$b", "/a$b", true),
        ] {
            let fits = fits(&normal(pattern, true), &normal(path, false));
            assert_eq!(fits, fit, "{pattern} {path}");
        }
    }

    #[test]
    fn run_10_this_computer_has_none() {
        for (url, is) in [
            ("https://a.test/b", true),
            ("http://192.168.0.1/", true),
            ("http://localhost:8000/", false),
            ("http://a.localhost/", false),
            ("http://127.0.0.2/", false),
            ("http://[::1]:80/", false),
            ("file:///a", false),
        ] {
            assert_eq!(is_site(&Url::parse(url).unwrap()), is, "{url}");
        }
    }
}
