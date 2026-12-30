//! SFTP: a worker on the shared runtime with its own SSH connection, so browsing and transfers
//! never block the terminal or the interface. Transfers run as separate tasks with progress
//! reports and can be cancelled. Local folders are listed directly (`local_list`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::conn::{self, Asker, Target};

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_link: bool,
    pub size: u64,
    pub perm: Option<u32>,
    /// Seconds since the epoch.
    pub mtime: i64,
}

pub enum Cmd {
    List(String),
    Mkdir(String),
    Touch(String),
    Rename(String, String),
    Delete(Vec<Entry>),
    Chmod(String, u32),
    Download { job: u64, items: Vec<Entry>, local_dir: PathBuf },
    Upload { job: u64, items: Vec<PathBuf>, remote_dir: String },
    ReadText(String),
    WriteText(String, String),
    Cancel(u64),
    Close,
}

pub enum Event {
    Status(String),
    Authenticated { password: Option<(String, bool)>, passphrase: Option<(String, String, bool)>, link: conn::Link },
    Ready { path: String },
    /// `background`: sent after an upload, not because the folder was opened.
    Listing { path: String, entries: Vec<Entry>, background: bool },
    ListingFailed { path: String, msg: String, background: bool },
    Info(String),
    Error(String),
    TouchFailed { path: String, msg: String },
    Job { job: u64, done: u64, total: u64, current: String },
    JobDone { job: u64, ok: bool, msg: String },
    Text { path: String, text: String },
    TextSaved { path: String, result: Result<String, String> },
    Failed(String),
    Closed,
}

pub struct Worker {
    tx: tokio::sync::mpsc::UnboundedSender<Cmd>,
    pub rx: std::sync::mpsc::Receiver<Event>,
}

impl Worker {
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Close);
    }
}

#[derive(Clone)]
struct Out {
    tx: std::sync::mpsc::Sender<Event>,
    ctx: egui::Context,
}

impl Out {
    fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        self.ctx.request_repaint();
    }
}

pub fn spawn(t: Target, asker: Asker, ctx: egui::Context) -> Worker {
    spawn_at(t, asker, ctx, String::new())
}

