//! NekoRay 4 exports a base64url-encoded bean in the link fragment.
//! Rebuild a strictly validated URI. Never pass custom outbound or process
//! configuration from a clipboard export to the network core.
use super::{b64, parse_link, Server};
use anyhow::{ensure, Result};
use base64::Engine;
use serde::Deserialize;
use url::{Host, Url};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    #[serde(default)]
    _v: u32,
    #[serde(default)]
    name: String,
    addr: String,
    port: u16,
    pass: Uuid,
    #[serde(default)]
    flow: String,
    stream: Stream,
    #[serde(default)]
    c_cfg: String,
    #[serde(default)]
    c_out: String,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Stream {
    net: String,
    sec: String,
    pac_enc: String,
    path: String,
    host: String,
    sni: String,
    alpn: String,
    cert: String,
    insecure: bool,
    h_type: String,
    ed_name: String,
    ed_len: u32,
    utls: String,
    pbk: String,
    sid: String,
    spx: String,
    mux_s: u32,
}

pub(super) fn parse(link: &str) -> Result<Server> {
    let encoded = link
        .strip_prefix("nekoray://vless#")
        .ok_or_else(|| anyhow::anyhow!("Нужна ссылка NekoBox с одним сервером VLESS"))?;
    let encoded = percent_encoding::percent_decode_str(encoded).collect::<Vec<_>>();
    let data = b64::URL_SAFE
        .decode(&encoded)
        .or_else(|_| b64::URL_SAFE_NO_PAD.decode(&encoded))
        .map_err(|_| anyhow::anyhow!("Не удалось прочитать ссылку NekoBox"))?;
    let p: Profile = serde_json::from_slice(&data)
        .map_err(|_| anyhow::anyhow!("Неподдерживаемые поля профиля NekoBox"))?;
    let s = p.stream;
    ensure!(
        p.c_cfg.trim().is_empty() && p.c_out.trim().is_empty(),
        "Дополнительная конфигурация NekoBox не поддерживается"
    );
    ensure!(!s.insecure, "Отключение проверки TLS запрещено");
    ensure!(
        s.cert.is_empty(),
        "Свой сертификат в профиле NekoBox не поддерживается"
    );
    ensure!(
        s.mux_s == 0 || s.mux_s == 2,
        "Мультиплексирование NekoBox не поддерживается"
    );
    let host = match p.addr.parse::<std::net::Ipv6Addr>() {
        Ok(v) => format!("[{v}]"),
        Err(_) => Host::parse(&p.addr)
            .map_err(|_| anyhow::anyhow!("Неверный адрес сервера"))?
            .to_string(),
    };
    let mut uri = Url::parse(&format!("vless://{}@{}:{}", p.pass, host, p.port))
        .map_err(|_| anyhow::anyhow!("Неверный адрес сервера"))?;
    let network = if s.net.is_empty() { "tcp" } else { &s.net };
    {
        let mut query = uri.query_pairs_mut();
        let path_key = if network == "grpc" {
            "serviceName"
        } else {
            "path"
        };
        for (k, v) in [
            ("type", network),
            ("security", &s.sec),
            ("flow", &p.flow),
            ("packetEncoding", &s.pac_enc),
            (path_key, &s.path),
            ("host", &s.host),
            ("sni", &s.sni),
            ("alpn", &s.alpn),
            ("headerType", &s.h_type),
            ("fp", &s.utls),
            ("pbk", &s.pbk),
            ("sid", &s.sid),
            ("spx", &s.spx),
        ] {
            if !v.is_empty() {
                query.append_pair(k, v);
            }
        }
        if s.ed_len != 0 {
            query
                .append_pair("ed", &s.ed_len.to_string())
                .append_pair("eh", &s.ed_name);
        }
    }
    if !p.name.is_empty() {
        uri.set_fragment(Some(&p.name));
    }
    parse_link(uri.as_str())
}
