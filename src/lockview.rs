//! The app lock in the interface: the lock screen, auto-lock after idle time, and the password
//! dialogs in Settings → Data. The crypto and the files are in `lock`.
//!
//! Locked at start-up, nothing is loaded until the password is right. Locked later (by hand or
//! after idle minutes), sessions and sync keep running behind the lock screen.

use crate::app::App;
use crate::icons::Icon;
use crate::widgets::{self as w, ToastKind};
use egui::{vec2, Align, Layout, Rect, RichText, Ui};
use std::sync::mpsc;

pub enum LockMsg {
    Unlocked(Result<(), String>),
    Set(Result<(), String>),
    Changed(Result<(), String>),
    Off(Result<(), String>),
}

pub enum LockDialog {
    Set { pw: String, again: String, error: String, busy: bool },
    Change { old: String, pw: String, again: String, error: String, busy: bool },
    Off { pw: String, error: String, busy: bool },
}

pub struct LockUi {
    /// The lock screen is up.
    pub shown: bool,
    /// Locked since start-up: the data is not loaded yet.
    pub booting: bool,
    pub load_error: Option<String>,
    pub password: String,
    pub error: String,
    pub busy: bool,
    pub forgot: bool,
    pub last_input: f64,
    pub dialog: Option<LockDialog>,
    /// Screenshots: draw as if a password were set.
    pub demo_on: bool,
    /// Sealed files are here but `lock.json` is not.
    pub missing: bool,
    tx: mpsc::Sender<LockMsg>,
    rx: mpsc::Receiver<LockMsg>,
}

impl LockUi {
    pub fn new(at_start: bool, missing: bool) -> LockUi {
        let (tx, rx) = mpsc::channel();
        LockUi { shown: at_start, booting: at_start, load_error: None, password: String::new(), error: String::new(), busy: false, forgot: false, last_input: 0.0, dialog: None, demo_on: false, missing, tx, rx }
    }
}

/// Run `job` (slow: it derives a key from a password) off the UI thread.
fn spawn(tx: &mpsc::Sender<LockMsg>, ctx: &egui::Context, job: impl FnOnce() -> LockMsg + Send + 'static) {
    let (tx, ctx) = (tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(job());
        ctx.request_repaint();
    });
}

impl App {
    /// Show the lock screen now (when a password is set).
    pub fn lock_now(&mut self) {
        if crate::lock::enabled() && !self.lock.shown {
            self.lock.shown = true;
            self.lock.password.clear();
            self.lock.error.clear();
            self.lock.forgot = false;
            self.v.confirm = None;
        }
    }

