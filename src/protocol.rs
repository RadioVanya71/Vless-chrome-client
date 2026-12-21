//! Both cores receive generated configuration over stdin.
use crate::{
    model::Server,
    proxy::{self, Endpoint},
};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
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
use zeroize::{Zeroize, Zeroizing};
pub const XRAY_VERSION: &str = "26.11.9";
pub const SING_BOX_VERSION: &str = "1.14.9";
pub(crate) const TLS_CERTIFICATE_ERROR: &str = "TLS до сервера: ошибка проверки сертификата";
pub(crate) const REALITY_AUTH_ERROR: &str = "REALITY: сервер не подтвердил подлинность";
pub(crate) const REALITY_FINGERPRINT_ERROR: &str = "REALITY: отпечаток TLS не принят";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum CoreChoice {
    #[default]
    Auto,
    SingBox,
    SingBoxDoh,
    Xray,
}

impl CoreChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Авто (sing-box → Xray)",
            Self::SingBox => "sing-box",
            Self::SingBoxDoh => "sing-box · DNS через doh.pub",
            Self::Xray => "Xray-core",
        }
    }

    fn candidates(self) -> &'static [CoreKind] {
        match self {
            Self::Auto => &[CoreKind::SingBox, CoreKind::Xray],
            Self::SingBox | Self::SingBoxDoh => &[CoreKind::SingBox],
            Self::Xray => &[CoreKind::Xray],
        }
    }

    pub(crate) fn uses_doh(self, server: &Server) -> bool {
        self == Self::SingBoxDoh && server.host.parse::<std::net::IpAddr>().is_err()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CoreKind {
    SingBox,
    Xray,
}

impl CoreKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::SingBox => "sing-box",
            Self::Xray => "Xray",
        }
    }

    fn filename(self) -> &'static str {
        match self {
            Self::SingBox => "sing-box.exe",
            Self::Xray => "xray.exe",
        }
    }

    fn version(self) -> &'static str {
        match self {
            Self::SingBox => SING_BOX_VERSION,
            Self::Xray => XRAY_VERSION,
        }
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            Self::SingBox => &["run", "-c", "stdin", "--disable-color"],
            Self::Xray => &["run", "-config", "stdin:", "-format", "json"],
        }
    }

    pub fn supports(self, s: &Server) -> Result<()> {
        match self {
            Self::SingBox => {
                ensure!(s.transport != "xhttp", "Транспорт XHTTP требует Xray");
                ensure!(s.encryption == "none", "VLESS encryption требует Xray");
                ensure!(
                    s.authority.is_empty() && !s.multi_mode,
                    "gRPC authority/multi требует Xray"
                );
                ensure!(s.mldsa65_verify.is_empty(), "Проверка ML-DSA требует Xray");
                ensure!(
                    matches!(s.spider_x.as_str(), "" | "/"),
                    "Параметр spiderX требует Xray"
                );
                ensure!(
                    s.transport != "httpupgrade" || s.early_data == 0,
                    "HTTPUpgrade с early data требует Xray"
                );
                ensure!(
                    matches!(
                        s.sing_box_fingerprint(),
                        "none"
                            | "chrome"
                            | "firefox"
                            | "safari"
                            | "ios"
                            | "edge"
                            | "qq"
                            | "random"
                            | "randomized"
                            | "360"
                            | "android"
                    ),
                    "Отпечаток TLS не поддерживается sing-box"
                );
            }
            Self::Xray => {
                ensure!(
                    s.domain_strategy.is_empty() || s.host.parse::<std::net::IpAddr>().is_ok(),
                    "Выбор IP сервера из профиля требует sing-box"
                );
                ensure!(
                    !matches!(s.transport.as_str(), "http" | "quic"),
                    "Этот транспорт требует sing-box"
                );
                ensure!(
                    s.packet_encoding.as_deref() != Some("packetaddr"),
                    "packetaddr требует sing-box"
                );
                ensure!(
                    s.security != "reality" || s.alpn.is_empty(),
                    "ALPN в REALITY требует sing-box"
                );
                ensure!(
                    s.early_data == 0
                        || s.early_data_header
                            .eq_ignore_ascii_case("Sec-WebSocket-Protocol"),
                    "Настраиваемый заголовок early data требует sing-box"
                );
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct CorePaths {
    pub sing_box: PathBuf,
    pub xray: PathBuf,
    available: [bool; 2],
    pub(crate) issues: Vec<String>,
}

impl CorePaths {
    pub fn alongside_xray(xray: PathBuf) -> Self {
        let sing_box = xray.with_file_name(if cfg!(windows) {
            "sing-box.exe"
        } else {
            "sing-box"
        });
        Self {
            sing_box,
            xray,
            available: [false; 2],
            issues: Vec::new(),
        }
    }

    pub async fn verify(&mut self) {
        let (sing_box, xray) = tokio::join!(
            check_core_version(CoreKind::SingBox, &self.sing_box),
            check_core_version(CoreKind::Xray, &self.xray)
        );
        self.available = [sing_box.is_ok(), xray.is_ok()];
        self.issues = [sing_box, xray]
            .into_iter()
            .filter_map(|result| result.err().map(|e| e.to_string()))
            .collect();
    }

    pub fn available(&self, kind: CoreKind) -> bool {
        self.available[match kind {
            CoreKind::SingBox => 0,
            CoreKind::Xray => 1,
        }]
    }

    pub fn ready(&self, choice: CoreChoice) -> bool {
        choice.candidates().iter().any(|kind| self.available(*kind))
    }

    pub fn candidates(
        &self,
        choice: CoreChoice,
        server: &Server,
    ) -> Result<Vec<(CoreKind, &Path)>> {
        let mut candidates = Vec::new();
        let mut failures = Vec::new();
        for &kind in choice.candidates() {
            let result = kind.supports(server).and_then(|()| {
                ensure!(self.available(kind), "Нужна версия {}", kind.version());
                Ok(())
            });
            match result {
                Ok(()) => candidates.push((
                    kind,
                    match kind {
                        CoreKind::SingBox => self.sing_box.as_path(),
                        CoreKind::Xray => self.xray.as_path(),
                    },
                )),
                Err(error) => failures.push(format!("{}: {error}", kind.label())),
            }
        }
        ensure!(!candidates.is_empty(), "{}", failures.join(" · "));
        Ok(candidates)
    }
}

pub fn executable() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Нет каталога приложения"))?
        .join(if cfg!(windows) { "xray.exe" } else { "xray" }))
}
pub fn configuration(s: &Server, ep: &Endpoint) -> Value {
    let mut stream = json!({"network":s.transport,"security":s.security});
    if s.security == "reality" {
        stream["realitySettings"] = json!({"serverName":s.sni,"fingerprint":s.xray_fingerprint(),"password":s.public_key,"shortId":s.short_id,"spiderX":s.spider_x,"mldsa65Verify":s.mldsa65_verify,"show":false});
    } else {
        let fingerprint = if s.fingerprint == "none" {
            "unsafe"
        } else {
            s.xray_fingerprint()
        };
        stream["tlsSettings"] = json!({
            "serverName":s.sni, "allowInsecure":false, "useSystemCA":true,
            "fingerprint":fingerprint
        });
        if !s.alpn.is_empty() {
            stream["tlsSettings"]["alpn"] = json!(s.alpn);
        }
    }
    match s.transport.as_str() {
        "ws" | "httpupgrade" => {
            let mut path = s.transport_path();
            if s.early_data > 0 {
                let join = if path.contains('?') { '&' } else { '?' };
                path.push_str(&format!("{join}ed={}", s.early_data));
            }
            let field = if s.transport == "ws" {
                "wsSettings"
            } else {
                "httpupgradeSettings"
            };
            stream[field] = json!({"path":path,"host":s.ws_host});
        }
        "grpc" => {
            stream["grpcSettings"] = json!({"serviceName":s.service_name,"authority":s.authority,"multiMode":s.multi_mode})
        }
        "xhttp" => {
            stream["xhttpSettings"] =
                json!({"path":s.path,"host":s.ws_host,"mode":s.transport_mode})
        }
        "tcp" if s.header_type == "http" => {
            let hosts = transport_hosts(&s.ws_host);
            stream["tcpSettings"] = json!({"header":{"type":"http","request":{
                "path":[s.path], "headers":{"Host":hosts}
            }}});
        }
        _ => {}
    }
    json!({"log":{"loglevel":"info","access":"none","dnsLog":false},"inbounds":[{"listen":"127.0.0.1","port":ep.port,"protocol":"socks","settings":{"auth":"password","accounts":[{"user":ep.username,"pass":ep.password}],"udp":false}}],"outbounds":[{"tag":"vpn","protocol":"vless","settings":{"vnext":[{"address":s.host,"port":s.port,"users":[{"id":s.user.to_string(),"encryption":s.encryption,"flow":s.flow}]}]},"streamSettings":stream}]})
}

fn transport_hosts(host: &str) -> Vec<&str> {
    host.split([',', '|']).filter(|v| !v.is_empty()).collect()
}

pub fn sing_box_configuration(s: &Server, ep: &Endpoint) -> Value {
    sing_box_with_resolver(s, ep, CoreChoice::SingBox)
}

pub fn sing_box_with_resolver(s: &Server, ep: &Endpoint, choice: CoreChoice) -> Value {
    let mut tls = json!({"enabled":true, "server_name":s.sni, "insecure":false});
    let fingerprint = s.sing_box_fingerprint();
    if fingerprint != "none" {
        tls["utls"] = json!({"enabled":true,"fingerprint":fingerprint});
    }
    if !s.alpn.is_empty() {
        tls["alpn"] = json!(s.alpn);
    }
    if s.security == "reality" {
        tls["reality"] = json!({"enabled":true,"public_key":s.public_key,"short_id":s.short_id});
    }
    let mut outbound = json!({
        "type":"vless","tag":"vpn","server":s.host,"server_port":s.port,"uuid":s.user,
        "flow":s.flow.strip_suffix("-udp443").unwrap_or(&s.flow),"network":"tcp","tls":tls,
        "packet_encoding":s.packet_encoding.as_deref().unwrap_or("")
    });
    let mut resolvers = vec![json!({"type":"local","tag":"system"})];
    // Only the VLESS peer gets this resolver. Website names stay in SOCKS,
    // and the DoH service itself uses the system resolver to bootstrap.
    let resolver = if choice.uses_doh(s) {
        resolvers.push(json!({
            "type":"https","tag":"peer-dns","server":"doh.pub",
            "path":"/dns-query","domain_resolver":"system",
            "tls":{"enabled":true,"server_name":"doh.pub","insecure":false}
        }));
        "peer-dns"
    } else {
        "system"
    };
    if !s.domain_strategy.is_empty() {
        outbound["domain_resolver"] = json!({"server":resolver,"strategy":s.domain_strategy});
    } else if choice.uses_doh(s) {
        outbound["domain_resolver"] = json!(resolver);
    }
    let transport = match s.transport.as_str() {
        "ws" => {
            let mut ws = json!({"type":"ws","path":s.transport_path()});
            if !s.ws_host.is_empty() {
                ws["headers"] = json!({"Host":s.ws_host});
            }
            if s.early_data > 0 {
                ws["max_early_data"] = json!(s.early_data);
                ws["early_data_header_name"] = json!(s.early_data_header);
            }
            ws
        }
        "httpupgrade" => json!({"type":"httpupgrade","path":s.transport_path(),"host":s.ws_host}),
        "grpc" => json!({"type":"grpc","service_name":s.service_name}),
        "http" => json!({"type":"http","path":s.path,"host":transport_hosts(&s.ws_host)}),
        "quic" => json!({"type":"quic"}),
        "tcp" if s.header_type == "http" => json!({"type":"http","method":"GET","path":s.path,
            "headers":{"Host":transport_hosts(&s.ws_host)}}),
        _ => Value::Null,
    };
    if !transport.is_null() {
        outbound["transport"] = transport;
    }
    json!({
        "log":{"level":"info"},
        "dns":{"servers":resolvers},
        "inbounds":[{"type":"mixed","tag":"local","listen":"127.0.0.1","listen_port":ep.port,
            "users":[{"username":ep.username,"password":ep.password}]}],
        "outbounds":[outbound],
        "route":{"final":"vpn","default_domain_resolver":"system"}
    })
}
pub fn command(path: &Path) -> Command {
    let mut c = Command::new(path);
    c.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (k, _) in std::env::vars_os() {
        let k_lower = k.to_string_lossy().to_ascii_lowercase();
        if k_lower.starts_with("xray")
            || k_lower.starts_with("sing_box")
            || k_lower == "sslkeylogfile"
        {
            c.env_remove(k);
        }
    }
    #[cfg(windows)]
    c.creation_flags(0x08000000);
    c
}
// Both pipes are drained, but only fixed diagnostic labels may reach the interface.
pub(crate) const SIGNS: &[(&str, &str)] = &[
    ("REALITY: received real certificate", REALITY_AUTH_ERROR),
    ("REALITY: processed invalid connection", REALITY_AUTH_ERROR),
    (
        "REALITY: failed to get fingerprint",
        REALITY_FINGERPRINT_ERROR,
    ),
    ("REALITY verification failed", REALITY_AUTH_ERROR),
    ("reality verification failed", REALITY_AUTH_ERROR),
    ("x509:", TLS_CERTIFICATE_ERROR),
    (
        "found outer tls version",
        "TLS до сервера: для Vision нужен TLS 1.3",
    ),
    (
        "tls: handshake failure",
        "TLS до сервера: рукопожатие отклонено",
    ),
    (
        "tls: protocol version not supported",
        "TLS до сервера: версия TLS отклонена",
    ),
    (
        "unexpected response version",
        "VLESS: узел ответил другим протоколом или версией",
    ),
    (
        "failed to decode response header addons",
        "VLESS: повреждены параметры ответа",
    ),
    (
        "failed to read response version",
        "VLESS: нет первого байта ответа",
    ),
    (
        "failed to decode response header",
        "VLESS: не получен корректный ответ сервера",
    ),
    ("invalid response version", "VLESS: неверная версия ответа"),
    ("unknown uTLS fingerprint", "Неподдерживаемый отпечаток TLS"),
    ("bad handshake", "Транспорт: сервер отклонил рукопожатие"),
    ("websocket: bad status", "WebSocket: сервер отклонил запрос"),
    ("actively refused", "TCP: сервер отклонил соединение"),
    ("connection refused", "TCP: сервер отклонил соединение"),
    (
        "forcibly closed by the remote host",
        "TCP: соединение сброшено",
    ),
    ("connection reset by peer", "TCP: соединение сброшено"),
    (
        "forbidden by its access permissions",
        "TCP: Windows запретила соединение",
    ),
    ("network is unreachable", "TCP: сеть недоступна"),
    ("no such host", "DNS: ядро не разрешило имя узла"),
    ("exchange failed", "DNS: ядро не получило ответ"),
    ("i/o timeout", "TCP/TLS: таймаут подключения"),
    ("decode config", "Ядро отклонило конфигурацию"),
    ("unknown fingerprint", "Неподдерживаемый отпечаток TLS"),
];

fn fault_label(line: &[u8]) -> Option<&'static str> {
    let text = std::str::from_utf8(line).ok()?;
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
    pub kind: CoreKind,
    child: Child,
    #[cfg(windows)]
    _job: winjob::Job,
}
impl Core {
    pub async fn start(path: &Path, server: &Server) -> Result<Self> {
        Self::start_with(CoreKind::Xray, path, server).await
    }

