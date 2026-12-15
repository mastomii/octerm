//! Port forwarding on the shared runtime. Each rule runs as one task with its own SSH
//! connection; stopping a rule aborts the task and every connection it carries.
//!
//! - Local: listen on this computer, connect to `dest` from the server (direct-tcpip).
//! - Remote: the server listens (tcpip-forward), connections come back to `dest` from here.
//! - Dynamic: a SOCKS5 proxy on this computer, every request tunnelled through the server.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

use crate::conn::{self, Asker, Target};
use crate::model::{PfType, PortForward};

pub enum FwdEvent {
    Running { id: String, info: String, link: conn::Link },
    Failed { id: String, err: String },
}

pub struct Running {
    task: tokio::task::JoinHandle<()>,
    pub bytes: Arc<AtomicU64>,
    pub conns: Arc<AtomicUsize>,
    pub info: String,
    pub up: bool,
    /// The SSH connection's two ends, once it is up.
    pub link: Option<conn::Link>,
}

pub struct ForwardManager {
    pub running: HashMap<String, Running>,
    tx: std::sync::mpsc::Sender<FwdEvent>,
    rx: std::sync::mpsc::Receiver<FwdEvent>,
}

impl ForwardManager {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        ForwardManager { running: HashMap::new(), tx, rx }
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.contains_key(id)
    }

    pub fn is_up(&self, id: &str) -> bool {
        self.running.get(id).map(|r| r.up).unwrap_or(false)
    }

    pub fn total_bytes(&self) -> u64 {
        self.running.values().map(|r| r.bytes.load(Ordering::Relaxed)).sum()
    }

    pub fn start(&mut self, pf: &PortForward, t: Target, asker: Asker, ctx: egui::Context) {
        if self.running.contains_key(&pf.id) {
            return;
        }
        let bytes = Arc::new(AtomicU64::new(0));
        let conns = Arc::new(AtomicUsize::new(0));
        let pf2 = pf.clone();
        let (b2, c2, tx) = (bytes.clone(), conns.clone(), self.tx.clone());
        let task = conn::runtime().spawn(async move {
            let id = pf2.id.clone();
            let r = run(pf2, t, asker, b2, c2, tx.clone(), ctx.clone()).await;
            let err = match r {
                Ok(()) => "The SSH connection was closed.".to_string(),
                Err(e) => e,
            };
            let _ = tx.send(FwdEvent::Failed { id, err });
            ctx.request_repaint();
        });
        self.running.insert(
            pf.id.clone(),
            Running { task, bytes, conns, info: "Connecting…".into(), up: false, link: None },
        );
    }

    pub fn stop(&mut self, id: &str) -> bool {
        match self.running.remove(id) {
            Some(r) => {
                r.task.abort();
                true
            }
            None => false,
        }
    }

    pub fn stop_all(&mut self) {
        for (_, r) in self.running.drain() {
            r.task.abort();
        }
    }

    /// Apply events from the tasks. Returns (id, error) of rules that failed.
    pub fn poll(&mut self) -> Vec<(String, String)> {
        let mut failed = Vec::new();
        while let Ok(e) = self.rx.try_recv() {
            match e {
                FwdEvent::Running { id, info, link } => {
                    if let Some(r) = self.running.get_mut(&id) {
                        r.info = info;
                        r.link = Some(link);
                        r.up = true;
                    }
                }
                FwdEvent::Failed { id, err } => {
                    if let Some(r) = self.running.remove(&id) {
                        r.task.abort();
                        failed.push((id, err));
                    }
                }
            }
        }
        failed
    }
}

