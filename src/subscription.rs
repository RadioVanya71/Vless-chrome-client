//! Provider data is never passed through as arbitrary Xray configuration.
mod clash;
use crate::model::{Config, Server, UnavailableProfile};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose as b64, Engine};
use futures_util::StreamExt;
use percent_encoding::percent_decode_str;
use serde_json::Value;
use std::{collections::HashMap, time::Duration};
use url::{Host, Url};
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
    let host = match Host::parse(u.host_str().unwrap_or_default()) {
        Ok(Host::Ipv6(ip)) => ip.to_string(),
        Ok(host) => host.to_string(),
        Err(_) => bail!("Неверный адрес сервера"),
    };
    let port = u.port().unwrap_or(443);
    ensure!(port > 0, "Неверный порт");
    let user = Uuid::parse_str(&percent_decode_str(u.username()).decode_utf8_lossy())
        .map_err(|_| anyhow::anyhow!("Неверный UUID"))?;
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
                "packetEncoding",
                "packet_encoding",
                "ed",
                "eh",
                "allowInsecure",
                "insecure"
            ]
            .contains(&k.as_ref()),
            "Ссылка содержит неподдерживаемые параметры"
        );
        ensure!(
            !v.chars().any(char::is_control),
            "Недопустимый символ в параметре"
        );
        q.insert(k.into_owned(), v.into_owned());
    }
    let get = |k: &str, d: &str| q.get(k).cloned().unwrap_or_else(|| d.to_owned());
    let encryption = get("encryption", "none");
    ensure!(
        encryption == "none" || encryption.starts_with("mlkem768x25519plus."),
        "Неподдерживаемый VLESS encryption"
    );
    for k in ["allowInsecure", "insecure"] {
        ensure!(
            matches!(get(k, "0").as_str(), "0" | "false"),
            "Отключение проверки TLS запрещено"
        );
    }
    let transport = match get("type", "tcp").as_str() {
        "tcp" | "raw" => "tcp",
        "ws" | "websocket" => "ws",
        "grpc" => "grpc",
        "h2" | "http" => "http",
        "httpupgrade" => "httpupgrade",
        "xhttp" | "splithttp" => "xhttp",
        "quic" => "quic",
        _ => bail!("Неподдерживаемый транспорт"),
    }
    .to_owned();
    let security = get("security", "none");
    ensure!(
        ["tls", "reality"].contains(&security.as_str()),
        "Нужен TLS или REALITY"
    );
    let flow = get("flow", "");
    let flow = if flow == "none" { String::new() } else { flow };
    let header_type = match get("headerType", "none").as_str() {
        "none" | "" => String::new(),
        "http" if transport == "tcp" => "http".into(),
        _ => bail!("Неподдерживаемый TCP header"),
    };
    ensure!(
        flow.is_empty()
            || (matches!(
                flow.as_str(),
                "xtls-rprx-vision" | "xtls-rprx-vision-udp443"
            ) && transport == "tcp"
                && header_type.is_empty()),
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
    let sni = explicit.unwrap_or(if ws_uses_ip { ws_domain } else { &host });
    let sni = match Host::parse(sni) {
        Ok(Host::Domain(domain)) if domain.eq_ignore_ascii_case(sni) => sni.to_owned(),
        Ok(Host::Ipv6(ip)) => ip.to_string(),
        Ok(host) => host.to_string(),
        Err(_) if sni.parse::<std::net::IpAddr>().is_ok() => sni.to_owned(),
        Err(_) => bail!("Неверное имя TLS/SNI"),
    };
    let fingerprint = get("fp", "");
    let mode = get("mode", "");
    match transport.as_str() {
        "grpc" => ensure!(
            matches!(mode.as_str(), "" | "gun" | "multi"),
            "Неподдерживаемый gRPC mode"
        ),
        "xhttp" => ensure!(
            matches!(
                mode.as_str(),
                "" | "auto" | "packet-up" | "stream-up" | "stream-one"
            ),
            "Неподдерживаемый XHTTP mode"
        ),
        _ => ensure!(mode.is_empty(), "Параметр mode неприменим к транспорту"),
    }
    let transport_mode = if transport == "xhttp" && mode != "auto" {
        mode.clone()
    } else {
        String::new()
    };
    ensure!(
        transport == "grpc"
            || (get("serviceName", "").is_empty() && get("authority", "").is_empty()),
        "Параметры gRPC неприменимы к транспорту"
    );
    let packet_encoding = match (q.get("packetEncoding"), q.get("packet_encoding")) {
        (Some(a), Some(b)) if a != b => bail!("Указаны разные packet encoding"),
        (Some(a), _) | (_, Some(a)) => Some(match a.as_str() {
            "none" | "" => String::new(),
            "xudp" | "packetaddr" => a.clone(),
            _ => bail!("Неподдерживаемый packet encoding"),
        }),
        _ => None,
    };
    let path = get("path", "/");
    let (early_data, early_data_header) = early_data(&transport, &path, q.get("ed"), q.get("eh"))?;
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
        country: String::new(),
        auto: false,
        source: None,
        host,
        port,
        user,
        security,
        transport,
        sni,
        fingerprint,
        domain_strategy: String::new(),
        public_key,
        short_id,
        flow,
        path,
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
        encryption,
        packet_encoding,
        header_type,
        transport_mode,
        early_data,
        early_data_header,
    };
    normalize_security(&mut server)?;
    Ok(server)
}

