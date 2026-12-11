pub async fn verify_chrome_route(profile: &str) {
    use crate::{chrome, model::Settings};
    use std::{path::PathBuf, time::Duration};

    let target = std::env::var("VLESS_BROWSER_TARGET").unwrap();
    let folder = PathBuf::from(std::env::var_os("VLESS_TEST_CA").unwrap())
        .parent()
        .unwrap()
        .join(profile);
    let mut args = chrome::args(&folder);
    args.retain(|arg| arg != "chrome://version" && arg != "--new-window");
    let browser = chrome::discover(&Settings::default()).expect("Google Chrome on Windows runner");
    let output = tokio::time::timeout(
        Duration::from_secs(45),
        tokio::process::Command::new(browser)
            .args(args)
            .args(["--headless", "--dump-dom", &target])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("Chrome timed out")
    .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("vless-browser-route-verified"));
}