    pub async fn start_with(kind: CoreKind, path: &Path, server: &Server) -> Result<Self> {
        Self::start_for_choice(kind, path, server, CoreChoice::Auto).await
    }

    pub(crate) async fn start_for_choice(
        kind: CoreKind,
        path: &Path,
        server: &Server,
        choice: CoreChoice,
    ) -> Result<Self> {
        kind.supports(server)?;
        let mut last_fault = None;
        for _ in 0..3 {
            let reservation = std::net::TcpListener::bind("127.0.0.1:0")?;
            let ep = Endpoint {
                port: reservation.local_addr()?.port(),
                username: Uuid::new_v4().simple().to_string(),
                password: Uuid::new_v4().simple().to_string(),
            };
            let config = match kind {
                CoreKind::Xray => configuration(server, &ep),
                CoreKind::SingBox => sing_box_with_resolver(server, &ep, choice),
            };
            let bytes = Zeroizing::new(serde_json::to_vec(&config)?);
            drop(config);
            drop(reservation);
            let mut child = command(path)
                .args(kind.args())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| anyhow::anyhow!(launch_error(kind.filename(), &e)))?;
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
            drop(stdin);
            if written.is_err() {
                let _ = child.kill().await;
                continue;
            }
            let mut core = Self {
                endpoint: ep,
                faults,
                kind,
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
            last_fault = (*core.faults.borrow()).or(last_fault);
        }
        bail!(
            "{}: {}",
            kind.label(),
            last_fault.unwrap_or("ошибка конфигурации или порт не открылся")
        )
    }
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub async fn stop(&mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}
// Only fixed labels and numeric OS codes may be sent to Chrome.
pub(crate) fn launch_error(file: &str, error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    let missing = "файл не найден. Проверьте комплект установки";
    let denied = "доступ запрещён. Проверьте права и журнал защиты";
    let blocked = "запуск запрещён политикой. Обратитесь к администратору";
    let code = error.raw_os_error();
    let reason = match code {
        Some(1260) if cfg!(windows) => blocked,
        Some(193) if cfg!(windows) => "неверный формат приложения",
        _ if error.kind() == ErrorKind::NotFound => missing,
        _ if error.kind() == ErrorKind::PermissionDenied => denied,
        _ => "не удалось запустить",
    };
    match code {
        Some(n) => format!("{file} — {reason} (код {n})"),
        None => format!("{file} — {reason}"),
    }
}

#[test]
fn launch_errors_do_not_expose_private_paths() {
    use std::io::{Error, ErrorKind};
    let err = Error::new(ErrorKind::PermissionDenied, "private-path");
    let message = launch_error("xray.exe", &err);
    assert!(message.contains("доступ запрещён") && !message.contains("private-path"));
    let missing = Error::from(ErrorKind::NotFound);
    assert!(launch_error("sing-box.exe", &missing).contains("файл не найден"));
    #[cfg(windows)]
    {
        let policy = Error::from_raw_os_error(1260);
        let message = launch_error("vless-chrome-client.exe", &policy);
        assert!(message.contains("политикой") && message.contains("1260"));
    }
}

pub async fn check_version(path: &Path) -> Result<()> {
    check_core_version(CoreKind::Xray, path).await
}

pub async fn check_core_version(kind: CoreKind, path: &Path) -> Result<()> {
    let mut c = command(path);
    c.arg("version").stdout(Stdio::piped());
    let o = tokio::time::timeout(Duration::from_secs(5), c.output())
        .await
        .map_err(|_| anyhow::anyhow!("{} — нет ответа за 5 секунд", kind.filename()))?
        .map_err(|e| anyhow::anyhow!(launch_error(kind.filename(), &e)))?;
    ensure!(
        o.status.success(),
        "{} — проверка версии завершилась с ошибкой",
        kind.filename()
    );
    let version = String::from_utf8_lossy(&o.stdout);
    let first = version.lines().next().unwrap_or_default();
    let actual_version = match kind {
        CoreKind::Xray => first
            .strip_prefix("Xray ")
            .and_then(|line| line.split_whitespace().next()),
        CoreKind::SingBox => first.strip_prefix("sing-box version ").map(str::trim),
    };
    ensure!(
        actual_version == Some(kind.version()),
        "Нужен {} {}",
        kind.label(),
        kind.version()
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
