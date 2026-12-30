//! Terminal sessions: an SSH shell (russh, on the shared runtime) or a local shell (a pseudo
//! console through portable-pty). Both talk to the UI with the same two channels: `Cmd` in,
//! `Event` out. The VT parser lives in the UI thread (`TermState`).

use std::io::{Read, Write};
use std::num::NonZeroU16;

use crate::conn::{self, Asker, Target};

pub enum Cmd {
    Input(Vec<u8>),
    Resize(u16, u16),
    Close,
}

pub enum Event {
    Status(String),
    /// Credentials typed during login: (password, remember), (key id, passphrase, remember).
    Authenticated { password: Option<(String, bool)>, passphrase: Option<(String, String, bool)>, link: conn::Link },
    Connected,
    Os(String),
    Data(Vec<u8>),
    Closed(String),
    Failed(String),
}

enum CmdTx {
    Tokio(tokio::sync::mpsc::UnboundedSender<Cmd>, tokio::sync::watch::Sender<bool>),
    Std(std::sync::mpsc::Sender<Cmd>),
}

pub struct Backend {
    tx: CmdTx,
    pub rx: std::sync::mpsc::Receiver<Event>,
}

impl Backend {
    pub fn send(&self, c: Cmd) {
        match &self.tx {
            CmdTx::Tokio(t, cancel) => {
                if matches!(c, Cmd::Close) {
                    let _ = cancel.send(true);
                }
                let _ = t.send(c);
            }
            CmdTx::Std(t) => {
                let _ = t.send(c);
            }
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.send(Cmd::Close);
    }
}

pub struct SshOpts {
    pub cols: u16,
    pub rows: u16,
    pub term: String,
    pub env: Vec<(String, String)>,
    pub startup: String,
    pub detect_os: bool,
}

pub fn spawn_ssh(t: Target, asker: Asker, o: SshOpts, ctx: egui::Context) -> Backend {
    let (ctx_tx, mut crx) = tokio::sync::mpsc::unbounded_channel::<Cmd>();
    // Cancel setup independently of resize/input commands queued for the live shell.
    let (cancel, mut cancelled) = tokio::sync::watch::channel(false);
    let (etx, erx) = std::sync::mpsc::channel::<Event>();
    conn::runtime().spawn(async move {
        let send = |e: Event| {
            let _ = etx.send(e);
            ctx.request_repaint();
        };
        let ptx = etx.clone();
        let pctx = ctx.clone();
        let progress = move |s: String| {
            let _ = ptx.send(Event::Status(s));
            pctx.request_repaint();
        };
        let connected = tokio::select! {
            biased;
            _ = cancelled.changed() => return,
            result = conn::connect(&t, &asker, None, &progress) => result,
        };
        let sess = match connected {
            Ok(s) => s,
            Err(e) => return send(Event::Failed(e)),
        };
        send(Event::Authenticated { password: sess.typed_password.clone(), passphrase: sess.typed_passphrase.clone(), link: sess.link.clone() });
        progress("Starting the shell…".into());
        let opened = tokio::select! {
            biased;
            _ = cancelled.changed() => return,
            result = sess.handle.channel_open_session() => result,
        };
        let ch = match opened {
            Ok(c) => c,
            Err(e) => return send(Event::Failed(format!("The server refused a session: {}", e))),
        };
        if t.agent_forwarding {
            let _ = ch.agent_forward(false).await;
        }
        for (k, v) in &o.env {
            if !k.trim().is_empty() {
                let _ = ch.set_env(false, k.trim(), v.as_str()).await;
            }
        }
        let term = if o.term.is_empty() { "xterm-256color".to_string() } else { o.term.clone() };
        if let Err(e) = ch.request_pty(false, &term, o.cols as u32, o.rows as u32, 0, 0, &[]).await {
            return send(Event::Failed(format!("The server refused a terminal: {}", e)));
        }
        let shell = tokio::select! {
            biased;
            _ = cancelled.changed() => return,
            result = ch.request_shell(false) => result,
        };
        if let Err(e) = shell {
            return send(Event::Failed(format!("The server refused a shell: {}", e)));
        }
        if *cancelled.borrow() {
            return;
        }
        send(Event::Connected);
        let (mut rd, wr) = ch.split();
        if !o.startup.trim().is_empty() {
            tokio::select! {
                biased;
                _ = cancelled.changed() => return,
                _ = wr.data_bytes(format!("{}\r", o.startup.trim()).into_bytes()) => {}
            }
        }
        let detect = o.detect_os;
        let os_fut = async {
            if detect {
                tokio::time::timeout(std::time::Duration::from_secs(8), conn::detect_os(&sess.handle)).await.ok().flatten()
            } else {
                None
            }
        };
        tokio::pin!(os_fut);
        let mut os_done = !detect;
        let mut by_user = false;
        let mut exit: Option<u32> = None;
        loop {
            tokio::select! {
                m = rd.wait() => match m {
                    Some(russh::ChannelMsg::Data { data }) => send(Event::Data(data.to_vec())),
                    Some(russh::ChannelMsg::ExtendedData { data, .. }) => send(Event::Data(data.to_vec())),
                    Some(russh::ChannelMsg::ExitStatus { exit_status }) => exit = Some(exit_status),
                    Some(russh::ChannelMsg::Close) | None => break,
                    _ => {}
                },
                c = crx.recv() => match c {
                    Some(Cmd::Input(b)) => {
                        if wr.data_bytes(b).await.is_err() {
                            break;
                        }
                    }
                    Some(Cmd::Resize(c, r)) => {
                        let _ = wr.window_change(c as u32, r as u32, 0, 0).await;
                    }
                    Some(Cmd::Close) | None => {
                        by_user = true;
                        let _ = wr.close().await;
                        break;
                    }
                },
                os = &mut os_fut, if !os_done => {
                    os_done = true;
                    if let Some(os) = os {
                        send(Event::Os(os));
                    }
                }
            }
        }
        sess.close().await;
        let why = if by_user {
            "Disconnected".to_string()
        } else {
            match exit {
                Some(0) | None => "Session ended".to_string(),
                Some(c) => format!("Session ended (exit code {})", c),
            }
        };
        send(Event::Closed(why));
    });
    Backend { tx: CmdTx::Tokio(ctx_tx, cancel), rx: erx }
}

/// Shells that can be offered on this machine: (id, label).
pub fn local_shells() -> Vec<(String, String)> {
    let mut v = Vec::new();
    #[cfg(windows)]
    {
        v.push(("powershell".to_string(), "Windows PowerShell".to_string()));
        if which("pwsh.exe").is_some() {
            v.push(("pwsh".to_string(), "PowerShell 7".to_string()));
        }
        v.push(("cmd".to_string(), "Command Prompt".to_string()));
        if which("wsl.exe").is_some() {
            v.push(("wsl".to_string(), "WSL".to_string()));
        }
        if git_bash().is_some() {
            v.push(("bash".to_string(), "Git Bash".to_string()));
        }
    }
    #[cfg(not(windows))]
    {
        v.push(("default".to_string(), "Login shell".to_string()));
    }
    v
}

#[cfg(windows)]
fn which(exe: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe)).find(|p| p.exists())
}

