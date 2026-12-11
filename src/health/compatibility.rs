//! User-initiated retry with optional same-subscription search. A successful core stays
//! alive so the browser uses the connection settings that passed the probe.
use super::*;
use crate::subscription;

fn matching_peer(selected: &Server, servers: &[Server]) -> Result<Server> {
    let mut peers = servers
        .iter()
        .filter(|s| {
            s.host == selected.host
                && s.port == selected.port
                && s.transport == selected.transport
                && s.security == selected.security
                && s.flow == selected.flow
                && s.encryption == selected.encryption
                && s.mldsa65_verify == selected.mldsa65_verify
                && (s.name == selected.name || (s.user == selected.user && s.sni == selected.sni))
        })
        .collect::<Vec<_>>();
    if peers.len() > 1 {
        peers.retain(|s| s.name == selected.name);
    }
    ensure!(
        peers.len() == 1,
        "Не удалось однозначно определить выбранный сервер"
    );
    Ok(peers[0].clone())
}

fn local_copy(original: &Server, mut variant: Server, label: &str) -> Server {
    variant.id = Uuid::new_v4();
    variant.source = None;
    variant.auto = false;
    variant.custom_name = Some(format!("{} · {label}", original.label()));
    variant.country.clone_from(&original.country);
    variant
}

// Keep a stalled peer from consuming the entire search window. The configured
// HTTPS target, status/body requirements and certificate checks stay intact.
async fn trial(paths: &CorePaths, peer: &Server, settings: &Settings) -> Result<(Core, f64)> {
    // Give each core its own deadline so a stalled sing-box cannot starve Xray.
    let budget = Duration::from_secs(settings.timeout_secs.clamp(4, 8));
    let mut failures = Vec::new();
    for (kind, path) in paths.candidates(settings.core, peer)? {
        let label = kind.label();
        match tokio::time::timeout(budget, connect_verified(kind, path, peer, settings)).await {
            Ok(Ok(verified)) => return Ok(verified),
            Ok(Err(err)) => failures.push(format!("{label}: {err}")),
            Err(_) => failures.push(format!("{label}: истекло время ожидания HTTPS")),
        }
    }
    anyhow::bail!("{}", failures.join(" · "))
}

pub(crate) async fn connect(
    paths: &CorePaths,
    selected: &Server,
    settings: &Settings,
    provider: Option<&Result<subscription::ImportReport>>,
) -> Result<(Core, f64, Option<Server>)> {
    let mut attempts = Vec::new();
    let mut alternate = None;
    if let Some(response) = provider {
        match response
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error}"))
            .and_then(|report| matching_peer(selected, &report.servers))
        {
            Ok(fresh) => {
                let changes = selected.connection_differences(&fresh);
                if changes.is_empty() {
                    attempts.push("Подписка вернула те же параметры".to_owned());
                } else {
                    match trial(paths, &fresh, settings).await {
                        Ok((core, ms)) => {
                            return Ok((core, ms, Some(local_copy(selected, fresh, "Clash.Meta"))))
                        }
                        Err(err) => attempts.push(format!(
                            "Clash.Meta (отличия — {}) · {err}",
                            changes.join(", ")
                        )),
                    }
                    alternate = Some(fresh);
                }
            }
            Err(err) => attempts.push(format!("Clash.Meta — {err}")),
        }
    }

    // Only the explicit compatibility action authorizes a Chrome ClientHello.
    // Keep the entire peer configuration, including SNI, keys and verification.
    let mut chrome = selected.clone();
    chrome.fingerprint = "chrome".into();
    if selected.fingerprint != "chrome"
        && !alternate.as_ref().is_some_and(|s| s.same_endpoint(&chrome))
    {
        match trial(paths, &chrome, settings).await {
            Ok((core, ms)) => {
                return Ok((core, ms, Some(local_copy(selected, chrome, "TLS Chrome"))))
            }
            Err(err) => attempts.push(format!("TLS Chrome · {err}")),
        }
    } else if alternate.is_none() {
        match trial(paths, selected, settings).await {
            Ok((core, ms)) => return Ok((core, ms, None)),
            Err(err) => attempts.push(err.to_string()),
        }
    }
    anyhow::bail!("{}", attempts.join(" · "))
}

