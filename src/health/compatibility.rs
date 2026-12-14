//! One connection path for the server list, browser and automatic mode.
//! Share format negotiation across probes and connections for the same subscription.
use super::*;
use crate::{
    model::{Config, VerifiedRoute},
    subscription,
};
use std::collections::HashMap;
use tokio::sync::OnceCell;

fn matching_peer(selected: &Server, servers: &[Server]) -> Result<Server> {
    let mut peers = servers
        .iter()
        .filter(|s| {
            s.same_peer(selected)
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

struct Provider {
    url: String,
    response: OnceCell<(Instant, Result<subscription::ImportReport>)>,
}

// Keep full provider responses in memory only. Do not fetch a subscription
// on every monitoring interval, even if several of its servers are down.
#[derive(Default)]
pub(crate) struct Providers(HashMap<Uuid, Arc<Provider>>);

impl Providers {
    pub fn plan(&mut self, cfg: &Config) -> Plan {
        self.0.retain(|id, entry| {
            cfg.subscriptions
                .iter()
                .any(|s| s.id == *id && s.url == entry.url)
                && entry.response.get().is_none_or(|(at, result)| {
                    result.is_ok() || at.elapsed() < Duration::from_secs(120)
                })
        });
        for sub in &cfg.subscriptions {
            self.0.entry(sub.id).or_insert_with(|| {
                Arc::new(Provider {
                    url: sub.url.clone(),
                    response: OnceCell::new(),
                })
            });
        }
        Plan {
            verified: cfg.verified.clone(),
            providers: self.0.clone(),
        }
    }
}

pub(crate) struct Plan {
    verified: HashMap<Uuid, VerifiedRoute>,
    providers: HashMap<Uuid, Arc<Provider>>,
}

pub(crate) type Connection = (Core, f64, VerifiedRoute);

impl Plan {
    pub async fn connect(
        &self,
        paths: &CorePaths,
        original: &Server,
        settings: &Settings,
    ) -> Result<Connection> {
        let hint = self.verified.get(&original.id);
        let saved = hint
            .and_then(|r| r.profile.as_ref())
            .filter(|s| s.same_peer(original));
        let peer = saved.unwrap_or(original);
        let first = trial(paths, peer, settings, hint).await;
        let mut errors = match first {
            Ok(connected) => return Ok(remember(original, peer, connected)),
            Err(err) => vec![err.to_string()],
        };
        if saved.is_some() && !original.same_endpoint(peer) {
            match trial(paths, original, settings, None).await {
                Ok(connected) => return Ok(remember(original, original, connected)),
                Err(err) => errors.push(format!("Профиль подписки · {err}")),
            }
        }

        // No guessed identities. The alternative must be an unambiguous
        // record for this same peer in the user's own HTTPS subscription.
        let mut alternate = None;
        if let Some(provider) = original.source.and_then(|id| self.providers.get(&id)) {
            let response = provider
                .response
                .get_or_init(|| async {
                    let result = subscription::download_meta(&provider.url, settings).await;
                    (Instant::now(), result)
                })
                .await;
            match &response.1 {
                Ok(report) => {
                    if let Ok(candidate) = matching_peer(original, &report.servers) {
                        if !original.same_endpoint(&candidate) && !peer.same_endpoint(&candidate) {
                            match trial(paths, &candidate, settings, None).await {
                                Ok(connected) => {
                                    return Ok(remember(original, &candidate, connected))
                                }
                                Err(err) => errors.push(format!("Clash.Meta · {err}")),
                            }
                            alternate = Some(candidate);
                        }
                    }
                }
                Err(err) => errors.push(format!("Формат подписки · {err}")),
            }
        }
        if settings.allow_chrome_tls && original.fingerprint != "chrome" {
            let mut chrome = original.clone();
            chrome.fingerprint = "chrome".into();
            if !peer.same_endpoint(&chrome)
                && !alternate.as_ref().is_some_and(|s| s.same_endpoint(&chrome))
            {
                match trial(paths, &chrome, settings, None).await {
                    Ok(connected) => return Ok(remember(original, &chrome, connected)),
                    Err(err) => errors.push(format!("TLS Chrome · {err}")),
                }
            }
        }
        if can_retry_addresses(peer, settings) {
            if let Ok(candidates) = paths.candidates(settings.core, peer) {
                let addresses = peer_addresses(peer).await;
                if let Ok(Some(outcome)) = tokio::time::timeout(
                    Duration::from_secs(12),
                    retry_addresses(&candidates, peer, settings, &addresses),
                )
                .await
                {
                    return Ok(remember(original, peer, outcome));
                }
            }
        }
        let status = peer_diagnostic(original, settings).await;
        anyhow::bail!("{status}. {}", errors.join(" · "))
    }
}

type Attempt = (Core, f64, Option<std::net::IpAddr>);

fn remember(original: &Server, peer: &Server, (core, ms, address): Attempt) -> Connection {
    let route = VerifiedRoute {
        core: Some(core.kind),
        profile: (!peer.same_endpoint(original)).then(|| peer.clone()),
        address,
    };
    (core, ms, route)
}

async fn trial(
    paths: &CorePaths,
    peer: &Server,
    settings: &Settings,
    hint: Option<&VerifiedRoute>,
) -> Result<Attempt> {
    let mut candidates = paths.candidates(settings.core, peer)?;
    if let Some(preferred) = hint.and_then(|v| v.core) {
        candidates.sort_by_key(|(kind, _)| *kind != preferred);
    }
    let budget = Duration::from_secs(settings.timeout_secs.clamp(2, 30) + 1);
    // IP hints are only used in this session and only while DNS still
    // returns that address. Never change the TLS identity.
    if let Some(ip) = hint
        .and_then(|v| v.address)
        .filter(|_| can_retry_addresses(peer, settings))
    {
        if peer_addresses(peer).await.contains(&ip) {
            let mut pinned = peer.clone();
            pinned.host = ip.to_string();
            if let Some(&(kind, path)) = candidates.first() {
                if let Ok(Ok((core, ms))) =
                    tokio::time::timeout(budget, connect_verified(kind, path, &pinned, settings))
                        .await
                {
                    return Ok((core, ms, Some(ip)));
                }
            }
        }
    }
    let mut failures = Vec::new();
    for (kind, path) in candidates {
        let label = kind.label();
        match tokio::time::timeout(budget, connect_verified(kind, path, peer, settings)).await {
            Ok(Ok((core, ms))) => return Ok((core, ms, None)),
            Ok(Err(err)) => failures.push(format!("{label}: {err}")),
            Err(_) => failures.push(format!("{label}: истекло время ожидания HTTPS")),
        }
    }
    anyhow::bail!("{}", failures.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_subscription_shares_one_request_but_rotation_invalidates_it() {
        let id = Uuid::new_v4();
        let mut cfg = Config::default();
        cfg.subscriptions.push(crate::model::Subscription {
            id,
            name: "test".into(),
            url: "https://provider.test/a".into(),
            last_attempt: 0,
            last_success: 0,
        });
        let mut cache = Providers::default();
        let first = cache.plan(&cfg);
        let same = cache.plan(&cfg);
        assert!(Arc::ptr_eq(&first.providers[&id], &same.providers[&id]));
        cfg.subscriptions[0].url = "https://provider.test/b".into();
        let changed = cache.plan(&cfg);
        assert!(!Arc::ptr_eq(&changed.providers[&id], &first.providers[&id]));
        assert!(changed.providers[&id]
            .response
            .set((
                Instant::now() - Duration::from_secs(121),
                Err(anyhow::anyhow!("offline"))
            ))
            .is_ok());
        let retry = cache.plan(&cfg);
        assert!(retry.providers[&id].response.get().is_none());
        cfg.subscriptions.clear();
        assert!(cache.plan(&cfg).providers.is_empty());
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
