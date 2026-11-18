use crate::{
    model::{Server, Settings},
    protocol::Core,
    proxy::Endpoint,
};
use anyhow::{ensure, Result};
use futures_util::{stream, StreamExt};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, Semaphore};
use uuid::Uuid;
pub const DEFAULT_PROBE: &str = "https://www.gstatic.com/generate_204";
const BACKUP_PROBE: &str = "https://cp.cloudflare.com/generate_204";
pub type Measurement = std::result::Result<f64, String>;
pub type Sample = (Uuid, Measurement, u64);
pub async fn probe(ep: &Endpoint, s: &Settings) -> Result<f64> {
    let url = url::Url::parse(s.probe_url.trim())
        .map_err(|_| anyhow::anyhow!("Неверный URL проверки"))?;
    ensure!(
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
        "Проверка требует HTTPS"
    );
    let proxy = reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", ep.port))
        .map_err(|_| anyhow::anyhow!("Не удалось настроить локальный SOCKS5"))?
        .basic_auth(&ep.username, &ep.password);
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(s.timeout_secs))
        .build()
        .map_err(|_| anyhow::anyhow!("Не удалось создать клиент HTTPS"))?;
    if s.check_page {
        return request(&client, url.as_str(), true).await;
    }
    let backup = (url.as_str() == DEFAULT_PROBE).then_some(BACKUP_PROBE);
    check_targets(&client, url.as_str(), backup).await
}

async fn check_targets(client: &reqwest::Client, url: &str, backup: Option<&str>) -> Result<f64> {
    let first = request(client, url, false).await;
    match (first, backup) {
        (Err(first), Some(second)) => request(client, second, false)
            .await
            .map_err(|last| anyhow::anyhow!("Основная проверка: {first}. Резервная: {last}")),
        (result, _) => result,
    }
}

async fn request(client: &reqwest::Client, url: &str, check_page: bool) -> Result<f64> {
    let started = Instant::now();
    let mut response = client.get(url).send().await.map_err(|err| {
        if err.is_timeout() {
            anyhow::anyhow!("истекло время ожидания")
        } else {
            anyhow::anyhow!("ошибка соединения через SOCKS5 или TLS")
        }
    })?;
    let status = response.status();
    if check_page && status != reqwest::StatusCode::NO_CONTENT {
        ensure!(status.is_success(), "сайт вернул HTTP {}", status.as_u16());
        let chunk = response
            .chunk()
            .await
            .map_err(|_| anyhow::anyhow!("не удалось прочитать ответ сайта"))?;
        ensure!(chunk.is_some_and(|c| !c.is_empty()), "пустой ответ сайта");
    } else {
        ensure!(
            status == reqwest::StatusCode::NO_CONTENT,
            "получен HTTP {}, ожидался 204",
            status.as_u16()
        );
    }
    Ok(started.elapsed().as_secs_f64() * 1000.0)
}
/// Samples are delivered incrementally, not after the slowest server finishes.
pub async fn round(
    path: PathBuf,
    servers: Vec<Server>,
    settings: Settings,
    limiter: Arc<Semaphore>,
    tx: mpsc::Sender<(u64, Sample)>,
    epoch: u64,
) {
    let concurrency = settings.concurrency;
    stream::iter(servers.into_iter().map(|s| {
        let path = path.clone();
        let settings = settings.clone();
        let limiter = limiter.clone();
        async move {
            let _permit = limiter.acquire_owned().await.ok();
            let work = async {
                let mut core = Core::start(&path, &s)
                    .await
                    .map_err(|_| anyhow::anyhow!("Не удалось запустить профиль в Xray"))?;
                let result = probe(&core.endpoint, &settings).await;
                core.stop().await;
                result
            };
            let budget = Duration::from_secs(2 * settings.timeout_secs + 18);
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
    async fn backup_requires_an_independent_204() {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let first = responder("403 Forbidden", "").await;
        let second = responder("204 No Content", "").await;
        assert!(check_targets(&client, &first, Some(&second)).await.is_ok());
        let custom = responder("200 OK", "").await;
        let err = check_targets(&client, &custom, None).await.unwrap_err();
        assert!(err.to_string().contains("200"));
        assert!(!err.to_string().contains(&custom));
        let page = responder("200 OK", "page content").await;
        assert!(request(&client, &page, true).await.is_ok());
        let empty = responder("200 OK", "").await;
        assert!(request(&client, &empty, true).await.is_err());
    }
}
