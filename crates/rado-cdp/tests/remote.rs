//! Files that are saved from an address. Run with `--features integration`.
#![cfg(feature = "integration")]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rado_cdp::{BrowserContext, ErrorKind, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SOON: Duration = Duration::from_secs(5);

/// Serves raw answers by path. The connection closes after an answer, or stays open after one for
/// a path with `/open`. `/asked` answers with the request.
async fn raw(routes: Vec<(&'static str, Vec<u8>)>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let n = socket.read(&mut request).await.unwrap_or_default();
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                let answer = match path.as_str() {
                    "/asked" => {
                        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n";
                        format!("{head}{request}").into_bytes()
                    }
                    path => {
                        let found = routes.iter().find(|(p, _)| *p == path);
                        let none = || b"HTTP/1.1 404 No\r\n\r\ngone".to_vec();
                        found.map_or_else(none, |(_, answer)| answer.clone())
                    }
                };
                let _ = socket.write_all(&answer).await;
                if path.contains("/open") {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                }
            });
        }
    });
    base
}

fn answer(headers: &str, body: &[u8]) -> Vec<u8> {
    let mut answer = format!("HTTP/1.1 200 OK\r\n{headers}\r\n").into_bytes();
    answer.extend(body);
    answer
}

/// Asks for a file, and gives what was saved and the name for it.
async fn saved(
    context: &BrowserContext,
    url: &str,
    referrer: Option<&str>,
) -> Result<(Vec<u8>, String)> {
    let answer = context.download(url, referrer, SOON).await?;
    assert_eq!(answer.status, 200);
    let download = answer.download.expect("there is a file");
    while download.grows(SOON).await? {}
    let bytes = std::fs::read(download.path().await?).unwrap();
    Ok((bytes, download.suggested_filename().to_owned()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_saved_whatever_it_is() -> Result<()> {
    let bytes: Vec<u8> = (0..3_000_000_u32)
        .map(|i| (i.wrapping_mul(31) >> 3) as u8)
        .collect();
    let sized = |kind: &str, body: &[u8]| {
        let length = body.len();
        answer(
            &format!("Content-Type: {kind}\r\nContent-Length: {length}\r\n"),
            body,
        )
    };
    let page = b"<script>location = '/gone'</script>";
    let named = "text/csv\r\nContent-Disposition: inline; filename=\"all rows.csv\"";
    let moved = b"HTTP/1.1 302 Moved\r\nLocation: /page\r\nContent-Length: 0\r\n\r\n";
    let base = raw(vec![
        ("/any", sized("application/octet-stream", &bytes)),
        ("/picture", sized("image/png", &bytes[..5000])),
        ("/paper", sized("application/pdf", b"%PDF-1.4 not really")),
        ("/page", sized("text/html", page)),
        ("/setup.exe", sized("application/x-msdownload", b"MZ")),
        ("/named", sized(named, b"a,b")),
        ("/empty", sized("text/plain", b"")),
        ("/moved", moved.to_vec()),
        ("/", sized("text/html", b"<p>here")),
    ])
    .await;
    let context = common::context().await?;
    let site = context.new_page().await?;
    site.goto(&base).await?;
    site.evaluate::<String>("document.cookie = 'member=ann'")
        .await?;
    let files: [(&str, &[u8], &str); 8] = [
        ("/any", &bytes, "any"),
        ("/picture", &bytes[..5000], "picture.png"),
        ("/paper", b"%PDF-1.4 not really", "paper.pdf"),
        ("/page", page, "page.html"),
        ("/setup.exe", b"MZ", "setup.exe"),
        ("/named", b"a,b", "all rows.csv"),
        ("/empty", b"", "empty.txt"),
        ("/moved", page, "page.html"),
    ];
    for (path, body, name) in files {
        let (saved, given) = saved(&context, &format!("{base}{path}"), None).await?;
        assert!(saved == body, "{path}");
        assert_eq!(given, name);
    }
    let referrer = format!("{base}/list");
    let (asked, _) = saved(&context, &format!("{base}/asked"), Some(&referrer)).await?;
    let asked = String::from_utf8(asked).unwrap();
    assert!(asked.contains("member=ann"), "{asked}");
    assert!(asked.contains(&format!("Referer: {referrer}")), "{asked}");
    // The page it was asked from is where it was, and no tab is left.
    assert_eq!(site.url(), format!("{base}/"));
    assert_eq!(context.pages().len(), 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_does_not_come_whole_is_told() -> Result<()> {
    let zip = "Content-Type: application/zip\r\n";
    let base = raw(vec![
        (
            "/open",
            answer(&format!("{zip}Content-Length: 100\r\n"), b"start"),
        ),
        (
            "/short",
            answer(&format!("{zip}Content-Length: 100\r\n"), b"start"),
        ),
        (
            "/cut",
            answer(
                &format!("{zip}Transfer-Encoding: chunked\r\n"),
                b"5\r\nstart\r\n",
            ),
        ),
    ])
    .await;
    let context = common::context().await?;
    let gone = context
        .download(&format!("{base}/gone"), None, SOON)
        .await?;
    assert_eq!(gone.status, 404);
    assert!(gone.download.is_none());
    // One that nobody listens at any more, and one that Chrome does not ask.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    for port in [port, 1] {
        let url = format!("http://127.0.0.1:{port}/");
        let error = context.download(&url, None, SOON).await.unwrap_err();
        let kind = error.kind();
        assert!(matches!(kind, ErrorKind::Navigation { .. }), "{error}");
    }
    for path in ["/open", "/short", "/cut"] {
        let answer = context
            .download(&format!("{base}{path}"), None, SOON)
            .await?;
        let download = answer.download.unwrap();
        let ended = loop {
            match download.grows(Duration::from_secs(1)).await {
                Ok(true) => {}
                other => break other,
            }
        };
        assert!(ended.is_err(), "{path}");
        download.cancel().await?;
    }
    assert!(context.pages().is_empty());
    Ok(())
}

/// Such a tab is gone before anybody can ask for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_opens_a_tab_belongs_to_the_context() -> Result<()> {
    let kind = "Content-Type: text/csv\r\nContent-Disposition: attachment; filename=a.csv";
    let base = raw(vec![
        (
            "/",
            answer(
                "Content-Type: text/html\r\n",
                b"<a href=/file target=_blank>get</a>",
            ),
        ),
        (
            "/file",
            answer(&format!("{kind}\r\nContent-Length: 3\r\n"), b"a,b"),
        ),
    ])
    .await;
    let context = common::context().await?;
    let page = context.new_page().await?;
    page.goto(&base).await?;
    page.evaluate::<()>("void (window.clicks = 0, onclick = () => { clicks++; })")
        .await?;
    let tabs = Arc::new(AtomicUsize::new(0));
    let count = tabs.clone();
    context.on_page(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    for i in 1..=5 {
        let begins = context.wait_for_download(SOON);
        page.locator("a").click().await?;
        let download = match begins.await {
            Ok(download) => download,
            // It failed once on a slow computer, for a reason that is not known.
            Err(e) => {
                let clicks: usize = page.evaluate("clicks").await?;
                let tabs = tabs.load(Ordering::SeqCst);
                panic!("{e}: file {i}, after {clicks} clicks and {tabs} tabs");
            }
        };
        while download.grows(SOON).await? {}
        assert_eq!(std::fs::read(download.path().await?).unwrap(), b"a,b");
        assert_eq!(download.suggested_filename(), "a.csv");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn texts_are_read_beside_a_page_that_moves_on() -> Result<()> {
    let text = "Content-Type: text/plain\r\n";
    let long = vec![b'x'; 700_000];
    let base = raw(vec![
        ("/", answer("Content-Type: text/html\r\n", b"<p>page")),
        ("/a", answer(text, b"a\xffb")),
        ("/long", answer(text, &long)),
        (
            "/moved",
            b"HTTP/1.1 302 No\r\nLocation: /a\r\nContent-Length: 0\r\n\r\n".to_vec(),
        ),
        (
            "/none",
            b"HTTP/1.1 404 No\r\nContent-Length: 4\r\n\r\ngone".to_vec(),
        ),
    ])
    .await;
    let page = common::page().await?;
    let read = async |path: &str| page.read_url(&format!("{base}{path}"), 500_000).await;
    assert_eq!(read("/a").await?.body, b"a\xffb");
    assert_eq!(read("/moved").await?, read("/a").await?);
    assert_eq!(read("/none").await?.status, 404);
    assert_eq!(read("/long").await?.body.len(), 500_000);
    assert!(page.read_url("http://127.0.0.1:1/", 9).await.is_err());
    for _ in 0..10 {
        let url = format!("{base}/long");
        let (text, opened) = tokio::join!(page.read_url(&url, 9), page.goto(&base));
        opened?;
        assert_eq!(text?.body.len(), 9);
    }
    Ok(())
}
