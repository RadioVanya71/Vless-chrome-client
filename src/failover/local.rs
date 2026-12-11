//! An explicitly selected, session-only SOCKS5 upstream on 127.0.0.1.
//! Its health never becomes a measurement for any saved subscription profile.
use super::{close_route, Shared};
use crate::{
    health, model,
    proxy::{Endpoint, Route},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::{watch, Semaphore},
    task::JoinHandle,
};

pub(super) struct LocalProxy {
    pub endpoint: Endpoint,
    next: Instant,
    check: Option<JoinHandle<anyhow::Result<f64>>>,
}

impl Drop for LocalProxy {
    fn drop(&mut self) {
        if let Some(task) = self.check.take() {
            task.abort();
        }
    }
}

impl LocalProxy {
    pub fn new(endpoint: Endpoint) -> Self {
        Self {
            endpoint,
            next: Instant::now(),
            check: None,
        }
    }

    pub async fn tick(
        &mut self,
        state: &Shared,
        route: &watch::Sender<Route>,
        limiter: &Arc<Semaphore>,
        client: fn() -> reqwest::ClientBuilder,
    ) -> bool {
        if self.check.is_none() && Instant::now() >= self.next {
            let endpoint = self.endpoint.clone();
            let settings = state.lock().unwrap().config.settings.clone();
            let permits = limiter.clone();
            self.check = Some(tokio::spawn(async move {
                let _permit = permits.acquire_owned().await?;
                health::probe_with_client(&endpoint, &settings, client()).await
            }));
        }
        if !self.check.as_ref().is_some_and(JoinHandle::is_finished) {
            return true;
        }
        let result = self.check.take().unwrap().await;
        let mut s = state.lock().unwrap();
        match result {
            Ok(Ok(ms)) => {
                if s.neko_ms.is_none() {
                    let generation = route.borrow().generation + 1;
                    route.send_replace(Route {
                        endpoint: Some(self.endpoint.clone()),
                        generation,
                    });
                    s.last_switch = Some(model::now());
                    s.event("NekoBox · HTTPS проверен");
                }
                s.status = "NekoBox · HTTPS проверен".into();
                s.neko_ms = Some(ms);
                self.next = Instant::now() + Duration::from_secs(s.config.settings.interval_secs);
                true
            }
            _ => {
                close_route(route);
                s.desired = false;
                s.neko_port = None;
                s.neko_ms = None;
                s.last_switch = None;
                let message =
                    "Нет HTTPS через NekoBox. Проверьте, что сервер запущен и порт совпадает.";
                s.status = message.into();
                s.event(message);
                false
            }
        }
    }
}
