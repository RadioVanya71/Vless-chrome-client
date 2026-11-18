//! Provider data is never passed through as arbitrary Xray configuration.
use crate::model::{Config, Server, UnavailableProfile};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose as b64, Engine};
use futures_util::StreamExt;
use percent_encoding::percent_decode_str;
use std::{collections::HashMap, time::Duration};
use url::Url;
use uuid::Uuid;
const LIMIT: usize = 2 * 1024 * 1024;
pub fn parse_link(input: &str) -> Result<Server> {
    ensure!(input.len() <= 16384, "Ссылка слишком длинная");
    let u = Url::parse(input).map_err(|_| anyhow::anyhow!("Некорректная ссылка"))?;
    ensure!(
        u.scheme() == "vless" && u.password().is_none(),
        "Ожидается VLESS-ссылка"
    );
    ensure!(
        u.path().is_empty() || u.path() == "/",
        "Неподдерживаемый путь ссылки"
    );
    let host = u
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("Нет адреса сервера"))?
        .trim_matches(['[', ']'])
        .to_owned();
    let port = u.port().unwrap_or(443);
    ensure!(port > 0, "Неверный порт");
    let user = Uuid::parse_str(u.username()).map_err(|_| anyhow::anyhow!("Неверный UUID"))?;
    let mut q = HashMap::new();
    for (k, v) in u.query_pairs() {
        ensure!(!q.contains_key(k.as_ref()), "Повторяющийся параметр");
        ensure!(
            [
                "type",
                "security",
                "encryption",
                "sni",
                "serverName",
                "peer",
                "fp",
                "pbk",
                "sid",
                "flow",
                "path",
                "host",
                "serviceName",
                "authority",
                "mode",
                "alpn",
                "spx",
                "pqv",
                "headerType",
                "allowInsecure",
                "insecure"
            ]
            .contains(&k.as_ref()),
            "Ссылка содержит неподдерживаемые параметры"
        );
        q.insert(k.into_owned(), v.into_owned());
    }
    let get = |k: &str, d: &str| q.get(k).cloned().unwrap_or_else(|| d.to_owned());
    ensure!(
        get("encryption", "none") == "none",
        "VLESS Encryption не поддерживается"
    );
    ensure!(
        get("headerType", "none") == "none",
        "TCP header не поддерживается"
    );
    for k in ["allowInsecure", "insecure"] {
        ensure!(
            matches!(get(k, "0").as_str(), "0" | "false"),
            "Отключение проверки TLS запрещено"
        );
    }
    let transport = match get("type", "tcp").as_str() {
        "tcp" | "raw" => "tcp",
        "ws" => "ws",
        "grpc" => "grpc",
        _ => bail!("Неподдерживаемый транспорт"),
    }
    .to_owned();
    let security = get("security", "none");
    ensure!(
        ["tls", "reality"].contains(&security.as_str()),
        "Нужен TLS или REALITY"
    );
    let flow = get("flow", "");
    ensure!(
        flow.is_empty() || (flow == "xtls-rprx-vision" && transport == "tcp"),
        "Vision поддерживается только на TCP"
    );
    let public_key = get("pbk", "");
    let short_id = get("sid", "");
    let ws_host = get("host", "");
    let mut explicit_names = ["peer", "sni", "serverName"]
        .iter()
        .filter_map(|key| q.get(*key).map(String::as_str))
        .filter(|name| !name.is_empty());
    let explicit = explicit_names.next();
    ensure!(
        explicit_names.all(|other| Some(other) == explicit),
        "В ссылке указаны разные имена сервера TLS"
    );
    let ws_domain = ws_host.split(':').next().unwrap_or_default();
    let ws_uses_ip = transport == "ws"
        && security == "tls"
        && host.parse::<std::net::IpAddr>().is_ok()
        && matches!(url::Host::parse(ws_domain), Ok(url::Host::Domain(_)));
    let sni = explicit
        .unwrap_or(if ws_uses_ip { ws_domain } else { &host })
        .to_owned();
    let fingerprint = q
        .get("fp")
        .filter(|fp| !fp.is_empty())
        .cloned()
        .unwrap_or_else(|| "chrome".into());
    let mode = get("mode", "gun");
    ensure!(
        ["gun", "multi"].contains(&mode.as_str()),
        "Неподдерживаемый gRPC mode"
    );
    let name = percent_decode_str(u.fragment().unwrap_or(&host))
        .decode_utf8_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    let mut server = Server {
        id: Uuid::new_v4(),
        name,
        custom_name: None,
        auto: false,
        source: None,
        host,
        port,
        user,
        security,
        transport,
        sni,
        fingerprint,
        public_key,
        short_id,
        flow,
        path: get("path", "/"),
        ws_host,
        service_name: get("serviceName", ""),
        authority: get("authority", ""),
        multi_mode: mode == "multi",
        alpn: get("alpn", "")
            .split(',')
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect(),
        spider_x: get("spx", "/"),
        mldsa65_verify: get("pqv", ""),
    };
    normalize_security(&mut server)?;
    Ok(server)
}

