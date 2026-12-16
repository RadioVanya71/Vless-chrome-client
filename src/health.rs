pub(crate) mod compatibility;
use crate::{
    model::{Server, Settings},
    protocol::{Core, CoreKind, CorePaths},
    proxy::Endpoint,
};
use anyhow::{ensure, Result};
use futures_util::{stream, StreamExt};
use std::{
    io::ErrorKind,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, Semaphore};
use uuid::Uuid;
pub const DEFAULT_PROBE: &str = "https://www.gstatic.com/generate_204";
const BACKUP_PROBES: [(&str, &str, ExpectedResponse); 2] = [
    (
        "Cloudflare",
        "https://cp.cloudflare.com/generate_204",
        ExpectedResponse::NoContent,
    ),
    (
        "Mozilla",
        "https://detectportal.firefox.com/success.txt",
        ExpectedResponse::ExactBody(b"success\n"),
    ),
];

#[derive(Clone, Copy)]
enum ExpectedResponse {
    NoContent,
    Page,
    ExactBody(&'static [u8]),
}

pub type Measurement = std::result::Result<f64, String>;
pub(crate) struct Sample {
    pub id: Uuid,
    pub result: std::result::Result<(f64, crate::model::VerifiedRoute), String>,
    pub checked_at: u64,
    pub location: Option<crate::geography::Location>,
    pub geo_checked: bool,
    pub permit: tokio::sync::OwnedSemaphorePermit,
}

async fn connect_verified(
    kind: CoreKind,
    path: &std::path::Path,
    server: &Server,
    settings: &Settings,
) -> Result<(Core, f64)> {
    let mut core = Core::start_for_choice(kind, path, server, settings.core).await?;
    match observed_probe(&core.endpoint, settings, core.faults.clone()).await {
        Ok(ms) if core.alive() => Ok((core, ms)),
        result => {
            core.stop().await;
            anyhow::bail!(result.err().unwrap_or_else(|| "Ядро остановилось".into()))
        }
    }
}

// A TCP listener on one address can accept connections but fail the VLESS
// handshake. Try other records for the same peer without changing its TLS
// identity, credentials or the saved profile. Never switch DNS providers here.
fn can_retry_addresses(server: &Server, settings: &Settings) -> bool {
    server.transport == "tcp"
        && server.header_type.is_empty()
        && !server.sni.is_empty()
        && server.host.parse::<std::net::IpAddr>().is_err()
        && server.domain_strategy.is_empty()
        && !settings.core.uses_doh(server)
}

async fn peer_addresses(server: &Server) -> Vec<std::net::IpAddr> {
    let mut addresses = vec![];
    if let Ok(Ok(records)) = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::lookup_host((server.host.as_str(), server.port)),
    )
    .await
    {
        for record in records {
            let ip = record.ip();
            if !ip.is_unspecified() && !ip.is_multicast() && !addresses.contains(&ip) {
                addresses.push(ip);
            }
        }
    }
    addresses
}

async fn retry_addresses(
    candidates: &[(CoreKind, &std::path::Path)],
    server: &Server,
    settings: &Settings,
    addresses: &[std::net::IpAddr],
) -> Option<(Core, f64, Option<std::net::IpAddr>)> {
    if addresses.len() < 2 || !can_retry_addresses(server, settings) {
        return None;
    }
    // A normal dial has already attempted the default address. Prefer
    // alternatives first, then include that address if budget remains.
    let mut peer = server.clone();
    for &ip in addresses[1..].iter().chain(&addresses[..1]).take(3) {
        peer.host = ip.to_string();
        for &(kind, path) in candidates {
            let result = tokio::time::timeout(
                Duration::from_secs(settings.timeout_secs.clamp(3, 6)),
                connect_verified(kind, path, &peer, settings),
            )
            .await;
            #[cfg(test)]
            match &result {
                Ok(Err(err)) => eprintln!("{} address check: {err}", kind.label()),
                Err(_) => eprintln!("{} address check timed out", kind.label()),
                _ => {}
            }
            if let Ok(Ok(verified)) = result {
                return Some((verified.0, verified.1, Some(ip)));
            }
        }
    }
    None
}

