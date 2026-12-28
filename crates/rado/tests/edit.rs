//! `rado edit` as a command (EDT-1).
#![cfg(all(unix, feature = "integration"))]

#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

use std::process::Stdio;
use std::time::Duration;

use common::expect;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

async fn has_chrome(pid: u32) -> bool {
    let found = Command::new("pgrep")
        .args(["-f", &format!("rado-profile-{pid}-")])
        .stdout(Stdio::null())
        .status()
        .await;
    found.unwrap().success()
}

/// It ends when it is interrupted, or when its last tab is closed, and Chrome with it.
#[tokio::test(flavor = "multi_thread")]
async fn edt_1_the_command_ends_with_its_browser() {
    let file = std::env::temp_dir().join(format!("rado-edit-{}.json", std::process::id()));
    std::fs::write(&file, r#"{ "rado": 1, "name": "shop", "steps": [] }"#).unwrap();
    for interrupted in [true, false] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(["edit", "--no-open", "--headless", "--idle", "1"])
            .arg(&file)
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = child.id().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let line = lines.next_line().await.unwrap().unwrap();
        let address = line.strip_prefix("The editor is at ").unwrap();
        let tab = common::page().await.unwrap();
        tab.goto(address).await.unwrap();
        let window = tab.locator("#window");
        let window = expect(&window).with_timeout(Duration::from_secs(20));
        window
            .to_have_attribute("data-state", "open")
            .await
            .unwrap();
        assert!(has_chrome(pid).await);
        if interrupted {
            // The site's window can be closed, and opened again.
            let profile = format!("rado-profile-{pid}-");
            let kill = Command::new("pkill").args(["-f", &profile]).status();
            assert!(kill.await.unwrap().success());
            window.to_have_text("Chrome is closed").await.unwrap();
            tab.locator("#open-window").click().await.unwrap();
            window
                .to_have_attribute("data-state", "open")
                .await
                .unwrap();
            assert!(has_chrome(pid).await);
            let kill = Command::new("kill")
                .args(["-INT", &pid.to_string()])
                .status();
            assert!(kill.await.unwrap().success());
        } else {
            tab.close().await.unwrap();
        }
        let ended = tokio::time::timeout(Duration::from_secs(15), child.wait()).await;
        assert!(ended.expect("it ends").unwrap().success());
        assert!(!has_chrome(pid).await);
    }
    std::fs::remove_file(file).unwrap();
}

/// A bot that is not valid is reported like `rado check` does, and nothing is opened.
#[tokio::test]
async fn edt_1_a_broken_file_is_reported() {
    let file = std::env::temp_dir().join(format!("rado-edit-broken-{}.json", std::process::id()));
    std::fs::write(&file, r#"{ "rado": 1, "nam": "shop", "steps": [] }"#).unwrap();
    let edit = Command::new(env!("CARGO_BIN_EXE_rado"))
        .args(["edit", "--no-open", "--headless"])
        .arg(&file)
        .output();
    let out = edit.await.unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8(out.stderr).unwrap().contains("nam"));
    std::fs::remove_file(file).unwrap();
}
