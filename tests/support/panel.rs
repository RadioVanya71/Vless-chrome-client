//! Test-only Windows client for a loopback CA. The release executable keeps its
//! normal root store. The packaged native host connects to the same worker API.
use crate::{
    config, failover,
    model::{Settings, State},
    native,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

pub(crate) static CA: OnceLock<reqwest::Certificate> = OnceLock::new();

#[tokio::test]
#[ignore = "requires scripts/e2e.py --chrome-panel on a Windows runner"]
async fn chrome_with_local_ca() {
    let path = |name| PathBuf::from(std::env::var_os(name).unwrap());
    let home = path("VLESS_PANEL_HOME");
    let dir = home.join("VlessChromeClient");
    std::fs::create_dir_all(&dir).unwrap();
    // Hold the single-instance lock even when the test hides the native session.
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("instance.lock"))
        .unwrap();
    fs2::FileExt::try_lock_exclusive(&lock).unwrap();
    let cert = std::fs::read(path("VLESS_BROWSER_CA")).unwrap();
    let ca = CA.get_or_init(|| reqwest::Certificate::from_pem(&cert).unwrap());
    let mut profile = config::load(&dir).unwrap();
    profile.settings = Settings {
        test_ca: Some(ca.clone()),
        chrome_path: std::env::var("VLESS_PANEL_BROWSER").unwrap(),
        probe_url: std::env::var("VLESS_BROWSER_TARGET")
            .unwrap()
            .replace("browser.vless.test", "127.0.0.1")
            .replace("/browser-check", "/generate_204"),
        auto_updates: false,
        interval_secs: 60,
        ..Settings::default()
    };
    let mut initial = State::new(profile);
    initial.background = true;
    let state = Arc::new(Mutex::new(initial));
    let (tx, rx) = tokio::sync::mpsc::channel(64);
    let native = tokio::spawn(native::windows::serve(dir.clone(), tx.clone()));
    let worker = tokio::spawn(failover::run(state, rx, dir.clone(), path("XRAY_BINARY")));
    tokio::time::timeout(Duration::from_secs(8), async {
        while !dir.join("native-session.dpapi").is_file() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let status = tokio::process::Command::new(path("VLESS_PANEL_PYTHON"))
        .args(["tests/chrome-panel.py", "--trusted-fixture"])
        .kill_on_drop(true)
        .status()
        .await
        .unwrap();
    tx.send(failover::Command::Shutdown).await.unwrap();
    worker.await.unwrap();
    native.await.unwrap().unwrap();
    drop(lock);
    assert!(status.success());
}
