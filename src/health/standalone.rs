use super::*;
use crate::{
    failover::{self, Command},
    model::{Config, State},
    protocol::CoreChoice,
    subscription,
};
use std::{path::PathBuf, sync::Mutex};

fn fixture() -> (String, Settings, PathBuf) {
    let path = PathBuf::from(std::env::var_os("XRAY_BINARY").unwrap());
    let cert = std::fs::read(std::env::var_os("VLESS_TEST_CA").unwrap()).unwrap();
    let settings = Settings {
        test_ca: Some(reqwest::Certificate::from_pem(&cert).unwrap()),
        probe_url: std::env::var("VLESS_TEST_TARGET").unwrap(),
        ..Settings::default()
    };
    let uri = std::env::var("VLESS_TEST_VISION_URI")
        .unwrap()
        .replace("fp=chrome", "fp=firefox");
    (uri, settings, path)
}

#[test]
fn keep_explicit_dns_and_transport_constraints() {
    let mut server = subscription::parse_link(
        "vless://00000000-0000-0000-0000-000000000001@edge.test:443?security=tls&sni=front.test",
    )
    .unwrap();
    let mut settings = Settings::default();
    assert!(can_retry_addresses(&server, &settings));
    settings.core = CoreChoice::SingBoxDoh;
    assert!(!can_retry_addresses(&server, &settings));
    settings.core = CoreChoice::Auto;
    server.domain_strategy = "ipv6_only".into();
    assert!(!can_retry_addresses(&server, &settings));
    server.domain_strategy.clear();
    server.transport = "ws".into();
    assert!(!can_retry_addresses(&server, &settings));
    server.transport = "tcp".into();
    server.host = "192.0.2.1".into();
    assert!(!can_retry_addresses(&server, &settings));
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn alternate_address_preserves_reality_identity() {
    let (uri, settings, path) = fixture();
    let server = subscription::parse_link(&uri.replace("@127.0.0.1:", "@edge.test:")).unwrap();
    let addresses = ["127.0.0.2".parse().unwrap(), "127.0.0.1".parse().unwrap()];
    let (mut core, _, ip) =
        retry_addresses(&[(CoreKind::Xray, &path)], &server, &settings, &addresses)
            .await
            .expect("second peer address must pass authenticated HTTPS");
    assert_eq!(ip, Some(addresses[1]));
    assert_eq!(server.host, "edge.test");
    assert_eq!(server.sni, "localhost");
    assert_eq!(server.fingerprint, "firefox");
    probe(&core.endpoint, &settings).await.unwrap();
    core.stop().await;
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn early_close_recovers_over_the_same_tunnel() {
    let (uri, mut settings, path) = fixture();
    settings.core = CoreChoice::Xray;
    settings.probe_url = settings.probe_url.replace("generate_204", "reset-once");
    let server = subscription::parse_link(&uri).unwrap();
    let (mut verified, _) = connect_verified(CoreKind::Xray, &path, &server, &settings)
        .await
        .unwrap();
    verified.stop().await;
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn subscription_to_browser_without_external_proxy() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let (uri, settings, path) = fixture();
    let browser_ca = std::fs::read(std::env::var_os("VLESS_BROWSER_CA").unwrap()).unwrap();
    let subscription = STANDARD.encode(uri.replace("@127.0.0.1:", "@localhost:"));
    for (choice, kind, recover, automatic) in [
        (CoreChoice::SingBox, CoreKind::SingBox, false, false),
        (CoreChoice::Xray, CoreKind::Xray, false, false),
        (CoreChoice::SingBox, CoreKind::SingBox, true, false),
        (CoreChoice::Xray, CoreKind::Xray, true, false),
        (CoreChoice::SingBox, CoreKind::SingBox, true, true),
        (CoreChoice::Xray, CoreKind::Xray, true, true),
    ] {
        if kind == CoreKind::SingBox && std::env::var_os("SING_BOX_BINARY").is_none() {
            continue;
        }
        let mut config = Config {
            settings: Settings {
                core: choice,
                ..settings.clone()
            },
            ..Config::default()
        };
        let report = subscription::parse_manual(&subscription).unwrap();
        let source = Uuid::new_v4();
        subscription::merge_import(&mut config, report, Some(source));
        let id = config.primary.unwrap();
        let expected = config.servers[0].clone();
        if automatic {
            config.mode = crate::model::Mode::Automatic;
            config.settings.concurrency = 1;
            config.servers[0].auto = true;
        }
        if recover {
            config.servers[0].name = "Test-DE".into();
            config.servers[0].user = Uuid::new_v4();
            config.subscriptions.push(crate::model::Subscription {
                id: source,
                name: "test".into(),
                url: settings.probe_url.replace("generate_204", "provider"),
                last_attempt: crate::model::now(),
                last_success: 0,
            });
        }
        let dir = std::env::temp_dir().join(format!("vless-{id}"));
        std::fs::create_dir(&dir).unwrap();
        let state = Arc::new(Mutex::new(State::new(config)));
        let (tx, rx) = mpsc::channel(8);
        let (opened, mut launches) = mpsc::unbounded_channel();
        let worker = tokio::spawn(failover::run_with_browser(
            state.clone(),
            rx,
            dir.clone(),
            path.clone(),
            move |_, _, ports| {
                opened.send(ports).unwrap();
                Ok(())
            },
        ));
        // Automatic must work on a cold start, without CheckAll or a
        // previously verified route and with only one permit.
        if recover && !automatic {
            tx.send(Command::CheckAll).await.unwrap();
            tokio::time::timeout(Duration::from_secs(60), async {
                loop {
                    if state
                        .lock()
                        .unwrap()
                        .quality
                        .get(&id)
                        .and_then(|q| q.last_check)
                        .is_some()
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(60)).await;
                }
            })
            .await
            .expect("server list check did not finish");
            let mut s = state.lock().unwrap();
            assert!(s.quality[&id].current_ms.is_some());
            assert!(s.current.is_none() && !s.desired && launches.try_recv().is_err());
            assert_eq!(s.config.verified[&id].core, Some(kind));
            assert!(s.config.verified[&id]
                .profile
                .as_ref()
                .unwrap()
                .same_endpoint(&expected));
            // Connecting must use the exact tested route even if refresh is unavailable.
            s.config.subscriptions[0].url = "https://127.0.0.1:1/offline".into();
        }
        tx.send(Command::ConnectBrowser).await.unwrap();
        let ports = tokio::time::timeout(Duration::from_secs(30), launches.recv())
            .await
            .expect("browser launch after HTTPS")
            .unwrap();
        {
            let active = state.lock().unwrap();
            let verified = active.current.unwrap();
            assert_eq!(active.config.primary, Some(verified));
            assert_eq!(verified, id);
            assert_eq!(active.config.servers.len(), 1);
            if recover {
                assert_eq!(active.config.servers[0].source, Some(source));
                assert_ne!(active.config.servers[0].user, expected.user);
                assert!(active.config.verified[&id]
                    .profile
                    .as_ref()
                    .unwrap()
                    .same_endpoint(&expected));
                #[cfg(windows)]
                {
                    let loaded = crate::config::load(&dir).unwrap();
                    assert_eq!(loaded.primary, Some(id));
                    assert_eq!(loaded.verified[&id].core, Some(kind));
                }
            }
            assert_eq!(active.core, Some(kind));
            assert!(active.quality[&verified].current_ms.is_some());
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", ports.socks)).unwrap())
            .add_root_certificate(settings.test_ca.clone().unwrap())
            .add_root_certificate(reqwest::Certificate::from_pem(&browser_ca).unwrap())
            .pool_max_idle_per_host(0)
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap();
        assert_eq!(
            client
                .get(&settings.probe_url)
                .send()
                .await
                .unwrap()
                .status(),
            204
        );
        // The local HTTPS fixture reports Berlin for the actual tunnel.
        // Both manual and automatic modes must publish it to the UI.
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                if let Some(loc) = state.lock().unwrap().quality[&id].map_exit.as_ref() {
                    assert_eq!(loc.coordinates, Some([13405, 52520]));
                    break;
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
        })
        .await
        .expect("verified VPN exit was not located");
        let remote_name = std::env::var("VLESS_BROWSER_TARGET").unwrap();
        assert_eq!(client.get(&remote_name).send().await.unwrap().status(), 200);
        #[cfg(windows)]
        crate::browser_fixture::verify_chrome_route(&format!(
            "standalone-{}-{recover}-{automatic}",
            kind.label()
        ))
        .await;
        tx.send(Command::Disconnect).await.unwrap();
        tokio::time::timeout(Duration::from_secs(8), async {
            while state.lock().unwrap().desired {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        assert!(client.get(&settings.probe_url).send().await.is_err());
        assert!(launches.try_recv().is_err());
        #[cfg(windows)]
        if recover && kind == CoreKind::Xray && !automatic {
            crate::browser_fixture::verify_browser_isolation().await;
        }
        tx.send(Command::Shutdown).await.unwrap();
        worker.await.unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn peer_timeout_precedes_local_socks_error() {
    assert_eq!(
        short_reason("Таймаут TCP. sing-box: Google: SOCKS5: ошибка на стороне прокси"),
        "Таймаут TCP до VPN-сервера"
    );
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn chrome_retry_recovers_qq_rejection_without_editing_the_original() {
    let (uri, mut settings, path) = fixture();
    settings.core = CoreChoice::Xray;
    let mut paths = CorePaths::alongside_xray(path);
    paths.verify().await;
    let original = subscription::parse_link(&uri.replace("fp=firefox", "fp=qq")).unwrap();
    assert!(start_probed(&paths, &original, &settings, false)
        .await
        .is_err());
    settings.allow_chrome_tls = true;
    let plan = compatibility::Providers::default().plan(&Config::default());
    let (mut verified, _, route) = plan.connect(&paths, &original, &settings).await.unwrap();
    let copy = route.profile.unwrap();
    assert_eq!(original.fingerprint, "qq");
    assert_eq!(copy.fingerprint, "chrome");
    assert_eq!(copy.connection_differences(&original), ["отпечаток TLS"]);
    assert!(copy.source.is_none() && !copy.auto);
    probe(&verified.endpoint, &settings).await.unwrap();
    verified.stop().await;
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn one_private_success_cannot_launch_browser_after_gateway_failure() {
    let (uri, mut settings, path) = fixture();
    settings.core = CoreChoice::Xray;
    settings.probe_url = settings.probe_url.replace("generate_204", "once");
    let server = subscription::parse_link(&uri).unwrap();
    let id = server.id;
    let config = Config {
        settings,
        primary: Some(id),
        servers: vec![server],
        ..Config::default()
    };
    let dir = std::env::temp_dir().join(format!("vless-{id}"));
    std::fs::create_dir(&dir).unwrap();
    let state = Arc::new(Mutex::new(State::new(config)));
    let (tx, rx) = mpsc::channel(8);
    let worker = tokio::spawn(failover::run_with_browser(
        state.clone(),
        rx,
        dir.clone(),
        path,
        |_, _, _| panic!("one successful request is not enough to launch the browser"),
    ));
    tx.send(Command::ConnectBrowser).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let failed = {
                let s = state.lock().unwrap();
                !s.desired
                    && s.current.is_none()
                    && s.quality
                        .get(&id)
                        .and_then(|q| q.last_error.as_ref())
                        .is_some_and(|e| e.contains("SOCKS5 браузера") && e.contains("503"))
            };
            if failed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the second request through the public port must reject a 503");
    tx.send(Command::Shutdown).await.unwrap();
    worker.await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn automatic_retries_browser_gateway_with_next_allowed_server() {
    use crate::model::{now, Mode};
    let (uri, mut settings, path) = fixture();
    settings.core = CoreChoice::Xray;
    settings.probe_url = settings.probe_url.replace("generate_204", "gateway-retry");
    // Two authorized records for the fixture, plus a faster unmarked record.
    let mut first = subscription::parse_link(&uri).unwrap();
    first.auto = true;
    let mut second = subscription::parse_link(&uri.replace("fp=firefox", "fp=chrome")).unwrap();
    second.auto = true;
    let excluded = subscription::parse_link(&uri).unwrap();
    let ids = [first.id, second.id, excluded.id];
    let mut state = State::new(Config {
        settings: settings.clone(),
        mode: Mode::Automatic,
        servers: vec![first, second, excluded],
        ..Config::default()
    });
    for (id, ms) in ids.into_iter().zip([10., 50., 1.]) {
        state
            .quality
            .entry(id)
            .or_default()
            .record(Some(ms), now(), &settings);
    }
    let dir = std::env::temp_dir().join(format!("vless-{}", ids[0]));
    std::fs::create_dir(&dir).unwrap();
    let state = Arc::new(Mutex::new(state));
    let (tx, rx) = mpsc::channel(8);
    let (opened, mut launches) = mpsc::unbounded_channel();
    let worker = tokio::spawn(failover::run_with_browser(
        state.clone(),
        rx,
        dir.clone(),
        path,
        move |_, _, _| {
            opened.send(()).unwrap();
            Ok(())
        },
    ));
    tx.send(Command::ConnectBrowser).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), launches.recv())
        .await
        .unwrap()
        .unwrap();
    {
        let s = state.lock().unwrap();
        assert_eq!(s.current, Some(ids[1]));
        assert!(s.quality[&ids[0]].cooldown_until > now());
        assert!(s.quality[&ids[0]]
            .last_error
            .as_ref()
            .unwrap()
            .contains("503"));
        assert!(!s.config.verified.contains_key(&ids[2]));
        assert!(launches.try_recv().is_err());
    }
    tx.send(Command::Shutdown).await.unwrap();
    worker.await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn hiding_lte_switches_an_active_auto_route_and_skips_it_in_check_all() {
    use crate::model::{now, Mode};
    let (uri, mut settings, path) = fixture();
    settings.core = CoreChoice::Xray;
    let mut lte = subscription::parse_link(&uri).unwrap();
    lte.name = "DE LTE".into();
    lte.auto = true;
    let mut regular = subscription::parse_link(&uri.replace("fp=firefox", "fp=chrome")).unwrap();
    regular.auto = true;
    let first = lte.id;
    let other = regular.id;
    let mut state = State::new(Config {
        mode: Mode::Automatic,
        primary: Some(first),
        servers: vec![lte, regular],
        settings: settings.clone(),
        ..Config::default()
    });
    for (id, ms) in [(first, 10.), (other, 100.)] {
        state
            .quality
            .entry(id)
            .or_default()
            .record(Some(ms), now(), &settings);
    }
    let dir = std::env::temp_dir().join(format!("vless-{first}"));
    std::fs::create_dir(&dir).unwrap();
    let state = Arc::new(Mutex::new(state));
    let (tx, rx) = mpsc::channel(8);
    let worker = tokio::spawn(failover::run_with_browser(
        state.clone(),
        rx,
        dir.clone(),
        path,
        |_, _, _| panic!("unexpected browser"),
    ));
    tx.send(Command::Connect).await.unwrap();
    for target in [first, other] {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let ready = {
                    let s = state.lock().unwrap();
                    s.current == Some(target) && !s.probing
                };
                if ready {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        if target == first {
            state.lock().unwrap().config.settings.hide_lte = true;
            tx.send(Command::Save).await.unwrap();
        }
    }
    let n = {
        let mut s = state.lock().unwrap();
        s.quality.remove(&first);
        s.quality[&other].samples.len()
    };
    tx.send(Command::CheckAll).await.unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let done = {
                let s = state.lock().unwrap();
                !s.probing && s.quality[&other].samples.len() > n
            };
            if done {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    {
        let s = state.lock().unwrap();
        assert_eq!(s.current, Some(other));
        assert!(!s.quality.contains_key(&first));
        assert!(s.config.servers[0].auto);
        let report = crate::diagnostics::report(&s, false);
        assert_eq!(report["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(report["auto_enabled"], 1);
    }
    tx.send(Command::Shutdown).await.unwrap();
    worker.await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn country_lock_rejects_a_changed_exit_before_publishing_the_route() {
    use crate::{
        geography::Location,
        model::{now, Mode},
    };
    let (uri, mut settings, path) = fixture();
    settings.core = CoreChoice::Xray;
    settings.auto_options.lock_country = true;
    let mut profile = subscription::parse_link(&uri).unwrap();
    profile.auto = true;
    // The local HTTPS origin returns DE. Neither a provider label nor a
    // previously matching sample may authorize it for the pinned NL country.
    profile.country = "NL".into();
    let id = profile.id;
    let mut config = Config {
        mode: Mode::Automatic,
        settings: settings.clone(),
        servers: vec![profile],
        ..Config::default()
    };
    let old = Location {
        coordinates: None,
        country: "NL".into(),
        city: None,
        asn: None,
    };
    config
        .auto_memory
        .remember(settings.auto_options, id, Some(old.clone()));
    let mut s = State::new(config);
    let quality = s.quality.entry(id).or_default();
    quality.record(Some(5.), now(), &settings);
    quality.location = Some(old);
    quality.located_at = Some(now());
    let state = Arc::new(Mutex::new(s));
    let dir = std::env::temp_dir().join(format!("vless-{id}"));
    std::fs::create_dir(&dir).unwrap();
    let (tx, rx) = mpsc::channel(8);
    let worker = tokio::spawn(failover::run_with_browser(
        state.clone(),
        rx,
        dir.clone(),
        path,
        |_, _, _| panic!("country mismatch must never launch a browser"),
    ));
    tx.send(Command::ConnectBrowser).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            {
                let s = state.lock().unwrap();
                assert!(s.current.is_none() && s.last_switch.is_none());
                if s.auto_blocked {
                    assert_eq!(s.quality[&id].location.as_ref().unwrap().country, "DE");
                    assert_eq!(s.config.auto_memory.anchor.as_ref().unwrap().country, "NL");
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    tx.send(Command::Shutdown).await.unwrap();
    worker.await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
