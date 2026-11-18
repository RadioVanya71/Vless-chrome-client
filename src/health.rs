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
pub type Sample = (Uuid, Option<f64>, u64);
pub async fn probe(ep: &Endpoint, s: &Settings) -> Result<f64> {
    let url =
        url::Url::parse(&s.probe_url).map_err(|_| anyhow::anyhow!("Неверный URL проверки"))?;
    ensure!(
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
        "Проверка требует HTTPS"
    );
    let proxy = reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", ep.port))?
        .basic_auth(&ep.username, &ep.password);
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(s.timeout_secs))
        .build()?;
    let started = Instant::now();
    let response = client.get(url).send().await?;
    ensure!(
        response.status() == reqwest::StatusCode::NO_CONTENT,
        "Endpoint должен вернуть HTTP 204"
    );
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
                let mut core = Core::start(&path, &s).await?;
                let result = probe(&core.endpoint, &settings).await;
                core.stop().await;
                result
            };
            let result =
                tokio::time::timeout(Duration::from_secs(settings.timeout_secs + 16), work)
                    .await
                    .ok()
                    .and_then(Result::ok);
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