async fn run(
    pf: PortForward,
    t: Target,
    asker: Asker,
    bytes: Arc<AtomicU64>,
    conns: Arc<AtomicUsize>,
    tx: std::sync::mpsc::Sender<FwdEvent>,
    ctx: egui::Context,
) -> Result<(), String> {
    let (ftx, mut frx) = tokio::sync::mpsc::unbounded_channel();
    let forwarded = if pf.pf_type == PfType::Remote { Some(ftx) } else { None };
    let sess = Arc::new(conn::connect(&t, &asker, forwarded, &|_| {}).await?);
    let running = |info: String| {
        let _ = tx.send(FwdEvent::Running { id: pf.id.clone(), info, link: sess.link.clone() });
        ctx.request_repaint();
    };
    let bind = if pf.bind_address.trim().is_empty() { "127.0.0.1".to_string() } else { pf.bind_address.trim().to_string() };
    let mut set = JoinSet::new();
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    match pf.pf_type {
        PfType::Local | PfType::Dynamic => {
            let listener = TcpListener::bind((bind.as_str(), pf.bind_port)).await.map_err(|e| format!("Cannot listen on {}:{}: {}", bind, pf.bind_port, e))?;
            let local = listener.local_addr().map(|a| a.to_string()).unwrap_or_default();
            running(if pf.pf_type == PfType::Local {
                format!("Listening on {} → {}:{}", local, pf.dest_address, pf.dest_port)
            } else {
                format!("SOCKS5 proxy on {}", local)
            });
            loop {
                tokio::select! {
                    a = listener.accept() => {
                        let (sock, peer) = a.map_err(|e| e.to_string())?;
                        let (s, b, c) = (sess.clone(), bytes.clone(), conns.clone());
                        let (dest, dport, kind) = (pf.dest_address.clone(), pf.dest_port, pf.pf_type);
                        set.spawn(async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            let _ = if kind == PfType::Local {
                                local_conn(&s, sock, peer, &dest, dport, &b).await
                            } else {
                                socks_conn(&s, sock, peer, &b).await
                            };
                            c.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    _ = tick.tick() => {
                        if sess.handle.is_closed() {
                            return Ok(());
                        }
                        while set.try_join_next().is_some() {}
                    }
                }
            }
        }
        PfType::Remote => {
            let port = sess.handle.tcpip_forward(bind.clone(), pf.bind_port as u32).await.map_err(|e| format!("The server refused to listen on {}:{}: {}", bind, pf.bind_port, e))?;
            let port = if port == 0 { pf.bind_port as u32 } else { port };
            running(format!("Server {}:{} → {}:{}", bind, port, pf.dest_address, pf.dest_port));
            loop {
                tokio::select! {
                    f = frx.recv() => {
                        let Some((ch, _, _)) = f else { return Ok(()) };
                        let (b, c) = (bytes.clone(), conns.clone());
                        let (dest, dport) = (pf.dest_address.clone(), pf.dest_port);
                        set.spawn(async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            if let Ok(mut tcp) = TcpStream::connect((dest.as_str(), dport)).await {
                                let mut stream = ch.into_stream();
                                pipe(&mut stream, &mut tcp, &b).await;
                            }
                            c.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    _ = tick.tick() => {
                        if sess.handle.is_closed() {
                            return Ok(());
                        }
                        while set.try_join_next().is_some() {}
                    }
                }
            }
        }
    }
}

async fn local_conn(s: &conn::Session, mut sock: TcpStream, peer: std::net::SocketAddr, dest: &str, port: u16, bytes: &AtomicU64) -> Result<(), String> {
    let ch = s.handle.channel_open_direct_tcpip(dest.to_string(), port as u32, peer.ip().to_string(), peer.port() as u32).await.map_err(|e| e.to_string())?;
    let mut stream = ch.into_stream();
    pipe(&mut sock, &mut stream, bytes).await;
    Ok(())
}

/// Copy both ways until either side closes, counting bytes as they pass (so the traffic
/// shown for a long-lived tunnel moves while it is in use, not only when it ends).
async fn pipe<A, B>(a: &mut A, b: &mut B, bytes: &AtomicU64)
where
    A: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    B: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut ar, mut aw) = tokio::io::split(a);
    let (mut br, mut bw) = tokio::io::split(b);
    async fn one<R: tokio::io::AsyncRead + Unpin, W: tokio::io::AsyncWrite + Unpin>(r: &mut R, w: &mut W, bytes: &AtomicU64) {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match r.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if w.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    bytes.fetch_add(n as u64, Ordering::Relaxed);
                }
            }
        }
        let _ = w.shutdown().await;
    }
    tokio::join!(one(&mut ar, &mut bw, bytes), one(&mut br, &mut aw, bytes));
}

/// SOCKS5, CONNECT only, no authentication; IPv4, IPv6 and domain names.
async fn socks_conn(s: &conn::Session, mut sock: TcpStream, peer: std::net::SocketAddr, bytes: &AtomicU64) -> Result<(), String> {
    let e = |x: std::io::Error| x.to_string();
    let mut head = [0u8; 2];
    sock.read_exact(&mut head).await.map_err(e)?;
    if head[0] != 5 {
        return Err("not SOCKS5".into());
    }
    let mut methods = vec![0u8; head[1] as usize];
    sock.read_exact(&mut methods).await.map_err(e)?;
    sock.write_all(&[5, 0]).await.map_err(e)?;
    let mut req = [0u8; 4];
    sock.read_exact(&mut req).await.map_err(e)?;
    if req[1] != 1 {
        sock.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await.map_err(e)?;
        return Err("unsupported SOCKS command".into());
    }
    let host = match req[3] {
        1 => {
            let mut a = [0u8; 4];
            sock.read_exact(&mut a).await.map_err(e)?;
            std::net::Ipv4Addr::from(a).to_string()
        }
        3 => {
            let mut len = [0u8; 1];
            sock.read_exact(&mut len).await.map_err(e)?;
            let mut name = vec![0u8; len[0] as usize];
            sock.read_exact(&mut name).await.map_err(e)?;
            String::from_utf8_lossy(&name).into_owned()
        }
        4 => {
            let mut a = [0u8; 16];
            sock.read_exact(&mut a).await.map_err(e)?;
            std::net::Ipv6Addr::from(a).to_string()
        }
        _ => return Err("bad address type".into()),
    };
    let mut p = [0u8; 2];
    sock.read_exact(&mut p).await.map_err(e)?;
    let port = u16::from_be_bytes(p);
    match s.handle.channel_open_direct_tcpip(host, port as u32, peer.ip().to_string(), peer.port() as u32).await {
        Ok(ch) => {
            sock.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.map_err(e)?;
            let mut stream = ch.into_stream();
            pipe(&mut sock, &mut stream, bytes).await;
            Ok(())
        }
        Err(x) => {
            let _ = sock.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            Err(x.to_string())
        }
    }
}