fn early_data(
    transport: &str,
    path: &str,
    size: Option<&String>,
    header: Option<&String>,
) -> Result<(u32, String)> {
    let mut url = Url::parse("https://example.invalid").expect("fixed URL");
    url.set_query(path.split_once('?').map(|(_, query)| query));
    let mut path_sizes = url
        .query_pairs()
        .filter_map(|(k, v)| (k == "ed").then(|| v.into_owned()));
    let path_size = path_sizes.next();
    if !matches!(transport, "ws" | "httpupgrade") {
        ensure!(
            size.is_none() && header.is_none(),
            "Early data неприменимы к транспорту"
        );
        return Ok((0, String::new()));
    }
    ensure!(
        path_sizes.next().is_none(),
        "Повторяющийся параметр early data"
    );
    let parse = |v: &str| {
        v.parse::<u32>()
            .ok()
            .filter(|n| *n <= 65535)
            .ok_or_else(|| anyhow::anyhow!("Неверный размер early data"))
    };
    let path_size = path_size.as_deref().map(parse).transpose()?;
    let explicit = size.map(|v| parse(v)).transpose()?;
    ensure!(
        path_size.zip(explicit).is_none_or(|(a, b)| a == b),
        "Указаны разные размеры early data"
    );
    let size = explicit.or(path_size).unwrap_or_default();
    let header = header.cloned().unwrap_or_else(|| {
        if path_size.is_some() || explicit.is_some() {
            "Sec-WebSocket-Protocol".into()
        } else {
            String::new()
        }
    });
    ensure!(
        header.len() <= 64
            && header
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "Неверное имя заголовка early data"
    );
    ensure!(
        size != 0 || header.is_empty() || header.eq_ignore_ascii_case("Sec-WebSocket-Protocol"),
        "Заголовок early data указан без размера"
    );
    Ok((size, if size == 0 { String::new() } else { header }))
}

fn normalize_security(s: &mut Server) -> Result<()> {
    if s.security == "tls" && !s.public_key.is_empty() {
        s.security = "reality".into();
    }
    if s.security != "reality" {
        ensure!(
            s.short_id.is_empty()
                && s.mldsa65_verify.is_empty()
                && matches!(s.spider_x.as_str(), "" | "/"),
            "Параметры REALITY требуют включённого REALITY"
        );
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
    s.short_id.make_ascii_lowercase();
    ensure!(!s.sni.is_empty(), "Пустое имя сервера SNI для REALITY");
    ensure!(
        matches!(
            s.sing_box_fingerprint(),
            "chrome"
                | "firefox"
                | "safari"
                | "ios"
                | "edge"
                | "qq"
                | "random"
                | "randomized"
                | "randomizednoalpn"
                | "360"
                | "android"
        ),
        "Неподдерживаемый отпечаток TLS для REALITY"
    );
    Ok(())
}

fn check_fields(value: &Value, fields: &[&str]) -> Result<()> {
    let object = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Ожидается объект JSON"))?;
    ensure!(
        object.keys().all(|key| fields.contains(&key.as_str())),
        "Профиль содержит неподдерживаемые параметры"
    );
    Ok(())
}

fn string_field<'a>(value: &'a Value, field: &str) -> Result<Option<&'a str>> {
    value
        .get(field)
        .map(|v| {
            v.as_str()
                .ok_or_else(|| anyhow::anyhow!("Неверный тип параметра JSON"))
        })
        .transpose()
}

