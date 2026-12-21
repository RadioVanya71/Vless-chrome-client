//! One async owner of cores, probes and subscription updates. UI never blocks on network I/O.
use crate::{
    chrome, config, geography, health,
    http_proxy::{self, Gateway, Policy},
    model::{self, ImportFeedback, Mode, RefreshFeedback, Server, State, Subscription},
    native,
    protocol::{Core, CoreKind, CorePaths},
    proxy::{self, Ports, Route},
    routing::Rule,
    selection,
    subscription::{self, ImportReport},
    traffic::Traffic,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot, watch, Semaphore},
    task::{JoinHandle, JoinSet},
};
use uuid::Uuid;
pub type Shared = Arc<Mutex<State>>;
pub enum Command {
    Connect,
    ConnectBrowser,
    Resume,
    Disconnect,
    CheckAll,
    CheckIp,
    Import(String),
    UpdateSubscriptions(Option<Uuid>),
    Save,
    Chrome,
    LaunchApp(Uuid),
    Native(native::Request, oneshot::Sender<native::Reply>),
    Shutdown,
}
type ImportResult = (Option<Subscription>, anyhow::Result<ImportReport>);
type Import = JoinHandle<Vec<ImportResult>>;
type Connection = JoinHandle<
    anyhow::Result<(
        health::compatibility::Connection,
        Option<geography::Location>,
    )>,
>;

fn remember_exit(s: &mut State, id: Uuid) -> bool {
    if s.config.mode != Mode::Automatic {
        return false;
    }
    let location = s.quality.get(&id).and_then(|v| v.location.clone());
    let before = s.config.auto_memory.clone();
    s.config
        .auto_memory
        .remember(s.config.settings.auto_options, id, location);
    before != s.config.auto_memory
}

fn verify_browser(port: u16, settings: model::Settings) -> JoinHandle<health::Measurement> {
    tokio::spawn(async move {
        let endpoint = proxy::Endpoint {
            port,
            username: String::new(),
            password: String::new(),
        };
        health::probe(&endpoint, &settings)
            .await
            .map_err(|e| e.to_string())
    })
}

fn event(s: &Shared, text: &str) {
    s.lock().unwrap().event(text);
}
fn save(s: &Shared, dir: &Path) {
    let c = s.lock().unwrap().config.clone();
    if let Err(error) = c.settings.ports.validate() {
        event(s, &error.to_string());
        return;
    }
    if config::save(dir, &c).is_err() {
        event(
            s,
            "Не удалось сохранить DPAPI-настройки; изменения пока в памяти",
        );
    }
}
// A plan changes only on connection, mode or authorized application changes.
// Empty entries never bind a socket. Closing a plan also revokes existing streams.
#[derive(Clone, Default, PartialEq)]
struct Plan {
    inputs: std::collections::BTreeMap<u16, Vec<PathBuf>>,
    browser: Option<(u16, chrome::Browser, String)>,
}
impl Plan {
    fn new(s: &State, ports: Ports) -> Self {
        use native::BrowserScope;
        let mut plan = Plan::default();
        if !s.desired {
            return plan;
        }
        let settings = &s.config.settings;
        if !settings.main_chrome {
            plan.browser = Some((ports.socks, settings.browser, settings.chrome_path.clone()));
        } else if s.extension_status().is_some() {
            let port = match s.browser_scope {
                BrowserScope::Http => Some(ports.http),
                BrowserScope::Selected => Some(ports.selected),
                BrowserScope::Except => Some(ports.except),
                BrowserScope::Off => None,
            };
            let custom = if settings.browser == chrome::Browser::Chrome {
                settings.chrome_path.clone()
            } else {
                String::new()
            };
            plan.browser = port.map(|p| (p, chrome::Browser::Chrome, custom));
        }
        for app in &s.config.applications {
            let path = PathBuf::from(&app.executable);
            if !path.is_absolute() {
                continue;
            }
            let port = if app.method.socks() {
                ports.socks
            } else {
                app.scope.port(ports)
            };
            plan.inputs.entry(port).or_default().push(path.clone());
            if app.method == crate::applications::Method::Manual {
                plan.inputs.entry(ports.socks).or_default().push(path);
            }
        }
        plan
    }
}

struct Listeners {
    stop: watch::Sender<bool>,
    tasks: JoinSet<anyhow::Result<()>>,
}
impl Listeners {
    async fn close(&mut self) {
        let _ = self.stop.send(true);
        while self.tasks.join_next().await.is_some() {}
    }
}

async fn listeners(
    plan: &Plan,
    ports: Ports,
    route: watch::Receiver<Route>,
    rules: watch::Receiver<Arc<Vec<Rule>>>,
    traffic: Traffic,
) -> anyhow::Result<Listeners> {
    ports.validate()?;
    let (signal, stop) = watch::channel(false);
    let mut tasks = JoinSet::new();
    let mut inputs = plan.inputs.clone();
    if let Some((port, browser, path)) = &plan.browser {
        let options = model::Settings {
            browser: *browser,
            chrome_path: path.clone(),
            ..Default::default()
        };
        let paths = inputs.entry(*port).or_default();
        if let Some(path) = chrome::discover(&options) {
            paths.push(path);
        }
    }
    let gateway = Gateway {
        route: route.clone(),
        rules,
        stop: stop.clone(),
        ports,
        permits: Arc::new(Semaphore::new(512)),
        traffic: traffic.clone(),
    };
    for (port, paths) in inputs {
        let listener = proxy::bind_port(port).await?;
        let access = crate::access::Access::new(paths);
        if port == ports.socks {
            tasks.spawn(proxy::serve_guarded(
                listener,
                route.clone(),
                stop.clone(),
                traffic.clone(),
                access,
            ));
        } else {
            let policy = if port == ports.http {
                Policy::Vpn
            } else if port == ports.selected {
                Policy::Selected
            } else {
                Policy::Except
            };
            tasks.spawn(http_proxy::serve_guarded(
                listener,
                policy,
                gateway.clone(),
                access,
            ));
        }
    }
    Ok(Listeners {
        stop: signal,
        tasks,
    })
}
fn publish_rules(state: &Shared, tx: &watch::Sender<Arc<Vec<Rule>>>) {
    let rules = state.lock().unwrap().config.rules.clone();
    tx.send_if_modified(|active| {
        if **active == rules {
            return false;
        }
        *active = Arc::new(rules);
        true
    });
}
fn close_route(tx: &watch::Sender<Route>) {
    let generation = tx.borrow().generation + 1;
    tx.send_replace(Route {
        endpoint: None,
        generation,
    });
}
fn abort<T>(job: &mut Option<JoinHandle<T>>) {
    if let Some(j) = job.take() {
        j.abort();
    }
}
fn update(state: &Shared, subs: Vec<Subscription>) -> Option<Import> {
    if subs.is_empty() {
        return None;
    }
    {
        let mut s = state.lock().unwrap();
        s.importing = true;
        s.refresh_feedback = None;
    }
    Some(tokio::spawn(async move {
        let mut out = vec![];
        for sub in subs {
            let result = subscription::download(&sub.url).await;
            out.push((Some(sub), result));
        }
        out
    }))
}

