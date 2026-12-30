//! End-to-end tests: a small SSH + SFTP server runs in-process, and the real client code
//! (connect, auth, terminal sessions, SFTP, key install, port forwarding) talks to it.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use russh::server::{Auth, Msg, Server as _, Session};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Status, StatusCode, Version};

use crate::conn::{self, Answer, Ask, AskEnvelope, Asker, KeyMat, Target};

const USER: &str = "tester";
const PASS: &str = "s3cret";

// --- the test server ----------------------------------------------------------------------

#[derive(Clone)]
struct Srv {
    root: PathBuf,
    /// Public keys (OpenSSH base64 part) a user may log in with: filled by the key-install exec.
    authorized: Arc<Mutex<Vec<String>>>,
    /// Commands the clients ran with exec.
    execs: Arc<Mutex<Vec<String>>>,
}

impl russh::server::Server for Srv {
    type Handler = Conn;
    fn new_client(&mut self, _: Option<SocketAddr>) -> Conn {
        Conn { srv: self.clone(), chans: HashMap::new(), shells: Vec::new() }
    }
}

struct Conn {
    srv: Srv,
    chans: HashMap<ChannelId, Channel<Msg>>,
    shells: Vec<ChannelId>,
}

impl russh::server::Handler for Conn {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == USER && password == PASS { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_publickey_offered(&mut self, user: &str, key: russh::server::PublicKeyOffer<'_>) -> Result<Auth, Self::Error> {
        let b64 = key.public_key.to_openssh().unwrap_or_default();
        let ok = user == USER && self.srv.authorized.lock().unwrap().iter().any(|k| b64.contains(k.as_str()));
        Ok(if ok { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_publickey(&mut self, user: &str, key: russh::server::VerifiedPublicKey<'_>) -> Result<Auth, Self::Error> {
        let b64 = key.public_key.to_openssh().unwrap_or_default();
        let ok = user == USER && self.srv.authorized.lock().unwrap().iter().any(|k| b64.contains(k.as_str()));
        Ok(if ok { Auth::Accept } else { Auth::reject() })
    }

    async fn channel_open_session(&mut self, channel: Channel<Msg>, reply: russh::server::ChannelOpenHandle, _s: &mut Session) -> Result<(), Self::Error> {
        self.chans.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _c: u32,
        _r: u32,
        _pw: u32,
        _ph: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        self.shells.push(channel);
        session.channel_success(channel)?;
        session.data(channel, &b"\x1b[1;32mwelcome\x1b[0m to the test server\r\n$ "[..])?;
        Ok(())
    }

    async fn data(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        if !self.shells.contains(&channel) {
            return Ok(());
        }
        if data.contains(&4) {
            // Ctrl+D: log out with an exit code.
            session.exit_status_request(channel, 3)?;
            session.eof(channel)?;
            session.close(channel)?;
            return Ok(());
        }
        let text = String::from_utf8_lossy(data).replace('\r', "\r\n");
        session.data(channel, format!("echo:{}", text).into_bytes())?;
        Ok(())
    }

    async fn exec_request(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        let cmd = String::from_utf8_lossy(data).to_string();
        self.srv.execs.lock().unwrap().push(cmd.clone());
        session.channel_success(channel)?;
        let out = if cmd.contains("os-release") {
            "NAME=\"Debian GNU/Linux\"\nID=debian\n".to_string()
        } else if cmd.contains("authorized_keys") {
            // The install command embeds the public key line in quotes.
            if let Some(line) = cmd.split('\'').find(|s| s.starts_with("ssh-") || s.starts_with("ecdsa-")) {
                if let Some(b64) = line.split_whitespace().nth(1) {
                    self.srv.authorized.lock().unwrap().push(b64.to_string());
                }
            }
            "ok\n".to_string()
        } else {
            String::new()
        };
        session.data(channel, out.into_bytes())?;
        session.exit_status_request(channel, 0)?;
        session.eof(channel)?;
        session.close(channel)?;
        Ok(())
    }

    async fn subsystem_request(&mut self, channel: ChannelId, name: &str, session: &mut Session) -> Result<(), Self::Error> {
        if name == "sftp" {
            if let Some(ch) = self.chans.remove(&channel) {
                session.channel_success(channel)?;
                let fs = Fs { root: self.srv.root.clone(), files: HashMap::new(), dirs: HashMap::new(), next: 0 };
                tokio::spawn(russh_sftp::server::run(ch.into_stream(), fs));
                return Ok(());
            }
        }
        session.channel_failure(channel)?;
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _oa: &str,
        _op: u32,
        reply: russh::server::ChannelOpenHandle,
        _s: &mut Session,
    ) -> Result<(), Self::Error> {
        let addr = format!("{}:{}", host, port);
        match tokio::net::TcpStream::connect(&addr).await {
            Ok(mut sock) => {
                reply.accept().await;
                tokio::spawn(async move {
                    let mut stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut stream, &mut sock).await;
                });
            }
            Err(_) => reply.reject(russh::ChannelOpenFailure::ConnectFailed).await,
        }
        Ok(())
    }
}

/// An SFTP server over a real folder: remote "/x" is `root/x`.
struct Fs {
    root: PathBuf,
    files: HashMap<String, std::fs::File>,
    dirs: HashMap<String, Option<PathBuf>>,
    next: u64,
}

impl Fs {
    fn local(&self, p: &str) -> PathBuf {
        let rel = p.trim_start_matches('/');
        if rel.is_empty() || rel == "." {
            self.root.clone()
        } else {
            self.root.join(rel)
        }
    }
    fn handle(&mut self) -> String {
        self.next += 1;
        format!("h{}", self.next)
    }
    fn ok(id: u32) -> Status {
        Status { id, status_code: StatusCode::Ok, error_message: "Ok".into(), language_tag: "en-US".into() }
    }
}

fn io_code(e: std::io::Error) -> StatusCode {
    match e.kind() {
        std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
}

impl russh_sftp::server::Handler for Fs {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn init(&mut self, _v: u32, _e: HashMap<String, String>) -> Result<Version, StatusCode> {
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, StatusCode> {
        let p = if path == "." || path.is_empty() { "/".to_string() } else { path };
        Ok(Name { id, files: vec![File::dummy(p)] })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, StatusCode> {
        let m = std::fs::metadata(self.local(&path)).map_err(io_code)?;
        Ok(Attrs { id, attrs: FileAttributes::from(&m) })
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, StatusCode> {
        self.stat(id, path).await
    }

    async fn fstat(&mut self, id: u32, handle: String) -> Result<Attrs, StatusCode> {
        let f = self.files.get(&handle).ok_or(StatusCode::Failure)?;
        let m = f.metadata().map_err(io_code)?;
        Ok(Attrs { id, attrs: FileAttributes::from(&m) })
    }

    async fn setstat(&mut self, id: u32, _path: String, _a: FileAttributes) -> Result<Status, StatusCode> {
        #[cfg(unix)]
        if let Some(mode) = _a.permissions {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(self.local(&_path), std::fs::Permissions::from_mode(mode)).map_err(io_code)?;
        }
        Ok(Fs::ok(id))
    }

    async fn fsetstat(&mut self, id: u32, _h: String, _a: FileAttributes) -> Result<Status, StatusCode> {
        Ok(Fs::ok(id))
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, StatusCode> {
        let p = self.local(&path);
        if !p.is_dir() {
            return Err(StatusCode::NoSuchFile);
        }
        let h = self.handle();
        self.dirs.insert(h.clone(), Some(p));
        Ok(Handle { id, handle: h })
    }

    async fn readdir(&mut self, id: u32, handle: String) -> Result<Name, StatusCode> {
        let slot = self.dirs.get_mut(&handle).ok_or(StatusCode::Failure)?;
        let Some(dir) = slot.take() else { return Err(StatusCode::Eof) };
        let mut files = Vec::new();
        for e in std::fs::read_dir(dir).map_err(io_code)?.flatten() {
            if let Ok(m) = e.metadata() {
                files.push(File::new(e.file_name().to_string_lossy().to_string(), FileAttributes::from(&m)));
            }
        }
        Ok(Name { id, files })
    }

    async fn open(&mut self, id: u32, filename: String, flags: OpenFlags, _a: FileAttributes) -> Result<Handle, StatusCode> {
        let f = std::fs::OpenOptions::new()
            .read(flags.contains(OpenFlags::READ))
            .write(flags.contains(OpenFlags::WRITE) || flags.contains(OpenFlags::APPEND))
            .append(flags.contains(OpenFlags::APPEND))
            .create(flags.contains(OpenFlags::CREATE))
            .create_new(flags.contains(OpenFlags::CREATE | OpenFlags::EXCLUDE))
            .truncate(flags.contains(OpenFlags::TRUNCATE))
            .open(self.local(&filename))
            .map_err(io_code)?;
        let h = self.handle();
        self.files.insert(h.clone(), f);
        Ok(Handle { id, handle: h })
    }

    async fn read(&mut self, id: u32, handle: String, offset: u64, len: u32) -> Result<Data, StatusCode> {
        if offset > 0 && self.root.join("fail-read").exists() {
            return Err(StatusCode::Failure);
        }
        let f = self.files.get_mut(&handle).ok_or(StatusCode::Failure)?;
        f.seek(SeekFrom::Start(offset)).map_err(io_code)?;
        let mut buf = vec![0u8; len as usize];
        let n = f.read(&mut buf).map_err(io_code)?;
        if n == 0 {
            return Err(StatusCode::Eof);
        }
        buf.truncate(n);
        Ok(Data { id, data: buf })
    }

    async fn write(&mut self, id: u32, handle: String, offset: u64, data: Vec<u8>) -> Result<Status, StatusCode> {
        let f = self.files.get_mut(&handle).ok_or(StatusCode::Failure)?;
        f.seek(SeekFrom::Start(offset)).map_err(io_code)?;
        f.write_all(&data).map_err(io_code)?;
        Ok(Fs::ok(id))
    }

    async fn close(&mut self, id: u32, handle: String) -> Result<Status, StatusCode> {
        self.files.remove(&handle);
        self.dirs.remove(&handle);
        Ok(Fs::ok(id))
    }

    async fn mkdir(&mut self, id: u32, path: String, _a: FileAttributes) -> Result<Status, StatusCode> {
        std::fs::create_dir(self.local(&path)).map_err(io_code)?;
        Ok(Fs::ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, StatusCode> {
        std::fs::remove_dir(self.local(&path)).map_err(io_code)?;
        Ok(Fs::ok(id))
    }

    async fn remove(&mut self, id: u32, path: String) -> Result<Status, StatusCode> {
        std::fs::remove_file(self.local(&path)).map_err(io_code)?;
        Ok(Fs::ok(id))
    }

    async fn rename(&mut self, id: u32, a: String, b: String) -> Result<Status, StatusCode> {
        // SFTP v3 rejects an existing destination. Optionally fail the second rename too.
        if self.local(&b).exists() || (a.ends_with(".part") && self.root.join("fail-publish").exists()) {
            return Err(StatusCode::Failure);
        }
        std::fs::rename(self.local(&a), self.local(&b)).map_err(io_code)?;
        Ok(Fs::ok(id))
    }
}

/// Start a server on a free port; returns (port, server state).
fn start_server() -> (u16, Srv) {
    let root = std::env::temp_dir().join(format!("octerm-e2e-{}-{}", std::process::id(), crate::model::now_ms()));
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/readme.txt"), "hello from the server\n").unwrap();
    let srv = Srv { root, authorized: Arc::new(Mutex::new(Vec::new())), execs: Arc::new(Mutex::new(Vec::new())) };
    let config = Arc::new(russh::server::Config {
        auth_rejection_time: Duration::from_millis(10),
        auth_rejection_time_initial: Some(Duration::from_millis(0)),
        keys: vec![russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap()],
        ..Default::default()
    });
    let listener = conn::runtime().block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut s = srv.clone();
    conn::runtime().spawn(async move {
        let _ = s.run_on_socket(config, &listener).await;
    });
    (port, srv)
}

// --- the client side ------------------------------------------------------------------------

/// An asker that trusts any host key and answers secret prompts from a script.
fn asker(answers: Vec<&'static str>) -> (Asker, Arc<Mutex<Vec<String>>>) {
    let (tx, rx) = std::sync::mpsc::channel::<AskEnvelope>();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    std::thread::spawn(move || {
        let mut answers = answers.into_iter();
        while let Ok(env) = rx.recv() {
            let reply = match &env.ask {
                Ask::HostKey { fingerprint, .. } => {
                    seen2.lock().unwrap().push(format!("hostkey {}", fingerprint));
                    Answer::Yes
                }
                Ask::Secret { title, .. } => {
                    seen2.lock().unwrap().push(format!("secret {}", title));
                    match answers.next() {
                        Some(a) => Answer::Text(a.to_string(), false),
                        None => Answer::No,
                    }
                }
            };
            let _ = env.reply.send(reply);
        }
    });
    (Asker::new(tx, egui::Context::default()), seen)
}

fn target(port: u16, password: &str, key: Option<KeyMat>) -> Target {
    Target {
        host_id: "test-host".into(),
        label: "test".into(),
        address: "127.0.0.1".into(),
        port,
        username: USER.into(),
        password: password.into(),
        key,
        keepalive: 0,
        compression: false,
        agent_forwarding: false,
        pqc: true,
        jump: None,
    }
}

fn wait_for<T>(rx: &std::sync::mpsc::Receiver<T>, secs: u64, mut f: impl FnMut(&T) -> bool) -> Vec<T> {
    let end = Instant::now() + Duration::from_secs(secs);
    let mut got = Vec::new();
    while Instant::now() < end {
        if let Ok(e) = rx.recv_timeout(Duration::from_millis(50)) {
            let done = f(&e);
            got.push(e);
            if done {
                return got;
            }
        }
    }
    panic!("timed out after {} events", got.len());
}

#[test]
fn ssh_end_to_end() {
    let (port, srv) = start_server();

    // 1. A wrong saved password, then the user types the right one at the prompt.
    let (ask, seen) = asker(vec![PASS]);
    let s = conn::runtime().block_on(conn::connect(&target(port, "wrong", None), &ask, None, &|_| {})).expect("password login");
    assert_eq!(s.typed_password.as_ref().map(|p| p.0.as_str()), Some(PASS));
    assert!(seen.lock().unwrap().iter().any(|x| x.starts_with("hostkey SHA256:")), "host key was verified: {:?}", seen.lock().unwrap());
    let os = conn::runtime().block_on(conn::detect_os(&s.handle));
    assert_eq!(os.as_deref(), Some("debian"));
    conn::runtime().block_on(s.close());

    // 2. Every prompt cancelled: a clean error rather than a hang.
    let (ask, _) = asker(vec![]);
    let err = conn::runtime().block_on(conn::connect(&target(port, "wrong", None), &ask, None, &|_| {})).err().expect("must fail");
    assert!(!err.is_empty());

    // Closing a connecting tab cancels authentication before a startup command can run.
    let (tx, rx) = std::sync::mpsc::channel();
    let ask = Asker::new(tx, egui::Context::default());
    let opts = crate::term::SshOpts { cols: 100, rows: 30, term: String::new(), env: vec![], startup: "echo startup".into(), detect_os: false };
    let be = crate::term::spawn_ssh(target(port, "wrong", None), ask, opts, egui::Context::default());
    let key = rx.recv_timeout(Duration::from_secs(10)).expect("host key prompt");
    assert!(matches!(key.ask, Ask::HostKey { .. }));
    assert!(key.reply.send(Answer::Yes).is_ok());
    let mut password = rx.recv_timeout(Duration::from_secs(10)).expect("password prompt");
    assert!(matches!(password.ask, Ask::Secret { .. }));
    be.send(crate::term::Cmd::Resize(120, 40));
    drop(be);
    conn::runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(3), password.reply.closed()).await.expect("cancel must dismiss the pending password prompt");
    });

    // 3. An interactive terminal session: banner, echo, resize, exit code.
    let (ask, _) = asker(vec![]);
    let opts = crate::term::SshOpts { cols: 100, rows: 30, term: "xterm-256color".into(), env: vec![], startup: String::new(), detect_os: true };
    let be = crate::term::spawn_ssh(target(port, PASS, None), ask, opts, egui::Context::default());
    let mut out = String::new();
    let mut os = None;
    wait_for(&be.rx, 10, |e| {
        match e {
            crate::term::Event::Data(d) => out.push_str(&String::from_utf8_lossy(d)),
            crate::term::Event::Os(o) => os = Some(o.clone()),
            crate::term::Event::Failed(f) => panic!("terminal failed: {}", f),
            _ => {}
        }
        out.contains("welcome") && os.is_some()
    });
    assert_eq!(os.as_deref(), Some("debian"));
    be.send(crate::term::Cmd::Resize(120, 40));
    be.send(crate::term::Cmd::Input(b"ls -la\r".to_vec()));
    wait_for(&be.rx, 10, |e| {
        if let crate::term::Event::Data(d) = e {
            out.push_str(&String::from_utf8_lossy(d));
        }
        out.contains("echo:ls -la")
    });
    be.send(crate::term::Cmd::Input(vec![4]));
    let ev = wait_for(&be.rx, 10, |e| matches!(e, crate::term::Event::Closed(_)));
    match ev.last() {
        Some(crate::term::Event::Closed(why)) => assert!(why.contains("exit code 3"), "close reason: {}", why),
        _ => unreachable!(),
    }

    // 4. Generate a key, install it with the password, then log in with the key alone.
    let key = crate::keys::generate("ED25519", "e2e", "e2e@test", "").expect("generate");
    let (ask, _) = asker(vec![]);
    let (dtx, drx) = std::sync::mpsc::channel();
    crate::keys::install(key.public.clone(), target(port, PASS, None), ask, move |r| { let _ = dtx.send(r); }, egui::Context::default());
    let r = drx.recv_timeout(Duration::from_secs(10)).expect("install finished");
    assert!(r.is_ok(), "install: {:?}", r);
    assert_eq!(srv.authorized.lock().unwrap().len(), 1);
    let km = KeyMat { id: key.id.clone(), label: key.label.clone(), private: key.private.clone(), passphrase: String::new() };
    let (ask, seen) = asker(vec![]);
    let s = conn::runtime().block_on(conn::connect(&target(port, "", Some(km)), &ask, None, &|_| {})).expect("key login");
    assert!(!seen.lock().unwrap().iter().any(|x| x.starts_with("secret")), "no prompt with a key: {:?}", seen.lock().unwrap());
    conn::runtime().block_on(s.close());

    // 5. A passphrase-protected key: the passphrase is asked once and the login works.
    let key2 = crate::keys::generate("ECDSA", "e2e-pp", "", "pass phrase").expect("generate ecdsa");
    srv.authorized.lock().unwrap().push(key2.public.split_whitespace().nth(1).unwrap().to_string());
    let km2 = KeyMat { id: key2.id.clone(), label: key2.label.clone(), private: key2.private.clone(), passphrase: String::new() };
    let (ask, seen) = asker(vec!["pass phrase"]);
    let s = conn::runtime().block_on(conn::connect(&target(port, "", Some(km2)), &ask, None, &|_| {})).expect("passphrase key login");
    assert_eq!(seen.lock().unwrap().iter().filter(|x| x.starts_with("secret")).count(), 1);
    assert!(s.typed_passphrase.is_some());
    conn::runtime().block_on(s.close());

    // 6. SFTP: list, mkdir, upload, read, edit, rename, chmod, download, delete.
    sftp_round_trip(port, &srv.root);

    // 7. Local port forward through the server to a local echo service.
    forward_round_trip(port);

    let _ = std::fs::remove_dir_all(&srv.root);
}

fn sftp_round_trip(port: u16, root: &Path) {
    use crate::sftp::{Cmd, Event};
    let (ask, _) = asker(vec![]);
    let w = crate::sftp::spawn(target(port, PASS, None), ask, egui::Context::default());
    let listing = |w: &crate::sftp::Worker, path: &str| -> Vec<crate::sftp::Entry> {
        let ev = wait_for(&w.rx, 10, |e| match e {
            Event::Listing { path: p, .. } => p == path,
            Event::Failed(f) | Event::Error(f) => panic!("sftp: {}", f),
            _ => false,
        });
        match ev.into_iter().last() {
            Some(Event::Listing { entries, .. }) => entries,
            _ => unreachable!(),
        }
    };
    let first = listing(&w, "/");
    assert!(first.iter().any(|e| e.name == "docs" && e.is_dir), "home listing");

    w.send(Cmd::Touch("/docs/new.txt".into()));
    assert!(listing(&w, "/docs").iter().any(|e| e.name == "new.txt" && e.size == 0));
    w.send(Cmd::Touch("/docs/readme.txt".into()));
    let ev = wait_for(&w.rx, 10, |e| matches!(e, Event::TouchFailed { .. } | Event::Info(_) | Event::Error(_)));
    assert!(matches!(ev.last(), Some(Event::TouchFailed { path, .. }) if path == "/docs/readme.txt"));
    assert_eq!(std::fs::read_to_string(root.join("docs/readme.txt")).unwrap(), "hello from the server\n");

    w.send(Cmd::Mkdir("/up".into()));
    let l = listing(&w, "/");
    assert!(l.iter().any(|e| e.name == "up" && e.is_dir));

    let local = std::env::temp_dir().join(format!("octerm-e2e-local-{}", std::process::id()));
    std::fs::create_dir_all(local.join("tree/inner")).unwrap();
    let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(local.join("big.bin"), &big).unwrap();
    std::fs::write(local.join("tree/inner/a.txt"), "nested").unwrap();
    w.send(Cmd::Upload { job: 1, items: vec![local.join("big.bin"), local.join("tree")], remote_dir: "/up".into() });
    let ev = wait_for(&w.rx, 20, |e| matches!(e, Event::JobDone { job: 1, .. }));
    match ev.last() {
        Some(Event::JobDone { ok, msg, .. }) => assert!(*ok, "upload: {}", msg),
        _ => unreachable!(),
    }
    listing(&w, "/up");
    assert_eq!(std::fs::read(root.join("up/big.bin")).unwrap(), big, "uploaded bytes match");
    assert_eq!(std::fs::read_to_string(root.join("up/tree/inner/a.txt")).unwrap(), "nested");

    w.send(Cmd::ReadText("/docs/readme.txt".into()));
    let ev = wait_for(&w.rx, 10, |e| matches!(e, Event::Text { .. } | Event::Error(_)));
    match ev.last() {
        Some(Event::Text { text, .. }) => assert_eq!(text, "hello from the server\n"),
        Some(Event::Error(e)) => panic!("read text: {}", e),
        _ => unreachable!(),
    }
    std::fs::write(root.join("fail-publish"), b"").unwrap();
    w.send(Cmd::WriteText("/docs/readme.txt".into(), "edited\n".into()));
    let failed = wait_for(&w.rx, 10, |e| matches!(e, Event::TextSaved { .. }));
    assert!(matches!(failed.last(), Some(Event::TextSaved { result: Err(_), .. })));
    assert_eq!(std::fs::read_to_string(root.join("docs/readme.txt")).unwrap(), "hello from the server\n");
    std::fs::remove_file(root.join("fail-publish")).unwrap();
    w.send(Cmd::WriteText("/docs/readme.txt".into(), "edited\n".into()));
    let saved = wait_for(&w.rx, 10, |e| matches!(e, Event::TextSaved { .. }));
    assert!(matches!(saved.last(), Some(Event::TextSaved { path, result: Ok(text) }) if path == "/docs/readme.txt" && text == "edited\n"));
    listing(&w, "/docs");
    assert_eq!(std::fs::read_to_string(root.join("docs/readme.txt")).unwrap(), "edited\n");

    w.send(Cmd::Rename("/docs/readme.txt".into(), "/docs/notes.txt".into()));
    let l = listing(&w, "/docs");
    assert!(l.iter().any(|e| e.name == "notes.txt"));
    w.send(Cmd::Chmod("/docs/notes.txt".into(), 0o640));
    listing(&w, "/docs");

    let dl = local.join("dl");
    std::fs::create_dir_all(&dl).unwrap();
    let up = listing_of(&w, "/up", &listing);
    w.send(Cmd::Download { job: 2, items: up, local_dir: dl.clone() });
    let ev = wait_for(&w.rx, 20, |e| matches!(e, Event::JobDone { job: 2, .. }));
    match ev.last() {
        Some(Event::JobDone { ok, msg, .. }) => assert!(*ok, "download: {}", msg),
        _ => unreachable!(),
    }
    assert_eq!(std::fs::read(dl.join("big.bin")).unwrap(), big, "downloaded bytes match");
    assert_eq!(std::fs::read_to_string(dl.join("tree/inner/a.txt")).unwrap(), "nested");

    let remote = root.join("up/big.bin");
    let downloaded = dl.join("big.bin");
    std::fs::write(&remote, b"previous upload").unwrap();
    std::fs::write(&downloaded, b"previous download").unwrap();
    #[cfg(unix)]
    for p in [&remote, &downloaded] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o640)).unwrap();
    }
    let transfer = |job, upload, cancel, success| {
        if upload {
            w.send(Cmd::Upload { job, items: vec![local.join("big.bin")], remote_dir: "/up".into() });
        } else {
            let items = listing_of(&w, "/up", &listing).into_iter().filter(|e| e.name == "big.bin").collect();
            w.send(Cmd::Download { job, items, local_dir: dl.clone() });
        }
        if cancel {
            w.send(Cmd::Cancel(job));
        }
        let events = wait_for(&w.rx, 20, |e| matches!(e, Event::JobDone { job: id, .. } if *id == job));
        if let Some(Event::JobDone { ok, msg, .. }) = events.last() {
            assert_eq!(*ok, success, "job {job}: {msg}");
            if cancel {
                assert_eq!(msg, "Cancelled");
            }
        }
        if upload {
            listing(&w, "/up");
        }
        let dir = if upload { root.join("up") } else { dl.clone() };
        assert!(!std::fs::read_dir(dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".octerm-")));
    };
    transfer(3, true, true, false);
    assert_eq!(std::fs::read(&remote).unwrap(), b"previous upload");
    std::fs::write(root.join("fail-publish"), b"").unwrap();
    transfer(4, true, false, false);
    assert_eq!(std::fs::read(&remote).unwrap(), b"previous upload");
    std::fs::remove_file(root.join("fail-publish")).unwrap();
    transfer(5, true, false, true);
    assert_eq!(std::fs::read(&remote).unwrap(), big);
    transfer(6, false, true, false);
    assert_eq!(std::fs::read(&downloaded).unwrap(), b"previous download");
    std::fs::write(root.join("fail-read"), b"").unwrap();
    transfer(7, false, false, false);
    assert_eq!(std::fs::read(&downloaded).unwrap(), b"previous download");
    std::fs::remove_file(root.join("fail-read")).unwrap();
    transfer(8, false, false, true);
    assert_eq!(std::fs::read(&downloaded).unwrap(), big);
    #[cfg(unix)]
    for p in [&remote, &downloaded] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(p).unwrap().permissions().mode() & 0o777, 0o640);
    }

