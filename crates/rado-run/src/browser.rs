//! Opens the browser a bot runs in, with the bot's settings (BOT-8).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rado_bot::ResourceType;
use rado_cdp::page::glob_matches;
use rado_cdp::storage::StorageState;
use rado_cdp::{
    Browser, BrowserContext, ConnectOptions, ContextOptions, FulfillOptions, LaunchOptions,
    NavigateOptions, Page, Route, Viewport, WaitUntil,
};

use serde_json::{Value, json};
use tokio::sync::{Mutex, Notify};

use crate::error::Error;
use crate::run::Plan;

/// Which browser to run in. By default a new Chrome without a window or history (SAF-5).
#[derive(Debug, Clone, Default)]
pub struct SessionOptions {
    /// Show the browser.
    pub headed: bool,
    /// Join the browser at this address instead of starting one.
    pub connect: Option<String>,
    /// Use and keep the logins in this profile directory.
    pub profile: Option<PathBuf>,
    /// More arguments for a browser that is started.
    pub args: Vec<String>,
}

/// What a person did in a browser, to go on with in another one.
#[derive(Debug, Clone)]
pub struct Kept {
    storage: StorageState,
    url: String,
    /// The session storage of that page.
    session_storage: Vec<(String, String)>,
}

/// A page to run a bot in, and the browser it is in.
#[derive(Debug)]
pub struct Session {
    browser: Browser,
    // Its pages go when it is dropped.
    context: BrowserContext,
    page: Page,
    /// Whether the browser is shared with other sessions, and goes on without this one.
    is_shared: bool,
    /// Whether a person's browser was joined.
    joined: bool,
    /// The settings that it was opened with.
    applied: Vec<(&'static str, Value)>,
    /// The bot's settings that do not apply in this browser.
    pub ignored_settings: Vec<&'static str>,
}

impl Session {
    /// Starts or joins the browser, and opens a page in it.
    pub async fn open(plan: &Plan<'_>, options: &SessionOptions) -> Result<Self, Error> {
        let opened = Self::open_browser(plan, options).await;
        // The address of a proxy may have a password in it.
        opened.map_err(|e| plan.secrets.mask_error(e))
    }

    async fn open_browser(plan: &Plan<'_>, options: &SessionOptions) -> Result<Self, Error> {
        let proxy = plan.settings.proxy.as_deref();
        let browser = launch(options, proxy).await?;
        let opened = Self::open_in(&browser, plan, options, false).await;
        if opened.is_err() {
            let _ = browser.disconnect().await;
        }
        Ok(opened?)
    }

    async fn open_in(
        browser: &Browser,
        plan: &Plan<'_>,
        options: &SessionOptions,
        is_shared: bool,
    ) -> rado_cdp::Result<Self> {
        // It may be a browser that has logins from before.
        let is_own = options.connect.is_some() || options.profile.is_some();
        let settings = &plan.settings;
        let viewport = &plan.bot.settings.viewport;
        let context_options = ContextOptions {
            viewport: Some(Viewport {
                width: viewport.width.get(),
                height: viewport.height.get(),
            }),
            user_agent: settings.user_agent.clone(),
            locale: settings.locale.clone(),
            extra_http_headers: settings.headers.clone(),
            navigation_timeout: Duration::from_millis(plan.bot.settings.navigation_timeout.into()),
            // Otherwise it is that of the browser.
            proxy_server: settings.proxy.clone().filter(|_| is_shared && !is_own),
            ..Default::default()
        };

        let context = match is_own {
            true => browser.default_context(context_options).await?,
            false => browser.new_context(context_options).await?,
        };
        let opened = async {
            let page = context.new_page().await?;
            prepare(plan, &page).await?;
            Ok::<_, rado_cdp::Error>(page)
        };
        let page = match opened.await {
            Ok(page) => page,
            Err(e) => {
                let _ = context.close().await;
                return Err(e);
            }
        };
        Ok(Self {
            browser: browser.clone(),
            context,
            page,
            is_shared,
            joined: options.connect.is_some(),
            applied: for_the_browser(plan),
            ignored_settings: match options.connect {
                Some(_) => not_for_joined(plan),
                None => Vec::new(),
            },
        })
    }

    /// The page to run in.
    pub fn page(&self) -> &Page {
        &self.page
    }

    /// All pages, those that sites opened too.
    pub fn context(&self) -> &BrowserContext {
        &self.context
    }

    /// Notes the logins, and where `page` is.
    pub async fn keep(&self, page: &Page) -> Result<Kept, Error> {
        let storage = self.context.storage_state().await?;
        let script =
            "(() => { try { return Object.entries(sessionStorage) } catch { return [] } })()";
        Ok(Kept {
            storage,
            url: page.url(),
            session_storage: page.evaluate(script).await?,
        })
    }

