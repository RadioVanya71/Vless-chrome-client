use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use uuid::Uuid;
// No Debug: credential-bearing models must not be logged.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Server {
    pub id: Uuid,
    pub name: String,
    pub custom_name: Option<String>,
    #[serde(default)]
    pub country: String,
    pub auto: bool,
    pub source: Option<Uuid>,
    pub host: String,
    pub port: u16,
    pub user: Uuid,
    pub security: String,
    pub transport: String,
    pub sni: String,
    pub fingerprint: String,
    #[serde(default)]
    pub domain_strategy: String,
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
    #[serde(default = "no_encryption")]
    pub encryption: String,
    #[serde(default)]
    pub packet_encoding: Option<String>,
    #[serde(default)]
    pub header_type: String,
    #[serde(default)]
    pub transport_mode: String,
    #[serde(default)]
    pub early_data: u32,
    #[serde(default)]
    pub early_data_header: String,
}

fn no_encryption() -> String {
    "none".into()
}

impl Server {
    pub fn same_peer(&self, other: &Server) -> bool {
        self.host == other.host
            && self.port == other.port
            && self.transport == other.transport
            && self.security == other.security
            && self.flow == other.flow
            && self.encryption == other.encryption
            && self.mldsa65_verify == other.mldsa65_verify
    }

    // Keep an omitted URI fingerprint distinct from an explicit provider choice.
    // Old saved profiles keep their original value until the next import.
    pub fn sing_box_fingerprint(&self) -> &str {
        match self.fingerprint.as_str() {
            "" if self.security == "reality" => "random",
            "" => "none",
            fp => fp,
        }
    }

    pub fn xray_fingerprint(&self) -> &str {
        match self.fingerprint.as_str() {
            "" => "chrome",
            fp => fp,
        }
    }

    pub fn transport_path(&self) -> String {
        let Some((path, query)) = self.path.split_once('?') else {
            return self.path.clone();
        };
        if !matches!(self.transport.as_str(), "ws" | "httpupgrade") {
            return self.path.clone();
        }
        let query = query
            .split('&')
            .filter(|pair| url::form_urlencoded::parse(pair.as_bytes()).all(|(key, _)| key != "ed"))
            .collect::<Vec<_>>()
            .join("&");
        if query.is_empty() {
            path.into()
        } else {
            format!("{path}?{query}")
        }
    }

    pub fn label(&self) -> &str {
        self.custom_name
            .as_deref()
            .filter(|x| !x.is_empty())
            .unwrap_or(&self.name)
    }
    pub fn connection_differences(&self, other: &Self) -> Vec<&'static str> {
        let reality = self.security == "reality" || other.security == "reality";
        let http = self.transport != "tcp"
            || other.transport != "tcp"
            || !self.header_type.is_empty()
            || !other.header_type.is_empty();
        let grpc = self.transport == "grpc" || other.transport == "grpc";
        [
            ("адрес", self.host != other.host),
            (
                "выбор IP сервера",
                self.domain_strategy != other.domain_strategy,
            ),
            ("порт", self.port != other.port),
            ("UUID", self.user != other.user),
            ("транспорт", self.transport != other.transport),
            ("TLS / REALITY", self.security != other.security),
            ("flow", self.flow != other.flow),
            ("SNI", self.sni != other.sni),
            (
                "отпечаток TLS",
                self.sing_box_fingerprint() != other.sing_box_fingerprint(),
            ),
            ("ALPN", self.alpn != other.alpn),
            ("VLESS encryption", self.encryption != other.encryption),
            (
                "packet encoding",
                self.packet_encoding.as_deref().unwrap_or_default()
                    != other.packet_encoding.as_deref().unwrap_or_default(),
            ),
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
            (
                "путь транспорта",
                http && self.transport_path() != other.transport_path(),
            ),
            ("Host транспорта", http && self.ws_host != other.ws_host),
            ("HTTP header TCP", self.header_type != other.header_type),
            ("режим XHTTP", self.transport_mode != other.transport_mode),
            (
                "early data",
                self.early_data != other.early_data
                    || self.early_data_header != other.early_data_header,
            ),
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
            s.country.clear();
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
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    Russian,
    English,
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
    #[cfg(test)]
    #[serde(skip)]
    pub(crate) test_ca: Option<reqwest::Certificate>,
    pub core: crate::protocol::CoreChoice,
    pub ports: crate::proxy::Ports,
    pub browser: crate::chrome::Browser,
    pub theme: Theme,
    pub language: Language,
    pub ip_probe_url: String,
    pub auto_options: crate::geography::AutoOptions,
    pub max_ping_ms: u64,
    pub interval_secs: u64,
    pub bad_checks: u32,
    pub min_switch_secs: u64,
    pub improvement_percent: u32,
    pub cooldown_secs: u64,
    pub concurrency: usize,
    pub timeout_secs: u64,
    pub subscription_hours: u64,
    pub map_location: bool,
    pub hide_lte: bool,
    pub main_chrome: bool,
    pub auto_updates: bool,
    pub launch_chrome: bool,
    pub allow_chrome_tls: bool,
    pub probe_url: String,
    pub check_page: bool,
    pub chrome_path: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            #[cfg(test)]
            test_ca: None,
            core: crate::protocol::CoreChoice::Auto,
            ports: crate::proxy::Ports::default(),
            browser: crate::chrome::Browser::Chrome,
            theme: Theme::Dark,
            language: Language::Russian,
            ip_probe_url: "https://api64.ipify.org".into(),
            auto_options: Default::default(),
            max_ping_ms: 250,
            interval_secs: 15,
            bad_checks: 3,
            min_switch_secs: 60,
            improvement_percent: 30,
            cooldown_secs: 120,
            concurrency: 3,
            timeout_secs: 8,
            subscription_hours: 24,
            map_location: true,
            hide_lte: false,
            main_chrome: false,
            auto_updates: true,
            launch_chrome: false,
            allow_chrome_tls: false,
            probe_url: crate::health::DEFAULT_PROBE.into(),
            check_page: false,
            chrome_path: String::new(),
        }
    }
}
impl Settings {
    // Match the subscription marker, including LTE+, #12-LTE and LTE followed
    // by a Cyrillic label. Avoid unrelated words such as "Filter".
    pub fn shows_name(&self, name: &str) -> bool {
        !self.hide_lte
            || !name
                .split(|c: char| !c.is_ascii_alphabetic())
                .any(|token| token.eq_ignore_ascii_case("lte"))
    }