pub async fn start_probed(
    paths: &CorePaths,
    server: &Server,
    settings: &Settings,
    manual: bool,
) -> Result<(Core, f64)> {
    let candidates = paths.candidates(settings.core, server)?;
    let mut failures = Vec::new();
    for &(kind, path) in &candidates {
        match connect_verified(kind, path, server, settings).await {
            Ok(verified) => return Ok(verified),
            Err(error) => failures.push(format!("{}: {error}", kind.label())),
        }
    }
    if manual && can_retry_addresses(server, settings) {
        let addresses = peer_addresses(server).await;
        if let Ok(Some((core, ms, _))) = tokio::time::timeout(
            Duration::from_secs(15),
            retry_addresses(&candidates, server, settings, &addresses),
        )
        .await
        {
            return Ok((core, ms));
        }
    }
    let peer = peer_diagnostic(server, settings).await;
    anyhow::bail!("{peer}. {}", failures.join(" · "))
}

pub async fn probe(ep: &Endpoint, s: &Settings) -> Result<f64> {
    let client = reqwest::Client::builder();
    #[cfg(test)]
    let client = if let Some(cert) = &s.test_ca {
        client.add_root_certificate(cert.clone())
    } else {
        client
    };
    probe_with_client(ep, s, client).await
}

pub(crate) async fn observed_probe(
    ep: &Endpoint,
    settings: &Settings,
    mut faults: tokio::sync::watch::Receiver<Option<&'static str>>,
) -> std::result::Result<f64, String> {
    faults.borrow_and_update();
    let error = match probe(ep, settings).await {
        Ok(ms) => return Ok(ms),
        Err(error) => error,
    };
    // The core can write its diagnosis just after closing the SOCKS connection.
    let fault = match tokio::time::timeout(Duration::from_millis(150), faults.changed()).await {
        Ok(Ok(())) => *faults.borrow(),
        _ => None,
    };
    Err(fault.map_or_else(
        || error.to_string(),
        |label| format!("{error}. Ядро во время проверки: {label}"),
    ))
}

const EARLY_CLOSE: &str = "туннель закрылся до получения ответа HTTPS";
const NO_RESPONSE: &str = "не получен ответ HTTPS через профиль";

fn request_failure(err: &reqwest::Error) -> &'static str {
    use std::error::Error;
    if err.is_timeout() {
        return "истекло время ожидания HTTPS";
    }
    let mut cause = err.source();
    while let Some(inner) = cause {
        let description = inner.to_string().to_ascii_lowercase();
        if description.contains("certificate") || description.contains("unknownissuer") {
            return "не удалось проверить сертификат HTTPS-сайта";
        }
        if description.contains("socks connect error") {
            if description.contains("auth") {
                return "SOCKS5: ошибка авторизации";
            }
            if description.contains("host unreachable") {
                return "SOCKS5: узел недоступен";
            }
            if description.contains("network unreachable") {
                return "SOCKS5: сеть недоступна";
            }
            if description.contains("refused") || description.contains("10061") {
                return "SOCKS5: соединение отклонено";
            }
            if description.contains("general socks server failure") {
                return "SOCKS5: ошибка на стороне прокси";
            }
            return "локальный SOCKS5 не открыл туннель к сайту";
        }
        if description.contains("10054") || description.contains("10053") {
            return EARLY_CLOSE;
        }
        if inner.downcast_ref::<std::io::Error>().is_some_and(|e| {
            matches!(
                e.kind(),
                ErrorKind::UnexpectedEof
                    | ErrorKind::ConnectionReset
                    | ErrorKind::ConnectionAborted
                    | ErrorKind::BrokenPipe
            )
        }) || inner
            .downcast_ref::<hyper::Error>()
            .is_some_and(hyper::Error::is_incomplete_message)
            || description.contains("close_notify")
            || description.contains("unexpected eof")
            || description.contains("tls handshake eof")
            || description.contains("connection reset")
        {
            return EARLY_CLOSE;
        }
        if description.contains("tls alert")
            || description.contains("tls handshake")
            || description.contains("received fatal alert")
        {
            return "TLS-рукопожатие с HTTPS-сайтом завершилось ошибкой";
        }
        cause = inner.source();
    }
    NO_RESPONSE
}