    let all = listing_of(&w, "/", &listing);
    let up_entry: Vec<_> = all.into_iter().filter(|e| e.name == "up").collect();
    w.send(Cmd::Delete(up_entry));
    let l = listing(&w, "/");
    assert!(!l.iter().any(|e| e.name == "up"), "recursive delete");
    assert!(!root.join("up").exists());
    drop(w);
    let _ = std::fs::remove_dir_all(&local);
}

fn listing_of(
    w: &crate::sftp::Worker,
    path: &str,
    listing: &dyn Fn(&crate::sftp::Worker, &str) -> Vec<crate::sftp::Entry>,
) -> Vec<crate::sftp::Entry> {
    w.send(crate::sftp::Cmd::List(path.into()));
    listing(w, path)
}

fn forward_round_trip(port: u16) {
    use crate::model::{PfType, PortForward};
    // A local echo service the server forwards to.
    let echo = conn::runtime().block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let echo_port = echo.local_addr().unwrap().port();
    conn::runtime().spawn(async move {
        loop {
            let Ok((mut s, _)) = echo.accept().await else { break };
            tokio::spawn(async move {
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let bind_port = free.local_addr().unwrap().port();
    drop(free);
    let pf = PortForward {
        id: "pf-test".into(),
        label: "echo".into(),
        pf_type: PfType::Local,
        bind_port,
        dest_address: "127.0.0.1".into(),
        dest_port: echo_port,
        ..PortForward::blank()
    };
    let mut mgr = crate::forward::ForwardManager::new();
    let (ask, _) = asker(vec![]);
    mgr.start(&pf, target(port, PASS, None), ask, egui::Context::default());
    let end = Instant::now() + Duration::from_secs(10);
    while !mgr.is_up("pf-test") {
        let failed = mgr.poll();
        assert!(failed.is_empty(), "forward failed: {:?}", failed);
        assert!(Instant::now() < end, "forward never came up");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut s = std::net::TcpStream::connect(("127.0.0.1", bind_port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"ping through the tunnel").unwrap();
    let mut buf = [0u8; 64];
    let mut got = Vec::new();
    while got.len() < 23 {
        let n = s.read(&mut buf).unwrap();
        assert!(n > 0, "tunnel closed early");
        got.extend_from_slice(&buf[..n]);
    }
    assert_eq!(&got, b"ping through the tunnel");
    assert!(mgr.total_bytes() > 0, "traffic is counted");

    // The same echo service through a SOCKS5 (dynamic) forward.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let socks_port = free.local_addr().unwrap().port();
    drop(free);
    let socks = PortForward { id: "pf-socks".into(), pf_type: PfType::Dynamic, bind_port: socks_port, ..PortForward::blank() };
    let (ask, _) = asker(vec![]);
    mgr.start(&socks, target(port, PASS, None), ask, egui::Context::default());
    while !mgr.is_up("pf-socks") {
        let failed = mgr.poll();
        assert!(failed.is_empty(), "socks failed: {:?}", failed);
        assert!(Instant::now() < end + Duration::from_secs(10), "socks never came up");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut s = std::net::TcpStream::connect(("127.0.0.1", socks_port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(&[5, 1, 0]).unwrap();
    let mut hello = [0u8; 2];
    s.read_exact(&mut hello).unwrap();
    assert_eq!(hello, [5, 0]);
    let p = echo_port.to_be_bytes();
    s.write_all(&[5, 1, 0, 1, 127, 0, 0, 1, p[0], p[1]]).unwrap();
    let mut rep = [0u8; 10];
    s.read_exact(&mut rep).unwrap();
    assert_eq!(rep[1], 0, "SOCKS connect succeeded");
    s.write_all(b"socks").unwrap();
    let mut got = [0u8; 5];
    s.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"socks");
    mgr.stop_all();
}

#[test]
fn local_shell() {
    let shells = crate::term::local_shells();
    assert!(!shells.is_empty());
    let cmd = shells.iter().find(|s| s.0.contains("cmd")).map(|s| s.0.clone()).unwrap_or_else(|| shells[0].0.clone());
    let be = crate::term::spawn_local(&cmd, 80, 24, egui::Context::default()).expect("spawn local shell");
    be.send(crate::term::Cmd::Input(b"echo octerm-local-ok\r".to_vec()));
    // Feed the output through the emulator and send its replies back, as the terminal tab does.
    let mut parser = crate::term::new_parser(24, 80, 100);
    let mut out = String::new();
    wait_for(&be.rx, 15, |e| {
        if let crate::term::Event::Data(d) = e {
            parser.process(d);
            let r = std::mem::take(&mut parser.callbacks_mut().replies);
            if !r.is_empty() {
                be.send(crate::term::Cmd::Input(r));
            }
            out.push_str(&String::from_utf8_lossy(d));
        }
        out.matches("octerm-local-ok").count() >= 2
    });
    assert!(parser.screen().contents().contains("octerm-local-ok"), "the emulator shows the output");
    be.send(crate::term::Cmd::Input(b"exit\r".to_vec()));
    wait_for(&be.rx, 15, |e| matches!(e, crate::term::Event::Closed(_)));
}