/// Returns whether a refresh invalidated any profiles in the current probe round.
fn apply_imports(state: &mut State, results: Vec<ImportResult>, manual: bool) -> bool {
    let mut refresh = RefreshFeedback::default();
    for (mut source, mut result) in results {
        if let Some(sub) = &mut source {
            if let Some(old) = state.config.subscriptions.iter().find(|x| x.url == sub.url) {
                if state
                    .config
                    .servers
                    .iter()
                    .any(|v| v.source == Some(old.id))
                {
                    result = result.and_then(|report| {
                        subscription::require_compatible(&report)?;
                        Ok(report)
                    });
                }
                sub.id = old.id;
                sub.name.clone_from(&old.name);
                sub.last_success = old.last_success;
            }
            sub.last_attempt = model::now();
            if result.is_ok() {
                sub.last_success = sub.last_attempt;
            }
        }
        match result {
            Ok(report) => {
                let count = report.servers.len();
                let unavailable = report.unavailable.len();
                if manual {
                    state.import_feedback = Some(ImportFeedback::Success { count, unavailable });
                } else {
                    refresh.updated += 1;
                    refresh.profiles += count;
                    refresh.unavailable += unavailable;
                }
                subscription::merge_import(
                    &mut state.config,
                    report,
                    source.as_ref().map(|x| x.id),
                );
                state.event(&format!(
                    "Список серверов обновлён · загружено {count} · несовместимых {unavailable}"
                ));
            }
            Err(error) => {
                let message = if manual {
                    format!("Импорт не выполнен. {error:#}")
                } else {
                    let name = source.as_ref().map_or("Подписка", |sub| sub.name.as_str());
                    format!("Не удалось обновить «{name}». {error:#}")
                };
                state.event(&message);
                if manual {
                    state.import_feedback = Some(ImportFeedback::Failure(message));
                } else {
                    refresh.errors.push(message);
                }
            }
        }
        if let Some(sub) = source {
            if let Some(old) = state
                .config
                .subscriptions
                .iter_mut()
                .find(|x| x.id == sub.id)
            {
                *old = sub;
            } else if sub.last_success > 0 {
                state.config.subscriptions.push(sub);
            }
        }
    }
    if !manual {
        state.refresh_feedback = Some(refresh);
    }
    state.importing = false;
    let server_ids: HashSet<_> = state
        .config
        .servers
        .iter()
        .map(|server| server.id)
        .collect();
    state.quality.retain(|id, _| server_ids.contains(id));
    let pending = state.pending_checks.len();
    state.pending_checks.retain(|id| server_ids.contains(id));
    pending != state.pending_checks.len()
}
pub async fn run(state: Shared, rx: mpsc::Receiver<Command>, dir: PathBuf, path: PathBuf) {
    run_with_browser(state, rx, dir, path, chrome::launch).await;
}

