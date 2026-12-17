//! Public releases only. The install button is available only after a successful
//! GitHub attestation check. The helper rehashes the locked ZIP before extraction.
use crate::failover::Shared;
use reqwest::{header, Client, Response, StatusCode, Url};
use ring::digest::{self, SHA256};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const REPO: &str = "https://api.github.com/repos/RadioVanya71/Vless-chrome-client";
const ARCHIVE: &str = "VLESS-Chrome-Client-Windows-x64.zip";
const MAX_ZIP: u64 = 256 * 1024 * 1024;
const BUNDLE: &str = "VLESS-Chrome-Client-Windows-x64.zip.sigstore.json";
const SIGNATURE: &str = "Не удалось подтвердить подпись обновления. Архив не принят.";
const ACCESS: &str = "Публичные релизы пока недоступны.";
const NETWORK: &str = "Не удалось связаться с GitHub. Попробуйте позже.";
const INVALID: &str = "У релиза нет подходящего архива для Windows x64 с SHA-256.";
const DISK: &str = "Не удалось сохранить обновление. Проверьте место на диске и права записи.";
const INTEGRITY: &str = "Архив не прошёл проверку размера или SHA-256.";
type Checked<T> = Result<T, &'static str>;

#[derive(Default)]
pub(crate) struct Status {
    pub request: bool,
    pub busy: bool,
    pub message: &'static str,
    pub ready: Option<Package>,
    pub install: bool,
    pub installing: bool,
    pub dismissed: bool,
    pub notice: Option<&'static str>,
    pub restart: Option<std::process::ChildStdin>,
}

#[derive(Clone)]
pub(crate) struct Package {
    pub version: String,
    path: PathBuf,
    hash: String,
}

impl Status {
    pub fn begin(&mut self) {
        if self.ready.is_some() && !self.busy && !self.request {
            self.busy = true;
            self.installing = true;
            self.install = true;
            self.dismissed = false;
            self.notice = None;
            self.message = "Проверяем файлы и готовим перезапуск…";
        }
    }
}

pub fn replacing(dir: &Path) -> bool {
    let path = dir.join("updates/install.lock");
    path.exists() && fs::File::open(path).is_err()
}

pub fn finish(state: &Shared, resume: bool) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(mut pipe) = state.lock().unwrap().updates.restart.take() {
        pipe.write_all(if resume { b"RECONNECT\n" } else { b"INSTALL\n" })?;
    }
    Ok(())
}

pub fn restarted(state: &mut crate::model::State, restored: bool) {
    state.updates.notice = Some(if restored {
        "Обновление не удалось. Восстановлена предыдущая версия."
    } else {
        "Клиент обновлён"
    });
}

const PREPARE: &str =
    "Не удалось подготовить обновление. Проверьте место на диске и права на папку приложения.";

#[cfg(windows)]
fn prepare(package: Package) -> Checked<std::process::ChildStdin> {
    use std::{
        io::{BufRead, BufReader},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let exe = std::env::current_exe().map_err(|_| PREPARE)?;
    if exe.file_name().and_then(|n| n.to_str()) != Some("vless-chrome-client.exe") {
        return Err("Верните файлу приложения имя vless-chrome-client.exe и повторите.");
    }
    let base = exe.parent().ok_or(PREPARE)?;
    let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or(PREPARE)?);
    let mut child = Command::new(system.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("updates/install.ps1"),
        ])
        .creation_flags(0x08000000)
        .current_dir(&system)
        .env_remove("PSModulePath")
        .env("VLESS_INSTALL_DIR", base)
        .env("VLESS_UPDATE_PID", std::process::id().to_string())
        .env("VLESS_UPDATE_DIR", package.path.parent().ok_or(PREPARE)?)
        .env("VLESS_UPDATE_ZIP", &package.path)
        .env("VLESS_UPDATE_VERSION", &package.version)
        .env("VLESS_UPDATE_SHA", &package.hash)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| PREPARE)?;
    let mut response = String::new();
    BufReader::new(child.stdout.take().ok_or(PREPARE)?)
        .read_line(&mut response)
        .map_err(|_| PREPARE)?;
    if response.trim() != "READY" {
        return Err(PREPARE);
    }
    child.stdin.take().ok_or(PREPARE)
}

#[cfg(not(windows))]
fn prepare(package: Package) -> Checked<std::process::ChildStdin> {
    let _ = (package.path, package.hash);
    Err(PREPARE)
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    id: u64,
    size: u64,
    digest: Option<String>,
}