async fn probe_with_client(
    ep: &Endpoint,
    s: &Settings,
    builder: reqwest::ClientBuilder,
) -> Result<f64> {
    let url = https_url(&s.probe_url)?;
    let client = proxy_client(ep, s.timeout_secs, builder)?;
    if s.check_page {
        return request(&client, url.as_str(), ExpectedResponse::Page).await;
    }
    let backups = if url.as_str() == DEFAULT_PROBE {
        BACKUP_PROBES.as_slice()
    } else {
        &[]
    };
    check_targets(&client, url.as_str(), backups).await
}

fn https_url(input: &str) -> Result<url::Url> {
    let url =
        url::Url::parse(input.trim()).map_err(|_| anyhow::anyhow!("Неверный URL проверки"))?;
    ensure!(
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
        "Проверка требует HTTPS"
    );
    Ok(url)
}

pub(crate) fn proxy_client(
    ep: &Endpoint,
    timeout: u64,
    builder: reqwest::ClientBuilder,
) -> Result<reqwest::Client> {
    let proxy = reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", ep.port))
        .map_err(|_| anyhow::anyhow!("Не удалось настроить локальный SOCKS5"))?;
    // The local browser gateway has no
    // credentials. Private core endpoints always require their random pair.
    let proxy = if ep.username.is_empty() && ep.password.is_empty() {
        proxy
    } else {
        proxy.basic_auth(&ep.username, &ep.password)
    };
    builder
        .no_proxy()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(timeout))
        .build()
        .map_err(|_| anyhow::anyhow!("Не удалось создать клиент HTTPS"))
}

pub async fn check_ip(endpoint: &Endpoint, settings: &Settings) -> Result<std::net::IpAddr> {
    let url = https_url(&settings.ip_probe_url)?;
    let client = proxy_client(endpoint, settings.timeout_secs, reqwest::Client::builder())?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!(request_failure(&e)))?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Проверка IP вернула HTTP {}",
        response.status().as_u16()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("Не удалось прочитать ответ проверки IP"))?
    {
        ensure!(
            bytes.len() + chunk.len() <= 128,
            "Ответ проверки IP превышает 128 байт"
        );
        bytes.extend(chunk);
    }
    std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .ok_or_else(|| anyhow::anyhow!("Сервис проверки не вернул IP"))
}