fn string_list<'a>(value: &'a Value, field: &str) -> Result<Vec<&'a str>> {
    match value.get(field) {
        None => Ok(vec![]),
        Some(Value::String(s)) => Ok(vec![s]),
        Some(Value::Array(values)) => values
            .iter()
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| anyhow::anyhow!("Неверный элемент списка JSON"))
            })
            .collect(),
        Some(_) => bail!("Неверный список JSON"),
    }
}

/// Read only a VLESS outbound from exported sing-box JSON. The surrounding
/// configuration and the original JSON are never given to either core.
fn sing_box_profile(profile: &Value) -> Result<Server> {
    check_fields(
        profile,
        &[
            "type",
            "tag",
            "server",
            "server_port",
            "uuid",
            "flow",
            "packet_encoding",
            "network",
            "tls",
            "transport",
            "domain_resolver",
            "domain_strategy",
        ],
    )?;
    ensure!(
        profile["type"] == "vless",
        "Ожидается исходящий профиль VLESS"
    );
    // Some exports include domain_strategy even with the default resolver. Accept
    // only a family preference, never a DNS endpoint or arbitrary dial options.
    let legacy = string_field(profile, "domain_strategy")?.unwrap_or_default();
    let modern = match profile.get("domain_resolver") {
        None => "",
        Some(value) if value == "system" => "",
        Some(value) if value["server"] == "system" => {
            check_fields(value, &["server", "strategy"])?;
            string_field(value, "strategy")?.unwrap_or_default()
        }
        _ => bail!("Профиль использует отдельный DNS-резолвер"),
    };
    ensure!(
        legacy.is_empty() || modern.is_empty() || legacy == modern,
        "Указаны разные режимы выбора IP сервера"
    );
    let strategy = if legacy.is_empty() { modern } else { legacy };
    ensure!(
        matches!(
            strategy,
            "" | "prefer_ipv4" | "prefer_ipv6" | "ipv4_only" | "ipv6_only"
        ),
        "Неподдерживаемый режим выбора IP сервера"
    );
    ensure!(
        matches!(string_field(profile, "network")?, None | Some("" | "tcp")),
        "Требуется исходящее TCP-соединение"
    );
    let host =
        string_field(profile, "server")?.ok_or_else(|| anyhow::anyhow!("Нет адреса сервера"))?;
    let uuid = string_field(profile, "uuid")?.unwrap_or_default();
    let port = profile["server_port"]
        .as_u64()
        .filter(|n| (1..=65535).contains(n))
        .ok_or_else(|| anyhow::anyhow!("Неверный порт"))?;
    // Validate before building a canonical URI, so JSON values cannot create extra URI fields.
    let host = match host.parse::<std::net::Ipv6Addr>() {
        Ok(ip) => format!("[{ip}]"),
        Err(_) => Host::parse(host)
            .map_err(|_| anyhow::anyhow!("Неверный адрес сервера"))?
            .to_string(),
    };
    let uuid = Uuid::parse_str(uuid).map_err(|_| anyhow::anyhow!("Неверный UUID"))?;
    let mut url = Url::parse(&format!("vless://{uuid}@{host}:{port}"))
        .map_err(|_| anyhow::anyhow!("Неверный адрес сервера"))?;
    url.set_fragment(string_field(profile, "tag")?);
    {
        let mut query = url.query_pairs_mut();
        for (field, key) in [("flow", "flow"), ("packet_encoding", "packetEncoding")] {
            if let Some(value) = string_field(profile, field)? {
                query.append_pair(key, value);
            }
        }
        let tls = &profile["tls"];
        check_fields(
            tls,
            &[
                "enabled",
                "insecure",
                "server_name",
                "alpn",
                "utls",
                "reality",
            ],
        )?;
        ensure!(tls["enabled"] == true, "Нужен TLS или REALITY");
        ensure!(
            tls.get("insecure").is_none_or(|v| *v == false),
            "Отключение проверки TLS запрещено"
        );
        query.append_pair("security", "tls");
        if let Some(name) = string_field(tls, "server_name")? {
            query.append_pair("sni", name);
        }
        query.append_pair("alpn", &string_list(tls, "alpn")?.join(","));
        if let Some(utls) = tls.get("utls") {
            check_fields(utls, &["enabled", "fingerprint"])?;
            if utls["enabled"] == true {
                query.append_pair(
                    "fp",
                    string_field(utls, "fingerprint")?
                        .filter(|v| !v.is_empty())
                        .unwrap_or("chrome"),
                );
            } else {
                query.append_pair("fp", "none");
            }
        } else {
            query.append_pair("fp", "none");
        }
        if let Some(reality) = tls.get("reality") {
            check_fields(reality, &["enabled", "public_key", "short_id"])?;
            ensure!(
                reality["enabled"] == true,
                "Параметры REALITY требуют включённого REALITY"
            );
            let key = string_field(reality, "public_key")?.unwrap_or_default();
            ensure!(!key.is_empty(), "Неверный REALITY key");
            query.append_pair("pbk", key);
            query.append_pair(
                "sid",
                string_field(reality, "short_id")?.unwrap_or_default(),
            );
        }
        if let Some(transport) = profile.get("transport") {
            check_fields(
                transport,
                &[
                    "type",
                    "host",
                    "headers",
                    "path",
                    "method",
                    "service_name",
                    "max_early_data",
                    "early_data_header_name",
                ],
            )?;
            let kind = string_field(transport, "type")?.unwrap_or_default();
            let hosts = string_list(transport, "host")?;
            let mut headers = Vec::new();
            if let Some(value) = transport.get("headers") {
                check_fields(value, &["Host", "host"])?;
                headers = string_list(
                    value,
                    if value.get("Host").is_some() {
                        "Host"
                    } else {
                        "host"
                    },
                )?;
            }
            ensure!(
                hosts.is_empty() || headers.is_empty(),
                "Указаны разные параметры Host"
            );
            let from_header = !headers.is_empty();
            let hosts = if from_header { headers } else { hosts };
            if !hosts.is_empty() {
                query.append_pair("host", &hosts.join(","));
            }
            match string_field(transport, "method")? {
                Some("GET") if kind == "http" && from_header => {
                    query
                        .append_pair("type", "tcp")
                        .append_pair("headerType", "http");
                }
                None | Some("") => {
                    query.append_pair("type", kind);
                }
                _ => bail!("Неподдерживаемый метод HTTP-транспорта"),
            }
            for (field, key) in [
                ("path", "path"),
                ("service_name", "serviceName"),
                ("early_data_header_name", "eh"),
            ] {
                if let Some(value) = string_field(transport, field)? {
                    query.append_pair(key, value);
                }
            }
            if let Some(value) = transport.get("max_early_data") {
                let size = value
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("Неверный размер early data"))?;
                query.append_pair("ed", &size.to_string());
                if transport.get("early_data_header_name").is_none() {
                    query.append_pair("eh", "");
                }
            }
        }
    }
    let mut server = parse_link(url.as_str())?;
    server.domain_strategy = strategy.into();
    Ok(server)
}