    pub fn shows(&self, server: &Server) -> bool {
        self.shows_name(&server.name)
            && server
                .custom_name
                .as_deref()
                .is_none_or(|name| self.shows_name(name))
    }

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

// A verified route belongs to a single provider record. The original
// credentials stay intact. Never print the effective profile in diagnostics.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VerifiedRoute {
    pub profile: Option<Server>,
    pub core: Option<crate::protocol::CoreKind>,
    #[serde(skip)]
    pub address: Option<std::net::IpAddr>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub servers: Vec<Server>,
    pub verified: HashMap<Uuid, VerifiedRoute>,
    pub unavailable_profiles: Vec<UnavailableProfile>,
    pub subscriptions: Vec<Subscription>,
    pub selected_subscription: Option<Uuid>,
    pub auto_memory: crate::geography::AutoMemory,
    pub settings: Settings,
    pub rules: Vec<crate::routing::Rule>,
    pub applications: Vec<crate::applications::Application>,
    pub mode: Mode,
    pub primary: Option<Uuid>,
}
impl Config {
    pub fn can_connect(&self) -> bool {
        self.can_connect_in(self.mode)
    }
    pub fn can_connect_in(&self, mode: Mode) -> bool {
        let primary = self.visible_servers().find(|p| Some(p.id) == self.primary);
        match mode {
            Mode::Manual => primary.is_some(),
            Mode::Automatic => self.visible_servers().any(|p| p.auto),
            Mode::Backup => primary.is_some_and(|p| p.auto),
        }
    }

    pub fn shows(&self, server: &Server) -> bool {
        self.selected_subscription
            .is_none_or(|id| server.source == Some(id))
            && self.settings.shows(server)
    }

    pub fn has_source_choice(&self) -> bool {
        self.selected_subscription.is_some()
            || self.subscriptions.len() > 1
            || (!self.subscriptions.is_empty() && self.servers.iter().any(|v| v.source.is_none()))
    }

    pub fn source_count(&self, id: Uuid) -> usize {
        self.servers.iter().filter(|v| v.source == Some(id)).count()
    }

    pub fn visible_servers(&self) -> impl Iterator<Item = &Server> {
        self.servers.iter().filter(|v| self.shows(v))
    }

