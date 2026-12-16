//! Public releases only. Never
//! unpack a release into a live application directory or run downloaded code.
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
    pub ready: Option<PathBuf>,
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

async fn check(dir: &Path) -> Checked<Option<PathBuf>> {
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
) -> Checked<Option<PathBuf>> {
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
    let cached = file.exists();
    let data = if cached {
        if fs::metadata(&file).map_err(|_| DISK)?.len() != asset.size {
            return Err(INTEGRITY);
        }
        fs::read(&file).map_err(|_| DISK)?
    } else {
        fetch_asset(
            client,
            api(&format!("/releases/assets/{}", asset.id)),
            asset.size,
        )
        .await?
    };
    if !verified(&data, &asset) {
        return Err(INTEGRITY);
    }
    verify(&tag, &data, &bundle, &updates).await?;
    if !cached {
        save_archive(&file, &data, &asset)?;
    }
    Ok(Some(file))
}

pub async fn run(state: Shared, dir: PathBuf) {
    let mut next = Instant::now();
    loop {
        let start = {
            let mut s = state.lock().unwrap();
            let start = s.updates.request
                || (s.config.settings.auto_updates
                    && (!s.background || s.desired)
                    && Instant::now() >= next);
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
                    s.updates.ready = Some(file);
                    "Обновление скачано. Закройте клиент и распакуйте ZIP в новую папку."
                }
                Ok(None) => {
                    s.updates.ready = None;
                    "Установлена актуальная версия."
                }
                Err(message) => message,
            };
            next = Instant::now() + Duration::from_secs(6 * 3600);
        }
        tokio::time::sleep(Duration::from_millis(750)).await;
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
            assert!(path.starts_with(dir.join("updates")));
            assert_eq!(fs::read(path).unwrap(), ZIP);
        }
        peer.await.unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