fn entries(body: &str) -> Result<Vec<Value>> {
    if body.starts_with(['[', '{', '"']) {
        let v: Value = serde_json::from_str(body).map_err(|_| anyhow::anyhow!("Неверный JSON"))?;
        if v.get("proxies").is_some() {
            return clash::proxies(&v);
        }
        if let Some(list) = v.as_array().or_else(|| v["links"].as_array()) {
            return Ok(list.clone());
        }
        if v["type"] == "vless" {
            return Ok(vec![v]);
        }
        if let Some(list) = v["outbounds"].as_array() {
            return Ok(list
                .iter()
                .filter(|profile| profile["type"] == "vless")
                .cloned()
                .collect());
        }
        if let Some(link) = v.as_str() {
            return Ok(vec![Value::String(link.into())]);
        }
        bail!("Нужны ссылки VLESS или исходящие профили VLESS sing-box");
    }
    if clash::looks_like_yaml(body) {
        return clash::entries(body);
    }
    Ok(body
        .lines()
        .map(str::trim)
        .filter(|v| !v.is_empty() && !v.starts_with('#'))
        .map(|v| Value::String(v.into()))
        .collect())
}

fn parse_entry(value: &Value) -> Result<Server> {
    match value.as_str() {
        Some(link) => parse_link(link),
        None if value.get("port").is_some() => clash::profile(value),
        None => sing_box_profile(value),
    }
}