    pub fn visible_unavailable(&self) -> impl Iterator<Item = &UnavailableProfile> {
        self.unavailable_profiles.iter().filter(|p| {
            self.selected_subscription
                .is_none_or(|id| p.source == Some(id))
                && self.settings.shows_name(&p.label)
        })
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            servers: vec![],
            verified: HashMap::new(),
            unavailable_profiles: vec![],
            subscriptions: vec![],
            selected_subscription: None,
            auto_memory: Default::default(),
            settings: Settings::default(),
            rules: vec![],
            applications: vec![],
            mode: Mode::Manual,
            primary: None,
        }
    }
}
#[derive(Clone, Default, Debug)]
pub struct Quality {
    /// Display only. Never used to authorize an automatic route.
    pub map_exit: Option<crate::geography::Location>,
    pub location: Option<crate::geography::Location>,
    pub located_at: Option<u64>,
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

#[derive(Default)]
pub struct RefreshFeedback {
    pub updated: usize,
    pub profiles: usize,
    pub unavailable: usize,
    pub errors: Vec<String>,
}

pub struct State {
    pub background: bool,
    pub show_window: bool,
    pub reload_extension: bool,
    pub(crate) panel_map: bool,
    pub panel_seen: Option<std::time::Instant>,
    pub(crate) browser_scope: crate::native::BrowserScope,
    pub(crate) released: bool,
    pub(crate) extension_seen: Option<(std::time::Instant, bool)>,
    pub(crate) updates: crate::updates::Status,
    pub config: Config,
    pub quality: HashMap<Uuid, Quality>,
    pub current: Option<Uuid>,
    pub desired: bool,
    pub auto_blocked: bool,
    pub status: String,
    pub last_switch: Option<u64>,
    pub events: VecDeque<String>,
    pub probing: bool,
    pub pending_checks: std::collections::HashSet<Uuid>,
    pub importing: bool,
    pub import_feedback: Option<ImportFeedback>,
    pub refresh_feedback: Option<RefreshFeedback>,
    pub proxy_ready: bool,
    pub active_ports: Option<crate::proxy::Ports>,
    pub core: Option<crate::protocol::CoreKind>,
    pub cores: [bool; 2],
    pub core_issues: Vec<String>,
    pub public_ip: Option<std::net::IpAddr>,
    pub checking_ip: bool,
    pub traffic: crate::traffic::Rates,
}
impl State {
    // Selection and deletion are shared by the desktop UI and Native Messaging.
    // Avoid changing the active route or resurrecting a deleted source from a pending import.
    pub fn edit_subscription(
        &mut self,
        id: Option<Uuid>,
        remove: bool,
    ) -> Result<(), &'static str> {
        if self.desired {
            return Err("Сначала отключите VPN.");
        }
        if self.importing {
            return Err("Дождитесь обновления подписок.");
        }
        let cfg = &mut self.config;
        if id.is_some_and(|id| !cfg.subscriptions.iter().any(|sub| sub.id == id)) {
            return Err("Подписка не найдена.");
        }
        if remove {
            let removed = id.ok_or("Подписка не найдена.")?;
            cfg.subscriptions.retain(|v| v.id != removed);
            cfg.servers.retain(|v| v.source != id);
            cfg.unavailable_profiles.retain(|v| v.source != id);
            crate::subscription::prune_verified(cfg);
            let remaining: std::collections::HashSet<_> =
                cfg.servers.iter().map(|p| p.id).collect();
            self.quality.retain(|k, _| remaining.contains(k));
            self.pending_checks.retain(|k| remaining.contains(k));
            if cfg.selected_subscription == id {
                cfg.selected_subscription = None;
            }
        } else {
            cfg.selected_subscription = id;
        }
        if !cfg.visible_servers().any(|v| Some(v.id) == cfg.primary) {
            let first = cfg
                .visible_servers()
                .find(|p| cfg.mode != Mode::Backup || p.auto)
                .map(|p| p.id);
            cfg.primary = first;
        }
        self.refresh_feedback = None;
        self.import_feedback = None;
        Ok(())
    }

    pub fn background_idle(&self, started: std::time::Instant) -> bool {
        use std::time::Duration;
        // The background loop must hand off a prepared install to finish(),
        // even with a live VPN. Do not exit mid-download or during staging.
        if self.updates.restart.is_some() {
            return true;
        }
        if self.updates.busy || self.updates.request {
            return false;
        }
        let idle = Duration::from_secs(30);
        let panel_idle = self.panel_seen.unwrap_or(started).elapsed() >= idle;
        let chrome_gone = self
            .extension_seen
            .map(|(at, _)| at)
            .unwrap_or(started)
            .elapsed()
            >= idle;
        panel_idle && !self.importing && (chrome_gone || (!self.desired && !self.probing))
    }

    pub fn extension_status(&self) -> Option<bool> {
        self.extension_seen
            .filter(|(last, _)| last.elapsed() < std::time::Duration::from_secs(5))
            .map(|(_, active)| active)
    }

    pub fn new(config: Config) -> Self {
        Self {
            config,
            extension_seen: None,
            browser_scope: Default::default(),
            released: false,
            background: false,
            show_window: false,
            reload_extension: false,
            panel_map: false,
            panel_seen: None,
            updates: Default::default(),
            quality: HashMap::new(),
            current: None,
            desired: false,
            auto_blocked: false,
            status: "Отключено".into(),
            last_switch: None,
            events: VecDeque::new(),
            probing: false,
            pending_checks: Default::default(),
            importing: false,
            import_feedback: None,
            refresh_feedback: None,
            proxy_ready: false,
            active_ports: None,
            core: None,
            cores: [false; 2],
            core_issues: Vec::new(),
            public_ip: None,
            checking_ip: false,
            traffic: Default::default(),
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
