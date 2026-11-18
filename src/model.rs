use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use uuid::Uuid;
// No Debug: credential-bearing models must not be logged.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Server {
    pub id: Uuid,
    pub name: String,
    pub custom_name: Option<String>,
    pub auto: bool,
    pub source: Option<Uuid>,
    pub host: String,
    pub port: u16,
    pub user: Uuid,
    pub security: String,
    pub transport: String,
    pub sni: String,
    pub fingerprint: String,
    pub public_key: String,
    pub short_id: String,
    pub flow: String,
    pub path: String,
    pub ws_host: String,
    pub service_name: String,
    pub authority: String,
    pub multi_mode: bool,
    pub alpn: Vec<String>,
    pub spider_x: String,
    pub mldsa65_verify: String,
}
impl Server {
    pub fn label(&self) -> &str {
        self.custom_name
            .as_deref()
            .filter(|x| !x.is_empty())
            .unwrap_or(&self.name)
    }
    pub fn connection_differences(&self, other: &Self) -> Vec<&'static str> {
        let reality = self.security == "reality" || other.security == "reality";
        let tls = self.security == "tls" || other.security == "tls";
        let ws = self.transport == "ws" || other.transport == "ws";
        let grpc = self.transport == "grpc" || other.transport == "grpc";
        [
            ("адрес", self.host != other.host),
            ("порт", self.port != other.port),
            ("UUID", self.user != other.user),
            ("транспорт", self.transport != other.transport),
            ("TLS / REALITY", self.security != other.security),
            ("flow", self.flow != other.flow),
            ("SNI", self.sni != other.sni),
            ("отпечаток TLS", self.fingerprint != other.fingerprint),
            ("ALPN", tls && self.alpn != other.alpn),
            (
                "публичный ключ REALITY",
                reality && self.public_key != other.public_key,
            ),
            ("short ID", reality && self.short_id != other.short_id),
            ("spiderX", reality && self.spider_x != other.spider_x),
            (
                "ML-DSA",
                reality && self.mldsa65_verify != other.mldsa65_verify,
            ),
            ("путь WS", ws && self.path != other.path),
            ("Host WS", ws && self.ws_host != other.ws_host),
            (
                "сервис gRPC",
                grpc && self.service_name != other.service_name,
            ),
            ("authority gRPC", grpc && self.authority != other.authority),
            ("режим gRPC", grpc && self.multi_mode != other.multi_mode),
        ]
        .into_iter()
        .filter_map(|(name, different)| different.then_some(name))
        .collect()
    }
    pub fn same_endpoint(&self, other: &Self) -> bool {
        let mut a = self.clone();
        let mut b = other.clone();
        for s in [&mut a, &mut b] {
            s.id = Uuid::nil();
            s.name.clear();
            s.custom_name = None;
            s.auto = false;
            s.source = None;
        }
        a == b
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Subscription {
    pub id: Uuid,
    pub name: String,
    pub url: String,
    pub last_attempt: u64,
    pub last_success: u64,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum Mode {
    Manual,
    Automatic,
    Backup,
}
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Ручной",
            Self::Automatic => "Автоматический",
            Self::Backup => "Резервный",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub max_ping_ms: u64,
    pub interval_secs: u64,
    pub bad_checks: u32,
    pub min_switch_secs: u64,
    pub improvement_percent: u32,
    pub cooldown_secs: u64,
    pub concurrency: usize,
    pub timeout_secs: u64,
    pub subscription_hours: u64,
    pub launch_chrome: bool,
    pub probe_url: String,
    pub check_page: bool,
    pub chrome_path: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            max_ping_ms: 250,
            interval_secs: 15,
            bad_checks: 3,
            min_switch_secs: 60,
            improvement_percent: 30,
            cooldown_secs: 120,
            concurrency: 3,
            timeout_secs: 8,
            subscription_hours: 24,
            launch_chrome: false,
            probe_url: crate::health::DEFAULT_PROBE.into(),
            check_page: false,
            chrome_path: String::new(),
        }
    }
}
impl Settings {
    pub fn normalize(&mut self) {
        self.max_ping_ms = self.max_ping_ms.clamp(50, 10000);
        self.interval_secs = self.interval_secs.clamp(5, 3600);
        self.bad_checks = self.bad_checks.clamp(2, 10);
        self.min_switch_secs = self.min_switch_secs.clamp(10, 3600);
        self.improvement_percent = self.improvement_percent.clamp(5, 90);
        self.cooldown_secs = self.cooldown_secs.clamp(15, 3600);
        self.concurrency = self.concurrency.clamp(1, 6);
        self.timeout_secs = self.timeout_secs.clamp(2, 30);
        self.subscription_hours = self.subscription_hours.min(168);
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct UnavailableProfile {
    pub id: Uuid,
    pub source: Option<Uuid>,
    pub label: String,
    pub address: String,
    pub reason: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub servers: Vec<Server>,
    pub unavailable_profiles: Vec<UnavailableProfile>,
    pub subscriptions: Vec<Subscription>,
    pub settings: Settings,
    pub mode: Mode,
    pub primary: Option<Uuid>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            servers: vec![],
            unavailable_profiles: vec![],
            subscriptions: vec![],
            settings: Settings::default(),
            mode: Mode::Manual,
            primary: None,
        }
    }
}
#[derive(Clone, Default, Debug)]
pub struct Quality {
    pub last_error: Option<String>,
    pub samples: VecDeque<Option<f64>>,
    pub current_ms: Option<f64>,
    pub ewma_ms: Option<f64>,
    pub last_success: Option<u64>,
    pub last_check: Option<u64>,
    pub bad_streak: u32,
    pub failure_streak: u32,
    pub cooldown_until: u64,
    pub failed_switches: u32,
}
impl Quality {
    pub fn record_probe(
        &mut self,
        result: std::result::Result<f64, String>,
        now: u64,
        settings: &Settings,
    ) {
        let (ms, error) = match result {
            Ok(ms) => (Some(ms), None),
            Err(error) => (None, Some(error)),
        };
        self.record(ms, now, settings);
        self.last_error = error;
    }