fn version(tag: &str) -> Option<[u32; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut v = [0; 3];
    for n in &mut v {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit()) || (part.len() > 1 && part.starts_with('0')) {
            return None;
        }
        *n = part.parse().ok()?;
    }
    parts.next().is_none().then_some(v)
}

fn select(release: Release, current: &str) -> Checked<Option<(String, Asset)>> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let [a, b, c] = version(&release.tag_name).ok_or("Неподдерживаемый формат версии релиза.")?;
    if [a, b, c] <= version(current).ok_or(INVALID)? {
        return Ok(None);
    }
    let mut assets = release.assets.into_iter().filter(|a| a.name == ARCHIVE);
    let asset = assets.next().ok_or(INVALID)?;
    let hash = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or(INVALID)?;
    if assets.next().is_some()
        || !(4..=MAX_ZIP).contains(&asset.size)
        || asset.id == 0
        || hash.len() != 64
        || !hash.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return Err(INVALID);
    }
    Ok(Some((
        format!("VLESS-Chrome-Client-Windows-x64-{a}.{b}.{c}.zip"),
        asset,
    )))
}

fn verified(data: &[u8], asset: &Asset) -> bool {
    if data.len() as u64 != asset.size || !data.starts_with(b"PK\x03\x04") {
        return false;
    }
    let hash = digest::digest(&SHA256, data);
    let expected = hash
        .as_ref()
        .iter()
        .fold(String::from("sha256:"), |mut s, b| {
            use std::fmt::Write;
            write!(s, "{b:02x}").unwrap();
            s
        });
    asset
        .digest
        .as_deref()
        .is_some_and(|d| d.eq_ignore_ascii_case(&expected))
}