pub fn spawn_at(t: Target, asker: Asker, ctx: egui::Context, path: String) -> Worker {
    let (tx, mut crx) = tokio::sync::mpsc::unbounded_channel::<Cmd>();
    let (etx, erx) = std::sync::mpsc::channel::<Event>();
    let out = Out { tx: etx, ctx };
    conn::runtime().spawn(async move {
        let o2 = out.clone();
        let progress = move |s: String| o2.send(Event::Status(s));
        let sess = match conn::connect(&t, &asker, None, &progress).await {
            Ok(s) => s,
            Err(e) => return out.send(Event::Failed(e)),
        };
        out.send(Event::Authenticated { password: sess.typed_password.clone(), passphrase: sess.typed_passphrase.clone(), link: sess.link.clone() });
        progress("Starting SFTP…".into());
        let ch = match sess.handle.channel_open_session().await {
            Ok(c) => c,
            Err(e) => return out.send(Event::Failed(format!("The server refused a session: {}", e))),
        };
        if let Err(e) = ch.request_subsystem(true, "sftp").await {
            return out.send(Event::Failed(format!("SFTP is not available on this server: {}", e)));
        }
        let sftp = match SftpSession::new(ch.into_stream()).await {
            Ok(s) => Arc::new(s),
            Err(e) => return out.send(Event::Failed(format!("SFTP could not start: {}", e))),
        };
        let path = if path.is_empty() { sftp.canonicalize(".").await.unwrap_or_else(|_| "/".into()) } else { path };
        out.send(Event::Ready { path: path.clone() });
        list(&sftp, &path, &out).await;
        let mut cancels: HashMap<u64, Arc<AtomicBool>> = HashMap::new();
        while let Some(cmd) = crx.recv().await {
            match cmd {
                Cmd::List(p) => list(&sftp, &p, &out).await,
                Cmd::Mkdir(p) => match sftp.create_dir(p.clone()).await {
                    Ok(_) => {
                        out.send(Event::Info(format!("Created {}", file_name(&p))));
                        list(&sftp, &parent(&p), &out).await;
                    }
                    Err(e) => out.send(Event::Error(format!("Cannot create {}: {}", p, e))),
                },
                Cmd::Touch(p) => match sftp.open_with_flags(p.clone(), OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE).await {
                    Ok(mut f) => {
                        match f.shutdown().await {
                            Ok(()) => out.send(Event::Info(format!("Created {}", file_name(&p)))),
                            Err(e) => out.send(Event::TouchFailed { path: p.clone(), msg: e.to_string() }),
                        }
                        list(&sftp, &parent(&p), &out).await;
                    }
                    Err(e) => {
                        let msg = if sftp.try_exists(p.clone()).await.unwrap_or(false) {
                            "That name is already taken.".to_string()
                        } else {
                            e.to_string()
                        };
                        out.send(Event::TouchFailed { path: p, msg });
                    }
                },
                Cmd::Rename(a, b) => match sftp.rename(a.clone(), b.clone()).await {
                    Ok(_) => {
                        out.send(Event::Info(format!("Renamed to {}", file_name(&b))));
                        list(&sftp, &parent(&b), &out).await;
                    }
                    Err(e) => out.send(Event::Error(format!("Cannot rename {}: {}", file_name(&a), e))),
                },
                Cmd::Delete(items) => {
                    let dir = items.first().map(|e| parent(&e.path)).unwrap_or_else(|| "/".into());
                    let mut errors = Vec::new();
                    for e in &items {
                        if let Err(err) = Box::pin(remove(&sftp, e)).await {
                            errors.push(format!("{}: {}", e.name, err));
                        }
                    }
                    if errors.is_empty() {
                        out.send(Event::Info(format!("Deleted {} item{}", items.len(), if items.len() == 1 { "" } else { "s" })));
                    } else {
                        out.send(Event::Error(format!("Some items could not be deleted: {}", errors.join("; "))));
                    }
                    list(&sftp, &dir, &out).await;
                }
                Cmd::Chmod(p, mode) => {
                    let mut attrs = russh_sftp::protocol::FileAttributes::empty();
                    attrs.permissions = Some(mode);
                    match sftp.set_metadata(p.clone(), attrs).await {
                        Ok(_) => {
                            out.send(Event::Info(format!("Permissions of {} set to {:o}", file_name(&p), mode & 0o7777)));
                            list(&sftp, &parent(&p), &out).await;
                        }
                        Err(e) => out.send(Event::Error(format!("Cannot change permissions: {}", e))),
                    }
                }
                Cmd::Download { job, items, local_dir } => {
                    let flag = Arc::new(AtomicBool::new(false));
                    cancels.insert(job, flag.clone());
                    let (s, o) = (sftp.clone(), out.clone());
                    tokio::spawn(async move {
                        let r = download(&s, job, &items, &local_dir, &flag, &o).await;
                        o.send(match r {
                            Ok(msg) => Event::JobDone { job, ok: true, msg },
                            Err(msg) => Event::JobDone { job, ok: false, msg },
                        });
                    });
                }
                Cmd::Upload { job, items, remote_dir } => {
                    let flag = Arc::new(AtomicBool::new(false));
                    cancels.insert(job, flag.clone());
                    let (s, o) = (sftp.clone(), out.clone());
                    tokio::spawn(async move {
                        let r = upload(&s, job, &items, &remote_dir, &flag, &o).await;
                        o.send(match r {
                            Ok(msg) => Event::JobDone { job, ok: true, msg },
                            Err(msg) => Event::JobDone { job, ok: false, msg },
                        });
                        list_as(&s, &remote_dir, &o, true).await;
                    });
                }
                Cmd::ReadText(p) => {
                    let size = sftp.metadata(p.clone()).await.ok().and_then(|m| m.size).unwrap_or(0);
                    if size > 4 * 1024 * 1024 {
                        out.send(Event::Error(format!("{} is too large to edit here ({}).", file_name(&p), crate::widgets::fmt_bytes(size))));
                        continue;
                    }
                    match sftp.read(p.clone()).await {
                        Ok(bytes) => {
                            if bytes.iter().take(8192).any(|b| *b == 0) {
                                out.send(Event::Error(format!("{} looks like a binary file.", file_name(&p))));
                            } else {
                                out.send(Event::Text { path: p, text: String::from_utf8_lossy(&bytes).into_owned() });
                            }
                        }
                        Err(e) => out.send(Event::Error(format!("Cannot open {}: {}", file_name(&p), e))),
                    }
                }
                Cmd::WriteText(p, text) => {
                    // Replace the resolved target, leaving the opened symlink intact.
                    let result = match sftp.canonicalize(&p).await {
                        Ok(target) => write_remote(&sftp, &target, &mut text.as_bytes(), None).await,
                        Err(e) => Err(e.to_string()),
                    };
                    let saved = result.is_ok();
                    out.send(Event::TextSaved { path: p.clone(), result: result.map(|_| text) });
                    if saved {
                        list(&sftp, &parent(&p), &out).await;
                    } else if sess.handle.is_closed() {
                        break;
                    }
                }
                Cmd::Cancel(job) => {
                    if let Some(f) = cancels.get(&job) {
                        f.store(true, Ordering::Relaxed);
                    }
                }
                Cmd::Close => break,
            }
        }
        for f in cancels.values() {
            f.store(true, Ordering::Relaxed);
        }
        let _ = sftp.close().await;
        sess.close().await;
        out.send(Event::Closed);
    });
    Worker { tx, rx: erx }
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{}{}", dir, name)
    } else {
        format!("{}/{}", dir, name)
    }
}

