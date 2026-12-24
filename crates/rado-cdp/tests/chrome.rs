//! Checks that the Chrome the browser tests rely on starts and renders a page.
#![cfg(feature = "integration")]

use std::process::Command;

#[test]
fn chrome_renders_a_page() {
    let chrome = std::env::var("RADO_CHROME").unwrap_or_else(|_| "google-chrome".into());
    let profile = std::env::temp_dir().join(format!("rado-smoke-{}", std::process::id()));
    let out = Command::new(chrome)
        // CI machines do not allow Chrome's sandbox. The page is a constant, so that is safe.
        .args(["--headless", "--no-sandbox", "--disable-gpu", "--dump-dom"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("data:text/html,<p id=x></p><script>x.textContent=6*7</script>")
        .output()
        .expect("Chrome should start; set RADO_CHROME to its path");
    let _ = std::fs::remove_dir_all(&profile);
    let dom = String::from_utf8_lossy(&out.stdout);
    assert!(
        dom.contains(">42</p>"),
        "{dom}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