pub(crate) async fn run_with_browser(
    state: Shared,
    mut rx: mpsc::Receiver<Command>,
    dir: PathBuf,
    path: PathBuf,
    launch_browser: impl Fn(&model::Settings, &Path, Ports) -> anyhow::Result<()>,
) {
    let (ports, rules) = {
        let s = state.lock().unwrap();
        (s.config.settings.ports, s.config.rules.clone())
    };
    let (route_tx, route_rx) = watch::channel(Route::default());
    let (rules_tx, rules_rx) = watch::channel(Arc::new(rules));
    let traffic = Traffic::default();
    let mut plan = Plan::default();
    let mut inputs: Option<Listeners> = None;
    {
        let mut s = state.lock().unwrap();
        s.proxy_ready = ports.validate().is_ok();
        s.active_ports = Some(ports);
    }
    let mut paths = CorePaths::alongside_xray(path);
    paths.verify().await;
    let mut previous_mode = state.lock().unwrap().config.mode;
    let mut previous_core = state.lock().unwrap().config.settings.core;
    {
        let mut s = state.lock().unwrap();
        s.cores = [
            paths.available(CoreKind::SingBox),
            paths.available(CoreKind::Xray),
        ];
        for issue in &paths.issues {
            s.event(issue);
        }
        s.core_issues.clone_from(&paths.issues);
        if s.proxy_ready && !paths.ready(previous_core) {
            s.status = "Выбранное ядро недоступно".into();
        }
    }
    let mut providers = health::compatibility::Providers::default();
    let visibility = |cfg: &model::Config| {
        (
            cfg.settings.hide_lte,
            cfg.selected_subscription,
            cfg.subscriptions.len(),
        )
    };
    let mut previous_visibility = visibility(&state.lock().unwrap().config);
    let mut previous_probe = {
        let s = state.lock().unwrap();
        (
            s.config.settings.probe_url.clone(),
            s.config.settings.check_page,
        )
    };
    let mut active: Option<(Server, Core)> = None;
    let mut switching: Option<(Server, Connection)> = None;
    let mut considering_since: Option<Instant> = None;
    let mut round: Option<JoinHandle<()>> = None;
    let mut importer: Option<Import> = None;
    let mut manual_import = false;
    let mut active_probe: Option<(Uuid, JoinHandle<health::Measurement>)> = None;
    let mut ip_probe = None;
    let mut ip_generation = 0;
    let mut map_probe = None;
    let mut map_generation = None;
    let mut manual_retry = None;
    let mut next_check = Instant::now();
    let mut next_active = Instant::now();
    let mut force_all = false;
    let mut verified_changed = false;
    let mut open_browser = false;
    let mut browser_check: Option<(u64, JoinHandle<health::Measurement>)> = None;
    let mut limit = state.lock().unwrap().config.settings.concurrency;
    let mut limiter = Arc::new(Semaphore::new(limit));
    let (sample_tx, mut sample_rx) = mpsc::channel::<(u64, health::Sample)>(64);
    let mut epoch = 0u64;
    let mut ticker = tokio::time::interval(Duration::from_millis(200));
    let mut last_traffic = Instant::now();
    loop {
        let cmd = tokio::select! {c=rx.recv()=>Some(c.unwrap_or(Command::Shutdown)),_=ticker.tick()=>None};
        let mut pending_sync = None;
        let cmd = if let Some(Command::Native(request, response)) = cmd {
            let sync = matches!(request, native::Request::Sync { .. });
            let (reply, changed, action) = {
                let mut s = state.lock().unwrap();
                let ready = paths.ready(s.config.settings.core);
                native::dispatch(&mut s, request, ready)
            };
            if changed {
                publish_rules(&state, &rules_tx);
                save(&state, &dir);
            }
            // Chrome can start connecting as soon as it receives a sync reply.
            // A change of scope may still need to close and rebind listeners.
            if sync && reply.use_proxy {
                pending_sync = Some((response, reply));
            } else {
                let _ = response.send(reply);
            }
            action
        } else {
            cmd
        };
        match cmd {
            Some(Command::Shutdown) => break,
            Some(connect @ (Command::Connect | Command::ConnectBrowser | Command::Resume)) => {
                manual_retry = None;
                let mut s = state.lock().unwrap();
                if !s.proxy_ready {
                    s.event("Проверьте порты прокси и перезапустите клиент");
                } else if paths.ready(s.config.settings.core) {
                    if round.is_none() {
                        providers = Default::default();
                    }
                    if s.config.mode == Mode::Manual {
                        abort(&mut round);
                        force_all = false;
                        epoch += 1;
                        s.probing = false;
                        s.pending_checks.clear();
                    }
                    open_browser = !matches!(connect, Command::Resume)
                        && !s.config.settings.main_chrome
                        && (matches!(connect, Command::ConnectBrowser)
                            || s.config.settings.launch_chrome);
                    s.auto_blocked = false;
                    s.desired = true;
                    s.released = false;
                    s.status = "Проверка подключения…".into();
                    next_check = Instant::now();
                } else {
                    s.event("Проверьте наличие и версию выбранного ядра");
                }
            }
            Some(Command::Disconnect) => {
                providers = Default::default();
                open_browser = false;
                force_all = false;
                close_route(&route_tx);
                abort(&mut round);
                epoch += 1;
                if let Some((_, j)) = active_probe.take() {
                    j.abort();
                }
                if let Some((_, j)) = switching.take() {
                    j.abort();
                }
                if let Some((_, mut c)) = active.take() {
                    c.stop().await;
                }
                let mut s = state.lock().unwrap();
                s.desired = false;
                considering_since = None;
                s.auto_blocked = false;
                s.released = true;
                s.panel_map = false;
                s.last_switch = None;
                s.current = None;
                s.core = None;
                s.probing = false;
                s.pending_checks.clear();
                s.status = "Отключено: проксируемый трафик заблокирован".into();
                s.event("Отключено пользователем");
            }
            Some(Command::CheckAll) => {
                if paths.ready(state.lock().unwrap().config.settings.core) {
                    providers = Default::default();
                    force_all = true;
                    next_check = Instant::now();
                    next_active = Instant::now();
                } else {
                    event(&state, "Для проверки нужно доступное ядро");
                }
            }
            Some(Command::CheckIp) if ip_probe.is_none() => {
                if let Some((_, core)) = active.as_ref() {
                    let endpoint = core.endpoint.clone();
                    let settings = state.lock().unwrap().config.settings.clone();
                    ip_generation = route_tx.borrow().generation;
                    let limiter = limiter.clone();
                    ip_probe = Some(tokio::spawn(async move {
                        let _permit = limiter.acquire_owned().await?;
                        health::check_ip(&endpoint, &settings).await
                    }));
                    state.lock().unwrap().checking_ip = true;
                }
            }
            Some(Command::Save) => {
                let probe = {
                    let mut s = state.lock().unwrap();
                    s.config.settings.normalize();
                    if s.desired && s.current.is_none() && s.config.mode != Mode::Manual {
                        next_check = Instant::now();
                    }
                    (
                        s.config.settings.probe_url.clone(),
                        s.config.settings.check_page,
                    )
                };
                if probe != previous_probe {
                    previous_probe = probe;
                    abort(&mut round);
                    epoch += 1;
                    if let Some((_, task)) = active_probe.take() {
                        task.abort();
                    }
                    if let Some((_, task)) = switching.take() {
                        task.abort();
                    }
                    let retry = {
                        let mut s = state.lock().unwrap();
                        let unverified = s.current.is_some_and(|id| {
                            s.quality.get(&id).is_none_or(|q| q.current_ms.is_none())
                        });
                        s.quality.clear();
                        s.probing = false;
                        s.pending_checks.clear();
                        if s.desired {
                            s.status = "Проверяем новый HTTPS-адрес…".into();
                        }
                        unverified
                    };
                    if retry {
                        close_route(&route_tx);
                        if let Some((_, mut core)) = active.take() {
                            core.stop().await;
                        }
                        let mut s = state.lock().unwrap();
                        s.current = None;
                        s.core = None;
                    }
                    manual_retry = None;
                    next_check = Instant::now();
                    next_active = Instant::now();
                }
                publish_rules(&state, &rules_tx);
                save(&state, &dir);
            }
            Some(Command::Chrome) => {
                let mut s = state.lock().unwrap();
                if s.current.is_some() && browser_check.is_none() {
                    let generation = route_tx.borrow().generation;
                    browser_check = Some((
                        generation,
                        verify_browser(ports.socks, s.config.settings.clone()),
                    ));
                    s.status = "Проверка соединения браузера…".into();
                }
            }
            Some(Command::LaunchApp(id)) => {
                let app = state
                    .lock()
                    .unwrap()
                    .config
                    .applications
                    .iter()
                    .find(|app| app.id == id)
                    .cloned();
                if let Some(app) = app {
                    let ready = state.lock().unwrap().proxy_ready;
                    if !ready {
                        event(&state, "Локальный прокси пока недоступен");
                    } else if let Err(error) = app.launch(ports) {
                        event(&state, &error.to_string());
                    } else {
                        event(&state, "Приложение запущено");
                    }
                }
            }
            Some(Command::Import(text)) if importer.is_none() => {
                let mut s = state.lock().unwrap();
                s.importing = true;
                s.import_feedback = None;
                drop(s);
                manual_import = true;
                importer = Some(tokio::spawn(async move {
                    let text = text.trim();
                    if text.starts_with("https://") {
                        let sub = Subscription {
                            id: Uuid::new_v4(),
                            name: "Подписка".into(),
                            url: text.into(),
                            last_attempt: model::now(),
                            last_success: 0,
                        };
                        let result = subscription::download_manual(text).await;
                        vec![(Some(sub), result)]
                    } else {
                        vec![(None, subscription::parse_manual(text))]
                    }
                }));
            }
            Some(Command::Import(_)) => {
                state.lock().unwrap().import_feedback = Some(ImportFeedback::Failure(
                    "Обновление подписок уже идёт. Повторите импорт после его завершения.".into(),
                ));
            }
            Some(Command::UpdateSubscriptions(id)) if importer.is_none() => {
                let subs = state
                    .lock()
                    .unwrap()
                    .config
                    .subscriptions
                    .iter()
                    .filter(|sub| id.is_none_or(|id| id == sub.id))
                    .cloned()
                    .collect();
                importer = update(&state, subs);
            }
            _ => {}
        }
        let elapsed = last_traffic.elapsed();
        if elapsed >= Duration::from_secs(1) {
            state.lock().unwrap().traffic = traffic.sample(elapsed);
            last_traffic += elapsed;
        }
        let next = Plan::new(&state.lock().unwrap(), ports);
        if next != plan {
            if let Some(mut old) = inputs.take() {
                old.close().await;
            }
            match listeners(
                &next,
                ports,
                route_rx.clone(),
                rules_rx.clone(),
                traffic.clone(),
            )
            .await
            {
                Ok(open) => {
                    inputs = Some(open);
                    plan = next;
                }
                Err(error) => {
                    let mut s = state.lock().unwrap();
                    s.status = error.to_string();
                    s.event(&error.to_string());
                    s.desired = false;
                    s.proxy_ready = false;
                    break;
                }
            }
        }
        if inputs
            .as_mut()
            .is_some_and(|open| open.tasks.try_join_next().is_some())
        {
            let mut s = state.lock().unwrap();
            s.status = "Локальный прокси остановился".into();
            s.desired = false;
            break;
        }
        if let Some((response, reply)) = pending_sync {
            let _ = response.send(reply);
        }
        if importer.as_ref().is_some_and(|j| j.is_finished()) {
            if let Ok(results) = importer.take().unwrap().await {
                let mut s = state.lock().unwrap();
                if apply_imports(&mut s, results, manual_import) {
                    abort(&mut round);
                    epoch += 1;
                    s.probing = false;
                    s.pending_checks.clear();
                }
            } else {
                let mut s = state.lock().unwrap();
                s.importing = false;
                let message = "Загрузка серверов завершилась с ошибкой";
                if manual_import {
                    s.import_feedback = Some(ImportFeedback::Failure(message.into()));
                } else {
                    s.refresh_feedback = Some(RefreshFeedback {
                        errors: vec![message.into()],
                        ..RefreshFeedback::default()
                    });
                }
                s.event(message);
            }
            providers = Default::default();
            manual_import = false;
            save(&state, &dir);
            next_check = Instant::now();
        }
        if importer.is_none() {
            let due = {
                let s = state.lock().unwrap();
                let h = s.config.settings.subscription_hours;
                s.config
                    .subscriptions
                    .iter()
                    .filter(|x| h > 0 && model::now().saturating_sub(x.last_attempt) >= h * 3600)
                    .cloned()
                    .collect::<Vec<_>>()
            };
            importer = update(&state, due);
        }
        let mut cfg = state.lock().unwrap().config.clone();
        if previous_visibility != visibility(&cfg) {
            previous_visibility = visibility(&cfg);
            // Drop old results and any queued probes, then rebuild the batch
            // against the new visibility rules without touching saved opt-ins.
            abort(&mut round);
            epoch += 1;
            next_check = Instant::now();
            let mut s = state.lock().unwrap();
            s.probing = false;
            s.pending_checks.clear();
        }
        let core_ok = paths.ready(cfg.settings.core);
        if cfg.settings.core != previous_core {
            previous_core = cfg.settings.core;
            close_route(&route_tx);
            abort(&mut round);
            epoch += 1;
            if let Some((_, task)) = active_probe.take() {
                task.abort();
            }
            if let Some((_, task)) = switching.take() {
                task.abort();
            }
            if let Some((_, mut core)) = active.take() {
                core.stop().await;
            }
            manual_retry = None;
            next_check = Instant::now();
            let mut s = state.lock().unwrap();
            s.current = None;
            s.core = None;
            s.probing = false;
            s.pending_checks.clear();
            s.quality.clear();
            s.status = if core_ok {
                "Ядро выбрано"
            } else {
                "Выбранное ядро недоступно"
            }
            .into();
        }
        let entered_auto = previous_mode != cfg.mode && geography::enabled(&cfg);
        if previous_mode != cfg.mode {
            if let Some((_, task)) = switching.take() {
                task.abort();
            }
            state.lock().unwrap().auto_blocked = false;
            previous_mode = cfg.mode;
        }
        let now = model::now();
        let hidden_primary = cfg.mode == Mode::Manual
            && cfg.settings.hide_lte
            && cfg
                .servers
                .iter()
                .any(|v| Some(v.id) == cfg.primary && !cfg.settings.shows(v));
        let allowed = |server: &Server| {
            cfg.visible_servers().any(|s| {
                s.id == server.id && s.same_endpoint(server) && (cfg.mode == Mode::Manual || s.auto)
            })
        };
        // A manual connection has no verified exit. Entering a geographic
        // policy must pass the same checks as a fresh automatic connection.
        if active
            .as_ref()
            .is_some_and(|(s, _)| entered_auto || hidden_primary || !allowed(s))
        {
            close_route(&route_tx);
            if let Some((_, task)) = active_probe.take() {
                task.abort();
            }
            if let Some((_, mut c)) = active.take() {
                c.stop().await;
            }
            let mut s = state.lock().unwrap();
            s.current = None;
            s.core = None;
            s.event("Активный профиль изменён или отключён");
            next_check = Instant::now();
        }
        if switching.as_ref().is_some_and(|(s, _)| {
            !allowed(s) || (cfg.mode == Mode::Manual && cfg.primary != Some(s.id))
        }) {
            let (_, j) = switching.take().unwrap();
            j.abort();
        }
        if hidden_primary
            || (cfg.settings.hide_lte
                && !cfg.servers.is_empty()
                && cfg.visible_servers().next().is_none())
        {
            let mut s = state.lock().unwrap();
            if s.desired {
                s.desired = false;
                open_browser = false;
                s.last_switch = None;
                s.status = "Отключено".into();
                s.event("Сервер LTE скрыт. Выберите другой сервер");
            }
        }
        let mut available_slot = None;
        while let Ok((e, sample)) = sample_rx.try_recv() {
            let health::Sample {
                id,
                result,
                checked_at,
                location,
                geo_checked,
                permit,
            } = sample;
            if e == epoch && result.is_ok() {
                available_slot = Some(permit);
            }
            if e == epoch {
                state.lock().unwrap().pending_checks.remove(&id);
            }
            if e == epoch
                && cfg.visible_servers().any(|s| s.id == id)
                && active.as_ref().is_none_or(|(s, _)| s.id != id)
            {
                let mut s = state.lock().unwrap();
                if s.quality
                    .get(&id)
                    .and_then(|q| q.last_check)
                    .is_none_or(|t| t <= checked_at)
                {
                    let ms = result.map(|(ms, route)| {
                        // Selection below can use this result on the very same tick.
                        verified_changed |= cfg.verified.get(&id) != Some(&route);
                        cfg.verified.insert(id, route.clone());
                        s.config.verified.insert(id, route);
                        ms
                    });
                    let quality = s.quality.entry(id).or_default();
                    if geo_checked && ms.is_ok() {
                        quality.location = location;
                        quality.located_at = Some(checked_at);
                    }
                    quality.record_probe(ms, checked_at, &cfg.settings);
                }
            }
        }
        if active_probe.as_ref().is_some_and(|(_, j)| j.is_finished()) {
            let (id, j) = active_probe.take().unwrap();
            let result = j.await.unwrap_or_else(|_| Err("Проверка прервана".into()));
            let failed = result.is_err();
            if active.as_ref().is_some_and(|(s, _)| s.id == id) {
                let mut s = state.lock().unwrap();
                let status = connection_status(failed);
                if s.status != status {
                    s.status = status.into();
                    s.event(status);
                }
                s.quality
                    .entry(id)
                    .or_default()
                    .record_probe(result, now, &cfg.settings);
            }
            next_active = Instant::now()
                + Duration::from_secs(if failed {
                    2
                } else {
                    cfg.settings.interval_secs
                });
        }
        if round.as_ref().is_some_and(|j| j.is_finished()) {
            let _ = round.take().unwrap().await;
            let mut s = state.lock().unwrap();
            s.probing = false;
            s.pending_checks.clear();
            next_check = Instant::now() + Duration::from_secs(cfg.settings.interval_secs);
        }
        // Persist newly tested parameters once per batch, even when the user
        // does not connect until the next application start.
        if round.is_none() && std::mem::take(&mut verified_changed) {
            save(&state, &dir);
        }
        if round.is_none()
            && active_probe.is_none()
            && switching.is_none()
            && cfg.settings.concurrency != limit
        {
            limit = cfg.settings.concurrency;
            available_slot = None;
            limiter = Arc::new(Semaphore::new(limit));
        }
        if switching.as_ref().is_some_and(|(_, j)| j.is_finished()) {
            let (server, j) = switching.take().unwrap();
            match j.await {
                Ok(Ok(((mut core, measurement, verified), location))) => {
                    let still_selected = {
                        let s = state.lock().unwrap();
                        s.desired
                            && s.config.mode == cfg.mode
                            && s.config.settings.auto_options == cfg.settings.auto_options
                            && (s.config.mode != Mode::Manual
                                || s.config.primary == Some(server.id))
                            && s.config.visible_servers().any(|old| {
                                old.id == server.id
                                    && old.same_endpoint(&server)
                                    && (s.config.mode == Mode::Manual || old.auto)
                            })
                    };
                    if !still_selected || !core.alive() {
                        core.stop().await;
                        continue;
                    }
                    // Check the actual exit of this freshly started core before
                    // publishing it. Cached samples are only for ranking.
                    if cfg.mode == Mode::Automatic
                        && !cfg.auto_memory.permits(
                            cfg.settings.auto_options,
                            server.id,
                            location.as_ref(),
                        )
                    {
                        core.stop().await;
                        let mut s = state.lock().unwrap();
                        let quality = s.quality.entry(server.id).or_default();
                        quality.location = location;
                        quality.located_at = Some(now);
                        quality.cooldown_until = now + 60;
                        if s.current.is_none() {
                            s.auto_blocked = true;
                        } else {
                            s.status = connection_status(false).into();
                        }
                        s.event("Авто: выход не соответствует ограничению по стране");
                        next_check = Instant::now();
                        continue;
                    }
                    manual_retry = None;
                    let mut changed =
                        open_browser || cfg.verified.get(&server.id) != Some(&verified);
                    let generation = route_tx.borrow().generation + 1;
                    route_tx.send_replace(Route {
                        endpoint: Some(core.endpoint.clone()),
                        generation,
                    });
                    {
                        let mut s = state.lock().unwrap();
                        s.config.verified.insert(server.id, verified);
                        s.auto_blocked = false;
                        // Invalidate any previous dot even on reconnect to the same UUID.
                        s.quality.entry(server.id).or_default().map_exit = location.clone();
                        if cfg.mode == Mode::Automatic {
                            let q = s.quality.entry(server.id).or_default();
                            q.location = location;
                            q.located_at = geography::enabled(&cfg).then_some(now);
                            if !open_browser {
                                changed |= remember_exit(&mut s, server.id);
                            }
                        }
                        s.current = Some(server.id);
                        s.core = Some(core.kind);
                        s.last_switch = Some(now);
                        s.status = if open_browser {
                            "Проверка соединения браузера…"
                        } else {
                            connection_status(false)
                        }
                        .into();
                        s.quality.entry(server.id).or_default().record_probe(
                            Ok(measurement),
                            now,
                            &cfg.settings,
                        );
                        if !open_browser {
                            s.event(connection_status(false));
                        }
                    }
                    if let Some((_, mut old)) = active.replace((server, core)) {
                        old.stop().await;
                    }
                    if changed {
                        save(&state, &dir);
                    }
                    next_active = Instant::now() + Duration::from_secs(cfg.settings.interval_secs);
                    if let Some((_, j)) = active_probe.take() {
                        j.abort();
                    }
                    if std::mem::take(&mut open_browser) {
                        if let Some((_, task)) = browser_check.take() {
                            task.abort();
                        }
                        browser_check = Some((
                            generation,
                            verify_browser(ports.socks, cfg.settings.clone()),
                        ));
                    }
                }
                failed => {
                    let reason = match failed {
                        Ok(Err(error)) => error.to_string(),
                        _ => "Запуск профиля прерван".into(),
                    };
                    let mut s = state.lock().unwrap();
                    let q = s.quality.entry(server.id).or_default();
                    q.failed_switches += 1;
                    q.record_probe(Err(reason.clone()), now, &cfg.settings);
                    q.cooldown_until = now + cfg.settings.cooldown_secs;
                    if cfg.mode == Mode::Manual {
                        s.desired = false;
                        open_browser = false;
                    }
                    s.status = if s.current.is_some() {
                        connection_status(false)
                    } else {
                        "Не удалось подтвердить доступ через VPN"
                    }
                    .into();
                    s.event(&format!("Ошибка подключения: {reason}"));
                    next_check = Instant::now();
                }
            }
        }
        let desired = state.lock().unwrap().desired;
        if desired && core_ok && switching.is_none() {
            let mut core_exited = false;
            if let Some((server, core)) = active.as_mut() {
                if !core.alive() {
                    core_exited = true;
                    if cfg.mode == Mode::Manual {
                        manual_retry = Some((server.id, Instant::now() + Duration::from_secs(3)));
                    }
                    close_route(&route_tx);
                    let mut s = state.lock().unwrap();
                    let q = s.quality.entry(server.id).or_default();
                    q.failure_streak = cfg.settings.bad_checks;
                    q.cooldown_until = now + cfg.settings.cooldown_secs;
                    s.event("Процесс ядра завершился");
                    next_check = Instant::now();
                }
            }
            let choice = {
                let s = state.lock().unwrap();
                let next = selection::choose(&cfg, &s.quality, s.current, s.last_switch, now);
                if let Some(id) = next.filter(|id| Some(*id) != s.current) {
                    let elapsed = considering_since.get_or_insert_with(Instant::now).elapsed();
                    if selection::wait_for_closer(&cfg, &s.quality, &s.pending_checks, id, elapsed)
                    {
                        s.current.filter(|cur| {
                            !core_exited
                                && s.quality
                                    .get(cur)
                                    .is_none_or(|v| v.failure_streak < cfg.settings.bad_checks)
                        })
                    } else {
                        considering_since = None;
                        next
                    }
                } else {
                    considering_since = None;
                    next
                }
            };
            let current = state.lock().unwrap().current;
            let offline = {
                let s = state.lock().unwrap();
                current
                    .and_then(|id| s.quality.get(&id))
                    .is_some_and(|q| q.failure_streak >= cfg.settings.bad_checks)
            };
            // Prepare faster replacements before dropping a healthy route.
            let prepare = cfg.mode == Mode::Automatic
                && !core_exited
                && !offline
                && current.is_some()
                && choice.is_some()
                && choice != current;
            if core_exited || offline || (choice != current && !prepare) {
                if current.is_some() {
                    event(
                        &state,
                        if offline {
                            "Переключение: подтверждённая потеря соединения"
                        } else if cfg.mode == Mode::Manual {
                            "Переключение: выбор пользователя"
                        } else {
                            "Переключение: устойчивое превышение задержки"
                        },
                    );
                }
                close_route(&route_tx);
                if let Some((_, mut c)) = active.take() {
                    c.stop().await;
                }
                let mut s = state.lock().unwrap();
                s.current = None;
                s.core = None;
            }
            let disconnected = state.lock().unwrap().current.is_none();
            if disconnected || prepare {
                let candidate = choice
                    .and_then(|id| cfg.visible_servers().find(|s| s.id == id))
                    .cloned();
                if let Some(server) = candidate {
                    let cooled = if cfg.mode == Mode::Manual {
                        manual_retry.is_some_and(|(id, at)| id == server.id && at > Instant::now())
                    } else {
                        state
                            .lock()
                            .unwrap()
                            .quality
                            .get(&server.id)
                            .is_some_and(|q| q.cooldown_until > now)
                    };
                    if !cooled {
                        let paths = paths.clone();
                        let settings = cfg.settings.clone();
                        let locate = geography::enabled(&cfg);
                        let target = server.clone();
                        let plan = providers.plan(&cfg);
                        let limiter = limiter.clone();
                        switching = Some((
                            server,
                            tokio::spawn(async move {
                                let _permit = match available_slot {
                                    Some(slot) => slot,
                                    None => limiter.acquire_owned().await?,
                                };
                                let connected = plan.connect(&paths, &target, &settings).await?;
                                let location = if locate {
                                    geography::lookup(&connected.0.endpoint, &settings).await
                                } else {
                                    None
                                };
                                Ok((connected, location))
                            }),
                        ));
                        if !prepare {
                            state.lock().unwrap().status =
                                "Подключение и проверка доступа в интернет…".into();
                        }
                    } else {
                        state.lock().unwrap().status = "Ожидание повторного подключения".into();
                    }
                } else {
                    let mut s = state.lock().unwrap();
                    if cfg.mode == Mode::Automatic
                        && !s.probing
                        && geography::enabled(&cfg)
                        && cfg.visible_servers().filter(|v| v.auto).any(|p| {
                            s.quality.get(&p.id).is_some_and(|q| {
                                q.current_ms.is_some()
                                    && q.located_at.is_some()
                                    && !cfg.auto_memory.permits(
                                        cfg.settings.auto_options,
                                        p.id,
                                        q.location.as_ref(),
                                    )
                            })
                        })
                    {
                        s.auto_blocked = true;
                    }
                    s.status = if s.auto_blocked {
                        "Нет подходящего выхода по стране"
                    } else if !cfg.visible_servers().any(|v| v.auto) && cfg.mode != Mode::Manual {
                        "Отметьте серверы в столбце «Авто»"
                    } else if s.probing || Instant::now() >= next_check {
                        "Проверка доступных серверов…"
                    } else {
                        "Нет доступных серверов. Проверка повторится автоматически"
                    }
                    .into();
                }
            }
        }
        if let Some((server, core)) = active.as_ref() {
            if browser_check.is_none() && active_probe.is_none() && Instant::now() >= next_active {
                let kind = core.kind;
                let ep = core.endpoint.clone();
                let faults = core.faults.clone();
                let settings = cfg.settings.clone();
                let limiter = limiter.clone();
                let server = server.clone();
                active_probe = Some((
                    server.id,
                    tokio::spawn(async move {
                        let _permit = limiter.acquire_owned().await.ok();
                        match health::observed_probe(&ep, &settings, faults).await {
                            Ok(ms) => Ok(ms),
                            Err(failure) => {
                                let peer = health::peer_diagnostic(&server, &settings).await;
                                Err(format!("{peer}. {}: {}", kind.label(), failure))
                            }
                        }
                    }),
                ));
            }
        }
        let current_generation = route_tx.borrow().generation;
        if browser_check
            .as_ref()
            .is_some_and(|(generation, _)| *generation != current_generation)
        {
            if let Some((_, task)) = browser_check.take() {
                task.abort();
            }
        }
        if browser_check
            .as_ref()
            .is_some_and(|(_, job)| job.is_finished())
        {
            let (_, task) = browser_check.take().unwrap();
            let result = task
                .await
                .unwrap_or_else(|_| Err("Проверка браузера прервана".into()));
            if let Some((server, core)) = active.as_mut() {
                let mut s = state.lock().unwrap();
                if s.desired
                    && s.current == Some(server.id)
                    && s.config.shows(server)
                    && (s.config.mode != Mode::Manual || s.config.primary == Some(server.id))
                    && core.alive()
                {
                    match result {
                        Ok(_) => {
                            s.status = connection_status(false).into();
                            s.event(connection_status(false));
                            let changed = remember_exit(&mut s, server.id);
                            drop(s);
                            if changed {
                                save(&state, &dir);
                            }
                            if !cfg.settings.main_chrome
                                && launch_browser(&cfg.settings, &dir, ports).is_err()
                            {
                                event(&state, "Браузер не запущен. Проверьте путь к EXE");
                            }
                        }
                        Err(reason) => {
                            s.status = "Не удалось проверить соединение браузера".into();
                            let error = format!("SOCKS5 браузера · {reason}");
                            s.quality.entry(server.id).or_default().record_probe(
                                Err(error.clone()),
                                now,
                                &cfg.settings,
                            );
                            s.event(&error);
                            close_route(&route_tx);
                            s.current = None;
                            s.core = None;
                            s.last_switch = None;
                            if s.config.mode == Mode::Manual {
                                s.desired = false;
                            } else {
                                // Keep the launch request pending until an allowed
                                // replacement passes the browser gateway too.
                                let until = now + s.config.settings.cooldown_secs;
                                let q = s.quality.entry(server.id).or_default();
                                q.cooldown_until = until;
                                q.failed_switches += 1;
                                open_browser = true;
                                next_check = Instant::now();
                            }
                            if let Some((_, task)) = active_probe.take() {
                                task.abort();
                            }
                            active.take();
                            continue;
                        }
                    }
                }
            }
        }
        // A map measurement belongs only to the route that started it.
        // Recover from a transient failure even if auto selection already tried.
        if map_generation != Some(current_generation) || !cfg.settings.map_location {
            abort(&mut map_probe);
            map_generation = None;
        }
        let locate = desired && browser_check.is_none() && cfg.settings.map_location;
        if let Some((server, core)) = active.as_ref().filter(|_| locate) {
            if map_generation.is_none() {
                map_generation = Some(current_generation);
                let measured = state
                    .lock()
                    .unwrap()
                    .quality
                    .get(&server.id)
                    .is_some_and(|q| q.map_exit.is_some());
                if !measured {
                    let ep = core.endpoint.clone();
                    let settings = cfg.settings.clone();
                    map_probe = Some(tokio::spawn(async move {
                        for delay in [0, 3, 12, 60] {
                            tokio::time::sleep(Duration::from_secs(delay)).await;
                            if let Some(loc) = geography::lookup(&ep, &settings).await {
                                return Some(loc);
                            }
                        }
                        None
                    }));
                }
            } else if map_probe.as_ref().is_some_and(JoinHandle::is_finished) {
                let result = map_probe.take().unwrap().await.ok().flatten();
                let mut s = state.lock().unwrap();
                if s.desired && s.current == Some(server.id) && s.config.settings.map_location {
                    s.quality.entry(server.id).or_default().map_exit = result;
                }
            }
        }
        if current_generation != ip_generation {
            ip_generation = current_generation;
            abort(&mut ip_probe);
            let mut s = state.lock().unwrap();
            s.public_ip = None;
            s.checking_ip = false;
        } else if ip_probe.as_ref().is_some_and(JoinHandle::is_finished) {
            let result = ip_probe.take().unwrap().await;
            let mut s = state.lock().unwrap();
            s.checking_ip = false;
            match result {
                Ok(Ok(ip)) => s.public_ip = Some(ip),
                Ok(Err(reason)) => s.event(&format!("Проверка IP: {reason}")),
                Err(_) => s.event("Проверка IP прервана"),
            }
        }
        if core_ok
            && browser_check.is_none()
            && round.is_none()
            && switching.is_none()
            && Instant::now() >= next_check
            && (desired || force_all)
        {
            let mut servers = cfg
                .visible_servers()
                .filter(|s| {
                    force_all
                        || (cfg.mode == Mode::Manual && Some(s.id) == cfg.primary)
                        || (cfg.mode != Mode::Manual && s.auto)
                })
                .filter(|s| active.as_ref().is_none_or(|(a, _)| a.id != s.id))
                .filter(|s| {
                    force_all
                        || state
                            .lock()
                            .unwrap()
                            .quality
                            .get(&s.id)
                            .is_none_or(|q| q.cooldown_until <= now)
                })
                .cloned()
                .collect::<Vec<_>>();
            if !force_all && cfg.mode != Mode::Manual {
                let s = state.lock().unwrap();
                servers.sort_by_key(|server| {
                    let rank = if geography::enabled(&cfg) {
                        let loc = s.quality.get(&server.id).and_then(|v| v.location.as_ref());
                        cfg.auto_memory.rank(cfg.settings.auto_options, loc)
                    } else {
                        0
                    };
                    (rank, !cfg.verified.contains_key(&server.id))
                });
            }
            force_all = false;
            next_check = Instant::now() + Duration::from_secs(cfg.settings.interval_secs);
            if !servers.is_empty() {
                state.lock().unwrap().pending_checks = servers.iter().map(|s| s.id).collect();
                // Do not send GeoIP requests for disabled profiles, ordinary
                // ping tests or manual connections. Reuse measurements during
                // monitoring, but always check again on final connection.
                let locate =
                    desired && geography::enabled(&cfg) && cfg.auto_memory.anchor.is_some();
                let servers = {
                    let state = state.lock().unwrap();
                    servers
                        .into_iter()
                        .map(|server| {
                            let check = locate
                                && server.auto
                                && state.quality.get(&server.id).is_none_or(|q| {
                                    q.located_at.is_none_or(|t| {
                                        now.saturating_sub(t)
                                            >= if q.location.is_some() { 1800 } else { 60 }
                                    })
                                });
                            (server, check)
                        })
                        .collect()
                };
                round = Some(tokio::spawn(health::round(
                    paths.clone(),
                    providers.plan(&cfg),
                    servers,
                    cfg.settings.clone(),
                    limiter.clone(),
                    sample_tx.clone(),
                    epoch,
                )));
                state.lock().unwrap().probing = true;
            }
        }
    }
    if let Some((_, task)) = browser_check.take() {
        task.abort();
    }
    close_route(&route_tx);
    abort(&mut round);
    abort(&mut importer);
    abort(&mut map_probe);
    abort(&mut ip_probe);
    if let Some((_, j)) = active_probe.take() {
        j.abort();
    }
    if let Some((_, j)) = switching.take() {
        j.abort();
    }
    if let Some((_, mut c)) = active.take() {
        c.stop().await;
    }
    if let Some(mut inputs) = inputs {
        inputs.close().await;
    }
    let mut s = state.lock().unwrap();
    s.proxy_ready = false;
    s.desired = false;
    s.current = None;
    s.core = None;
    s.active_ports = None;
    s.traffic = Default::default();
}

