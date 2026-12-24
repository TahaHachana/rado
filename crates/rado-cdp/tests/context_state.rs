//! HTTP credentials. Run with `--features integration`.
#![cfg(feature = "integration")]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rado_cdp::{Browser, BrowserContext, ContextOptions, HttpCredentials};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A server whose every page needs Basic credentials `user:pass`. Returns its origin and a
/// count of the requests for its page that it answered with `401`.
async fn serve_protected() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let refused = Arc::new(AtomicUsize::new(0));
    let count = refused.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let count = count.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                // base64("user:pass")
                let response = if request.contains("authorization: basic dxnlcjpwyxnz") {
                    let body = "<title>inside</title><p>welcome</p>";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else {
                    // Chrome may also ask for an icon, or open a connection and not use it.
                    if request.starts_with("get / ") {
                        count.fetch_add(1, Ordering::SeqCst);
                    }
                    let body = "<title>refused</title>";
                    format!(
                        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"test\"\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    (origin, refused)
}

async fn context_with(
    browser: &Browser,
    options: ContextOptions,
) -> rado_cdp::Result<BrowserContext> {
    browser.new_context(options).await
}

#[tokio::test(flavor = "multi_thread")]
async fn credentials_answer_the_servers_challenge() -> rado_cdp::Result<()> {
    let browser = common::browser().await?;
    let (origin, _) = serve_protected().await;
    let context = context_with(
        &browser,
        ContextOptions {
            http_credentials: Some(HttpCredentials::new("user", "pass")),
            ..Default::default()
        },
    )
    .await?;
    let page = context.new_page().await?;
    let response = page.goto(&format!("{origin}/")).await?.expect("a response");
    assert_eq!(response.status(), 200);
    assert_eq!(page.title().await?, "inside");
    context.close().await
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_credentials_are_tried_once_and_the_page_gets_the_401() -> rado_cdp::Result<()> {
    let browser = common::browser().await?;
    let (origin, refused) = serve_protected().await;
    let context = context_with(
        &browser,
        ContextOptions {
            http_credentials: Some(HttpCredentials::new("user", "wrong")),
            ..Default::default()
        },
    )
    .await?;
    let page = context.new_page().await?;
    let response = page.goto(&format!("{origin}/")).await?.expect("a response");
    assert_eq!(response.status(), 401);
    assert_eq!(page.title().await?, "refused");
    // The first try without credentials, and one with the wrong ones.
    assert_eq!(refused.load(Ordering::SeqCst), 2);
    context.close().await
}

#[tokio::test(flavor = "multi_thread")]
async fn credentials_for_another_origin_are_not_sent() -> rado_cdp::Result<()> {
    let browser = common::browser().await?;
    let (origin, refused) = serve_protected().await;
    let context = context_with(
        &browser,
        ContextOptions {
            http_credentials: Some(
                HttpCredentials::new("user", "pass").for_origin("http://elsewhere.test"),
            ),
            ..Default::default()
        },
    )
    .await?;
    let page = context.new_page().await?;
    let response = page.goto(&format!("{origin}/")).await?.expect("a response");
    assert_eq!(response.status(), 401);
    assert_eq!(refused.load(Ordering::SeqCst), 1);
    context.close().await
}

#[tokio::test(flavor = "multi_thread")]
async fn without_credentials_the_navigation_fails() -> rado_cdp::Result<()> {
    let page = common::page().await?;
    let (origin, _) = serve_protected().await;
    let error = page.goto(&format!("{origin}/")).await.unwrap_err();
    assert!(
        error.to_string().contains("ERR_INVALID_AUTH_CREDENTIALS"),
        "{error}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn credentials_and_routes_work_together() -> rado_cdp::Result<()> {
    let browser = common::browser().await?;
    let (origin, _) = serve_protected().await;
    let context = context_with(
        &browser,
        ContextOptions {
            http_credentials: Some(HttpCredentials::new("user", "pass").for_origin(&origin)),
            ..Default::default()
        },
    )
    .await?;
    let page = context.new_page().await?;
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = seen.clone();
    page.route("**/", move |_route| {
        let counter = counter.clone();
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    })
    .await?;
    page.goto(&format!("{origin}/")).await?;
    assert_eq!(page.title().await?, "inside");
    assert!(
        seen.load(Ordering::SeqCst) >= 1,
        "the route saw the request"
    );

    // With the route gone, interception goes back to credentials alone.
    page.unroute_all().await?;
    page.goto(&format!("{origin}/again")).await?;
    assert_eq!(page.title().await?, "inside");
    context.close().await
}
