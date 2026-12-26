//! Browser contexts: isolated sessions (cookies, storage, cache) holding pages.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::cdp::{browser as cdp_browser, network, runtime, storage, target};
use tokio::sync::{broadcast, oneshot};

use crate::transport::SessionRegistry;
use serde::{Deserialize, Serialize};

use crate::browser::Browser;
use crate::error::{Error, ErrorKind, Result};
use crate::files::Download;
use crate::page::{Page, PageInner};
use crate::selectors::{SelectorRegistry, register_builtins};

/// The page's origin and local storage, or `null` for an opaque origin.
const READ_LOCAL_STORAGE: &str = "(() => { \
    if (location.origin === 'null') return null; \
    return [location.origin, Object.entries(localStorage)]; })()";

/// The local storage of the site that a page is on, if it has one.
async fn local_storage(page: &Page) -> Result<Option<crate::storage::OriginStorage>> {
    use crate::storage::{OriginStorage, StorageItem};
    let read: Option<(String, Vec<(String, String)>)> = page.evaluate(READ_LOCAL_STORAGE).await?;
    Ok(read.map(|(origin, entries)| {
        let items = entries.into_iter();
        let local_storage = items.map(|(name, value)| StorageItem { name, value });
        OriginStorage {
            origin,
            local_storage: local_storage.collect(),
        }
    }))
}

/// Writes `[name, value]` pairs to local storage.
const WRITE_LOCAL_STORAGE: &str =
    "(entries) => { for (const [name, value] of entries) localStorage.setItem(name, value); }";

pub(crate) fn partition_key(
    cookie: &crate::storage::StoredCookie,
) -> Option<network::CookiePartitionKey> {
    let top_level_site = cookie.partition_key.clone()?;
    Some(network::CookiePartitionKey {
        top_level_site,
        has_cross_site_ancestor: cookie.has_cross_site_ancestor.unwrap_or(false),
    })
}

fn same_site_from_cdp(same_site: network::CookieSameSite) -> Option<crate::storage::SameSite> {
    use crate::storage::SameSite;
    match same_site {
        network::CookieSameSite::Strict => Some(SameSite::Strict),
        network::CookieSameSite::Lax => Some(SameSite::Lax),
        network::CookieSameSite::None => Some(SameSite::None),
        _ => None,
    }
}

fn same_site_to_cdp(same_site: crate::storage::SameSite) -> network::CookieSameSite {
    use crate::storage::SameSite;
    match same_site {
        SameSite::Strict => network::CookieSameSite::Strict,
        SameSite::Lax => network::CookieSameSite::Lax,
        SameSite::None => network::CookieSameSite::None,
    }
}

/// Viewport dimensions in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Viewport {
    /// Width in CSS pixels.
    pub width: u32,
    /// Height in CSS pixels.
    pub height: u32,
}

/// Light or dark preference reported to `prefers-color-scheme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    /// Reports `prefers-color-scheme: light`.
    Light,
    /// Reports `prefers-color-scheme: dark`.
    Dark,
    /// Reports `prefers-color-scheme: no-preference`.
    NoPreference,
}

impl ColorScheme {
    fn as_css(self) -> &'static str {
        match self {
            ColorScheme::Light => "light",
            ColorScheme::Dark => "dark",
            ColorScheme::NoPreference => "no-preference",
        }
    }
}

/// A user name and password to answer HTTP authentication (`401` with `WWW-Authenticate`)
/// with. Its [`Debug`] output leaves the password out.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpCredentials {
    /// The user name.
    pub username: String,
    /// The password.
    pub password: String,
    /// Send the credentials only to this origin, such as `https://intranet.test`. Other
    /// origins asking for credentials are refused. `None` sends them to any origin that asks.
    pub origin: Option<String>,
}

impl HttpCredentials {
    /// Credentials sent to any origin that asks.
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: username.into(),
            password: password.into(),
            origin: None,
        }
    }

    /// Sends the credentials only to `origin`, such as `https://intranet.test`.
    pub fn for_origin(mut self, origin: impl Into<String>) -> Self {
        self.origin = Some(origin.into());
        self
    }

    /// Whether these credentials answer a challenge from `url`, a URL or an origin.
    pub(crate) fn applies_to(&self, url: &str) -> bool {
        let Some(origin) = &self.origin else {
            return true;
        };
        match (url::Url::parse(url), url::Url::parse(origin)) {
            (Ok(url), Ok(origin)) => url.origin() == origin.origin(),
            _ => false,
        }
    }
}

