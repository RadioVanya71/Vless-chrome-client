use crate::{
    model::{Server, Settings},
    protocol::{
        Core, CorePaths, REALITY_AUTH_ERROR, REALITY_FINGERPRINT_ERROR, TLS_CERTIFICATE_ERROR,
    },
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
pub type Sample = (Uuid, Measurement, u64);

pub async fn start_probed(
    paths: &CorePaths,
    server: &Server,
    settings: &Settings,
    manual: bool,
) -> Result<(Core, Measurement)> {
    let mut unverified: Option<Core> = None;
    let mut failures = Vec::new();
    for (kind, path) in paths.candidates(settings.core, server)? {
        let mut core = match Core::start_for_choice(kind, path, server, settings.core).await {
            Ok(core) => core,
            Err(error) => {
                failures.push(format!("{}: {error}", kind.label()));
                continue;
            }
        };
        match observed_probe(&core.endpoint, settings, core.faults.clone()).await {
            Ok(ms) => {
                if let Some(mut earlier) = unverified.take() {
                    earlier.stop().await;
                }
                return Ok((core, Ok(ms)));
            }
            Err(error) => {
                failures.push(format!("{}: {}", kind.label(), error.reason));
                if manual && unverified.is_none() && !error.peer_rejected && core.alive() {
                    unverified = Some(core);
                } else {
                    core.stop().await;
                }
            }
        }
    }
    let peer = peer_diagnostic(server, settings).await;
    let reason = format!("{peer}. {}", failures.join(" · "));
    if let Some(core) = unverified {
        return Ok((core, Err(reason)));
    }
    anyhow::bail!("{reason}")
}

pub async fn probe(ep: &Endpoint, s: &Settings) -> Result<f64> {
    probe_with_client(ep, s, reqwest::Client::builder()).await
}

pub(crate) struct ProbeFailure {
    pub reason: String,
    peer_rejected: bool,
}

pub(crate) async fn observed_probe(
    ep: &Endpoint,
    settings: &Settings,
    mut faults: tokio::sync::watch::Receiver<Option<&'static str>>,
) -> std::result::Result<f64, ProbeFailure> {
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
    Err(ProbeFailure {
        reason: fault.map_or_else(
            || error.to_string(),
            |label| format!("{error}. Ядро во время проверки: {label}"),
        ),
        peer_rejected: matches!(
            fault,
            Some(TLS_CERTIFICATE_ERROR | REALITY_AUTH_ERROR | REALITY_FINGERPRINT_ERROR)
        ),
    })
}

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
            return "туннель закрылся до получения ответа HTTPS";
        }
        if description.contains("tls alert")
            || description.contains("tls handshake")
            || description.contains("received fatal alert")
        {
            return "TLS-рукопожатие с HTTPS-сайтом завершилось ошибкой";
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
            || description.contains("connection reset")
        {
            return "туннель закрылся до получения ответа HTTPS";
        }
        cause = inner.source();
    }
    "не получен ответ HTTPS через профиль"
}

