//! HTTP/1.1 forward proxy and CONNECT with the same stable VPN route as SOCKS5.
use crate::{
    proxy::{self, Ports, Route},
    routing::{self, Action, Rule},
    traffic::{Metered, Traffic},
};
use anyhow::{ensure, Result};
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Full};
use hyper::{
    body::{Bytes, Incoming},
    client::conn::http1,
    header::{self, HeaderValue},
    http::uri::Authority,
    server, service, HeaderMap, Method, Request, Response, StatusCode, Version,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::{convert::Infallible, future::pending, sync::Arc, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{watch, OwnedSemaphorePermit, Semaphore},
    task::JoinSet,
};

const TIMEOUT: Duration = Duration::from_secs(10);
type Reply = Response<UnsyncBoxBody<Bytes, hyper::Error>>;

#[derive(Clone, Copy)]
pub enum Policy {
    Vpn,
    Selected,
    Except,
}

#[derive(Clone)]
pub struct Gateway {
    pub route: watch::Receiver<Route>,
    pub rules: watch::Receiver<Arc<Vec<Rule>>>,
    pub stop: watch::Receiver<bool>,
    pub ports: Ports,
    pub permits: Arc<Semaphore>,
    pub traffic: Traffic,
}

#[derive(Clone)]
struct Lease {
    route: Option<watch::Receiver<Route>>,
    rules: Option<watch::Receiver<Arc<Vec<Rule>>>>,
    stop: watch::Receiver<bool>,
}

impl Lease {
    async fn ended(&mut self) {
        async fn changed<T>(receiver: Option<&mut watch::Receiver<T>>) {
            if let Some(receiver) = receiver {
                let _ = receiver.changed().await;
            } else {
                pending::<()>().await;
            }
        }
        tokio::select! {
            _ = changed(self.route.as_mut()) => {},
            _ = changed(self.rules.as_mut()) => {},
            _ = self.stop.changed() => {},
        }
    }
}

fn reply(status: StatusCode) -> Reply {
    let mut response = Response::new(
        Full::new(Bytes::new())
            .map_err(|never| match never {})
            .boxed_unsync(),
    );
    *response.status_mut() = status;
    response
}

fn destination<B>(request: &Request<B>) -> Result<(Authority, String, u16)> {
    let uri = request.uri();
    let connect = request.method() == Method::CONNECT;
    if connect {
        ensure!(
            uri.scheme().is_none() && uri.path_and_query().is_none(),
            "CONNECT authority required"
        );
    } else {
        ensure!(
            uri.scheme_str() == Some("http"),
            "Absolute HTTP URI required"
        );
    }
    let authority = uri
        .authority()
        .ok_or_else(|| anyhow::anyhow!("Missing authority"))?;
    let host = routing::normalize_domain(authority.host())?;
    let default_port = if !connect && authority.as_str() == authority.host() {
        80
    } else {
        0
    };
    let port = authority.port_u16().unwrap_or(default_port);
    ensure!(port != 0, "Invalid port");
    Ok((authority.clone(), host, port))
}

fn remove_hop_headers(headers: &mut HeaderMap) {
    let connection = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|key| header::HeaderName::try_from(key.trim()).ok())
        .collect::<Vec<_>>();
    for key in connection {
        headers.remove(key);
    }
    for key in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "proxy-authorization",
        "proxy-authenticate",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(key);
    }
}

async fn direct(host: &str, port: u16, ports: Ports) -> Result<TcpStream> {
    let addresses: Vec<_> = tokio::net::lookup_host((host, port))
        .await?
        .filter(|address| !(address.ip().is_loopback() && ports.all().contains(&address.port())))
        .collect();
    Ok(TcpStream::connect(&addresses[..]).await?)
}