#[cfg(windows)]
fn git_bash() -> Option<std::path::PathBuf> {
    for base in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
        if let Some(b) = std::env::var_os(base) {
            for rel in ["Git\\bin\\bash.exe", "Programs\\Git\\bin\\bash.exe"] {
                let p = std::path::Path::new(&b).join(rel);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    None
}

pub fn shell_label(id: &str) -> String {
    local_shells().into_iter().find(|(i, _)| i == id).map(|(_, l)| l).unwrap_or_else(|| "Local shell".into())
}

pub fn spawn_local(shell: &str, cols: u16, rows: u16, ctx: egui::Context) -> Result<Backend, String> {
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    let sys = native_pty_system();
    let size = PtySize { rows, cols, pixel_width: 0, pixel_height: 0 };
    let pair = sys.openpty(size).map_err(|e| format!("Cannot open a console: {}", e))?;
    #[cfg(windows)]
    let mut cmd = match shell {
        "pwsh" => {
            let mut c = CommandBuilder::new("pwsh.exe");
            c.arg("-NoLogo");
            c
        }
        "cmd" => CommandBuilder::new("cmd.exe"),
        "wsl" => CommandBuilder::new("wsl.exe"),
        "bash" => {
            let mut c = CommandBuilder::new(git_bash().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "bash.exe".into()));
            c.args(["--login", "-i"]);
            c
        }
        _ => {
            let mut c = CommandBuilder::new("powershell.exe");
            c.arg("-NoLogo");
            c
        }
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let _ = shell;
        let sh = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let mut c = CommandBuilder::new(sh);
        c.arg("-l");
        c
    };
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        cmd.cwd(home);
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("Cannot start the shell: {}", e))?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let master = pair.master;
    let (etx, erx) = std::sync::mpsc::channel::<Event>();
    let (ctx_tx, crx) = std::sync::mpsc::channel::<Cmd>();
    let _ = etx.send(Event::Connected);
    let rctx = ctx.clone();
    let retx = etx.clone();
    std::thread::Builder::new()
        .name("octerm-pty-read".into())
        .spawn(move || {
            let mut buf = [0u8; 16384];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let _ = retx.send(Event::Data(buf[..n].to_vec()));
                        rctx.request_repaint();
                    }
                }
            }
            // Only reached on Unix-like PTYs (ConPTY keeps the pipe open): the waiter below
            // reports the exit.
        })
        .map_err(|e| e.to_string())?;
    // ConPTY does not close its output when the shell exits, so watch the process itself.
    let mut killer = child.clone_killer();
    let (wtx, wctx, close_tx) = (etx.clone(), ctx.clone(), ctx_tx.clone());
    std::thread::Builder::new()
        .name("octerm-pty-wait".into())
        .spawn(move || {
            let why = match child.wait() {
                Ok(st) if st.success() => "Shell exited".to_string(),
                Ok(st) => format!("Shell exited (exit code {})", st.exit_code()),
                Err(e) => format!("Shell ended: {}", e),
            };
            // Give the last output a moment to arrive before the tab is marked as ended.
            std::thread::sleep(std::time::Duration::from_millis(120));
            let _ = wtx.send(Event::Closed(why));
            let _ = close_tx.send(Cmd::Close);
            wctx.request_repaint();
        })
        .map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("octerm-pty-write".into())
        .spawn(move || {
            while let Ok(c) = crx.recv() {
                match c {
                    Cmd::Input(b) => {
                        if writer.write_all(&b).and_then(|_| writer.flush()).is_err() {
                            break;
                        }
                    }
                    Cmd::Resize(c, r) => {
                        let _ = master.resize(PtySize { rows: r, cols: c, pixel_width: 0, pixel_height: 0 });
                    }
                    Cmd::Close => break,
                }
            }
            let _ = killer.kill();
            drop(master);
        })
        .map_err(|e| e.to_string())?;
    Ok(Backend { tx: CmdTx::Std(ctx_tx), rx: erx })
}