pub(crate) struct Verified {
    pub original: Server,
    pub copy: Option<Server>,
}

pub(crate) fn other_peers(selected: &Server, all: &[Server]) -> Vec<Server> {
    all.iter()
        .filter(|s| selected.source.is_some() && s.source == selected.source && s.id != selected.id)
        .cloned()
        .collect()
}

// Fetch once, even when several peers are tested. Keep using the global
// process limit. Dropping this future cancels downloads and all pending cores.
pub(crate) async fn search(
    paths: &CorePaths,
    selected: &Server,
    settings: &Settings,
    address: Option<&str>,
    others: Vec<Server>,
    limiter: Arc<Semaphore>,
) -> Result<(Core, f64, Option<Verified>)> {
    let report = match address {
        Some(url) => Some(subscription::download_meta(url, settings).await),
        None => None,
    };
    let report = report.as_ref();
    let first = {
        let _permit = limiter.acquire().await?;
        connect(paths, selected, settings, report).await
    };
    let failure = match first {
        Ok((core, ms, copy)) => {
            return Ok((
                core,
                ms,
                Some(Verified {
                    original: selected.clone(),
                    copy,
                }),
            ))
        }
        Err(error) if others.is_empty() => return Err(error),
        Err(error) => error,
    };
    let limit = settings.concurrency.clamp(1, 3);
    let mut candidates = stream::iter(others)
        .map(|peer| {
            let limiter = limiter.clone();
            async move {
                let _permit = limiter.acquire_owned().await.ok()?;
                let test = async {
                    // For other peers try the supplied settings first.
                    if let Ok((core, ms)) = trial(paths, &peer, settings).await {
                        return Some((core, ms, None));
                    }
                    if peer.fingerprint == "chrome" && !matches!(report, Some(Ok(_))) {
                        return None;
                    }
                    connect(paths, &peer, settings, report).await.ok()
                };
                let (core, ms, copy) = tokio::time::timeout(Duration::from_secs(50), test)
                    .await
                    .ok()??;
                Some((
                    core,
                    ms,
                    Some(Verified {
                        original: peer,
                        copy,
                    }),
                ))
            }
        })
        .buffer_unordered(limit);
    let search = async {
        while let Some(outcome) = candidates.next().await {
            if outcome.is_some() {
                return outcome;
            }
        }
        None
    };
    match tokio::time::timeout(Duration::from_secs(90), search).await {
        Ok(Some(verified)) => Ok(verified),
        Ok(None) => anyhow::bail!("{failure} · Другие серверы подписки не прошли проверку HTTPS"),
        Err(_) => anyhow::bail!("{failure} · За 90 секунд рабочий сервер не найден"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_scope_excludes_local_and_other_subscription_profiles() {
        let mut selected = subscription::parse_link(
            "vless://00000000-0000-0000-0000-000000000001@edge.test:443?security=tls",
        )
        .unwrap();
        let mut local = selected.clone();
        local.id = Uuid::new_v4();
        assert!(other_peers(&selected, std::slice::from_ref(&local)).is_empty());
        selected.source = Some(Uuid::new_v4());
        let mut eligible = selected.clone();
        eligible.id = Uuid::new_v4();
        let mut foreign = eligible.clone();
        foreign.id = Uuid::new_v4();
        foreign.source = Some(Uuid::new_v4());
        let peers = other_peers(
            &selected,
            &[selected.clone(), local, foreign, eligible.clone()],
        );
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].id, eligible.id);
    }
    #[test]
    fn refuses_ambiguous_names_downgrades_and_changed_peers() {
        let s = subscription::parse_link("vless://00000000-0000-0000-0000-000000000001@edge.test:443?security=tls&flow=xtls-rprx-vision#Same").unwrap();
        let mut rotated = s.clone();
        rotated.user = Uuid::new_v4();
        assert!(matching_peer(&s, &[rotated.clone()]).is_ok());
        assert!(matching_peer(&s, &[s.clone(), rotated.clone()]).is_err());
        let mut other = rotated.clone();
        other.host = "other.test".into();
        assert!(matching_peer(&s, &[other]).is_err());
        rotated.flow.clear();
        assert!(matching_peer(&s, &[rotated]).is_err());
    }
}
