//! The settings page: appearance, terminal, SSH defaults, data and backups, about.

use egui::{pos2, vec2, Align2, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::app::App;
use crate::dialogs::{Confirm, ConfirmAction};
use crate::icons::{self, Icon};
use crate::motion;
use crate::scheme;
use crate::theme::{self, Palette};
use crate::widgets::{self as w, ToastKind};

const SECTIONS: &[(&str, Icon)] = &[("Appearance", Icon::Sun), ("Terminal", Icon::Terminal), ("SSH", Icon::Lock), ("Data & backup", Icon::Layers), ("Sync", Icon::Cloud), ("About", Icon::Info)];

fn group<R>(ui: &mut Ui, pal: &Palette, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.label(egui::RichText::new(title).font(theme::semibold(14.5)).color(pal.text));
    ui.add_space(8.0);
    let r = egui::Frame::new().fill(pal.elevated).stroke(Stroke::new(1.0, pal.border)).corner_radius(12.0).inner_margin(egui::Margin::symmetric(18, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    ui.add_space(22.0);
    r.inner
}

/// A labelled row: title and description on the left, the control on the right.
fn row(ui: &mut Ui, pal: &Palette, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    if ui.min_rect().height() > 4.0 {
        let y = ui.cursor().top() + 2.0;
        ui.painter().line_segment([pos2(ui.min_rect().left(), y), pos2(ui.max_rect().right(), y)], Stroke::new(1.0, pal.border.gamma_multiply(0.8)));
        ui.add_space(8.0);
    }
    ui.horizontal(|ui| {
        ui.set_min_height(40.0);
        ui.vertical(|ui| {
            // Leave room for the widest control row (the three app-lock actions).
            ui.set_max_width(ui.available_width() - 300.0);
            ui.label(egui::RichText::new(title).size(13.0).color(pal.text));
            if !desc.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(desc).size(11.5).color(pal.faint)).wrap());
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}

impl App {
    fn settings_nav(&mut self, ui: &mut Ui, nav: Rect) {
        let pal = self.pal.clone();
        let mut nui = ui.new_child(egui::UiBuilder::new().max_rect(nav).layout(egui::Layout::top_down(egui::Align::Min)));
        let mut rects = Vec::new();
        for (i, (name, icon)) in SECTIONS.iter().enumerate() {
            let (r, resp) = nui.allocate_exact_size(vec2(nav.width(), 34.0), Sense::click());
            let on = self.v.settings_section == i;
            let h = motion::hover(&nui, &resp);
            nui.painter().rect_filled(r, 8.0, if on { pal.active } else { pal.hover.gamma_multiply(h) });
            icons::paint(nui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(15.0, 15.0)), *icon, if on { pal.accent } else { pal.dim });
            nui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, *name, if on { theme::semibold(13.0) } else { egui::FontId::proportional(13.0) }, if on { pal.text } else { pal.dim });
            if resp.clicked() {
                self.v.settings_section = i;
            }
            rects.push(r);
        }
        if let Some(r) = rects.get(self.v.settings_section) {
            let y = motion::glide(ui.ctx(), egui::Id::new("set-ind"), r.center().y);
            nui.painter().rect_filled(Rect::from_center_size(pos2(r.left() + 1.5, y), vec2(3.0, 16.0)), 2.0, pal.accent);
        }
    }

    pub fn settings_page(&mut self, ui: &mut Ui) {
        let compact = ui.available_width() < 880.0;
        ui.horizontal(|ui| {
            w::page_title(ui, &self.pal, "Settings", None, "");
            if compact {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let options: Vec<_> = SECTIONS.iter().enumerate().map(|(i, (title, _))| (i, title.to_string())).collect();
                    w::select(ui, "settings-section", &mut self.v.settings_section, &options, 190.0);
                });
            }
        });
        ui.add_space(16.0);
        let mut content = Rect::from_min_max(ui.cursor().min, ui.max_rect().max);
        if !compact {
            let nav = Rect::from_min_size(content.min, vec2(200.0, content.height()));
            self.settings_nav(ui, nav);
            content.min.x = nav.right() + 28.0;
        }
        let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(content).layout(egui::Layout::top_down(egui::Align::Min)));
        let before = self.db.settings.clone();
        egui::ScrollArea::vertical().id_salt(("settings", self.v.settings_section)).auto_shrink([false, false]).show(&mut cui, |ui| {
            ui.set_max_width(ui.available_width().min(760.0));
            match self.v.settings_section {
                0 => self.settings_appearance(ui),
                1 => self.settings_terminal(ui),
                2 => self.settings_ssh(ui),
                3 => self.settings_data(ui),
                4 => self.settings_sync(ui),
                _ => self.settings_about(ui),
            }
        });
        if before != self.db.settings {
            self.mark_dirty();
        }
    }

    fn settings_appearance(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        group(ui, &pal, "Theme", |ui| {
            row(ui, &pal, "Interface", "Dark navy, light, or follow the system", |ui| {
                let sel = match self.db.settings.theme.as_str() {
                    "light" => 1,
                    "system" => 2,
                    _ => 0,
                };
                if let Some(i) = w::segmented(ui, &pal, "theme", &["Dark", "Light", "System"], sel) {
                    self.db.settings.theme = ["dark", "light", "system"][i].into();
                }
            });
        });
        let dark = self.dark;
        group(ui, &pal, "Terminal colours", |ui| {
            w::hint(ui, &pal, "\"Octerm\" follows the interface theme. Servers can override this in their editor.");
            ui.add_space(10.0);
            let names = scheme::names();
            let avail = ui.available_width();
            let per = ((avail + 10.0) / (170.0 + 10.0)).floor().max(1.0) as usize;
            let cw = (avail - 10.0 * (per as f32 - 1.0)) / per as f32;
            for chunk in names.chunks(per) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for name in chunk {
                        let s = scheme::resolve(name, dark);
                        let (r, resp) = ui.allocate_exact_size(vec2(cw, 78.0), Sense::click());
                        let on = self.db.settings.color_scheme == *name;
                        let hv = motion::hover(ui, &resp);
                        let p = ui.painter();
                        let top = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - 26.0));
                        p.rect_filled(top, egui::CornerRadius { nw: 10, ne: 10, ..Default::default() }, scheme::hex(s.bg));
                        p.text(top.left_top() + vec2(10.0, 9.0), Align2::LEFT_TOP, "$ ls -la", egui::FontId::monospace(11.0), scheme::hex(s.fg));
                        for (k, c) in [1usize, 2, 3, 4, 5, 6].iter().enumerate() {
                            p.circle_filled(pos2(top.left() + 14.0 + k as f32 * 13.0, top.bottom() - 11.0), 4.0, scheme::hex(s.ansi[*c]));
                        }
                        p.rect_filled(Rect::from_min_size(pos2(top.right() - 18.0, top.top() + 9.0), vec2(7.0, 13.0)), 1.0, scheme::hex(s.cursor));
                        let bottom = Rect::from_min_max(pos2(r.left(), r.bottom() - 26.0), r.max);
                        p.rect_filled(bottom, egui::CornerRadius { sw: 10, se: 10, ..Default::default() }, pal.control);
                        p.text(pos2(bottom.left() + 10.0, bottom.center().y), Align2::LEFT_CENTER, *name, if on { theme::semibold(12.0) } else { egui::FontId::proportional(12.0) }, if on { pal.text } else { pal.dim });
                        p.rect_stroke(r, 10.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { pal.accent } else { motion::mix(pal.border, pal.border_hi, hv) }), StrokeKind::Inside);
                        if on {
                            icons::paint(p, Rect::from_center_size(pos2(bottom.right() - 14.0, bottom.center().y), vec2(12.0, 12.0)), Icon::Check, pal.accent);
                        }
                        if resp.clicked() {
                            self.db.settings.color_scheme = name.to_string();
                        }
                    }
                });
                ui.add_space(10.0);
            }
        });
    }

    fn settings_terminal(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        let fonts = theme::mono_font_names();
        let dark = self.dark;
        let bold = self.term_bold;
        group(ui, &pal, "Text", |ui| {
            let s = &mut self.db.settings;
            let desc = format!("{} monospace fonts installed on this computer", fonts.len().saturating_sub(1));
            row(ui, &pal, "Font", &desc, |ui| {
                let opts: Vec<(String, String)> = fonts.iter().map(|n| (n.clone(), n.clone())).collect();
                w::select(ui, "font", &mut s.font_family, &opts, 220.0);
            });
            row(ui, &pal, "Size", "Ctrl + and Ctrl − change it from the terminal", |ui| {
                w::slider(ui, &pal, &mut s.font_size, 9.0, 28.0, 0.5, 180.0);
                ui.label(egui::RichText::new(format!("{:.1} pt", s.font_size)).size(12.5).color(pal.dim));
            });
            row(ui, &pal, "Line height", "Space between rows of text", |ui| {
                w::slider(ui, &pal, &mut s.line_height, 1.0, 1.6, 0.05, 180.0);
                ui.label(egui::RichText::new(format!("{:.2}", s.line_height)).size(12.5).color(pal.dim));
            });
            row(ui, &pal, "Bright bold text", "Show bold text in the bright colour variant", |ui| {
                w::switch(ui, &pal, &mut s.brighten_bold_text, "Bright bold text");
            });
            row(ui, &pal, "Highlight keywords", "Colour words like error, warning and ok", |ui| {
                w::switch(ui, &pal, &mut s.keywords_highlighting, "Highlight keywords");
            });
            ui.add_space(8.0);
            // Preview.
            let sch = scheme::resolve(&s.color_scheme, dark);
            let size = s.font_size;
            egui::Frame::new().fill(scheme::hex(sch.bg)).corner_radius(10.0).inner_margin(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let f = theme::term(size);
                let fb = if bold { theme::term_bold(size) } else { f.clone() };
                let c = |i: usize| scheme::hex(sch.ansi[i]);
                let mut job = egui::text::LayoutJob::default();
                let mut add = |t: &str, font: &egui::FontId, col: egui::Color32| job.append(t, 0.0, egui::TextFormat::simple(font.clone(), col));
                add("deploy@web-01", &fb, c(2));
                add(":", &f, scheme::hex(sch.fg));
                add("~/app", &fb, c(4));
                add("$ systemctl status nginx\n", &f, scheme::hex(sch.fg));
                add("● nginx.service", &f, c(2));
                add(" - A high performance web server\n", &f, scheme::hex(sch.fg));
                add("   Active: ", &f, scheme::hex(sch.fg));
                add("active (running)", &fb, c(10));
                add(" since Mon 09:41\n", &f, scheme::hex(sch.fg));
                add("   warning: ", &f, c(3));
                add("worker_connections are not enough", &f, scheme::hex(sch.fg));
                ui.label(job);
            });
        });
        group(ui, &pal, "Cursor", |ui| {
            let s = &mut self.db.settings;
            row(ui, &pal, "Style", "", |ui| {
                let sel = match s.cursor_style.as_str() {
                    "bar" => 1,
                    "underline" => 2,
                    _ => 0,
                };
                if let Some(i) = w::segmented(ui, &pal, "cursor", &["Block", "Bar", "Underline"], sel) {
                    s.cursor_style = ["block", "bar", "underline"][i].into();
                }
            });
            row(ui, &pal, "Blink", "", |ui| {
                w::switch(ui, &pal, &mut s.cursor_blink, "Blink");
            });
        });
        let shells = self.shells.clone();
        group(ui, &pal, "Behaviour", |ui| {
            let s = &mut self.db.settings;
            row(ui, &pal, "Copy on select", "Selected text goes straight to the clipboard", |ui| {
                w::switch(ui, &pal, &mut s.copy_on_select, "Copy on select");
            });
            row(ui, &pal, "Right click pastes", "Instead of opening the context menu (copies when text is selected)", |ui| {
                w::switch(ui, &pal, &mut s.right_click_to_paste, "Right click pastes");
            });
            row(ui, &pal, "Alt acts as Meta", "Alt+key sends Esc+key, for Emacs and readline", |ui| {
                w::switch(ui, &pal, &mut s.option_is_meta, "Alt acts as Meta");
            });
            row(ui, &pal, "Visual bell", "Flash the terminal when a program rings the bell", |ui| {
                w::switch(ui, &pal, &mut s.visual_bell, "Visual bell");
            });
            row(ui, &pal, "Scrollback", "Lines kept per session", |ui| {
                let mut v = s.scrollback.to_string();
                if ui.add(w::field(&mut v).desired_width(90.0)).changed() {
                    s.scrollback = v.trim().parse::<u32>().unwrap_or(s.scrollback).clamp(100, 200_000);
                }
            });
            row(ui, &pal, "Terminal type", "Sent to servers as $TERM", |ui| {
                let opts: Vec<(String, String)> = ["xterm-256color", "xterm", "screen-256color", "vt100"].iter().map(|t| (t.to_string(), t.to_string())).collect();
                w::select(ui, "termtype", &mut s.terminal_emulation_type, &opts, 170.0);
            });
            row(ui, &pal, "Local shell", "Opened with Ctrl+Shift+T", |ui| {
                let opts: Vec<(String, String)> = shells.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
                w::select(ui, "shell", &mut s.local_shell, &opts, 190.0);
            });
        });
    }

    fn settings_ssh(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        group(ui, &pal, "Defaults for new servers", |ui| {
            let s = &mut self.db.settings;
            row(ui, &pal, "Username", "Used when a server has none", |ui| {
                ui.add(w::field(&mut s.default_username).hint_text("ask").desired_width(180.0));
            });
            row(ui, &pal, "Port", "", |ui| {
                let mut v = s.default_port.to_string();
                if ui.add(w::field(&mut v).desired_width(90.0)).changed() {
                    s.default_port = v.trim().parse().unwrap_or(s.default_port);
                }
            });
            row(ui, &pal, "Keep-alive", "Seconds between keep-alive messages (0 = off)", |ui| {
                let mut v = s.keepalive.to_string();
                if ui.add(w::field(&mut v).desired_width(90.0)).changed() {
                    s.keepalive = v.trim().parse().unwrap_or(s.keepalive);
                }
            });
        });
        group(ui, &pal, "Security", |ui| {
            let s = &mut self.db.settings;
            row(ui, &pal, "Post-quantum key exchange", "Prefer ML-KEM and sntrup761 hybrids when the server offers them", |ui| {
                w::switch(ui, &pal, &mut s.pqc_kex_enabled, "Post-quantum key exchange");
            });
        });
        group(ui, &pal, "Sessions", |ui| {
            let s = &mut self.db.settings;
            row(ui, &pal, "Detect the operating system", "Run a harmless command after login to label servers", |ui| {
                w::switch(ui, &pal, &mut s.detect_os, "Detect the operating system");
            });
            row(ui, &pal, "Record sessions", "Keep transcripts on this computer for History", |ui| {
                w::switch(ui, &pal, &mut s.session_logs, "Record sessions");
            });
            row(ui, &pal, "Keep an access log", "Note which server was opened, when, and from which address; shared with your synced devices", |ui| {
                w::switch(ui, &pal, &mut s.access_log, "Keep an access log");
            });
            row(ui, &pal, "Confirm before closing", "Ask before closing a live session", |ui| {
                w::switch(ui, &pal, &mut s.confirm_close, "Confirm before closing");
            });
        });
    }

    fn settings_data(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        let dir = crate::store::data_dir();
        let locked = crate::lock::enabled() || (self.demo && self.lock.demo_on);
        let mut open: Option<crate::lockview::LockDialog> = None;
        let mut lock_now = false;
        let mut changed = false;
        group(ui, &pal, "App password", |ui| {
            if locked {
                row(ui, &pal, "App password is on", "The data on this computer is encrypted with it.", |ui| {
                    if w::danger(ui, &pal, None, "Remove").clicked() {
                        open = Some(crate::lockview::LockDialog::Off { pw: String::new(), error: String::new(), busy: false });
                    }
                    if w::secondary(ui, &pal, None, "Change").clicked() {
                        open = Some(crate::lockview::LockDialog::Change { old: String::new(), pw: String::new(), again: String::new(), error: String::new(), busy: false });
                    }
                    if w::secondary(ui, &pal, Some(Icon::Lock), "Lock now").clicked() {
                        lock_now = true;
                    }
                });
                row(ui, &pal, "Lock after", "When nothing is typed or clicked for this long. Sessions keep running behind the lock.", |ui| {
                    let opts: Vec<(u32, String)> = [(0, "Never".to_string()), (5, "5 minutes".into()), (15, "15 minutes".into()), (30, "30 minutes".into()), (60, "1 hour".into()), (240, "4 hours".into())].to_vec();
                    if w::select(ui, "lock-after", &mut self.db.settings.lock_minutes, &opts, 150.0) {
                        changed = true;
                    }
                });
            } else {
                row(ui, &pal, "Ask for a password", "Encrypt the data on this computer with a password.", |ui| {
                    if w::primary(ui, &pal, Some(Icon::Lock), "Set password").clicked() {
                        open = Some(crate::lockview::LockDialog::Set { pw: String::new(), again: String::new(), error: String::new(), busy: false });
                    }
                });
            }
        });
        if open.is_some() {
            self.lock.dialog = open;
        }
        if lock_now {
            self.lock_now();
        }
        if changed {
            self.mark_dirty();
        }
        group(ui, &pal, "Storage", |ui| {
            row(ui, &pal, "Data folder", &dir.to_string_lossy(), |ui| {
                if w::secondary(ui, &pal, Some(Icon::Folder), "Open").clicked() {
                    w::open_url(&dir.to_string_lossy());
                }
            });
            ui.add_space(4.0);
            w::hint(ui, &pal, crate::vault::protection());
        });
        let mut import = false;
        group(ui, &pal, "Import", |ui| {
            row(ui, &pal, "OpenSSH config", "Servers, users, ports, keys and jump servers from ~/.ssh/config", |ui| {
                import = w::secondary(ui, &pal, Some(Icon::Import), "Import…").clicked();
            });
        });
        if import {
            self.open_ssh_import();
        }
        let mut export = false;
        let mut restore = false;
        group(ui, &pal, "Backup", |ui| {
            row(ui, &pal, "Include secrets", "Passwords and private keys are written in plain text: keep such a file safe", |ui| {
                w::switch(ui, &pal, &mut self.v.backup_secrets, "Include secrets");
            });
            row(ui, &pal, "Export a backup", "Everything Octerm keeps, as one JSON file", |ui| {
                export = w::secondary(ui, &pal, Some(Icon::Download), "Export…").clicked();
            });
            row(ui, &pal, "Restore a backup", "Replaces everything saved now", |ui| {
                restore = w::secondary(ui, &pal, Some(Icon::Upload), "Restore…").clicked();
            });
        });
        if export {
            let name = format!("octerm-backup-{}.json", chrono::Local::now().format("%Y%m%d"));
            if let Some(p) = rfd::FileDialog::new().set_file_name(name).add_filter("JSON", &["json"]).save_file() {
                match crate::store::export_backup(&self.db, &p, self.v.backup_secrets) {
                    Ok(_) => self.toast(format!("Backup saved to {}", p.display()), ToastKind::Success),
                    Err(e) => self.toast(e, ToastKind::Error),
                }
            }
        }
        if restore {
            if let Some(p) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() {
                match crate::store::read_backup(&p) {
                    Ok(db) => {
                        let mut text = format!("{} servers, {} groups, {} keys, {} commands and {} tunnels. This replaces all current data and settings. A copy will be kept in octerm-before-restore.json.",
                            db.hosts.len(), db.groups.len(), db.keys.len(), db.snippets.len(), db.port_forwards.len());
                        if self.sync.state.is_some() {
                            text.push_str(" Changes and deletions will sync to your other devices.");
                        }
                        self.v.confirm = Some(Confirm::new("Restore this backup?", &text, "Restore", ConfirmAction::RestoreBackup(Box::new(db))));
                    }
                    Err(e) => self.toast(e, ToastKind::Error),
                }
            }
        }
    }

    fn settings_about(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            w::logo(ui, &pal, 48.0, pal.content);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                w::wordmark(ui, &pal, 24.0);
                ui.label(egui::RichText::new(format!("Version {}  ·  SSH, SFTP and tunnels", env!("CARGO_PKG_VERSION"))).size(12.5).color(pal.dim));
            });
        });
        ui.add_space(22.0);
        group(ui, &pal, "Updates", |ui| self.updates.settings(ui, &pal, &mut self.db.settings));
        group(ui, &pal, "Keyboard shortcuts", |ui| {
            let list = [
                ("Ctrl Shift P", "Quick connect and command palette"),
                ("Ctrl Shift T", "New local terminal"),
                ("Ctrl Tab / Ctrl Shift Tab", "Next / previous tab"),
                ("Ctrl Shift W", "Close the current tab"),
                ("Ctrl Shift C / V", "Copy / paste in the terminal"),
                ("Ctrl C", "Copy when text is selected, otherwise interrupt"),
                ("Ctrl Shift F", "Find in the scrollback"),
                ("Ctrl + / − / 0", "Terminal font size"),
                ("Shift PgUp / PgDn", "Scroll the terminal"),
                ("Ctrl ,", "Settings"),
                ("Ctrl Shift B", "Show or hide the side menu"),
            ];
            for (k, d) in list {
                ui.horizontal(|ui| {
                    ui.set_min_height(26.0);
                    for part in k.split(" / ") {
                        w::kbd(ui, &pal, part);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(d).size(12.5).color(pal.dim));
                    });
                });
            }
        });
        group(ui, &pal, "Built with", |ui| {
            ui.label(egui::RichText::new("egui, russh, russh-sftp, vt100, portable-pty. Inter font under the SIL Open Font License; wordmark drawn from Outfit.").size(12.5).color(pal.dim));
        });
    }
}
