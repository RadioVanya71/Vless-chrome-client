pub async fn verify_chrome_route(profile: &str) {
    let target = std::env::var("VLESS_BROWSER_TARGET").unwrap();
    assert!(loads_marker(profile, &target, true).await);
}

pub async fn verify_browser_isolation() {
    // This address is also directly reachable. A browser without proxy
    // arguments must load it. The disconnected VPN profile must not.
    let target = std::env::var("VLESS_BROWSER_TARGET")
        .unwrap()
        .replace("browser.vless.test", "127.0.0.1");
    assert!(loads_marker("ordinary-browser", &target, false).await);
    assert!(!loads_marker("disconnected-browser", &target, true).await);
}

async fn loads_marker(profile: &str, target: &str, proxied: bool) -> bool {
    use crate::{chrome, model::Settings};
    use std::{path::PathBuf, time::Duration};

    let folder = PathBuf::from(std::env::var_os("VLESS_TEST_CA").unwrap())
        .parent()
        .unwrap()
        .join(profile);
    let mut args = chrome::args(&folder);
    args.retain(|arg| arg != "chrome://newtab/" && arg != "--new-window");
    if !proxied {
        args.retain(|arg| !arg.starts_with("--proxy-"));
    }
    let browser = chrome::discover(&Settings::default()).expect("Google Chrome on Windows runner");
    let output = tokio::time::timeout(
        Duration::from_secs(45),
        tokio::process::Command::new(browser)
            .args(args)
            .args(["--headless", "--dump-dom", target])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("Chrome timed out")
    .unwrap();
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout).contains("vless-browser-route-verified")
}
