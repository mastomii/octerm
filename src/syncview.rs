//! Cloud sync in the app: the background cycle, the Sync section of Settings, and the dialogs to
//! set it up, add a device, join from a device, restore with the recovery key and turn it off.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::Duration;

use egui::{vec2, Color32, Key, Rect, RichText, Sense, Ui};

use crate::app::App;
use crate::icons::{self, Icon};
use crate::sync::api::ApiError;
use crate::sync::cloudflare::SetupError;
use crate::sync::{self, crypto, pair, Device, SyncState};
use crate::theme::{self, Palette};
use crate::widgets::{self as w, ToastKind};

/// How often to sync when nothing happens here.
const EVERY: f64 = 60.0;
/// How long after a local change to push it.
const AFTER_CHANGE: f64 = 2.0;
const TOKEN_URL: &str = "https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key%22%3A%22workers_scripts%22%2C%22type%22%3A%22edit%22%7D%2C%7B%22key%22%3A%22d1%22%2C%22type%22%3A%22edit%22%7D%5D&name=Octerm%20sync";

pub enum Msg {
    Cycle(Result<sync::CycleOut, ApiError>),
    Vault(SyncState, bool),
    VaultError(String),
    Devices(Result<Vec<Device>, ApiError>),
    SetupStep(String),
    SetupDone(Result<(SyncState, [u8; 20]), SetupError>),
    JoinCheck(String),
    Joined(Result<SyncState, String>),
    PairCode(Result<String, String>),
    PairAsk { name: String, check: String },
    PairDone(Result<String, String>),
    Recovery(Result<[u8; 20], String>),
    Removed(Result<String, String>),
    MainSet(Result<String, String>),
    ServerVersion(i64),
    TokenRotated(String),
    Updated(Result<(), String>),
    ServerDeleted(Result<(), String>),
}

#[derive(PartialEq, Clone, Copy)]
pub enum JoinMode {
    Pair,
    Recover,
}

pub enum Dialog {
    Setup { token: String, name: String, busy: bool, step: String, error: String, existing: bool, confirm_wipe: bool },
    RecoveryKey { text: String, saved: bool },
    Join { mode: JoinMode, server: String, code: String, recovery: String, name: String, main: bool, busy: bool, check: String, error: String, cancel: Option<Sender<()>> },
    AddDevice { code: String, joined: Option<(String, String)>, error: String, done: String, decide: Option<Sender<bool>> },
    TurnOff,
    Vault { target: Option<String>, recovery: String, busy: bool, error: String },
    /// Make `to` the main device, confirmed with the recovery key.
    MakeMain { to: String, name: String, current: String, recovery: String, busy: bool, error: String },
    /// Put this app's worker on the sync server, keeping its data.
    UpdateServer { token: String, busy: bool, step: String, error: String },
    DeleteServer { token: String, confirm: String, busy: bool, step: String, error: String },
}

pub struct SyncUi {
    pub state: Option<SyncState>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub busy: bool,
    next_at: f64,
    pub error: String,
    pub devices: Vec<Device>,
    pub devices_loaded: bool,
    pub dialog: Option<Dialog>,
    pub renewing: bool,
    /// Items received and sent by the last cycle.
    pub last: (usize, usize),
    /// The worker version the sync server runs, once asked.
    pub server_version: Option<i64>,
}

impl SyncUi {
    pub fn new(enabled: bool) -> SyncUi {
        let (tx, rx) = mpsc::channel();
        SyncUi {
            state: if enabled { sync::load_state() } else { None },
            tx,
            rx,
            busy: false,
            next_at: 1.0,
            error: String::new(),
            devices: Vec::new(),
            devices_loaded: false,
            dialog: None,
            renewing: false,
            last: (0, 0),
            server_version: None,
        }
    }

    /// Sync soon.
    pub fn poke(&mut self, now: f64, after: f64) {
        self.next_at = self.next_at.min(now + after);
    }

    // A checkpoint must never describe changes that exist only in memory.
    fn checkpoint(&mut self, out: sync::CycleOut, local_saved: bool, save: impl FnOnce(&SyncState) -> Result<(), String>) -> Result<(), String> {
        if !local_saved {
            return Err("Waiting for local changes to be saved.".into());
        }
        let Some(st) = &self.state else { return Ok(()) };
        let next = SyncState { cursor: out.cursor, hashes: out.hashes, last_ok: crate::model::now_ms(), ..st.clone() };
        save(&next).map_err(|e| format!("Could not save sync progress: {}", e))?;
        self.state = Some(next);
        self.error.clear();
        self.last = (out.pulled, out.pushed);
        Ok(())
    }
}

#[test]
fn checkpoint_requires_both_writes() {
    let mut ui = SyncUi::new(false);
    ui.state = Some(SyncState { cursor: 1, ..Default::default() });
    let cycle = || sync::CycleOut { changes: vec![], cursor: 2, hashes: Default::default(), pulled: 1, pushed: 0, ip: String::new() };
    assert!(ui.checkpoint(cycle(), false, |_| panic!("attempted checkpoint after failed database save")).is_err());
    assert!(ui.checkpoint(cycle(), true, |_| Err("disk full".into())).is_err());
    let previous = ui.state.as_ref().unwrap();
    assert_eq!((previous.cursor, previous.last_ok, ui.last), (1, 0, (0, 0)));
    ui.checkpoint(cycle(), true, |_| Ok(())).unwrap();
    assert_eq!(ui.state.unwrap().cursor, 2);
    assert_eq!(ui.last, (1, 0));
}

fn spawn(ctx: &egui::Context, tx: &Sender<Msg>, f: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
    let ctx = ctx.clone();
    let tx = tx.clone();
    std::thread::spawn(move || {
        let send = |m: Msg| {
            let _ = tx.send(m);
            ctx.request_repaint();
        };
        f(&send);
    });
}