impl std::fmt::Debug for HttpCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpCredentials")
            .field("username", &self.username)
            .field("password", &"<hidden>")
            .field("origin", &self.origin)
            .finish()
    }
}

/// How to set up a context.
#[derive(Debug, Clone)]
pub struct ContextOptions {
    /// `None` leaves the window's own size; the default is 1280x720.
    pub viewport: Option<Viewport>,
    /// The `User-Agent` header and `navigator.userAgent`; the browser's own when `None`.
    pub user_agent: Option<String>,
    /// The locale, such as `fr-FR`: `navigator.language` and `Accept-Language`.
    pub locale: Option<String>,
    /// The timezone, such as `Europe/Paris`; the machine's when `None`.
    pub timezone_id: Option<String>,
    /// What `prefers-color-scheme` reports.
    pub color_scheme: Option<ColorScheme>,
    /// Accept invalid TLS certificates, for test servers.
    pub ignore_https_errors: bool,
    /// Relative URLs passed to `goto` resolve against this.
    pub base_url: Option<String>,
    /// Headers added to every request the context makes.
    pub extra_http_headers: HashMap<String, String>,
    /// A proxy for the context's requests, such as `http://proxy:3128`.
    pub proxy_server: Option<String>,
    /// The hosts that `proxy_server` is not used for, as Chrome's `--proxy-bypass-list` has them.
    /// This computer is one unless the list has `<-loopback>`.
    pub proxy_bypass_list: Option<String>,
    /// Default timeout for locator actions.
    pub action_timeout: Duration,
    /// Default timeout for navigations.
    pub navigation_timeout: Duration,
    /// Cookies and local storage to start with, such as a signed-in session saved with
    /// [`BrowserContext::storage_state`].
    pub storage_state: Option<crate::storage::StorageState>,
    /// Credentials to answer HTTP authentication with. A page whose credentials are refused,
    /// or that are not sent to its origin, gets the `401` response; without credentials at
    /// all the browser fails the navigation (`net::ERR_INVALID_AUTH_CREDENTIALS`). Every
    /// request then goes through request interception, as with a route.
    pub http_credentials: Option<HttpCredentials>,
}

impl Default for ContextOptions {
    fn default() -> Self {
        Self {
            viewport: Some(Viewport {
                width: 1280,
                height: 720,
            }),
            user_agent: None,
            locale: None,
            timezone_id: None,
            color_scheme: None,
            ignore_https_errors: false,
            base_url: None,
            extra_http_headers: HashMap::new(),
            proxy_server: None,
            proxy_bypass_list: None,
            action_timeout: Duration::from_secs(30),
            navigation_timeout: Duration::from_secs(30),
            storage_state: None,
            http_credentials: None,
        }
    }
}

impl ContextOptions {
    pub(crate) fn color_scheme_css(&self) -> Option<&'static str> {
        self.color_scheme.map(ColorScheme::as_css)
    }
}

/// A cookie, as read from or written to a context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    /// The cookie's name.
    pub name: String,
    /// The cookie's value.
    pub value: String,
    /// The domain it is sent to.
    pub domain: Option<String>,
    /// The path it is sent for.
    pub path: Option<String>,
    /// Seconds since the epoch; `None` for a session cookie.
    pub expires: Option<f64>,
    /// Hidden from page scripts (`document.cookie`).
    pub http_only: bool,
    /// Sent over HTTPS only.
    pub secure: bool,
    /// A URL to scope the cookie by, instead of `domain` and `path`.
    pub url: Option<String>,
}

impl Cookie {
    /// A cookie scoped to `url`.
    pub fn new(name: impl Into<String>, value: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            domain: None,
            path: None,
            expires: None,
            http_only: false,
            secure: false,
            url: Some(url.into()),
        }
    }
}

/// An isolated browser session: its own cookies, storage, cache, routes and init scripts, with
/// its own [`ContextOptions`] for every page in it. Cheap to clone.
///
/// ```no_run
/// # async fn example(context: rado_cdp::BrowserContext) -> rado_cdp::Result<()> {
/// use rado_cdp::Cookie;
///
/// context.add_cookies(&[Cookie::new("session", "abc123", "https://shop.test")]).await?;
/// let page = context.new_page().await?;
/// let other = context.new_page().await?; // shares the cookie
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct BrowserContext {
    pub(crate) inner: Arc<ContextInner>,
}