    /// Every frame: results of password work, and the idle timer.
    pub fn lock_tick(&mut self, ctx: &egui::Context, now: f64) {
        while let Ok(m) = self.lock.rx.try_recv() {
            self.lock_msg(m);
        }
        let active = ctx.input(|i| !i.events.is_empty() || i.pointer.is_moving());
        if active || self.lock.last_input == 0.0 {
            self.lock.last_input = now;
        }
        let mins = self.db.settings.lock_minutes;
        if mins > 0 && !self.demo && crate::lock::enabled() && !self.lock.shown {
            let left = mins as f64 * 60.0 - (now - self.lock.last_input);
            if left <= 0.0 {
                self.lock_now();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.min(60.0)));
            }
        }
    }

    fn lock_msg(&mut self, m: LockMsg) {
        match m {
            LockMsg::Unlocked(r) => {
                self.lock.busy = false;
                match r {
                    Ok(()) => {
                        self.lock.password.clear();
                        self.lock.error.clear();
                        if self.lock.booting {
                            self.load_after_unlock();
                        } else {
                            self.lock.shown = false;
                        }
                    }
                    Err(e) => self.lock.error = e,
                }
            }
            LockMsg::Set(r) => self.lock_dialog_done(r, "App password set. Octerm's data on this computer is now encrypted with it."),
            LockMsg::Changed(r) => self.lock_dialog_done(r, "App password changed."),
            LockMsg::Off(r) => self.lock_dialog_done(r, &format!("App password removed. The data is back to {} protection only.", crate::vault::protection_name())),
        }
    }

    fn load_after_unlock(&mut self) {
        match crate::store::load() {
            Ok(db) => {
                self.db = db;
                self.lock.load_error = None;
                self.lock.booting = false;
                self.lock.shown = false;
                self.sync = crate::syncview::SyncUi::new(true);
                self.after_load();
            }
            Err(e) => self.lock.load_error = Some(e),
        }
    }

    fn lock_dialog_done(&mut self, r: Result<(), String>, ok: &str) {
        match r {
            Ok(()) => {
                self.lock.dialog = None;
                self.toast(ok.to_string(), ToastKind::Success);
                // Write the database once more so it carries the new protection.
                self.mark_dirty();
            }
            Err(e) => match self.lock.dialog.as_mut() {
                Some(LockDialog::Set { error, busy, .. }) | Some(LockDialog::Change { error, busy, .. }) | Some(LockDialog::Off { error, busy, .. }) => {
                    *error = e;
                    *busy = false;
                }
                None => {}
            },
        }
    }

    fn unlock_try(&mut self, ctx: &egui::Context) {
        if self.lock.busy || self.lock.password.is_empty() {
            return;
        }
        self.lock.busy = true;
        self.lock.error.clear();
        let pw = std::mem::take(&mut self.lock.password);
        let booting = self.lock.booting;
        spawn(&self.lock.tx, ctx, move || {
            let r = if booting {
                crate::lock::unlock(&pw)
            } else if crate::lock::check(&pw) {
                Ok(())
            } else {
                Err("Wrong password.".into())
            };
            LockMsg::Unlocked(r)
        });
    }

    /// Forgotten password: set the locked data aside and start empty.
    fn lock_start_over(&mut self) {
        match crate::lock::set_aside() {
            Ok(dir) => {
                self.forwards.stop_all();
                self.fwd_access.clear();
                self.tabs.clear();
                self.active = None;
                self.db = crate::model::Db::default();
                self.sync = crate::syncview::SyncUi::new(false);
                self.lock.shown = false;
                self.lock.booting = false;
                self.lock.forgot = false;
                self.lock.missing = false;
                self.lock.error.clear();
                self.dirty = false;
                self.toast(format!("Started over. The locked data was moved to {}.", dir.display()), ToastKind::Info);
                // Bring the synced data back straight away: Settings → Sync with the join dialog open.
                self.restore_after_start_over();
            }
            Err(e) => self.lock.error = format!("Could not move the locked data: {}", e),
        }
    }

    /// The whole window while locked.
    pub fn lock_screen(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let pal = self.pal.clone();
        let screen = ctx.content_rect();
        let top = Rect::from_min_size(screen.min, vec2(screen.width(), 48.0));
        w::title_drag(ui, top, "lock-drag");
        {
            let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(top.shrink2(vec2(12.0, 8.0))).layout(Layout::right_to_left(Align::Center)));
            w::window_buttons(&mut tui, &pal);
        }
        let col = Rect::from_center_size(screen.center(), vec2(340.0, 360.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(col).layout(Layout::top_down(Align::Center)));
        let ui = &mut ui;
        w::logo(ui, &pal, 56.0, pal.window);
        ui.add_space(12.0);
        w::wordmark(ui, &pal, 24.0);
        ui.add_space(18.0);
        if let Some(error) = &self.lock.load_error {
            ui.label(RichText::new("Could not open local data").size(14.0).color(pal.red));
            ui.add(egui::Label::new(format!("{error}\n\nSaving and sync are paused. Check permissions or restore a working copy of {}.", crate::store::db_path().display())).wrap());
            ui.add_space(16.0);
            if w::primary(ui, &pal, Some(Icon::Refresh), "Try again").clicked() {
                self.load_after_unlock();
            }
            return;
        }
        if self.lock.missing {
            ui.label(RichText::new("The lock file is missing").size(14.0).color(pal.red));
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new(format!("Octerm's data is encrypted with an app password, but lock.json, which holds its key, is not in {}. Nothing will be opened or saved until it is back.\n\nPut lock.json back (from a backup or the folder it was moved to) and open Octerm again. Or start over: the encrypted files are moved into a \"locked-…\" folder and Octerm starts empty.", crate::store::data_dir().display())).size(12.5).color(pal.text)).wrap());
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if w::secondary(ui, &pal, None, "Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if w::danger(ui, &pal, Some(Icon::Refresh), "Start over").clicked() {
                    self.lock_start_over();
                }
            });
            if !self.lock.error.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(&self.lock.error).size(12.5).color(pal.red));
            }
            return;
        }
        ui.label(RichText::new(if self.lock.booting { "Enter your app password to open Octerm." } else { "Octerm is locked." }).size(13.0).color(pal.dim));
        ui.add_space(14.0);
        if self.lock.forgot {
            ui.add(egui::Label::new(RichText::new("Without the password the data on this computer cannot be opened. Starting over moves it into a \"locked-…\" folder in the data folder (it opens again if the password comes back) and starts empty. With sync on, join again with your recovery key.").size(12.5).color(pal.text)).wrap());
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(40.0);
                if w::danger(ui, &pal, Some(Icon::Refresh), "Start over").clicked() {
                    self.lock_start_over();
                }
                if w::ghost(ui, &pal, None, "Back").clicked() {
                    self.lock.forgot = false;
                }
            });
            return;
        }
        let r = ui.add_enabled_ui(!self.lock.busy, |ui| w::password_field(ui, &pal, &mut self.lock.password, "App password", "lock-pw")).inner;
        if !self.lock.busy && !r.has_focus() && self.lock.error.is_empty() && self.lock.password.is_empty() {
            r.request_focus();
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(12.0);
        let go = ui
            .horizontal(|ui| {
                let bw = 340.0;
                ui.allocate_ui_with_layout(vec2(bw, 34.0), Layout::left_to_right(Align::Center), |ui| {
                    if self.lock.busy {
                        w::spinner(ui, &pal, 16.0);
                        ui.label(RichText::new("Checking…").size(12.5).color(pal.dim));
                        false
                    } else {
                        let b = w::primary(ui, &pal, Some(Icon::Lock), "Unlock").clicked();
                        // Starting over moves the files away: only before anything has them open.
                        if self.lock.booting && ui.with_layout(Layout::right_to_left(Align::Center), |ui| w::ghost(ui, &pal, None, "Forgot password?").clicked()).inner {
                            self.lock.forgot = true;
                        }
                        b
                    }
                })
                .inner
            })
            .inner;
        if go || enter {
            self.unlock_try(&ctx);
        }
        if !self.lock.error.is_empty() {
            ui.add_space(10.0);
            ui.label(RichText::new(&self.lock.error).size(12.5).color(pal.red));
        }
    }

    /// The password dialogs, drawn over everything.
    pub fn lock_dialogs(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        let Some(d) = self.lock.dialog.as_mut() else { return };
        let busy = matches!(d, LockDialog::Set { busy: true, .. } | LockDialog::Change { busy: true, .. } | LockDialog::Off { busy: true, .. });
        let mut close = false;
        let mut go = false;
        let (title, sub) = match d {
            LockDialog::Set { .. } => ("Set an app password", "Encrypts Octerm's data on this computer"),
            LockDialog::Change { .. } => ("Change the app password", "The data stays as it is"),
            LockDialog::Off { .. } => ("Remove the app password", ""),
        };
        let off_sub = format!("Back to {} protection only", crate::vault::protection_name());
        let sub = if sub.is_empty() { off_sub.as_str() } else { sub };
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let (_, backdrop) = w::modal(ctx, &pal, "lock-dialog", 460.0, |ui| {
            if w::dialog_header(ui, &pal, title, sub) {
                close = true;
            }
            ui.add_space(14.0);
            let label = |ui: &mut Ui, t: &str| {
                ui.label(RichText::new(t).size(12.5).color(pal.dim));
                ui.add_space(4.0);
            };
            let (error, enter) = match d {
                LockDialog::Set { pw, again, error, .. } => {
                    w::hint(ui, &pal, "You will type it each time Octerm starts and after it locks itself. It cannot be recovered: without it the data on this computer is lost (synced data comes back with your recovery key).");
                    ui.add_space(12.0);
                    label(ui, "Password");
                    ui.add_enabled_ui(!busy, |ui| w::password_field(ui, &pal, pw, "At least 8 characters", "lock-set-1"));
                    ui.add_space(10.0);
                    label(ui, "Again");
                    let r = ui.add_enabled_ui(!busy, |ui| w::password_field(ui, &pal, again, "The same password", "lock-set-2")).inner;
                    (error, r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                }
                LockDialog::Change { old, pw, again, error, .. } => {
                    label(ui, "Current password");
                    ui.add_enabled_ui(!busy, |ui| w::password_field(ui, &pal, old, "Current password", "lock-ch-0"));
                    ui.add_space(10.0);
                    label(ui, "New password");
                    ui.add_enabled_ui(!busy, |ui| w::password_field(ui, &pal, pw, "At least 8 characters", "lock-ch-1"));
                    ui.add_space(10.0);
                    label(ui, "Again");
                    let r = ui.add_enabled_ui(!busy, |ui| w::password_field(ui, &pal, again, "The same password", "lock-ch-2")).inner;
                    (error, r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                }
                LockDialog::Off { pw, error, .. } => {
                    w::hint(ui, &pal, &format!("The data files are written without the password layer again. Passwords and keys stay sealed with {}.", crate::vault::protection_name()));
                    ui.add_space(12.0);
                    label(ui, "Current password");
                    let r = ui.add_enabled_ui(!busy, |ui| w::password_field(ui, &pal, pw, "Current password", "lock-off")).inner;
                    (error, r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                }
            };
            if !error.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(error.as_str()).size(12.5).color(pal.red));
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if busy {
                    w::spinner(ui, &pal, 16.0);
                    ui.label(RichText::new("Working…").size(12.5).color(pal.dim));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        let label = match d {
                            LockDialog::Set { .. } => "Set password",
                            LockDialog::Change { .. } => "Change password",
                            LockDialog::Off { .. } => "Remove password",
                        };
                        let b = if matches!(d, LockDialog::Off { .. }) { w::danger(ui, &pal, None, label) } else { w::primary(ui, &pal, Some(Icon::Lock), label) };
                        if b.clicked() || enter {
                            go = true;
                        }
                        if w::ghost(ui, &pal, None, "Cancel").clicked() {
                            close = true;
                        }
                    });
                });
            });
        });
        if (backdrop || esc || close) && !busy {
            self.lock.dialog = None;
            return;
        }
        if !go || busy {
            return;
        }
        let open_logs: Vec<String> = self.db.logs.iter().filter(|l| l.ended == 0).map(|l| l.id.clone()).collect();
        let tx = self.lock.tx.clone();
        match self.lock.dialog.as_mut() {
            Some(LockDialog::Set { pw, again, error, busy }) => {
                if let Some(p) = crate::lock::password_problem(pw, again) {
                    *error = p.into();
                    return;
                }
                // Save first so the newest data is what gets sealed.
                let _ = crate::store::save(&self.db);
                *busy = true;
                error.clear();
                let pw = pw.clone();
                spawn(&tx, ctx, move || LockMsg::Set(crate::lock::enable(&pw, &open_logs)));
            }
            Some(LockDialog::Change { old, pw, again, error, busy }) => {
                if let Some(p) = crate::lock::password_problem(pw, again) {
                    *error = p.into();
                    return;
                }
                *busy = true;
                error.clear();
                let (old, pw) = (old.clone(), pw.clone());
                spawn(&tx, ctx, move || LockMsg::Changed(crate::lock::change(&old, &pw)));
            }
            Some(LockDialog::Off { pw, error, busy }) => {
                let _ = crate::store::save(&self.db);
                *busy = true;
                error.clear();
                let pw = pw.clone();
                spawn(&tx, ctx, move || LockMsg::Off(crate::lock::disable(&pw)));
            }
            None => {}
        }
    }
}
