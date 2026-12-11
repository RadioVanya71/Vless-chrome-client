//! Only extract VLESS proxy records. No provider rules, DNS, paths or scripts
//! are installed. Keep all YAML scalars as strings, including short-id: 0012.
use super::*;
use yaml_rust2::parser::{Event, Parser};

struct Reader<'a> {
    parser: Parser<std::str::Chars<'a>>,
    remaining: usize,
}

impl Reader<'_> {
    fn next(&mut self) -> Result<Event> {
        ensure!(self.remaining > 0, "Слишком много элементов YAML");
        self.remaining -= 1;
        self.parser
            .next_token()
            .map(|t| t.0)
            .map_err(|_| anyhow::anyhow!("Неверный YAML"))
    }

    fn value(&mut self, event: Event, depth: usize) -> Result<Value> {
        ensure!(depth <= 24, "Слишком глубокая вложенность YAML");
        match event {
            Event::Scalar(v, _, 0, None) => Ok(Value::String(v)),
            Event::SequenceStart(0, None) => {
                let mut values = Vec::new();
                loop {
                    let child = self.next()?;
                    if child == Event::SequenceEnd {
                        return Ok(Value::Array(values));
                    }
                    values.push(self.value(child, depth + 1)?);
                }
            }
            Event::MappingStart(0, None) => {
                let mut map = serde_json::Map::new();
                loop {
                    let key = match self.next()? {
                        Event::MappingEnd => return Ok(Value::Object(map)),
                        Event::Scalar(k, _, 0, None) => k,
                        _ => bail!("Недопустимый ключ YAML"),
                    };
                    ensure!(!map.contains_key(&key), "Повторяющийся параметр YAML");
                    let child = self.next()?;
                    map.insert(key, self.value(child, depth + 1)?);
                }
            }
            _ => bail!("Теги, якоря и ссылки YAML не поддерживаются"),
        }
    }
}

pub(super) fn looks_like_yaml(body: &str) -> bool {
    body.lines()
        .any(|line| line.trim_start().starts_with("proxies:"))
}

pub(super) fn entries(body: &str) -> Result<Vec<Value>> {
    let mut reader = Reader {
        parser: Parser::new_from_str(body),
        remaining: 60_000,
    };
    ensure!(
        reader.next()? == Event::StreamStart && reader.next()? == Event::DocumentStart,
        "Неверный YAML"
    );
    let start = reader.next()?;
    let root = reader.value(start, 0)?;
    ensure!(
        reader.next()? == Event::DocumentEnd && reader.next()? == Event::StreamEnd,
        "Ожидается один документ YAML"
    );
    proxies(&root)
}

pub(super) fn proxies(root: &Value) -> Result<Vec<Value>> {
    let list = root["proxies"]
        .as_array()
        .context("Нет списка серверов Clash.Meta")?;
    Ok(list
        .iter()
        .filter(|v| v["type"] == "vless")
        .cloned()
        .collect())
}

fn flag(value: &Value, key: &str) -> Result<Option<bool>> {
    match value.get(key) {
        None => Ok(None),
        Some(Value::Bool(v)) => Ok(Some(*v)),
        Some(Value::String(v)) if v.eq_ignore_ascii_case("true") => Ok(Some(true)),
        Some(Value::String(v)) if v.eq_ignore_ascii_case("false") => Ok(Some(false)),
        _ => bail!("Неверный логический параметр Clash.Meta"),
    }
}

