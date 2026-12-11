//! Controlled peers are prepared by scripts/e2e.py. No provider subscription needed.
use std::{path::PathBuf, time::Duration};
use tokio::{net::TcpListener, sync::watch};
use vless_chrome_client::{
    protocol::Core,
    proxy::{self, Route},
    subscription::parse_link,
    traffic::Traffic,
};
#[tokio::test]
#[ignore = "requires local TLS/Xray peers: scripts/e2e.py"]
async fn reality_and_vision_through_gateway() {
    let path = PathBuf::from(std::env::var_os("XRAY_BINARY").unwrap());
    let ca = std::fs::read(std::env::var_os("VLESS_TEST_CA").unwrap()).unwrap();
    let target = std::env::var("VLESS_TEST_TARGET").unwrap();
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, rx) = watch::channel(Route::default());
    let (stop, srx) = watch::channel(false);
    let gateway = tokio::spawn(proxy::serve(l, rx, srx, Traffic::default()));
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{port}")).unwrap())
        .add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap())
        .pool_max_idle_per_host(0)
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();
    assert!(client.get(&target).send().await.is_err());
    let mut previous: Option<Core> = None;
    let reality = std::env::var("VLESS_TEST_URI").unwrap();
    let vision = std::env::var("VLESS_TEST_VISION_URI").unwrap();
    let compatibility = vision.replace("security=reality", "security=tls");
    let compatible_peer = std::env::var("VLESS_QQ_PEER").unwrap() == "compatible";
    let qq = vision.replace("fp=chrome", "fp=qq");
    assert_ne!(qq, vision);
    for (i, uri) in [reality, vision, compatibility, qq].iter().enumerate() {
        let s = parse_link(uri).unwrap();
        let core = Core::start(&path, &s).await.unwrap();
        tx.send_replace(Route {
            endpoint: Some(core.endpoint.clone()),
            generation: i as u64 + 1,
        });
        if let Some(mut old) = previous.take() {
            old.stop().await;
        }
        let response = client.get(&target).send().await;
        if s.fingerprint == "qq" && !compatible_peer {
            assert!(
                response.is_err(),
                "modern peer must reject the QQ handshake"
            );
        } else {
            assert_eq!(
                response.expect("tunnel must reach TLS target").status(),
                204
            );
        }
        previous = Some(core);
    }
    tx.send_replace(Route {
        endpoint: None,
        generation: 10,
    });
    assert!(client.get(&target).send().await.is_err());
    if let Some(mut c) = previous {
        c.stop().await;
    }
    stop.send(true).unwrap();
    gateway.await.unwrap().unwrap();
}
#[tokio::test]
#[ignore = "requires official sing-box and a local HTTPS/REALITY peer: scripts/e2e.py"]
async fn sing_box_reality_vision_via_http_connect() {
    use std::sync::Arc;
    use tokio::sync::Semaphore;
    use vless_chrome_client::{
        http_proxy::{self, Gateway, Policy},
        protocol::{self, CoreKind},
        proxy::Ports,
    };
    let path = PathBuf::from(std::env::var_os("SING_BOX_BINARY").expect("SING_BOX_BINARY fixture"));
    protocol::check_core_version(CoreKind::SingBox, &path)
        .await
        .unwrap();
    let ca = std::fs::read(std::env::var_os("VLESS_TEST_CA").unwrap()).unwrap();
    let target = std::env::var("VLESS_TEST_TARGET").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, route) = watch::channel(Route::default());
    let (_rules, rules) = watch::channel(Arc::new(vec![]));
    let (stop, stop_rx) = watch::channel(false);
    let traffic = Traffic::default();
    let gateway = tokio::spawn(http_proxy::serve(
        listener,
        Policy::Vpn,
        Gateway {
            route,
            rules,
            stop: stop_rx,
            ports: Ports::default(),
            permits: Arc::new(Semaphore::new(8)),
            traffic: traffic.clone(),
        },
    ));
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{port}")).unwrap())
        .add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap())
        .pool_max_idle_per_host(0)
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    for (generation, key) in ["VLESS_TEST_URI", "VLESS_TEST_VISION_URI"]
        .iter()
        .enumerate()
    {
        let server = parse_link(&std::env::var(key).unwrap()).unwrap();
        let mut core = Core::start_with(CoreKind::SingBox, &path, &server)
            .await
            .unwrap();
        tx.send_replace(Route {
            endpoint: Some(core.endpoint.clone()),
            generation: generation as u64 + 1,
        });
        assert_eq!(client.get(&target).send().await.unwrap().status(), 204);
        let rates = traffic.sample(Duration::from_secs(1));
        assert!(rates.vpn.upload > 0.0 && rates.vpn.download > 0.0);
        assert_eq!(rates.direct.upload, 0.0);
        assert_eq!(rates.direct.download, 0.0);
        core.stop().await;
        assert!(!core.alive());
        assert!(client.get(&target).send().await.is_err());
    }
    let mut untrusted = Core::start_with(
        CoreKind::SingBox,
        &path,
        &parse_link(&std::env::var("VLESS_TEST_UNTRUSTED_URI").unwrap()).unwrap(),
    )
    .await
    .unwrap();
    tx.send_replace(Route {
        endpoint: Some(untrusted.endpoint.clone()),
        generation: 3,
    });
    assert!(client.get(&target).send().await.is_err());
    let fault = tokio::time::timeout(
        Duration::from_secs(5),
        untrusted.faults.wait_for(|v| v.is_some()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(*fault, Some("TLS до сервера: ошибка проверки сертификата"));
    drop(fault);
    untrusted.stop().await;
    stop.send(true).unwrap();
    gateway.await.unwrap().unwrap();
}
#[tokio::test]
#[ignore = "requires local TLS peer: scripts/e2e.py"]
async fn tls_verification_enforced() {
    use vless_chrome_client::{
        health,
        model::Settings,
        protocol::{CoreChoice, CorePaths},
    };

    let path = PathBuf::from(std::env::var_os("XRAY_BINARY").unwrap());
    let s = parse_link(&std::env::var("VLESS_TEST_UNTRUSTED_URI").unwrap()).unwrap();
    let mut core = Core::start(&path, &s).await.unwrap();
    let ep = &core.endpoint;
    let proxy = reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", ep.port))
        .unwrap()
        .basic_auth(&ep.username, &ep.password);
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    assert!(client.get("https://example.com").send().await.is_err());
    let reported = tokio::time::timeout(
        Duration::from_secs(12),
        core.faults.wait_for(|label| label.is_some()),
    )
    .await
    .expect("missing diagnostic from Xray")
    .unwrap();
    assert_eq!(
        *reported,
        Some("TLS до сервера: ошибка проверки сертификата")
    );
    drop(reported);
    core.stop().await;
    let mut paths = CorePaths::alongside_xray(path);
    paths.verify().await;
    let settings = Settings {
        core: CoreChoice::Xray,
        probe_url: std::env::var("VLESS_TEST_TARGET").unwrap(),
        ..Settings::default()
    };
    let Err(error) = health::start_probed(&paths, &s, &settings, true).await else {
        panic!("a verified TLS peer failure must prevent publishing a manual route");
    };
    assert!(error.to_string().contains("TLS до сервера"));
}

#[tokio::test]
#[ignore = "requires the local TLS Vision peer and its certificate from scripts/e2e.py"]
async fn refreshed_subscription_recovers_tls_vision() {
    use uuid::Uuid;
    use vless_chrome_client::{model::Config, protocol::CoreKind, subscription};

    let ca = std::fs::read(std::env::var_os("VLESS_TEST_CA").unwrap()).unwrap();
    let target = std::env::var("VLESS_TEST_TARGET").unwrap();
    let fresh = std::env::var("VLESS_TEST_TLS_VISION_URI").unwrap();
    let mut stale = parse_link(&fresh).unwrap();
    stale.user = Uuid::new_v4();
    let stale_id = stale.id;
    let source = Some(Uuid::new_v4());
    let client = |core: &Core| {
        let endpoint = &core.endpoint;
        let proxy = reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", endpoint.port))
            .unwrap()
            .basic_auth(&endpoint.username, &endpoint.password);
        reqwest::Client::builder()
            .no_proxy()
            .proxy(proxy)
            .add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap())
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap()
    };

    for (kind, path_var) in [
        (CoreKind::Xray, "XRAY_BINARY"),
        (CoreKind::SingBox, "SING_BOX_BINARY"),
    ] {
        let Some(path) = std::env::var_os(path_var).map(PathBuf::from) else {
            continue;
        };
        let mut config = Config::default();
        subscription::merge(&mut config, vec![stale.clone()], source);
        let mut core = Core::start_with(kind, &path, &config.servers[0])
            .await
            .unwrap();
        assert!(client(&core).get(&target).send().await.is_err());
        core.stop().await;

        subscription::merge(&mut config, subscription::parse(&fresh).unwrap(), source);
        let selected = config
            .servers
            .iter()
            .find(|s| Some(s.id) == config.primary)
            .unwrap();
        assert_ne!(selected.id, stale_id);
        let mut core = Core::start_with(kind, &path, selected).await.unwrap();
        let response = client(&core)
            .get(&target)
            .send()
            .await
            .unwrap_or_else(|error| {
                panic!(
                    "{} TLS Vision: {error}. {:?}",
                    kind.label(),
                    *core.faults.borrow()
                )
            });
        assert_eq!(response.status(), 204);
        core.stop().await;
    }
}