    pub fn record(&mut self, ms: Option<f64>, now: u64, settings: &Settings) {
        self.last_check = Some(now);
        self.current_ms = ms;
        self.samples.push_back(ms);
        if self.samples.len() > 20 {
            self.samples.pop_front();
        }
        match ms {
            Some(v) => {
                self.ewma_ms = Some(self.ewma_ms.map_or(v, |e| 0.3 * v + 0.7 * e));
                self.last_success = Some(now);
                self.failure_streak = 0;
                self.bad_streak = if v > settings.max_ping_ms as f64 {
                    self.bad_streak + 1
                } else {
                    0
                };
                if self.samples.len() >= 5 && self.samples.iter().rev().take(5).all(Option::is_some)
                {
                    self.failed_switches = 0;
                }
            }
            None => {
                self.failure_streak += 1;
                self.bad_streak += 1;
                if self.failure_streak >= settings.bad_checks && now >= self.cooldown_until {
                    self.cooldown_until = now + settings.cooldown_secs;
                }
            }
        }
    }
    pub fn error_rate(&self) -> f64 {
        if self.samples.is_empty() {
            0.0
        } else {
            self.samples.iter().filter(|v| v.is_none()).count() as f64 / self.samples.len() as f64
        }
    }
    pub fn mean(&self) -> Option<f64> {
        let v: Vec<f64> = self.samples.iter().flatten().copied().collect();
        if v.is_empty() {
            None
        } else {
            Some(v.iter().sum::<f64>() / v.len() as f64)
        }
    }
    pub fn jitter(&self) -> f64 {
        self.mean().map_or(0.0, |mean| {
            let v: Vec<f64> = self.samples.iter().flatten().copied().collect();
            (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
        })
    }
    pub fn score(&self) -> f64 {
        self.ewma_ms.unwrap_or(f64::INFINITY) * (1.0 + 3.0 * self.error_rate())
            + self.jitter()
            + 100.0 * self.failed_switches as f64
    }
    pub fn eligible(&self, now: u64, s: &Settings) -> bool {
        self.current_ms.is_some()
            && self.cooldown_until <= now
            && self
                .last_check
                .is_some_and(|t| now.saturating_sub(t) <= s.interval_secs + s.timeout_secs * 2 + 5)
    }
}
pub enum ImportFeedback {
    Success { count: usize, unavailable: usize },
    Failure(String),
}

pub struct State {
    pub config: Config,
    pub quality: HashMap<Uuid, Quality>,
    pub current: Option<Uuid>,
    pub desired: bool,
    pub status: String,
    pub last_switch: Option<u64>,
    pub events: VecDeque<String>,
    pub probing: bool,
    pub pending_checks: std::collections::HashSet<Uuid>,
    pub importing: bool,
    pub import_feedback: Option<ImportFeedback>,
    pub proxy_ready: bool,
}
impl State {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            quality: HashMap::new(),
            current: None,
            desired: false,
            status: "Отключено".into(),
            last_switch: None,
            events: VecDeque::new(),
            probing: false,
            pending_checks: Default::default(),
            importing: false,
            import_feedback: None,
            proxy_ready: false,
        }
    }
    pub fn event(&mut self, message: &str) {
        self.events.push_front(format!("{} · {}", now(), message));
        if self.events.len() > 100 {
            self.events.pop_back();
        }
    }
}
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
