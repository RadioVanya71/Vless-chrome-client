//! An explicit comparison never publishes a route, edits profiles or changes
//! failover history. Export only known categories, never process output or URLs.
use crate::{
    health,
    model::{Server, Settings, State},
    protocol::{CoreChoice, CorePaths, SIGNS},
    proxy::Endpoint,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Serialize)]
pub(crate) struct Check {
    pub route: &'static str,
    pub https_ms: Option<u64>,
    pub result: &'static str,
}

impl Check {
    fn new(route: &'static str, result: anyhow::Result<f64>) -> Self {
        match result {
            Ok(ms) => Self {
                route,
                https_ms: Some(ms.round() as u64),
                result: "HTTPS OK",
            },
            Err(e) => Self {
                route,
                https_ms: None,
                result: detail(&e.to_string()),
            },
        }
    }
}

pub(crate) struct Comparison {
    pub profile: Uuid,
    pub checks: Vec<Check>,
}

async fn via_port(port: u16, settings: &Settings) -> anyhow::Result<f64> {
    let ep = Endpoint {
        port,
        username: String::new(),
        password: String::new(),
    };
    health::probe(&ep, settings).await
}

pub(crate) async fn compare(
    paths: CorePaths,
    server: Server,
    settings: Settings,
    limiter: Arc<Semaphore>,
    neko_port: u16,
    gateway: Option<u16>,
) -> Comparison {
    // Use the exact same HTTPS targets, trust store, validation and timeout.
    // Avoid competing with the active profile and spawning extra cores in parallel.
    let mut checks = Vec::new();
    for (name, port) in [("NekoBox", Some(neko_port)), ("SOCKS5 клиента", gateway)] {
        if let Some(port) = port {
            let _permit = limiter.acquire().await.ok();
            checks.push(Check::new(name, via_port(port, &settings).await));
        }
    }
    let candidates: &[(&str, CoreChoice)] = if settings.core.uses_doh(&server) {
        &[("sing-box · doh.pub", CoreChoice::SingBoxDoh)]
    } else {
        &[
            ("sing-box", CoreChoice::SingBox),
            ("Xray", CoreChoice::Xray),
        ]
    };
    for &(name, choice) in candidates {
        let _permit = limiter.acquire().await.ok();
        let options = Settings {
            core: choice,
            ..settings.clone()
        };
        let result = match health::start_probed(&paths, &server, &options, false).await {
            Ok((mut core, result)) => {
                core.stop().await;
                Ok(result)
            }
            Err(e) => Err(e),
        };
        checks.push(Check::new(name, result));
    }
    Comparison {
        profile: server.id,
        checks,
    }
}

fn detail(error: &str) -> &'static str {
    if let Some(label) = SIGNS
        .iter()
        .map(|(_, label)| *label)
        .find(|label| error.contains(label))
    {
        return label;
    }
    for label in [
        "SOCKS5: ошибка авторизации",
        "SOCKS5: узел недоступен",
        "SOCKS5: сеть недоступна",
        "SOCKS5: соединение отклонено",
        "SOCKS5: ошибка на стороне прокси",
        "TLS-рукопожатие с HTTPS-сайтом завершилось ошибкой",
        "ошибка конфигурации или порт не открылся",
        "Неверный URL проверки",
        "Проверка требует HTTPS",
        "Не удалось запустить",
        "Нужна версия",
    ] {
        if error.contains(label) {
            return label;
        }
    }
    health::short_reason(error)
}

fn peer(error: &str) -> Option<&'static str> {
    [
        "TCP доступен",
        "TCP-порт недоступен",
        "Таймаут TCP",
        "Таймаут DNS сервера",
        "Резолвер sing-box — doh.pub",
        "DNS сервера недоступен",
        "DNS сервера доступен, транспорт QUIC использует UDP",
    ]
    .into_iter()
    .find(|msg| error.starts_with(msg))
}

fn cores(error: &str) -> BTreeMap<&'static str, &'static str> {
    let mut result = BTreeMap::new();
    for part in error.split(" · ") {
        for name in ["sing-box", "Xray"] {
            if let Some((_, cause)) = part.split_once(&format!("{name}: ")) {
                result.insert(name, detail(cause));
            }
        }
    }
    result
}

fn unavailable(error: &str) -> &'static str {
    for label in [
        "Отключение проверки TLS запрещено",
        "Нужен TLS или REALITY",
        "Неверный UUID",
        "Ссылка содержит неподдерживаемые параметры",
        "Неподдерживаемый транспорт",
        "Неподдерживаемый VLESS encryption",
        "Ожидается VLESS-ссылка",
        "Неподдерживаемый отпечаток TLS для REALITY",
        "Неверный REALITY key",
        "Неверный short ID",
        "Профиль содержит неподдерживаемые параметры",
        "Vision поддерживается только на TCP",
        "Повторяющийся параметр",
        "В ссылке указаны разные имена сервера TLS",
    ] {
        if error.ends_with(label) {
            return label;
        }
    }
    "Другая ошибка импорта"
}