fn normalize_security(s: &mut Server) -> Result<()> {
    if s.security == "tls" && !s.public_key.is_empty() {
        s.security = "reality".into();
    }
    if s.security != "reality" {
        return Ok(());
    }
    ensure!(s.transport != "ws", "REALITY/WS не поддерживается");
    ensure!(
        b64::URL_SAFE_NO_PAD
            .decode(&s.public_key)
            .is_ok_and(|v| v.len() == 32),
        "Неверный REALITY key"
    );
    let valid_sid = |sid: &str| {
        let len = sid.len();
        len <= 16 && len.is_multiple_of(2) && sid.bytes().all(|b| b.is_ascii_hexdigit())
    };
    ensure!(s.short_id.split(',').all(valid_sid), "Неверный short ID");
    if let Some(end) = s.short_id.find(',') {
        s.short_id.truncate(end);
    }
    ensure!(!s.sni.is_empty(), "Пустое имя сервера SNI для REALITY");
    ensure!(
        matches!(
            s.fingerprint.as_str(),
            "chrome" | "firefox" | "safari" | "ios" | "edge" | "qq" | "random" | "randomized"
        ),
        "Неподдерживаемый отпечаток TLS для REALITY"
    );
    Ok(())
}

pub fn normalize_saved_profiles(c: &mut Config) {
    c.servers
        .retain_mut(|server| match normalize_security(server) {
            Ok(()) => true,
            Err(err) => {
                c.unavailable_profiles.push(UnavailableProfile {
                    id: server.id,
                    source: server.source,
                    label: server.label().into(),
                    address: format!("{}:{}", server.host, server.port),
                    reason: err.to_string(),
                });
                if c.primary == Some(server.id) {
                    c.primary = None;
                }
                false
            }
        });
}
pub struct ImportReport {
    pub servers: Vec<Server>,
    pub unavailable: Vec<UnavailableProfile>,
}

impl From<Vec<Server>> for ImportReport {
    fn from(servers: Vec<Server>) -> Self {
        Self {
            servers,
            unavailable: Vec::new(),
        }
    }
}

pub fn parse(input: &str) -> Result<Vec<Server>> {
    Ok(parse_entries(input, false)?.servers)
}

pub fn parse_manual(input: &str) -> Result<ImportReport> {
    parse_entries(input, true)
}

fn parse_entries(input: &str, show_unavailable: bool) -> Result<ImportReport> {
    ensure!(input.len() <= LIMIT, "Подписка слишком большая");
    let input = input.trim().trim_start_matches('\u{feff}');
    ensure!(
        !input.starts_with("http://"),
        "Ссылка на подписку должна начинаться с https://"
    );
    ensure!(
        !input.starts_with('<'),
        "Получена веб-страница вместо подписки"
    );
    let decoded;
    let is_link_list = input.starts_with("vless://")
        || (show_unavailable
            && input
                .lines()
                .any(|line| line.trim_start().starts_with("vless://")));
    let body = if is_link_list || input.starts_with('[') || input.starts_with('{') {
        input
    } else {
        let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = [
            b64::STANDARD,
            b64::STANDARD_NO_PAD,
            b64::URL_SAFE,
            b64::URL_SAFE_NO_PAD,
        ]
        .iter()
        .find_map(|e| e.decode(&compact).ok())
        .ok_or_else(|| anyhow::anyhow!("Неподдерживаемый формат"))?;
        decoded = String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("Подписка не UTF-8"))?;
        decoded.trim()
    };
    let links: Vec<String> = if body.starts_with('[') || body.starts_with('{') {
        let v: serde_json::Value =
            serde_json::from_str(body).map_err(|_| anyhow::anyhow!("Неверный JSON"))?;
        let a = v
            .as_array()
            .or_else(|| v.get("links").and_then(|x| x.as_array()))
            .ok_or_else(|| anyhow::anyhow!("Поддерживается JSON массив ссылок или links"))?;
        a.iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| anyhow::anyhow!("Неверная строка JSON"))
            })
            .collect::<Result<_>>()?
    } else {
        body.lines()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect()
    };
    ensure!(
        !links.is_empty() && links.len() <= 200,
        "Допустимо 1–200 серверов"
    );
    let mut servers: Vec<Server> = vec![];
    let mut unavailable = Vec::new();
    for (index, link) in links.iter().enumerate() {
        match parse_link(link).with_context(|| format!("Запись {}", index + 1)) {
            Ok(server) => {
                if !servers.iter().any(|old| old.same_endpoint(&server)) {
                    servers.push(server);
                }
            }
            Err(err) if show_unavailable => {
                unavailable.push(unavailable_profile(link, index + 1, &err));
            }
            Err(err) => return Err(err),
        }
    }
    Ok(ImportReport {
        servers,
        unavailable,
    })
}
fn unavailable_profile(link: &str, index: usize, error: &anyhow::Error) -> UnavailableProfile {
    let url = (link.len() <= 16384)
        .then(|| Url::parse(link).ok())
        .flatten();
    let label = url
        .as_ref()
        .and_then(Url::fragment)
        .map(|name| {
            percent_decode_str(name)
                .decode_utf8_lossy()
                .chars()
                .filter(|c| !c.is_control())
                .take(100)
                .collect::<String>()
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("Профиль {index}"));
    let address = url
        .as_ref()
        .and_then(|url| {
            let host = url.host_str()?;
            Some(match url.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_owned(),
            })
        })
        .unwrap_or_default();
    UnavailableProfile {
        id: Uuid::new_v4(),
        source: None,
        label,
        address,
        reason: format!("{error:#}"),
    }
}