pub(crate) struct ContextInner {
    pub browser: Browser,
    pub id: String,
    /// The browser's own default context, adopted rather than created: closing lets go of it
    /// instead of disposing it, and the user's settings, downloads included, are left alone.
    pub adopted: bool,
    pub options: ContextOptions,
    pub selectors: SelectorRegistry,
    pub init_scripts: Mutex<Vec<String>>,
    /// Functions exposed to every page of the context.
    pub(crate) bindings: crate::bindings::Bindings,
    pub routes: Mutex<Vec<crate::network::RouteEntry>>,
    pages: Mutex<Vec<Weak<PageInner>>>,
    closed: AtomicBool,
    /// Held while `new_page` creates a target, so the attach that follows knows it is claimed.
    creating: tokio::sync::Mutex<()>,
    /// Targets `new_page` created and is waiting for, by target id.
    claims: Mutex<HashMap<String, oneshot::Sender<Result<Page>>>>,
    /// For an adopted context, the tabs that were open when it was adopted: nothing else
    /// asked for them, and pages live only while something holds them.
    held: Mutex<Vec<Page>>,
    /// The targets of pages that `new_page` opened, and of those that they opened, by id.
    pub(crate) opened: Mutex<HashSet<String>>,
    /// The origins that pages of this context were on.
    pub(crate) origins: Mutex<BTreeSet<String>>,
    page_events: broadcast::Sender<Page>,
    page_handlers: Mutex<Vec<PageHandler>>,
    /// Where this context's downloads land, named by download id; removed with the context.
    pub download_dir: PathBuf,
    pub downloads: Mutex<HashMap<String, Download>>,
    /// The page that opened each popup, by the ids of their targets. Those may be gone.
    pub(crate) openers: Mutex<HashMap<String, String>>,
    /// Tells of each download that begins.
    pub(crate) download_events: broadcast::Sender<Download>,
}

impl Drop for ContextInner {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.download_dir);
    }
}

type PageHandler = Arc<dyn Fn(&Page) + Send + Sync>;

/// How long `new_page` waits for its target to attach.
const ATTACH_TIMEOUT: Duration = Duration::from_secs(30);

impl BrowserContext {
    pub(crate) fn from_inner(inner: Arc<ContextInner>) -> Self {
        Self { inner }
    }

    pub(crate) async fn create(
        browser: Browser,
        id: String,
        options: ContextOptions,
    ) -> Result<Self> {
        Self::create_with(browser, id, options, false).await
    }

    pub(crate) async fn create_with(
        browser: Browser,
        id: String,
        options: ContextOptions,
        adopted: bool,
    ) -> Result<Self> {
        let selectors = SelectorRegistry::default();
        register_builtins(&selectors);
        let download_dir = crate::files::temp_dir("downloads")?;
        // A person's own browser keeps saving where it did.
        if !adopted || browser.inner.owns_process {
            let behavior = browser
                .browser_session()
                .send(&cdp_browser::SetDownloadBehaviorParams {
                    behavior: cdp_browser::SetDownloadBehaviorParamsBehavior::AllowAndName,
                    browser_context_id: Some(id.clone()),
                    download_path: Some(download_dir.to_string_lossy().into_owned()),
                    events_enabled: Some(true),
                })
                .await;
            if let Err(e) = behavior {
                let _ = std::fs::remove_dir_all(&download_dir);
                return Err(e);
            }
        }
        let inner = Arc::new(ContextInner {
            browser,
            id,
            adopted,
            selectors,
            init_scripts: Mutex::new(Vec::new()),
            bindings: Default::default(),
            routes: Mutex::new(Vec::new()),
            pages: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
            creating: tokio::sync::Mutex::new(()),
            claims: Mutex::new(HashMap::new()),
            held: Mutex::new(Vec::new()),
            opened: Mutex::new(HashSet::new()),
            origins: Mutex::new(BTreeSet::new()),
            page_events: broadcast::channel(64).0,
            page_handlers: Mutex::new(Vec::new()),
            download_dir,
            downloads: Mutex::new(HashMap::new()),
            openers: Mutex::default(),
            download_events: broadcast::channel(64).0,
            options,
        });
        Ok(Self { inner })
    }

    /// The browser this context lives in.
    pub fn browser(&self) -> &Browser {
        &self.inner.browser
    }

