use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};
use vless_chrome_client::{
    proxy::{self, Endpoint, Route},
    traffic::Traffic,
};
#[test]
fn local_upstream_rejects_all_gateway_ports() {
    let ports = proxy::Ports::default();
    for port in ports.all().into_iter().chain([0, 443, 1023]) {
        assert!(Endpoint::local(port, ports).is_err());
    }
    assert!(Endpoint::local(2080, ports).is_ok());
}

#[tokio::test]
async fn credentialed_core_cannot_downgrade_to_no_auth() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ep = Endpoint {
        port: listener.local_addr().unwrap().port(),
        username: "u".into(),
        password: "p".into(),
    };
    let peer = tokio::spawn(async move {
        let (mut c, _) = listener.accept().await.unwrap();
        let mut greeting = [0; 3];
        c.read_exact(&mut greeting).await.unwrap();
        assert_eq!(greeting, [5, 1, 2]);
        c.write_all(&[5, 0]).await.unwrap();
    });
    assert!(proxy::authenticate(&ep).await.is_err());
    peer.await.unwrap();
}

#[tokio::test]
async fn disconnected_rejects_connect() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let (_tx, rx) = watch::channel(Route::default());
    let (stop, srx) = watch::channel(false);
    let task = tokio::spawn(proxy::serve(l, rx, srx, Traffic::default()));
    let mut c = TcpStream::connect(addr).await.unwrap();
    c.write_all(&[5, 1, 0]).await.unwrap();
    let mut b = [0; 2];
    c.read_exact(&mut b).await.unwrap();
    assert_eq!(b, [5, 0]);
    c.write_all(&[5, 1, 0, 1, 127, 0, 0, 1, 1, 187])
        .await
        .unwrap();
    let mut b = [0; 10];
    c.read_exact(&mut b).await.unwrap();
    assert_eq!(b[1], 2);
    stop.send(true).unwrap();
    task.await.unwrap().unwrap();
}
#[tokio::test]
async fn udp_rejected() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let (_tx, rx) = watch::channel(Route::default());
    let (stop, srx) = watch::channel(false);
    let task = tokio::spawn(proxy::serve(l, rx, srx, Traffic::default()));
    let mut c = TcpStream::connect(addr).await.unwrap();
    c.write_all(&[5, 1, 0]).await.unwrap();
    let mut b = [0; 2];
    c.read_exact(&mut b).await.unwrap();
    c.write_all(&[5, 3, 0, 1]).await.unwrap();
    let mut b = [0; 10];
    c.read_exact(&mut b).await.unwrap();
    assert_eq!(b[1], 7);
    stop.send(true).unwrap();
    task.await.unwrap().unwrap();
}
#[tokio::test]
async fn remote_dns_preserved_and_switch_closes_stream() {
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ep = Endpoint {
        port: upstream.local_addr().unwrap().port(),
        username: "u".into(),
        password: "p".into(),
    };
    let peer = tokio::spawn(async move {
        let (mut c, _) = upstream.accept().await.unwrap();
        let mut h = [0; 3];
        c.read_exact(&mut h).await.unwrap();
        assert_eq!(h, [5, 1, 2]);
        c.write_all(&[5, 2]).await.unwrap();
        let mut a = [0; 5];
        c.read_exact(&mut a).await.unwrap();
        assert_eq!(a, [1, 1, b'u', 1, b'p']);
        c.write_all(&[1, 0]).await.unwrap();
        let mut h = [0; 4];
        c.read_exact(&mut h).await.unwrap();
        assert_eq!(h, [5, 1, 0, 3]);
        let n = c.read_u8().await.unwrap();
        let mut name = vec![0; n as usize];
        c.read_exact(&mut name).await.unwrap();
        assert_eq!(&name, b"unresolvable.invalid");
        let _ = c.read_u16().await.unwrap();
        c.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
            .await
            .unwrap();
        let b = c.read_u8().await.unwrap();
        c.write_u8(b).await.unwrap();
        let mut rest = [0; 1];
        assert_eq!(c.read(&mut rest).await.unwrap(), 0);
    });
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let (tx, rx) = watch::channel(Route {
        endpoint: Some(ep),
        generation: 1,
    });
    let (stop, srx) = watch::channel(false);
    let traffic = Traffic::default();
    let task = tokio::spawn(proxy::serve(l, rx, srx, traffic.clone()));
    let mut c = TcpStream::connect(addr).await.unwrap();
    c.write_all(&[5, 1, 0]).await.unwrap();
    let mut r = [0; 2];
    c.read_exact(&mut r).await.unwrap();
    let name = b"unresolvable.invalid";
    let mut r = vec![5, 1, 0, 3, name.len() as u8];
    r.extend(name);
    r.extend([1, 187]);
    c.write_all(&r).await.unwrap();
    let mut r = [0; 10];
    c.read_exact(&mut r).await.unwrap();
    assert_eq!(r[1], 0);
    c.write_u8(42).await.unwrap();
    assert_eq!(c.read_u8().await.unwrap(), 42);
    let rates = traffic.sample(Duration::from_secs(2));
    assert_eq!(rates.vpn.upload, 0.5);
    assert_eq!(rates.vpn.download, 0.5);
    assert_eq!(rates.direct.upload, 0.0);
    assert_eq!(rates.direct.download, 0.0);
    let idle = traffic.sample(Duration::from_secs(1));
    assert_eq!(idle.vpn.upload, 0.0);
    assert_eq!(idle.vpn.download, 0.0);
    tx.send_replace(Route {
        endpoint: None,
        generation: 2,
    });
    let mut r = [0; 1];
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), c.read(&mut r))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    peer.await.unwrap();
    stop.send(true).unwrap();
    task.await.unwrap().unwrap();
}
