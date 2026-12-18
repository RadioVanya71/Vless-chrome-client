use crate::{
    model::Settings,
    proxy::{Ports, PORT},
};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Browser {
    #[default]
    Chrome,
    Edge,
    Firefox,
    Brave,
    Chromium,
}

impl Browser {
    pub const ALL: [Self; 5] = [
        Self::Chrome,
        Self::Edge,
        Self::Firefox,
        Self::Brave,
        Self::Chromium,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Chrome => "Google Chrome",
            Self::Edge => "Microsoft Edge",
            Self::Firefox => "Mozilla Firefox",
            Self::Brave => "Brave",
            Self::Chromium => "Другой Chromium",
        }
    }

    fn location(self) -> &'static str {
        match self {
            Self::Chrome => "Google/Chrome/Application/chrome.exe",
            Self::Edge => "Microsoft/Edge/Application/msedge.exe",
            Self::Firefox => "Mozilla Firefox/firefox.exe",
            Self::Brave => "BraveSoftware/Brave-Browser/Application/brave.exe",
            Self::Chromium => "Chromium/Application/chrome.exe",
        }
    }

    fn profile(self) -> &'static str {
        match self {
            Self::Chrome => "chrome-profile",
            Self::Edge => "edge-profile",
            Self::Firefox => "firefox-profile",
            Self::Brave => "brave-profile",
            Self::Chromium => "chromium-profile",
        }
    }
}

