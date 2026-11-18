//! One async owner of cores, probes and subscription updates. UI never blocks on network I/O.
use crate::{
    chrome, config, health,
    model::{self, ImportFeedback, Mode, Server, State, Subscription},
    protocol::{self, Core},
    proxy::{self, Route},
    selection,
    subscription::{self, ImportReport},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, watch, Semaphore},
    task::JoinHandle,
};
use uuid::Uuid;
pub type Shared = Arc<Mutex<State>>;
pub enum Command {
    Connect,
    Disconnect,
    CheckAll,
    Import(String),
    UpdateSubscriptions,
    Save,
    Chrome,
    Shutdown,
}
type Import = JoinHandle<Vec<(Option<Subscription>, anyhow::Result<ImportReport>)>>;
fn event(s: &Shared, text: &str) {
    s.lock().unwrap().event(text);
}
fn save(s: &Shared, dir: &Path) {
    let c = s.lock().unwrap().config.clone();
    if config::save(dir, &c).is_err() {
        event(
            s,
            "Не удалось сохранить DPAPI-настройки; изменения пока в памяти",
        );
    }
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
fn update(subs: Vec<Subscription>) -> Import {
    tokio::spawn(async move {
        let mut out = vec![];
        for sub in subs {
            let result = subscription::download(&sub.url).await;
            out.push((Some(sub), result));
        }
        out
    })
}
pub async fn run(state: Shared, mut rx: mpsc::Receiver<Command>, dir: PathBuf, path: PathBuf) {
    let listener = match proxy::bind().await {
        Ok(v) => v,
        Err(_) => {
            let mut s = state.lock().unwrap();
            s.status = "Порт 10808 занят. Закройте другой экземпляр".into();
            s.event("Локальный прокси не запущен");
            return;
        }
    };
    let (route_tx, route_rx) = watch::channel(Route::default());
    let (stop_tx, stop_rx) = watch::channel(false);
    let proxy_task = tokio::spawn(proxy::serve(listener, route_rx, stop_rx));
    state.lock().unwrap().proxy_ready = true;
    let core_ok = protocol::check_version(&path).await.is_ok();
    if !core_ok {
        let mut s = state.lock().unwrap();
        s.status = "Нужен Xray 26.11.9 рядом с приложением".into();
        s.event("Ядро отсутствует или версия не совпадает");
    }
    let mut previous_mode = state.lock().unwrap().config.mode;
    let mut active: Option<(Server, Core)> = None;
    let mut switching: Option<(Server, JoinHandle<anyhow::Result<Core>>)> = None;
    let mut round: Option<JoinHandle<()>> = None;
    let mut importer: Option<Import> = None;
    let mut manual_import = false;
    let mut active_probe: Option<(Uuid, JoinHandle<health::Measurement>)> = None;
    let mut manual_retry = None;
    let mut next_check = Instant::now();
    let mut next_active = Instant::now();
    let mut force_all = false;
    let mut chrome_started = false;
    let mut limit = state.lock().unwrap().config.settings.concurrency;
    let mut limiter = Arc::new(Semaphore::new(limit));
    let (sample_tx, mut sample_rx) = mpsc::channel::<(u64, health::Sample)>(64);
    let mut epoch = 0u64;
    let mut ticker = tokio::time::interval(Duration::from_millis(200));
    loop {
        let cmd = tokio::select! {c=rx.recv()=>Some(c.unwrap_or(Command::Shutdown)),_=ticker.tick()=>None};
        match cmd {
            Some(Command::Shutdown) => break,
            Some(Command::Connect) => {
                manual_retry = None;
                let mut s = state.lock().unwrap();
                if core_ok {
                    s.desired = true;
                    s.status = "Проверка подключения…".into();
                    next_check = Instant::now();
                } else {
                    s.event("Проверьте наличие и версию Xray; затем перезапустите приложение");
                }
            }
            Some(Command::Disconnect) => {
                chrome_started = false;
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
                s.current = None;
                s.probing = false;
                s.pending_checks.clear();
                s.status = "Отключено: проксируемый трафик заблокирован".into();
                s.event("Отключено пользователем");
            }
            Some(Command::CheckAll) => {
                if core_ok {
                    force_all = true;
                    next_check = Instant::now();
                    next_active = Instant::now();
                } else {
                    event(&state, "Проверки требуют Xray 26.11.9");
                }
            }
            Some(Command::Save) => {
                state.lock().unwrap().config.settings.normalize();
                save(&state, &dir);
            }
            Some(Command::Chrome) => {
                let c = state.lock().unwrap().config.clone();
                let connected = state.lock().unwrap().current.is_some();
                if connected {
                    if chrome::launch(&c.settings, &dir).is_ok() {
                        chrome_started = true;
                    } else {
                        event(
                            &state,
                            "Chrome не запущен: проверьте путь и политики Windows",
                        );
                    }
                } else {
                    event(&state, "Сначала подключитесь");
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
            Some(Command::UpdateSubscriptions) if importer.is_none() => {
                let subs = state.lock().unwrap().config.subscriptions.clone();
                importer = Some(update(subs));
                state.lock().unwrap().importing = true;
            }
            _ => {}
        }
        if proxy_task.is_finished() {
            let mut s = state.lock().unwrap();
            s.status = "Локальный прокси остановился".into();
            s.desired = false;
            break;
        }
        if importer.as_ref().is_some_and(|j| j.is_finished()) {
            if let Ok(results) = importer.take().unwrap().await {
                let mut s = state.lock().unwrap();
                for (mut source, mut result) in results {
                    if let Some(ref mut sub) = source {
                        if let Some(old) = s.config.subscriptions.iter().find(|x| x.url == sub.url)
                        {
                            if result.as_ref().is_ok_and(|r| r.servers.is_empty())
                                && s.config.servers.iter().any(|v| v.source == Some(old.id))
                            {
                                result = Err(anyhow::anyhow!(
                                    "Нет совместимых серверов. Предыдущий список сохранён"
                                ));
                            }
                            sub.id = old.id;
                            sub.name = old.name.clone();
                            sub.last_success = old.last_success;
                        }
                        sub.last_attempt = model::now();
                        if result.is_ok() {
                            sub.last_success = model::now();
                        }
                    }
                    match result {
                        Ok(report) => {
                            let unavailable = report.unavailable.len();
                            if manual_import {
                                s.import_feedback = Some(ImportFeedback::Success {
                                    count: report.servers.len(),
                                    unavailable,
                                });
                            }
                            subscription::merge_import(
                                &mut s.config,
                                report,
                                source.as_ref().map(|x| x.id),
                            );
                            if unavailable == 0 {
                                s.event("Список серверов обновлён");
                            } else {
                                s.event(&format!(
                                    "Список обновлён. Недоступных профилей: {unavailable}"
                                ));
                            }
                        }
                        Err(err) => {
                            let message = format!("Импорт не выполнен: {err:#}");
                            if manual_import {
                                s.import_feedback = Some(ImportFeedback::Failure(message.clone()));
                            }
                            s.event(&message);
                        }
                    }
                    if let Some(sub) = source {
                        if let Some(old) =
                            s.config.subscriptions.iter_mut().find(|x| x.id == sub.id)
                        {
                            *old = sub;
                        } else if sub.last_success > 0 {
                            s.config.subscriptions.push(sub);
                        }
                    }
                }
                s.importing = false;
            } else {
                let mut s = state.lock().unwrap();
                s.importing = false;
                let message = "Задача импорта завершилась с ошибкой";
                if manual_import {
                    s.import_feedback = Some(ImportFeedback::Failure(message.into()));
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
            if !due.is_empty() {
                importer = Some(update(due));
                state.lock().unwrap().importing = true;
            }
        }
        let cfg = state.lock().unwrap().config.clone();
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
            if let Some((_, mut c)) = active.take() {
                c.stop().await;
            }
            let mut s = state.lock().unwrap();
            s.current = None;
            s.event("Текущий сервер исключён из разрешённого пула");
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
                if cfg.mode == Mode::Manual {
                    s.status = if failed {
                        "Ручной профиль включён · ошибка HTTPS"
                    } else {
                        "Подключено · HTTPS проверен"
                    }
                    .into();
                }
                s.quality
                    .entry(id)
                    .or_default()
                    .record_probe(result, now, &cfg.settings);
            }
            next_active = Instant::now()
                + Duration::from_secs(if failed && cfg.mode != Mode::Manual {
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
            let (server, j) = switching.take().unwrap();
            match j.await {
                Ok(Ok(core)) => {
                    manual_retry = None;
                    let generation = route_tx.borrow().generation + 1;
                    route_tx.send_replace(Route {
                        endpoint: Some(core.endpoint.clone()),
                        generation,
                    });
                    {
                        let mut s = state.lock().unwrap();
                        s.current = Some(server.id);
                        s.last_switch = Some(now);
                        s.status = if cfg.mode == Mode::Manual {
                            "Ручной профиль включён · проверяем HTTPS"
                        } else {
                            "Подключено"
                        }
                        .into();
                        s.event("Соединение установлено; старые потоки могли оборваться");
                    }
                    active = Some((server, core));
                    next_active = Instant::now();
                    if let Some((_, j)) = active_probe.take() {
                        j.abort();
                    }
                    if cfg.settings.launch_chrome && !chrome_started {
                        if chrome::launch(&cfg.settings, &dir).is_ok() {
                            chrome_started = true;
                        } else {
                            event(&state, "Не удалось открыть Chrome автоматически");
                        }
                    }
                }
                failed => {
                    let reason = match failed {
                        Ok(Err(error)) => error.to_string(),
                        _ => "Запуск профиля прерван".into(),
                    };
                    let mut s = state.lock().unwrap();
                    let q = s.quality.entry(server.id).or_default();
                    if cfg.mode == Mode::Manual {
                        manual_retry = Some((server.id, Instant::now() + Duration::from_secs(3)));
                    }
                    q.failed_switches += 1;
                    q.record_probe(Err(reason.clone()), now, &cfg.settings);
                    q.cooldown_until = now + cfg.settings.cooldown_secs;
                    s.status = "Не удалось подключиться; поиск доступного сервера".into();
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
            if core_exited || (cfg.mode != Mode::Manual && offline) || choice != current {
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
                state.lock().unwrap().current = None;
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
                        let path = path.clone();
                        let settings = cfg.settings.clone();
                        let manual = cfg.mode == Mode::Manual;
                        let target = server.clone();
                        let limiter = limiter.clone();
                        switching = Some((
                            server,
                            tokio::spawn(async move {
                                let _permit = limiter.acquire_owned().await?;
                                let mut core = Core::start(&path, &target).await?;
                                if !manual
                                    && health::observed_probe(
                                        &core.endpoint,
                                        &settings,
                                        core.faults.clone(),
                                    )
                                    .await
                                    .is_err()
                                {
                                    tokio::time::sleep(Duration::from_millis(300)).await;
                                    if let Err(reason) = health::observed_probe(
                                        &core.endpoint,
                                        &settings,
                                        core.faults.clone(),
                                    )
                                    .await
                                    {
                                        core.stop().await;
                                        return Err(reason);
                                    }
                                }
                                Ok(core)
                            }),
                        ));
                        state.lock().unwrap().status =
                            "Подключение и проверка доступа в интернет…".into();
                    } else {
                        state.lock().unwrap().status =
                            "Сервер в cooldown; трафик заблокирован".into();
                    }
                } else {
                    state.lock().unwrap().status =
                        "Нет доступных разрешённых серверов; трафик заблокирован".into();
                }
            }
        }
        if let Some((server, core)) = active.as_ref() {
            if active_probe.is_none() && Instant::now() >= next_active {
                let ep = core.endpoint.clone();
                let faults = core.faults.clone();
                let settings = cfg.settings.clone();
                let limiter = limiter.clone();
                active_probe = Some((
                    server.id,
                    tokio::spawn(async move {
                        let _permit = limiter.acquire_owned().await.ok();
                        health::observed_probe(&ep, &settings, faults)
                            .await
                            .map_err(|e| e.to_string())
                    }),
                ));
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
                    path.clone(),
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
    let _ = proxy_task.await;
    state.lock().unwrap().proxy_ready = false;
}