    /// Goes on with what was kept, in the page to run in.
    pub async fn go_on(&self, kept: &Kept) -> Result<(), Error> {
        self.context.set_storage_state(&kept.storage).await?;
        if !kept.url.starts_with("http") {
            return Ok(());
        }
        let options = || NavigateOptions {
            wait_until: WaitUntil::DomContentLoaded,
            ..Default::default()
        };
        if !kept.session_storage.is_empty() {
            // The site must not see itself without it, so it is asked for nothing yet.
            let blank = |route: Arc<Route>| async move {
                let _ = route.fulfill(FulfillOptions::html("")).await;
            };
            let id = self.page.route("**", blank).await?;
            let written = async {
                self.page.goto_with(&kept.url, options()).await?;
                let script = "(entries) => entries.forEach(([name, value]) => sessionStorage.setItem(name, value))";
                self.page
                    .evaluate_with::<Option<()>, _>(script, &kept.session_storage)
                    .await
            };
            let written = written.await;
            self.page.unroute(id).await?;
            written?;
        }
        self.page.goto_with(&kept.url, options()).await?;
        Ok(())
    }

    /// Calls `handler` for each page that is opened from now on, by a bot, a site or a new run.
    pub fn on_page(&self, handler: impl Fn(&Page) + Send + Sync + 'static) {
        self.context.on_page(handler);
    }

    /// Returns once the page or the browser is closed.
    pub async fn closed(&self) {
        let closed = Arc::new(Notify::new());
        let tell = closed.clone();
        self.page.on_close(move || tell.notify_one());
        if self.page.is_closed() {
            return;
        }
        tokio::select! {
            () = closed.notified() => {}
            () = self.browser.disconnected() => {}
        }
    }

    /// Opens a new page for the next run, in the same window with the same cookies, and closes
    /// those of the run before, which must have ended. Updates
    /// [`ignored_settings`](Self::ignored_settings), since some settings only apply to a new
    /// browser.
    pub async fn start_again(&mut self, plan: &Plan<'_>) -> Result<(), Error> {
        let opened = self.open_page(plan).await;
        self.page = opened.map_err(|e| plan.secrets.mask_error(e.into()))?;
        // Only now, since a window closes with its last tab.
        self.context.close_opened_but(Some(&self.page)).await;
        self.ignored_settings = match self.joined {
            true => not_for_joined(plan),
            false => {
                let settings = for_the_browser(plan).into_iter();
                let changed = settings.filter(|setting| !self.applied.contains(setting));
                changed.map(|(name, _)| name).collect()
            }
        };
        Ok(())
    }

    async fn open_page(&self, plan: &Plan<'_>) -> rado_cdp::Result<Page> {
        let page = self.context.new_page().await?;
        if let Err(e) = prepare(plan, &page).await {
            let _ = page.close().await;
            return Err(e);
        }
        Ok(page)
    }

    /// Closes the browser, or only the tabs that rado opened in one that was joined (RUN-5).
    pub async fn close(self) {
        self.context.close_opened().await;
        let _ = match self.is_shared {
            true => self.context.close().await,
            false => self.browser.disconnect().await,
        };
    }
}

/// Forbids all that a page can load, besides the proxy.
const BLANK: &str = "<meta http-equiv=Content-Security-Policy content=\"default-src 'none'; \
     script-src 'unsafe-inline' 'unsafe-eval'\">";
/// These would go around a proxy. No window has them, and none can be opened to look there.
const NO_WAY_OUT: &str = "for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'WebTransport', 'open']) \
     Object.defineProperty(window, name, { value: undefined, writable: false, configurable: false });";

/// A browser for several runs, each with cookies and pages of its own. It is started by the first,
/// and again if it was lost.
#[derive(Debug)]
pub struct SharedBrowser {
    options: SessionOptions,
    browser: Mutex<Option<Browser>>,
}

impl SharedBrowser {
    /// With a profile or a browser that is joined, the runs share the logins there.
    pub fn new(options: SessionOptions) -> Self {
        Self {
            options,
            browser: Mutex::default(),
        }
    }

    /// Opens a page for a run.
    pub async fn session(&self, plan: &Plan<'_>) -> Result<Session, Error> {
        let opened = async {
            // Runs without a profile bring their own proxies.
            let proxy = plan.settings.proxy.as_deref();
            let proxy = proxy.filter(|_| self.options.profile.is_some());
            let browser = self.browser(proxy).await?;
            Session::open_in(&browser, plan, &self.options, true).await
        };
        let opened = opened.await.map_err(Error::from);
        opened.map_err(|e| plan.secrets.mask_error(e))
    }