pub fn discover(s: &Settings) -> Option<PathBuf> {
    if !s.chrome_path.is_empty() {
        let p = PathBuf::from(&s.chrome_path);
        return p.is_file().then_some(p);
    }
    for key in ["LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)"] {
        if let Some(base) = std::env::var_os(key) {
            let p = PathBuf::from(base).join(s.browser.location());
            if p.is_file() {
                return Some(p);
            }
        }
    }
    #[cfg(windows)]
    for hive in ["HKCU", "HKLM"] {
        use std::os::windows::process::CommandExt;
        let exe = Path::new(s.browser.location()).file_name()?.to_str()?;
        let reg = PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/reg.exe");
        if let Ok(o) = Command::new(reg)
            .args([
                "query",
                &format!("{hive}\\Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe}"),
                "/ve",
            ])
            .creation_flags(0x08000000)
            .output()
        {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                if let Some((_, v)) = line.split_once("REG_SZ") {
                    let p = PathBuf::from(v.trim().trim_matches('"'));
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}
pub fn args(profile: &Path) -> Vec<String> {
    chromium_args(profile, PORT)
}

fn chromium_args(profile: &Path, port: u16) -> Vec<String> {
    // Chromium sends the destination name in SOCKS5 CONNECT. Do not override
    // its global resolver or suppress Chrome's startup security warnings.
    vec![
        format!("--user-data-dir={}", profile.display()),
        format!("--proxy-server=socks5://127.0.0.1:{port}"),
        "--proxy-bypass-list=<-loopback>".into(),
        "--webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
        "--disable-quic".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--new-window".into(),
        "chrome://newtab/".into(),
    ]
}
fn firefox_prefs(port: u16) -> String {
    format!(
        r#"user_pref("network.proxy.type", 1);
user_pref("network.proxy.socks", "127.0.0.1");
user_pref("network.proxy.socks_port", {port});
user_pref("network.proxy.socks_version", 5);
user_pref("network.proxy.socks_remote_dns", true);
user_pref("network.proxy.no_proxies_on", "");
user_pref("network.proxy.allow_hijacking_localhost", true);
user_pref("network.proxy.failover_direct", false);
user_pref("network.trr.mode", 5);
user_pref("network.dns.disablePrefetch", true);
user_pref("network.prefetch-next", false);
user_pref("network.http.http3.enable", false);
user_pref("media.peerconnection.enabled", false);
"#
    )
}

pub fn launch(s: &Settings, dir: &Path, ports: Ports) -> Result<()> {
    ensure!(cfg!(windows), "Запуск браузера доступен в Windows");
    let Some(path) = discover(s) else {
        bail!("Браузер не найден, укажите путь к EXE");
    };
    let profile = dir.join(s.browser.profile());
    std::fs::create_dir_all(&profile)?;
    let mut command = Command::new(path);
    if s.browser == Browser::Firefox {
        std::fs::write(profile.join("user.js"), firefox_prefs(ports.socks))?;
        command
            .args(["-no-remote", "-profile"])
            .arg(&profile)
            .arg("about:blank");
    } else {
        command.args(chromium_args(&profile, ports.socks));
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| anyhow::anyhow!("Браузер не запущен"))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_direct_fallback() {
        let a = args(Path::new("profile"));
        assert!(a
            .iter()
            .any(|s| s == "--proxy-server=socks5://127.0.0.1:10808"));
        assert!(!a.iter().any(|s| s.starts_with("--host-resolver-rules")
            || s.starts_with("--test-type")
            || s.starts_with("--disable-infobars")));
        assert!(a.iter().any(|s| s == "--disable-quic"));
        assert!(a.iter().any(|s| s == "--proxy-bypass-list=<-loopback>"));
        assert!(a
            .iter()
            .any(|s| s == "--webrtc-ip-handling-policy=disable_non_proxied_udp"));
        assert!(a.iter().any(|s| s.starts_with("--user-data-dir=")));
        assert!(!a.iter().any(|s| s.contains("direct://")));
    }
}

fn install_page(id: Option<&str>) -> String {
    id.map_or_else(
        || "chrome://extensions/".into(),
        |id| format!("https://chromewebstore.google.com/detail/{id}"),
    )
}

// Keep Chrome's unpacked folder independent of the versioned download.
// Only ship the known extension assets. No browser profile files are touched.
const EXTENSION_FILES: &[(&str, &[u8])] = &[
    ("popup.css", include_bytes!("../extension/popup.css")),
    ("popup.js", include_bytes!("../extension/popup.js")),
    ("popup.html", include_bytes!("../extension/popup.html")),
    (
        "background.js",
        include_bytes!("../extension/background.js"),
    ),
    ("icon16.png", include_bytes!("../extension/icon16.png")),
    ("icon32.png", include_bytes!("../extension/icon32.png")),
    ("icon48.png", include_bytes!("../extension/icon48.png")),
    ("icon128.png", include_bytes!("../extension/icon128.png")),
    (
        "manifest.json",
        include_bytes!("../extension/manifest.json"),
    ),
];

fn write_changed(path: &Path, contents: &[u8]) -> Result<()> {
    if std::fs::read(path).is_ok_and(|bytes| bytes == contents) {
        return Ok(());
    }
    let temp = path.with_file_name(format!(".{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&temp, contents)?;
    if let Err(error) = crate::config::atomic_replace(&temp, path) {
        let _ = std::fs::remove_file(temp);
        return Err(error);
    }
    Ok(())
}

fn prepare_extension(dir: &Path) -> Result<PathBuf> {
    let folder = dir.join("chrome-extension");
    std::fs::create_dir_all(&folder)?;
    for (name, bytes) in EXTENSION_FILES {
        write_changed(&folder.join(name), bytes)?;
    }
    Ok(folder)
}

fn bridge_path(dir: &Path) -> PathBuf {
    dir.join(format!("{}.json", crate::native::HOST))
}

fn write_bridge(root: &Path, dir: &Path) -> Result<PathBuf> {
    let path = root.join("vless-native-host.exe");
    ensure!(
        path.is_file(),
        "Распакуйте архив целиком. Рядом с клиентом нужен vless-native-host.exe."
    );
    let dest = bridge_path(dir);
    let manifest = serde_json::json!({
        "name":crate::native::HOST, "type":"stdio", "path":path,
        "description":"Onyx VPN",
        "allowed_origins":[crate::native::extension_origin()]
    });
    write_changed(&dest, &serde_json::to_vec_pretty(&manifest)?)?;
    Ok(dest)
}

fn client_root() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Папка приложения недоступна"))?
        .to_owned())
}

// A portable update may move the host. Refresh only a previously registered
// manifest and never recreate a registration removed by the user.
pub fn refresh_main(dir: &Path) -> Result<bool> {
    if bridge_path(dir).is_file() {
        write_bridge(&client_root()?, dir)?;
        if crate::native::store_id().is_none()
            && dir.join("chrome-extension/manifest.json").is_file()
        {
            let manifest = dir.join("chrome-extension/manifest.json");
            let bundled = include_bytes!("../extension/manifest.json");
            let changed = std::fs::read(manifest)?.as_slice() != bundled;
            prepare_extension(dir)?;
            return Ok(changed);
        }
    }
    Ok(false)
}

pub(crate) fn open_extensions() -> Result<()> {
    let chrome =
        discover(&Settings::default()).ok_or_else(|| anyhow::anyhow!("Google Chrome не найден"))?;
    let _browser = Command::new(chrome).arg(install_page(None)).spawn()?;
    Ok(())
}

pub(crate) fn setup_main() -> Result<Option<PathBuf>> {
    let chrome =
        discover(&Settings::default()).ok_or_else(|| anyhow::anyhow!("Google Chrome не найден"))?;
    let dir = crate::config::data_dir()?;
    let store = crate::native::store_id();
    let dest = write_bridge(&client_root()?, &dir)?;
    let folder = if store.is_none() {
        Some(prepare_extension(&dir).map_err(|_| {
            anyhow::anyhow!("Не удалось подготовить папку расширения. Проверьте права на запись.")
        })?)
    } else {
        None
    };
    register(&dest)?;
    Command::new(chrome)
        .arg(install_page(store))
        .spawn()
        .map_err(|_| anyhow::anyhow!("Не удалось открыть Google Chrome"))?;
    Ok(folder)
}

#[cfg(windows)]
fn register(dest: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let key = format!(
        r"HKCU\Software\Google\Chrome\NativeMessagingHosts\{}",
        crate::native::HOST
    );
    let system = std::env::var_os("SystemRoot")
        .ok_or_else(|| anyhow::anyhow!("Не найдена папка Windows"))?;
    let status = Command::new(PathBuf::from(system).join("System32/reg.exe"))
        .args(["add", &key, "/ve", "/t", "REG_SZ", "/d"])
        .arg(dest)
        .arg("/f")
        .creation_flags(0x08000000)
        .output()?
        .status;
    ensure!(
        status.success(),
        "Не удалось зарегистрировать расширение для текущего пользователя"
    );
    Ok(())
}

#[cfg(not(windows))]
fn register(_: &Path) -> Result<()> {
    bail!("Требуется Windows")
}

#[test]
fn setup_keeps_the_extension_when_the_client_moves() {
    let dir = std::env::temp_dir().join(format!("Chrome тест {}", uuid::Uuid::new_v4()));
    let app = dir.join("app");
    let new_app = dir.join("app2");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&new_app).unwrap();
    assert!(write_bridge(&app, &dir).is_err());
    let folder = prepare_extension(&dir).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    for entry in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("extension")).unwrap()
    {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file()
            && !entry.file_name().to_string_lossy().starts_with('.')
        {
            assert_eq!(
                std::fs::read(folder.join(entry.file_name())).unwrap(),
                std::fs::read(entry.path()).unwrap()
            );
        }
    }
    std::fs::remove_file(folder.join("background.js")).unwrap();
    for root in [&app, &new_app] {
        let host = root.join("vless-native-host.exe");
        std::fs::write(&host, []).unwrap();
        let file = write_bridge(root, &dir).unwrap();
        let m: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(m["path"], host.to_str().unwrap());
        assert_eq!(
            m["allowed_origins"],
            serde_json::json!([crate::native::extension_origin()])
        );
        assert_eq!(prepare_extension(&dir).unwrap(), folder);
        assert!(folder.join("background.js").is_file());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn use_the_store_only_when_a_published_id_is_configured() {
    assert_eq!(install_page(None), "chrome://extensions/");
    assert_eq!(
        install_page(Some("abcdefghijklmnopabcdefghijklmnop")),
        "https://chromewebstore.google.com/detail/abcdefghijklmnopabcdefghijklmnop"
    );
}