pub fn parent(p: &str) -> String {
    let t = p.trim_end_matches('/');
    match t.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => t[..i].to_string(),
        None => ".".into(),
    }
}

pub fn file_name(p: &str) -> String {
    p.trim_end_matches('/').rsplit('/').next().unwrap_or(p).to_string()
}

async fn read_dir(sftp: &SftpSession, path: &str) -> Result<Vec<Entry>, String> {
    let rd = sftp.read_dir(path.to_string()).await.map_err(|e| e.to_string())?;
    let mut v: Vec<Entry> = Vec::new();
    for e in rd {
        let name = e.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let m = e.metadata();
        let is_link = m.is_symlink();
        let mut is_dir = m.is_dir();
        let p = join(path, &name);
        if is_link {
            if let Ok(t) = sftp.metadata(p.clone()).await {
                is_dir = t.is_dir();
            }
        }
        v.push(Entry { name, path: p, is_dir, is_link, size: m.size.unwrap_or(0), perm: m.permissions, mtime: m.mtime.unwrap_or(0) as i64 });
    }
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

async fn list(sftp: &SftpSession, path: &str, out: &Out) {
    list_as(sftp, path, out, false).await
}

async fn list_as(sftp: &SftpSession, path: &str, out: &Out, background: bool) {
    let canonical = sftp.canonicalize(path).await.unwrap_or_else(|_| path.to_string());
    match read_dir(sftp, &canonical).await {
        Ok(entries) => out.send(Event::Listing { path: canonical, entries, background }),
        Err(msg) => out.send(Event::ListingFailed { path: path.to_string(), msg, background }),
    }
}

async fn remove(sftp: &SftpSession, e: &Entry) -> Result<(), String> {
    if e.is_dir && !e.is_link {
        for c in read_dir(sftp, &e.path).await? {
            Box::pin(remove(sftp, &c)).await?;
        }
        sftp.remove_dir(e.path.clone()).await.map_err(|x| x.to_string())
    } else {
        sftp.remove_file(e.path.clone()).await.map_err(|x| x.to_string())
    }
}

struct Progress<'a> {
    job: u64,
    done: u64,
    total: u64,
    last: Instant,
    out: &'a Out,
    cancel: &'a AtomicBool,
}

impl Progress<'_> {
    async fn copy(&mut self, r: &mut (impl AsyncReadExt + Unpin), w: &mut (impl AsyncWriteExt + Unpin), buf: &mut [u8], name: &str) -> Result<(), String> {
        loop {
            let n = r.read(buf).await.map_err(|e| format!("{}: {}", name, e))?;
            if n == 0 {
                return Ok(());
            }
            w.write_all(&buf[..n]).await.map_err(|e| format!("{}: {}", name, e))?;
            self.add(n as u64, name)?;
        }
    }

    fn add(&mut self, n: u64, current: &str) -> Result<(), String> {
        self.done += n;
        if self.last.elapsed().as_millis() > 120 {
            self.last = Instant::now();
            self.out.send(Event::Job { job: self.job, done: self.done, total: self.total, current: current.to_string() });
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        Ok(())
    }
}

/// Remote tree → list of (remote file, local destination), directories created on the way.
async fn plan_download(sftp: &SftpSession, e: &Entry, local: &Path, files: &mut Vec<(String, PathBuf, u64)>) -> Result<(), String> {
    let dest = local.join(&e.name);
    if e.is_dir {
        std::fs::create_dir_all(&dest).map_err(|x| format!("{}: {}", dest.display(), x))?;
        for c in read_dir(sftp, &e.path).await? {
            Box::pin(plan_download(sftp, &c, &dest, files)).await?;
        }
    } else {
        files.push((e.path.clone(), dest, e.size));
    }
    Ok(())
}