impl App {
    /// Every frame: collect results, start a cycle when one is due.
    pub fn sync_tick(&mut self, ctx: &egui::Context, now: f64) {
        while let Ok(m) = self.sync.rx.try_recv() {
            self.sync_msg(ctx, now, m);
        }
        if self.sync.state.is_none() || self.demo || self.dirty {
            return;
        }
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
            self.sync.poke(now, 0.5);
        }
        if !self.sync.busy && now >= self.sync.next_at {
            self.sync_start(ctx, now);
        }
        let wait = (self.sync.next_at - now).max(0.25);
        ctx.request_repaint_after(Duration::from_secs_f64(wait));
    }

    fn sync_start(&mut self, ctx: &egui::Context, now: f64) {
        let Some(st) = self.sync.state.as_mut() else { return };
        if let Err(e) = st.ensure_recipient(sync::save_state) {
            self.sync.error = e;
            self.sync.next_at = now + EVERY;
            return;
        }
        let mut st = st.clone();
        self.sync.busy = true;
        self.sync.next_at = now + EVERY;
        let local = sync::items(&self.db);
        spawn(ctx, &self.sync.tx, move |send| {
            let previous = st.epoch;
            let r = st.refresh_vault().and_then(|_| {
                if st.epoch != previous { send(Msg::Vault(st.clone(), false)); }
                sync::cycle(&st.worker(), &st.vault_key()?, &local, st.cursor, &st.hashes)
            });
            let ok = r.is_ok();
            send(Msg::Cycle(r));
            // Replace the device token now and then. The new one is used only once it is saved.
            if ok && st.token_due(crate::model::now_ms()) {
                if let Ok(Some(t)) = sync::rotate_token(&st.worker()) {
                    send(Msg::TokenRotated(t));
                }
            }
        });
    }

    /// After the local file was written: sync soon if anything that syncs changed.
    pub fn sync_after_save(&mut self, now: f64) {
        let Some(st) = self.sync.state.as_ref() else { return };
        let local = sync::items(&self.db);
        let changed = local.len() != st.hashes.len() || local.iter().any(|i| st.hashes.get(&format!("{}/{}", i.kind, i.id)) != Some(&i.hash));
        if changed {
            self.sync.poke(now, AFTER_CHANGE);
        }
    }

    fn sync_signed_out(&mut self, why: &str) {
        sync::forget_state();
        crate::access::set_device("", "");
        self.sync.state = None;
        self.sync.devices.clear();
        self.sync.devices_loaded = false;
        self.sync.error.clear();
        self.toast(why.to_string(), ToastKind::Error);
    }

    fn sync_turned_on(&mut self, ctx: &egui::Context, st: SyncState, now: f64) -> bool {
        // Access-log rows made here before sync have no device id yet: they are this device's.
        for a in self.db.access.iter_mut().filter(|a| a.device_id.is_empty()) {
            a.device_id = st.device_id.clone();
            a.device_name = st.device_name.clone();
        }
        // Even a fresh installation needs a database before it has a sync snapshot.
        if let Err(e) = crate::store::save(&self.db).and_then(|_| sync::save_state(&st)) {
            self.toast(format!("Could not enable sync: {}", e), ToastKind::Error);
            return false;
        }
        crate::access::set_device(&st.device_id, &st.device_name);
        self.sync.state = Some(st);
        self.sync.error.clear();
        self.sync.devices_loaded = false;
        self.sync.next_at = now;
        self.sync_load_devices(ctx);
        true
    }

    fn sync_msg(&mut self, ctx: &egui::Context, now: f64, m: Msg) {
        match m {
            Msg::Vault(next, manual) => {
                let Some(st) = self.sync.state.as_mut() else { return };
                if st.device_id != next.device_id || st.epoch > next.epoch { return; }
                st.epoch = next.epoch;
                st.key = next.key;
                if manual {
                    self.sync.busy = false;
                    self.sync.dialog = None;
                    self.sync.next_at = now;
                    self.sync.devices_loaded = false;
                    self.sync.error.clear();
                }
                if let Err(e) = sync::save_state(st) { self.toast(e, ToastKind::Error); }
                else if manual { self.toast("Vault key updated.", ToastKind::Success); }
            }
            Msg::VaultError(e) => {
                self.sync.busy = false;
                self.sync.devices_loaded = false;
                if let Some(Dialog::Vault { busy, error, .. }) = self.sync.dialog.as_mut() {
                    *busy = false;
                    *error = e;
                } else { self.toast(e, ToastKind::Error); }
            }
            Msg::Cycle(r) => {
                self.sync.busy = false;
                match r {
                    Ok(out) => {
                        if self.sync.state.is_none() {
                            return;
                        }
                        let n = sync::apply(&mut self.db, &out.changes);
                        if crate::access::set_public_ip(&mut self.db, &out.ip) || n > 0 {
                            self.mark_dirty();
                        }
                        let changed = self.dirty;
                        let saved = !changed || self.save_local();
                        if let Err(e) = self.sync.checkpoint(out, saved, sync::save_state) {
                            self.sync.error = e;
                            self.sync.next_at = now + 30.0;
                        } else if changed {
                            self.sync_after_save(now);
                        }
                    }
                    Err(ApiError::Unauthorized(_)) => self.sync_signed_out("This computer was removed from sync. Your data here is kept."),
                    Err(ApiError::Gone(_)) => self.sync_signed_out("The sync server was deleted from Cloudflare. Sync is off on this computer; your data here is kept."),
                    Err(ApiError::Other(e)) => {
                        self.sync.error = e;
                        self.sync.next_at = now + 30.0;
                    }
                }
            }
            Msg::Devices(r) => match r {
                Ok(d) => {
                    self.sync.devices = d;
                    self.sync.devices_loaded = true;
                }
                Err(ApiError::Unauthorized(_)) => self.sync_signed_out("This computer was removed from sync. Your data here is kept."),
                Err(ApiError::Gone(_)) => self.sync_signed_out("The sync server was deleted from Cloudflare. Sync is off on this computer; your data here is kept."),
                Err(ApiError::Other(e)) => {
                    self.sync.devices_loaded = true;
                    self.sync.error = e;
                }
            },
            Msg::SetupStep(s) => {
                if let Some(Dialog::Setup { step, .. } | Dialog::UpdateServer { step, .. } | Dialog::DeleteServer { step, .. }) = self.sync.dialog.as_mut() {
                    *step = s;
                }
            }
            Msg::ServerVersion(v) => self.sync.server_version = Some(v),
            Msg::TokenRotated(t) => {
                if let Some(st) = self.sync.state.as_ref() {
                    let next = st.with_token(&t, crate::model::now_ms());
                    // Until it is saved the old token stays in use, and it keeps working.
                    if sync::save_state(&next).is_ok() {
                        self.sync.state = Some(next);
                    }
                }
            }
            Msg::ServerDeleted(r) => match r {
                Ok(()) => {
                    self.sync.dialog = None;
                    sync::forget_state();
                    crate::access::set_device("", "");
                    self.sync.state = None;
                    self.sync.devices.clear();
                    self.sync.devices_loaded = false;
                    self.sync.error.clear();
                    self.toast("The sync server was deleted. Your data on each device is kept.", ToastKind::Info);
                }
                Err(e) => {
                    if let Some(Dialog::DeleteServer { busy, step, error, .. }) = self.sync.dialog.as_mut() {
                        *busy = false;
                        step.clear();
                        *error = e;
                    }
                }
            },
            Msg::Updated(r) => match r {
                Ok(()) => {
                    self.sync.server_version = Some(sync::cloudflare::bundled_version());
                    self.sync.dialog = None;
                    self.sync.error.clear();
                    self.toast("Sync server updated. Your synced data was kept.", ToastKind::Success);
                    self.sync_load_devices(ctx);
                }
                Err(e) => {
                    if let Some(Dialog::UpdateServer { busy, step, error, .. }) = self.sync.dialog.as_mut() {
                        *busy = false;
                        step.clear();
                        *error = e;
                    }
                }
            },
            Msg::SetupDone(r) => match r {
                Ok((st, recovery)) => {
                    self.sync_turned_on(ctx, st, now);
                    self.sync.dialog = Some(Dialog::RecoveryKey { text: crypto::recovery_text(&recovery), saved: false });
                }
                Err(e) => {
                    if let Some(Dialog::Setup { busy, error, existing, step, confirm_wipe, .. }) = self.sync.dialog.as_mut() {
                        *busy = false;
                        step.clear();
                        *confirm_wipe = false;
                        match e {
                            SetupError::Existing => *existing = true,
                            SetupError::Failed(s) => *error = s,
                        }
                    }
                }
            },
            Msg::JoinCheck(c) => {
                if let Some(Dialog::Join { check, .. }) = self.sync.dialog.as_mut() {
                    *check = c;
                }
            }
            Msg::Joined(r) => match r {
                Ok(st) => {
                    let name = st.device_name.clone();
                    self.sync.dialog = None;
                    if self.sync_turned_on(ctx, st, now) {
                        self.toast(format!("{} is now syncing.", name), ToastKind::Success);
                    }
                }
                Err(e) => {
                    if let Some(Dialog::Join { busy, error, check, cancel, .. }) = self.sync.dialog.as_mut() {
                        *busy = false;
                        *error = e;
                        check.clear();
                        *cancel = None;
                    }
                }
            },
            Msg::PairCode(r) => {
                if let Some(Dialog::AddDevice { code, error, .. }) = self.sync.dialog.as_mut() {
                    match r {
                        Ok(c) => *code = c,
                        Err(e) => *error = e,
                    }
                }
            }
            Msg::PairAsk { name, check } => {
                if let Some(Dialog::AddDevice { joined, .. }) = self.sync.dialog.as_mut() {
                    *joined = Some((name, check));
                }
            }
            Msg::PairDone(r) => {
                if let Some(Dialog::AddDevice { done, error, joined, decide, .. }) = self.sync.dialog.as_mut() {
                    *decide = None;
                    *joined = None;
                    match r {
                        Ok(n) => *done = n,
                        Err(e) => *error = e,
                    }
                }
                self.sync_load_devices(ctx);
            }
            Msg::Recovery(r) => {
                self.sync.renewing = false;
                match r {
                    Ok(secret) => self.sync.dialog = Some(Dialog::RecoveryKey { text: crypto::recovery_text(&secret), saved: false }),
                    Err(e) => self.toast(e, ToastKind::Error),
                }
            }
            Msg::Removed(r) => match r {
                Ok(id) => {
                    if self.sync.state.as_ref().map(|s| s.device_id == id).unwrap_or(false) {
                        sync::forget_state();
                        crate::access::set_device("", "");
                        self.sync.state = None;
                        self.toast("Sync is off on this computer. Your data here is kept.", ToastKind::Info);
                    } else {
                        self.sync.devices.retain(|d| d.id != id);
                        self.toast("Device removed from sync.", ToastKind::Success);
                    }
                }
                Err(e) => self.toast(e, ToastKind::Error),
            },
            Msg::MainSet(r) => match r {
                Ok(id) => {
                    for d in &mut self.sync.devices {
                        d.main = d.id == id;
                    }
                    let name = self.sync.devices.iter().find(|d| d.id == id).map(|d| d.name.clone()).unwrap_or_default();
                    self.sync.dialog = None;
                    self.toast(format!("{} is now the main device.", name), ToastKind::Success);
                    self.sync_load_devices(ctx);
                }
                Err(e) => {
                    if let Some(Dialog::MakeMain { busy, error, .. }) = self.sync.dialog.as_mut() {
                        *busy = false;
                        *error = e;
                    }
                }
            },
        }
    }

    pub fn sync_load_devices(&mut self, ctx: &egui::Context) {
        let Some(st) = self.sync.state.clone() else { return };
        self.sync.devices_loaded = true;
        spawn(ctx, &self.sync.tx, move |send| {
            send(Msg::Devices(sync::devices(&st.worker())));
            if let Ok(v) = st.worker().version() {
                send(Msg::ServerVersion(v));
            }
        });
    }

    fn sync_delete_server(&mut self, ctx: &egui::Context) {
        let Some(st) = self.sync.state.clone() else { return };
        let Some(Dialog::DeleteServer { token, busy, step, error, .. }) = self.sync.dialog.as_mut() else { return };
        let t = token.trim().to_string();
        if t.is_empty() {
            *error = "Paste your Cloudflare API token first.".into();
            return;
        }
        *busy = true;
        *step = "Starting…".into();
        error.clear();
        let (tx, c) = (self.sync.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let send = |m: Msg| {
                let _ = tx.send(m);
                c.request_repaint();
            };
            let r = sync::cloudflare::destroy(&t, &st.account, &st.url, &|s| send(Msg::SetupStep(s.to_string())));
            send(Msg::ServerDeleted(r));
        });
    }

    fn sync_update_server(&mut self, ctx: &egui::Context) {
        let Some(st) = self.sync.state.clone() else { return };
        let Some(Dialog::UpdateServer { token, busy, step, error }) = self.sync.dialog.as_mut() else { return };
        if token.trim().is_empty() {
            *error = "Paste your Cloudflare API token first.".into();
            return;
        }
        error.clear();
        *busy = true;
        *step = "Starting…".into();
        let token = token.trim().to_string();
        spawn(ctx, &self.sync.tx, move |send| {
            let r = sync::cloudflare::update(&token, &st.account, &st.url, &|s| send(Msg::SetupStep(s.to_string())));
            send(Msg::Updated(r));
        });
    }

    pub(crate) fn sync_remove(&mut self, ctx: &egui::Context, id: String) {
        let Some(st) = self.sync.state.clone() else { return };
        let me = st.device_id == id;
        if !me {
            self.sync.dialog = Some(Dialog::Vault { target: Some(id), recovery: String::new(), busy: false, error: String::new() });
            return;
        }
        spawn(ctx, &self.sync.tx, move |send| {
            let r = st.worker().delete(&format!("/v1/devices/{}", id));
            match r {
                Ok(_) => send(Msg::Removed(Ok(id))),
                // Turning off still works when the server cannot be reached or already forgot this
                // device, but not when it refuses (the main device cannot leave while others sync).
                Err(e) if me && !e.refused() => send(Msg::Removed(Ok(id))),
                Err(e) => send(Msg::Removed(Err(e.to_string()))),
            }
        });
    }

    fn sync_vault(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.sync.state.clone() else { return };
        let Some(Dialog::Vault { target, recovery, busy, error }) = self.sync.dialog.as_mut() else { return };
        if self.sync.busy { *error = "Wait for sync to finish.".into(); return; }
        let (target, recovery) = (target.clone(), recovery.clone());
        *busy = true;
        self.sync.busy = true;
        error.clear();
        spawn(ctx, &self.sync.tx, move |send| {
            let result = match target {
                Some(id) => st.rotate_vault(&recovery, &id),
                None => st.unlock_vault(&recovery),
            };
            send(match result { Ok(()) => Msg::Vault(st, true), Err(e) => Msg::VaultError(e) });
        });
    }

    fn sync_make_main(&mut self, ctx: &egui::Context) {
        let Some(st) = self.sync.state.clone() else { return };
        let Some(Dialog::MakeMain { to, recovery, busy, error, .. }) = self.sync.dialog.as_mut() else { return };
        if recovery.trim().is_empty() {
            *error = "Enter your recovery key.".into();
            return;
        }
        error.clear();
        *busy = true;
        let (to, recovery) = (to.clone(), recovery.clone());
        spawn(ctx, &self.sync.tx, move |send| send(Msg::MainSet(sync::make_main(&st.worker(), &recovery, &to).map(|_| to))));
    }

    pub(crate) fn sync_renew_recovery(&mut self, ctx: &egui::Context) {
        let Some(st) = self.sync.state.clone() else { return };
        self.sync.renewing = true;
        spawn(ctx, &self.sync.tx, move |send| {
            let r = st.vault_key().and_then(|k| sync::renew_recovery(&st.worker(), &k).map_err(|e| e.to_string()));
            send(Msg::Recovery(r));
        });
    }

    /// True when the server says this computer is the main device.
    fn sync_is_main(&self) -> bool {
        let me = self.sync.state.as_ref().map(|s| s.device_id.as_str()).unwrap_or("");
        self.sync.devices.iter().any(|d| d.main && d.id == me)
    }

    // --- settings section ------------------------------------------------------------------

    pub fn settings_sync(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        let ctx = ui.ctx().clone();
        if self.sync.state.is_none() {
            self.sync_off_ui(ui, &pal);
            return;
        }
        if !self.sync.devices_loaded {
            self.sync_load_devices(&ctx);
        }
        let st = self.sync.state.clone().unwrap();
        let i_am_main = self.sync_is_main();
        let main_name = self.sync.devices.iter().find(|d| d.main).map(|d| d.name.clone()).unwrap_or_default();

        super_group(ui, &pal, "Cloud sync", |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(44.0);
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                let (bg, fg) = if self.sync.error.is_empty() { (pal.accent_soft, pal.accent) } else { (pal.red.gamma_multiply(0.15), pal.red) };
                ui.painter().rect_filled(r, 10.0, bg);
                icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(18.0, 18.0)), Icon::Cloud, fg);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width() - 150.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let title = if self.sync.busy {
                        "Syncing…".to_string()
                    } else if !self.sync.error.is_empty() {
                        "Sync is paused".to_string()
                    } else if st.last_ok > 0 {
                        format!("Synced {}", w::ago(st.last_ok))
                    } else {
                        "Waiting for the first sync".to_string()
                    };
                    let (got, sent) = self.sync.last;
                    ui.label(RichText::new(title).font(theme::semibold(14.0)).color(pal.text)).on_hover_text(format!("Last sync: {} received, {} sent", got, sent));
                    let sub = if self.sync.error.is_empty() { format!("{} · end-to-end encrypted", pair::short_server(&st.url)) } else { self.sync.error.clone() };
                    ui.add(egui::Label::new(RichText::new(sub).size(11.5).color(if self.sync.error.is_empty() { pal.faint } else { pal.red })).wrap());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!self.sync.busy, |ui| {
                        if w::secondary(ui, &pal, Some(Icon::Refresh), "Sync now").clicked() {
                            let now = ui.input(|i| i.time);
                            self.sync.next_at = now;
                        }
                    });
                    if self.sync.busy {
                        w::spinner(ui, &pal, 16.0);
                    }
                });
            });
            if self.sync.server_version.map(|v| v < sync::cloudflare::bundled_version()).unwrap_or(false) {
                ui.add_space(8.0);
                callout(ui, &pal, pal.amber, Icon::Upload, "Your sync server needs an update", "Update the worker to rotate the vault key when removing a device. Your synced data and devices stay as they are.");
                ui.add_space(8.0);
                if w::primary(ui, &pal, Some(Icon::Upload), "Update sync server").clicked() {
                    self.sync.dialog = Some(Dialog::UpdateServer { token: String::new(), busy: false, step: String::new(), error: String::new() });
                }
                ui.add_space(4.0);
            }
            ui.add_space(6.0);
            w::hint(ui, &pal, "Servers, groups, keys, known hosts, snippets and port forwards sync between your devices. They are encrypted on this computer before they leave it; your Cloudflare account only stores scrambled data. Settings and session history stay on each device.");
        });

        super_group(ui, &pal, "Devices", |ui| {
            let mut remove = None;
            let mut make_main: Option<(String, String)> = None;
            if !self.sync.devices_loaded || (self.sync.devices.is_empty() && self.sync.error.is_empty()) {
                ui.horizontal(|ui| {
                    w::spinner(ui, &pal, 14.0);
                    ui.label(RichText::new("Loading devices…").size(12.5).color(pal.dim));
                });
            }
            for (i, d) in self.sync.devices.iter().enumerate() {
                if i > 0 {
                    ui.add_space(2.0);
                    let y = ui.cursor().top();
                    ui.painter().hline(ui.min_rect().left()..=ui.max_rect().right(), y, egui::Stroke::new(1.0, pal.border.gamma_multiply(0.8)));
                    ui.add_space(4.0);
                }
                let me = d.id == st.device_id;
                ui.horizontal(|ui| {
                    ui.set_min_height(38.0);
                    let phone = d.name.to_lowercase().contains("phone") || d.name.to_lowercase().contains("android") || d.name.to_lowercase().contains("ios");
                    let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    icons::paint(ui.painter(), r, if phone { Icon::Phone } else { Icon::Monitor }, pal.dim);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width() - 180.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.add(egui::Label::new(RichText::new(&d.name).size(13.0).color(pal.text)).wrap());
                            if d.main {
                                w::badge(ui, "Main device", pal.amber, pal.amber.gamma_multiply(0.14), None, None)
                                    .on_hover_text("Removes devices and makes new recovery keys. No other device can remove it.");
                            }
                            if me {
                                w::badge(ui, "This computer", pal.accent, pal.accent_soft, None, None);
                            }
                        });
                        ui.label(RichText::new(format!("Added {} · last seen {}", w::fmt_date(d.created), w::ago(d.seen))).size(11.5).color(pal.faint));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if i_am_main && !me {
                            if w::small_icon(ui, &pal, Icon::Trash, "Remove this device from sync").clicked() {
                                remove = Some(d.id.clone());
                            }
                            if w::small_icon(ui, &pal, Icon::Shield, "Make this the main device").clicked() {
                                make_main = Some((d.id.clone(), d.name.clone()));
                            }
                        } else if me && !d.main && !main_name.is_empty() && w::ghost(ui, &pal, Some(Icon::Shield), "Make main device").clicked() {
                            make_main = Some((d.id.clone(), d.name.clone()));
                        }
                    });
                });
            }
            if !i_am_main && !main_name.is_empty() {
                ui.add_space(8.0);
                w::hint(ui, &pal, &format!("Only the main device, {}, can add or remove devices or make a new recovery key, and no other device can remove it. Lost it? Make this computer the main device with your recovery key.", main_name));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let add = ui.add_enabled_ui(i_am_main, |ui| w::primary(ui, &pal, Some(Icon::Plus), "Add a device")).inner;
                if add.on_disabled_hover_text(format!("Only the main device{} can add devices. Or restore the new device with your recovery key.", if main_name.is_empty() { String::new() } else { format!(", {},", main_name) })).clicked() {
                    self.sync_add_device(&ctx);
                }
                if w::ghost(ui, &pal, Some(Icon::Refresh), "Refresh").clicked() {
                    self.sync_load_devices(&ctx);
                }
            });
            if self.sync.server_version.unwrap_or(0) >= 6 {
                ui.horizontal_wrapped(|ui| {
                    if i_am_main && w::secondary(ui, &pal, Some(Icon::Key), "Rotate vault key").clicked() {
                        self.sync.dialog = Some(Dialog::Vault { target: Some(String::new()), recovery: String::new(), busy: false, error: String::new() });
                    }
                    if w::ghost(ui, &pal, None, "Unlock vault key").clicked() {
                        self.sync.dialog = Some(Dialog::Vault { target: None, recovery: String::new(), busy: false, error: String::new() });
                    }
                });
            }
            if let Some(id) = remove {
                let name = self.sync.devices.iter().find(|d| d.id == id).map(|d| d.name.clone()).unwrap_or_default();
                self.v.confirm = Some(crate::dialogs::Confirm::new(
                    &format!("Remove {} from sync?", name),
                    "It stops syncing at once and has to be added again to come back. The data already on it stays there.",
                    "Remove device",
                    crate::dialogs::ConfirmAction::RemoveDevice(id),
                ));
            }
            if let Some((to, name)) = make_main {
                self.sync.dialog = Some(Dialog::MakeMain { to, name, current: main_name.clone(), recovery: String::new(), busy: false, error: String::new() });
            }
        });

        super_group(ui, &pal, "Recovery key", |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width() - 190.0);
                    ui.add(egui::Label::new(RichText::new("If you lose every device, the recovery key brings your data back on a new one. It was shown when sync was set up. Lost it? Make a new one; the old key stops working.").size(12.0).color(pal.dim)).wrap());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!self.sync.renewing && i_am_main, |ui| {
                        if w::secondary(ui, &pal, Some(Icon::Key), "New recovery key").on_disabled_hover_text("Only the main device can make a new recovery key.").clicked() {
                            self.v.confirm = Some(crate::dialogs::Confirm::new(
                                "Make a new recovery key?",
                                "Your current recovery key stops working right away, including any copy you saved. Save the new one before you close it.",
                                "Make new key",
                                crate::dialogs::ConfirmAction::NewRecoveryKey,
                            ));
                        }
                    });
                });
            });
        });

        let main = self.sync_is_main();
        super_group(ui, &pal, "Turn off", |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width() - 190.0);
                    ui.add(egui::Label::new(RichText::new("Stops syncing on this computer and removes it from your devices. Everything stays saved here and on your other devices.").size(12.0).color(pal.dim)).wrap());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::danger(ui, &pal, None, "Turn off sync").clicked() {
                        self.sync.dialog = Some(Dialog::TurnOff);
                    }
                });
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width() - 190.0);
                    let text = if main {
                        "Deletes the worker and its database from your Cloudflare account, ending sync on every device. Each device keeps its own data. Use it to stop syncing for good, or to start over clean on the same account."
                    } else {
                        "Only the main device can delete the sync server."
                    };
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(pal.dim)).wrap());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = ui.add_enabled_ui(main, |ui| w::danger(ui, &pal, Some(Icon::Trash), "Delete sync server")).inner;
                    if r.clicked() {
                        self.sync.dialog = Some(Dialog::DeleteServer { token: String::new(), confirm: String::new(), busy: false, step: String::new(), error: String::new() });
                    }
                });
            });
        });
    }

    fn sync_off_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        super_group(ui, pal, "Cloud sync", |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                ui.painter().rect_filled(r, 12.0, pal.accent_soft);
                icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(22.0, 22.0)), Icon::Cloud, pal.accent);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new("Your servers on every device").font(theme::semibold(15.0)).color(pal.text));
                    ui.add(egui::Label::new(RichText::new("Sync uses a free Cloudflare account of your own. Everything is encrypted on your devices first, so not even Cloudflare can read it.").size(12.5).color(pal.dim)).wrap());
                });
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if w::primary(ui, pal, Some(Icon::Cloud), "Set up sync").clicked() {
                    self.sync.dialog = Some(Dialog::Setup { token: String::new(), name: sync::device_name(), busy: false, step: String::new(), error: String::new(), existing: false, confirm_wipe: false });
                }
                if w::secondary(ui, pal, Some(Icon::Plus), "Join from another device").clicked() {
                    self.sync.dialog = Some(join_dialog(JoinMode::Pair));
                }
                if w::ghost(ui, pal, Some(Icon::Key), "Use a recovery key").clicked() {
                    self.sync.dialog = Some(join_dialog(JoinMode::Recover));
                }
            });
        });
        super_group(ui, pal, "How it works", |ui| {
            for (n, title, text) in [
                ("1", "Set up once", "Paste a Cloudflare API token on this computer. Octerm creates a small database and worker in your account, then forgets the token."),
                ("2", "Keep the recovery key", "You get a recovery key to save somewhere safe. It is only needed if you lose every device."),
                ("3", "Add devices with a code", "On another computer or phone choose Join, then approve it here. No password to remember."),
            ] {
                ui.horizontal(|ui| {
                    ui.set_min_height(42.0);
                    let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 12.0, pal.active);
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n, theme::semibold(12.0), pal.accent);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(title).size(13.0).color(pal.text));
                        ui.add(egui::Label::new(RichText::new(text).size(11.5).color(pal.faint)).wrap());
                    });
                });
                ui.add_space(4.0);
            }
        });
    }

    fn sync_add_device(&mut self, ctx: &egui::Context) {
        let Some(st) = self.sync.state.clone() else { return };
        let (dtx, drx) = mpsc::channel::<bool>();
        self.sync.dialog = Some(Dialog::AddDevice { code: String::new(), joined: None, error: String::new(), done: String::new(), decide: Some(dtx) });
        spawn(ctx, &self.sync.tx, move |send| {
            let w = st.worker();
            let key = match st.vault_key() {
                Ok(k) => k,
                Err(e) => return send(Msg::PairCode(Err(e))),
            };
            let (code, mine) = match pair::start(&w) {
                Ok(x) => x,
                Err(e) => return send(Msg::PairCode(Err(e.to_string()))),
            };
            send(Msg::PairCode(Ok(code.clone())));
            let started = std::time::Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(1500));
                if let Err(TryRecvError::Disconnected) = drx.try_recv() {
                    pair::deny(&w, &code);
                    return;
                }
                if started.elapsed() > Duration::from_secs(600) {
                    pair::deny(&w, &code);
                    return send(Msg::PairDone(Err("The code expired. Make a new one.".into())));
                }
                match pair::status(&w, &code) {
                    Ok(pair::Status::Waiting) => continue,
                    Ok(pair::Status::Joined { name, public }) => {
                        send(Msg::PairAsk { name: name.clone(), check: crypto::check_code(&mine.public, &public) });
                        match drx.recv_timeout(Duration::from_secs(300)) {
                            Ok(true) => {
                                let r = pair::approve(&w, &code, mine, &public, &key).map(|_| name).map_err(|e| e.to_string());
                                return send(Msg::PairDone(r));
                            }
                            _ => {
                                pair::deny(&w, &code);
                                return send(Msg::PairDone(Err("Not added.".into())));
                            }
                        }
                    }
                    Ok(pair::Status::Gone) => return send(Msg::PairDone(Err("The code expired. Make a new one.".into()))),
                    Err(_) => continue,
                }
            }
        });
    }

    fn sync_join(&mut self, ctx: &egui::Context) {
        let Some(Dialog::Join { mode, server, code, recovery, name, main, busy, error, check, cancel }) = self.sync.dialog.as_mut() else { return };
        error.clear();
        check.clear();
        let name = if name.trim().is_empty() { sync::device_name() } else { name.trim().to_string() };
        if *mode == JoinMode::Recover {
            let url = sync::api::normalize_url(server);
            if url.is_empty() {
                *error = "Enter your sync server.".into();
                return;
            }
            let recovery = recovery.clone();
            let main = *main;
            *busy = true;
            spawn(ctx, &self.sync.tx, move |send| send(Msg::Joined(sync::recover(&url, &recovery, &name, main))));
            return;
        }
        let (url, code) = match pair::parse(server, code) {
            Ok(x) => x,
            Err(e) => {
                *error = e;
                return;
            }
        };
        *busy = true;
        let (ctx_tx, crx) = mpsc::channel::<()>();
        *cancel = Some(ctx_tx);
        spawn(ctx, &self.sync.tx, move |send| {
            let mut j = match pair::join(&url, &code, &name) {
                Ok(j) => j,
                Err(e) => return send(Msg::Joined(Err(e))),
            };
            send(Msg::JoinCheck(j.check.clone()));
            let started = std::time::Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(1500));
                if let Err(TryRecvError::Disconnected) = crx.try_recv() {
                    return;
                }
                if started.elapsed() > Duration::from_secs(600) {
                    return send(Msg::Joined(Err("Nobody approved this computer in time.".into())));
                }
                match pair::poll(j, &name) {
                    Ok(pair::Waited::Waiting(back)) => j = back,
                    Ok(pair::Waited::Done(st)) => return send(Msg::Joined(Ok(st))),
                    Err(e) => return send(Msg::Joined(Err(e))),
                }
            }
        });
    }

    fn sync_setup(&mut self, ctx: &egui::Context, wipe: bool) {
        let Some(Dialog::Setup { token, name, busy, error, existing, step, .. }) = self.sync.dialog.as_mut() else { return };
        if token.trim().is_empty() {
            *error = "Paste your Cloudflare API token first.".into();
            return;
        }
        *busy = true;
        error.clear();
        *existing = false;
        *step = "Starting…".into();
        let token = token.trim().to_string();
        let name = if name.trim().is_empty() { sync::device_name() } else { name.trim().to_string() };
        spawn(ctx, &self.sync.tx, move |send| {
            let r = sync::cloudflare::provision(&token, &name, wipe, &|s| send(Msg::SetupStep(s.to_string())));
            send(Msg::SetupDone(r.map(|p| {
                let mut st = SyncState::new(&p.url, &p.fresh.device_id, &name, &p.fresh.token, &p.fresh.key);
                st.account = p.account;
                (st, p.fresh.recovery)
            })));
        });
    }

    // --- dialogs -----------------------------------------------------------------------------

    pub fn sync_dialog_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut close = false;
        let mut act: Option<&'static str> = None;
        let url = self.sync.state.as_ref().map(|s| s.url.clone()).unwrap_or_default();
        // The main device may only leave when it is the last one.
        let main_stays = self.sync_is_main() && self.sync.devices.len() > 1;
        let mut copied: Option<&'static str> = None;
        let Some(d) = self.sync.dialog.as_mut() else { return };
        let busy = matches!(d, Dialog::Vault { busy: true, .. } | Dialog::Setup { busy: true, .. } | Dialog::Join { busy: true, .. } | Dialog::MakeMain { busy: true, .. } | Dialog::UpdateServer { busy: true, .. } | Dialog::DeleteServer { busy: true, .. });
        let (_, backdrop) = w::modal(ctx, &pal, "sync", 500.0, |ui| match d {
            Dialog::Setup { token, name, busy, step, error, existing, confirm_wipe } => {
                if w::dialog_header(ui, &pal, "Set up sync", "With your own free Cloudflare account") {
                    close = true;
                }
                ui.add_space(14.0);
                if *existing {
                    callout(ui, &pal, pal.amber, Icon::Alert, "This Cloudflare account already has Octerm sync", "Join from a device that is already syncing, or use your recovery key. Starting over erases the synced data in Cloudflare (each device keeps its own copy).");
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if w::primary(ui, &pal, Some(Icon::Plus), "Join instead").clicked() {
                            act = Some("join");
                        }
                        if w::secondary(ui, &pal, Some(Icon::Key), "Use recovery key").clicked() {
                            act = Some("recover");
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if w::danger(ui, &pal, None, if *confirm_wipe { "Erase and start over" } else { "Start over" }).clicked() {
                                if *confirm_wipe {
                                    act = Some("wipe");
                                } else {
                                    *confirm_wipe = true;
                                }
                            }
                        });
                    });
                    return;
                }
                step_row(ui, &pal, "1", "Create an API token", "The link opens Cloudflare with the two permissions sync needs filled in (Workers Scripts: Edit and D1: Edit). Choose your account, then Create token.");
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    if w::secondary(ui, &pal, Some(Icon::Forward), "Open Cloudflare").clicked() {
                        w::open_url(TOKEN_URL);
                    }
                });
                ui.add_space(12.0);
                step_row(ui, &pal, "2", "Paste the token", "It is used once to set things up and is not stored.");
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    ui.add_enabled_ui(!*busy, |ui| {
                        w::password_field(ui, &pal, token, "Cloudflare API token", "cf-token");
                    });
                });
                ui.add_space(12.0);
                step_row(ui, &pal, "3", "Name this computer", "");
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    ui.add_enabled_ui(!*busy, |ui| {
                        w::text_field(ui, name, "This computer");
                    });
                });
                ui.add_space(16.0);
                if !error.is_empty() {
                    callout(ui, &pal, pal.red, Icon::Alert, "Set-up did not finish", error);
                    ui.add_space(12.0);
                }
                ui.horizontal(|ui| {
                    if *busy {
                        w::spinner(ui, &pal, 16.0);
                        ui.label(RichText::new(step.as_str()).size(12.5).color(pal.dim));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(!*busy, |ui| {
                            if w::primary(ui, &pal, None, "Set up").clicked() {
                                act = Some("setup");
                            }
                            if w::ghost(ui, &pal, None, "Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                });
            }
            Dialog::RecoveryKey { text, saved } => {
                w::dialog_header(ui, &pal, "Save your recovery key", "You need it only if you lose every device");
                ui.add_space(14.0);
                egui::Frame::new().fill(pal.content).stroke(egui::Stroke::new(1.0, pal.border_hi)).corner_radius(10.0).inner_margin(egui::Margin::symmetric(16, 16)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(text.as_str()).font(egui::FontId::monospace(17.0)).color(pal.text));
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if w::secondary(ui, &pal, Some(Icon::Copy), "Copy").clicked() {
                        ui.ctx().copy_text(text.clone());
                        *saved = true;
                    }
                    if w::secondary(ui, &pal, Some(Icon::Download), "Save as file…").clicked() {
                        act = Some("save-kit");
                    }
                });
                ui.add_space(12.0);
                w::hint(ui, &pal, "Keep it in a password manager or print it. Anyone with this key and your sync server can read your synced data, and Octerm cannot recover it for you.");
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    w::switch(ui, &pal, saved, "I have saved my recovery key");
                    ui.label(RichText::new("I have saved my recovery key").size(13.0).color(pal.text));
                });
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(*saved, |ui| {
                        if w::primary(ui, &pal, None, "Done").clicked() {
                            close = true;
                        }
                    });
                });
            }
            Dialog::Join { mode, server, code, recovery, name, main, busy, check, error, .. } => {
                let (title, sub) = match mode {
                    JoinMode::Pair => ("Join from another device", "Use the code your other device shows"),
                    JoinMode::Recover => ("Use a recovery key", "Bring your synced data back on this computer"),
                };
                if w::dialog_header(ui, &pal, title, sub) {
                    close = true;
                }
                ui.add_space(12.0);
                if !*busy {
                    let at = if *mode == JoinMode::Pair { 0 } else { 1 };
                    if let Some(i) = w::segmented(ui, &pal, "join-mode", &["From another device", "With a recovery key"], at) {
                        *mode = if i == 0 { JoinMode::Pair } else { JoinMode::Recover };
                        error.clear();
                    }
                    ui.add_space(12.0);
                }
                if *busy && !check.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(6.0);
                        w::spinner(ui, &pal, 22.0);
                        ui.add_space(10.0);
                        ui.label(RichText::new("Approve this computer on your other device").font(theme::semibold(14.0)).color(pal.text));
                        ui.add_space(4.0);
                        ui.label(RichText::new("Make sure it shows the same check code:").size(12.5).color(pal.dim));
                        ui.add_space(8.0);
                        ui.label(RichText::new(check.as_str()).font(egui::FontId::monospace(26.0)).color(pal.accent));
                        ui.add_space(14.0);
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::ghost(ui, &pal, None, "Cancel").clicked() {
                            close = true;
                        }
                    });
                    return;
                }
                ui.add_enabled_ui(!*busy, |ui| {
                    w::form_label(ui, &pal, "Sync server");
                    w::text_field(ui, server, "workers.dev subdomain or address, as shown on the other device");
                    ui.add_space(8.0);
                    if *mode == JoinMode::Pair {
                        w::form_label(ui, &pal, "Pairing code");
                        code_field(ui, code, "K7P4-QX9M", 15.0, 8);
                        w::hint(ui, &pal, "On your main device: Settings → Sync → Add a device.");
                    } else {
                        w::form_label(ui, &pal, "Recovery key");
                        code_field(ui, recovery, "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX", 14.0, 32);
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            w::switch(ui, &pal, main, "Make this computer the main device");
                            ui.label(RichText::new("Make this computer the main device").size(12.5).color(pal.text))
                                .on_hover_text("The main device removes devices and makes new recovery keys. Turn this on when the old main device is lost.");
                        });
                    }
                    ui.add_space(8.0);
                    w::form_label(ui, &pal, "Name this computer");
                    w::text_field(ui, name, "This computer");
                });
                ui.add_space(14.0);
                if !error.is_empty() {
                    callout(ui, &pal, pal.red, Icon::Alert, "Could not join", error);
                    ui.add_space(12.0);
                }
                ui.horizontal(|ui| {
                    if *busy {
                        w::spinner(ui, &pal, 16.0);
                        ui.label(RichText::new("Connecting…").size(12.5).color(pal.dim));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(!*busy, |ui| {
                            if w::primary(ui, &pal, None, if *mode == JoinMode::Pair { "Join" } else { "Restore" }).clicked() {
                                act = Some("join-go");
                            }
                            if w::ghost(ui, &pal, None, "Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                });
                if ui.input(|i| i.key_pressed(Key::Enter)) && !*busy {
                    act = Some("join-go");
                }
            }
            Dialog::AddDevice { code, joined, error, done, decide } => {
                if w::dialog_header(ui, &pal, "Add a device", "Scan with your phone, or type the code on a computer") {
                    close = true;
                }
                ui.add_space(14.0);
                if !done.is_empty() {
                    callout(ui, &pal, pal.green, Icon::Check, &format!("{} was added", done), "It will receive your servers in a moment.");
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::primary(ui, &pal, None, "Done").clicked() {
                            close = true;
                        }
                    });
                    return;
                }
                if !error.is_empty() {
                    callout(ui, &pal, pal.red, Icon::Alert, "Could not add a device", error);
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::ghost(ui, &pal, None, "Close").clicked() {
                            close = true;
                        }
                    });
                    return;
                }
                if let Some((name, check)) = joined.clone() {
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                        ui.painter().rect_filled(r, 12.0, pal.accent_soft);
                        icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(22.0, 22.0)), Icon::Monitor, pal.accent);
                        ui.add_space(8.0);
                        ui.label(RichText::new(format!("\"{}\" wants to join", name)).font(theme::semibold(15.0)).color(pal.text));
                        ui.add_space(4.0);
                        ui.label(RichText::new("Approve only if that device shows this check code:").size(12.5).color(pal.dim));
                        ui.add_space(8.0);
                        ui.label(RichText::new(check).font(egui::FontId::monospace(26.0)).color(pal.accent));
                        ui.add_space(14.0);
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::primary(ui, &pal, Some(Icon::Check), "Approve").clicked() {
                            if let Some(tx) = decide.as_ref() {
                                let _ = tx.send(true);
                            }
                            *joined = None;
                        }
                        if w::ghost(ui, &pal, None, "Deny").clicked() {
                            if let Some(tx) = decide.as_ref() {
                                let _ = tx.send(false);
                            }
                            *joined = None;
                        }
                    });
                    return;
                }
                if code.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(30.0);
                        w::spinner(ui, &pal, 22.0);
                        ui.add_space(30.0);
                    });
                    return;
                }
                ui.horizontal(|ui| {
                    let size = 168.0;
                    let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
                    paint_qr(ui, r, &pair::invite(&url, code));
                    ui.add_space(18.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.add_space(6.0);
                        ui.label(RichText::new("Sync server").size(11.5).color(pal.faint));
                        let server = pair::short_server(&url);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&server).font(egui::FontId::monospace(15.0)).color(pal.text));
                            if w::small_icon(ui, &pal, Icon::Copy, "Copy the sync server").clicked() {
                                ui.ctx().copy_text(server.clone());
                                copied = Some("Sync server copied.");
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Pairing code").size(11.5).color(pal.faint));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(code.as_str()).font(egui::FontId::monospace(26.0)).color(pal.accent));
                            if w::small_icon(ui, &pal, Icon::Copy, "Copy the pairing code").clicked() {
                                ui.ctx().copy_text(code.clone());
                                copied = Some("Pairing code copied.");
                            }
                        });
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            w::spinner(ui, &pal, 13.0);
                            ui.label(RichText::new("Waiting for the device… (10 minutes)").size(12.0).color(pal.dim));
                        });
                    });
                });
                ui.add_space(14.0);
                w::hint(ui, &pal, "On the other computer: Settings → Sync → Join from another device. You will be asked to approve it here.");
            }
            Dialog::TurnOff if main_stays => {
                if w::dialog_header(ui, &pal, "This is the main device", "") {
                    close = true;
                }
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new("The main device removes devices and makes recovery keys, so it is the last one to leave. Make another device the main device first: use the shield button next to it under Devices. That takes your recovery key.").size(13.0).color(pal.dim)).wrap());
                ui.add_space(18.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::primary(ui, &pal, None, "OK").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::TurnOff => {
                if w::dialog_header(ui, &pal, "Turn off sync on this computer?", "") {
                    close = true;
                }
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new("This computer is removed from your devices and stops syncing. Everything saved here stays here, and your other devices keep syncing.").size(13.0).color(pal.dim)).wrap());
                ui.add_space(18.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::danger(ui, &pal, None, "Turn off").clicked() {
                        act = Some("off");
                    }
                    if w::ghost(ui, &pal, None, "Cancel").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::DeleteServer { token, confirm, busy, step, error } => {
                if w::dialog_header(ui, &pal, "Delete the sync server?", "From your Cloudflare account, for every device") {
                    close = true;
                }
                ui.add_space(14.0);
                callout(ui, &pal, pal.red, Icon::Alert, "This cannot be undone", "The worker and its database are deleted: every synced item, the access log of all devices, the device list and the recovery key. Each device keeps the data it has and stops syncing.");
                ui.add_space(14.0);
                step_row(ui, &pal, "1", "Create an API token", "On the Cloudflare account you set sync up with, with the same two permissions (Workers Scripts: Edit and D1: Edit).");
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    if w::secondary(ui, &pal, Some(Icon::Forward), "Open Cloudflare").clicked() {
                        w::open_url(TOKEN_URL);
                    }
                });
                ui.add_space(12.0);
                step_row(ui, &pal, "2", "Paste the token", "It is used once and is not stored.");
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    ui.add_enabled_ui(!*busy, |ui| {
                        w::password_field(ui, &pal, token, "Cloudflare API token", "cf-token-delete");
                    });
                });
                ui.add_space(12.0);
                step_row(ui, &pal, "3", "Type delete to confirm", "");
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    ui.add_enabled_ui(!*busy, |ui| {
                        ui.set_max_width(260.0);
                        w::text_field(ui, confirm, "delete");
                    });
                });
                ui.add_space(16.0);
                if !error.is_empty() {
                    callout(ui, &pal, pal.red, Icon::Alert, "Not deleted", error);
                    ui.add_space(12.0);
                }
                let ready = confirm.trim().eq_ignore_ascii_case("delete") && !token.trim().is_empty();
                ui.horizontal(|ui| {
                    if *busy {
                        w::spinner(ui, &pal, 16.0);
                        ui.label(RichText::new(step.as_str()).size(12.5).color(pal.dim));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(!*busy && ready, |ui| {
                            if w::danger(ui, &pal, Some(Icon::Trash), "Delete sync server").clicked() {
                                act = Some("delete-server");
                            }
                        });
                        ui.add_enabled_ui(!*busy, |ui| {
                            if w::ghost(ui, &pal, None, "Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                });
            }
            Dialog::UpdateServer { token, busy, step, error } => {
                if w::dialog_header(ui, &pal, "Update the sync server", "Your synced data and devices are kept") {
                    close = true;
                }
                ui.add_space(14.0);
                step_row(ui, &pal, "1", "Create an API token", "On the Cloudflare account you set sync up with. The link fills in the two permissions it needs (Workers Scripts: Edit and D1: Edit).");
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    if w::secondary(ui, &pal, Some(Icon::Forward), "Open Cloudflare").clicked() {
                        w::open_url(TOKEN_URL);
                    }
                });
                ui.add_space(12.0);
                step_row(ui, &pal, "2", "Paste the token", "It is used once for the update and is not stored. You can delete it in Cloudflare afterwards.");
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    ui.add_enabled_ui(!*busy, |ui| {
                        w::password_field(ui, &pal, token, "Cloudflare API token", "cf-token-update");
                    });
                });
                ui.add_space(16.0);
                if !error.is_empty() {
                    callout(ui, &pal, pal.red, Icon::Alert, "Not updated", error);
                    ui.add_space(12.0);
                }
                ui.horizontal(|ui| {
                    if *busy {
                        w::spinner(ui, &pal, 16.0);
                        ui.label(RichText::new(step.as_str()).size(12.5).color(pal.dim));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(!*busy, |ui| {
                            if w::primary(ui, &pal, Some(Icon::Upload), "Update").clicked() {
                                act = Some("update-server");
                            }
                            if w::ghost(ui, &pal, None, "Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                });
            }
            Dialog::Vault { target, recovery, busy, error } => {
                let title = match target.as_deref() { None => "Unlock vault key", Some("") => "Rotate vault key", Some(_) => "Remove device and rotate vault key" };
                if w::dialog_header(ui, &pal, title, "Confirm with your recovery key") && !*busy { close = true; }
                if target.is_some() {
                    w::hint(ui, &pal, "Sync pauses during rotation. Older devices need an update and may need the recovery key. If interrupted, choose Rotate vault key again.");
                }
                ui.add_enabled_ui(!*busy, |ui| {
                    w::form_label(ui, &pal, "Recovery key");
                    code_field(ui, recovery, "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX", 14.0, 32);
                    if !error.is_empty() { callout(ui, &pal, pal.red, Icon::Alert, "Could not finish", error); }
                    if w::primary(ui, &pal, Some(Icon::Key), title).clicked() || (!*busy && ui.input(|i| i.key_pressed(Key::Enter))) { act = Some("vault"); }
                });
                if *busy { w::spinner(ui, &pal, 16.0); }
            }
            Dialog::MakeMain { name, current, recovery, busy, error, .. } => {
                if w::dialog_header(ui, &pal, "Change the main device", "Confirm with your recovery key") {
                    close = true;
                }
                ui.add_space(10.0);
                let before = if current.is_empty() || current == name { String::new() } else { format!(" {} stops being the main device.", current) };
                let text = format!("{} becomes the main device: the only one that can remove devices and make a new recovery key, and the one no other device can remove.{}", name, before);
                ui.add(egui::Label::new(RichText::new(text).size(13.0).color(pal.dim)).wrap());
                ui.add_space(12.0);
                ui.add_enabled_ui(!*busy, |ui| {
                    w::form_label(ui, &pal, "Recovery key");
                    code_field(ui, recovery, "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX", 14.0, 32);
                    w::hint(ui, &pal, "The key you saved when sync was set up.");
                });
                ui.add_space(14.0);
                if !error.is_empty() {
                    callout(ui, &pal, pal.red, Icon::Alert, "Not changed", error);
                    ui.add_space(12.0);
                }
                ui.horizontal(|ui| {
                    if *busy {
                        w::spinner(ui, &pal, 16.0);
                        ui.label(RichText::new("Checking…").size(12.5).color(pal.dim));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(!*busy, |ui| {
                            if w::primary(ui, &pal, Some(Icon::Shield), "Make main device").clicked() {
                                act = Some("make-main");
                            }
                            if w::ghost(ui, &pal, None, "Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                });
                if ui.input(|i| i.key_pressed(Key::Enter)) && !*busy {
                    act = Some("make-main");
                }
            }
        });
        if let Some(m) = copied {
            self.toast(m, ToastKind::Success);
        }
        let saved_ok = matches!(self.sync.dialog, Some(Dialog::RecoveryKey { saved: true, .. }));
        let is_key = matches!(self.sync.dialog, Some(Dialog::RecoveryKey { .. }));
        if (backdrop || esc) && !busy && (!is_key || saved_ok) {
            close = true;
        }
        match act {
            Some("setup") => self.sync_setup(ctx, false),
            Some("wipe") => self.sync_setup(ctx, true),
            Some("join") => self.sync.dialog = Some(join_dialog(JoinMode::Pair)),
            Some("recover") => self.sync.dialog = Some(join_dialog(JoinMode::Recover)),
            Some("join-go") => self.sync_join(ctx),
            Some("make-main") => self.sync_make_main(ctx),
            Some("vault") => self.sync_vault(ctx),
            Some("update-server") => self.sync_update_server(ctx),
            Some("delete-server") => self.sync_delete_server(ctx),
            Some("save-kit") => {
                let text = match self.sync.dialog.as_ref() {
                    Some(Dialog::RecoveryKey { text, .. }) => text.clone(),
                    _ => String::new(),
                };
                let kit = format!(
                    "Octerm recovery key\r\n===================\r\n\r\nRecovery key:  {}\r\nSync server:   {}\r\nMade:          {}\r\n\r\nTo get your servers back on a new device: install Octerm, open Settings > Sync,\r\nchoose \"Use a recovery key\" and enter the sync server and the key above.\r\n\r\nKeep this file private. Anyone with the key and the server can read your synced data.\r\n",
                    text,
                    url,
                    chrono::Local::now().format("%Y-%m-%d %H:%M")
                );
                if let Some(p) = rfd::FileDialog::new().set_file_name("Octerm recovery key.txt").save_file() {
                    match std::fs::write(&p, kit) {
                        Ok(_) => {
                            if let Some(Dialog::RecoveryKey { saved, .. }) = self.sync.dialog.as_mut() {
                                *saved = true;
                            }
                            self.toast(format!("Saved to {}", p.display()), ToastKind::Success);
                        }
                        Err(e) => self.toast(format!("Could not save: {}", e), ToastKind::Error),
                    }
                }
            }
            Some("off") => {
                let id = self.sync.state.as_ref().map(|s| s.device_id.clone()).unwrap_or_default();
                self.sync.dialog = None;
                self.sync_remove(ctx, id);
                return;
            }
            _ => {}
        }
        if close {
            // Dropping the dialog drops its channels, which stops a pairing that is waiting.
            self.sync.dialog = None;
        }
    }
}

impl App {
    /// After the app lock's "Start over": show Settings → Sync and offer to bring the synced data
    /// back, from another device or with the recovery key.
    pub fn restore_after_start_over(&mut self) {
        self.page = crate::app::Page::Settings;
        self.v.settings_section = 4;
        self.sync.dialog = Some(join_dialog(JoinMode::Pair));
    }
}

fn join_dialog(mode: JoinMode) -> Dialog {
    Dialog::Join { mode, server: String::new(), code: String::new(), recovery: String::new(), name: sync::device_name(), main: true, busy: false, check: String::new(), error: String::new(), cancel: None }
}

/// What was typed, in blocks of four joined by dashes, the way codes are shown: `K7P4-QX9M`.
fn grouped(text: &str, max: usize) -> String {
    let raw: Vec<char> = text.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).take(max).collect();
    raw.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// A field for a pairing code or recovery key that puts the dashes in while you type. A pasted
/// `octerm://pair` link is left alone.
fn code_field(ui: &mut Ui, value: &mut String, hint: &str, size: f32, max: usize) -> egui::Response {
    let r = ui.add(w::field(value).hint_text(hint).font(egui::FontId::monospace(size)).desired_width(ui.available_width()));
    if r.changed() && !value.trim_start().starts_with("octerm:") {
        let g = grouped(value, max);
        if g != *value {
            *value = g;
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                let end = egui::text::CCursor::new(value.chars().count());
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                st.store(ui.ctx(), r.id);
            }
        }
    }
    r
}

fn super_group<R>(ui: &mut Ui, pal: &Palette, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.label(RichText::new(title).font(theme::semibold(14.5)).color(pal.text));
    ui.add_space(8.0);
    let r = egui::Frame::new().fill(pal.elevated).stroke(egui::Stroke::new(1.0, pal.border)).corner_radius(12.0).inner_margin(egui::Margin::symmetric(18, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    ui.add_space(22.0);
    r.inner
}

fn step_row(ui: &mut Ui, pal: &Palette, n: &str, title: &str, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 12.0, pal.active);
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n, theme::semibold(12.0), pal.accent);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).size(13.0).color(pal.text));
            if !text.is_empty() {
                ui.add(egui::Label::new(RichText::new(text).size(11.5).color(pal.faint)).wrap());
            }
        });
    });
    ui.add_space(6.0);
}

fn callout(ui: &mut Ui, pal: &Palette, color: Color32, icon: Icon, title: &str, text: &str) {
    egui::Frame::new().fill(color.gamma_multiply(0.12)).stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.35))).corner_radius(10.0).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(ui.painter(), r, icon, color);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).font(theme::semibold(13.0)).color(pal.text));
                ui.add(egui::Label::new(RichText::new(text).size(12.0).color(pal.dim)).wrap());
            });
        });
    });
}

