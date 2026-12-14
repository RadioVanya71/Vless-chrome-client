use base64::{engine::general_purpose::STANDARD, Engine};
use uuid::Uuid;
use vless_chrome_client::{
    model::Config,
    protocol::configuration,
    proxy::Endpoint,
    subscription::{merge, merge_import, parse, parse_link, parse_manual},
};
const URI:&str="vless://00000000-0000-0000-0000-000000000001@example.com:443?type=tcp&security=tls&sni=example.com#%D0%A1%D0%B5%D1%80%D0%B2%D0%B5%D1%80";
#[test]
fn doh_is_opt_in_for_domain_peers_and_preserves_tls_and_ip_strategy() {
    use vless_chrome_client::protocol::{
        sing_box_configuration, sing_box_with_resolver, CoreChoice,
    };
    let ep = Endpoint {
        port: 11220,
        username: "u".into(),
        password: "p".into(),
    };
    let mut server =
        parse_link(&URI.replace("sni=example.com", "sni=front.example&fp=firefox")).unwrap();
    let normal = sing_box_configuration(&server, &ep);
    assert!(!normal.to_string().contains("doh.pub"));
    let build = |s: &_| sing_box_with_resolver(s, &ep, CoreChoice::SingBoxDoh);
    let config = build(&server);
    assert_eq!(config["dns"]["servers"][1]["server"], "doh.pub");
    assert_eq!(config["dns"]["servers"][1]["domain_resolver"], "system");
    assert_eq!(config["dns"]["servers"][1]["tls"]["insecure"], false);
    assert_eq!(config["outbounds"][0]["domain_resolver"], "peer-dns");
    assert_eq!(config["outbounds"][0]["tls"], normal["outbounds"][0]["tls"]);
    server.domain_strategy = "prefer_ipv4".into();
    assert_eq!(
        build(&server)["outbounds"][0]["domain_resolver"],
        serde_json::json!({"server":"peer-dns","strategy":"prefer_ipv4"})
    );
    server.host = "192.0.2.1".into();
    assert_eq!(build(&server), sing_box_configuration(&server, &ep));
}

