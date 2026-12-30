//! Application state and everything that is not drawing: persistence, the theme, answering
//! connection prompts, polling sessions and forwards, and the actions the views request.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

use crate::conn::{Answer, Ask, AskEnvelope, Asker, SecretKind, Target};
use crate::dialogs::{CmdPalette, Confirm, SnippetRun};
use crate::forward::ForwardManager;
use crate::hosts::{GroupEditor, HostEditor, SshImport};
use crate::icons::Icon;
use crate::model::*;
use crate::pages::{KeyDialog, KeyInstall, LogView, PfEditor, SnippetEditor};
use crate::sftpview::SftpTab;
use crate::store;
use crate::termview::TermTab;
use crate::theme::{self, Palette};
use crate::widgets::{Toast, ToastKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Hosts,
    Keychain,
    Forwards,
    Snippets,
    KnownHosts,
    History,
    Settings,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Hosts => "Servers",
            Page::Keychain => "Keys",
            Page::Forwards => "Tunnels",
            Page::Snippets => "Commands",
            Page::KnownHosts => "Fingerprints",
            Page::History => "History",
            Page::Settings => "Settings",
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Page::Hosts => Icon::Server,
            Page::Keychain => Icon::Key,
            Page::Forwards => Icon::Forward,
            Page::Snippets => Icon::Code,
            Page::KnownHosts => Icon::Shield,
            Page::History => Icon::History,
            Page::Settings => Icon::Settings,
        }
    }
}

pub enum TabKind {
    Term(Box<TermTab>),
    Sftp(Box<SftpTab>),
}

pub struct Tab {
    pub id: u64,
    pub kind: TabKind,
}

#[derive(Clone, Copy, PartialEq)]
pub enum TabState {
    Busy,
    Live,
    Down,
}

impl Tab {
    pub fn title(&self) -> String {
        match &self.kind {
            TabKind::Term(t) => t.title.clone(),
            TabKind::Sftp(s) => s.title.clone(),
        }
    }
    pub fn state(&self) -> TabState {
        match &self.kind {
            TabKind::Term(t) => t.state(),
            TabKind::Sftp(s) => s.state(),
        }
    }
    pub fn icon(&self) -> Icon {
        match &self.kind {
            TabKind::Term(t) if t.local.is_some() => Icon::Monitor,
            TabKind::Term(_) => Icon::Terminal,
            TabKind::Sftp(_) => Icon::Folder,
        }
    }
}

/// A question from a connection, waiting for the user.
pub struct PendingAsk {
    pub ask: Ask,
    pub reply: Option<tokio::sync::oneshot::Sender<Answer>>,
    pub input: String,
    pub remember: bool,
    /// For host keys: the key we had on file for this host, when it differs.
    pub previous: Option<String>,
}

pub enum Job {
    KeyGenerated(Result<SshKey, String>),
    KeyInstalled(Result<String, String>),
}

/// Things a view asks the app to do once drawing is over.
pub enum Act {
    Connect(String),
    ConnectTarget(Target),
    Sftp(String),
    SftpFromTab(u64),
    /// The file manager (server only) for a saved server, or for an open terminal's server.
    Files(String),
    FilesFromTab(u64),
    Local(String),
    ForceClose(u64),
    Reconnect(u64),
    Page(Page),
    Snippet { id: String, tab: Option<u64> },
    Send(u64, String),
    StartForward(String),
    StopForward(String),
    Toast(String, ToastKind),
}

/// Transient view state: searches, editors and dialogs.
#[derive(Default)]
pub struct View {
    pub host_search: String,
    pub group: Option<String>,
    pub host_editor: Option<HostEditor>,
    pub group_editor: Option<GroupEditor>,
    pub ssh_import: Option<SshImport>,
    pub key_dialog: Option<KeyDialog>,
    pub key_install: Option<KeyInstall>,
    pub snippet_editor: Option<SnippetEditor>,
    pub snippet_run: Option<SnippetRun>,
    pub pf_editor: Option<PfEditor>,
    pub confirm: Option<Confirm>,
    /// The open editor as it was when opened, to notice unsaved changes.
    pub edit_base: Option<(crate::dialogs::EditorKind, String)>,
    pub palette: Option<CmdPalette>,
    pub log_view: Option<LogView>,
    pub key_search: String,
    pub snippet_search: String,
    pub known_search: String,
    pub history_search: String,
    /// History page: 0 sessions on this computer, 1 the access log of every device.
    pub history_tab: usize,
    pub access_search: String,
    pub settings_section: usize,
    pub backup_secrets: bool,
}

