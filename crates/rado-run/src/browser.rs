//! Opens the browser a bot runs in, with the bot's settings (BOT-8).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rado_bot::ResourceType;
use rado_cdp::page::glob_matches;
use rado_cdp::{
    Browser, BrowserContext, ConnectOptions, ContextOptions, LaunchOptions, Page, Route, Viewport,
};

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
}

/// A page to run a bot in, and the browser it is in.
#[derive(Debug)]
pub struct Session {
    browser: Browser,
    // Its pages go when it is dropped.
    context: BrowserContext,
    page: Page,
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
            ..Default::default()
        };

        let mut ignored_settings = Vec::new();
        let browser = match &options.connect {
            Some(address) => {
                ignored_settings = not_for_joined(plan);
                let connect = ConnectOptions {
                    // It is running already, so it answers soon or not at all.
                    timeout: Duration::from_secs(5),
                    ..Default::default()
                };
                rado_cdp::connect(address, connect).await?
            }
            None => {
                let proxy = settings.proxy.iter();
                let launch = LaunchOptions {
                    headless: !options.headed,
                    user_data_dir: options.profile.clone(),
                    args: proxy
                        .map(|proxy| format!("--proxy-server={proxy}"))
                        .collect(),
                    ..Default::default()
                };
                rado_cdp::launch(launch).await?
            }
        };
        let opened = async {
            let context = if options.connect.is_some() || options.profile.is_some() {
                browser.default_context(context_options).await?
            } else {
                browser.new_context(context_options).await?
            };
            let page = context.new_page().await?;
            prepare(plan, &page).await?;
            Ok::<_, rado_cdp::Error>((context, page))
        };
        match opened.await {
            Ok((context, page)) => Ok(Self {
                browser,
                context,
                page,
                ignored_settings,
            }),
            Err(e) => {
                let _ = browser.disconnect().await;
                Err(e.into())
            }
        }
    }

    /// The page to run in.
    pub fn page(&self) -> &Page {
        &self.page
    }

    /// Closes the browser, or only the tabs that rado opened in one that was joined (RUN-5).
    pub async fn close(self) {
        self.context.close_opened().await;
        let _ = self.browser.disconnect().await;
    }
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