// --- the emulator side ------------------------------------------------------------------

#[derive(Default)]
pub struct Cb {
    pub bells: u32,
    pub title: Option<String>,
    /// Answers to terminal queries (cursor position, device attributes), to send back to
    /// the program. Windows ConPTY waits for the cursor report before it shows anything.
    pub replies: Vec<u8>,
}

impl vt100::Callbacks for Cb {
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.bells = self.bells.wrapping_add(1);
    }
    fn visual_bell(&mut self, _: &mut vt100::Screen) {
        self.bells = self.bells.wrapping_add(1);
    }
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = Some(String::from_utf8_lossy(title).into_owned());
    }
    fn unhandled_csi(&mut self, screen: &mut vt100::Screen, i1: Option<u8>, _i2: Option<u8>, params: &[&[u16]], c: char) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (i1, c) {
            // DSR: status report and cursor position report.
            (None, 'n') if first == 5 => self.replies.extend_from_slice(b"\x1b[0n"),
            (prefix @ (None | Some(b'?')), 'n') if first == 6 => {
                let (row, col) = screen.cursor_position();
                // Pending wrap is an internal position one past the last visible column.
                let col = col.min(screen.size().1.get() - 1) + 1;
                let private = if prefix.is_some() { "?" } else { "" };
                self.replies.extend_from_slice(format!("\x1b[{private}{};{col}R", row + 1).as_bytes());
            }
            // Primary device attributes: a VT220-class terminal with ANSI colour.
            (None, 'c') if first == 0 => self.replies.extend_from_slice(b"\x1b[?62;22c"),
            // Secondary device attributes.
            (Some(b'>'), 'c') if first == 0 => self.replies.extend_from_slice(b"\x1b[>1;10;0c"),
            _ => {}
        }
    }
}

pub type Parser = vt100::Parser<Cb>;

#[test]
fn cursor_reports_stay_inside_the_margin_without_forcing_wrap() {
    for text in ["12345678", "123456👩🏽‍💻", "123456🇮🇩"] {
        let mut parser = new_parser(2, 8, 0);
        parser.process(text.as_bytes());
        parser.process(b"\x1b[6n\x1b[?6nX\x1b[6n");
        assert_eq!(parser.callbacks().replies, b"\x1b[1;8R\x1b[?1;8R\x1b[2;2R");
        assert_eq!(parser.screen().cell(1, 0).unwrap().contents(), "X");
    }
}

pub fn new_parser(rows: u16, cols: u16, scrollback: usize) -> Parser {
    vt100::Parser::new_with_callbacks(
        NonZeroU16::new(rows.max(2)).unwrap_or(NonZeroU16::MIN),
        NonZeroU16::new(cols.max(8)).unwrap_or(NonZeroU16::MIN),
        scrollback,
        Cb::default(),
    )
}