async fn forward(
    mut request: Request<Incoming>,
    gateway: Gateway,
    policy: Policy,
    permit: Arc<OwnedSemaphorePermit>,
) -> Reply {
    let Ok((authority, host, port)) = destination(&request) else {
        return reply(StatusCode::BAD_REQUEST);
    };
    let mut rules = gateway.rules;
    let action = match policy {
        Policy::Vpn => Action::Vpn,
        Policy::Selected => routing::decide(&rules.borrow_and_update(), &host, Action::Direct),
        Policy::Except => routing::decide(&rules.borrow_and_update(), &host, Action::Vpn),
    };
    if action == Action::Block {
        return reply(StatusCode::FORBIDDEN);
    }
    let mut route = gateway.route;
    let endpoint = route.borrow_and_update().endpoint.clone();
    let mut lease = Lease {
        route: (action == Action::Vpn).then_some(route),
        rules: (!matches!(policy, Policy::Vpn)).then_some(rules),
        stop: gateway.stop,
    };
    let connect = async {
        match action {
            Action::Direct => direct(&host, port, gateway.ports).await,
            Action::Vpn => {
                let endpoint = endpoint.ok_or_else(|| anyhow::anyhow!("VPN unavailable"))?;
                proxy::connect(&endpoint, &host, port).await
            }
            Action::Block => unreachable!("BLOCK handled before connecting"),
        }
    };
    let upstream = tokio::select! {
        _ = lease.ended() => return reply(StatusCode::SERVICE_UNAVAILABLE),
        result = tokio::time::timeout(TIMEOUT, connect) => match result {
            Ok(Ok(stream)) => stream,
            Ok(Err(_)) => return reply(StatusCode::BAD_GATEWAY),
            Err(_) => return reply(StatusCode::GATEWAY_TIMEOUT),
        }
    };
    let counters = match action {
        Action::Vpn => gateway.traffic.vpn,
        Action::Direct => gateway.traffic.direct,
        Action::Block => unreachable!("BLOCK handled before connecting"),
    };
    let mut upstream = Metered::new(upstream, counters);
    if request.method() == Method::CONNECT {
        let upgraded = hyper::upgrade::on(request);
        tokio::spawn(async move {
            let _permit = permit;
            let tunnel = async {
                let upgraded = tokio::time::timeout(TIMEOUT, upgraded).await;
                if let Ok(Ok(upgraded)) = upgraded {
                    let _ =
                        tokio::io::copy_bidirectional(&mut TokioIo::new(upgraded), &mut upstream)
                            .await;
                }
            };
            tokio::select! {
                _ = lease.ended() => {},
                _ = tunnel => {},
            }
        });
        return reply(StatusCode::OK);
    }
    if request.headers().contains_key(header::UPGRADE) {
        return reply(StatusCode::NOT_IMPLEMENTED);
    }
    let path = request
        .uri()
        .path_and_query()
        .map_or("/", |path| path.as_str());
    let Ok(uri) = path.parse() else {
        return reply(StatusCode::BAD_REQUEST);
    };
    *request.uri_mut() = uri;
    *request.version_mut() = Version::HTTP_11;
    remove_hop_headers(request.headers_mut());
    if let Ok(host) = HeaderValue::from_str(authority.as_str()) {
        request.headers_mut().insert(header::HOST, host);
    }
    request
        .headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("close"));
    let Ok((mut sender, connection)) = http1::handshake(TokioIo::new(upstream)).await else {
        return reply(StatusCode::BAD_GATEWAY);
    };
    let task = tokio::spawn(async move {
        let _permit = permit;
        tokio::select! {
            _ = lease.ended() => {},
            _ = connection => {},
        }
    });
    match tokio::time::timeout(TIMEOUT, sender.send_request(request)).await {
        Ok(Ok(mut response)) => {
            remove_hop_headers(response.headers_mut());
            response.map(BodyExt::boxed_unsync)
        }
        Ok(Err(_)) => {
            task.abort();
            reply(StatusCode::BAD_GATEWAY)
        }
        Err(_) => {
            task.abort();
            reply(StatusCode::GATEWAY_TIMEOUT)
        }
    }
}

pub async fn serve(listener: TcpListener, policy: Policy, gateway: Gateway) -> Result<()> {
    serve_guarded(listener, policy, gateway, crate::access::Access::default()).await
}

pub(crate) async fn serve_guarded(
    listener: TcpListener,
    policy: Policy,
    gateway: Gateway,
    access: crate::access::Access,
) -> Result<()> {
    let mut stop = gateway.stop.clone();
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            stream = listener.accept() => {
                let (stream, peer) = stream?;
                if let Ok(permit) = gateway.permits.clone().try_acquire_owned() {
                    if !peer.ip().is_loopback() {
                        continue;
                    }
                    let permit = Arc::new(permit);
                    let gateway = gateway.clone();
                    let access = access.clone();
                    tasks.spawn(async move {
                        if !access.permits(&stream).await {return;}
                        let service = service::service_fn(move |request| {
                            let response = forward(request, gateway.clone(), policy, permit.clone());
                            async move { Ok::<_, Infallible>(response.await) }
                        });
                        let _ = server::conn::http1::Builder::new()
                            .timer(TokioTimer::new())
                            .header_read_timeout(TIMEOUT)
                            .max_buf_size(32 * 1024)
                            .max_headers(64)
                            .serve_connection(TokioIo::new(stream), service)
                            .with_upgrades()
                            .await;
                    });
                }
            }
            _ = tasks.join_next(), if !tasks.is_empty() => {},
        }
    }
    tasks.shutdown().await;
    Ok(())
}