pub fn one_profile(reference: &str) -> Result<Server> {
    ensure!(reference.len() <= LIMIT, "Конфигурация слишком большая");
    let list = entries(reference.trim().trim_start_matches('\u{feff}'))?;
    ensure!(list.len() == 1, "Укажите ровно один рабочий профиль");
    parse_entry(&list[0])
}

/// Keep a manually chosen local export independent from subscriptions. A
/// subsequent refresh must never replace it with a similarly named server.
pub fn select_local_profile(config: &mut Config, mut server: Server) {
    let existing = config
        .servers
        .iter()
        .find(|old| old.source.is_none() && old.same_endpoint(&server));
    let id = if let Some(old) = existing {
        old.id
    } else {
        server.source = None;
        server.auto = false;
        let id = server.id;
        config.servers.push(server);
        id
    };
    config.selected_subscription = None;
    config.primary = Some(id);
    config.mode = crate::model::Mode::Manual;
}

// 0.2.7 wrote generated copies as local records with an exact label suffix.
// Only recover a link if the peer and original label identify one record.
fn link_legacy_copies(c: &mut Config) {
    let mut links = vec![];
    for copy in &c.servers {
        if copy.source.is_some() || copy.auto {
            continue;
        }
        let Some(label) = copy.custom_name.as_deref() else {
            continue;
        };
        let original = if let Some(name) = label.strip_suffix(" · Clash.Meta") {
            name
        } else if let Some(name) = label.strip_suffix(" · TLS Chrome") {
            if copy.fingerprint != "chrome" {
                continue;
            }
            name
        } else {
            continue;
        };
        let mut matches = c.servers.iter().filter(|s| {
            s.source.is_some()
                && s.label() == original
                && s.same_peer(copy)
                && (s.name == copy.name || (s.user == copy.user && s.sni == copy.sni))
        });
        let Some(parent) = matches.next() else {
            continue;
        };
        if matches.next().is_none() {
            links.push((copy.id, parent.id, copy.clone()));
        }
    }
    for (old, id, mut profile) in links {
        // Prefer the previously selected variant if several variants exist.
        if c.primary == Some(old) || !c.verified.contains_key(&id) {
            profile.id = id;
            profile.custom_name = None;
            c.verified.insert(
                id,
                crate::model::VerifiedRoute {
                    profile: Some(profile),
                    ..Default::default()
                },
            );
        }
        if c.primary == Some(old) {
            c.primary = Some(id);
        }
        c.servers.retain(|s| s.id != old);
    }
}

pub(crate) fn prune_verified(c: &mut Config) {
    c.verified.retain(|id, route| {
        c.servers
            .iter()
            .any(|s| s.id == *id && route.profile.as_ref().is_none_or(|p| s.same_peer(p)))
    });
}