/// Bytes for a key press, xterm style. `app_cursor` selects SS3 arrows (DECCKM).
pub fn encode_key(key: egui::Key, m: egui::Modifiers, app_cursor: bool, alt_is_meta: bool) -> Vec<u8> {
    use egui::Key as K;
    // xterm modifier parameter: 1 + shift + 2*alt + 4*ctrl.
    let modp = 1 + (m.shift as u8) + 2 * (m.alt as u8) + 4 * (m.ctrl as u8);
    let csi_mod = |final_: char| -> Vec<u8> {
        if modp > 1 {
            format!("\x1b[1;{}{}", modp, final_).into_bytes()
        } else if app_cursor {
            format!("\x1bO{}", final_).into_bytes()
        } else {
            format!("\x1b[{}", final_).into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if modp > 1 {
            format!("\x1b[{};{}~", n, modp).into_bytes()
        } else {
            format!("\x1b[{}~", n).into_bytes()
        }
    };
    let mut out = match key {
        K::Enter => vec![b'\r'],
        K::Backspace => {
            if m.ctrl {
                vec![0x08]
            } else {
                vec![0x7f]
            }
        }
        K::Tab => {
            if m.shift {
                b"\x1b[Z".to_vec()
            } else {
                vec![b'\t']
            }
        }
        K::Escape => vec![0x1b],
        K::ArrowUp => csi_mod('A'),
        K::ArrowDown => csi_mod('B'),
        K::ArrowRight => csi_mod('C'),
        K::ArrowLeft => csi_mod('D'),
        K::Home => csi_mod('H'),
        K::End => csi_mod('F'),
        K::Insert => tilde(2),
        K::Delete => tilde(3),
        K::PageUp => tilde(5),
        K::PageDown => tilde(6),
        K::F1 => b"\x1bOP".to_vec(),
        K::F2 => b"\x1bOQ".to_vec(),
        K::F3 => b"\x1bOR".to_vec(),
        K::F4 => b"\x1bOS".to_vec(),
        K::F5 => tilde(15),
        K::F6 => tilde(17),
        K::F7 => tilde(18),
        K::F8 => tilde(19),
        K::F9 => tilde(20),
        K::F10 => tilde(21),
        K::F11 => tilde(23),
        K::F12 => tilde(24),
        _ => {
            // Ctrl + letter / symbol → C0 control code. Text input arrives separately.
            if m.ctrl && !m.alt {
                let name = key.name();
                let b = if name.len() == 1 { name.as_bytes()[0].to_ascii_uppercase() } else { 0 };
                let code = match (key, b) {
                    (_, b'A'..=b'Z') => Some(b - b'A' + 1),
                    (K::Space, _) | (K::Num2, _) => Some(0),
                    (K::OpenBracket, _) | (K::Num3, _) => Some(0x1b),
                    (K::Backslash, _) | (K::Num4, _) => Some(0x1c),
                    (K::CloseBracket, _) | (K::Num5, _) => Some(0x1d),
                    (K::Num6, _) => Some(0x1e),
                    (K::Minus, _) | (K::Num7, _) | (K::Slash, _) => Some(0x1f),
                    (K::Num8, _) => Some(0x7f),
                    _ => None,
                };
                return code.map(|c| vec![c]).unwrap_or_default();
            }
            if m.alt && alt_is_meta && !m.ctrl {
                let name = key.name();
                if name.len() == 1 {
                    let c = if m.shift { name.to_ascii_uppercase() } else { name.to_ascii_lowercase() };
                    let mut v = vec![0x1b];
                    v.extend_from_slice(c.as_bytes());
                    return v;
                }
            }
            return Vec::new();
        }
    };
    if m.alt && alt_is_meta && matches!(key, K::Enter | K::Backspace | K::Escape) {
        out.insert(0, 0x1b);
    }
    out
}

/// Strip escape sequences and resolve carriage returns/backspaces: turns a raw session log
/// into readable text.
pub fn plain_text(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(s.len());
    let mut line: Vec<char> = Vec::new();
    let mut col = 0usize;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => match it.peek() {
                Some('[') => {
                    it.next();
                    while let Some(&n) = it.peek() {
                        it.next();
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    it.next();
                    while let Some(n) = it.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' {
                            if it.peek() == Some(&'\\') {
                                it.next();
                            }
                            break;
                        }
                    }
                }
                Some(_) => {
                    it.next();
                }
                None => {}
            },
            '\r' => col = 0,
            '\n' => {
                out.extend(line.iter());
                out.push('\n');
                line.clear();
                col = 0;
            }
            '\x08' => col = col.saturating_sub(1),
            '\x07' => {}
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => {
                if col < line.len() {
                    line[col] = c;
                } else {
                    line.push(c);
                }
                col += 1;
            }
        }
    }
    out.extend(line.iter());
    out
}
