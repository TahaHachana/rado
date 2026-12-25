//! Saving what an address leads to, instead of showing it in a page.

use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::cdp::{browser as cdp_browser, fetch, io, network, page as cdp_page};
use crate::context::BrowserContext;
use crate::error::{Error, ErrorKind, Result};
use crate::files::Download;
use crate::page::Page;

/// What a server answered with when it was asked for a file.
#[derive(Debug)]
pub struct Answer {
    /// Where the answer came from, after redirects.
    pub url: String,
    /// The HTTP status.
    pub status: u16,
    /// The file, which is on its way. Nothing for an answer that is an error or has no body.
    pub download: Option<Download>,
}

/// What a server answered with when it was asked for a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// The HTTP status, after redirects.
    pub status: u16,
    /// The start of the text, up to the limit.
    pub body: Vec<u8>,
}

impl Page {
    /// Reads what is at `url`, at most `limit` bytes of it, without opening it in a page. It is
    /// asked for with the browser's proxy, and without cookies.
    pub async fn read_url(&self, url: &str, limit: usize) -> Result<Text> {
        let session = &self.inner.session;
        let load = network::LoadNetworkResourceParams {
            frame_id: Some(self.main_frame().id().to_owned()),
            url: url.to_owned(),
            options: network::LoadNetworkResourceOptions {
                disable_cache: false,
                include_credentials: false,
            },
        };
        let resource = session.send(&load).await?.resource;
        let Some(status) = resource.http_status_code else {
            let reason = resource.net_error_name.unwrap_or_default();
            return Err(failed(url, &reason));
        };
        let mut body = Vec::new();
        if let Some(handle) = resource.stream {
            while body.len() < limit {
                let read = io::ReadParams {
                    handle: handle.clone(),
                    ..Default::default()
                };
                let part = session.send(&read).await?;
                match part.base64_encoded {
                    Some(true) => body.extend(crate::page::decode_base64(&part.data)?),
                    _ => body.extend(part.data.into_bytes()),
                }
                if part.eof {
                    break;
                }
            }
            let _ = session.send(&io::CloseParams { handle }).await;
        }
        body.truncate(limit);
        Ok(Text {
            status: status as u16,
            body,
        })
    }
}

impl BrowserContext {
    /// Downloads `url` as if a link to it was followed from the page `referrer`, with the cookies
    /// of this context. It is saved whatever it is, and no script in it runs. An error if the file
    /// does not begin within `timeout`.
    pub async fn download(
        &self,
        url: &str,
        referrer: Option<&str>,
        timeout: Duration,
    ) -> Result<Answer> {
        let page = self.new_page().await?;
        let answer = tokio::time::timeout(timeout, ask(&page, url, referrer, timeout)).await;
        // The file comes without it too.
        let _ = page.close().await;
        answer.unwrap_or_else(|_| {
            let waited = timeout.as_millis();
            Err(ErrorKind::WaitTimeout {
                condition: "file".into(),
                timeout,
                last_evaluated_value: None,
                message: format!("{url} did not answer within {waited} ms"),
            }
            .into())
        })
    }

    /// Whether files that pages start to download go to this context. Those of a person's own
    /// browser are left alone.
    pub fn takes_downloads(&self) -> bool {
        !self.inner.adopted || self.browser().inner.owns_process
    }

    /// Says where files go that begin to arrive from now on: here, or where the person has them.
    async fn redirect(&self, here: bool) -> Result<()> {
        use cdp_browser::SetDownloadBehaviorParamsBehavior as Behavior;
        let folder = self.inner.download_dir.to_string_lossy().into_owned();
        let params = cdp_browser::SetDownloadBehaviorParams {
            behavior: match here {
                true => Behavior::AllowAndName,
                false => Behavior::Default,
            },
            browser_context_id: Some(self.id().to_owned()),
            download_path: here.then_some(folder),
            events_enabled: Some(true),
        };
        self.browser().browser_session().send(&params).await?;
        Ok(())
    }
}

