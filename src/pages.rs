//! The other vault pages: keychain, port forwarding, snippets, known hosts and history, with
//! their editors.

use std::sync::atomic::Ordering;

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::app::{Act, App, Job, Page};
use crate::conn::Target;
use crate::dialogs::{Confirm, ConfirmAction};
use crate::icons::{self, Icon};
use crate::keys;
use crate::model::{new_id, now_ms, PfType, PortForward, Snippet};
use crate::motion;
use crate::theme::{self, Palette};
use crate::widgets::{self as w, ToastKind};

#[derive(Clone, PartialEq)]
pub enum KeyMode {
    Generate,
    Import,
    Edit(String),
}

pub struct KeyDialog {
    pub mode: KeyMode,
    pub label: String,
    pub kind: String,
    pub comment: String,
    pub pass: String,
    pub pass2: String,
    pub text: String,
    pub save_pass: bool,
    pub busy: bool,
    pub error: String,
}

impl KeyDialog {
    fn new(mode: KeyMode) -> KeyDialog {
        KeyDialog { mode, label: String::new(), kind: "ED25519".into(), comment: String::new(), pass: String::new(), pass2: String::new(), text: String::new(), save_pass: false, busy: false, error: String::new() }
    }
}

pub struct KeyInstall {
    pub key_id: String,
    pub host_id: Option<String>,
    pub busy: bool,
    pub error: String,
}

pub struct SnippetEditor {
    pub s: Snippet,
    pub is_new: bool,
}

pub struct PfEditor {
    pub pf: PortForward,
    pub is_new: bool,
    pub bind_port: String,
    pub dest_port: String,
    pub error: String,
}

pub struct LogView {
    pub id: String,
    pub text: String,
    pub filter: String,
}

fn row_frame(ui: &mut Ui, pal: &Palette, h: f32) -> (Rect, egui::Response, f32) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let hv = motion::hover(ui, &resp);
    ui.painter().rect(r, 10.0, motion::mix(pal.elevated, pal.hover, hv * 0.6), Stroke::new(1.0, motion::mix(pal.border, pal.border_hi, hv)), StrokeKind::Inside);
    (r, resp, hv)
}

/// Buttons laid out right to left inside a row, at its vertical centre.
fn row_buttons(ui: &mut Ui, r: Rect, width: f32, add: impl FnOnce(&mut Ui)) {
    let br = Rect::from_min_max(pos2(r.right() - width - 12.0, r.top()), pos2(r.right() - 12.0, r.bottom()));
    let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::right_to_left(egui::Align::Center)));
    bui.spacing_mut().item_spacing.x = 2.0;
    add(&mut bui);
}

fn header(ui: &mut Ui, pal: &Palette, title: &str, count: usize, sub: &str, buttons: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        w::page_title(ui, pal, title, Some(count), "");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons);
    });
    if count > 0 && !sub.is_empty() {
        ui.label(egui::RichText::new(sub).size(13.0).color(pal.dim));
    }
    ui.add_space(14.0);
}

impl App {
    // --- keychain -------------------------------------------------------------------------

    pub fn keychain_page(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        let mut gen = false;
        let mut imp = false;
        header(ui, &pal, "Keys", self.db.keys.len(), "SSH keys for signing in without passwords. Private keys are sealed on this device.", |ui| {
            gen = !self.db.keys.is_empty() && w::primary(ui, &pal, Some(Icon::Plus), "Generate key").clicked();
            imp = w::secondary(ui, &pal, Some(Icon::Import), "Import key").clicked();
        });
        if gen {
            self.v.key_dialog = Some(KeyDialog::new(KeyMode::Generate));
        }
        if imp {
            self.v.key_dialog = Some(KeyDialog::new(KeyMode::Import));
        }
        if self.db.keys.is_empty() {
            ui.add_space(40.0);
            self.v.key_search.clear();
            if w::empty_state(ui, &pal, Icon::Key, "No keys yet", "", Some(("Generate key", Icon::Plus))) {
                self.v.key_dialog = Some(KeyDialog::new(KeyMode::Generate));
            }
            return;
        }
        w::search_field(ui, &pal, &mut self.v.key_search, "Search keys", 320.0, "key-search");
        ui.add_space(12.0);
        let q = self.v.key_search.to_lowercase();
        let keys: Vec<_> = self.db.keys.iter().filter(|k| q.is_empty() || k.label.to_lowercase().contains(&q) || k.algorithm.to_lowercase().contains(&q) || k.comment.to_lowercase().contains(&q)).cloned().collect();
        if keys.is_empty() {
            return w::no_matches(ui, &pal, &mut self.v.key_search);
        }
        let mut edit = None;
        let mut del = None;
        let mut install = None;
        egui::ScrollArea::vertical().id_salt("keys").auto_shrink([false, false]).show(ui, |ui| {
            for k in keys.iter() {
                let used = self.db.hosts.iter().filter(|h| h.key_id.as_deref() == Some(&k.id)).count() + self.db.groups.iter().filter(|g| g.key_id.as_deref() == Some(&k.id)).count();
                let (r, resp, _) = row_frame(ui, &pal, 66.0);
                let tr = Rect::from_min_size(r.left_top() + vec2(14.0, 13.0), vec2(40.0, 40.0));
                ui.painter().rect_filled(tr, 11.0, pal.accent_soft);
                icons::paint(ui.painter(), tr.shrink(11.0), Icon::Key, pal.accent);
                let x = tr.right() + 14.0;
                let p = ui.painter();
                let g = p.layout_no_wrap(k.label.clone(), theme::semibold(13.5), pal.text);
                let lw = g.size().x;
                p.galley(pos2(x, r.top() + 14.0), g, pal.text);
                let mut bx = x + lw + 8.0;
                let br = w::paint_badge(p, bx, r.top() + 22.0, &k.algorithm, pal.dim, pal.control, Some(pal.border), None);
                bx = br.right() + 5.0;
                if k.encrypted {
                    w::paint_badge(p, bx, r.top() + 22.0, "passphrase", pal.amber, pal.amber.gamma_multiply(0.12), None, None);
                }
                let fp = format!("{}   ·   {}", k.fingerprint, if used == 0 { "not used yet".to_string() } else { format!("used by {}", used) });
                p.with_clip_rect(Rect::from_min_max(r.min, pos2(r.right() - 200.0, r.bottom()))).text(pos2(x, r.top() + 44.0), Align2::LEFT_CENTER, fp, egui::FontId::monospace(11.5), pal.faint);
                row_buttons(ui, r, 200.0, |ui| {
                    if w::small_icon(ui, &pal, Icon::Trash, "Delete").clicked() {
                        del = Some(k.clone());
                    }
                    if w::small_icon(ui, &pal, Icon::Download, "Save private key to a file").clicked() {
                        if let Some(path) = rfd::FileDialog::new().set_file_name(format!("{}.key", k.label.replace(' ', "_"))).save_file() {
                            match std::fs::write(&path, &k.private) {
                                Ok(_) => self.acts.push(Act::Toast(format!("Saved to {}", path.display()), ToastKind::Success)),
                                Err(e) => self.acts.push(Act::Toast(e.to_string(), ToastKind::Error)),
                            }
                        }
                    }
                    if w::small_icon(ui, &pal, Icon::Send, "Add the public key to a server").clicked() {
                        install = Some(k.id.clone());
                    }
                    if w::small_icon(ui, &pal, Icon::Copy, "Copy public key").clicked() {
                        ui.ctx().copy_text(k.public.clone());
                        self.acts.push(Act::Toast("Public key copied.".into(), ToastKind::Success));
                    }
                });
                if resp.clicked() {
                    edit = Some(k.clone());
                }
                ui.add_space(8.0);
            }
        });
        if let Some(k) = edit {
            let mut d = KeyDialog::new(KeyMode::Edit(k.id.clone()));
            d.label = k.label.clone();
            self.v.key_dialog = Some(d);
        }
        if let Some(k) = del {
            self.v.confirm = Some(Confirm::new("Delete this key?", &format!("\"{}\" will be removed from Octerm and from the servers that use it. Servers keep the public key until you remove it there.", k.label), "Delete key", ConfirmAction::DeleteKey(k.id)));
        }
        if let Some(id) = install {
            self.v.key_install = Some(KeyInstall { key_id: id, host_id: self.db.hosts.first().map(|h| h.id.clone()), busy: false, error: String::new() });
        }
    }

