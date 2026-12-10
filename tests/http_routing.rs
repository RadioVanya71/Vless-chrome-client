use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::{watch, Semaphore},
};
use vless_chrome_client::{
    http_proxy::{self, Gateway, Policy},
    proxy::{Ports, Route},
    routing::{Action, Match, Rule},
    traffic::Traffic,
};

#[tokio::test]
async fn selected_http_routes_direct_and_block_without_vpn_fallback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http = listener.local_addr().unwrap().port();
    let (_routes, route) = watch::channel(Route::default());
    let (rules, rx) = watch::channel(Arc::new(vec![
        Rule::new("vpn.invalid", Match::Exact, Action::Vpn).unwrap(),
        Rule::new("blocked.invalid", Match::Exact, Action::Block).unwrap(),
    ]));
    let (stop, stop_rx) = watch::channel(false);
    let traffic = Traffic::default();
    let gateway = tokio::spawn(http_proxy::serve(
        listener,
        Policy::Selected,
        Gateway {
            route,
            rules: rx,
            stop: stop_rx,
            ports: Ports::default(),
            permits: Arc::new(Semaphore::new(8)),
            traffic: traffic.clone(),
        },
    ));
    let source = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let direct = format!("http://{}/origin?direct", source.local_addr().unwrap());
    let origin = tokio::spawn(async move {
        let (mut stream, _) = source.accept().await.unwrap();
        let mut headers = Vec::new();
        while !headers.ends_with(b"\r\n\r\n") {
            assert!(headers.len() < 4096);
            headers.push(stream.read_u8().await.unwrap());
        }
        assert!(headers.starts_with(b"GET /origin?direct HTTP/1.1\r\n"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\ndirect")
            .await
            .unwrap();
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{http}")).unwrap())
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    assert_eq!(
        client
            .get(direct)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "direct"
    );
    origin.await.unwrap();
    assert_eq!(
        client
            .get("http://blocked.invalid/")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        client
            .get("http://vpn.invalid/")
            .send()
            .await
            .unwrap()
            .status(),
        502
    );
    assert!(client.get("https://vpn.invalid/").send().await.is_err());
    rules.send_replace(Arc::new(vec![Rule::new(
        "vpn.invalid",
        Match::Exact,
        Action::Block,
    )
    .unwrap()]));
    assert_eq!(
        client
            .get("http://vpn.invalid/")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let rates = traffic.sample(Duration::from_secs(1));
    assert!(rates.direct.upload > 0.0);
    assert!(rates.direct.download >= 6.0);
    assert_eq!(rates.vpn.upload, 0.0);
    assert_eq!(rates.vpn.download, 0.0);
    stop.send(true).unwrap();
    gateway.await.unwrap().unwrap();
}

#[tokio::test]
async fn port_in_use_is_reported() {
    let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = occupied.local_addr().unwrap().port();
    let error = vless_chrome_client::proxy::bind_port(port)
        .await
        .unwrap_err();
    assert!(error.to_string().contains(&port.to_string()));
}