/// Options from the command line.
#[derive(Default, Clone)]
pub struct Launch {
    pub shot: Option<String>,
    pub page: String,
    pub tab: String,
    pub light: bool,
    pub dialog: String,
}

pub struct Shot {
    pub path: String,
    pub requested: bool,
}

pub struct App {
    pub ctx: egui::Context,
    pub db: Db,
    pub dirty: bool,
    save_at: f64,
    save_failed: bool,
    pub pal: Palette,
    pub dark: bool,
    pub fade: Option<(Palette, Palette, f64)>,
    pub page: Page,
    pub tabs: Vec<Tab>,
    pub active: Option<u64>,
    pub next_tab: u64,
    pub ask_tx: Sender<AskEnvelope>,
    pub ask_rx: Receiver<AskEnvelope>,
    pub asks: VecDeque<PendingAsk>,
    pub forwards: ForwardManager,
    /// Port forward id → its access-log row while it is up.
    pub fwd_access: std::collections::HashMap<String, String>,
    pub toasts: Vec<Toast>,
    pub v: View,
    pub acts: Vec<Act>,
    pub jobs_tx: Sender<Job>,
    pub jobs_rx: Receiver<Job>,
    pub shot: Option<Shot>,
    pub demo: bool,
    pub frame: u64,
    pub started: Instant,
    pub font_name: String,
    pub term_bold: bool,
    pub shells: Vec<(String, String)>,
    pub sync: crate::syncview::SyncUi,
    pub updates: crate::updateview::Updates,
    pub lock: crate::lockview::LockUi,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: Launch) -> App {
        let ctx = cc.egui_ctx.clone();
        let demo = launch.shot.is_some();
        // With an app password nothing is read until it is typed (see `lockview`).
        // Sealed files without `lock.json`: hold everything, as when locked (see `lockview`).
        let missing = !demo && crate::lock::orphaned();
        let locked = !demo && (crate::lock::enabled() || missing);
        let mut lock = crate::lockview::LockUi::new(locked, missing);
        let mut db = if demo {
            crate::demo::db()
        } else if locked {
            crate::model::Db::default()
        } else {
            store::load().unwrap_or_else(|e| {
                lock.shown = true;
                lock.booting = true;
                lock.load_error = Some(e);
                Db::default()
            })
        };
        if launch.light {
            db.settings.theme = "light".into();
        }
        let font_name = db.settings.font_family.clone();
        let term_bold = theme::install_fonts(&ctx, &font_name);
        let dark = Self::want_dark(&ctx, &db.settings);
        let pal = if dark { Palette::dark() } else { Palette::light() };
        theme::apply(&ctx, &pal);
        let (ask_tx, ask_rx) = mpsc::channel();
        let (jobs_tx, jobs_rx) = mpsc::channel();
        let mut app = App {
            ctx: ctx.clone(),
            db,
            dirty: false,
            save_at: 0.0,
            save_failed: false,
            pal,
            dark,
            fade: None,
            page: Page::Hosts,
            tabs: Vec::new(),
            active: None,
            next_tab: 1,
            ask_tx,
            ask_rx,
            asks: VecDeque::new(),
            forwards: ForwardManager::new(),
            fwd_access: Default::default(),
            toasts: Vec::new(),
            v: View::default(),
            acts: Vec::new(),
            jobs_tx,
            jobs_rx,
            shot: launch.shot.clone().map(|path| Shot { path, requested: false }),
            demo,
            frame: 0,
            started: Instant::now(),
            font_name,
            term_bold,
            shells: crate::term::local_shells(),
            sync: crate::syncview::SyncUi::new(!demo && !lock.booting),
            updates: Default::default(),
            lock,
        };
        if demo {
            crate::demo::stage(&mut app, &launch);
            app.updates.demo(&launch.dialog, &mut app.db.settings);
        } else if !app.lock.booting {
            app.after_load();
        }
        app
    }

    /// Once the data is loaded (at start, or after the app password at start).
    pub fn after_load(&mut self) {
        // Transcripts left plain by a crash while the lock was on.
        crate::lock::seal_logs(&[]);
        if let Some(st) = self.sync.state.as_mut() {
            crate::access::set_device(&st.device_id, &st.device_name);
            if st.migrate_host_hashes(&self.db) {
                if let Err(e) = crate::sync::save_state(st) {
                    self.sync.error = format!("Could not save sync progress: {e}");
                }
            }
        }
        if crate::access::close_stale(&mut self.db) {
            self.mark_dirty();
        }
        let auto: Vec<String> = self.db.port_forwards.iter().filter(|p| p.auto_start).map(|p| p.id.clone()).collect();
        for id in auto {
            self.start_forward(&id);
        }
    }

    fn want_dark(ctx: &egui::Context, s: &Settings) -> bool {
        match s.theme.as_str() {
            "light" => false,
            "system" => ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(true),
            _ => true,
        }
    }

    pub fn asker(&self) -> Asker {
        Asker::new(self.ask_tx.clone(), self.ctx.clone())
    }

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        let born = self.ctx.input(|i| i.time);
        self.toasts.push(Toast { text: text.into(), kind, born });
    }

    pub fn mark_dirty(&mut self) {
        if !self.dirty {
            self.save_at = self.ctx.input(|i| i.time) + 0.8;
        }
        self.dirty = true;
    }

    pub fn save_now(&mut self) {
        if self.save_local() {
            self.sync_after_save(self.ctx.input(|i| i.time));
        }
    }

    pub(crate) fn save_local(&mut self) -> bool {
        if self.demo || self.lock.booting {
            self.dirty = false;
            return false;
        }
        if let Err(e) = store::save(&self.db) {
            if !self.save_failed {
                self.toast(format!("Could not save: {}. Retrying in 30 seconds.", e), ToastKind::Error);
            }
            self.save_failed = true;
            self.dirty = true;
            self.save_at = self.ctx.input(|i| i.time) + 30.0;
            self.ctx.request_repaint_after(std::time::Duration::from_secs(30));
            return false;
        }
        self.local_saved();
        true
    }

    pub(crate) fn local_saved(&mut self) {
        self.save_failed = false;
        self.dirty = false;
    }

    pub fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active.and_then(|id| self.tab_index(id))
    }

    fn push_tab(&mut self, kind: TabKind) -> u64 {
        let id = self.next_tab;
        self.next_tab += 1;
        self.tabs.push(Tab { id, kind });
        self.active = Some(id);
        id
    }

    // --- opening sessions ---------------------------------------------------------------

    pub fn connect_host(&mut self, host_id: &str) {
        let Some(h) = self.db.host(host_id).cloned() else { return };
        if h.address.trim().is_empty() {
            self.toast("This server has no address yet.", ToastKind::Error);
            return;
        }
        let t = Target::from_host(&self.db, &h);
        let tab = TermTab::ssh(t, Some(&h), &self.db.settings, self.asker(), &self.ctx);
        self.push_tab(TabKind::Term(Box::new(tab)));
        if let Some(hm) = self.db.hosts.iter_mut().find(|x| x.id == host_id) {
            hm.last_connected = now_ms();
        }
        self.mark_dirty();
    }

    pub fn connect_target(&mut self, t: Target) {
        let tab = TermTab::ssh(t, None, &self.db.settings, self.asker(), &self.ctx);
        self.push_tab(TabKind::Term(Box::new(tab)));
    }

    pub fn open_local(&mut self, shell: &str) {
        match TermTab::local(shell, &self.db.settings, &self.ctx) {
            Ok(tab) => {
                self.push_tab(TabKind::Term(Box::new(tab)));
            }
            Err(e) => self.toast(e, ToastKind::Error),
        }
    }

    pub fn open_sftp_target(&mut self, t: Target) {
        let tab = SftpTab::new(t, self.asker(), &self.ctx);
        self.push_tab(TabKind::Sftp(Box::new(tab)));
    }

    pub fn open_files_target(&mut self, t: Target) {
        let mut tab = SftpTab::new(t, self.asker(), &self.ctx);
        tab.files = true;
        self.push_tab(TabKind::Sftp(Box::new(tab)));
    }

    pub fn open_files(&mut self, host_id: &str) {
        let Some(h) = self.db.host(host_id).cloned() else { return };
        let t = Target::from_host(&self.db, &h);
        self.open_files_target(t);
    }

    pub fn open_sftp(&mut self, host_id: &str) {
        let Some(h) = self.db.host(host_id).cloned() else { return };
        let t = Target::from_host(&self.db, &h);
        self.open_sftp_target(t);
    }

    pub fn close_tab(&mut self, id: u64) {
        let Some(i) = self.tab_index(id) else { return };
        let tab = self.tabs.remove(i);
        match tab.kind {
            TabKind::Term(mut t) => {
                t.finish_log(&mut self.db, "closed");
                self.mark_dirty();
            }
            TabKind::Sftp(mut s) => {
                if s.finish_access(&mut self.db) {
                    self.mark_dirty();
                }
            }
        }
        if self.active == Some(id) {
            self.active = if self.tabs.is_empty() { None } else { Some(self.tabs[i.min(self.tabs.len() - 1)].id) };
        }
    }

    pub fn request_close(&mut self, id: u64) {
        if let Some(i) = self.tab_index(id) {
            if let TabKind::Sftp(s) = &mut self.tabs[i].kind {
                if s.editor.as_mut().is_some_and(|ed| ed.guard_close()) {
                    self.active = Some(id);
                    return;
                }
            }
        }
        let live = self.tab_index(id).map(|i| self.tabs[i].state() == TabState::Live).unwrap_or(false);
        let is_term = self.tab_index(id).map(|i| matches!(self.tabs[i].kind, TabKind::Term(_))).unwrap_or(false);
        if live && is_term && self.db.settings.confirm_close {
            let title = self.tab_index(id).map(|i| self.tabs[i].title()).unwrap_or_default();
            self.v.confirm = Some(Confirm::new(
                "Close this session?",
                &format!("The connection to {} is still open and will be ended.", title),
                "Close session",
                crate::dialogs::ConfirmAction::CloseTab(id),
            ));
        } else {
            self.close_tab(id);
        }
    }

    // --- forwards -----------------------------------------------------------------------

    pub fn start_forward(&mut self, id: &str) {
        let Some(pf) = self.db.port_forwards.iter().find(|p| p.id == id).cloned() else { return };
        let Some(h) = self.db.host(&pf.host_id).cloned() else {
            self.toast(format!("{}: choose a server first.", pf.label), ToastKind::Error);
            return;
        };
        let t = Target::from_host(&self.db, &h);
        self.forwards.start(&pf, t, self.asker(), self.ctx.clone());
        if let Some(p) = self.db.port_forwards.iter_mut().find(|p| p.id == id) {
            p.status = "starting".into();
        }
        self.mark_dirty();
    }

    pub fn stop_forward(&mut self, id: &str) {
        self.forwards.stop(id);
        if let Some(a) = self.fwd_access.remove(id) {
            crate::access::end(&mut self.db, &a);
            self.mark_dirty();
        }
        if let Some(p) = self.db.port_forwards.iter_mut().find(|p| p.id == id) {
            p.status = "stopped".into();
        }
    }

    // --- every frame ----------------------------------------------------------------------

    pub fn logic(&mut self, ctx: &egui::Context) {
        self.frame = self.frame.wrapping_add(1);
        let now = ctx.input(|i| i.time);

        // Theme: follow the setting (and the system), cross-fading between palettes.
        let dark = Self::want_dark(ctx, &self.db.settings);
        if dark != self.dark {
            self.dark = dark;
            let to = if dark { Palette::dark() } else { Palette::light() };
            self.fade = Some((self.pal.clone(), to, now));
        }
        if let Some((from, to, t0)) = self.fade.clone() {
            let t = (((now - t0) as f32) / 0.28).clamp(0.0, 1.0);
            let e = crate::motion::ease_out(t);
            self.pal = Palette::blend(&from, &to, e);
            theme::apply(ctx, &self.pal);
            if t >= 1.0 {
                self.fade = None;
            } else {
                ctx.request_repaint();
            }
        }
        if self.font_name != self.db.settings.font_family {
            self.font_name = self.db.settings.font_family.clone();
            self.term_bold = theme::install_fonts(ctx, &self.font_name);
        }

        self.lock_tick(ctx, now);
        self.poll_asks();
        self.poll_tabs();
        self.poll_jobs();
        for (id, err) in self.forwards.poll() {
            let label = self.db.port_forwards.iter().find(|p| p.id == id).map(|p| p.label.clone()).unwrap_or_default();
            if let Some(p) = self.db.port_forwards.iter_mut().find(|p| p.id == id) {
                p.status = "failed".into();
            }
            if let Some(a) = self.fwd_access.remove(&id) {
                crate::access::end(&mut self.db, &a);
                self.mark_dirty();
            }
            self.toast(format!("{}: {}", if label.is_empty() { "Forward" } else { &label }, err), ToastKind::Error);
        }
        let mut up = Vec::new();
        for p in self.db.port_forwards.iter_mut() {
            if self.forwards.is_up(&p.id) && p.status != "running" {
                p.status = "running".into();
                up.push((p.id.clone(), p.host_id.clone()));
            }
        }
        for (id, host_id) in up {
            let link = self.forwards.running.get(&id).and_then(|r| r.link.clone()).unwrap_or_default();
            if let (Some(h), false) = (self.db.host(&host_id).cloned(), self.fwd_access.contains_key(&id) || self.demo) {
                let t = Target::from_host(&self.db, &h);
                if let Some(a) = crate::access::begin(&mut self.db, &t, "tunnel", &link) {
                    self.fwd_access.insert(id, a);
                    self.mark_dirty();
                }
            }
        }
        if !self.forwards.running.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }

        if self.dirty && now >= self.save_at {
            self.save_now();
        }
        if self.dirty {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((self.save_at - now).max(0.0)));
        }
        self.sync_tick(ctx, now);
        self.screenshot(ctx);
    }

    fn poll_asks(&mut self) {
        while let Ok(env) = self.ask_rx.try_recv() {
            let AskEnvelope { ask, reply } = env;
            match &ask {
                Ask::HostKey { host, port, key_type, key_b64, fingerprint } => {
                    let same_type = self.db.known_hosts.iter().find(|k| k.host.eq_ignore_ascii_case(host) && k.port == *port && k.key_type == *key_type);
                    match same_type {
                        Some(k) if k.key_base64 == *key_b64 || k.fingerprint == *fingerprint => {
                            let _ = reply.send(Answer::Yes);
                        }
                        Some(k) => {
                            let prev = k.fingerprint.clone();
                            self.asks.push_back(PendingAsk { ask, reply: Some(reply), input: String::new(), remember: true, previous: Some(prev) });
                        }
                        None => {
                            self.asks.push_back(PendingAsk { ask, reply: Some(reply), input: String::new(), remember: true, previous: None });
                        }
                    }
                }
                Ask::Secret { kind, .. } => {
                    let input = if *kind == SecretKind::Username { self.db.settings.default_username.clone() } else { String::new() };
                    self.asks.push_back(PendingAsk { ask, reply: Some(reply), input, remember: false, previous: None });
                }
            }
        }
        // Drop questions whose connection has gone away.
        self.asks.retain(|a| a.reply.as_ref().map(|r| !r.is_closed()).unwrap_or(false));
    }

    /// Answer the front question.
    pub fn answer(&mut self, answer: Answer, trust: bool) {
        let Some(mut a) = self.asks.pop_front() else { return };
        if let (Ask::HostKey { host, port, key_type, key_b64, fingerprint }, Answer::Yes, true) = (&a.ask, &answer, trust) {
            self.db.known_hosts.retain(|k| !(k.host.eq_ignore_ascii_case(host) && k.port == *port && k.key_type == *key_type));
            self.db.known_hosts.push(KnownHost {
                id: new_id("kh"),
                host: host.clone(),
                port: *port,
                key_type: key_type.clone(),
                key_base64: key_b64.clone(),
                fingerprint: fingerprint.clone(),
                added: now_ms(),
            });
            self.mark_dirty();
        }
        if let Some(r) = a.reply.take() {
            let _ = r.send(answer);
        }
    }

    fn poll_tabs(&mut self) {
        let mut dirty = false;
        let mut notes = Vec::new();
        for t in self.tabs.iter_mut() {
            match &mut t.kind {
                TabKind::Term(term) => {
                    dirty |= term.poll(&mut self.db, &mut notes);
                }
                TabKind::Sftp(s) => {
                    dirty |= s.poll(&mut self.db, &mut notes);
                }
            }
        }
        for (text, kind) in notes {
            self.toast(text, kind);
        }
        if dirty {
            self.mark_dirty();
        }
    }

    fn poll_jobs(&mut self) {
        while let Ok(job) = self.jobs_rx.try_recv() {
            match job {
                Job::KeyGenerated(Ok(k)) => {
                    let label = k.label.clone();
                    self.db.keys.push(k);
                    self.mark_dirty();
                    self.v.key_dialog = None;
                    self.toast(format!("Key \"{}\" created.", label), ToastKind::Success);
                }
                Job::KeyGenerated(Err(e)) => {
                    if let Some(d) = self.v.key_dialog.as_mut() {
                        d.busy = false;
                        d.error = e;
                    }
                }
                Job::KeyInstalled(r) => {
                    if let Some(d) = self.v.key_install.as_mut() {
                        d.busy = false;
                    }
                    match r {
                        Ok(m) => {
                            self.v.key_install = None;
                            self.toast(m, ToastKind::Success);
                        }
                        Err(e) => {
                            if let Some(d) = self.v.key_install.as_mut() {
                                d.error = e;
                            } else {
                                self.toast(e, ToastKind::Error);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn run_acts(&mut self) {
        let acts = std::mem::take(&mut self.acts);
        for a in acts {
            match a {
                Act::Connect(id) => self.connect_host(&id),
                Act::ConnectTarget(t) => self.connect_target(t),
                Act::Sftp(id) => self.open_sftp(&id),
                Act::Files(id) => self.open_files(&id),
                Act::FilesFromTab(id) => {
                    let t = self.tab_index(id).and_then(|i| match &self.tabs[i].kind {
                        TabKind::Term(t) => t.target.clone(),
                        _ => None,
                    });
                    if let Some(t) = t {
                        self.open_files_target(t);
                    }
                }
                Act::SftpFromTab(id) => {
                    let t = self.tab_index(id).and_then(|i| match &self.tabs[i].kind {
                        TabKind::Term(t) => t.target.clone(),
                        _ => None,
                    });
                    if let Some(t) = t {
                        self.open_sftp_target(t);
                    }
                }
                Act::Local(shell) => self.open_local(&shell),
                Act::ForceClose(id) => self.close_tab(id),
                Act::Reconnect(id) => {
                    let asker = self.asker();
                    if let Some(i) = self.tab_index(id) {
                        match &mut self.tabs[i].kind {
                            TabKind::Term(t) => {
                                t.finish_log(&mut self.db, "reconnect");
                                t.reconnect(&self.db, asker, &self.ctx);
                            }
                            TabKind::Sftp(s) => s.reconnect(asker, &self.ctx),
                        }
                    }
                }
                Act::Page(p) => {
                    self.page = p;
                    self.active = None;
                }
                Act::Snippet { id, tab } => self.run_snippet(&id, tab),
                Act::Send(tab, text) => {
                    if let Some(i) = self.tab_index(tab) {
                        if let TabKind::Term(t) = &mut self.tabs[i].kind {
                            t.send_text(&text);
                        }
                    }
                }
                Act::StartForward(id) => self.start_forward(&id),
                Act::StopForward(id) => self.stop_forward(&id),
                Act::Toast(t, k) => self.toast(t, k),
            }
        }
    }

    /// Run a snippet in a terminal (the given one, else the active one, else ask for one).
    pub fn run_snippet(&mut self, id: &str, tab: Option<u64>) {
        let Some(sn) = self.db.snippets.iter().find(|s| s.id == id).cloned() else { return };
        let terms: Vec<u64> = self.tabs.iter().filter(|t| matches!(t.kind, TabKind::Term(_)) && t.state() == TabState::Live).map(|t| t.id).collect();
        let target = tab.or(self.active.filter(|a| terms.contains(a)));
        if !sn.variables().is_empty() || target.is_none() {
            if terms.is_empty() {
                self.toast("Open a session first: commands run in a terminal.", ToastKind::Info);
                return;
            }
            self.v.snippet_run = Some(SnippetRun::new(&sn, target.into_iter().collect()));
            return;
        }
        let text = sn.render(&[]);
        if let Some(t) = target {
            self.acts.push(Act::Send(t, text));
            self.active = Some(t);
            self.run_acts();
        }
    }

    // --- screenshot mode ------------------------------------------------------------------

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.shot.as_mut() else { return };
        ctx.request_repaint();
        let inner = ctx.input(|i| i.viewport().inner_rect);
        let big = inner.map(|r| r.width() >= 900.0 && r.height() >= 500.0).unwrap_or(false);
        let overdue = self.started.elapsed().as_secs() >= 25;
        if !big && !overdue && self.frame % 20 == 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1360.0, 840.0)));
        }
        if !shot.requested && (overdue || (self.frame >= 90 && self.started.elapsed().as_millis() >= 1800 && big)) {
            shot.requested = true;
            let path = shot.path.clone();
            ctx.request_screenshot(move |img: Arc<egui::ColorImage>| {
                if let Err(e) = save_png(&path, &img) {
                    eprintln!("screenshot: {}", e);
                }
                std::process::exit(0);
            });
        }
    }
}

pub fn save_png(path: &str, img: &egui::ColorImage) -> Result<(), String> {
    let (w, h) = (img.width(), img.height());
    let mut rgba: Vec<u8> = Vec::with_capacity(w * h * 4);
    for p in img.pixels() {
        rgba.extend_from_slice(&p.to_srgba_unmultiplied());
    }
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
    Ok(())
}