    /// Opens an empty page that shares nothing with others and reaches no network (FLW-10).
    pub(crate) async fn blank(&self) -> Result<(BrowserContext, Page), Error> {
        let options = ContextOptions {
            // Nobody answers there, and all addresses go there, those of this computer too.
            proxy_server: Some("http://127.0.0.1:1".into()),
            proxy_bypass_list: Some("<-loopback>".into()),
            ..Default::default()
        };
        let context = self.browser(None).await?.new_context(options).await?;
        let opened = async {
            context.add_init_script(NO_WAY_OUT).await?;
            let page = context.new_page().await?;
            // It is there already, and scripts that come first are for the next ones, as in frames.
            page.evaluate::<()>(&format!("() => {{ {NO_WAY_OUT} }}"))
                .await?;
            page.set_content(BLANK).await?;
            Ok::<_, rado_cdp::Error>(page)
        };
        match opened.await {
            Ok(page) => Ok((context, page)),
            Err(e) => {
                let _ = context.close().await;
                Err(e.into())
            }
        }
    }

    async fn browser(&self, proxy: Option<&str>) -> rado_cdp::Result<Browser> {
        let mut browser = self.browser.lock().await;
        if let Some(browser) = browser.as_ref().filter(|browser| browser.is_connected()) {
            return Ok(browser.clone());
        }
        let new = launch(&self.options, proxy).await?;
        Ok(browser.insert(new).clone())
    }

    /// Closes the browser, but not one that was joined. The sessions must have been closed.
    pub async fn close(&self) {
        if let Some(browser) = self.browser.lock().await.take() {
            let _ = browser.disconnect().await;
        }
    }
}

async fn launch(options: &SessionOptions, proxy: Option<&str>) -> rado_cdp::Result<Browser> {
    if let Some(address) = &options.connect {
        let connect = ConnectOptions {
            // It is running already, so it answers soon or not at all.
            timeout: Duration::from_secs(5),
            ..Default::default()
        };
        return rado_cdp::connect(address, connect).await;
    }
    let launch = LaunchOptions {
        headless: !options.headed,
        user_data_dir: options.profile.clone(),
        args: proxy
            .map(|proxy| format!("--proxy-server={proxy}"))
            .into_iter()
            .chain(options.args.iter().cloned())
            .collect(),
        ..Default::default()
    };
    rado_cdp::launch(launch).await
}

/// Applies the settings that belong to a page. The context is not used for them, since it may
/// hold a person's own tabs.
pub(crate) async fn prepare(plan: &Plan<'_>, page: &Page) -> rado_cdp::Result<()> {
    let settings = &plan.bot.settings;
    if let Some(script) = &settings.init_script {
        page.add_init_script(script.0.clone()).await?;
    }
    let block = settings.block.clone();
    // Without a route, requests do not wait for rado.
    if !block.urls.is_empty() || !block.types.is_empty() {
        page.route("**", move |route: Arc<Route>| {
            let request = route.request();
            let blocked = block
                .urls
                .iter()
                .any(|glob| glob_matches(glob, request.url()))
                || block
                    .types
                    .iter()
                    .any(|t| name(*t) == request.resource_type());
            async move {
                // The page may close meanwhile.
                let _ = match blocked {
                    true => route.abort(Some("blockedbyclient")).await,
                    false => route.continue_(Default::default()).await,
                };
            }
        })
        .await?;
    }
    Ok(())
}

/// The protocol's name for a kind of resource.
fn name(kind: ResourceType) -> &'static str {
    match kind {
        ResourceType::Image => "Image",
        ResourceType::Media => "Media",
        ResourceType::Font => "Font",
        ResourceType::Stylesheet => "Stylesheet",
        ResourceType::Script => "Script",
    }
}

/// The settings that apply to a browser as a whole, with their values.
fn for_the_browser(plan: &Plan<'_>) -> Vec<(&'static str, Value)> {
    let viewport = &plan.bot.settings.viewport;
    let settings = &plan.settings;
    vec![
        (
            "viewport",
            json!([viewport.width.get(), viewport.height.get()]),
        ),
        ("userAgent", json!(settings.user_agent)),
        ("locale", json!(settings.locale)),
        ("headers", json!(settings.headers)),
        ("proxy", json!(settings.proxy)),
    ]
}

/// The settings given that would change a person's own tabs in a browser that was joined.
fn not_for_joined(plan: &Plan<'_>) -> Vec<&'static str> {
    let settings = &plan.bot.settings;
    [
        ("viewport", settings.viewport != Default::default()),
        ("userAgent", settings.user_agent.is_some()),
        ("locale", settings.locale.is_some()),
        ("headers", !settings.headers.is_empty()),
        ("proxy", settings.proxy.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, given)| given.then_some(name))
    .collect()
}