async fn check_targets(
    client: &reqwest::Client,
    url: &str,
    backups: &[(&str, &str, ExpectedResponse)],
) -> Result<f64> {
    if backups.is_empty() {
        return request(client, url, ExpectedResponse::NoContent).await;
    }
    // A black-holed primary must not use up the entire core deadline.
    // Allow a quick success to avoid unnecessary requests, then race the
    // remaining checks over the same authenticated SOCKS connection pool.
    let first = request(client, url, ExpectedResponse::NoContent);
    tokio::pin!(first);
    let mut failures = Vec::new();
    let mut primary_pending = true;
    tokio::select! {
        result = &mut first => match result {
            Ok(ms) => return Ok(ms),
            Err(error) => {
                failures.push(format!("Google: {error}"));
                primary_pending=false;
            }
        },
        _ = tokio::time::sleep(Duration::from_millis(600)) => {}
    }
    let mut requests = stream::FuturesUnordered::new();
    for &(name, url, expected) in backups {
        requests.push(async move { (name, request(client, url, expected).await) });
    }
    while primary_pending || !requests.is_empty() {
        let (name, result) = tokio::select! {
            result = &mut first, if primary_pending => {
                primary_pending = false;
                ("Google",result)
            },
            Some(backup) = requests.next(), if !requests.is_empty() => backup,
        };
        match result {
            Ok(ms) => return Ok(ms),
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    anyhow::bail!("{}", failures.join(". "))
}

async fn request(client: &reqwest::Client, url: &str, expected: ExpectedResponse) -> Result<f64> {
    use reqwest::StatusCode;

    let started = Instant::now();
    // Retry an idempotent probe once if the tunnel closed before headers.
    // Keep the same proxy, authentication, TLS checks and outer deadline.
    // Xray can take two seconds to propagate a peer half-close.
    let mut response = match client.get(url).send().await {
        Err(err)
            if started.elapsed() < Duration::from_millis(3500)
                && request_failure(&err) == EARLY_CLOSE =>
        {
            tokio::time::sleep(Duration::from_millis(200)).await;
            match client.get(url).send().await {
                Err(retry) if request_failure(&retry) == NO_RESPONSE => Err(err),
                result => result,
            }
        }
        result => result,
    }
    .map_err(|err| anyhow::anyhow!(request_failure(&err)))?;
    let status = response.status();
    match expected {
        ExpectedResponse::NoContent => ensure!(
            status == StatusCode::NO_CONTENT,
            "получен HTTP {}, ожидался 204",
            status.as_u16()
        ),
        ExpectedResponse::Page if status == StatusCode::NO_CONTENT => {}
        ExpectedResponse::Page => {
            ensure!(status.is_success(), "сайт вернул HTTP {}", status.as_u16());
            let chunk = response
                .chunk()
                .await
                .map_err(|e| anyhow::anyhow!(request_failure(&e)))?;
            ensure!(chunk.is_some_and(|c| !c.is_empty()), "пустой ответ сайта");
        }
        ExpectedResponse::ExactBody(mut remaining) => {
            ensure!(
                status == StatusCode::OK,
                "сайт вернул HTTP {}",
                status.as_u16()
            );
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|e| anyhow::anyhow!(request_failure(&e)))?
            {
                remaining = remaining
                    .strip_prefix(chunk.as_ref())
                    .ok_or_else(|| anyhow::anyhow!("сайт вернул неожиданный ответ"))?;
            }
            ensure!(remaining.is_empty(), "сайт вернул неполный ответ");
        }
    }
    Ok(started.elapsed().as_secs_f64() * 1000.0)
}
/// Only the configured VLESS peer is contacted here. The website is always probed over SOCKS.
pub(crate) async fn peer_diagnostic(server: &Server, settings: &Settings) -> &'static str {
    if settings.core.uses_doh(server) {
        return "Резолвер sing-box — doh.pub";
    }
    let addresses = match tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::lookup_host((server.host.as_str(), server.port)),
    )
    .await
    {
        Ok(Ok(addresses)) => addresses.collect::<Vec<_>>(),
        Ok(Err(_)) => return "DNS сервера недоступен",
        Err(_) => return "Таймаут DNS сервера",
    };
    if addresses.is_empty() {
        return "DNS сервера недоступен";
    }
    if server.transport == "quic" {
        return "DNS сервера доступен, транспорт QUIC использует UDP";
    }
    match tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::TcpStream::connect(addresses.as_slice()),
    )
    .await
    {
        Ok(Ok(_)) => "TCP доступен",
        Ok(Err(_)) => "TCP-порт недоступен",
        Err(_) => "Таймаут TCP",
    }
}

pub fn short_reason(reason: &str) -> &'static str {
    if reason.starts_with("Таймаут TCP") {
        "Таймаут TCP до VPN-сервера"
    } else if reason.starts_with("Таймаут DNS сервера") {
        "Таймаут DNS сервера"
    } else if reason.contains("во время проверки: REALITY:") {
        "Ошибка REALITY"
    } else if reason.contains("во время проверки: TLS до сервера:") {
        "TLS сервера"
    } else if reason.contains("во время проверки: VLESS:") {
        "Ошибка VLESS"
    } else if reason.contains("сертификат HTTPS-сайта") {
        "TLS сайта"
    } else if reason.starts_with("DNS сервера") {
        "Ошибка DNS"
    } else if reason.starts_with("TCP-порт") {
        "Нет TCP"
    } else if reason.contains("локальный SOCKS5 не открыл туннель") || reason.contains("SOCKS5:")
    {
        "Отказ SOCKS5"
    } else if reason.contains("туннель закрылся") {
        "Туннель закрыт"
    } else if reason.starts_with("Таймаут") || reason.contains("время ожидания")
    {
        "Таймаут"
    } else if reason.contains("Ядро отклонило конфигурацию") {
        "Ошибка конфигурации"
    } else if reason.contains("требует Xray") || reason.contains("требует sing-box") {
        "Нужно другое ядро"
    } else if reason.contains("HTTP ") {
        "Ответ сайта"
    } else if reason.starts_with("TCP доступен") {
        "TCP есть · HTTPS ×"
    } else {
        "Сбой HTTPS"
    }
}

