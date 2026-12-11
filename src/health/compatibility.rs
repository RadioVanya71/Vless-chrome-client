//! User-initiated retry of the selected peer only. A successful core stays
//! alive so the browser uses the connection settings that passed the probe.
use super::*;
use crate::subscription;

fn matching_peer(selected: &Server, servers: Vec<Server>) -> Result<Server> {
    let mut peers = servers
        .into_iter()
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
    Ok(peers.remove(0))
}

fn local_copy(original: &Server, mut variant: Server, label: &str) -> Server {
    variant.id = Uuid::new_v4();
    variant.source = None;
    variant.auto = false;
    variant.custom_name = Some(format!("{} · {label}", original.label()));
    variant.country.clone_from(&original.country);
    variant
}

pub(crate) async fn connect(
    paths: &CorePaths,
    selected: &Server,
    settings: &Settings,
    subscription_url: Option<&str>,
) -> Result<(Core, f64, Option<Server>)> {
    let mut attempts = Vec::new();
    let mut alternate = None;
    if let Some(address) = subscription_url {
        match subscription::download_meta(address, settings)
            .await
            .and_then(|report| matching_peer(selected, report.servers))
        {
            Ok(fresh) => {
                let changes = selected.connection_differences(&fresh);
                if changes.is_empty() {
                    attempts.push("Подписка вернула те же параметры".to_owned());
                } else {
                    match start_probed(paths, &fresh, settings, false).await {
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
        match start_probed(paths, &chrome, settings, false).await {
            Ok((core, ms)) => {
                return Ok((core, ms, Some(local_copy(selected, chrome, "TLS Chrome"))))
            }
            Err(err) => attempts.push(format!("TLS Chrome · {err}")),
        }
    } else if alternate.is_none() {
        match start_probed(paths, selected, settings, false).await {
            Ok((core, ms)) => return Ok((core, ms, None)),
            Err(err) => attempts.push(err.to_string()),
        }
    }
    anyhow::bail!("{}", attempts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_ambiguous_names_downgrades_and_changed_peers() {
        let s = subscription::parse_link("vless://00000000-0000-0000-0000-000000000001@edge.test:443?security=tls&flow=xtls-rprx-vision#Same").unwrap();
        let mut rotated = s.clone();
        rotated.user = Uuid::new_v4();
        assert!(matching_peer(&s, vec![rotated.clone()]).is_ok());
        assert!(matching_peer(&s, vec![s.clone(), rotated.clone()]).is_err());
        let mut other = rotated.clone();
        other.host = "other.test".into();
        assert!(matching_peer(&s, vec![other]).is_err());
        rotated.flow.clear();
        assert!(matching_peer(&s, vec![rotated]).is_err());
    }
}
