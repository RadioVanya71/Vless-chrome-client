//! One async owner of cores, probes and subscription updates. UI never blocks on network I/O.
use crate::{
    chrome, config, health,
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
    ConnectCompatible(Uuid, bool),
    Disconnect,
    CheckAll,
    CompareLocal(u16),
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
type Connection = JoinHandle<anyhow::Result<(Core, f64, Option<health::compatibility::Verified>)>>;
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
async fn listeners(
    ports: Ports,
    route: watch::Receiver<Route>,
    rules: watch::Receiver<Arc<Vec<Rule>>>,
    stop: watch::Receiver<bool>,
    traffic: Traffic,
) -> anyhow::Result<JoinHandle<()>> {
    ports.validate()?;
    let socks = proxy::bind_port(ports.socks).await?;
    let mut listeners = Vec::new();
    for (port, policy) in [
        (ports.http, Policy::Vpn),
        (ports.selected, Policy::Selected),
        (ports.except, Policy::Except),
    ] {
        listeners.push((proxy::bind_port(port).await?, policy));
    }
    let gateway = Gateway {
        route: route.clone(),
        rules,
        stop: stop.clone(),
        ports,
        permits: Arc::new(Semaphore::new(512)),
        traffic: traffic.clone(),
    };
    Ok(tokio::spawn(async move {
        let mut tasks = JoinSet::new();
        tasks.spawn(proxy::serve(socks, route, stop, traffic));
        for (listener, policy) in listeners {
            tasks.spawn(http_proxy::serve(listener, policy, gateway.clone()));
        }
        tasks.join_next().await;
        tasks.shutdown().await;
    }))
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
    let (stop_tx, stop_rx) = watch::channel(false);
    let traffic = Traffic::default();
    let proxy_task = match listeners(ports, route_rx, rules_rx, stop_rx, traffic.clone()).await {
        Ok(task) => {
            let mut s = state.lock().unwrap();
            s.proxy_ready = true;
            s.active_ports = Some(ports);
            Some(task)
        }
        Err(error) => {
            let mut s = state.lock().unwrap();
            s.status = error.to_string();
            s.event(&error.to_string());
            None
        }
    };
    let mut paths = CorePaths::alongside_xray(path);
    paths.verify().await;
    let mut previous_core = state.lock().unwrap().config.settings.core;
    {
        let mut s = state.lock().unwrap();
        s.cores = [
            paths.available(CoreKind::SingBox),
            paths.available(CoreKind::Xray),
        ];
        if s.proxy_ready && !paths.ready(previous_core) {
            s.status = "Выбранное ядро недоступно".into();
            s.event("Ядро отсутствует или версия не совпадает");
        }
    }
    let mut previous_mode = state.lock().unwrap().config.mode;
    let mut previous_probe = {
        let s = state.lock().unwrap();
        (
            s.config.settings.probe_url.clone(),
            s.config.settings.check_page,
        )
    };
    let mut active: Option<(Server, Core)> = None;
    let mut switching: Option<(Server, Connection)> = None;
    let mut round: Option<JoinHandle<()>> = None;
    let mut importer: Option<Import> = None;
    let mut manual_import = false;
    let mut active_probe: Option<(Uuid, JoinHandle<health::Measurement>)> = None;
    let mut ip_probe = None;
    let mut comparison: Option<(Uuid, u64, JoinHandle<crate::diagnostics::Comparison>)> = None;
    let mut ip_generation = 0;
    let mut manual_retry = None;
    let mut next_check = Instant::now();
    let mut next_active = Instant::now();
    let mut force_all = false;
    let mut open_browser = false;
    let mut limit = state.lock().unwrap().config.settings.concurrency;
    let mut limiter = Arc::new(Semaphore::new(limit));
    let (sample_tx, mut sample_rx) = mpsc::channel::<(u64, health::Sample)>(64);
    let mut epoch = 0u64;
    let mut ticker = tokio::time::interval(Duration::from_millis(200));
    let mut last_traffic = Instant::now();
    loop {
        let cmd = tokio::select! {c=rx.recv()=>Some(c.unwrap_or(Command::Shutdown)),_=ticker.tick()=>None};
        let mut compatibility = None;
        match cmd {
            Some(Command::Shutdown) => break,
            Some(
                connect @ (Command::Connect
                | Command::ConnectBrowser
                | Command::ConnectCompatible(..)),
            ) => {
                manual_retry = None;
                let mut s = state.lock().unwrap();
                if let Command::ConnectCompatible(id, other_servers) = connect {
                    if s.desired
                        || s.current.is_some()
                        || s.importing
                        || switching.is_some()
                        || s.config.mode != Mode::Manual
                        || s.config.primary != Some(id)
                    {
                        continue;
                    }
                    compatibility = Some((id, other_servers));
                }
                if !s.proxy_ready {
                    s.event("Проверьте порты прокси и перезапустите клиент");
                } else if paths.ready(s.config.settings.core) {
                    if compatibility.is_some() {
                        abort(&mut round);
                        force_all = false;
                        epoch += 1;
                        s.probing = false;
                        s.pending_checks.clear();
                    }
                    open_browser = matches!(
                        connect,
                        Command::ConnectBrowser | Command::ConnectCompatible(..)
                    ) || s.config.settings.launch_chrome;
                    s.desired = true;
                    s.status = "Проверка подключения…".into();
                    next_check = Instant::now();
                } else {
                    s.event("Проверьте наличие и версию выбранного ядра");
                }
            }
            Some(Command::Disconnect) => {
                if let Some((_, _, task)) = comparison.take() {
                    task.abort();
                    state.lock().unwrap().comparing = false;
                }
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
                    force_all = true;
                    next_check = Instant::now();
                    next_active = Instant::now();
                } else {
                    event(&state, "Для проверки нужно доступное ядро");
                }
            }
            Some(Command::CompareLocal(port)) if comparison.is_none() => {
                let mut s = state.lock().unwrap();
                let selected = s.current.or(s.config.primary);
                let server = s
                    .config
                    .servers
                    .iter()
                    .find(|v| Some(v.id) == selected)
                    .cloned();
                if port < 1024 || ports.all().contains(&port) {
                    s.event("Укажите другой локальный порт NekoBox");
                } else if let Some(server) = server {
                    let id = server.id;
                    let gateway = s.current.and(s.active_ports).map(|p| p.socks);
                    s.comparing = true;
                    s.comparison = None;
                    let job = crate::diagnostics::compare(
                        paths.clone(),
                        server,
                        s.config.settings.clone(),
                        limiter.clone(),
                        port,
                        gateway,
                    );
                    comparison = Some((id, route_tx.borrow().generation, tokio::spawn(job)));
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
                    (
                        s.config.settings.probe_url.clone(),
                        s.config.settings.check_page,
                    )
                };
                if probe != previous_probe {
                    if let Some((_, _, task)) = comparison.take() {
                        task.abort();
                    }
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
                        s.comparison = None;
                        s.comparing = false;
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
            Some(Command::Native(request, response)) => {
                let (reply, changed) = native::apply(&mut state.lock().unwrap(), request);
                if changed {
                    publish_rules(&state, &rules_tx);
                    save(&state, &dir);
                }
                let _ = response.send(reply);
            }
            Some(Command::Chrome) => {
                let c = state.lock().unwrap().config.clone();
                let connected = {
                    let s = state.lock().unwrap();
                    s.current
                        .and_then(|id| s.quality.get(&id))
                        .is_some_and(|q| q.current_ms.is_some())
                };
                if connected {
                    if launch_browser(&c.settings, &dir, ports).is_ok() {
                        open_browser = false;
                    } else {
                        event(&state, "Браузер не запущен. Проверьте путь к EXE");
                    }
                } else {
                    event(&state, "Сначала подключитесь");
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
        if proxy_task.as_ref().is_some_and(JoinHandle::is_finished) {
            let mut s = state.lock().unwrap();
            s.status = "Локальный прокси остановился".into();
            s.desired = false;
            break;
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
        let cfg = state.lock().unwrap().config.clone();
        if let Some((id, generation, task)) = &comparison {
            let selected = state.lock().unwrap().current.or(cfg.primary);
            if Some(*id) != selected
                || *generation != route_tx.borrow().generation
                || !cfg.servers.iter().any(|v| v.id == *id)
            {
                task.abort();
                comparison = None;
                state.lock().unwrap().comparing = false;
            } else if task.is_finished() {
                let result = comparison.take().unwrap().2.await;
                let mut s = state.lock().unwrap();
                s.comparing = false;
                match result {
                    Ok(value) => s.comparison = Some(value),
                    Err(_) => s.event("Сравнение маршрутов прервано"),
                }
            }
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
        let now = model::now();
        let allowed = |server: &Server| {
            cfg.servers.iter().any(|s| {
                s.id == server.id && s.same_endpoint(server) && (cfg.mode == Mode::Manual || s.auto)
            })
        };
        let leaving_manual = previous_mode == Mode::Manual && cfg.mode != Mode::Manual;
        previous_mode = cfg.mode;
        if active
            .as_ref()
            .is_some_and(|(s, _)| !allowed(s) || leaving_manual)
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
            leaving_manual || !allowed(s) || (cfg.mode == Mode::Manual && cfg.primary != Some(s.id))
        }) {
            let (_, j) = switching.take().unwrap();
            j.abort();
        }
        while let Ok((e, (id, ms, checked_at))) = sample_rx.try_recv() {
            if e == epoch {
                state.lock().unwrap().pending_checks.remove(&id);
            }
            if e == epoch
                && cfg.servers.iter().any(|s| s.id == id)
                && active.as_ref().is_none_or(|(s, _)| s.id != id)
            {
                let mut s = state.lock().unwrap();
                let q = s.quality.entry(id).or_default();
                if q.last_check.is_none_or(|t| t <= checked_at) {
                    q.record_probe(ms, checked_at, &cfg.settings);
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
        if round.is_none()
            && active_probe.is_none()
            && switching.is_none()
            && cfg.settings.concurrency != limit
        {
            limit = cfg.settings.concurrency;
            limiter = Arc::new(Semaphore::new(limit));
        }
        if switching.as_ref().is_some_and(|(_, j)| j.is_finished()) {
            let (mut server, j) = switching.take().unwrap();
            match j.await {
                Ok(Ok((core, measurement, variant))) => {
                    manual_retry = None;
                    let new_selection = variant.is_some();
                    if let Some(verified) = variant {
                        let mut s = state.lock().unwrap();
                        if !s.desired
                            || s.config.mode != Mode::Manual
                            || s.config.primary != Some(server.id)
                            || !s
                                .config
                                .servers
                                .iter()
                                .any(|old| old.id == server.id && old.same_endpoint(&server))
                        {
                            open_browser = false;
                            continue;
                        }
                        if !s.config.servers.iter().any(|old| {
                            old.id == verified.original.id
                                && old.source == server.source
                                && old.same_endpoint(&verified.original)
                        }) {
                            open_browser = false;
                            s.desired = false;
                            s.status = "Список серверов изменился. Повторите подключение.".into();
                            continue;
                        }
                        if let Some(copy) = verified.copy {
                            subscription::select_local_profile(&mut s.config, copy);
                            s.event(
                                "Проверенный вариант выбран отдельно. Исходный профиль сохранён.",
                            );
                        } else {
                            s.config.primary = Some(verified.original.id);
                        }
                        server = s
                            .config
                            .servers
                            .iter()
                            .find(|p| Some(p.id) == s.config.primary)
                            .expect("local profile selected above")
                            .clone();
                    }
                    let generation = route_tx.borrow().generation + 1;
                    route_tx.send_replace(Route {
                        endpoint: Some(core.endpoint.clone()),
                        generation,
                    });
                    {
                        let mut s = state.lock().unwrap();
                        s.current = Some(server.id);
                        s.core = Some(core.kind);
                        s.last_switch = Some(now);
                        s.status = connection_status(false).into();
                        s.quality.entry(server.id).or_default().record_probe(
                            Ok(measurement),
                            now,
                            &cfg.settings,
                        );
                        s.event(connection_status(false));
                    }
                    active = Some((server, core));
                    if new_selection {
                        save(&state, &dir);
                    }
                    next_active = Instant::now() + Duration::from_secs(cfg.settings.interval_secs);
                    if let Some((_, j)) = active_probe.take() {
                        j.abort();
                    }
                    if std::mem::take(&mut open_browser)
                        && launch_browser(&cfg.settings, &dir, ports).is_err()
                    {
                        event(&state, "Не удалось открыть браузер автоматически");
                    }
                    // The configuration snapshot above still references the original profile.
                    if new_selection {
                        continue;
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
                    s.status = "Не удалось подтвердить доступ через VPN".into();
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
                    s.quality.entry(server.id).or_default().failure_streak =
                        cfg.settings.bad_checks;
                    s.event("Процесс ядра завершился");
                    next_check = Instant::now();
                }
            }
            let choice = {
                let s = state.lock().unwrap();
                selection::choose(&cfg, &s.quality, s.current, s.last_switch, now)
            };
            let current = state.lock().unwrap().current;
            let offline = {
                let s = state.lock().unwrap();
                current
                    .and_then(|id| s.quality.get(&id))
                    .is_some_and(|q| q.failure_streak >= cfg.settings.bad_checks)
            };
            if core_exited || offline || choice != current {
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
            if disconnected {
                let candidate = choice
                    .and_then(|id| cfg.servers.iter().find(|s| s.id == id))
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
                        let manual = cfg.mode == Mode::Manual;
                        let target = server.clone();
                        let compatible =
                            manual && compatibility.is_some_and(|(id, _)| id == server.id);
                        let others = if compatible && compatibility == Some((server.id, true)) {
                            health::compatibility::other_peers(&server, &cfg.servers)
                        } else {
                            Vec::new()
                        };
                        let address = if compatible {
                            cfg.subscriptions
                                .iter()
                                .find(|sub| Some(sub.id) == server.source)
                                .map(|sub| sub.url.clone())
                        } else {
                            None
                        };
                        let limiter = limiter.clone();
                        switching = Some((
                            server,
                            tokio::spawn(async move {
                                if compatible {
                                    return health::compatibility::search(
                                        &paths,
                                        &target,
                                        &settings,
                                        address.as_deref(),
                                        others,
                                        limiter,
                                    )
                                    .await;
                                }
                                let _permit = limiter.acquire_owned().await?;
                                health::start_probed(&paths, &target, &settings, manual)
                                    .await
                                    .map(|(core, ms)| (core, ms, None))
                            }),
                        ));
                        state.lock().unwrap().status = if compatible {
                            "Проверка вариантов подключения…"
                        } else {
                            "Подключение и проверка доступа в интернет…"
                        }
                        .into();
                    } else {
                        state.lock().unwrap().status = "Ожидание повторного подключения".into();
                    }
                } else {
                    state.lock().unwrap().status =
                        "Нет доступных разрешённых серверов; трафик заблокирован".into();
                }
            }
        }
        if let Some((server, core)) = active.as_ref() {
            if active_probe.is_none() && Instant::now() >= next_active {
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
            && round.is_none()
            && switching.is_none()
            && Instant::now() >= next_check
            && (desired || force_all)
        {
            let servers = cfg
                .servers
                .iter()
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
            force_all = false;
            next_check = Instant::now() + Duration::from_secs(cfg.settings.interval_secs);
            if !servers.is_empty() {
                state.lock().unwrap().pending_checks = servers.iter().map(|s| s.id).collect();
                round = Some(tokio::spawn(health::round(
                    paths.clone(),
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
    close_route(&route_tx);
    abort(&mut round);
    abort(&mut importer);
    abort(&mut ip_probe);
    if let Some((_, _, task)) = comparison {
        task.abort();
    }
    if let Some((_, j)) = active_probe.take() {
        j.abort();
    }
    if let Some((_, j)) = switching.take() {
        j.abort();
    }
    if let Some((_, mut c)) = active.take() {
        c.stop().await;
    }
    let _ = stop_tx.send(true);
    if let Some(task) = proxy_task {
        let _ = task.await;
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