pub fn normalize_saved_profiles(c: &mut Config) {
    if c.selected_subscription
        .is_some_and(|id| !c.subscriptions.iter().any(|s| s.id == id))
    {
        c.selected_subscription = None;
    }
    for server in &mut c.servers {
        if server.early_data == 0 {
            if let Ok((size, header)) = early_data(&server.transport, &server.path, None, None) {
                server.early_data = size;
                server.early_data_header = header;
            }
        }
    }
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
    link_legacy_copies(c);
    prune_verified(c);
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
    let is_link_list = input
        .lines()
        .any(|line| line.trim_start().starts_with("vless://"));
    let body =
        if is_link_list || input.starts_with(['[', '{', '"']) || clash::looks_like_yaml(input) {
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
    let links = entries(body)?;
    ensure!(
        !links.is_empty() && links.len() <= 200,
        "Допустимо 1–200 серверов"
    );
    let mut servers: Vec<Server> = vec![];
    let mut unavailable = Vec::new();
    for (index, link) in links.iter().enumerate() {
        match parse_entry(link).with_context(|| format!("Запись {}", index + 1)) {
            Ok(server) => {
                if !servers.iter().any(|old| old.same_endpoint(&server)) {
                    servers.push(server);
                }
            }
            Err(err) if show_unavailable => {
                let mut profile =
                    unavailable_profile(link.as_str().unwrap_or_default(), index + 1, &err);
                if link["type"] == "vless" {
                    profile.label = format!("Профиль {n}", n = index + 1);
                    profile.address = link["server"]
                        .as_str()
                        .filter(|v| valid_server_name(v))
                        .unwrap_or_default()
                        .into();
                }
                unavailable.push(profile);
            }
            Err(err) => return Err(err),
        }
    }
    Ok(ImportReport {
        servers,
        unavailable,
    })
}
fn valid_server_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && (Host::parse(s).is_ok() || s.parse::<std::net::IpAddr>().is_ok())
}
fn unavailable_profile(link: &str, index: usize, error: &anyhow::Error) -> UnavailableProfile {
    let url = (link.len() <= 16384 && link.starts_with("vless://"))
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
    require_compatible(&report)?;
    Ok(report)
}

pub(crate) fn require_compatible(report: &ImportReport) -> Result<()> {
    if report.servers.is_empty() {
        let detail = report
            .unavailable
            .first()
            .map_or("", |profile| profile.reason.as_str());
        bail!("В ответе нет совместимых серверов. Предыдущий список сохранён. {detail}");
    }
    Ok(())
}

pub async fn download_manual(address: &str) -> Result<ImportReport> {
    download_profiles(address, None).await
}

// Same-provider format negotiation. No device ID, alternate provider, or
// query parameter added to the user's subscription URL.
pub(crate) async fn download_meta(
    address: &str,
    settings: &crate::model::Settings,
) -> Result<ImportReport> {
    download_profiles(address, Some(settings)).await
}

