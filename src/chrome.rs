use crate::{model::Settings, proxy::PORT};
use anyhow::{bail, ensure, Result};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
pub fn discover(s: &Settings) -> Option<PathBuf> {
    if !s.chrome_path.is_empty() {
        let p = PathBuf::from(&s.chrome_path);
        return p.is_file().then_some(p);
    }
    for key in ["LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)"] {
        if let Some(base) = std::env::var_os(key) {
            let p = PathBuf::from(base).join("Google/Chrome/Application/chrome.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    #[cfg(windows)]
    for hive in ["HKCU", "HKLM"] {
        use std::os::windows::process::CommandExt;
        if let Ok(o) = Command::new("reg.exe")
            .args([
                "query",
                &format!(
                    "{hive}\\Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\chrome.exe"
                ),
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
    vec![
        format!("--user-data-dir={}", profile.display()),
        format!("--proxy-server=socks5://127.0.0.1:{PORT}"),
        "--proxy-bypass-list=<-loopback>".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
        "--disable-quic".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--new-window".into(),
        "chrome://version".into(),
    ]
}
pub fn launch(s: &Settings, dir: &Path) -> Result<()> {
    ensure!(cfg!(windows), "Запуск Chrome реализован для Windows");
    let Some(path) = discover(s) else {
        bail!("Chrome не найден; укажите путь");
    };
    let profile = dir.join("chrome-profile");
    std::fs::create_dir_all(&profile)?;
    Command::new(path)
        .args(args(&profile))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| anyhow::anyhow!("Chrome не запущен"))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_direct_fallback() {
        let a = args(Path::new("profile"));
        assert!(a.iter().any(|s| s == "--proxy-bypass-list=<-loopback>"));
        assert!(a
            .iter()
            .any(|s| s == "--webrtc-ip-handling-policy=disable_non_proxied_udp"));
        assert!(a.iter().any(|s| s.starts_with("--user-data-dir=")));
        assert!(!a.iter().any(|s| s.contains("direct://")));
    }
}
