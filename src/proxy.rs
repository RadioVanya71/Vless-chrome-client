//! Stable TCP-only SOCKS5 gateway. Never resolve destination DNS locally.
use crate::traffic::{Counters, Metered, Traffic};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{watch, Semaphore},
    task::JoinSet,
};
#[derive(Clone)]
pub struct Endpoint {
    pub port: u16,
    pub username: String,
    pub password: String,
}
impl Endpoint {
    pub fn local(port: u16, ports: Ports) -> Result<Self> {
        ensure!(
            port >= 1024 && !ports.all().contains(&port),
            "Укажите другой локальный порт NekoBox"
        );
        Ok(Self {
            port,
            username: String::new(),
            password: String::new(),
        })
    }
}
#[derive(Clone, Default)]
pub struct Route {
    pub endpoint: Option<Endpoint>,
    pub generation: u64,
}
pub const PORT: u16 = 10808;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Ports {
    pub socks: u16,
    pub http: u16,
    pub selected: u16,
    pub except: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            socks: PORT,
            http: 10809,
            selected: 10810,
            except: 10811,
        }
    }
}

impl Ports {
    pub fn all(self) -> [u16; 4] {
        [self.socks, self.http, self.selected, self.except]
    }
    pub fn validate(self) -> Result<()> {
        let all = self.all();
        ensure!(
            all.iter()
                .enumerate()
                .all(|(i, p)| *p >= 1024 && !all[..i].contains(p)),
            "Порты должны быть разными и находиться в диапазоне 1024–65535"
        );
        Ok(())
    }
}
pub async fn authenticate(ep: &Endpoint) -> Result<TcpStream> {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, ep.port)).await?;
    // Never offer unauthenticated access to a private, credentialed core.
    let local = ep.username.is_empty() && ep.password.is_empty();
    let method = if local { 0 } else { 2 };
    s.write_all(&[5, 1, method]).await?;
    let mut reply = [0; 2];
    s.read_exact(&mut reply).await?;
    ensure!(
        reply == [5, method],
        "Unexpected SOCKS authentication method"
    );
    if local {
        return Ok(s);
    }
    let u = ep.username.as_bytes();
    let p = ep.password.as_bytes();
    ensure!(u.len() <= 255 && p.len() <= 255, "Credentials too long");
    let mut message = vec![1, u.len() as u8];
    message.extend(u);
    message.push(p.len() as u8);
    message.extend(p);
    s.write_all(&message).await?;
    s.read_exact(&mut reply).await?;
    ensure!(reply == [1, 0], "Authentication failed");
    Ok(s)
}
async fn read_address(s: &mut TcpStream, atyp: u8) -> Result<Vec<u8>> {
    let mut out = vec![atyp];
    let n = match atyp {
        1 => 4,
        4 => 16,
        3 => {
            let n = s.read_u8().await?;
            ensure!(n > 0, "Empty domain");
            out.push(n);
            n as usize
        }
        _ => bail!("Unsupported address"),
    };
    let mut tail = vec![0; n + 2];
    s.read_exact(&mut tail).await?;
    out.extend(tail);
    Ok(out)
}
async fn negotiate(c: &mut TcpStream, endpoint: Option<Endpoint>) -> Result<TcpStream> {
    ensure!(c.read_u8().await? == 5, "Version");
    let n = c.read_u8().await?;
    let mut methods = vec![0; n as usize];
    c.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        c.write_all(&[5, 255]).await?;
        bail!("No auth method");
    }
    c.write_all(&[5, 0]).await?;
    let mut header = [0; 4];
    c.read_exact(&mut header).await?;
    ensure!(header[0] == 5 && header[2] == 0, "Request");
    if header[1] != 1 {
        c.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        bail!("CONNECT only");
    }
    let address = read_address(c, header[3]).await?;
    let Some(ep) = endpoint else {
        c.write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        bail!("No route");
    };
    let (upstream, response) = match request(&ep, &address).await {
        Ok(result) => result,
        Err(e) => {
            c.write_all(&[5, 1, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            return Err(e);
        }
    };
    c.write_all(&response).await?;
    ensure!(response[1] == 0, "Refused");
    Ok(upstream)
}

async fn request(ep: &Endpoint, address: &[u8]) -> Result<(TcpStream, Vec<u8>)> {
    let mut upstream = authenticate(ep).await?;
    let mut request = vec![5, 1, 0];
    request.extend_from_slice(address);
    upstream.write_all(&request).await?;
    let mut header = [0; 4];
    upstream.read_exact(&mut header).await?;
    ensure!(header[0] == 5 && header[2] == 0, "Bad upstream");
    let address = read_address(&mut upstream, header[3]).await?;
    let mut response = header[..3].to_vec();
    response.extend(address);
    Ok((upstream, response))
}

pub async fn connect(ep: &Endpoint, host: &str, port: u16) -> Result<TcpStream> {
    let mut address = Vec::new();
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            address.push(1);
            address.extend(ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            address.push(4);
            address.extend(ip.octets());
        }
        Err(_) => {
            ensure!(
                !host.is_empty() && host.len() <= 255 && host.is_ascii(),
                "Invalid SOCKS address"
            );
            address.extend([3, host.len() as u8]);
            address.extend(host.as_bytes());
        }
    }
    address.extend(port.to_be_bytes());
    let (stream, response) = request(ep, &address).await?;
    ensure!(response[1] == 0, "Refused");
    Ok(stream)
}
async fn connection(mut c: TcpStream, mut route: watch::Receiver<Route>, counters: Arc<Counters>) {
    let initial = route.borrow_and_update().clone();
    let work = async {
        let upstream =
            tokio::time::timeout(Duration::from_secs(10), negotiate(&mut c, initial.endpoint))
                .await??;
        let mut upstream = Metered::new(upstream, counters);
        tokio::io::copy_bidirectional(&mut c, &mut upstream).await?;
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {_=work=>{},_=route.changed()=>{}}
}
pub async fn bind() -> Result<TcpListener> {
    bind_port(PORT).await
}

pub async fn bind_port(port: u16) -> Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|error| anyhow::anyhow!("Порт {port} недоступен ({})", error.kind()))
}
pub async fn serve(
    listener: TcpListener,
    route: watch::Receiver<Route>,
    mut stop: watch::Receiver<bool>,
    traffic: Traffic,
) -> Result<()> {
    let permits = Arc::new(Semaphore::new(512));
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            result = listener.accept() => {
                let (stream, peer) = result?;
                if !peer.ip().is_loopback() {
                    continue;
                }
                if let Ok(permit) = permits.clone().try_acquire_owned() {
                    let route = route.clone();
                    let counters = traffic.vpn.clone();
                    tasks.spawn(async move {
                        let _permit = permit;
                        connection(stream, route, counters).await;
                    });
                }
            }
            _ = tasks.join_next(), if !tasks.is_empty() => {},
        }
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    Ok(())
}
