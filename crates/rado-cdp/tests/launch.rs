//! What a launch leaves behind. In a file of its own, since it looks at every profile this
//! process has made. Run with `--features integration`.
#![cfg(feature = "integration")]

/// The temporary profiles of this process.
fn profiles() -> Vec<std::path::PathBuf> {
    let mine = format!("rado-profile-{}-", std::process::id());
    std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&mine))
        .map(|e| e.path())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn saf_5_a_launch_uses_a_temporary_profile_and_removes_it() -> rado_cdp::Result<()> {
    assert!(profiles().is_empty());

    let browser = rado_cdp::launch(Default::default()).await?;
    let first = profiles();
    assert_eq!(first.len(), 1);
    browser.close().await?;
    assert!(profiles().is_empty(), "closing removes the profile");

    let browser = rado_cdp::launch(Default::default()).await?;
    let second = profiles();
    assert_eq!(second.len(), 1);
    assert_ne!(first, second, "each launch gets its own profile");
    drop(browser);
    // Dropping the last handle kills the browser. Tasks may hold the handle a moment longer.
    for _ in 0..100 {
        if profiles().is_empty() {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("dropping the browser removes the profile");
}