pub async fn download(address: &str) -> Result<ImportReport> {
    let report = download_manual(address).await?;
    ensure!(
        !report.servers.is_empty(),
        "В ответе нет совместимых серверов. Предыдущий список сохранён"
    );
    Ok(report)
}

pub async fn download_manual(address: &str) -> Result<ImportReport> {
    let url = Url::parse(address).map_err(|_| anyhow::anyhow!("Неверный адрес подписки"))?;
    ensure!(
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
        "Требуется HTTPS без userinfo"
    );
    let direct = subscription_client(true, 15)?;
    let result = match direct.get(url.clone()).send().await {
        Err(err) if err.is_connect() || err.is_timeout() => {
            subscription_client(false, 10)?.get(url).send().await
        }
        result => result,
    };
    let response = result.map_err(|err| {
        if err.is_timeout() {
            anyhow::anyhow!("Сервер подписки не ответил вовремя")
        } else {
            anyhow::anyhow!("Не удалось загрузить подписку по HTTPS")
        }
    })?;
    let status = response.status();
    ensure!(
        !status.is_redirection(),
        "Ссылка перенаправляет на другой адрес (HTTP {}). Нужна прямая ссылка",
        status.as_u16()
    );
    ensure!(
        status.is_success(),
        "Сервер подписки ответил HTTP {}",
        status.as_u16()
    );
    ensure!(
        response.content_length().unwrap_or(0) <= LIMIT as u64,
        "Подписка слишком большая"
    );
    let mut bytes = vec![];
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let c = chunk.map_err(|_| anyhow::anyhow!("Ошибка чтения подписки"))?;
        ensure!(bytes.len() + c.len() <= LIMIT, "Подписка слишком большая");
        bytes.extend_from_slice(&c);
    }
    let text = String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("Подписка не UTF-8"))?;
    let report = parse_manual(&text)?;
    ensure!(
        !report.servers.is_empty() || report.unavailable.iter().any(|p| !p.address.is_empty()),
        "Ответ не содержит распознаваемых адресов серверов"
    );
    Ok(report)
}

fn subscription_client(direct: bool, timeout_secs: u64) -> Result<reqwest::Client> {
    let builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(timeout_secs));
    let builder = if direct { builder.no_proxy() } else { builder };
    builder
        .build()
        .map_err(|_| anyhow::anyhow!("Не удалось подготовить загрузку подписки"))
}

pub fn merge(c: &mut Config, incoming: Vec<Server>, source: Option<Uuid>) {
    merge_import(c, incoming.into(), source);
}

pub fn merge_import(c: &mut Config, report: ImportReport, source: Option<Uuid>) {
    let first_import = c.servers.is_empty() && c.primary.is_none();
    let mut updated = vec![];
    for mut s in report.servers {
        s.source = source;
        if let Some(old) = c
            .servers
            .iter()
            .find(|old| old.source == source && old.same_endpoint(&s))
        {
            s.id = old.id;
            s.auto = old.auto;
            s.custom_name = old.custom_name.clone();
        }
        updated.push(s);
    }
    if source.is_some() {
        c.unavailable_profiles.retain(|p| p.source != source);
        c.servers.retain(|s| s.source != source);
    }
    for mut profile in report.unavailable {
        profile.source = source;
        c.unavailable_profiles.retain(|old| {
            old.source != source
                || old.label != profile.label
                || old.address != profile.address
                || old.reason != profile.reason
        });
        c.unavailable_profiles.push(profile);
    }
    for s in updated {
        if !c.servers.iter().any(|old| old.id == s.id) {
            c.servers.push(s);
        }
    }
    if !c.servers.iter().any(|s| Some(s.id) == c.primary) {
        c.primary = None;
    }
    if first_import {
        c.primary = c.servers.first().map(|s| s.id);
    }
}
