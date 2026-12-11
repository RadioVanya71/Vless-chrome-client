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
    let (mut core, _) = retry_addresses(&[(CoreKind::Xray, &path)], &server, &settings, &addresses)
        .await
        .expect("second peer address must pass authenticated HTTPS");
    assert_eq!(server.host, "edge.test");
    assert_eq!(server.sni, "localhost");
    assert_eq!(server.fingerprint, "firefox");
    probe(&core.endpoint, &settings).await.unwrap();
    core.stop().await;
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn subscription_to_browser_without_external_proxy() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let (uri, settings, path) = fixture();
    let browser_ca = std::fs::read(std::env::var_os("VLESS_BROWSER_CA").unwrap()).unwrap();
    let subscription = STANDARD.encode(uri.replace("@127.0.0.1:", "@localhost:"));
    for (choice, kind, recover) in [
        (CoreChoice::SingBox, CoreKind::SingBox, false),
        (CoreChoice::Xray, CoreKind::Xray, false),
        (CoreChoice::SingBox, CoreKind::SingBox, true),
        (CoreChoice::Xray, CoreKind::Xray, true),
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
        tx.send(if recover {
            Command::ConnectCompatible(id, false)
        } else {
            Command::ConnectBrowser
        })
        .await
        .unwrap();
        let ports = tokio::time::timeout(Duration::from_secs(30), launches.recv())
            .await
            .expect("browser launch after HTTPS")
            .unwrap();
        {
            let active = state.lock().unwrap();
            let verified = active.current.unwrap();
            assert_eq!(active.config.primary, Some(verified));
            if recover {
                assert_ne!(verified, id);
                assert_eq!(active.config.servers.len(), 2);
                assert_eq!(active.config.servers[0].source, Some(source));
                assert_ne!(active.config.servers[0].user, expected.user);
                let copy = &active.config.servers[1];
                assert_eq!(copy.source, None);
                assert!(expected.same_endpoint(copy));
                #[cfg(windows)]
                assert_eq!(crate::config::load(&dir).unwrap().primary, Some(verified));
            } else {
                assert_eq!(verified, id);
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
        let remote_name = std::env::var("VLESS_BROWSER_TARGET").unwrap();
        assert_eq!(client.get(&remote_name).send().await.unwrap().status(), 200);
        #[cfg(windows)]
        crate::browser_fixture::verify_chrome_route(&format!(
            "standalone-{}-{recover}",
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
    let (mut verified, _, copy) = compatibility::connect(&paths, &original, &settings, None)
        .await
        .unwrap();
    let copy = copy.unwrap();
    assert_eq!(original.fingerprint, "qq");
    assert_eq!(copy.fingerprint, "chrome");
    assert_ne!(copy.id, original.id);
    assert_eq!(copy.connection_differences(&original), ["отпечаток TLS"]);
    assert!(copy.source.is_none() && !copy.auto);
    probe(&verified.endpoint, &settings).await.unwrap();
    verified.stop().await;
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn same_subscription_search_is_explicit_and_works_with_one_permit() {
    let (uri, mut settings, path) = fixture();
    settings.core = CoreChoice::Xray;
    settings.concurrency = 1;
    let mut paths = CorePaths::alongside_xray(path);
    paths.verify().await;
    let mut good = subscription::parse_link(&uri).unwrap();
    good.source = Some(Uuid::new_v4());
    let mut unavailable = good.clone();
    unavailable.id = Uuid::new_v4();
    unavailable.port = 1;
    let limiter = Arc::new(Semaphore::new(1));
    let only_selected = compatibility::search(
        &paths,
        &unavailable,
        &settings,
        None,
        vec![],
        limiter.clone(),
    )
    .await;
    assert!(only_selected.is_err());
    let peers = compatibility::other_peers(&unavailable, std::slice::from_ref(&good));
    let (mut verified, _, result) = tokio::time::timeout(
        Duration::from_secs(30),
        compatibility::search(
            &paths,
            &unavailable,
            &settings,
            None,
            peers,
            limiter.clone(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let result = result.unwrap();
    assert_eq!(result.original.id, good.id);
    assert!(result.copy.is_none());
    assert_eq!(limiter.available_permits(), 1);
    probe(&verified.endpoint, &settings).await.unwrap();
    verified.stop().await;
}