#[test]
fn direct() {
    let s = parse_link(URI).unwrap();
    assert_eq!(s.name, "Сервер");
    assert!(!s.auto);
    assert_eq!(s.sni, "example.com");
}
#[test]
fn import_neko_and_connect_separately_from_the_subscription() {
    use base64::engine::general_purpose::URL_SAFE;
    use vless_chrome_client::subscription::{one_profile, select_local_profile};
    let profile = serde_json::json!({
        "_v":0, "name":"Ready", "addr":"example.com", "port":443,
        "pass":"00000000-0000-0000-0000-000000000002","flow":"xtls-rprx-vision",
        "stream":{"net":"tcp","sec":"tls","utls":"firefox","sni":"front.example",
        "insecure":false,"pbk":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "sid":"ab12","mux_s":0,"ed_len":0}
    });
    let link =
        |p: &serde_json::Value| format!("nekoray://vless#{}", URL_SAFE.encode(p.to_string()));
    let server = one_profile(&link(&profile)).unwrap();
    assert_eq!(server.security, "reality");
    assert_eq!(server.sni, "front.example");
    assert_eq!(server.short_id, "ab12");
    assert_eq!(server.fingerprint, "firefox");
    assert_eq!(server.flow, "xtls-rprx-vision");
    let source = Some(Uuid::new_v4());
    let mut c = Config::default();
    merge(&mut c, parse(URI).unwrap(), source);
    select_local_profile(&mut c, server);
    let selected = c.primary;
    select_local_profile(&mut c, one_profile(&link(&profile)).unwrap());
    merge(&mut c, parse(URI).unwrap(), source);
    assert_eq!(c.primary, selected);
    assert_eq!(c.servers.len(), 2);
    assert!(c
        .servers
        .iter()
        .any(|s| Some(s.id) == selected && s.source.is_none() && !s.auto));
    for (field, val) in [
        ("insecure", serde_json::json!(true)),
        ("mux_s", serde_json::json!(1)),
    ] {
        let mut bad = profile.clone();
        bad["stream"][field] = val;
        assert!(one_profile(&link(&bad)).is_err());
    }
    let mut bad = profile.clone();
    bad["c_out"] = "unsafe".into();
    let report = parse_manual(&link(&bad)).unwrap();
    assert!(report.servers.is_empty());
    assert_eq!(report.unavailable[0].label, "Профиль 1");
    assert!(report.unavailable[0].address.is_empty());
}
#[test]
fn omitted_fp_uses_neko_defaults_only_for_sing_box() {
    use vless_chrome_client::protocol::sing_box_configuration;
    let ep = Endpoint {
        port: 11000,
        username: "test".into(),
        password: "test".into(),
    };
    let tls = parse_link(URI).unwrap();
    let reality = URI.replace(
        "security=tls",
        "security=reality&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    );
    let sb = |server: &_| sing_box_configuration(server, &ep)["outbounds"][0]["tls"].clone();
    assert!(sb(&tls).get("utls").is_none());
    assert_eq!(sb(&tls)["insecure"], false);
    assert_eq!(
        sb(&parse_link(&reality).unwrap())["utls"]["fingerprint"],
        "random"
    );
    assert_eq!(
        configuration(&tls, &ep)["outbounds"][0]["streamSettings"]["tlsSettings"]["fingerprint"],
        "chrome"
    );
    for link in [URI, &reality] {
        let explicit = parse_link(&link.replace("type=tcp", "type=tcp&fp=firefox")).unwrap();
        assert_eq!(sb(&explicit)["utls"]["fingerprint"], "firefox");
        assert_eq!(explicit.xray_fingerprint(), "firefox");
    }
}

#[test]
fn refresh_migrates_inferred_chrome_without_reusing_old_probe_results() {
    let mut c = Config::default();
    let source = Some(Uuid::new_v4());
    let mut old = parse_link(URI).unwrap();
    old.fingerprint = "chrome".into();
    old.auto = true;
    let old_id = old.id;
    merge(&mut c, vec![old], source);
    merge(&mut c, parse(URI).unwrap(), source);
    let latest = &c.servers[0];
    assert_ne!(latest.id, old_id);
    assert_eq!(c.primary, Some(latest.id));
    assert!(latest.auto);
    assert_eq!(latest.sing_box_fingerprint(), "none");
}

#[test]
fn nekoray_export_accepts_only_supported_peer_dns_preferences() {
    use vless_chrome_client::{
        protocol::{sing_box_configuration, CoreKind},
        subscription::compare,
    };
    let mut config = serde_json::json!({"outbounds":[
        {"type":"vless","tag":"proxy","server":"example.com","server_port":443,
         "uuid":"00000000-0000-0000-0000-000000000001","flow":"","domain_strategy":"","packet_encoding":"",
         "tls":{"enabled":true, "server_name":"example.com"}},
        {"type":"direct", "tag":"outside"}],
        "dns":{"servers":[{"address":"https://untrusted.invalid/dns"}]}
    });
    let tls = parse_link(URI).unwrap();
    assert!(compare(&tls, &config.to_string()).unwrap().is_empty());
    config["outbounds"][0]["domain_strategy"] = "ipv4_only".into();
    let server = parse(&config.to_string()).unwrap().remove(0);
    let ep = Endpoint {
        port: 11000,
        username: "test".into(),
        password: "test".into(),
    };
    let generated = sing_box_configuration(&server, &ep);
    assert_eq!(
        generated["outbounds"][0]["domain_resolver"]["strategy"],
        "ipv4_only"
    );
    assert!(CoreKind::Xray.supports(&server).is_err());
    assert!(!generated.to_string().contains("untrusted"));
    assert!(compare(&tls, &config.to_string())
        .unwrap()
        .contains(&"выбор IP сервера"));
    let round_trip = parse(&generated.to_string()).unwrap().remove(0);
    assert_eq!(round_trip.domain_strategy, "ipv4_only");
    config["outbounds"][0]["domain_strategy"] = "other".into();
    assert!(parse(&config.to_string()).is_err());
    config["outbounds"][0]["domain_strategy"] = "".into();
    config["outbounds"][0]["domain_resolver"] = serde_json::json!({"server":"custom"});
    assert!(parse(&config.to_string()).is_err());
}
#[test]
fn base64_dedup() {
    assert_eq!(
        parse(&STANDARD.encode(format!("{URI}\n{URI}")))
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn json_links() {
    assert_eq!(
        parse(&serde_json::json!({"links":[URI]}).to_string())
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn arbitrary_config_rejected() {
    assert!(parse(r#"{"outbounds":[{"protocol":"freedom"}]}"#).is_err());
}
#[test]
fn insecure_rejected() {
    assert!(parse_link(&URI.replace("type=tcp", "type=tcp&allowInsecure=1")).is_err());
}
#[test]
fn plaintext_rejected() {
    assert!(parse_link(&URI.replace("security=tls", "security=none")).is_err());
}
#[test]
fn transport_rejected() {
    assert!(parse_link(&URI.replace("type=tcp", "type=unknown")).is_err());
}
#[test]
fn unknown_rejected() {
    assert!(parse_link(&URI.replace("type=tcp", "type=tcp&extra=1")).is_err());
}
#[test]
fn duplicate_rejected() {
    assert!(parse_link(&URI.replace("security=tls", "security=tls&security=reality")).is_err());
}
#[test]
fn vision_ws_rejected() {
    assert!(parse_link(&URI.replace("type=tcp", "type=ws&flow=xtls-rprx-vision")).is_err());
}
#[test]
fn reality_accepts_additional_xray_presets() {
    let params = "security=reality&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let uri = URI.replace("security=tls", params);
    for fp in ["ios", "edge", "qq", "random", "randomized"] {
        let server = parse_link(&uri.replace("type=tcp", &format!("type=tcp&fp={fp}"))).unwrap();
        assert_eq!(server.fingerprint, fp);
    }
    assert!(parse_link(&uri.replace("type=tcp", "type=tcp&fp=unknown")).is_err());
}
#[test]
fn compatible_tls_names_and_defaults_reach_the_xray_outbound() {
    let base = "vless://00000000-0000-0000-0000-000000000001@192.0.2.1";
    let ws = format!("{base}?security=tls&type=ws&host=cdn.example:443&sni=");
    let server = parse_link(&ws).unwrap();
    assert_eq!(server.sni, "cdn.example");
    assert_eq!(server.port, 443);
    assert_eq!(server.ws_host, "cdn.example:443");
    let server = parse_link(&format!("{ws}&peer=origin.example")).unwrap();
    assert_eq!(server.sni, "origin.example");
    assert!(parse_link(&ws.replace("sni=", "sni=one.example&peer=two.example")).is_err());
    let reality = format!("{base}?security=reality&peer=front.example&fp=&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    let server = parse_link(&reality).unwrap();
    let ep = Endpoint {
        port: 1080,
        username: "test".into(),
        password: "test".into(),
    };
    let cfg = configuration(&server, &ep);
    let settings = &cfg["outbounds"][0]["streamSettings"]["realitySettings"];
    assert_eq!(settings["serverName"], "front.example");
    assert_eq!(settings["fingerprint"], "chrome");
}

#[test]
fn reality_key_rejected() {
    assert!(parse_link(&URI.replace("security=tls", "security=reality&pbk=bad")).is_err());
}
#[test]
fn secret_not_in_errors() {
    let secret = "DO_NOT_LEAK";
    assert!(!parse_link(&format!("https://example.com/{secret}"))
        .err()
        .unwrap()
        .to_string()
        .contains(secret));
}
#[test]
fn import_error_reports_entry_without_credentials() {
    let secret = "example-private-value";
    let invalid = URI.replace("type=tcp", &format!("type={secret}"));
    let err = parse(&format!("{URI}\n{invalid}")).err().unwrap();
    let message = format!("{err:#}");
    assert_eq!(message, "Запись 2: Неподдерживаемый транспорт");
    assert!(!message.contains(secret));
    assert!(!message.contains("example.com"));
}
#[test]
fn manual_import_lists_incompatible_profiles_without_enabling_them() {
    let unsupported = URI.replace("type=tcp", "type=tcp&example-unsupported=1");
    let insecure = URI.replace("type=tcp", "type=tcp&allowInsecure=1");
    let list = STANDARD.encode(format!("{URI}\n{unsupported}\n{insecure}"));
    let report = parse_manual(&list).unwrap();
    assert_eq!(report.servers.len(), 1);
    assert_eq!(report.unavailable.len(), 2);
    assert_eq!(report.unavailable[0].label, "Сервер");
    assert!(report.unavailable[0].reason.contains("Запись 2"));
    assert!(parse(&list).is_err());
    assert!(parse_manual(&insecure).unwrap().servers.is_empty());

    let source = Some(Uuid::new_v4());
    let mut config = Config::default();
    let saved = URI.replace("@example.com:", "@other.example:");
    merge(&mut config, parse(&saved).unwrap(), source);
    merge_import(&mut config, report, source);
    assert_eq!(config.servers.len(), 1);
    assert_eq!(config.unavailable_profiles.len(), 2);
}
#[test]
fn mixed_refresh_removes_revoked_credentials_only_for_this_source() {
    let source = Some(Uuid::new_v4());
    let mut c = Config::default();
    merge(&mut c, parse(URI).unwrap(), source);
    let expired = c.servers[0].id;
    c.servers[0].auto = true;
    c.servers[0].custom_name = Some("Мой сервер".into());
    merge(&mut c, parse(URI).unwrap(), None);
    let new = URI.replace("000000000001@", "000000000002@");
    let unsupported = URI.replace("type=tcp", "type=unknown");
    let report = parse_manual(&format!("{new}\n{unsupported}")).unwrap();
    merge_import(&mut c, report, source);
    assert_eq!(c.servers.len(), 2);
    assert!(c.servers.iter().all(|s| s.id != expired));
    let updated = c.servers.iter().find(|s| s.source == source).unwrap();
    assert_eq!(updated.user, parse_link(&new).unwrap().user);
    assert_eq!(c.primary, Some(updated.id));
    assert!(updated.auto);
    assert_eq!(updated.label(), "Мой сервер");
    assert_eq!(c.unavailable_profiles.len(), 1);
}

#[test]
fn refresh_does_not_select_an_ambiguous_replacement() {
    let source = Some(Uuid::new_v4());
    let mut config = Config::default();
    merge(&mut config, parse(URI).unwrap(), source);
    config.servers[0].auto = true;
    let second = URI.replace("000000000001@", "000000000002@");
    let third = URI.replace("000000000001@", "000000000003@");
    merge(
        &mut config,
        parse(&format!("{second}\n{third}")).unwrap(),
        source,
    );
    assert_eq!(config.servers.len(), 2);
    assert!(config.primary.is_none());
    assert!(config.servers.iter().all(|server| !server.auto));
}

#[test]
fn ipv6_and_path() {
    let s = parse_link(
        &URI.replace("@example.com:", "@[::1]:")
            .replace("type=tcp", "type=ws&path=%2Fws%3Fed%3D2048"),
    )
    .unwrap();
    assert_eq!(s.host, "::1");
    assert_eq!(s.path, "/ws?ed=2048");
}
#[test]
fn refresh_preserves_opt_in() {
    let source = Some(Uuid::new_v4());
    let mut c = Config::default();
    merge(&mut c, parse(URI).unwrap(), source);
    c.servers[0].auto = true;
    c.servers[0].custom_name = Some("Мой".into());
    let id = c.servers[0].id;
    merge(&mut c, parse(URI).unwrap(), source);
    assert_eq!(c.servers.len(), 1);
    assert_eq!(c.servers[0].id, id);
    assert!(c.servers[0].auto);
    assert_eq!(c.servers[0].label(), "Мой");
}
#[test]
fn changed_endpoint_revokes_opt_in() {
    let source = Some(Uuid::new_v4());
    let mut c = Config::default();
    merge(&mut c, parse(URI).unwrap(), source);
    c.servers[0].auto = true;
    merge(
        &mut c,
        parse(&URI.replace("sni=example.com", "sni=other.example")).unwrap(),
        source,
    );
    assert!(!c.servers[0].auto);
}
#[test]
fn no_direct_or_insecure_route() {
    let cfg = configuration(
        &parse_link(URI).unwrap(),
        &Endpoint {
            port: 10001,
            username: "u".into(),
            password: "p".into(),
        },
    );
    assert_eq!(cfg["outbounds"].as_array().unwrap().len(), 1);
    assert_eq!(cfg["outbounds"][0]["protocol"], "vless");
    assert_eq!(
        cfg["outbounds"][0]["streamSettings"]["tlsSettings"]["allowInsecure"],
        false
    );
    assert_eq!(cfg["inbounds"][0]["listen"], "127.0.0.1");
    assert_eq!(cfg["inbounds"][0]["settings"]["udp"], false);
}

#[test]
fn tls_with_reality_key_is_never_run_as_plain_tls() {
    use vless_chrome_client::subscription::normalize_saved_profiles;

    let key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let legacy = URI.replace(
        "security=tls",
        &format!("security=tls&pbk={key}&sid=abcd,ef"),
    );
    let prepared = parse_link(&legacy).unwrap();
    let explicit = parse_link(&legacy.replace("security=tls", "security=reality")).unwrap();
    assert_eq!(prepared.security, "reality");
    assert_eq!(prepared.short_id, "abcd");
    assert!(prepared.connection_differences(&explicit).is_empty());
    assert!(parse_link(&legacy.replace(key, "invalid")).is_err());
    assert!(parse_link(&legacy.replace("type=tcp", "type=ws")).is_err());
    let mut previous = prepared.clone();
    previous.security = "tls".into();
    previous.short_id = "abcd,ef".into();
    let mut other = previous.clone();
    other.id = Uuid::new_v4();
    other.public_key = "invalid".into();
    let bad_id = other.id;
    let mut c = Config {
        primary: Some(bad_id),
        servers: vec![previous, other],
        ..Config::default()
    };
    normalize_saved_profiles(&mut c);
    normalize_saved_profiles(&mut c);
    assert_eq!(c.servers.len(), 1);
    assert!(c.servers[0].same_endpoint(&prepared));
    assert_eq!(c.servers[0].id, prepared.id);
    assert!(c.primary.is_none());
    assert_eq!(c.unavailable_profiles.len(), 1);
    assert_eq!(c.unavailable_profiles[0].id, bad_id);
    let changed = parse_link(&legacy.replace("000000000001@", "000000000002@")).unwrap();
    assert_eq!(prepared.connection_differences(&changed), vec!["UUID"]);
    assert_eq!(parse_link(URI).unwrap().security, "tls");
}

#[test]
fn import_and_compare_neko_json_without_executing_its_routes() {
    let profile = serde_json::json!({
        "route": {"final": "outside"},
        "outbounds": [
            {"type": "direct", "tag": "outside"},
            {"type":"vless", "tag":"Fixture", "server":"example.com", "server_port":443,
                "uuid":"00000000-0000-0000-0000-000000000001",
                "packet_encoding":"xudp",
                "tls":{"enabled":true, "server_name":"example.com",
                    "utls":{"enabled":true,"fingerprint":"chrome"}, "alpn":["http/1.1"]},
                "transport":{"type":"ws","path":"/ws?tenant=example",
                    "headers":{"Host":"cdn.example"},"max_early_data":2048,
                    "early_data_header_name":"Sec-WebSocket-Protocol"}}
        ]
    })
    .to_string();
    let server = parse_link(URI).unwrap();
    let report = parse(&profile).unwrap();
    assert_eq!(report.len(), 1);
    let parsed = &report[0];
    assert_eq!(parsed.packet_encoding.as_deref(), Some("xudp"));
    assert_eq!(parsed.early_data, 2048);
    assert_eq!(parsed.transport_path(), "/ws?tenant=example");
    let differences = vless_chrome_client::subscription::compare(&server, &profile).unwrap();
    assert!(differences.contains(&"packet encoding"));
    assert!(differences.contains(&"транспорт"));
    assert!(differences.contains(&"ALPN"));
    assert!(!differences.contains(&"UUID"));
    assert!(
        parse(&profile.replace("\"enabled\":true", "\"enabled\":true,\"insecure\":true")).is_err()
    );
}

#[test]
fn additional_transports_keep_the_provider_fields() {
    let uri = URI.replace(
        "type=tcp",
        "type=xhttp&mode=packet-up&host=cdn.example&path=%2Fx",
    );
    let s = parse_link(&uri).unwrap();
    let ep = Endpoint {
        port: 11000,
        username: "test".into(),
        password: "test".into(),
    };
    let stream = &configuration(&s, &ep)["outbounds"][0]["streamSettings"];
    assert_eq!(stream["xhttpSettings"]["mode"], "packet-up");
    assert_eq!(stream["xhttpSettings"]["host"], "cdn.example");

    let uri = URI.replace(
        "type=tcp",
        "type=h2&host=foo.example%7Cbar.example&path=%2Fh2",
    );
    let s = parse_link(&uri).unwrap();
    let cfg = vless_chrome_client::protocol::sing_box_configuration(&s, &ep);
    assert_eq!(
        cfg["outbounds"][0]["transport"]["host"],
        serde_json::json!(["foo.example", "bar.example"])
    );
    assert_eq!(cfg["outbounds"][0]["transport"]["path"], "/h2");
    assert_eq!(cfg["outbounds"][0]["tls"]["insecure"], false);
}

const META: &str = r#"
# A provider file must not control routes or local listeners.
mixed-port: 7890
proxies:
  - name: SMART-DE
    type: vless
    server: edge.example
    port: 443
    uuid: 00000000-0000-0000-0000-000000000001
    network: tcp
    tls: true
    udp: true
    skip-cert-verify: false
    flow: xtls-rprx-vision
    servername: Front.Example
    client-fingerprint: firefox
    reality-opts:
      public-key: AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
      short-id: 0012
rules: [MATCH,DIRECT]
"#;

#[test]
fn clash_meta_keeps_reality_scalar_text_and_sni() {
    let reference = parse_link("vless://00000000-0000-0000-0000-000000000001@edge.example:443?security=reality&sni=Front.Example&flow=xtls-rprx-vision&fp=firefox&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=0012").unwrap();
    for input in [META.to_owned(), STANDARD.encode(META)] {
        let s = parse(&input).unwrap().pop().unwrap();
        assert_eq!(s.short_id, "0012");
        assert_eq!(s.name, "SMART-DE");
        assert_eq!(s.sni, "Front.Example");
        assert!(reference.same_endpoint(&s));
    }
}

#[test]
fn clash_does_not_accept_insecure_ambiguous_or_executable_options() {
    for invalid in [
        META.replace("verify: false", "verify: true"),
        META.replace("tls: true", "tls: false"),
        META.replace("tls: true", "tls: true\n    tls: false"),
        META.replace("udp: true", "dialer-proxy: foreign"),
        META.replace("udp: true", "sni: different.test"),
        META.replace("0012", "&key 0012"),
        META.replace("0012", "!!str 0012"),
        META.replace("0012", "*secret"),
        META.replace("0012", "[0012]"),
        format!("{META}\n---\nproxies: []"),
        format!("{META}\nextra: {}{}", "[".repeat(50), "]".repeat(50)),
    ] {
        let error = parse(&invalid).err().unwrap();
        assert!(!format!("{error:#}").contains("secret"));
    }
}

#[test]
fn clash_websocket_preserves_ipv6_headers_path_and_alpn() {
    let input = r#"proxies:
      - {name: Test, type: vless, server: '2001:db8::1', port: 8443, uuid: 00000000-0000-0000-0000-000000000001, network: ws, tls: true, servername: edge.example, alpn: [http/1.1], ws-opts: {path: '/ws?q=+%20', headers: {Host: cdn.example}}}"#;
    let s = parse(input).unwrap().pop().unwrap();
    assert_eq!(s.host, "2001:db8::1");
    assert_eq!(s.port, 8443);
    assert_eq!(s.ws_host, "cdn.example");
    assert_eq!(s.path, "/ws?q=+%20");
    assert_eq!(s.alpn, ["http/1.1"]);
}

#[test]
fn legacy_verified_copy_rejoins_its_original_server_without_losing_subscription() {
    use vless_chrome_client::subscription::normalize_saved_profiles;
    let mut c = Config::default();
    let source = Some(Uuid::new_v4());
    merge(&mut c, parse(URI).unwrap(), source);
    let original = c.servers[0].id;
    let mut copy = parse_link(&URI.replace("sni=example.com", "fp=qq&sni=front.example")).unwrap();
    copy.custom_name = Some(format!("{} · Clash.Meta", c.servers[0].label()));
    c.primary = Some(copy.id);
    c.servers.push(copy.clone());
    let mut legacy = serde_json::to_value(&c).unwrap();
    legacy.as_object_mut().unwrap().remove("verified");
    let mut recovered: Config = serde_json::from_value(legacy).unwrap();
    normalize_saved_profiles(&mut recovered);
    assert_eq!(recovered.servers.len(), 1);
    assert_eq!(recovered.servers[0].source, source);
    assert_eq!(recovered.primary, Some(original));
    assert!(recovered.verified[&original]
        .profile
        .as_ref()
        .unwrap()
        .same_endpoint(&copy));
    merge(&mut recovered, parse(URI).unwrap(), source);
    assert_eq!(recovered.verified.len(), 1);
    let replacement = URI.replace("000000000001", "000000000002");
    merge(&mut recovered, parse(&replacement).unwrap(), source);
    assert!(recovered.verified.is_empty());
    assert_eq!(recovered.primary, Some(recovered.servers[0].id));
    // Never choose between two identical subscriptions by a label alone.
    merge(&mut c, parse(URI).unwrap(), Some(Uuid::new_v4()));
    normalize_saved_profiles(&mut c);
    assert!(c.verified.is_empty());
    assert!(c.servers.iter().any(|p| p.id == copy.id));
}

#[test]
fn lte_filter_survives_refresh_and_restore_without_removing_auto_flags() {
    let mut cfg = Config::default();
    let source = Some(Uuid::new_v4());
    let link = URI.split('#').next().unwrap();
    let body = format!(
        "{link}#DE%20LTE%20Test\n{}#Filter",
        link.replace("example.com:443", "de.test:443")
    );
    assert!(
        !serde_json::from_str::<Config>("{}")
            .unwrap()
            .settings
            .hide_lte
    );
    cfg.settings.hide_lte = true;
    merge_import(&mut cfg, parse_manual(&body).unwrap(), source);
    assert_eq!(cfg.visible_servers().count(), 1);
    let primary = cfg.primary.unwrap();
    assert_eq!(cfg.visible_servers().next().unwrap().id, primary);
    cfg.servers[0].auto = true;
    let updated = format!(
        "{body}\n{}#%2324-lte4",
        link.replace("example.com:443", "other.test:443")
    );
    merge_import(&mut cfg, parse_manual(&updated).unwrap(), source);
    let mut restored: Config = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
    assert_eq!(restored.visible_servers().count(), 1);
    assert_eq!(restored.visible_servers().next().unwrap().label(), "Filter");
    restored.settings.hide_lte = false;
    assert_eq!(restored.visible_servers().count(), 3);
    assert!(restored.servers[0].auto);
}
