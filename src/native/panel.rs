// Browser-facing view of the current session. Never serialize Config, server
// credentials, subscription URLs or raw network errors to the extension.
use super::{Reply, Request};
use crate::{
    failover::Command,
    model::{ImportFeedback, Mode, State},
};
use serde::Serialize;
use uuid::Uuid;

#[derive(Serialize)]
pub(super) struct Dashboard {
    version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    update: Option<Update>,
    desired: bool,
    main: bool,
    background: bool,
    map_enabled: bool,
    exit_country: Option<String>,
    ready: bool,
    connected: bool,
    current: Option<Uuid>,
    primary: Option<Uuid>,
    mode: Mode,
    auto_options: crate::geography::AutoOptions,
    anchor_country: Option<String>,
    remembered: bool,
    auto_blocked: bool,
    download: f64,
    upload: f64,
    checking: bool,
    importing: bool,
    notice: Option<String>,
    servers: Vec<Profile>,
    subscriptions: Vec<Source>,
    selected_subscription: Option<Uuid>,
    source_choice: bool,
}

#[derive(Serialize)]
struct Update {
    version: String,
    busy: bool,
    installing: bool,
    error: Option<&'static str>,
}

#[derive(Serialize)]
struct Profile {
    id: Uuid,
    name: String,
    auto: bool,
    ms: Option<u32>,
    failed: bool,
    checking: bool,
}

#[derive(Serialize)]
struct Source {
    id: Uuid,
    name: String,
    updated: u64,
    count: usize,
}

fn label(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect()
}

fn snapshot(s: &State, ready: bool) -> Dashboard {
    let servers = s
        .config
        .visible_servers()
        .map(|p| {
            let quality = s.quality.get(&p.id);
            Profile {
                id: p.id,
                name: label(p.label()),
                auto: p.auto,
                ms: quality.and_then(|q| q.current_ms).map(|v| v.round() as u32),
                failed: quality.is_some_and(|q| q.last_check.is_some() && q.current_ms.is_none()),
                checking: s.pending_checks.contains(&p.id),
            }
        })
        .collect();
    let subscriptions = s
        .config
        .subscriptions
        .iter()
        .map(|sub| Source {
            id: sub.id,
            name: label(&sub.name),
            updated: sub.last_success,
            count: s.config.source_count(sub.id),
        })
        .collect();
    let notice = if s.importing {
        None
    } else if let Some(result) = &s.refresh_feedback {
        Some(if result.errors.is_empty() {
            format!(
                "Обновлено подписок — {}. Серверов — {}.",
                result.updated, result.profiles
            )
        } else {
            format!(
                "Не удалось обновить подписок — {}. Подробности в клиенте.",
                result.errors.len()
            )
        })
    } else {
        s.import_feedback.as_ref().map(|result| match result {
            ImportFeedback::Success { count, .. } => format!("Загружено серверов — {count}."),
            ImportFeedback::Failure(_) => "Не удалось импортировать. Проверьте ссылку.".into(),
        })
    };
    Dashboard {
        version: env!("CARGO_PKG_VERSION"),
        update: s.updates.ready.as_ref().map(|package| Update {
            version: package.version.clone(),
            busy: s.updates.busy || s.updates.request || s.importing,
            installing: s.updates.installing,
            error: s
                .updates
                .notice
                .filter(|message| *message != "Клиент обновлён"),
        }),
        desired: s.desired,
        main: s.config.settings.main_chrome,
        background: s.background,
        map_enabled: s.config.settings.map_location,
        exit_country: s
            .current
            .filter(|_| s.desired && s.config.settings.map_location)
            .filter(|_| s.config.settings.main_chrome && s.extension_status() == Some(true))
            .and_then(|id| s.quality.get(&id)?.map_exit.as_ref())
            .map(|loc| loc.country.clone()),
        ready: s.proxy_ready && ready,
        connected: s.desired
            && s.current
                .and_then(|id| s.quality.get(&id))
                .is_some_and(|q| q.current_ms.is_some()),
        current: s.current,
        primary: s.config.primary,
        mode: s.config.mode,
        auto_options: s.config.settings.auto_options,
        anchor_country: s
            .config
            .auto_memory
            .anchor
            .as_ref()
            .map(|loc| loc.country.clone()),
        remembered: s.config.auto_memory.last.is_some(),
        auto_blocked: s.auto_blocked,
        download: s.traffic.vpn.download,
        upload: s.traffic.vpn.upload,
        checking: s.probing,
        importing: s.importing,
        notice,
        servers,
        subscriptions,
        selected_subscription: s.config.selected_subscription,
        source_choice: s.config.has_source_choice(),
    }
}