/// A QR code, dark on white with a quiet zone, whatever the theme.
fn paint_qr(ui: &Ui, rect: Rect, data: &str) {
    let Ok(code) = qrcode::QrCode::with_error_correction_level(data.as_bytes(), qrcode::EcLevel::M) else { return };
    let n = code.width();
    let colors = code.to_colors();
    let p = ui.painter();
    // Whole device pixels per module, so the code stays sharp at any scale.
    let ppp = ui.ctx().pixels_per_point();
    let quiet = 3.0;
    let cell = (rect.width() * ppp / (n as f32 + quiet * 2.0)).floor().max(1.0) / ppp;
    let side = cell * n as f32;
    let pad = cell * quiet;
    let tile = Rect::from_center_size(rect.center(), vec2(side + pad * 2.0, side + pad * 2.0));
    p.rect_filled(tile, 10.0, Color32::WHITE);
    let o = tile.min + vec2(pad, pad);
    let origin = egui::pos2((o.x * ppp).round() / ppp, (o.y * ppp).round() / ppp);
    for y in 0..n {
        for x in 0..n {
            if colors[y * n + x] == qrcode::Color::Dark {
                p.rect_filled(Rect::from_min_size(origin + vec2(x as f32 * cell, y as f32 * cell), vec2(cell, cell)), 0.0, Color32::from_rgb(0x0E, 0x11, 0x16));
            }
        }
    }
}