    /// The protocol's id for this context.
    pub fn id(&self) -> &str {
        &self.inner.id
    }

    /// The options the context was created with.
    pub fn options(&self) -> &ContextOptions {
        &self.inner.options
    }

    /// Opens a new page in this context.
    pub async fn new_page(&self) -> Result<Page> {
        let browser_session = self.inner.browser.browser_session();
        let (tx, rx) = oneshot::channel();
        let target_id = {
            let _gate = self.inner.creating.lock().await;
            let created = browser_session
                .send(&target::CreateTargetParams {
                    url: "about:blank".into(),
                    browser_context_id: Some(self.inner.id.clone()),
                    // Each page gets its own window, so opening a page never hides another: a
                    // background tab does not render, and input sent to it stalls.
                    new_window: Some(true),
                    ..Default::default()
                })
                .await?;
            let id = created.target_id.clone();
            self.inner.opened.lock().unwrap().insert(id);
            self.inner
                .claims
                .lock()
                .unwrap()
                .insert(created.target_id.clone(), tx);
            created.target_id
        };
        // The browser attaches the new target (paused) on its own; `adopt_target` sets the
        // page up and hands it over here.
        match tokio::time::timeout(ATTACH_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(Error::target_closed(
                "page",
                Some(&target_id),
                "The new page closed before it was ready.",
            )),
            Err(_) => {
                self.inner.claims.lock().unwrap().remove(&target_id);
                let _ = browser_session
                    .send(&target::CloseTargetParams { target_id })
                    .await;
                Err(Error::other(format!(
                    "The new page was not attached within {}s.",
                    ATTACH_TIMEOUT.as_secs()
                )))
            }
        }
    }

    /// Sets up a page target the browser just attached (paused): one `new_page` created, or
    /// one a page opened itself (a popup), and lets it run.
    pub(crate) async fn adopt_target(
        &self,
        session_id: String,
        info: target::TargetInfo,
        paused: bool,
    ) {
        let claim = {
            let _gate = self.inner.creating.lock().await;
            self.inner.claims.lock().unwrap().remove(&info.target_id)
        };
        if let Some(opener) = &info.opener_id {
            let mut opened = self.inner.opened.lock().unwrap();
            if opened.contains(opener) {
                opened.insert(info.target_id.clone());
            }
        }
        let registry = self.inner.browser.registry().clone();
        let session = registry.create_session(&session_id);
        let opener = info
            .opener_id
            .as_deref()
            .and_then(|id| self.page_by_target(id));
        let setup = async {
            Page::initialize(
                self.clone(),
                session.clone(),
                info.target_id.clone(),
                opener.as_ref(),
                &info.url,
                paused,
            )
            .await
        };
        let page = match setup.await {
            Ok(page) => page,
            Err(e) => {
                let _ = session
                    .send(&runtime::RunIfWaitingForDebuggerParams {})
                    .await;
                registry.remove_session(&session_id);
                match claim {
                    Some(tx) => {
                        let _ = self
                            .inner
                            .browser
                            .browser_session()
                            .send(&target::CloseTargetParams {
                                target_id: info.target_id.clone(),
                            })
                            .await;
                        let _ = tx.send(Err(e));
                    }
                    None if !e.is_browser_lost() => {
                        tracing::warn!(target = %info.target_id, error = %e, "a new page could not be set up");
                    }
                    None => {}
                }
                return;
            }
        };
        self.inner.browser.register_page(&session_id, &page.inner);
        self.inner
            .pages
            .lock()
            .unwrap()
            .push(Arc::downgrade(&page.inner));
        let handlers = self.inner.page_handlers.lock().unwrap().clone();
        for handler in handlers {
            handler(&page);
        }
        let _ = self.inner.page_events.send(page.clone());
        if let Some(opener) = &opener {
            opener.inner.notify_popup(&page);
        }
        if let Some(tx) = claim {
            let _ = tx.send(Ok(page));
        }
    }

