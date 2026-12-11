use std::path::PathBuf;
use tokio::io::AsyncWriteExt;
use vless_chrome_client::{
    protocol::{self, Core, CoreKind},
    proxy::Endpoint,
    subscription::parse_link,
};

#[tokio::test]
#[ignore = "requires XRAY_BINARY and SING_BOX_BINARY pinned binaries"]
async fn supported_configs_and_core_lifecycle() {
    for (kind, path, parameters) in [
        (CoreKind::Xray, "XRAY_BINARY", &[
            "type=tcp&security=tls",
            "type=ws&security=tls&host=example.com&path=%2Fws%3Fed%3D1024",
            "type=grpc&security=tls&serviceName=service&authority=example.com",
            "type=httpupgrade&security=tls&host=example.com&path=%2Fws",
            "type=xhttp&security=tls&host=example.com&mode=packet-up&path=%2Fx",
            "type=tcp&security=tls&headerType=http&host=example.com",
            "type=tcp&security=tls&flow=xtls-rprx-vision",
            "type=tcp&security=reality&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abcd&flow=xtls-rprx-vision",
        ][..]),
        (CoreKind::SingBox, "SING_BOX_BINARY", &[
            "type=tcp&security=tls",
            "type=ws&security=tls&host=example.com&path=%2Fws%3Fed%3D1024",
            "type=grpc&security=tls&serviceName=service",
            "type=httpupgrade&security=tls&host=example.com&path=%2Fws",
            "type=http&security=tls&host=example.com&path=%2Fh2",
            "type=quic&security=tls",
            "type=tcp&security=tls&headerType=http&host=example.com",
            "type=tcp&security=reality&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abcd&flow=xtls-rprx-vision",
        ][..]),
    ] {
        let path = PathBuf::from(std::env::var_os(path).expect("Supply the pinned official core"));
        protocol::check_core_version(kind, &path).await.unwrap();
        for params in parameters {
            let mut server = parse_link(&format!(
                "vless://00000000-0000-0000-0000-000000000001@example.com:443?{params}&sni=example.com"
            )).unwrap();
            if kind == CoreKind::SingBox && *params == "type=tcp&security=tls" {
                server.domain_strategy = "prefer_ipv4".into();
            }
            let endpoint = Endpoint { port: 10999, username: "u".into(), password: "p".into() };
            let (args, config) = match kind {
                CoreKind::Xray => (&["run", "-test", "-config", "stdin:", "-format", "json"][..],
                    protocol::configuration(&server, &endpoint)),
                CoreKind::SingBox => (&["check", "-c", "stdin"][..],
                    protocol::sing_box_with_resolver(&server, &endpoint, protocol::CoreChoice::SingBoxDoh)),
            };
            let mut child = protocol::command(&path).args(args).spawn().unwrap();
            child.stdin.take().unwrap().write_all(&serde_json::to_vec(&config).unwrap()).await.unwrap();
            assert!(child.wait().await.unwrap().success(), "{} {params}", kind.label());
            let mut core = Core::start_with(kind, &path, &server).await.unwrap();
            assert!(core.alive());
            core.stop().await;
            assert!(!core.alive());
        }
    }
}
