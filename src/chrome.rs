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

/// Chrome always asks the user to confirm installation. Register the bridge
/// for this account before opening the store, without editing profile files.
pub(crate) fn setup_main() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let root = exe
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Папка приложения недоступна"))?;
    let manifest = native_manifest(root)?;
    let dest = crate::config::data_dir()?.join(format!("{}.json", crate::native::HOST));
    std::fs::write(&dest, serde_json::to_vec_pretty(&manifest)?)?;
    register(&dest)?;
    let chrome =
        discover(&Settings::default()).ok_or_else(|| anyhow::anyhow!("Google Chrome не найден"))?;
    Command::new(chrome)
        .arg(install_page(crate::native::store_id()))
        .spawn()
        .map_err(|_| anyhow::anyhow!("Не удалось открыть Google Chrome"))?;
    Ok(root.join("extension"))
}

fn native_manifest(root: &Path) -> Result<serde_json::Value> {
    let path = root.join("vless-native-host.exe");
    ensure!(
        path.is_file() && root.join("extension/manifest.json").is_file(),
        "Распакуйте всю папку приложения вместе с расширением"
    );
    Ok(serde_json::json!({
        "name": crate::native::HOST,
        "type":"stdio",
        "path":path,
        "description":"VLESS Chrome Client",
        "allowed_origins":[crate::native::extension_origin()]
    }))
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
fn setup_checks_companions_and_only_allows_the_bundled_extension() {
    let dir = std::env::temp_dir().join(format!("Chrome тест {}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("extension")).unwrap();
    assert!(native_manifest(&dir).is_err());
    let host = dir.join("vless-native-host.exe");
    std::fs::write(&host, []).unwrap();
    assert!(native_manifest(&dir).is_err());
    std::fs::write(dir.join("extension/manifest.json"), []).unwrap();
    let m = native_manifest(&dir).unwrap();
    assert_eq!(m["path"], host.to_str().unwrap());
    assert_eq!(
        m["allowed_origins"],
        serde_json::json!([crate::native::extension_origin()])
    );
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
