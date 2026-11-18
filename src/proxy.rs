//! Stable TCP-only SOCKS5 gateway. Never resolve destination DNS locally.
use anyhow::{bail, ensure, Result};
use std::{net::Ipv4Addr, sync::Arc, time::Duration};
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
#[derive(Clone, Default)]
pub struct Route {
    pub endpoint: Option<Endpoint>,
    pub generation: u64,
}
pub const PORT: u16 = 10808;
pub async fn authenticate(ep: &Endpoint) -> Result<TcpStream> {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, ep.port)).await?;
    s.write_all(&[5, 1, 2]).await?;
    let mut reply = [0; 2];
    s.read_exact(&mut reply).await?;
    ensure!(reply == [5, 2], "SOCKS authentication required");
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
    let mut upstream = match authenticate(&ep).await {
        Ok(v) => v,
        Err(e) => {
            c.write_all(&[5, 1, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            return Err(e);
        }
    };
    let mut request = vec![5, 1, 0];
    request.extend(address);
    upstream.write_all(&request).await?;
    upstream.read_exact(&mut header).await?;
    ensure!(header[0] == 5 && header[2] == 0, "Bad upstream");
    let address = read_address(&mut upstream, header[3]).await?;
    let mut response = header[..3].to_vec();
    response.extend(address);
    c.write_all(&response).await?;
    ensure!(header[1] == 0, "Refused");
    Ok(upstream)
}
async fn connection(mut c: TcpStream, mut route: watch::Receiver<Route>) {
    let initial = route.borrow_and_update().clone();
    let work = async {
        let mut upstream =
            tokio::time::timeout(Duration::from_secs(10), negotiate(&mut c, initial.endpoint))
                .await??;
        tokio::io::copy_bidirectional(&mut c, &mut upstream).await?;
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {_=work=>{},_=route.changed()=>{}}
}
pub async fn bind() -> Result<TcpListener> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).await?)
}
pub async fn serve(
    listener: TcpListener,
    route: watch::Receiver<Route>,
    mut stop: watch::Receiver<bool>,
) -> Result<()> {
    let permits = Arc::new(Semaphore::new(512));
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {_=stop.changed()=>break,result=listener.accept()=>{let(s,peer)=result?;if !peer.ip().is_loopback(){continue;}
        if let Ok(p)=permits.clone().try_acquire_owned(){let rx=route.clone();tasks.spawn(async move{let _permit=p;connection(s,rx).await;});}},_=tasks.join_next(),if !tasks.is_empty()=>{}}
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    Ok(())
}
