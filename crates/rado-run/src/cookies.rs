//! The `cookies` step (STP-15).

use rado_cdp::Cookie;
use rado_cdp::storage::StoredCookie;
use serde_json::Value;
use url::Url;

use crate::error::{Code, Error};
use crate::run::{Result, Run};

impl Run<'_> {
    pub(crate) async fn cookies(&mut self, step: &rado_bot::Cookies) -> Result<()> {
        let url = match &step.url {
            Some(url) => self.address(&self.text(url)?)?,
            None => Url::parse(&self.page.url()).unwrap_or_else(|_| blank()),
        };
        let Some(host) = url.host_str().filter(|_| url.scheme().starts_with("http")) else {
            let message = format!("{url} has no cookies; \"url\" says of which site they are");
            return Err(Error::invalid_value(message).fact("url", url.as_str()));
        };
        self.note("site", host);
        let context = self.page.context().clone();
        let mut own = context.stored_cookies().await?;
        own.retain(|cookie| is_sent_to(cookie, host));

        if let Some(name) = &step.read {
            let name = self.text(name)?;
            self.note("cookie", name.as_str());
            let found = own.iter().filter(|cookie| cookie.name == name);
            // Of those that are sent, a browser sends the one with the longest path first.
            let found =
                found.max_by_key(|cookie| (has_path(cookie, url.path()), cookie.path.len()));
            let value = found.map_or(Value::Null, |cookie| cookie.value.as_str().into());
            self.give(step.to.as_ref(), value);
            return Ok(());
        }
        let mut new = Vec::new();
        for (name, value) in step.set.iter().flatten() {
            let mut cookie = Cookie::new(name, self.text(value)?, url.as_str());
            cookie.path = Some("/".into());
            // Some names are only for such cookies.
            cookie.secure = url.scheme() == "https";
            new.push(cookie);
        }
        if let Some(name) = &step.remove {
            let name = self.text(name)?;
            self.note("cookie", name.as_str());
            own.retain(|cookie| cookie.name == name);
        } else if !step.clear {
            own.retain(|cookie| new.iter().any(|new| new.name == cookie.name));
        }
        if step.set.is_some() {
            let names: Vec<_> = new.iter().map(|cookie| cookie.name.clone()).collect();
            self.note("cookies", names);
        } else {
            self.note("removed", own.len());
        }
        self.page.delete_cookies(&own).await?;
        for cookie in new {
            let name = cookie.name.clone();
            let set = context.add_cookies(&[cookie]).await.map_err(Error::from);
            set.map_err(|e| match e.code {
                // What Chrome says does not name it.
                Code::BrowserError => {
                    let why = &e.message;
                    Error::invalid_value(format!("cannot set the cookie {name:?}: {why}"))
                }
                _ => e,
            })?;
        }
        Ok(())
    }
}

/// What a tab without a page is on.
fn blank() -> Url {
    Url::parse("about:blank").expect("it is a URL")
}

/// Whether a browser sends the cookie to this host, for some path.
fn is_sent_to(cookie: &StoredCookie, host: &str) -> bool {
    match cookie.domain.strip_prefix('.') {
        Some(domain) => {
            let rest = host.strip_suffix(domain);
            rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        }
        None => cookie.domain == host,
    }
}

/// Whether the cookie is for this path (RFC 6265, 5.1.4).
fn has_path(cookie: &StoredCookie, path: &str) -> bool {
    path.strip_prefix(&*cookie.path)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || cookie.path.ends_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(domain: &str, path: &str) -> StoredCookie {
        StoredCookie {
            name: "a".into(),
            value: "b".into(),
            domain: domain.into(),
            path: path.into(),
            expires: -1.0,
            http_only: false,
            secure: false,
            same_site: None,
            partition_key: None,
            has_cross_site_ancestor: None,
        }
    }

    #[test]
    fn stp_15_a_cookie_belongs_to_the_hosts_it_is_sent_to() {
        for (domain, host, expected) in [
            ("shop.test", "shop.test", true),
            ("shop.test", "www.shop.test", false),
            (".shop.test", "shop.test", true),
            (".shop.test", "www.shop.test", true),
            (".shop.test", "myshop.test", false),
            (".www.shop.test", "shop.test", false),
            ("www.shop.test", "shop.test", false),
        ] {
            assert_eq!(
                is_sent_to(&cookie(domain, "/"), host),
                expected,
                "{domain} {host}"
            );
        }
        for (path, at, expected) in [
            ("/", "/a", true),
            ("/a", "/a", true),
            ("/a", "/a/b", true),
            ("/a", "/ab", false),
            ("/a/", "/a", false),
        ] {
            assert_eq!(has_path(&cookie("x", path), at), expected, "{path} {at}");
        }
    }
}