/// Screenshot mode: a signed-in device and the sync dialogs, with made-up data.
pub fn demo(app: &mut App, page: &str, dialog: &str) {
    let now = crate::model::now_ms();
    let on = page == "settings-sync-on" || page == "settings-sync-member" || page == "settings-sync-old" || matches!(dialog, "sync-update" | "sync-delete") || matches!(dialog, "sync-add" | "sync-ask" | "sync-key" | "sync-main" | "sync-remove");
    if on {
        let mut st = SyncState::new("https://octerm-sync.tomi.workers.dev", "dev-a", "Workstation", "demo", &[7u8; 32]);
        st.last_ok = now - 40_000;
        app.sync.state = Some(st);
        let day = 86_400_000;
        app.sync.devices = vec![
            Device { id: "dev-a".into(), name: "Workstation".into(), created: now - 32 * day, seen: now - 40_000, main: true },
            Device { id: "dev-b".into(), name: "ThinkPad X1".into(), created: now - 30 * day, seen: now - 3 * 3_600_000, main: false },
            Device { id: "dev-c".into(), name: "Pixel 9 phone".into(), created: now - 4 * day, seen: now - 2 * day, main: false },
        ];
        app.sync.devices_loaded = true;
        app.sync.last = (2, 1);
        app.sync.server_version = Some(sync::cloudflare::bundled_version());
        if page == "settings-sync-old" {
            app.sync.server_version = Some(1);
        }
        if page == "settings-sync-member" {
            // Seen from the laptop, which is not the main device.
            if let Some(st) = app.sync.state.as_mut() {
                st.device_id = "dev-b".into();
                st.device_name = "ThinkPad X1".into();
            }
        }
    }
    let setup = |existing: bool| Dialog::Setup { token: if existing { "kq3-demo-token".into() } else { String::new() }, name: "Workstation".into(), busy: false, step: String::new(), error: String::new(), existing, confirm_wipe: false };
    app.sync.dialog = match dialog {
        "sync-setup" => Some(setup(false)),
        "sync-existing" => Some(setup(true)),
        "sync-key" => Some(Dialog::RecoveryKey { text: crypto::recovery_text(&[0x5Au8, 0x13, 0xC7, 0x02, 0x9E, 0x44, 0xB1, 0x70, 0x3D, 0xE8, 0x21, 0x96, 0x0F, 0xA4, 0x6B, 0xD2, 0x58, 0x37, 0xEC, 0x81]), saved: false }),
        "sync-join" => {
            let mut d = join_dialog(JoinMode::Pair);
            if let Dialog::Join { server, code, name, .. } = &mut d {
                *server = "tomi".into();
                *code = "K7P4-QX9M".into();
                *name = "ThinkPad X1".into();
            }
            Some(d)
        }
        "sync-join-wait" => {
            let mut d = join_dialog(JoinMode::Pair);
            if let Dialog::Join { busy, check, .. } = &mut d {
                *busy = true;
                *check = "482 913".into();
            }
            Some(d)
        }
        "sync-recover" => Some(join_dialog(JoinMode::Recover)),
        "sync-add" => Some(Dialog::AddDevice { code: "K7P4-QX9M".into(), joined: None, error: String::new(), done: String::new(), decide: None }),
        "sync-remove" => {
            app.v.confirm = Some(crate::dialogs::Confirm::new("Remove Pixel 9 phone from sync?", "It stops syncing at once and has to be added again to come back. The data already on it stays there.", "Remove device", crate::dialogs::ConfirmAction::RemoveDevice("dev-c".into())));
            None
        }
        "sync-update" => Some(Dialog::UpdateServer { token: String::new(), busy: false, step: String::new(), error: String::new() }),
        "sync-delete" => Some(Dialog::DeleteServer { token: String::new(), confirm: String::new(), busy: false, step: String::new(), error: String::new() }),
        "sync-main" => Some(Dialog::MakeMain { to: "dev-b".into(), name: "ThinkPad X1".into(), current: "Workstation".into(), recovery: "5A2C-F0KY".into(), busy: false, error: String::new() }),
        "sync-ask" => Some(Dialog::AddDevice { code: "K7P4-QX9M".into(), joined: Some(("ThinkPad X1".into(), "482 913".into())), error: String::new(), done: String::new(), decide: None }),
        _ => None,
    };
}

#[cfg(test)]
mod tests {
    use super::grouped;

    #[test]
    fn codes_get_their_dashes_while_typing() {
        assert_eq!(grouped("k7p", 8), "K7P");
        assert_eq!(grouped("k7p4", 8), "K7P4", "no dash yet, so backspace can remove it");
        assert_eq!(grouped("k7p4q", 8), "K7P4-Q");
        assert_eq!(grouped("K7P4-", 8), "K7P4", "deleting after the dash takes the dash too");
        assert_eq!(grouped(" k7p4 qx9m ", 8), "K7P4-QX9M");
        assert_eq!(grouped("K7P4-QX9MZZ", 8), "K7P4-QX9M", "extra characters are dropped");
        assert_eq!(grouped("5a2cf0ky9", 32), "5A2C-F0KY-9");
    }
}