async fn ask(page: &Page, url: &str, referrer: Option<&str>, timeout: Duration) -> Result<Answer> {
    let session = page.inner.session.clone();
    let (sender, mut answers) = mpsc::unbounded_channel();
    page.inner.network.lock().unwrap().answers = Some(sender);
    // What a site keeps in the browser is not what its server has.
    let bypass = network::SetBypassServiceWorkerParams { bypass: true };
    session.send(&bypass).await?;
    let patterns = vec![fetch::RequestPattern {
        url_pattern: Some("*".into()),
        resource_type: Some(network::ResourceType::Document),
        request_stage: Some(fetch::RequestStage::Response),
    }];
    let enable = fetch::EnableParams {
        patterns: Some(patterns),
        handle_auth_requests: None,
    };
    session.send(&enable).await?;
    let navigate = cdp_page::NavigateParams {
        url: url.to_owned(),
        referrer: referrer.map(str::to_owned),
        ..Default::default()
    };
    let navigate = session.send(&navigate);
    tokio::pin!(navigate);
    let mut is_done = false;
    loop {
        let answer = tokio::select! {
            biased;
            answer = answers.recv() => answer.ok_or_else(|| page.closed_error())?,
            done = &mut navigate, if !is_done => {
                is_done = true;
                match done?.error_text.filter(|error| !error.is_empty()) {
                    Some(error) => return Err(failed(url, &error)),
                    None => continue,
                }
            }
        };
        let Some(status) = answer.response_status_code else {
            let reason = serde_json::to_value(answer.response_error_reason).unwrap_or_default();
            return Err(failed(url, reason.as_str().unwrap_or("Failed")));
        };
        let request_id = answer.request_id;
        let mut headers = answer.response_headers.unwrap_or_default();
        let is = |header: &fetch::HeaderEntry, name| header.name.eq_ignore_ascii_case(name);
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && headers.iter().any(|header| is(header, "location"))
        {
            let go_on = fetch::ContinueResponseParams {
                request_id,
                response_code: None,
                response_phrase: None,
                response_headers: None,
                binary_response_headers: None,
            };
            session.send(&go_on).await?;
            continue;
        }
        let mut answer = Answer {
            url: answer.request.url,
            status: u16::try_from(status).unwrap_or_default(),
            download: None,
        };
        if !matches!(status, 200..=203 | 206) {
            return Ok(answer);
        }
        // This makes Chrome save what it would show otherwise. The name stays the server's.
        let at = headers
            .iter()
            .position(|header| is(header, "content-disposition"));
        let given = at.map(|at| headers.remove(at).value).unwrap_or_default();
        let value = match given.split_once(';') {
            Some((_, name)) => format!("attachment;{name}"),
            None => "attachment".into(),
        };
        headers.push(fetch::HeaderEntry {
            name: "Content-Disposition".into(),
            value,
        });
        let save = fetch::ContinueResponseParams {
            request_id,
            response_code: Some(status),
            response_phrase: None,
            response_headers: Some(headers),
            binary_response_headers: None,
        };
        let context = page.context();
        let begins = page.wait_for_download(Some(timeout));
        let redirects = !context.takes_downloads();
        if redirects {
            context.redirect(true).await?;
        }
        let begun = match session.send(&save).await {
            Ok(_) => begins.await,
            Err(e) => Err(e),
        };
        if redirects {
            // Where a file goes is settled by its first news.
            if let Ok(download) = &begun {
                let _ = download.news(Instant::now() + timeout).await;
            }
            context.redirect(false).await?;
        }
        answer.download = Some(begun?);
        return Ok(answer);
    }
}

fn failed(url: &str, error: &str) -> Error {
    ErrorKind::Navigation {
        url: url.to_owned(),
        error_code: error.to_owned(),
        page_url: String::new(),
        message: format!("{url} could not be opened: {error}"),
    }
    .into()
}