async fn download(sftp: &SftpSession, job: u64, items: &[Entry], local_dir: &Path, cancel: &AtomicBool, out: &Out) -> Result<String, String> {
    let mut files = Vec::new();
    for e in items {
        plan_download(sftp, e, local_dir, &mut files).await?;
    }
    let total: u64 = files.iter().map(|f| f.2).sum();
    let mut pr = Progress { job, done: 0, total, last: Instant::now(), out, cancel };
    let mut buf = vec![0u8; 64 * 1024];
    for (remote, dest, _) in &files {
        let name = file_name(remote);
        let mut f = sftp.open(remote.clone()).await.map_err(|e| format!("{}: {}", name, e))?;
        let perms = match tokio::fs::symlink_metadata(dest).await {
            Ok(m) if m.is_file() => Some(m.permissions()),
            Ok(_) => return Err(format!("Cannot replace {}: not a regular file", dest.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {}", dest.display(), e)),
        };
        let tmp = dest.with_file_name(format!(".octerm-{:032x}.part", rand::random::<u128>()));
        let mut opts = tokio::fs::OpenOptions::new();
        #[cfg(unix)]
        if perms.is_some() {
            opts.mode(0o600);
        }
        let mut w = opts.write(true).create_new(true).open(&tmp).await.map_err(|e| format!("{}: {}", dest.display(), e))?;
        let copied = pr.copy(&mut f, &mut w, &mut buf, &name).await;
        let flushed = w.flush().await;
        drop(w);
        let result = async {
            copied?;
            flushed.map_err(|e| format!("{}: {}", dest.display(), e))?;
            if let Some(p) = perms {
                tokio::fs::set_permissions(&tmp, p).await.map_err(|e| format!("{}: {}", dest.display(), e))?;
            }
            pr.add(0, &name)?;
            tokio::fs::rename(&tmp, dest).await.map_err(|e| format!("{}: {}", dest.display(), e))
        }.await;
        if let Err(e) = result {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
    }
    out.send(Event::Job { job, done: total, total, current: String::new() });
    Ok(format!("Downloaded {} file{} ({}) to {}", files.len(), if files.len() == 1 { "" } else { "s" }, crate::widgets::fmt_bytes(total), local_dir.display()))
}

fn plan_upload(p: &Path, remote_dir: &str, dirs: &mut Vec<String>, files: &mut Vec<(PathBuf, String, u64)>) -> Result<(), String> {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dest = join(remote_dir, &name);
    let meta = std::fs::metadata(p).map_err(|e| format!("{}: {}", p.display(), e))?;
    if meta.is_dir() {
        dirs.push(dest.clone());
        let rd = std::fs::read_dir(p).map_err(|e| format!("{}: {}", p.display(), e))?;
        for c in rd.flatten() {
            plan_upload(&c.path(), &dest, dirs, files)?;
        }
    } else {
        files.push((p.to_path_buf(), dest, meta.len()));
    }
    Ok(())
}

async fn publish_upload(sftp: &SftpSession, tmp: &str, dest: &str, replacing: bool) -> Result<(), String> {
    match sftp.rename(tmp, dest).await {
        Ok(()) => return Ok(()),
        // SFTP v3 servers can reject renaming over an existing file.
        Err(SftpError::Status(s)) if replacing && s.status_code == StatusCode::Failure => {}
        Err(e) => return Err(format!("{}: {}", dest, e)),
    }
    let current = sftp.symlink_metadata(dest).await.map_err(|e| format!("{}: {}", dest, e))?;
    if !current.file_type().is_file() {
        return Err(format!("Cannot replace {}: not a regular file", dest));
    }
    let backup = format!("{}.bak", tmp);
    sftp.rename(dest, &backup).await.map_err(|e| format!("{}: {} (backup path: {})", dest, e, backup))?;
    if let Err(e) = sftp.rename(tmp, dest).await {
        if sftp.rename(&backup, dest).await.is_err() {
            return Err(format!("Cannot replace {}: {}. Check the original at {}", dest, e, backup));
        }
        return Err(format!("Cannot replace {}: {}", dest, e));
    }
    sftp.remove_file(&backup).await.map_err(|e| format!("Uploaded {}, but cannot remove backup {}: {}", dest, backup, e))
}

async fn write_remote(sftp: &SftpSession, remote: &str, r: &mut (impl AsyncReadExt + Unpin), mut progress: Option<(&mut Progress<'_>, &mut [u8])>) -> Result<(), String> {
    let name = file_name(remote);
    let mut attrs = FileAttributes::empty();
    match sftp.symlink_metadata(remote).await {
        Ok(m) if m.file_type().is_file() => attrs.permissions = m.permissions.map(|p| p & 0o777),
        Ok(_) => return Err(format!("Cannot replace {}: not a regular file", name)),
        Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => {}
        Err(e) => return Err(format!("{}: {}", name, e)),
    }
    let tmp = join(&parent(remote), &format!(".octerm-{:032x}.part", rand::random::<u128>()));
    let flags = OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE;
    let mut f = sftp.open_with_flags_and_attributes(&tmp, flags, attrs.clone()).await.map_err(|e| format!("{}: {}", name, e))?;
    let copied = match &mut progress {
        Some((pr, buf)) => pr.copy(r, &mut f, buf, &name).await,
        None => tokio::io::copy(r, &mut f).await.map(|_| ()).map_err(|e| e.to_string()),
    };
    let closed = f.shutdown().await;
    let result = async {
        copied?;
        closed.map_err(|e| format!("{}: {}", name, e))?;
        if attrs.permissions.is_some() {
            sftp.set_metadata(&tmp, attrs.clone()).await.map_err(|e| format!("{}: {}", name, e))?;
        }
        if let Some((pr, _)) = progress {
            pr.add(0, &name)?;
        }
        publish_upload(sftp, &tmp, remote, attrs.permissions.is_some()).await
    }.await;
    if let Err(e) = result {
        let _ = sftp.remove_file(&tmp).await;
        return Err(e);
    }
    Ok(())
}

async fn upload(sftp: &SftpSession, job: u64, items: &[PathBuf], remote_dir: &str, cancel: &AtomicBool, out: &Out) -> Result<String, String> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for p in items {
        plan_upload(p, remote_dir, &mut dirs, &mut files)?;
    }
    for d in &dirs {
        if !sftp.try_exists(d.clone()).await.unwrap_or(false) {
            sftp.create_dir(d.clone()).await.map_err(|e| format!("{}: {}", d, e))?;
        }
    }
    let total: u64 = files.iter().map(|f| f.2).sum();
    let mut pr = Progress { job, done: 0, total, last: Instant::now(), out, cancel };
    let mut buf = vec![0u8; 64 * 1024];
    for (local, remote, _) in &files {
        let mut r = tokio::fs::File::open(local).await.map_err(|e| format!("{}: {}", local.display(), e))?;
        write_remote(sftp, remote, &mut r, Some((&mut pr, &mut buf))).await?;
    }
    out.send(Event::Job { job, done: total, total, current: String::new() });
    Ok(format!("Uploaded {} file{} ({}) to {}", files.len(), if files.len() == 1 { "" } else { "s" }, crate::widgets::fmt_bytes(total), remote_dir))
}

// --- local side ---------------------------------------------------------------------------

/// List a local folder. An empty path lists the drives (Windows) or "/".
pub fn local_list(path: &str) -> Result<Vec<Entry>, String> {
    if path.is_empty() {
        #[cfg(windows)]
        {
            let mut v = Vec::new();
            for l in b'A'..=b'Z' {
                let d = format!("{}:\\", l as char);
                if Path::new(&d).exists() {
                    v.push(Entry { name: d.clone(), path: d, is_dir: true, is_link: false, size: 0, perm: None, mtime: 0 });
                }
            }
            return Ok(v);
        }
        #[cfg(not(windows))]
        return local_list("/");
    }
    let rd = std::fs::read_dir(path).map_err(|e| e.to_string())?;
    let mut v = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(m) = e.metadata() else { continue };
        let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        v.push(Entry {
            name,
            path: e.path().to_string_lossy().into_owned(),
            is_dir: m.is_dir(),
            is_link: m.file_type().is_symlink(),
            size: if m.is_dir() { 0 } else { m.len() },
            perm: None,
            mtime,
        });
    }
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

pub fn local_parent(p: &str) -> String {
    let path = Path::new(p);
    match path.parent() {
        Some(par) if !par.as_os_str().is_empty() => par.to_string_lossy().into_owned(),
        _ => String::new(),
    }
}

pub fn local_home() -> String {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| h.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn fmt_mode(perm: Option<u32>) -> String {
    let Some(p) = perm else { return String::new() };
    let mut s = String::with_capacity(10);
    s.push(if p & 0o040000 != 0 { 'd' } else if p & 0o120000 == 0o120000 { 'l' } else { '-' });
    for shift in [6, 3, 0] {
        let b = (p >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    s
}