    /// Takes up a tab already open in an adopted context, and holds it.
    pub(crate) async fn adopt_open_tab(&self, target_id: &str) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.inner
            .claims
            .lock()
            .unwrap()
            .insert(target_id.to_owned(), tx);
        // Attaching makes the browser announce the tab, and this context, registered now,
        // takes it up as it does any page that attaches, answering the claim.
        let attached = self
            .inner
            .browser
            .browser_session()
            .send(&target::AttachToTargetParams {
                target_id: target_id.to_owned(),
                flatten: Some(true),
            })
            .await;
        if let Err(e) = attached {
            self.inner.claims.lock().unwrap().remove(target_id);
            return Err(e);
        }
        let page = tokio::time::timeout(Duration::from_secs(10), rx)
            .await
            .map_err(|_| Error::other(format!("Tab {target_id} did not attach in time.")))?
            .map_err(|_| Error::other(format!("Tab {target_id} went away while attaching.")))??;
        self.inner.held.lock().unwrap().push(page);
        Ok(())
    }

    fn page_by_target(&self, target_id: &str) -> Option<Page> {
        self.pages()
            .into_iter()
            .find(|p| p.target_id() == target_id)
    }

    /// Calls `handler` for every page opened in this context, by `new_page` or by a page
    /// (popups and `target=_blank` links).
    pub fn on_page(&self, handler: impl Fn(&Page) + Send + Sync + 'static) {
        self.inner
            .page_handlers
            .lock()
            .unwrap()
            .push(Arc::new(handler));
    }

    /// Waits for the next page opened in this context. Starts listening as soon as it is
    /// called, so create it before the action that opens the page.
    pub fn wait_for_page(
        &self,
        timeout: Option<Duration>,
    ) -> impl std::future::Future<Output = Result<Page>> + Send + 'static {
        let mut events = self.inner.page_events.subscribe();
        let timeout = timeout.unwrap_or(self.inner.options.navigation_timeout);
        async move {
            let wait = async {
                loop {
                    match events.recv().await {
                        Ok(page) => return Ok(page),
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => {
                            return Err(Error::target_closed(
                                "context",
                                None,
                                "The context closed.",
                            ));
                        }
                    }
                }
            };
            tokio::time::timeout(timeout, wait)
                .await
                .unwrap_or_else(|_| {
                    Err(ErrorKind::WaitTimeout {
                        condition: "new page".into(),
                        timeout,
                        last_evaluated_value: None,
                        message: format!("No new page opened within {}ms.", timeout.as_millis()),
                    }
                    .into())
                })
        }
    }

    /// The pages still open in this context.
    pub fn pages(&self) -> Vec<Page> {
        let mut pages = self.inner.pages.lock().unwrap();
        pages.retain(|p| p.upgrade().is_some_and(|p| !p.is_closed()));
        pages
            .iter()
            .filter_map(|p| p.upgrade())
            .map(Page::from_inner)
            .collect()
    }

    /// Adds a script that runs in every page of this context before the page's own scripts,
    /// including pages already open (from their next navigation).
    pub async fn add_init_script(&self, script: impl Into<String>) -> Result<()> {
        let script = script.into();
        self.inner.init_scripts.lock().unwrap().push(script.clone());
        for page in self.pages() {
            page.add_init_script(script.clone()).await?;
        }
        Ok(())
    }

    /// Makes `window[name]` call `function` in every page of this context, current and
    /// future. See [`Page::expose_function`]. Fails if `name` is already exposed on the
    /// context or on one of its pages.
    pub async fn expose_function<F, Fut>(&self, name: &str, function: F) -> Result<()>
    where
        F: Fn(Vec<serde_json::Value>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<serde_json::Value>> + Send + 'static,
    {
        let pages = self.pages();
        if pages.iter().any(|p| p.inner.bindings.contains(name)) {
            return Err(crate::bindings::already_exposed(name));
        }
        self.inner
            .bindings
            .add(name, crate::bindings::boxed(function))?;
        for page in pages {
            page.install_binding(name).await?;
        }
        Ok(())
    }

    /// The selector strategies this context resolves selectors with: the built-in ones and
    /// those added with [`SelectorRegistry::register`].
    pub fn selectors(&self) -> SelectorRegistry {
        self.inner.selectors.clone()
    }

    /// Intercepts matching requests from every page in this context, current and future.
    /// Page routes take precedence. See [`Page::route`].
    pub async fn route<F, Fut>(
        &self,
        pattern: impl Into<crate::network::RoutePattern>,
        handler: F,
    ) -> Result<crate::network::RouteId>
    where
        F: Fn(std::sync::Arc<crate::network::Route>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let entry = crate::network::make_route_entry(pattern.into(), handler);
        let id = crate::network::RouteId(entry.id);
        self.inner.routes.lock().unwrap().push(entry);
        for page in self.pages() {
            page.sync_fetch().await?;
        }
        Ok(id)
    }

    /// Removes a route added with [`BrowserContext::route`].
    pub async fn unroute(&self, id: crate::network::RouteId) -> Result<()> {
        self.inner.routes.lock().unwrap().retain(|r| r.id != id.0);
        for page in self.pages() {
            page.sync_fetch().await?;
        }
        Ok(())
    }

    /// Every cookie in this context.
    pub async fn cookies(&self) -> Result<Vec<Cookie>> {
        let result = self
            .inner
            .browser
            .browser_session()
            .send(&storage::GetCookiesParams {
                browser_context_id: Some(self.inner.id.clone()),
            })
            .await?;
        Ok(result
            .cookies
            .into_iter()
            .map(|c| Cookie {
                name: c.name,
                value: c.value,
                domain: Some(c.domain),
                path: Some(c.path),
                expires: (!c.session).then_some(c.expires),
                http_only: c.http_only,
                secure: c.secure,
                url: None,
            })
            .collect())
    }

    /// Adds cookies. Each needs either a `url` or a `domain` and `path`.
    pub async fn add_cookies(&self, cookies: &[Cookie]) -> Result<()> {
        let params = cookies
            .iter()
            .map(|c| network::CookieParam {
                name: c.name.clone(),
                value: c.value.clone(),
                url: c.url.clone(),
                domain: c.domain.clone(),
                path: c.path.clone(),
                secure: Some(c.secure),
                http_only: Some(c.http_only),
                expires: c.expires,
                ..Default::default()
            })
            .collect();
        self.inner
            .browser
            .browser_session()
            .send(&storage::SetCookiesParams {
                cookies: params,
                browser_context_id: Some(self.inner.id.clone()),
            })
            .await?;
        Ok(())
    }

    /// Removes every cookie in this context.
    pub async fn clear_cookies(&self) -> Result<()> {
        self.inner
            .browser
            .browser_session()
            .send(&storage::ClearCookiesParams {
                browser_context_id: Some(self.inner.id.clone()),
            })
            .await?;
        Ok(())
    }

    /// Every cookie in this context, with all that is needed to set it again or to
    /// [delete](Page::delete_cookies) it.
    pub async fn stored_cookies(&self) -> Result<Vec<crate::storage::StoredCookie>> {
        let result = self
            .inner
            .browser
            .browser_session()
            .send(&storage::GetCookiesParams {
                browser_context_id: Some(self.inner.id.clone()),
            })
            .await?;
        let cookies = result.cookies.into_iter();
        Ok(cookies
            .map(|c| crate::storage::StoredCookie {
                expires: if c.session { -1.0 } else { c.expires },
                same_site: c.same_site.and_then(same_site_from_cdp),
                has_cross_site_ancestor: c
                    .partition_key
                    .as_ref()
                    .map(|k| k.has_cross_site_ancestor),
                partition_key: c.partition_key.map(|k| k.top_level_site),
                name: c.name,
                value: c.value,
                domain: c.domain,
                path: c.path,
                http_only: c.http_only,
                secure: c.secure,
            })
            .collect())
    }

    /// The context's cookies, and the local storage of the origin each of its pages is on. Save
    /// it with [`StorageState::save`](crate::storage::StorageState::save) to start other
    /// contexts from it.
    ///
    /// A cross-site iframe's storage is left out: Chrome partitions it by the site that embeds
    /// it, so it is not the storage that origin has when visited directly, and cannot be set
    /// again the way a page's own storage can. A same-origin iframe shares its page's storage.
    pub async fn storage_state(&self) -> Result<crate::storage::StorageState> {
        use crate::storage::{OriginStorage, StorageState};
        let cookies = self.stored_cookies().await?;

        let mut origins: Vec<OriginStorage> = Vec::new();
        for page in self.pages() {
            // A page on an opaque origin (about:blank, data:) has no storage to keep, and one
            // whose storage the browser refuses to open is skipped.
            let Ok(Some(storage)) = local_storage(&page).await else {
                continue;
            };
            if !storage.local_storage.is_empty()
                && origins.iter().all(|o| o.origin != storage.origin)
            {
                origins.push(storage);
            }
        }
        Ok(StorageState { cookies, origins })
    }

    /// As [`storage_state`](Self::storage_state), with the local storage of every site that a page
    /// of this context was on or that was set, also if no page is there any more.
    pub async fn whole_storage_state(&self) -> Result<crate::storage::StorageState> {
        let mut state = self.storage_state().await?;
        let mut open = HashSet::new();
        for page in self.pages() {
            if let Ok(Some(storage)) = local_storage(&page).await {
                open.insert(storage.origin);
            }
        }
        let origins = self.inner.origins.lock().unwrap().clone();
        let left: Vec<_> = origins
            .into_iter()
            .filter(|origin| !open.contains(origin))
            .collect();
        if left.is_empty() {
            return Ok(state);
        }
        let page = self.empty_page().await?;
        let read = async {
            for origin in left {
                page.goto(&format!("{origin}/")).await?;
                let storage = local_storage(&page).await?;
                state
                    .origins
                    .extend(storage.filter(|storage| !storage.local_storage.is_empty()));
            }
            Ok::<(), Error>(())
        }
        .await;
        let _ = page.close().await;
        read.map(|()| state)
    }

    /// Removes the cookies of this context, and all that the sites its pages were on keep in it.
    pub async fn clear_storage(&self) -> Result<()> {
        self.clear_cookies().await?;
        for page in self.pages() {
            // A page without an address of its own has none.
            let _ = page
                .evaluate::<serde_json::Value>("sessionStorage.clear()")
                .await;
        }
        let origins = self.inner.origins.lock().unwrap().clone();
        if origins.is_empty() {
            return Ok(());
        }
        // The command is for the context of the page that it is sent to.
        let page = self.empty_page().await?;
        let cleared = async {
            for origin in origins {
                let clear = storage::ClearDataForOriginParams {
                    origin,
                    storage_types: "all".into(),
                };
                page.inner.session.send(&clear).await?;
            }
            Ok::<(), Error>(())
        }
        .await;
        let _ = page.close().await;
        cleared
    }

    /// Whether this is the browser's own context, with logins from before, and not a new one.
    pub fn is_adopted(&self) -> bool {
        self.inner.adopted
    }

    /// A page for which every address is an empty document, and nothing goes to the network.
    async fn empty_page(&self) -> Result<Page> {
        let page = self.new_page().await?;
        let made = async {
            // A site's own would answer before the route does.
            let bypass = network::SetBypassServiceWorkerParams { bypass: true };
            page.inner.session.send(&bypass).await?;
            page.route("**", |route| async move {
                let empty = crate::network::FulfillOptions::html("");
                let _ = route.fulfill(empty).await;
            })
            .await
        }
        .await;
        match made {
            Ok(_) => Ok(page),
            Err(e) => {
                let _ = page.close().await;
                Err(e)
            }
        }
    }

    /// Adds the cookies and local storage in `state` to this context.
    ///
    /// Local storage can only be written by a page on its origin, so this opens one temporary
    /// page, takes it to each origin with a route that answers with an empty document (nothing
    /// goes to the network), writes the entries and closes it.
    pub async fn set_storage_state(&self, state: &crate::storage::StorageState) -> Result<()> {
        if !state.cookies.is_empty() {
            let cookies = state
                .cookies
                .iter()
                .map(|c| network::CookieParam {
                    name: c.name.clone(),
                    value: c.value.clone(),
                    domain: Some(c.domain.clone()),
                    path: Some(c.path.clone()),
                    secure: Some(c.secure),
                    http_only: Some(c.http_only),
                    same_site: c.same_site.map(same_site_to_cdp),
                    expires: (c.expires >= 0.0).then_some(c.expires),
                    partition_key: partition_key(c),
                    ..Default::default()
                })
                .collect();
            self.inner
                .browser
                .browser_session()
                .send(&storage::SetCookiesParams {
                    cookies,
                    browser_context_id: Some(self.inner.id.clone()),
                })
                .await?;
        }

        let origins: Vec<_> = state
            .origins
            .iter()
            .filter(|o| !o.local_storage.is_empty())
            .collect();
        if origins.is_empty() {
            return Ok(());
        }
        let page = self.empty_page().await?;
        let written = async {
            for origin in origins {
                page.goto(&format!("{}/", origin.origin.trim_end_matches('/')))
                    .await?;
                let entries: Vec<(&str, &str)> = origin
                    .local_storage
                    .iter()
                    .map(|i| (i.name.as_str(), i.value.as_str()))
                    .collect();
                page.evaluate_with::<(), _>(WRITE_LOCAL_STORAGE, &entries)
                    .await?;
            }
            Ok::<(), Error>(())
        }
        .await;
        let _ = page.close().await;
        written
    }

    /// Waits for a download from any page, also from one that opened for it and is gone already.
    /// Starts listening as soon as it is called.
    pub fn wait_for_download(
        &self,
        timeout: Duration,
    ) -> impl Future<Output = Result<Download>> + Send + 'static {
        self.wait_for_download_that(timeout, |_| true)
    }

    fn wait_for_download_that(
        &self,
        timeout: Duration,
        is_it: impl Fn(&Download) -> bool + Send + Sync + 'static,
    ) -> impl Future<Output = Result<Download>> + Send + 'static {
        let mut events = self.inner.download_events.subscribe();
        async move {
            let next = async {
                loop {
                    match events.recv().await {
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Ok(other) if !is_it(&other) => {}
                        other => return other,
                    }
                }
            };
            match tokio::time::timeout(timeout, next).await {
                Ok(Ok(download)) => Ok(download),
                Ok(Err(_)) => Err(Error::target_closed(
                    "browser",
                    None,
                    "The browser is gone.",
                )),
                Err(_) => Err(crate::error::ErrorKind::WaitTimeout {
                    condition: "download".into(),
                    timeout,
                    last_evaluated_value: None,
                    message: format!("no download began within {} ms", timeout.as_millis()),
                }
                .into()),
            }
        }
    }

    /// Whether a tab is the page `target_id`, or was opened by it or by a popup of it.
    fn is_from(&self, tab: &str, target_id: &str) -> bool {
        let openers = self.inner.openers.lock().unwrap();
        let mut tab = tab;
        // A tab cannot have more openers than there are.
        for _ in 0..=openers.len() {
            if tab == target_id {
                return true;
            }
            match openers.get(tab) {
                Some(opener) => tab = opener,
                None => return false,
            }
        }
        false
    }

    /// Closes the pages that [`BrowserContext::new_page`] opened and the popups of those, even
    /// if nothing holds them any more. Tabs that were open before stay.
    pub async fn close_opened(&self) {
        self.close_opened_but(None).await;
    }

    /// The same, but leaves `kept` open.
    pub async fn close_opened_but(&self, kept: Option<&Page>) {
        let mut opened = std::mem::take(&mut *self.inner.opened.lock().unwrap());
        if let Some(kept) = kept.and_then(|kept| opened.take(kept.target_id())) {
            self.inner.opened.lock().unwrap().insert(kept);
        }
        for page in self.pages() {
            if opened.contains(page.target_id()) {
                page.inner.mark_closed();
            }
        }
        let session = &self.inner.browser.browser_session();
        let closing = opened.into_iter().map(|target_id| async move {
            // Most of the time an error says that it is gone already.
            let _ = session.send(&target::CloseTargetParams { target_id }).await;
        });
        futures::future::join_all(closing).await;
    }

    /// Closes every page in the context and the context itself.
    pub async fn close(&self) -> Result<()> {
        if self.inner.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        for page in self.pages() {
            page.inner.mark_closed();
        }
        self.inner.held.lock().unwrap().clear();
        // The browser's own context is somebody's working state: let go of it, and leave its
        // windows open.
        let result = if self.inner.adopted || self.inner.browser.inner.connection.is_closed() {
            Ok(())
        } else {
            self.inner
                .browser
                .browser_session()
                .send(&target::DisposeBrowserContextParams {
                    browser_context_id: self.inner.id.clone(),
                })
                .await
                .map(|_| ())
        };
        let _ = std::fs::remove_dir_all(&self.inner.download_dir);
        result
    }

    /// Whether the context has been closed.
    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }
}

impl std::fmt::Debug for BrowserContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserContext")
            .field("id", &self.inner.id)
            .finish()
    }
}

impl Page {
    /// Waits for a download from this page or a popup that it opened, also if that is gone
    /// already. Those of other pages are left alone. Starts listening as soon as it is called.
    pub fn wait_for_own_download(
        &self,
        timeout: Duration,
    ) -> impl Future<Output = Result<Download>> + Send + 'static {
        let context = Arc::downgrade(&self.context().inner);
        let own = self.target_id().to_owned();
        self.context()
            .wait_for_download_that(timeout, move |download| {
                let context = context.upgrade().map(BrowserContext::from_inner);
                context.is_some_and(|context| context.is_from(download.tab(), &own))
            })
    }
}
