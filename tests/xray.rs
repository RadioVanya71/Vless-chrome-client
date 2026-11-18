use std::path::PathBuf;
use tokio::io::AsyncWriteExt;
use vless_chrome_client::{
    protocol::{self, Core},
    proxy::Endpoint,
    subscription::parse_link,
};
#[tokio::test]
#[ignore = "requires XRAY_BINARY pinned binary"]
async fn supported_configs_and_core_lifecycle() {
    let path = PathBuf::from(std::env::var_os("XRAY_BINARY").expect("Set XRAY_BINARY"));
    protocol::check_version(&path).await.unwrap();
    for params in ["type=tcp&security=tls","type=ws&security=tls&host=example.com&path=%2Fws","type=grpc&security=tls&serviceName=service","type=tcp&security=tls&flow=xtls-rprx-vision","type=tcp&security=reality&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abcd&flow=xtls-rprx-vision","type=grpc&security=reality&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abcd&serviceName=service"]{let s=parse_link(&format!("vless://00000000-0000-0000-0000-000000000001@example.com:443?{params}&sni=example.com")).unwrap();let ep=Endpoint{port:10999,username:"u".into(),password:"p".into()};let mut child=protocol::command(&path).args(["run","-test","-config","stdin:","-format","json"]).spawn().unwrap();child.stdin.take().unwrap().write_all(&serde_json::to_vec(&protocol::configuration(&s,&ep)).unwrap()).await.unwrap();assert!(child.wait().await.unwrap().success());let mut core=Core::start(&path,&s).await.unwrap();assert!(core.alive());core.stop().await;assert!(!core.alive());}
}
