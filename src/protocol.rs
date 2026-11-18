//! Xray secrets are passed via stdin, never files or process arguments.
use crate::{
    model::Server,
    proxy::{self, Endpoint},
};
use anyhow::{bail, ensure, Result};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::watch,
};
use uuid::Uuid;
use zeroize::Zeroize;
pub const XRAY_VERSION: &str = "26.11.9";
pub fn executable() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Нет каталога приложения"))?
        .join(if cfg!(windows) { "xray.exe" } else { "xray" }))
}
pub fn configuration(s: &Server, ep: &Endpoint) -> Value {
    let mut stream = json!({"network":s.transport,"security":s.security});
    if s.security == "reality" {
        stream["realitySettings"] = json!({"serverName":s.sni,"fingerprint":s.fingerprint,"password":s.public_key,"shortId":s.short_id,"spiderX":s.spider_x,"mldsa65Verify":s.mldsa65_verify,"show":false});
    } else {
        stream["tlsSettings"] =
            json!({"serverName":s.sni,"allowInsecure":false,"fingerprint":s.fingerprint});
        if !s.alpn.is_empty() {
            stream["tlsSettings"]["alpn"] = json!(s.alpn);
        }
    }
    match s.transport.as_str() {
        "ws" => stream["wsSettings"] = json!({"path":s.path,"host":s.ws_host}),
        "grpc" => {
            stream["grpcSettings"] = json!({"serviceName":s.service_name,"authority":s.authority,"multiMode":s.multi_mode})
        }
        _ => {}
    }
    json!({"log":{"loglevel":"info","access":"none","dnsLog":false},"inbounds":[{"listen":"127.0.0.1","port":ep.port,"protocol":"socks","settings":{"auth":"password","accounts":[{"user":ep.username,"pass":ep.password}],"udp":false}}],"outbounds":[{"tag":"vpn","protocol":"vless","settings":{"vnext":[{"address":s.host,"port":s.port,"users":[{"id":s.user.to_string(),"encryption":"none","flow":s.flow}]}]},"streamSettings":stream}]})
}
pub fn command(path: &Path) -> Command {
    let mut c = Command::new(path);
    c.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().to_ascii_lowercase().starts_with("xray") {
            c.env_remove(k);
        }
    }
    #[cfg(windows)]
    c.creation_flags(0x08000000);
    c
}
// Both pipes are drained, but only fixed diagnostic labels may reach the interface.
fn fault_label(line: &[u8]) -> Option<&'static str> {
    let text = std::str::from_utf8(line).ok()?;
    const SIGNS: &[(&str, &str)] = &[
        (
            "REALITY: received real certificate",
            "REALITY: сервер не подтвердил подлинность",
        ),
        (
            "REALITY: processed invalid connection",
            "REALITY: сервер не подтвердил подлинность",
        ),
        (
            "REALITY: failed to get fingerprint",
            "REALITY: отпечаток TLS не принят",
        ),
        ("x509:", "TLS до сервера: ошибка проверки сертификата"),
        (
            "failed to decode response header",
            "VLESS: не получен корректный ответ сервера",
        ),
        ("bad handshake", "Транспорт: сервер отклонил рукопожатие"),
        ("connection refused", "TCP: сервер отклонил соединение"),
        ("no such host", "DNS: Xray не разрешил имя узла"),
    ];
    SIGNS
        .iter()
        .find_map(|(sign, label)| text.contains(sign).then_some(*label))
}

async fn read_faults(pipe: impl AsyncRead + Unpin, tx: watch::Sender<Option<&'static str>>) {
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    while let Ok(bytes) = reader.fill_buf().await {
        if bytes.is_empty() {
            break;
        }
        let newline = bytes.iter().position(|b| *b == b'\n');
        let n = newline.unwrap_or(bytes.len());
        let keep = n.min(8192 - line.len());
        line.extend_from_slice(&bytes[..keep]);
        if newline.is_some() {
            if let Some(label) = fault_label(&line) {
                tx.send_replace(Some(label));
            }
            line.zeroize();
            line.clear();
        }
        reader.consume(n + usize::from(newline.is_some()));
    }
    line.zeroize();
}

pub struct Core {
    pub endpoint: Endpoint,
    pub faults: watch::Receiver<Option<&'static str>>,
    child: Child,
    #[cfg(windows)]
    _job: winjob::Job,
}
impl Core {
    pub async fn start(path: &Path, server: &Server) -> Result<Self> {
        for _ in 0..3 {
            let reservation = std::net::TcpListener::bind("127.0.0.1:0")?;
            let ep = Endpoint {
                port: reservation.local_addr()?.port(),
                username: Uuid::new_v4().simple().to_string(),
                password: Uuid::new_v4().simple().to_string(),
            };
            let mut bytes = serde_json::to_vec(&configuration(server, &ep))?;
            drop(reservation);
            let mut child = command(path)
                .args(["run", "-config", "stdin:", "-format", "json"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|_| anyhow::anyhow!("Не удалось запустить Xray"))?;
            #[cfg(windows)]
            let job = winjob::Job::attach(&child)?;
            let (tx, faults) = watch::channel(None);
            if let Some(pipe) = child.stdout.take() {
                tokio::spawn(read_faults(pipe, tx.clone()));
            }
            if let Some(pipe) = child.stderr.take() {
                tokio::spawn(read_faults(pipe, tx));
            }
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| anyhow::anyhow!("Нет stdin ядра"))?;
            let written = stdin.write_all(&bytes).await;
            bytes.zeroize();
            drop(stdin);
            if written.is_err() {
                let _ = child.kill().await;
                continue;
            }
            let mut core = Self {
                endpoint: ep,
                faults,
                child,
                #[cfg(windows)]
                _job: job,
            };
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while tokio::time::Instant::now() < deadline {
                if core.child.try_wait()?.is_some() {
                    break;
                }
                if tokio::time::timeout(
                    Duration::from_millis(300),
                    proxy::authenticate(&core.endpoint),
                )
                .await
                .is_ok_and(|v| v.is_ok())
                {
                    return Ok(core);
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            core.stop().await;
        }
        bail!("Xray не принял конфигурацию или порт недоступен")
    }
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub async fn stop(&mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}
pub async fn check_version(path: &Path) -> Result<()> {
    let mut c = command(path);
    c.arg("version").stdout(Stdio::piped());
    let o = tokio::time::timeout(Duration::from_secs(5), c.output()).await??;
    ensure!(
        o.status.success()
            && String::from_utf8_lossy(&o.stdout).starts_with(&format!("Xray {XRAY_VERSION} ")),
        "Нужен Xray 26.11.9"
    );
    Ok(())
}
#[cfg(windows)]
mod winjob {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::*,
    };
    pub struct Job(HANDLE);
    // Owned handle is only closed on drop; it is not shared with another thread.
    unsafe impl Send for Job {}
    impl Job {
        pub fn attach(child: &Child) -> Result<Self> {
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                ensure!(!h.is_null(), "Job unavailable");
                let job = Self(h);
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                ensure!(
                    SetInformationJobObject(
                        h,
                        JobObjectExtendedLimitInformation,
                        &info as *const _ as *const _,
                        std::mem::size_of_val(&info) as u32
                    ) != 0,
                    "Job limits failed"
                );
                let raw = child
                    .raw_handle()
                    .ok_or_else(|| anyhow::anyhow!("Child handle unavailable"))?;
                ensure!(
                    AssignProcessToJobObject(h, raw as HANDLE) != 0,
                    "Job assignment failed"
                );
                Ok(job)
            }
        }
    }
    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