async fn download_profiles(
    address: &str,
    meta: Option<&crate::model::Settings>,
) -> Result<ImportReport> {
    let url = Url::parse(address).map_err(|_| anyhow::anyhow!("Неверный адрес подписки"))?;
    ensure!(
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
        "Требуется HTTPS без userinfo"
    );
    let direct = subscription_client(true, 15, meta)?;
    let result = match subscription_request(&direct, url.clone()).send().await {
        Err(err) if meta.is_none() && (err.is_connect() || err.is_timeout()) => {
            subscription_request(&subscription_client(false, 10, None)?, url)
                .send()
                .await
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
        "Не удалось перейти по ссылке подписки (HTTP {}). Укажите конечную HTTPS-ссылку",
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

fn subscription_request(client: &reqwest::Client, url: Url) -> reqwest::RequestBuilder {
    client
        .get(url)
        .header(reqwest::header::CACHE_CONTROL, "no-cache")
}

fn subscription_client(
    direct: bool,
    timeout_secs: u64,
    meta: Option<&crate::model::Settings>,
) -> Result<reqwest::Client> {
    let builder = reqwest::Client::builder()
        .referer(false)
        .redirect(reqwest::redirect::Policy::custom(|redirect| {
            let next = redirect.url();
            if redirect.previous().len() <= 5
                && next.scheme() == "https"
                && next.username().is_empty()
                && next.password().is_none()
                && redirect
                    .previous()
                    .first()
                    .is_some_and(|first| first.origin() == next.origin())
            {
                redirect.follow()
            } else {
                redirect.stop()
            }
        }))
        .timeout(Duration::from_secs(timeout_secs));
    let builder = if direct { builder.no_proxy() } else { builder };
    let builder = if meta.is_some() {
        builder.user_agent(concat!(
            "Clash.Meta-compatible VLESS-Chrome-Client/",
            env!("CARGO_PKG_VERSION"),
            " (Windows; Prefer ClashMeta Format)"
        ))
    } else {
        builder
    };
    #[cfg(test)]
    let builder = match meta.and_then(|s| s.test_ca.clone()) {
        Some(ca) => builder.add_root_certificate(ca),
        None => builder,
    };
    #[cfg(all(test, windows))]
    let builder = match crate::panel_fixture::CA.get() {
        Some(ca) => builder.add_root_certificate(ca.clone()),
        None => builder,
    };
    builder
        .build()
        .map_err(|_| anyhow::anyhow!("Не удалось подготовить загрузку подписки"))
}

pub fn merge(c: &mut Config, incoming: Vec<Server>, source: Option<Uuid>) {
    merge_import(c, incoming.into(), source);
}

fn same_subscription_server(previous: &Server, incoming: &Server) -> bool {
    previous.name == incoming.name
        && previous.host == incoming.host
        && previous.port == incoming.port
        && previous.transport == incoming.transport
        && previous.security == incoming.security
        && previous.sni == incoming.sni
}

fn refresh_match(previous: &Server, incoming: &Server) -> bool {
    if !same_subscription_server(previous, incoming) {
        return false;
    }
    // Older releases stored "chrome" when fp was absent. Only migrate
    // preferences when all other connection fields still match.
    let mut before = previous.clone();
    if incoming.fingerprint.is_empty() && before.fingerprint == "chrome" {
        before.fingerprint.clear();
    }
    before.user = incoming.user;
    before.same_endpoint(incoming)
}

fn rotated_profile<'a>(
    config: &'a Config,
    source: Option<Uuid>,
    profile: &Server,
    incoming: &[Server],
) -> Option<&'a Server> {
    let source = Some(source?);
    let mut previous = config
        .servers
        .iter()
        .filter(|old| old.source == source && refresh_match(old, profile));
    let old = previous.next()?;
    if previous.next().is_some()
        || incoming
            .iter()
            .any(|other| other.id != profile.id && refresh_match(old, other))
    {
        return None;
    }
    Some(old)
}

fn primary_replacement<'a>(
    config: &'a Config,
    source: Option<Uuid>,
    incoming: &[Server],
) -> Option<(Uuid, &'a Server)> {
    let source = Some(source?);
    let previous = config
        .servers
        .iter()
        .find(|server| Some(server.id) == config.primary && server.source == source)?;
    if incoming.iter().any(|server| previous.same_endpoint(server))
        || config.servers.iter().any(|server| {
            server.source == source
                && server.id != previous.id
                && same_subscription_server(previous, server)
        })
    {
        return None;
    }
    let mut candidates = incoming
        .iter()
        .filter(|server| same_subscription_server(previous, server));
    let replacement = candidates.next()?;
    candidates
        .next()
        .is_none()
        .then_some((replacement.id, previous))
}

pub fn merge_import(c: &mut Config, report: ImportReport, source: Option<Uuid>) {
    let first_import = c.servers.is_empty() && c.primary.is_none();
    let replacement = primary_replacement(c, source, &report.servers);
    let mut refreshed_primary = None;
    let mut updated = vec![];
    for incoming in &report.servers {
        let mut s = incoming.clone();
        let previous_primary = replacement.filter(|(id, _)| *id == s.id);
        s.source = source;
        let exact = c
            .servers
            .iter()
            .find(|old| old.source == source && old.same_endpoint(&s));
        if let Some(old) = exact {
            s.id = old.id;
        }
        let rotated = exact.or_else(|| rotated_profile(c, source, incoming, &report.servers));
        if let Some(old) = rotated {
            s.auto = old.auto;
        }
        if let Some(old) = rotated.or(previous_primary.map(|(_, old)| old)) {
            s.custom_name = old.custom_name.clone();
            s.country = old.country.clone();
        }
        if previous_primary.is_some() {
            refreshed_primary = Some(s.id);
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
    if let Some(id) = refreshed_primary {
        c.primary = Some(id);
    } else if !c.servers.iter().any(|s| Some(s.id) == c.primary) {
        c.primary = None;
    }
    prune_verified(c);
    if first_import {
        let first = c.visible_servers().next().map(|s| s.id);
        c.primary = first;
    }
}
