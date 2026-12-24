//! Who can reach the editor's server (SAF-4). Without a bot, it opens no Chrome.

use std::path::PathBuf;
use std::time::Duration;

use rado_editor::Editor;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const IDLE: Duration = Duration::from_secs(60);

/// Serves an editor for a bot that does not exist. Returns its port and token.
async fn serve() -> (u16, String) {
    let editor = Editor::new(PathBuf::from("/no/such/bot.json"), None)
        .await
        .unwrap();
    let address = editor.address();
    let (port, token) = address
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.split_once("/#"))
        .unwrap();
    let served = (port.parse().unwrap(), token.to_owned());
    tokio::spawn(async move {
        let browser = Default::default();
        editor
            .serve(
                &std::env::temp_dir(),
                &browser,
                IDLE,
                std::future::pending(),
            )
            .await
    });
    served
}

/// Sends a request with these headers, and returns the first part of the answer.
async fn get(port: u16, path: &str, headers: &[(&str, &str)]) -> String {
    let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let headers = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"));
    let request = format!("GET {path} HTTP/1.1\r\n{}\r\n", headers.collect::<String>());
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut answer = vec![0; 16_384];
    let read = tokio::time::timeout(Duration::from_secs(10), socket.read(&mut answer));
    let length = read.await.unwrap().unwrap();
    String::from_utf8_lossy(&answer[..length]).into_owned()
}

fn status(answer: &str) -> &str {
    answer.split(' ').nth(1).unwrap_or(answer)
}

#[tokio::test]
async fn saf_4_the_token_and_the_right_address_are_required() {
    let (port, token) = serve().await;
    let (_, other_token) = serve().await;
    assert_ne!(token, other_token);
    assert_eq!(token.len(), 32);
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://{host}");
    let upgrade = [
        ("Connection", "Upgrade"),
        ("Upgrade", "websocket"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    let protocol = |token: &str| format!("rado, {token}");
    let right = protocol(&token);
    for (host, origin, protocol, expected) in [
        (&host[..], Some(&origin[..]), Some(&right[..]), "101"),
        // Programs on this computer have no origin.
        (&host, None, Some(&right), "101"),
        (&host, Some(&origin), None, "403"),
        (&host, Some(&origin), Some("rado"), "403"),
        (&host, Some(&origin), Some("rado, "), "403"),
        (&host, Some(&origin), Some(&protocol(&other_token)), "403"),
        (&host, Some(&origin), Some(&protocol(&token[1..])), "403"),
        (&host, Some("https://evil.example"), Some(&right), "403"),
        (&host, Some("null"), Some(&right), "403"),
        (&host, Some("http://127.0.0.1"), Some(&right), "403"),
        (&format!("evil.example:{port}"), None, Some(&right), "403"),
        (&format!("localhost:{port}"), None, Some(&right), "403"),
    ] {
        let mut headers = upgrade.to_vec();
        headers.push(("Host", host));
        headers.extend(origin.map(|origin| ("Origin", origin)));
        headers.extend(protocol.map(|protocol| ("Sec-WebSocket-Protocol", protocol)));
        let answer = get(port, "/socket", &headers).await;
        assert_eq!(status(&answer), expected, "{host} {origin:?} {protocol:?}");
        // It is not repeated, where something might write it down.
        assert!(!answer.contains(&token));
    }

    // The page's files are for everybody who asks for the right host.
    let page = get(port, "/", &[("Host", &host)]).await;
    assert_eq!(status(&page), "200");
    let page = page.to_lowercase();
    for header in [
        "content-security-policy: default-src 'none'; script-src 'self';",
        "x-content-type-options: nosniff",
        "referrer-policy: no-referrer",
    ] {
        assert!(page.contains(header), "{header}\n{page}");
    }
    assert!(!page.contains(&token));
    let (evil, elsewhere) = ([("Host", "evil.example")], [("Host", &host[..])]);
    assert_eq!(status(&get(port, "/", &evil).await), "403");
    assert_eq!(status(&get(port, "/", &[]).await), "403");
    for path in ["/bot.json", "/../Cargo.toml", "//etc/passwd"] {
        assert_eq!(status(&get(port, path, &elsewhere).await), "404", "{path}");
    }
}

#[tokio::test]
async fn saf_4_only_this_computer_can_connect() {
    let (port, _) = serve().await;
    // Another address of this computer than the one it listens on.
    let addresses: Vec<_> = tokio::net::lookup_host(("::1", port))
        .await
        .unwrap()
        .collect();
    assert!(TcpStream::connect(&addresses[..]).await.is_err());
    #[cfg(target_os = "linux")]
    assert!(TcpStream::connect(("127.0.0.2", port)).await.is_err());
}

#[test]
fn edt_10_the_page_asks_nobody_else_for_anything() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/page");
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for address in text.split("://").skip(1) {
            let ours = ["${location.host}", "example.com"];
            let known = ours.iter().any(|ours| address.starts_with(ours));
            assert!(known, "{}: {address:.40}", path.display());
        }
        // What comes from bots and sites is never read as HTML.
        for unsafe_way in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "eval(",
        ] {
            assert!(
                !text.contains(unsafe_way),
                "{}: {unsafe_way}",
                path.display()
            );
        }
    }
}