    pub fn key_dialog_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        if self.v.key_dialog.is_none() || !self.asks.is_empty() || self.v.confirm.is_some() {
            return;
        }
        let mut close = false;
        let mut submit = false;
        let edit_key = match &self.v.key_dialog.as_ref().unwrap().mode {
            KeyMode::Edit(id) => self.db.key(id).cloned(),
            _ => None,
        };
        let d = self.v.key_dialog.as_mut().unwrap();
        let (title, sub) = match d.mode {
            KeyMode::Generate => ("Generate a key", "Created on this computer. The private key leaves it only encrypted, if sync is on."),
            KeyMode::Import => ("Import a key", "OpenSSH, PEM (RSA, EC, PKCS#8) and PuTTY .ppk files."),
            KeyMode::Edit(_) => ("Key details", ""),
        };
        let (_, backdrop) = w::modal(ctx, &pal, "key-dialog", 520.0, |ui| {
            if w::dialog_header(ui, &pal, title, sub) {
                close = true;
            }
            ui.add_space(8.0);
            let fw = ui.available_width();
            w::form_label(ui, &pal, "Name");
            ui.add(w::field(&mut d.label).hint_text(if d.mode == KeyMode::Import { "taken from the file when empty" } else { "e.g. work laptop" }).desired_width(fw));
            match d.mode.clone() {
                KeyMode::Generate => {
                    w::form_label(ui, &pal, "Type");
                    let opts: Vec<(String, String)> = keys::KINDS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                    w::select(ui, "key-kind", &mut d.kind, &opts, fw - 14.0);
                    w::form_label(ui, &pal, "Comment");
                    ui.add(w::field(&mut d.comment).hint_text("shown at the end of the public key").desired_width(fw));
                    w::form_label(ui, &pal, "Passphrase (optional)");
                    w::password_field(ui, &pal, &mut d.pass, "leave empty for no passphrase", "kg-pass");
                    if !d.pass.is_empty() {
                        w::form_label(ui, &pal, "Repeat passphrase");
                        w::password_field(ui, &pal, &mut d.pass2, "", "kg-pass2");
                    }
                    if d.kind.starts_with("RSA") {
                        w::hint(ui, &pal, "RSA keys take a few seconds to generate.");
                    }
                }
                KeyMode::Import => {
                    ui.horizontal(|ui| {
                        w::form_label(ui, &pal, "Private key");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if w::link(ui, &pal, "Choose file…").clicked() {
                                let start = dirs_ssh();
                                if let Some(p) = rfd::FileDialog::new().set_directory(start).pick_file() {
                                    match std::fs::read_to_string(&p) {
                                        Ok(t) => {
                                            d.text = t;
                                            if d.label.is_empty() {
                                                d.label = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                            }
                                        }
                                        Err(e) => d.error = e.to_string(),
                                    }
                                }
                            }
                        });
                    });
                    egui::ScrollArea::vertical().max_height(170.0).show(ui, |ui| {
                        ui.add(egui::TextEdit::multiline(&mut d.text).hint_text("-----BEGIN OPENSSH PRIVATE KEY-----").font(egui::FontId::monospace(11.5)).desired_rows(7).desired_width(fw).margin(egui::Margin::symmetric(10, 8)));
                    });
                    w::form_label(ui, &pal, "Passphrase");
                    w::password_field(ui, &pal, &mut d.pass, "only if the key is protected", "ki-pass");
                    if !d.pass.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            w::switch(ui, &pal, &mut d.save_pass, "Remember the passphrase");
                            ui.label(egui::RichText::new("Remember the passphrase").size(12.5).color(pal.dim));
                        });
                    }
                }
                KeyMode::Edit(_) => {
                    if let Some(k) = &edit_key {
                        ui.horizontal(|ui| {
                            w::badge(ui, &k.algorithm, pal.dim, pal.control, Some(pal.border), None);
                            if k.encrypted {
                                w::badge(ui, "passphrase protected", pal.amber, pal.amber.gamma_multiply(0.12), None, None);
                            }
                            ui.label(egui::RichText::new(format!("Added {}", w::fmt_date(k.created))).size(12.0).color(pal.faint));
                        });
                        w::form_label(ui, &pal, "Fingerprint");
                        ui.label(egui::RichText::new(&k.fingerprint).font(egui::FontId::monospace(12.0)).color(pal.text));
                        ui.horizontal(|ui| {
                            w::form_label(ui, &pal, "Public key");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if w::link(ui, &pal, "Copy").clicked() {
                                    ui.ctx().copy_text(k.public.clone());
                                }
                            });
                        });
                        egui::Frame::new().fill(pal.control).stroke(Stroke::new(1.0, pal.border)).corner_radius(8.0).inner_margin(10).show(ui, |ui| {
                            ui.set_width(fw - 20.0);
                            ui.add(egui::Label::new(egui::RichText::new(&k.public).font(egui::FontId::monospace(11.0)).color(pal.dim)).wrap());
                        });
                        if k.encrypted && !k.passphrase.is_empty() {
                            ui.add_space(4.0);
                            if w::link(ui, &pal, "Forget the saved passphrase").clicked() {
                                d.save_pass = true;
                            }
                        }
                    }
                }
            }
            if !d.error.is_empty() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&d.error).color(pal.red).size(12.5));
            }
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if d.busy {
                    w::spinner(ui, &pal, 18.0);
                    ui.label(egui::RichText::new("Working…").color(pal.dim));
                } else {
                    let label = match d.mode {
                        KeyMode::Generate => "Generate",
                        KeyMode::Import => "Import",
                        KeyMode::Edit(_) => "Save",
                    };
                    if w::primary(ui, &pal, None, label).clicked() {
                        submit = true;
                    }
                    if w::ghost(ui, &pal, None, "Cancel").clicked() {
                        close = true;
                    }
                }
            });
        });
        if (backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape))) && !d.busy {
            close = true;
        }
        if submit {
            d.error.clear();
            match d.mode.clone() {
                KeyMode::Generate => {
                    if !d.pass.is_empty() && d.pass != d.pass2 {
                        d.error = "The passphrases do not match.".into();
                        return;
                    }
                    d.busy = true;
                    let (kind, label, comment, pass) = (d.kind.clone(), d.label.clone(), d.comment.clone(), d.pass.clone());
                    let tx = self.jobs_tx.clone();
                    let ctx2 = ctx.clone();
                    std::thread::spawn(move || {
                        let r = keys::generate(&kind, &label, &comment, &pass);
                        let _ = tx.send(Job::KeyGenerated(r));
                        ctx2.request_repaint();
                    });
                }
                KeyMode::Import => match keys::import(&d.label, &d.text, &d.pass, d.save_pass) {
                    Ok(k) => {
                        let fp = k.fingerprint.clone();
                        if self.db.keys.iter().any(|x| x.fingerprint == fp) {
                            d.error = "This key is already saved.".into();
                            return;
                        }
                        let label = k.label.clone();
                        self.db.keys.push(k);
                        self.v.key_dialog = None;
                        self.mark_dirty();
                        self.toast(format!("Key \"{}\" imported.", label), ToastKind::Success);
                    }
                    Err(e) => d.error = e,
                },
                KeyMode::Edit(id) => {
                    let (label, forget) = (d.label.trim().to_string(), d.save_pass);
                    if let Some(k) = self.db.keys.iter_mut().find(|k| k.id == id) {
                        if !label.is_empty() {
                            k.label = label;
                        }
                        if forget {
                            k.passphrase.clear();
                        }
                    }
                    self.v.key_dialog = None;
                    self.mark_dirty();
                }
            }
        } else if close {
            self.v.key_dialog = None;
        }
    }

    pub fn key_install_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        if self.v.key_install.is_none() || !self.asks.is_empty() {
            return;
        }
        let hosts: Vec<(Option<String>, String)> = self.db.hosts.iter().map(|h| (Some(h.id.clone()), format!("{}  ·  {}", h.display_label(), h.endpoint()))).collect();
        let mut close = false;
        let mut go = false;
        let ki = self.v.key_install.as_mut().unwrap();
        let key = self.db.key(&ki.key_id).cloned();
        let Some(key) = key else {
            self.v.key_install = None;
            return;
        };
        let (_, backdrop) = w::modal(ctx, &pal, "key-install", 480.0, |ui| {
            if w::dialog_header(ui, &pal, "Add key to a server", &format!("Appends \"{}\" to ~/.ssh/authorized_keys", key.label)) {
                close = true;
            }
            ui.add_space(8.0);
            if hosts.is_empty() {
                w::hint(ui, &pal, "Add a server first.");
            } else {
                w::form_label(ui, &pal, "Server");
                w::select(ui, "ki-host", &mut ki.host_id, &hosts, ui.available_width() - 14.0);
                w::hint(ui, &pal, "You sign in once with the server's current password or key; afterwards this key works.");
            }
            if !ki.error.is_empty() {
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(&ki.error).color(pal.red).size(12.5)).wrap());
            }
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ki.busy {
                    w::spinner(ui, &pal, 18.0);
                    ui.label(egui::RichText::new("Connecting…").color(pal.dim));
                } else {
                    if w::primary(ui, &pal, Some(Icon::Send), "Add key").clicked() && ki.host_id.is_some() {
                        go = true;
                    }
                    if w::ghost(ui, &pal, None, "Cancel").clicked() {
                        close = true;
                    }
                }
            });
        });
        if (backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape))) && !ki.busy {
            close = true;
        }
        if go {
            let hid = ki.host_id.clone().unwrap_or_default();
            if let Some(h) = self.db.host(&hid).cloned() {
                ki.busy = true;
                ki.error.clear();
                let t = Target::from_host(&self.db, &h);
                let tx = self.jobs_tx.clone();
                keys::install(key.public.clone(), t, self.asker(), move |r| {
                    let _ = tx.send(Job::KeyInstalled(r));
                }, ctx.clone());
            }
        } else if close {
            self.v.key_install = None;
        }
    }

    // --- port forwarding ------------------------------------------------------------------

    pub fn forwards_page(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        let mut new = false;
        header(ui, &pal, "Tunnels", self.db.port_forwards.len(), "Tunnel ports through your servers: reach a remote database locally, expose a local service, or browse through a SOCKS proxy.", |ui| {
            new = !self.db.port_forwards.is_empty() && w::primary(ui, &pal, Some(Icon::Plus), "New rule").clicked();
        });
        if new {
            self.new_forward();
        }
        if self.db.port_forwards.is_empty() {
            ui.add_space(40.0);
            if self.db.hosts.is_empty() {
                if w::empty_state(ui, &pal, Icon::Forward, "Tunnels need a saved server", "", Some(("New server", Icon::Plus))) {
                    self.new_host();
                }
            } else if w::empty_state(ui, &pal, Icon::Forward, "No forwarding rules", "", Some(("New rule", Icon::Plus))) {
                self.new_forward();
            }
            return;
        }
        let total = self.forwards.total_bytes();
        if !self.forwards.running.is_empty() {
            ui.horizontal(|ui| {
                w::status_pill(ui, &format!("{} running", self.forwards.running.len()), pal.green);
                ui.label(egui::RichText::new(format!("{} transferred", w::fmt_bytes(total))).size(12.0).color(pal.dim));
            });
            ui.add_space(10.0);
        }
        let list = self.db.port_forwards.clone();
        let mut toggle: Option<(String, bool)> = None;
        let mut edit = None;
        let mut del = None;
        egui::ScrollArea::vertical().id_salt("pf").auto_shrink([false, false]).show(ui, |ui| {
            for pf in list.iter() {
                let running = self.forwards.is_running(&pf.id);
                let up = self.forwards.is_up(&pf.id);
                let (r, resp, _) = row_frame(ui, &pal, 70.0);
                let (letter, color) = match pf.pf_type {
                    PfType::Local => ("L", pal.accent),
                    PfType::Remote => ("R", pal.blue),
                    PfType::Dynamic => ("D", theme::rgb(0xC98BF0)),
                };
                let tr = Rect::from_min_size(r.left_top() + vec2(14.0, 15.0), vec2(40.0, 40.0));
                ui.painter().rect_filled(tr, 11.0, color.gamma_multiply(0.14));
                ui.painter().text(tr.center(), Align2::CENTER_CENTER, letter, theme::semibold(16.0), color);
                let x = tr.right() + 14.0;
                let p = ui.painter();
                let label = if pf.label.is_empty() { pf.pf_type.name().to_string() } else { pf.label.clone() };
                let g = p.layout_no_wrap(label.clone(), theme::semibold(13.5), pal.text);
                let lw = g.size().x;
                p.galley(pos2(x, r.top() + 15.0), g, pal.text);
                let (st, sc) = if up {
                    ("Running", pal.green)
                } else if running {
                    ("Starting", pal.amber)
                } else if pf.status == "failed" {
                    ("Failed", pal.red)
                } else {
                    ("Stopped", pal.faint)
                };
                w::paint_badge(p, x + lw + 8.0, r.top() + 23.0, st, sc, sc.gamma_multiply(0.12), Some(sc.gamma_multiply(0.3)), Some(sc));
                let host = self.db.host(&pf.host_id).map(|h| h.display_label()).unwrap_or_else(|| "no server".into());
                let mut line = format!("{}   ·   via {}", pf.summary(), host);
                if let Some(rn) = self.forwards.running.get(&pf.id) {
                    line.push_str(&format!("   ·   {} conn, {}", rn.conns.load(Ordering::Relaxed), w::fmt_bytes(rn.bytes.load(Ordering::Relaxed))));
                }
                p.with_clip_rect(Rect::from_min_max(r.min, pos2(r.right() - 170.0, r.bottom()))).text(pos2(x, r.top() + 48.0), Align2::LEFT_CENTER, line, egui::FontId::proportional(12.0), pal.dim);
                row_buttons(ui, r, 160.0, |ui| {
                    if w::small_icon(ui, &pal, Icon::Trash, "Delete").clicked() {
                        del = Some(pf.clone());
                    }
                    if w::small_icon(ui, &pal, Icon::Edit, "Edit").clicked() {
                        edit = Some(pf.clone());
                    }
                    ui.add_space(8.0);
                    let mut on = running;
                    if w::switch(ui, &pal, &mut on, &label).on_hover_text(if running { "Stop" } else { "Start" }).clicked() {
                        toggle = Some((pf.id.clone(), on));
                    }
                });
                if resp.clicked() {
                    edit = Some(pf.clone());
                }
                ui.add_space(8.0);
            }
        });
        if let Some((id, on)) = toggle {
            self.acts.push(if on { Act::StartForward(id) } else { Act::StopForward(id) });
        }
        if let Some(pf) = edit {
            self.v.pf_editor = Some(PfEditor { bind_port: pf.bind_port.to_string(), dest_port: pf.dest_port.to_string(), pf, is_new: false, error: String::new() });
        }
        if let Some(pf) = del {
            self.v.confirm = Some(Confirm::new("Delete this rule?", &format!("\"{}\" will be stopped and removed.", if pf.label.is_empty() { pf.summary() } else { pf.label.clone() }), "Delete rule", ConfirmAction::DeleteForward(pf.id)));
        }
    }

    fn new_forward(&mut self) {
        let mut pf = PortForward::blank();
        pf.host_id = self.db.hosts.first().map(|h| h.id.clone()).unwrap_or_default();
        self.v.pf_editor = Some(PfEditor { bind_port: pf.bind_port.to_string(), dest_port: pf.dest_port.to_string(), pf, is_new: true, error: String::new() });
    }

    pub fn pf_editor_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        if self.v.pf_editor.is_none() || !self.asks.is_empty() || self.v.confirm.is_some() {
            return;
        }
        let hosts: Vec<(String, String)> = self.db.hosts.iter().map(|h| (h.id.clone(), h.display_label())).collect();
        let mut close = false;
        let mut save = false;
        let mut save_start = false;
        let e = self.v.pf_editor.as_mut().unwrap();
        let (_, backdrop) = w::modal(ctx, &pal, "pf-editor", 500.0, |ui| {
            if w::dialog_header(ui, &pal, if e.is_new { "New forwarding rule" } else { "Edit rule" }, "") {
                close = true;
            }
            ui.add_space(6.0);
            let fw = ui.available_width();
            let sel = match e.pf.pf_type {
                PfType::Local => 0,
                PfType::Remote => 1,
                PfType::Dynamic => 2,
            };
            if let Some(i) = w::segmented(ui, &pal, "pf-type", &["Local", "Remote", "Dynamic (SOCKS)"], sel) {
                e.pf.pf_type = [PfType::Local, PfType::Remote, PfType::Dynamic][i].clone();
            }
            ui.add_space(4.0);
            let explain = match e.pf.pf_type {
                PfType::Local => "Connections to a port on this computer are carried to a destination reachable from the server.",
                PfType::Remote => "Connections to a port on the server are carried back to a destination reachable from this computer.",
                PfType::Dynamic => "A SOCKS5 proxy on this computer; every connection exits from the server.",
            };
            w::hint(ui, &pal, explain);
            ui.add_space(6.0);
            w::form_label(ui, &pal, "Label");
            ui.add(w::field(&mut e.pf.label).hint_text("e.g. Postgres on prod").desired_width(fw));
            w::form_label(ui, &pal, "Through server");
            if hosts.is_empty() {
                w::hint(ui, &pal, "Add a server first.");
            } else {
                w::select(ui, "pf-host", &mut e.pf.host_id, &hosts, fw - 14.0);
            }
            let bind_label = match e.pf.pf_type {
                PfType::Remote => "Listen on the server",
                _ => "Listen on this computer",
            };
            w::form_label(ui, &pal, bind_label);
            ui.horizontal(|ui| {
                ui.add(w::field(&mut e.pf.bind_address).desired_width(fw - 110.0));
                ui.label(egui::RichText::new(":").color(pal.dim));
                ui.add(w::field(&mut e.bind_port).desired_width(80.0));
            });
            if e.pf.pf_type != PfType::Dynamic {
                w::form_label(ui, &pal, if e.pf.pf_type == PfType::Local { "Destination (as seen from the server)" } else { "Destination (as seen from this computer)" });
                ui.horizontal(|ui| {
                    ui.add(w::field(&mut e.pf.dest_address).desired_width(fw - 110.0));
                    ui.label(egui::RichText::new(":").color(pal.dim));
                    ui.add(w::field(&mut e.dest_port).desired_width(80.0));
                });
            }
            ui.add_space(4.0);
            w::switch_row(ui, &pal, "Start with Octerm", "Open this tunnel whenever the app starts", &mut e.pf.auto_start);
            if !e.error.is_empty() {
                ui.label(egui::RichText::new(&e.error).color(pal.red).size(12.5));
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if w::primary(ui, &pal, Some(Icon::Play), "Save & start").clicked() {
                    save = true;
                    save_start = true;
                }
                if w::secondary(ui, &pal, None, "Save").clicked() {
                    save = true;
                }
                if w::ghost(ui, &pal, None, "Cancel").clicked() {
                    close = true;
                }
            });
        });
        if backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if save {
            let bp: Option<u16> = e.bind_port.trim().parse().ok();
            let dp: Option<u16> = e.dest_port.trim().parse().ok();
            if e.pf.host_id.is_empty() {
                e.error = "Choose a server.".into();
                return;
            }
            let Some(bp) = bp else {
                e.error = "The listening port must be a number from 1 to 65535.".into();
                return;
            };
            if e.pf.pf_type != PfType::Dynamic && (dp.is_none() || e.pf.dest_address.trim().is_empty()) {
                e.error = "Enter the destination address and port.".into();
                return;
            }
            e.pf.bind_port = bp;
            e.pf.dest_port = dp.unwrap_or(0);
            e.pf.bind_address = if e.pf.bind_address.trim().is_empty() { "127.0.0.1".into() } else { e.pf.bind_address.trim().to_string() };
            e.pf.dest_address = e.pf.dest_address.trim().to_string();
            let pf = e.pf.clone();
            let id = pf.id.clone();
            let was_running = self.forwards.is_running(&id);
            match self.db.port_forwards.iter_mut().find(|p| p.id == id) {
                Some(p) => *p = pf,
                None => self.db.port_forwards.push(pf),
            }
            self.v.pf_editor = None;
            self.mark_dirty();
            if was_running {
                self.stop_forward(&id);
            }
            if save_start || was_running {
                self.start_forward(&id);
            }
        } else if close {
            self.close_editor(crate::dialogs::EditorKind::Forward);
        }
    }

    // --- snippets -------------------------------------------------------------------------

    pub fn snippets_page(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        let mut new = false;
        header(ui, &pal, "Commands", self.db.snippets.len(), "Commands you run often. Use {{name}} for values to fill in when the command runs.", |ui| {
            new = !self.db.snippets.is_empty() && w::primary(ui, &pal, Some(Icon::Plus), "New command").clicked();
        });
        let blank = || Snippet { id: new_id("snip"), label: String::new(), script: String::new(), description: String::new(), created: now_ms(), updated: now_ms() };
        if new {
            self.v.snippet_editor = Some(SnippetEditor { s: blank(), is_new: true });
        }
        if self.db.snippets.is_empty() {
            ui.add_space(40.0);
            self.v.snippet_search.clear();
            if w::empty_state(ui, &pal, Icon::Code, "No commands yet", "", Some(("New command", Icon::Plus))) {
                self.v.snippet_editor = Some(SnippetEditor { s: blank(), is_new: true });
            }
            return;
        }
        w::search_field(ui, &pal, &mut self.v.snippet_search, "Search commands", 320.0, "snip-search");
        ui.add_space(12.0);
        let q = self.v.snippet_search.to_lowercase();
        let list: Vec<Snippet> = self.db.snippets.iter().filter(|s| q.is_empty() || s.label.to_lowercase().contains(&q) || s.script.to_lowercase().contains(&q) || s.description.to_lowercase().contains(&q)).cloned().collect();
        if list.is_empty() {
            return w::no_matches(ui, &pal, &mut self.v.snippet_search);
        }
        let mut edit = None;
        let mut del = None;
        let mut run = None;
        egui::ScrollArea::vertical().id_salt("snips").auto_shrink([false, false]).show(ui, |ui| {
            let avail = ui.available_width();
            let per = ((avail + 12.0) / (330.0 + 12.0)).floor().max(1.0) as usize;
            let cw = (avail - 12.0 * (per as f32 - 1.0)) / per as f32;
            for chunk in list.chunks(per) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for s in chunk {
                        let (r, resp) = ui.allocate_exact_size(vec2(cw, 150.0), Sense::click());
                        let hv = motion::hover(ui, &resp);
                        ui.painter().rect(r, 12.0, motion::mix(pal.elevated, pal.hover, hv * 0.5), Stroke::new(1.0, motion::mix(pal.border, pal.border_hi, hv)), StrokeKind::Inside);
                        let p = ui.painter();
                        icons::paint(p, Rect::from_min_size(r.left_top() + vec2(16.0, 16.0), vec2(16.0, 16.0)), Icon::Code, pal.accent);
                        p.with_clip_rect(r.shrink(4.0)).text(r.left_top() + vec2(40.0, 24.0), Align2::LEFT_CENTER, &s.label, theme::semibold(13.5), pal.text);
                        if !s.description.is_empty() {
                            p.with_clip_rect(r.shrink(4.0)).text(r.left_top() + vec2(16.0, 46.0), Align2::LEFT_CENTER, &s.description, egui::FontId::proportional(12.0), pal.dim);
                        }
                        let code = Rect::from_min_max(r.left_top() + vec2(12.0, 60.0), r.right_bottom() - vec2(12.0, 38.0));
                        p.rect_filled(code, 8.0, pal.control);
                        let preview: String = s.script.lines().take(3).collect::<Vec<_>>().join("\n");
                        let g = p.layout(preview, egui::FontId::monospace(11.5), pal.text, f32::INFINITY);
                        p.with_clip_rect(code.shrink(4.0)).galley(code.min + vec2(10.0, 8.0), g, pal.text);
                        let mut x = r.left() + 14.0;
                        for v in s.variables().iter().take(3) {
                            let br = w::paint_badge(p, x, r.bottom() - 19.0, v, pal.accent, pal.accent_soft, None, None);
                            x = br.right() + 5.0;
                        }
                        let br = Rect::from_min_max(pos2(r.right() - 120.0, r.bottom() - 34.0), pos2(r.right() - 4.0, r.bottom() - 4.0));
                        let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::right_to_left(egui::Align::Center)));
                        bui.spacing_mut().item_spacing.x = 2.0;
                        if w::small_icon(&mut bui, &pal, Icon::Trash, "Delete").clicked() {
                            del = Some(s.clone());
                        }
                        if w::small_icon(&mut bui, &pal, Icon::Copy, "Copy").clicked() {
                            ui.ctx().copy_text(s.script.clone());
                        }
                        if w::small_icon(&mut bui, &pal, Icon::Play, "Run in a session").clicked() {
                            run = Some(s.id.clone());
                        }
                        if resp.clicked() {
                            edit = Some(s.clone());
                        }
                    }
                });
                ui.add_space(12.0);
            }
        });
        if let Some(s) = edit {
            self.v.snippet_editor = Some(SnippetEditor { s, is_new: false });
        }
        if let Some(s) = del {
            self.v.confirm = Some(Confirm::new("Delete this command?", &format!("\"{}\" will be removed.", s.label), "Delete command", ConfirmAction::DeleteSnippet(s.id)));
        }
        if let Some(id) = run {
            self.acts.push(Act::Snippet { id, tab: None });
        }
    }

    pub fn snippet_editor_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        if self.v.snippet_editor.is_none() || !self.asks.is_empty() || self.v.confirm.is_some() {
            return;
        }
        let mut close = false;
        let mut save = false;
        let e = self.v.snippet_editor.as_mut().unwrap();
        let (_, backdrop) = w::modal(ctx, &pal, "snippet-editor", 580.0, |ui| {
            if w::dialog_header(ui, &pal, if e.is_new { "New command" } else { "Edit command" }, "") {
                close = true;
            }
            ui.add_space(6.0);
            let fw = ui.available_width();
            w::form_label(ui, &pal, "Name");
            let r = ui.add(w::field(&mut e.s.label).hint_text("e.g. Restart nginx").desired_width(fw));
            if e.is_new && e.s.label.is_empty() && !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            w::form_label(ui, &pal, "Description");
            ui.add(w::field(&mut e.s.description).hint_text("optional").desired_width(fw));
            w::form_label(ui, &pal, "Script");
            ui.add(egui::TextEdit::multiline(&mut e.s.script).code_editor().hint_text("sudo systemctl restart {{service}}").desired_rows(8).desired_width(fw).margin(egui::Margin::symmetric(10, 8)));
            let vars = e.s.variables();
            if vars.is_empty() {
                w::hint(ui, &pal, "Each line is sent followed by Enter. Write {{name}} for a value you are asked for when it runs.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Variables:").size(12.0).color(pal.dim));
                    for v in vars {
                        w::badge(ui, &v, pal.accent, pal.accent_soft, None, None);
                    }
                });
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if w::primary(ui, &pal, None, "Save").clicked() {
                    save = true;
                }
                if w::ghost(ui, &pal, None, "Cancel").clicked() {
                    close = true;
                }
            });
        });
        if backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if save && !e.s.label.trim().is_empty() && !e.s.script.trim().is_empty() {
            e.s.label = e.s.label.trim().to_string();
            if !e.s.script.ends_with('\n') {
                e.s.script.push('\n');
            }
            e.s.updated = now_ms();
            let s = e.s.clone();
            match self.db.snippets.iter_mut().find(|x| x.id == s.id) {
                Some(x) => *x = s,
                None => self.db.snippets.push(s),
            }
            self.v.snippet_editor = None;
            self.mark_dirty();
        } else if close {
            self.close_editor(crate::dialogs::EditorKind::Snippet);
        }
    }

    // --- known hosts ----------------------------------------------------------------------

    pub fn known_page(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        header(ui, &pal, "Fingerprints", self.db.known_hosts.len(), "Server keys you have trusted. Octerm warns you when a server presents a different key.", |_| {});
        if self.db.known_hosts.is_empty() {
            ui.add_space(40.0);
            self.v.known_search.clear();
            if w::empty_state(ui, &pal, Icon::Shield, "No trusted fingerprints yet", "", Some(("Servers", Icon::Server))) {
                self.acts.push(Act::Page(Page::Hosts));
            }
            return;
        }
        w::search_field(ui, &pal, &mut self.v.known_search, "Search", 320.0, "known-search");
        ui.add_space(12.0);
        let q = self.v.known_search.to_lowercase();
        let mut list: Vec<_> = self.db.known_hosts.iter().filter(|k| q.is_empty() || k.host.to_lowercase().contains(&q) || k.fingerprint.to_lowercase().contains(&q)).cloned().collect();
        if list.is_empty() {
            return w::no_matches(ui, &pal, &mut self.v.known_search);
        }
        list.sort_by(|a, b| a.host.cmp(&b.host));
        let mut del = None;
        egui::ScrollArea::vertical().id_salt("known").auto_shrink([false, false]).show(ui, |ui| {
            for k in list.iter() {
                let (r, _, _) = row_frame(ui, &pal, 60.0);
                let tr = Rect::from_min_size(r.left_top() + vec2(14.0, 12.0), vec2(36.0, 36.0));
                ui.painter().rect_filled(tr, 10.0, pal.green.gamma_multiply(0.12));
                icons::paint(ui.painter(), tr.shrink(10.0), Icon::Shield, pal.green);
                let x = tr.right() + 14.0;
                let p = ui.painter();
                let name = if k.port == 22 { k.host.clone() } else { format!("[{}]:{}", k.host, k.port) };
                let g = p.layout_no_wrap(name, theme::semibold(13.0), pal.text);
                let lw = g.size().x;
                p.galley(pos2(x, r.top() + 12.0), g, pal.text);
                w::paint_badge(p, x + lw + 8.0, r.top() + 20.0, &k.key_type, pal.dim, pal.control, Some(pal.border), None);
                p.with_clip_rect(Rect::from_min_max(r.min, pos2(r.right() - 180.0, r.bottom()))).text(pos2(x, r.top() + 41.0), Align2::LEFT_CENTER, &k.fingerprint, egui::FontId::monospace(11.5), pal.faint);
                p.text(pos2(r.right() - 60.0, r.center().y), Align2::RIGHT_CENTER, if k.added > 0 { format!("added {}", w::ago(k.added)) } else { String::new() }, egui::FontId::proportional(12.0), pal.faint);
                row_buttons(ui, r, 40.0, |ui| {
                    if w::small_icon(ui, &pal, Icon::Trash, "Forget this key").clicked() {
                        del = Some(k.clone());
                    }
                });
                ui.add_space(8.0);
            }
        });
        if let Some(k) = del {
            self.v.confirm = Some(Confirm::new("Forget this server key?", &format!("You will be asked to verify {} again on the next connection.", k.host), "Forget", ConfirmAction::DeleteKnown(k.id)));
        }
    }

    // --- history --------------------------------------------------------------------------

    pub fn history_page(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        let mut clear = false;
        let tab = self.v.history_tab;
        let n = if tab == 0 { self.db.logs.len() } else { self.db.access.len() };
        let sub = if tab == 1 {
            if !self.db.settings.access_log {
                "The access log is off on this computer (Settings → SSH)."
            } else if self.sync.state.is_some() {
                "Who opened which server, from which device and address. Shared with your devices, end-to-end encrypted."
            } else {
                "Who opened which server from this computer, and from which address. Turn on sync to see your other devices too."
            }
        } else if self.db.settings.session_logs {
            "Every session is recorded on this computer. Open one to read or export its transcript."
        } else {
            "Session recording is off (Settings → SSH)."
        };
        header(ui, &pal, "History", n, sub, |ui| {
            if let Some(i) = w::segmented(ui, &pal, "hist-tab", &["Sessions", "Access log"], tab) {
                self.v.history_tab = i;
            }
            if tab == 0 && n > 0 {
                clear = w::ghost(ui, &pal, Some(Icon::Trash), "Clear history").clicked();
            }
        });
        if n == 0 {
            ui.add_space(40.0);
            let (icon, enabled, title, off) = if tab == 1 {
                self.v.access_search.clear();
                (Icon::Shield, self.db.settings.access_log, "No server access recorded", "Access logging is off")
            } else {
                self.v.history_search.clear();
                (Icon::History, self.db.settings.session_logs, "No recorded sessions", "Session recording is off")
            };
            if enabled {
                if w::empty_state(ui, &pal, icon, title, "", Some(("Servers", Icon::Server))) {
                    self.acts.push(Act::Page(Page::Hosts));
                }
            } else if w::empty_state(ui, &pal, icon, off, "", Some(("SSH settings", Icon::Settings))) {
                self.v.settings_section = 2;
                self.acts.push(Act::Page(Page::Settings));
            }
            return;
        }
        if tab == 1 {
            self.access_list(ui);
            return;
        }
        if clear {
            self.v.confirm = Some(Confirm::new("Clear the history?", "Every finished session and its transcript will be deleted from this computer.", "Clear history", ConfirmAction::ClearLogs));
        }
        w::search_field(ui, &pal, &mut self.v.history_search, "Search by server", 320.0, "hist-search");
        ui.add_space(12.0);
        let q = self.v.history_search.to_lowercase();
        let mut list: Vec<_> = self.db.logs.iter().filter(|l| q.is_empty() || l.host_label.to_lowercase().contains(&q)).cloned().collect();
        if list.is_empty() {
            return w::no_matches(ui, &pal, &mut self.v.history_search);
        }
        list.sort_by_key(|l| std::cmp::Reverse(l.started));
        let mut open = None;
        let mut del = None;
        let mut again = None;
        let now = now_ms();
        egui::ScrollArea::vertical().id_salt("hist").auto_shrink([false, false]).show(ui, |ui| {
            let mut last_day = String::new();
            for l in list.iter() {
                let day = chrono::DateTime::from_timestamp_millis(l.started).map(|d| d.with_timezone(&chrono::Local).format("%A, %e %B %Y").to_string()).unwrap_or_default();
                if day != last_day {
                    ui.add_space(6.0);
                    w::section(ui, &pal, &day);
                    ui.add_space(4.0);
                    last_day = day;
                }
                let (r, resp, _) = row_frame(ui, &pal, 54.0);
                let local = l.kind == "local";
                let tr = Rect::from_min_size(r.left_top() + vec2(12.0, 11.0), vec2(32.0, 32.0));
                ui.painter().rect_filled(tr, 9.0, pal.control);
                icons::paint(ui.painter(), tr.shrink(8.0), if local { Icon::Monitor } else { Icon::Terminal }, pal.dim);
                let x = tr.right() + 12.0;
                let p = ui.painter();
                p.text(pos2(x, r.top() + 18.0), Align2::LEFT_CENTER, w::elide(p, &l.host_label, &theme::semibold(13.0), r.width() - 200.0), theme::semibold(13.0), pal.text);
                let time = chrono::DateTime::from_timestamp_millis(l.started).map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default();
                let dur = if l.ended == 0 { "in progress".to_string() } else { w::fmt_duration(l.ended - l.started) };
                let _ = now;
                p.text(pos2(x, r.top() + 37.0), Align2::LEFT_CENTER, format!("{}  ·  {}  ·  {}", time, dur, w::fmt_bytes(l.bytes)), egui::FontId::proportional(12.0), pal.dim);
                row_buttons(ui, r, 110.0, |ui| {
                    if w::small_icon(ui, &pal, Icon::Trash, "Delete").clicked() && l.ended != 0 {
                        del = Some(l.clone());
                    }
                    if !l.host_id.is_empty() && w::small_icon(ui, &pal, Icon::Play, "Connect again").clicked() {
                        again = Some(l.host_id.clone());
                    }
                    if w::small_icon(ui, &pal, Icon::Eye, "Open transcript").clicked() {
                        open = Some(l.id.clone());
                    }
                });
                if resp.clicked() {
                    open = Some(l.id.clone());
                }
                ui.add_space(6.0);
            }
        });
        if let Some(id) = open {
            let raw = crate::lock::read_log(&crate::store::log_path(&id));
            let text = crate::term::plain_text(&raw);
            self.v.log_view = Some(LogView { id, text, filter: String::new() });
        }
        if let Some(l) = del {
            self.v.confirm = Some(Confirm::new("Delete this session?", &format!("The record and transcript of {} will be deleted.", l.host_label), "Delete", ConfirmAction::DeleteLog(l.id)));
        }
        if let Some(h) = again {
            if self.db.host(&h).is_some() {
                self.acts.push(Act::Connect(h));
            }
        }
    }

    /// The access log: every device's openings of every server, newest first.
    fn access_list(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        w::search_field(ui, &pal, &mut self.v.access_search, "Search by server, device or address", 320.0, "acc-search");
        ui.add_space(12.0);
        let q = self.v.access_search.to_lowercase();
        let me = crate::access::device();
        let mut list: Vec<_> = self
            .db
            .access
            .iter()
            .filter(|a| {
                q.is_empty() || [&a.host_label, &a.address, &a.device_name, &a.public_ip, &a.local_ip, &a.server_ip, &a.via].iter().any(|s| s.to_lowercase().contains(&q))
            })
            .cloned()
            .collect();
        if list.is_empty() {
            return w::no_matches(ui, &pal, &mut self.v.access_search);
        }
        list.sort_by_key(|a| std::cmp::Reverse(a.started));
        let mut again = None;
        egui::ScrollArea::vertical().id_salt("acc").auto_shrink([false, false]).show(ui, |ui| {
            let mut last_day = String::new();
            for a in list.iter().take(500) {
                let day = chrono::DateTime::from_timestamp_millis(a.started).map(|d| d.with_timezone(&chrono::Local).format("%A, %e %B %Y").to_string()).unwrap_or_default();
                if day != last_day {
                    ui.add_space(6.0);
                    w::section(ui, &pal, &day);
                    ui.add_space(4.0);
                    last_day = day;
                }
                let (r, resp, _) = row_frame(ui, &pal, 54.0);
                let icon = match a.kind.as_str() {
                    "sftp" | "files" => Icon::Folder,
                    "tunnel" => Icon::Forward,
                    _ => Icon::Terminal,
                };
                let tr = Rect::from_min_size(r.left_top() + vec2(12.0, 11.0), vec2(32.0, 32.0));
                ui.painter().rect_filled(tr, 9.0, pal.control);
                icons::paint(ui.painter(), tr.shrink(8.0), icon, pal.dim);
                let x = tr.right() + 12.0;
                let p = ui.painter();
                let kind = match a.kind.as_str() {
                    "sftp" => "SFTP",
                    "files" => "Files",
                    "tunnel" => "Tunnel",
                    _ => "Terminal",
                };
                let title = p.layout_no_wrap(w::elide(p, &a.host_label, &theme::semibold(13.0), r.width() * 0.4), theme::semibold(13.0), pal.text);
                let tw = title.size().x;
                p.galley(pos2(x, r.top() + 18.0 - title.size().y / 2.0), title, pal.text);
                let mut bx = x + tw + 8.0;
                bx = w::paint_badge(p, bx, r.top() + 18.0, kind, pal.dim, pal.control, Some(pal.border), None).right() + 6.0;
                let this = (!me.0.is_empty() && a.device_id == me.0) || (me.0.is_empty() && a.device_id.is_empty() && a.device_name == me.1);
                let dev = if a.device_name.is_empty() { "Unknown device".to_string() } else { a.device_name.clone() };
                w::paint_badge(p, bx, r.top() + 18.0, &dev, if this { pal.accent } else { pal.text }, pal.control, Some(pal.border), Some(if this { pal.accent } else { pal.dim }));
                let time = chrono::DateTime::from_timestamp_millis(a.started).map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default();
                let dur = if a.cut {
                    "ended unexpectedly".to_string()
                } else if a.ended == 0 {
                    "open now".to_string()
                } else {
                    w::fmt_duration(a.ended - a.started)
                };
                let mut line = format!("{}  ·  {}  ·  {}", time, dur, a.address);
                if !a.via.is_empty() {
                    line.push_str(&format!(" via {}", a.via));
                }
                let from = match (a.public_ip.is_empty(), a.local_ip.is_empty()) {
                    (false, false) => format!("from {} ({})", a.public_ip, crate::access::ip_only(&a.local_ip)),
                    (false, true) => format!("from {}", a.public_ip),
                    (true, false) => format!("from {}", crate::access::ip_only(&a.local_ip)),
                    _ => String::new(),
                };
                if !from.is_empty() {
                    line.push_str(&format!("  ·  {}", from));
                }
                p.text(pos2(x, r.top() + 37.0), Align2::LEFT_CENTER, line, egui::FontId::proportional(12.0), pal.dim);
                let mut tip = format!("{} on {}\n{}", kind, dev, a.address);
                if !a.via.is_empty() {
                    tip.push_str(&format!("\nThrough {}", a.via));
                }
                if !a.server_ip.is_empty() {
                    tip.push_str(&format!("\nConnected to {}", a.server_ip));
                }
                if !a.local_ip.is_empty() {
                    tip.push_str(&format!("\nFrom {} on the device's network", a.local_ip));
                }
                if !a.public_ip.is_empty() {
                    tip.push_str(&format!("\nPublic address {} (as the sync server saw it)", a.public_ip));
                }
                let resp = resp.on_hover_text(tip);
                row_buttons(ui, r, 40.0, |ui| {
                    if !a.host_id.is_empty() && w::small_icon(ui, &pal, Icon::Play, "Connect again").clicked() {
                        again = Some(a.host_id.clone());
                    }
                });
                let _ = resp;
                ui.add_space(6.0);
            }
        });
        if let Some(h) = again {
            if self.db.host(&h).is_some() {
                self.acts.push(Act::Connect(h));
            }
        }
    }

    pub fn log_view_ui(&mut self, ctx: &egui::Context, body: Rect) {
        let pal = self.pal.clone();
        let Some(lv) = self.v.log_view.as_mut() else { return };
        let entry = self.db.logs.iter().find(|l| l.id == lv.id).cloned();
        let mut close = false;
        w::drawer(ctx, &pal, "log-view", body, (body.width() * 0.62).max(560.0), |ui| {
            let title = entry.as_ref().map(|e| e.host_label.clone()).unwrap_or_else(|| "Transcript".into());
            let sub = entry.as_ref().map(|e| format!("{}  ·  {}", w::fmt_date(e.started), if e.ended == 0 { "in progress".into() } else { w::fmt_duration(e.ended - e.started) })).unwrap_or_default();
            if w::dialog_header(ui, &pal, &title, &sub) {
                close = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                w::search_field(ui, &pal, &mut lv.filter, "Show only lines containing…", 300.0, "log-filter");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::secondary(ui, &pal, Some(Icon::Download), "Export").clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_file_name(format!("{}.txt", title.replace(['/', '\\', ':', '@'], "_"))).save_file() {
                            let _ = std::fs::write(p, &lv.text);
                        }
                    }
                    if w::ghost(ui, &pal, Some(Icon::Copy), "Copy").clicked() {
                        ui.ctx().copy_text(lv.text.clone());
                    }
                });
            });
            ui.add_space(8.0);
            let q = lv.filter.to_lowercase();
            let shown: String = if q.is_empty() { lv.text.clone() } else { lv.text.lines().filter(|l| l.to_lowercase().contains(&q)).collect::<Vec<_>>().join("\n") };
            egui::Frame::new().fill(pal.control).stroke(Stroke::new(1.0, pal.border)).corner_radius(10.0).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::both().auto_shrink([false, false]).stick_to_bottom(q.is_empty()).show(ui, |ui| {
                    if shown.trim().is_empty() {
                        ui.label(egui::RichText::new(if lv.text.is_empty() { "No transcript was recorded for this session." } else { "No lines match." }).color(pal.faint));
                    } else {
                        ui.add(egui::Label::new(egui::RichText::new(shown).font(egui::FontId::monospace(12.0)).color(pal.text)).extend());
                    }
                });
            });
        });
        if close || (ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.v.confirm.is_none()) {
            self.v.log_view = None;
        }
        let _ = Color32::TRANSPARENT;
    }
}

fn dirs_ssh() -> std::path::PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from).unwrap_or_default();
    let ssh = home.join(".ssh");
    if ssh.exists() {
        ssh
    } else {
        home
    }
}
