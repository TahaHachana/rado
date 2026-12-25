//! What several runs of one command know of the sites that they open, so that together they are as
//! polite as one (RUN-9, RUN-10).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::OnceCell;
use tokio::time::Instant;
use url::Url;

use crate::robots::Rules;

/// Give the same to all runs of a command, by cloning it.
#[derive(Debug, Clone, Default)]
pub struct Manners(Arc<Mutex<Known>>);

/// The rules of a site once they are read. None if its file cannot be read.
pub(crate) type Robots = Arc<OnceCell<Option<Rules>>>;

#[derive(Debug, Default)]
struct Known {
    /// When each site was last asked for a page, or will be.
    asked: HashMap<String, Instant>,
    robots: HashMap<String, Robots>,
    /// The sites that a warning was given for.
    told: HashSet<String>,
}

impl Manners {
    /// Waits until the site of `url` may be asked again, and takes that turn.
    pub(crate) async fn wait(&self, url: &Url, delay: Duration) {
        let turn = {
            let mut known = self.0.lock().unwrap();
            let now = Instant::now();
            let last = known.asked.get(site(url));
            let turn = last.map_or(now, |last| now.max(*last + delay));
            known.asked.insert(site(url).to_owned(), turn);
            turn
        };
        tokio::time::sleep_until(turn).await;
    }

    /// Notes that the site was asked just now, by a page or a click.
    pub(crate) fn was_asked(&self, url: &Url) {
        let mut known = self.0.lock().unwrap();
        let now = Instant::now();
        let last = known.asked.entry(site(url).to_owned()).or_insert(now);
        *last = now.max(*last);
    }

    pub(crate) fn robots(&self, origin: &str) -> Robots {
        let mut known = self.0.lock().unwrap();
        known.robots.entry(origin.to_owned()).or_default().clone()
    }

    /// Whether a warning is due for this site. It is the first time only.
    pub(crate) fn tell(&self, origin: &str) -> bool {
        self.0.lock().unwrap().told.insert(origin.to_owned())
    }
}

fn site(url: &Url) -> &str {
    url.host_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn run_9_each_site_has_turns_of_its_own() {
        let manners = Manners::default();
        let started = Instant::now();
        let wait = async |url: &str| {
            let url = Url::parse(url).unwrap();
            manners.wait(&url, Duration::from_millis(100)).await;
            started.elapsed().as_millis() / 100
        };
        let turns = tokio::join!(
            wait("http://a.test/1"),
            wait("https://a.test/2"),
            wait("http://b.test/"),
            wait("http://a.test:81/3"),
        );
        assert_eq!(turns, (0, 1, 0, 2));
    }
}