async fn read_bounded(mut response: Response, limit: u64) -> Checked<Vec<u8>> {
    if response.content_length().is_some_and(|n| n > limit) {
        return Err(INTEGRITY);
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if data.len() + chunk.len() > limit as usize {
            return Err(INTEGRITY);
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

fn asset_redirect(value: &str) -> Checked<Url> {
    let url = Url::parse(value).map_err(|_| INVALID)?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(
            url.host_str(),
            Some(
                "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
    {
        return Err(INVALID);
    }
    Ok(url)
}

fn save_archive(path: &Path, data: &[u8], asset: &Asset) -> Checked<()> {
    if !verified(data, asset) {
        return Err(INTEGRITY);
    }
    let temp = path.with_extension("zip.part");
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        #[cfg(windows)]
        {
            let mut zone = temp.as_os_str().to_os_string();
            zone.push(":Zone.Identifier");
            fs::write(zone, b"[ZoneTransfer]\r\nZoneId=3\r\n")?;
        }
        fs::rename(&temp, path)
    };
    if temp.exists() {
        fs::remove_file(&temp).map_err(|_| DISK)?;
    }
    if write().is_err() {
        let _ = fs::remove_file(temp);
        return Err(DISK);
    }
    Ok(())
}

fn bundle_id(release: &Release) -> Checked<u64> {
    let mut bundles = release.assets.iter().filter(|a| a.name == BUNDLE);
    let b = bundles.next().ok_or(SIGNATURE)?;
    if b.id == 0 || !(1..=1024 * 1024).contains(&b.size) || bundles.next().is_some() {
        return Err(SIGNATURE);
    }
    Ok(b.id)
}

async fn fetch_asset(
    client: &Client,
    request: reqwest::RequestBuilder,
    limit: u64,
) -> Checked<Vec<u8>> {
    let mut response = request
        .header(header::ACCEPT, "application/octet-stream")
        .send()
        .await
        .map_err(|_| NETWORK)?;
    if response.status() == StatusCode::FOUND {
        let target = asset_redirect(
            response
                .headers()
                .get(header::LOCATION)
                .and_then(|h| h.to_str().ok())
                .ok_or(INVALID)?,
        )?;
        response = client.get(target).send().await.map_err(|_| NETWORK)?;
    }
    if response.status() != StatusCode::OK {
        return Err(NETWORK);
    }
    read_bounded(response, limit).await
}

fn pinned(file: &Path, expected: Option<&str>) -> Checked<()> {
    let expected = expected.ok_or(SIGNATURE)?;
    let bytes = fs::read(file).map_err(|_| SIGNATURE)?;
    let actual = digest::digest(&SHA256, &bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(SIGNATURE)
    }
}

async fn verify_provenance(tag: &str, data: &[u8], bundle: &[u8], dir: &Path) -> Checked<()> {
    let base = std::env::current_exe()
        .map_err(|_| SIGNATURE)?
        .parent()
        .ok_or(SIGNATURE)?
        .join("verifier");
    let tool = base.join("gh.exe");
    let roots = base.join("trusted_root.jsonl");
    pinned(&tool, option_env!("VLESS_GH_SHA256"))?;
    pinned(&roots, option_env!("VLESS_ROOT_SHA256"))?;
    let staging = dir.join(uuid::Uuid::new_v4().simple().to_string());
    fs::create_dir(&staging).map_err(|_| DISK)?;
    let result = async {
        fs::write(staging.join(ARCHIVE), data).map_err(|_| DISK)?;
        fs::write(staging.join(BUNDLE), bundle).map_err(|_| DISK)?;
        let mut cmd = tokio::process::Command::new(tool);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        for var in [
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "GH_ENTERPRISE_TOKEN",
            "GITHUB_ENTERPRISE_TOKEN",
            "GH_REPO",
        ] {
            cmd.env_remove(var);
        }
        cmd.current_dir(&staging)
            .env("GH_CONFIG_DIR", &staging)
            .env("GH_HOST", "github.com")
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .args([
                "attestation",
                "verify",
                ARCHIVE,
                "--bundle",
                BUNDLE,
                "--custom-trusted-root",
            ])
            .arg(roots)
            .args([
                "--repo",
                "RadioVanya71/Vless-chrome-client",
                "--signer-workflow",
                "RadioVanya71/Vless-chrome-client/.github/workflows/windows.yml",
                "--deny-self-hosted-runners",
                "--source-ref",
            ])
            .arg(format!("refs/tags/{tag}"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let status = tokio::time::timeout(Duration::from_secs(60), cmd.status())
            .await
            .map_err(|_| SIGNATURE)?
            .map_err(|_| SIGNATURE)?;
        if status.success() && fs::read(staging.join(ARCHIVE)).is_ok_and(|bytes| bytes == data) {
            Ok(())
        } else {
            Err(SIGNATURE)
        }
    }
    .await;
    let _ = fs::remove_dir_all(staging);
    result
}

async fn check(dir: &Path) -> Checked<Option<Package>> {
    let client = Client::builder()
        .user_agent(concat!("vless-chrome-client/", env!("CARGO_PKG_VERSION")))
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|_| NETWORK)?;
    let api = |suffix: &str| client.get(format!("{REPO}{suffix}"));
    download(&client, dir, api, |tag, data, bundle, base| {
        Box::pin(verify_provenance(tag, data, bundle, base))
    })
    .await
}

type Verification<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Checked<()>> + Send + 'a>>;

async fn download(
    client: &Client,
    dir: &Path,
    api: impl Fn(&str) -> reqwest::RequestBuilder,
    verify: impl for<'a> Fn(&'a str, &'a [u8], &'a [u8], &'a Path) -> Verification<'a>,
) -> Checked<Option<Package>> {
    let response = api("/releases/latest")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| NETWORK)?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND => {
            // A private repository and a repository without releases both return 404.
            let repo = api("")
                .timeout(Duration::from_secs(20))
                .send()
                .await
                .map_err(|_| NETWORK)?;
            return Err(if repo.status().is_success() {
                "На GitHub ещё нет стабильных релизов."
            } else {
                ACCESS
            });
        }
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(ACCESS),
        _ => return Err(NETWORK),
    }
    let meta = read_bounded(response, 2 * 1024 * 1024).await?;
    let release: Release = serde_json::from_slice(&meta).map_err(|_| INVALID)?;
    let tag = release.tag_name.clone();
    let bundle = bundle_id(&release);
    let Some((name, asset)) = select(release, env!("CARGO_PKG_VERSION"))? else {
        return Ok(None);
    };
    let updates = dir.join("updates");
    fs::create_dir_all(&updates).map_err(|_| DISK)?;
    let file = updates.join(name);
    let bundle = fetch_asset(
        client,
        api(&format!("/releases/assets/{}", bundle?)),
        1024 * 1024,
    )
    .await?;
    let cached = if file.exists() {
        let bytes = if fs::metadata(&file).map_err(|_| DISK)?.len() == asset.size {
            Some(fs::read(&file).map_err(|_| DISK)?)
        } else {
            None
        };
        let valid = bytes.filter(|data| verified(data, &asset));
        if valid.is_none() {
            fs::remove_file(&file).map_err(|_| DISK)?;
        }
        valid
    } else {
        None
    };
    let downloaded = cached.is_none();
    let data = match cached {
        Some(bytes) => bytes,
        None => {
            fetch_asset(
                client,
                api(&format!("/releases/assets/{}", asset.id)),
                asset.size,
            )
            .await?
        }
    };
    if !verified(&data, &asset) {
        return Err(INTEGRITY);
    }
    verify(&tag, &data, &bundle, &updates).await?;
    if downloaded {
        save_archive(&file, &data, &asset)?;
    }
    Ok(Some(Package {
        version: tag.trim_start_matches('v').to_owned(),
        path: file,
        hash: asset
            .digest
            .as_deref()
            .and_then(|h| h.strip_prefix("sha256:"))
            .ok_or(INTEGRITY)?
            .to_owned(),
    }))
}

pub async fn run(state: Shared, dir: PathBuf) {
    let mut next = Instant::now();
    loop {
        let install = {
            let mut s = state.lock().unwrap();
            if std::mem::take(&mut s.updates.install) {
                s.updates.ready.clone()
            } else {
                None
            }
        };
        if let Some(package) = install {
            let prepared = tokio::task::spawn_blocking(move || prepare(package))
                .await
                .unwrap_or(Err(PREPARE));
            let mut s = state.lock().unwrap();
            let message = match prepared {
                Ok(pipe) if !s.importing => {
                    s.updates.restart = Some(pipe);
                    return;
                }
                Ok(_) => "Дождитесь обновления подписок и повторите.",
                Err(e) => e,
            };
            s.updates.busy = false;
            s.updates.installing = false;
            s.updates.message = message;
            s.updates.notice = Some(message);
            next = Instant::now() + Duration::from_secs(6 * 3600);
        }
        let start = {
            let mut s = state.lock().unwrap();
            let start = !s.updates.busy
                && (s.updates.request
                    || (s.config.settings.auto_updates
                        && (!s.background || s.desired)
                        && Instant::now() >= next));
            if start {
                s.updates.request = false;
                s.updates.busy = true;
                s.updates.message = "Проверяем GitHub и скачиваем новую версию, если она есть…";
            }
            start
        };
        if start {
            let result = check(&dir).await;
            let mut s = state.lock().unwrap();
            s.updates.busy = false;
            s.updates.message = match result {
                Ok(Some(file)) => {
                    if s.updates
                        .ready
                        .as_ref()
                        .is_none_or(|old| old.version != file.version)
                    {
                        s.updates.dismissed = false;
                    }
                    s.updates.ready = Some(file);
                    "Обновление проверено и готово к установке."
                }
                Ok(None) => {
                    s.updates.ready = None;
                    "Установлена актуальная версия."
                }
                Err(message) => {
                    if matches!(message, SIGNATURE | INVALID | INTEGRITY) {
                        s.updates.ready = None;
                    }
                    message
                }
            };
            next = Instant::now() + Duration::from_secs(6 * 3600);
        }
        tokio::time::sleep(Duration::from_millis(750)).await;
    }
}

#[cfg(test)]
pub(crate) fn fixture() -> Package {
    Package {
        version: "42.0.0".into(),
        hash: "0".repeat(64),
        path: PathBuf::from("fixture.zip"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ZIP: &[u8] = b"PK\x03\x04download-fixture";
    fn release(tag: &str) -> Release {
        serde_json::from_value(serde_json::json!({
          "tag_name":tag, "draft":false,"prerelease":false,
          "assets":[{"id":123,"name":"VLESS-Chrome-Extension.zip","size":10},
           {"id":456,"name":ARCHIVE,"size":ZIP.len(),"digest":"sha256:9b4a99a297bff879c9f4caf1c0887f1657c4f4ad7480ac9e47e3689b20bd159b"}]
        })).unwrap()
    }
    #[test]
    fn install_is_explicit_and_cannot_start_during_a_check() {
        let mut updates = Status::default();
        updates.begin();
        assert!(!updates.install);
        updates.ready = Some(fixture());
        updates.request = true;
        updates.begin();
        assert!(!updates.install);
        updates.request = false;
        updates.begin();
        assert!(updates.busy && updates.installing && std::mem::take(&mut updates.install));
        updates.begin();
        assert!(!updates.install);
    }

    #[test]
    fn stable_update_requires_strictly_newer_numeric_tag_and_exact_asset() {
        let (name, asset) = select(release("v0.2.12"), "0.2.9").unwrap().unwrap();
        assert_eq!(name, "VLESS-Chrome-Client-Windows-x64-0.2.12.zip");
        assert_eq!(asset.id, 456);
        for tag in ["v0.2.12", "0.1.99", "0.2.3"] {
            assert!(select(release(tag), "0.2.12").unwrap().is_none());
        }
        for tag in [
            "v0.3.0-beta",
            "0.2.13/evil",
            "v0.2.15.1",
            "v0.3",
            "latest",
            "v99999999999999999.0.0",
        ] {
            assert!(select(release(tag), "0.2.12").is_err());
        }
        let mut r = release("v1.0.0");
        r.draft = true;
        assert!(select(r, "0.2.12").unwrap().is_none());
        let mut r = release("v1.0.0");
        r.prerelease = true;
        assert!(select(r, "0.2.12").unwrap().is_none());
        let mut r = release("v1.0.0");
        r.assets.pop();
        assert!(select(r, "0.2.12").is_err());
        let mut r = release("v1.0.0");
        r.assets[1].digest = None;
        assert!(select(r, "0.2.12").is_err());
    }
    #[test]
    fn github_download_redirects_only_follow_https_storage_hosts() {
        assert!(asset_redirect("https://release-assets.githubusercontent.com/github-production-release-asset/a?sig=fixture").is_ok());
        for url in [
            "http://objects.githubusercontent.com/",
            "https://objects.githubusercontent.com.evil.example/",
            "https://api.github.com/",
            "https://a@objects.githubusercontent.com/",
            "file:///foo",
            "https://objects.githubusercontent.com:8888/",
        ] {
            assert!(asset_redirect(url).is_err());
        }
    }
    #[test]
    fn rejects_unsigned_or_ambiguous_provenance() {
        let mut r = release("v42.0.0");
        assert_eq!(bundle_id(&r), Err(SIGNATURE));
        for id in [21, 22] {
            r.assets.push(Asset {
                id,
                name: BUNDLE.into(),
                size: 100,
                digest: None,
            });
        }
        assert_eq!(bundle_id(&r), Err(SIGNATURE));
        assert_eq!(
            pinned(Path::new("Cargo.toml"), Some("wrong")),
            Err(SIGNATURE)
        );
    }

    #[tokio::test]
    async fn save_only_verified_complete_downloads() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let (name, asset) = select(release("v0.2.13"), "0.2.12").unwrap().unwrap();
        let path = dir.join(name);
        let response = || Response::from(hyper::Response::new(ZIP.to_vec()));
        assert!(read_bounded(response(), 4).await.is_err());
        let data = read_bounded(response(), asset.size).await.unwrap();
        assert_eq!(save_archive(&path, &data[..4], &asset), Err(INTEGRITY));
        let mut corrupt = data.clone();
        corrupt[6] ^= 1;
        assert_eq!(save_archive(&path, &corrupt, &asset), Err(INTEGRITY));
        assert!(!path.exists());
        save_archive(&path, &data, &asset).unwrap();
        assert_eq!(fs::read(path).unwrap(), ZIP);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn release_api_downloads_the_windows_asset_once_and_reuses_verified_zip() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let meta=serde_json::json!({"tag_name":"v42.0.0","draft":false,"prerelease":false,
          "assets":[{"id":789,"name":BUNDLE,"size":5,"digest":null},{"id":456,"name":ARCHIVE,"size":ZIP.len(),"digest":release("v42.0.0").assets[1].digest}]}).to_string();
        let peer = tokio::spawn(async move {
            for path in [
                "/releases/latest",
                "/releases/assets/789",
                "/releases/assets/456",
                "/releases/latest",
                "/releases/assets/789",
            ] {
                let (mut client, _) = listener.accept().await.unwrap();
                let mut buf = Vec::new();
                while !buf.ends_with(b"\r\n\r\n") && buf.len() < 4096 {
                    buf.push(client.read_u8().await.unwrap());
                }
                let req = String::from_utf8(buf).unwrap().to_ascii_lowercase();
                assert!(req.starts_with(&format!("get {path} ")));
                assert!(!req.contains("authorization:"));
                let body = if path.ends_with("latest") {
                    meta.as_bytes()
                } else if path.ends_with("789") {
                    b"proof"
                } else {
                    assert!(req.contains("accept: application/octet-stream"));
                    ZIP
                };
                client
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                client.write_all(body).await.unwrap();
            }
        });
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        for _ in 0..2 {
            let path = download(
                &client,
                &dir,
                |suffix| client.get(format!("{base}{suffix}")),
                |tag, data, bundle, _| {
                    assert_eq!(tag, "v42.0.0");
                    assert_eq!(data, ZIP);
                    assert_eq!(bundle, b"proof");
                    Box::pin(async { Ok(()) })
                },
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(path.version, "42.0.0");
            assert!(path.path.starts_with(dir.join("updates")));
            assert_eq!(fs::read(path.path).unwrap(), ZIP);
        }
        peer.await.unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