// Convert extension actions to the very same foreground worker commands.
// Validation and mutation happen together under the worker's state lock.
pub(crate) fn dispatch(
    s: &mut State,
    request: Request,
    ready: bool,
) -> (Reply, bool, Option<Command>) {
    let reject = |message: &str| (Reply::error(message), false, None);
    if !matches!(request, Request::Sync { .. } | Request::Status {}) {
        s.panel_seen = Some(std::time::Instant::now());
    }
    let mut save = false;
    let action = match request {
        Request::Dashboard {} => {
            let mut reply = Reply::ack();
            reply.dashboard = Some(Box::new(snapshot(s, ready)));
            return (reply, false, None);
        }
        Request::InstallUpdate { version } => {
            // The extension can confirm exactly the verified offer it displayed.
            // Paths, URLs and installer arguments only come from the client.
            if s.updates
                .ready
                .as_ref()
                .is_none_or(|p| p.version != version)
            {
                return reject("Нет готового обновления этой версии.");
            }
            if s.importing {
                return reject("Дождитесь обновления подписок.");
            }
            if s.updates.busy || s.updates.request {
                return reject("Обновление уже выполняется.");
            }
            s.updates.begin();
            None
        }
        Request::ShowClient {} => {
            s.panel_map = s.desired && s.config.settings.map_location;
            s.show_window = true;
            None
        }
        Request::Import { text } => {
            if s.importing {
                return reject("Дождитесь обновления подписок.");
            }
            let input = text.trim();
            if input.len() > 65536
                || !(input.starts_with("https://") || input.starts_with("vless://"))
            {
                return reject("Вставьте HTTPS-ссылку на подписку или ссылку VLESS.");
            }
            s.refresh_feedback = None;
            Some(Command::Import(text))
        }
        Request::SelectSubscription { id } => {
            if let Err(message) = s.edit_subscription(id, false) {
                return reject(message);
            }
            save = true;
            None
        }
        Request::DeleteSubscription { id } => {
            if let Err(message) = s.edit_subscription(Some(id), true) {
                return reject(message);
            }
            save = true;
            None
        }
        Request::Refresh { id } => {
            if s.importing {
                return reject("Дождитесь обновления подписок.");
            }
            if !s
                .config
                .subscriptions
                .iter()
                .any(|sub| id.is_none_or(|id| sub.id == id))
            {
                return reject("Подписка не найдена.");
            }
            s.import_feedback = None;
            Some(Command::UpdateSubscriptions(id))
        }
        Request::CheckAll {} => {
            if !ready {
                return reject("Проверьте сетевые ядра в папке клиента.");
            }
            if s.probing {
                return reject("Проверка уже идёт.");
            }
            Some(Command::CheckAll)
        }
        Request::Connect {}
        | Request::Disconnect {}
        | Request::Select { .. }
        | Request::SetMode { .. }
        | Request::SetAuto { .. }
            if s.desired && !s.config.settings.main_chrome =>
        {
            return reject("Подключено отдельное окно. Сначала отключите его в клиенте.");
        }
        Request::Connect {} => {
            if !ready || !s.proxy_ready {
                return reject("Проверьте порты и сетевые ядра в клиенте.");
            }
            if !s.config.can_connect() {
                return reject("Выберите сервер или отметьте серверы для авто.");
            }
            if s.desired {
                return (Reply::ack(), false, None);
            }
            save = !s.config.settings.main_chrome;
            s.config.settings.main_chrome = true;
            s.panel_map = s.config.settings.map_location;
            Some(Command::Connect)
        }
        Request::Disconnect {} => Some(Command::Disconnect),
        Request::AutoPreferences { .. } | Request::ForgetExit {} if s.desired => {
            return reject("Чтобы изменить автовыбор, отключите VPN.");
        }
        Request::AutoPreferences { options } => {
            save = options != s.config.settings.auto_options;
            s.config.settings.auto_options = options;
            None
        }
        Request::ForgetExit {} => {
            s.config.auto_memory = Default::default();
            save = true;
            None
        }
        Request::SetMode { mode } => {
            if s.desired && !s.config.can_connect_in(mode) {
                return reject("Сначала отключитесь и выберите серверы для этого режима.");
            }
            save = mode != s.config.mode;
            s.config.mode = mode;
            None
        }
        Request::Select { id } => {
            if !s.config.visible_servers().any(|p| p.id == id) {
                return reject("Сервер не найден.");
            }
            if s.config.mode == Mode::Automatic {
                return reject("В режиме «Авто» отметьте нужные серверы.");
            }
            if s.config.mode == Mode::Backup
                && !s.config.visible_servers().any(|p| p.id == id && p.auto)
            {
                return reject("Сначала отметьте сервер для автовыбора.");
            }
            save = s.config.primary != Some(id);
            s.config.primary = Some(id);
            None
        }
        Request::SetAuto { id, enabled } => {
            if id.is_some_and(|id| !s.config.visible_servers().any(|p| p.id == id)) {
                return reject("Сервер не найден.");
            }
            if s.desired && !enabled && s.config.mode != Mode::Manual {
                let other =
                    id.is_some_and(|id| s.config.visible_servers().any(|p| p.auto && p.id != id));
                if !other || (s.config.mode == Mode::Backup && s.config.primary == id) {
                    return reject("Оставьте хотя бы один подходящий сервер или отключите VPN.");
                }
            }
            for p in &mut s.config.servers {
                if s.config
                    .selected_subscription
                    .is_none_or(|id| p.source == Some(id))
                    && s.config.settings.shows(p)
                    && id.is_none_or(|id| p.id == id)
                {
                    save |= p.auto != enabled;
                    p.auto = enabled;
                }
            }
            None
        }
        other => {
            let (reply, changed) = super::apply(s, other);
            return (reply, changed, None);
        }
    };
    (Reply::ack(), save, action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Config, Subscription},
        subscription,
    };
    use std::time::{Duration, Instant};

    fn session() -> State {
        let link =
            "vless://11111111-2222-4333-8444-555555555555@private.example?security=tls#Visible";
        let mut config = Config::default();
        let mut visible = subscription::parse_link(link).unwrap();
        visible.public_key = "private-key-fixture".into();
        config.primary = Some(visible.id);
        config.servers.push(visible);
        config
            .servers
            .push(subscription::parse_link(&link.replace("Visible", "LTE")).unwrap());
        config.settings.hide_lte = true;
        config.subscriptions.push(Subscription {
            id: Uuid::new_v4(),
            name: "Source".into(),
            url: "https://provider.test/secret".into(),
            last_attempt: 1,
            last_success: 1,
        });
        let mut s = State::new(config);
        s.proxy_ready = true;
        s
    }

    #[test]
    fn subscription_selection_scopes_bulk_auto_and_deletion_clears_only_owned_records() {
        let mut s = session();
        let first = s.config.subscriptions[0].id;
        let mut second = s.config.subscriptions[0].clone();
        second.id = Uuid::new_v4();
        second.url = "https://second.test/secret".into();
        let id = second.id;
        s.config.subscriptions.push(second);
        s.config.servers[0].source = Some(first);
        let mut other = s.config.servers[0].clone();
        other.id = Uuid::new_v4();
        other.source = Some(id);
        let server = other.id;
        s.config.servers.push(other);
        let mut local = s.config.servers[0].clone();
        local.source = None;
        local.id = Uuid::new_v4();
        s.config.servers.push(local);
        assert!(dispatch(&mut s, Request::SelectSubscription { id: Some(id) }, true).1);
        assert_eq!(s.config.primary, Some(server));
        assert_eq!(snapshot(&s, true).servers.len(), 1);
        assert!(
            dispatch(
                &mut s,
                Request::SetAuto {
                    id: None,
                    enabled: true
                },
                true
            )
            .1
        );
        assert_eq!(s.config.servers.iter().filter(|v| v.auto).count(), 1);
        let saved: Config =
            serde_json::from_slice(&serde_json::to_vec(&s.config).unwrap()).unwrap();
        assert_eq!(saved.selected_subscription, Some(id));
        s.quality.entry(server).or_default();
        s.config.verified.entry(server).or_default();
        s.importing = true;
        assert!(dispatch(&mut s, Request::DeleteSubscription { id }, true)
            .0
            .error
            .is_some());
        s.importing = false;
        s.desired = true;
        assert!(dispatch(&mut s, Request::DeleteSubscription { id }, true)
            .0
            .error
            .is_some());
        s.desired = false;
        assert!(dispatch(&mut s, Request::DeleteSubscription { id }, true).1);
        assert!(!s.quality.contains_key(&server));
        assert!(!s.config.verified.contains_key(&server));
        assert_eq!(s.config.visible_servers().count(), 2);
        assert!(s.config.selected_subscription.is_none());
        assert_eq!(s.config.subscriptions.len(), 1);
        assert!(s.config.visible_servers().any(|v| v.source.is_none()));
        assert!(dispatch(&mut s, Request::DeleteSubscription { id }, true)
            .0
            .error
            .is_some());
    }

    #[test]
    fn dashboard_exposes_only_visible_labels_and_measurements() {
        let mut s = session();
        let id = s.config.primary.unwrap();
        s.quality.entry(id).or_default().current_ms = Some(72.5);
        s.current = Some(id);
        s.desired = true;
        s.traffic.vpn.download = 1728.;
        let (reply, changed, action) = dispatch(&mut s, Request::Dashboard {}, true);
        assert!(!changed && action.is_none() && s.panel_seen.is_some());
        let serialized = serde_json::to_string(&reply).unwrap();
        for secret in ["secret", "private", "11111111-2222", "LTE", "provider.test"] {
            assert!(!serialized.contains(secret));
        }
        let d = reply.dashboard.unwrap();
        assert!(d.connected && d.ready);
        assert_eq!(d.servers.len(), 1);
        assert_eq!(d.servers[0].ms, Some(73));
        assert_eq!(d.download, 1728.);
        assert_eq!(d.subscriptions[0].name, "Source");
    }

    #[test]
    fn consent_is_required_and_only_visible_servers_can_be_enabled() {
        let mut s = session();
        let hidden = s.config.servers[1].id;
        assert!(dispatch(&mut s, Request::Select { id: hidden }, true)
            .0
            .error
            .is_some());
        assert!(
            dispatch(
                &mut s,
                Request::SetMode {
                    mode: Mode::Automatic
                },
                true
            )
            .1
        );
        assert!(dispatch(&mut s, Request::Connect {}, true)
            .0
            .error
            .is_some());
        assert!(!s.config.settings.main_chrome);
        assert!(
            dispatch(
                &mut s,
                Request::SetAuto {
                    id: None,
                    enabled: true
                },
                true
            )
            .1
        );
        assert!(s.config.servers[0].auto && !s.config.servers[1].auto);
        let (reply, changed, action) = dispatch(&mut s, Request::Connect {}, true);
        assert!(reply.error.is_none() && changed && s.config.settings.main_chrome);
        assert!(s.panel_map && !s.show_window);
        assert!(matches!(action, Some(Command::Connect)));
        s.desired = true;
        assert!(dispatch(
            &mut s,
            Request::SetAuto {
                id: None,
                enabled: false
            },
            true
        )
        .0
        .error
        .is_some());
        assert!(matches!(
            dispatch(&mut s, Request::Disconnect {}, true).2,
            Some(Command::Disconnect)
        ));
    }

    #[test]
    fn panel_does_not_take_over_a_separate_browser() {
        let mut s = session();
        s.desired = true;
        for cmd in [
            Request::Connect {},
            Request::Disconnect {},
            Request::SetMode { mode: Mode::Backup },
        ] {
            let (reply, saved, action) = dispatch(&mut s, cmd, true);
            assert!(reply.error.is_some() && !saved && action.is_none());
        }
        assert!(!s.config.settings.main_chrome);
    }

    #[test]
    fn panel_uses_the_existing_import_refresh_and_probe_workers() {
        let mut s = session();
        assert!(dispatch(
            &mut s,
            Request::Import {
                text: "http://example.test/".into()
            },
            true
        )
        .0
        .error
        .is_some());
        assert!(matches!(
            dispatch(
                &mut s,
                Request::Import {
                    text: "https://example.test/".into()
                },
                true
            )
            .2,
            Some(Command::Import(_))
        ));
        let id = s.config.subscriptions[0].id;
        assert!(
            matches!(dispatch(&mut s, Request::Refresh {id:Some(id)}, true).2, Some(Command::UpdateSubscriptions(Some(v))) if v==id)
        );
        assert!(matches!(
            dispatch(&mut s, Request::CheckAll {}, true).2,
            Some(Command::CheckAll)
        ));
        s.importing = true;
        assert!(dispatch(&mut s, Request::Refresh { id: None }, true)
            .0
            .error
            .is_some());
    }

    #[test]
    fn heartbeat_only_keeps_an_active_session_alive() {
        let mut s = session();
        s.background = true;
        let old = Instant::now() - Duration::from_secs(31);
        dispatch(
            &mut s,
            Request::Sync {
                applied_port: None,
                extension_version: None,
                scope: Default::default(),
            },
            true,
        );
        assert!(s.background_idle(old));
        s.desired = true;
        assert!(!s.background_idle(old));
        s.extension_seen = Some((old, true));
        assert!(s.background_idle(old));
        s.importing = true;
        assert!(!s.background_idle(old));
        s.importing = false;
        dispatch(&mut s, Request::Dashboard {}, true);
        assert!(!s.background_idle(old));
        dispatch(&mut s, Request::ShowClient {}, true);
        assert!(s.show_window);
    }
    #[test]
    fn panel_can_only_confirm_a_verified_current_offer_once() {
        let mut s = session();
        s.background = true;
        let confirm = |s: &mut State, version: &str| {
            dispatch(
                s,
                Request::InstallUpdate {
                    version: version.into(),
                },
                true,
            )
            .0
            .error
        };
        assert!(serde_json::to_value(snapshot(&s, true))
            .unwrap()
            .get("update")
            .is_none());
        assert!(confirm(&mut s, "42.0.0").is_some());
        s.updates.ready = Some(crate::updates::fixture());
        let reply = serde_json::to_string(&snapshot(&s, true)).unwrap();
        assert!(
            reply.contains("42.0.0")
                && !reply.contains("fixture.zip")
                && !reply.contains(&"0".repeat(64))
        );
        assert!(confirm(&mut s, "41.0.0").is_some());
        s.importing = true;
        assert!(confirm(&mut s, "42.0.0").is_some());
        s.importing = false;
        assert!(!s.updates.install);
        assert!(confirm(&mut s, "42.0.0").is_none());
        assert!(s.updates.install && s.updates.installing && !s.show_window);
        s.panel_seen = None;
        assert!(!s.background_idle(Instant::now() - Duration::from_secs(31)));
        assert!(confirm(&mut s, "42.0.0").is_some());
        assert!(serde_json::from_str::<Request>(
            r#"{"command":"install_update","version":"42.0.0","path":"other.zip"}"#
        )
        .is_err());
    }
}