pub(crate) async fn probe_with_client(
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

fn proxy_client(
    ep: &Endpoint,
    timeout: u64,
    builder: reqwest::ClientBuilder,
) -> Result<reqwest::Client> {
    let proxy = reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", ep.port))
        .map_err(|_| anyhow::anyhow!("Не удалось настроить локальный SOCKS5"))?;
    // The browser gateway and a user-selected NekoBox listener have no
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
    let first = request(client, url, ExpectedResponse::NoContent).await;
    let first_error = match first {
        Err(error) if !backups.is_empty() => error,
        result => return result,
    };
    let mut failures = vec![format!("Google: {first_error}")];
    let mut requests = stream::FuturesUnordered::new();
    for &(name, url, expected) in backups {
        requests.push(async move { (name, request(client, url, expected).await) });
    }
    while let Some((name, result)) = requests.next().await {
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
    let mut response = client
        .get(url)
        .send()
        .await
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
    if reason.contains("во время проверки: REALITY:") {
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
pub async fn round(
    paths: CorePaths,
    servers: Vec<Server>,
    settings: Settings,
    limiter: Arc<Semaphore>,
    tx: mpsc::Sender<(u64, Sample)>,
    epoch: u64,
) {
    let concurrency = settings.concurrency;
    stream::iter(servers.into_iter().map(|s| {
        let paths = paths.clone();
        let settings = settings.clone();
        let limiter = limiter.clone();
        async move {
            let _permit = limiter.acquire_owned().await.ok();
            let work = async {
                let (mut core, result) = start_probed(&paths, &s, &settings, false).await?;
                core.stop().await;
                result.map_err(anyhow::Error::msg)
            };
            let budget = Duration::from_secs(4 * settings.timeout_secs + 38);
            let result = match tokio::time::timeout(budget, work).await {
                Ok(result) => result.map_err(|err| err.to_string()),
                Err(_) => Err("Истекло время запуска и проверки профиля".into()),
            };
            (s.id, result, crate::model::now())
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
            diagnostics,
            proxy::{self, Route},
            traffic::Traffic,
        };
        use tokio::sync::watch;
        let xray = PathBuf::from(std::env::var_os("XRAY_BINARY").unwrap());
        fn trusted() -> reqwest::ClientBuilder {
            let pem = std::fs::read(std::env::var_os("VLESS_TEST_CA").unwrap()).unwrap();
            reqwest::Client::builder()
                .add_root_certificate(reqwest::Certificate::from_pem(&pem).unwrap())
        }
        let settings = Settings {
            probe_url: std::env::var("VLESS_TEST_TARGET").unwrap(),
            ..Settings::default()
        };
        let target = url::Url::parse(&settings.probe_url).unwrap();
        let unavailable = target.join("/unavailable").unwrap();
        let success = target.join("/success.txt").unwrap();
        for var in ["VLESS_TEST_URI", "VLESS_TEST_VISION_URI"] {
            let server = crate::subscription::parse_link(&std::env::var(var).unwrap()).unwrap();
            let mut core = Core::start(&xray, &server).await.unwrap();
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
                // Stand in for a second local SOCKS5 listener with the same gateway.
                // The normal client must reject the untrusted target on every route.
                let comparison = diagnostics::compare(
                    paths,
                    server.clone(),
                    settings.clone(),
                    Arc::new(Semaphore::new(1)),
                    port,
                    Some(port),
                )
                .await;
                assert_eq!(comparison.checks.len(), 4);
                for check in comparison.checks {
                    if check.route == "sing-box" && sing.is_none() {
                        assert_eq!(check.result, "Нужна версия");
                        continue;
                    }
                    assert_eq!(check.result, "TLS сайта", "{}", check.route);
                    assert!(check.https_ms.is_none());
                }
                use crate::{
                    failover::{self, Command},
                    model::{Config, State},
                };
                let config = Config {
                    settings: Settings {
                        interval_secs: 5,
                        ..settings.clone()
                    },
                    ..Config::default()
                };
                let state = Arc::new(std::sync::Mutex::new(State::new(config)));
                let (tx, rx) = mpsc::channel(8);
                let worker = tokio::spawn(failover::run_with_local_client(
                    state.clone(),
                    rx,
                    std::env::temp_dir(),
                    xray.clone(),
                    trusted,
                ));
                let wait = |ready: fn(&State) -> bool| {
                    let state = state.clone();
                    async move {
                        tokio::time::timeout(Duration::from_secs(20), async {
                            while !ready(&state.lock().unwrap()) {
                                tokio::time::sleep(Duration::from_millis(100)).await;
                            }
                        })
                        .await
                        .expect("timed out waiting for the local upstream");
                    }
                };
                tx.send(Command::UseNeko(port)).await.unwrap();
                wait(|s| s.neko_ms.is_some()).await;
                {
                    let s = state.lock().unwrap();
                    assert_eq!(s.neko_port, Some(port));
                    assert!(s.route_active() && s.current.is_none() && s.core.is_none());
                    assert!(s.quality.is_empty());
                }
                let client = |scheme: &str, port: u16| {
                    trusted()
                        .no_proxy()
                        .proxy(reqwest::Proxy::all(format!("{scheme}://127.0.0.1:{port}")).unwrap())
                        .pool_max_idle_per_host(0)
                        .timeout(Duration::from_secs(8))
                        .build()
                        .unwrap()
                };
                let socks = client("socks5h", settings.ports.socks);
                let http = client("http", settings.ports.http);
                for c in [&socks, &http] {
                    assert_eq!(c.get(target.clone()).send().await.unwrap().status(), 204);
                }
                #[cfg(windows)]
                crate::browser_fixture::verify_chrome_route("chrome-local-upstream").await;
                tx.send(Command::Disconnect).await.unwrap();
                wait(|s| !s.desired && !s.route_active()).await;
                assert!(socks.get(target.clone()).send().await.is_err());
                tx.send(Command::UseNeko(port)).await.unwrap();
                wait(|s| s.neko_ms.is_some()).await;
                stop.send(true).unwrap();
                gateway.await.unwrap().unwrap();
                wait(|s| !s.desired && !s.route_active()).await;
                assert!(socks.get(target.clone()).send().await.is_err());
                assert!(http.get(target.clone()).send().await.is_err());
                tx.send(Command::Shutdown).await.unwrap();
                worker.await.unwrap();
            }
            core.stop().await;
        }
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