/// Samples are delivered incrementally, not after the slowest server finishes.
pub(crate) async fn round(
    paths: CorePaths,
    plan: compatibility::Plan,
    servers: Vec<(Server, bool)>,
    settings: Settings,
    limiter: Arc<Semaphore>,
    tx: mpsc::Sender<(u64, Sample)>,
    epoch: u64,
) {
    let plan = Arc::new(plan);
    let concurrency = settings.concurrency;
    stream::iter(servers.into_iter().map(|(s, geo_checked)| {
        let paths = paths.clone();
        let plan = plan.clone();
        let settings = settings.clone();
        let limiter = limiter.clone();
        async move {
            let permit = limiter
                .acquire_owned()
                .await
                .expect("probe limiter stays open");
            let mut location = None;
            let work = async {
                let (mut core, result, route) = plan.connect(&paths, &s, &settings).await?;
                if geo_checked {
                    location = crate::geography::lookup(&core.endpoint, &settings).await;
                }
                core.stop().await;
                Ok::<_, anyhow::Error>((result, route))
            };
            let budget = Duration::from_secs(4 * settings.timeout_secs + 38);
            let result = match tokio::time::timeout(budget, work).await {
                Ok(result) => result.map_err(|err| err.to_string()),
                Err(_) => Err("Истекло время запуска и проверки профиля".into()),
            };
            // Let the owner give this slot to an immediate connection before
            // another slow probe can take it (especially at concurrency 1).
            Sample {
                id: s.id,
                location,
                geo_checked,
                result,
                checked_at: crate::model::now(),
                permit,
            }
        }
    }))
    .buffer_unordered(concurrency)
    .for_each(|sample| {
        let tx = tx.clone();
        async move {
            let _ = tx.send((epoch, sample)).await;
        }
    })
    .await;
}