pub(super) fn profile(v: &Value) -> Result<Server> {
    check_fields(
        v,
        &[
            "type",
            "name",
            "server",
            "port",
            "uuid",
            "network",
            "tls",
            "flow",
            "servername",
            "sni",
            "client-fingerprint",
            "alpn",
            "reality-opts",
            "skip-cert-verify",
            "udp",
            "packet-addr",
            "packet-encoding",
            "ws-opts",
            "grpc-opts",
            "encryption",
        ],
    )?;
    ensure!(v["type"] == "vless", "Ожидается VLESS");
    ensure!(flag(v, "tls")? == Some(true), "Нужен TLS или REALITY");
    ensure!(
        !flag(v, "skip-cert-verify")?.unwrap_or(false),
        "Отключение проверки TLS запрещено"
    );
    let user = string_field(v, "uuid")?
        .and_then(|s| Uuid::parse_str(s).ok())
        .context("Неверный UUID")?;
    let host = string_field(v, "server")?
        .filter(|s| valid_server_name(s))
        .context("Неверный адрес сервера")?;
    let port = v["port"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .or_else(|| v["port"].as_str()?.parse::<u16>().ok())
        .filter(|n| *n > 0)
        .context("Неверный порт")?;
    let mut url = Url::parse("vless://example.invalid").unwrap();
    let host = if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        format!("[{ip}]")
    } else {
        Host::parse(host)
            .map_err(|_| anyhow::anyhow!("Неверный адрес сервера"))?
            .to_string()
    };
    url.set_host(Some(&host))
        .map_err(|_| anyhow::anyhow!("Неверный адрес сервера"))?;
    url.set_username(&user.to_string()).unwrap();
    url.set_port(Some(port)).unwrap();
    let network = string_field(v, "network")?.unwrap_or("tcp");
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("type", network);
        for (src, dst) in [
            ("servername", "sni"),
            ("sni", "peer"),
            ("flow", "flow"),
            ("client-fingerprint", "fp"),
            ("packet-encoding", "packetEncoding"),
            ("encryption", "encryption"),
        ] {
            if let Some(s) = string_field(v, src)? {
                query.append_pair(dst, s);
            }
        }
        if flag(v, "packet-addr")?.unwrap_or(false) {
            query.append_pair("packet_encoding", "packetaddr");
        }
        if let Some(opts) = v.get("reality-opts") {
            check_fields(opts, &["public-key", "short-id", "support-x25519mlkem768"])?;
            ensure!(
                !flag(opts, "support-x25519mlkem768")?.unwrap_or(false),
                "Неподдерживаемый режим REALITY"
            );
            query
                .append_pair("security", "reality")
                .append_pair(
                    "pbk",
                    string_field(opts, "public-key")?.context("Нет ключа REALITY")?,
                )
                .append_pair("sid", string_field(opts, "short-id")?.unwrap_or(""));
        } else {
            query.append_pair("security", "tls");
        }
        let alpn = string_list(v, "alpn")?;
        if !alpn.is_empty() {
            query.append_pair("alpn", &alpn.join(","));
        }
        if let Some(ws) = v.get("ws-opts") {
            ensure!(
                network == "ws",
                "Параметры WebSocket неприменимы к транспорту"
            );
            check_fields(
                ws,
                &[
                    "path",
                    "headers",
                    "max-early-data",
                    "early-data-header-name",
                ],
            )?;
            for (key, param) in [
                ("path", "path"),
                ("max-early-data", "ed"),
                ("early-data-header-name", "eh"),
            ] {
                if let Some(s) = string_field(ws, key)? {
                    query.append_pair(param, s);
                }
            }
            if let Some(headers) = ws.get("headers") {
                check_fields(headers, &["Host", "host"])?;
                for key in ["Host", "host"] {
                    if let Some(host) = string_field(headers, key)? {
                        query.append_pair("host", host);
                    }
                }
            }
        }
        if let Some(grpc) = v.get("grpc-opts") {
            ensure!(network == "grpc", "Параметры gRPC неприменимы к транспорту");
            check_fields(grpc, &["grpc-service-name"])?;
            if let Some(service) = string_field(grpc, "grpc-service-name")? {
                query.append_pair("serviceName", service);
            }
        }
    }
    let mut server = parse_link(url.as_str())?;
    if let Some(name) = string_field(v, "name")?.filter(|s| !s.is_empty()) {
        server.name = name.chars().filter(|c| !c.is_control()).take(100).collect();
    }
    Ok(server)
}