fn profile_info(server: &Server) -> Value {
    // fp on a TLS URI may be an arbitrary string. Never echo it.
    let fp = match server.fingerprint.as_str() {
        "" => "default",
        "none" | "chrome" | "firefox" | "safari" | "ios" | "edge" | "qq" | "random"
        | "randomized" | "randomizednoalpn" | "360" | "android" => &server.fingerprint,
        _ => "other",
    };
    json!({
        "transport":server.transport, "security":server.security,
        "vision":server.flow.starts_with("xtls-rprx-vision"),
        "fp":fp, "server_is_ip":server.host.parse::<std::net::IpAddr>().is_ok(),
        "separate_sni":server.host != server.sni, "alpn_set":!server.alpn.is_empty(),
        "empty_uuid":server.user.is_nil(), "from_subscription":server.source.is_some(),
    })
}

pub(crate) fn report(s: &State, selected_only: bool) -> Value {
    let servers = s.config.visible_servers().collect::<Vec<_>>();
    let index = |id| servers.iter().position(|v| Some(v.id) == id).map(|i| i + 1);
    let selected = s.current.or(s.config.primary);
    let mut profiles = Vec::new();
    for (i, server) in servers.iter().enumerate() {
        if selected_only && Some(server.id) != selected {
            continue;
        }
        let mut row = profile_info(server);
        row["profile"] = json!(i + 1);
        row["auto"] = json!(server.auto);
        if let Some(route) = s.config.verified.get(&server.id) {
            row["last_verified_core"] = json!(route.core.map(|kind| kind.label()));
            if let Some(profile) = &route.profile {
                row["verified_changes"] = json!(server.connection_differences(profile));
            }
        }
        if let Some(q) = s.quality.get(&server.id) {
            row["https_ms"] = json!(q.current_ms);
            row["error_rate"] = json!(q.error_rate());
            row["jitter_ms"] = json!(q.jitter());
            if let Some(error) = &q.last_error {
                row["diagnostic"] = json!(health::short_reason(error));
                row["peer"] = json!(peer(error));
                row["cores"] = json!(cores(error));
            }
        }
        profiles.push(row);
    }
    let mut reasons = BTreeMap::new();
    for profile in s.config.visible_unavailable() {
        *reasons
            .entry(unavailable(&profile.reason))
            .or_insert(0usize) += 1;
    }
    let comparison = s
        .comparison
        .as_ref()
        .filter(|v| Some(v.profile) == selected)
        .map(|v| &v.checks);
    json!({
        "version":env!("CARGO_PKG_VERSION"), "platform":std::env::consts::OS,
        "core":s.core.map(|c| c.label()), "core_choice":s.config.settings.core,
        "active_profile":index(s.current), "primary_profile":index(s.config.primary),
        "connection_requested":s.desired, "mode":s.config.mode,
        "auto_enabled":servers.iter().filter(|v| v.auto).count(),
        "sing_box_ready":s.cores[0], "xray_ready":s.cores[1],
        "ports":s.active_ports, "profiles":profiles, "comparison":comparison,
        "custom_probe":s.config.settings.probe_url.trim() != health::DEFAULT_PROBE || s.config.settings.check_page,
        "hide_lte":s.config.settings.hide_lte, "unavailable_profiles":s.config.visible_unavailable().count(), "unavailable_reasons":reasons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Config, UnavailableProfile},
        subscription::parse_link,
    };

    #[test]
    fn report_separates_core_faults_without_leaking_provider_or_process_text() {
        let server = parse_link("vless://00000000-0000-0000-0000-000000000001@hidden.invalid?security=tls&fp=hiddenvalue#hidden").unwrap();
        let id = server.id;
        let mut state = State::new(Config {
            primary: Some(id),
            servers: vec![server.clone()],
            unavailable_profiles: vec![UnavailableProfile {
                id,
                source: None,
                label: "hidden".into(),
                address: "hidden".into(),
                reason: "Запись 1: Отключение проверки TLS запрещено".into(),
            }],
            ..Config::default()
        });
        state.config.settings.probe_url = "https://hidden.invalid/secret".into();
        state.quality.entry(id).or_default().last_error = Some(
            "TCP доступен. sing-box: hidden SOCKS5: узел недоступен · Xray: hidden. Ядро во время проверки: VLESS: нет первого байта ответа".into());
        let report = report(&state, false);
        let row = &report["profiles"][0];
        assert_eq!(row["auto"], false);
        assert_eq!(report["auto_enabled"], 0);
        assert_eq!(row["cores"]["sing-box"], "SOCKS5: узел недоступен");
        assert_eq!(row["cores"]["Xray"], "VLESS: нет первого байта ответа");
        assert_eq!(row["peer"], "TCP доступен");
        assert_eq!(
            report["unavailable_reasons"]["Отключение проверки TLS запрещено"],
            1
        );
        let output = report.to_string();
        for secret in [
            "hidden",
            "secret",
            &id.to_string(),
            &server.user.to_string(),
        ] {
            assert!(!output.contains(secret));
        }
    }
}