fn connection_status(failed: bool) -> &'static str {
    if failed {
        "Профиль включён · проверка HTTPS не пройдена"
    } else {
        "Подключено · HTTPS проверен"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Config;

    #[test]
    fn refresh_updates_selected_credentials_and_preserves_a_failed_source() {
        let sub = |name: &str| Subscription {
            id: Uuid::new_v4(),
            name: name.into(),
            url: format!("https://example.test/{name}"),
            last_attempt: 1,
            last_success: 1,
        };
        let selected_source = sub("selected");
        let failed_source = sub("other");
        let profile =
            "vless://00000000-0000-0000-0000-000000000001@example.test?security=tls#Server";
        let mut config = Config::default();
        subscription::merge(
            &mut config,
            subscription::parse(profile).unwrap(),
            Some(selected_source.id),
        );
        subscription::merge(
            &mut config,
            subscription::parse(profile).unwrap(),
            Some(failed_source.id),
        );
        config.subscriptions = vec![selected_source.clone(), failed_source.clone()];
        let old_selected = config.primary.unwrap();
        let old_other = config.servers[1].id;
        let mut state = State::new(config);
        state.importing = true;
        state.pending_checks.insert(old_selected);
        state.quality.entry(old_selected).or_default();
        let new_profile = profile.replace("000000000001@", "000000000002@");
        let old_probes_invalidated = apply_imports(
            &mut state,
            vec![
                (
                    Some(selected_source.clone()),
                    subscription::parse_manual(&new_profile),
                ),
                (
                    Some(failed_source.clone()),
                    Err(anyhow::anyhow!("HTTP 503")),
                ),
            ],
            false,
        );
        let selected = state
            .config
            .servers
            .iter()
            .find(|s| Some(s.id) == state.config.primary)
            .expect("manual selection follows the refreshed credentials");
        assert_eq!(selected.source, Some(selected_source.id));
        assert_eq!(
            selected.user,
            subscription::parse_link(&new_profile).unwrap().user
        );
        assert!(old_probes_invalidated);
        assert!(!state.quality.contains_key(&old_selected));
        assert!(!state.importing);
        assert!(state.config.servers.iter().any(|s| s.id == old_other));
        assert_eq!(state.config.subscriptions[1].last_success, 1);
        let feedback = state.refresh_feedback.unwrap();
        assert_eq!((feedback.updated, feedback.profiles), (1, 1));
        assert_eq!(feedback.errors.len(), 1);
        assert!(feedback.errors[0].contains("HTTP 503"));
    }
}