#[tokio::test]
#[ignore = "requires scripts/e2e.py"]
async fn manual_route_survives_an_untrusted_probe_site() {
    use std::sync::{Arc, Mutex};
    use vless_chrome_client::{
        failover::{self, Command},
        model::{Config, Mode, Settings, State},
    };

    let path = PathBuf::from(std::env::var_os("XRAY_BINARY").unwrap());
    let target = std::env::var("VLESS_TEST_TARGET").unwrap();
    let uri = std::env::var("VLESS_TEST_URI").unwrap();
    let mut expired = parse_link(&uri).unwrap();
    expired.user = uuid::Uuid::new_v4();
    expired.source = Some(uuid::Uuid::new_v4());
    let settings = Settings {
        launch_chrome: false,
        probe_url: target.clone(),
        ..Settings::default()
    };
    let mut config = Config {
        primary: Some(expired.id),
        servers: vec![expired],
        mode: Mode::Manual,
        settings,
        ..Config::default()
    };
    use vless_chrome_client::subscription::{one_profile, select_local_profile};
    select_local_profile(&mut config, one_profile(&uri).unwrap());
    let id = config.primary.unwrap();
    assert_ne!(id, config.servers[0].id);
    let state = Arc::new(Mutex::new(State::new(config)));
    state
        .lock()
        .unwrap()
        .quality
        .entry(id)
        .or_default()
        .cooldown_until = u64::MAX;
    let (tx, rx) = tokio::sync::mpsc::channel(8);
    let worker = tokio::spawn(failover::run(state.clone(), rx, std::env::temp_dir(), path));
    tx.send(Command::Connect).await.unwrap();
    tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            let ready = {
                let s = state.lock().unwrap();
                s.current == Some(id) && s.quality.get(&id).is_some_and(|q| q.last_error.is_some())
            };
            if ready {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("a failed HTTPS test must leave the manual route available");

    let pem = std::fs::read(std::env::var_os("VLESS_TEST_CA").unwrap()).unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", proxy::PORT)).unwrap())
        .add_root_certificate(reqwest::Certificate::from_pem(&pem).unwrap())
        .pool_max_idle_per_host(0)
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    assert_eq!(client.get(&target).send().await.unwrap().status(), 204);
    let remote_name = std::env::var("VLESS_BROWSER_TARGET").unwrap();
    assert_eq!(client.get(remote_name).send().await.unwrap().status(), 200);
    #[cfg(windows)]
    verify_chrome_route().await;
    tx.send(Command::Shutdown).await.unwrap();
    worker.await.unwrap();
    assert!(client.get(&target).send().await.is_err());
}

#[cfg(windows)]
async fn verify_chrome_route() {
    use vless_chrome_client::{chrome, model::Settings};

    let target = std::env::var("VLESS_BROWSER_TARGET").unwrap();
    let folder = PathBuf::from(std::env::var_os("VLESS_TEST_CA").unwrap())
        .parent()
        .unwrap()
        .join("chrome-fixture");
    let mut args = chrome::args(&folder);
    args.retain(|arg| arg != "chrome://version" && arg != "--new-window");
    let browser = chrome::discover(&Settings::default()).expect("Google Chrome on Windows runner");
    let output = tokio::time::timeout(
        Duration::from_secs(45),
        tokio::process::Command::new(browser)
            .args(args)
            .args(["--headless", "--dump-dom", &target])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("Chrome timed out")
    .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("vless-browser-route-verified"));
}