#[cfg(test)]
mod standalone;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn responder(status: &str, body: &str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let length = body.len();
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        );
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut data = [0; 2048];
            let count = stream.read(&mut data).await.unwrap();
            assert!(count > 0);
            stream.write_all(reply.as_bytes()).await.unwrap();
        });
        format!("http://{address}/")
    }

    #[tokio::test]
    #[ignore = "requires scripts/e2e.py"]
    async fn production_probe_through_private_socks() {
        use crate::{
            proxy::{self, Route},
            traffic::Traffic,
        };
        use tokio::sync::watch;
        let xray = PathBuf::from(std::env::var_os("XRAY_BINARY").unwrap());
        let pem = std::fs::read(std::env::var_os("VLESS_TEST_CA").unwrap()).unwrap();
        let settings = Settings {
            probe_url: std::env::var("VLESS_TEST_TARGET").unwrap(),
            ..Settings::default()
        };
        let target = url::Url::parse(&settings.probe_url).unwrap();
        let unavailable = target.join("/unavailable").unwrap();
        let stalled = target.join("/stall").unwrap();
        let success = target.join("/success.txt").unwrap();
        for var in ["VLESS_TEST_URI", "VLESS_TEST_VISION_URI"] {
            let server = crate::subscription::parse_link(&std::env::var(var).unwrap()).unwrap();
            let mut core = Core::start(&xray, &server).await.unwrap();
            let trusted = || {
                reqwest::Client::builder()
                    .add_root_certificate(reqwest::Certificate::from_pem(&pem).unwrap())
            };
            let failed = probe(&core.endpoint, &settings).await.unwrap_err();
            assert!(failed.to_string().contains("сертификат"), "{failed}");
            probe_with_client(&core.endpoint, &settings, trusted())
                .await
                .expect("production health path must receive 204 over authenticated SOCKS");
            let client = proxy_client(&core.endpoint, settings.timeout_secs, trusted()).unwrap();
            let backups = [
                ("Cloudflare", unavailable.as_str(), BACKUP_PROBES[0].2),
                ("Mozilla", success.as_str(), BACKUP_PROBES[1].2),
            ];
            check_targets(&client, unavailable.as_str(), &backups)
                .await
                .expect("the text backup must also go through authenticated SOCKS");
            tokio::time::timeout(
                Duration::from_secs(4),
                check_targets(&client, stalled.as_str(), &backups),
            )
            .await
            .expect("a silent primary must leave time for a backup")
            .expect("verified backup over the real VLESS tunnel");
            assert_eq!(peer_diagnostic(&server, &settings).await, "TCP доступен");
            if var == "VLESS_TEST_URI" {
                let listener = proxy::bind_port(0).await.unwrap();
                let port = listener.local_addr().unwrap().port();
                let (_route, rx) = watch::channel(Route {
                    endpoint: Some(core.endpoint.clone()),
                    generation: 1,
                });
                let (stop, stop_rx) = watch::channel(false);
                let gateway = tokio::spawn(proxy::serve(listener, rx, stop_rx, Traffic::default()));
                let public = Endpoint {
                    port,
                    username: String::new(),
                    password: String::new(),
                };
                probe_with_client(&public, &settings, trusted())
                    .await
                    .expect("public SOCKS5 must pass HTTPS without local authentication");
                let mut paths = CorePaths::alongside_xray(xray.clone());
                let sing = std::env::var_os("SING_BOX_BINARY");
                paths.sing_box = sing.clone().map(PathBuf::from).unwrap_or_default();
                paths.verify().await;
                assert_eq!(
                    sing.is_some(),
                    paths.available(crate::protocol::CoreKind::SingBox)
                );
                // The normal client must reject the untrusted target on every route.
                assert!(probe(&public, &settings).await.is_err());
                for core in [
                    crate::protocol::CoreChoice::SingBox,
                    crate::protocol::CoreChoice::Xray,
                ] {
                    if sing.is_none() && core == crate::protocol::CoreChoice::SingBox {
                        continue;
                    }
                    let strict = Settings {
                        core,
                        ..settings.clone()
                    };
                    let Err(error) = start_probed(&paths, &server, &strict, false).await else {
                        panic!("untrusted site accepted")
                    };
                    assert!(
                        error.to_string().contains("сертификат HTTPS-сайта"),
                        "{error}"
                    );
                }
                stop.send(true).unwrap();
                gateway.await.unwrap().unwrap();
            }
            core.stop().await;
        }
    }

    #[tokio::test]
    async fn stalled_primary_does_not_prevent_backup_or_override_custom_target() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stalled = format!("http://{}/", listener.local_addr().unwrap());
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let second = responder("204 No Content", "").await;
        let backups = [("Cloudflare", second.as_str(), ExpectedResponse::NoContent)];
        tokio::time::timeout(
            Duration::from_secs(3),
            check_targets(&client, &stalled, &backups),
        )
        .await
        .unwrap()
        .unwrap();
        // A custom primary must never send a fallback request.
        assert!(tokio::time::timeout(
            Duration::from_millis(800),
            check_targets(&client, &stalled, &[])
        )
        .await
        .is_err());
    }

    #[tokio::test]
    async fn backup_requires_an_independent_204() {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let first = responder("403 Forbidden", "").await;
        let second = responder("204 No Content", "").await;
        let backups = [("Cloudflare", second.as_str(), ExpectedResponse::NoContent)];
        assert!(check_targets(&client, &first, &backups).await.is_ok());
        let custom = responder("200 OK", "").await;
        let err = check_targets(&client, &custom, &[]).await.unwrap_err();
        assert!(err.to_string().contains("200"));
        assert!(!err.to_string().contains(&custom));
        let page = responder("200 OK", "page content").await;
        assert!(request(&client, &page, ExpectedResponse::Page)
            .await
            .is_ok());
        let empty = responder("200 OK", "").await;
        assert!(request(&client, &empty, ExpectedResponse::Page)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn mozilla_backup_requires_the_expected_body() {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for (page, accepted) in [("success\n", true), ("success\nredirect", false)] {
            let google = responder("403 Forbidden", "").await;
            let cloudflare = responder("502 Bad Gateway", "").await;
            let mozilla = responder("200 OK", page).await;
            let backups = [
                ("Cloudflare", cloudflare.as_str(), BACKUP_PROBES[0].2),
                ("Mozilla", mozilla.as_str(), BACKUP_PROBES[1].2),
            ];
            let result = check_targets(&client, &google, &backups).await;
            assert_eq!(result.is_ok(), accepted);
            if let Err(error) = result {
                let message = error.to_string();
                assert!(message.contains("Mozilla"));
                assert!(!message.contains(&mozilla));
            }
        }
    }

    #[tokio::test]
    async fn a_closed_socket_has_a_reason_without_its_address() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut headers = [0; 1024];
            assert!(stream.read(&mut headers).await.unwrap() > 0);
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let error = request(&client, &url, ExpectedResponse::NoContent)
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "туннель закрылся до получения ответа HTTPS"
        );
        server.await.unwrap();
    }
}
