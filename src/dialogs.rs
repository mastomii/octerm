//! Modal dialogs: questions from connections (host keys, passwords), confirmations, the command
//! palette and running a snippet with variables.

use std::collections::HashSet;

use egui::{pos2, vec2, Align2, Key, Rect, Sense, Stroke, StrokeKind};

use crate::app::{Act, App, Page, TabKind, TabState};
use crate::conn::{Answer, Ask, SecretKind, Target};
use crate::icons::{self, Icon};
use crate::model::Snippet;
use crate::motion;
use crate::theme;
use crate::widgets::{self as w, ToastKind};

pub enum ConfirmAction {
    CloseTab(u64),
    DeleteHost(String),
    DeleteGroup(String),
    DeleteKey(String),
    DeleteSnippet(String),
    DeleteForward(String),
    DeleteKnown(String),
    DeleteLog(String),
    ClearLogs,
    RestoreBackup(Box<crate::model::Db>),
    RemoveDevice(String),
    NewRecoveryKey,
    DiscardEdits(EditorKind),
}

/// The editors that ask before throwing away changes.
#[derive(Clone, Copy, PartialEq)]
pub enum EditorKind {
    Host,
    Group,
    Snippet,
    Forward,
}

pub struct Confirm {
    pub title: String,
    pub text: String,
    pub button: String,
    pub action: ConfirmAction,
}

impl Confirm {
    pub fn new(title: &str, text: &str, button: &str, action: ConfirmAction) -> Confirm {
        Confirm { title: title.into(), text: text.into(), button: button.into(), action }
    }
}

#[derive(Default)]
pub struct CmdPalette {
    pub query: String,
    pub sel: usize,
}

#[derive(Clone)]
enum PAction {
    Connect(String),
    Sftp(String),
    Files(String),
    Quick(Target),
    Local(String),
    Page(Page),
    Snippet(String),
    NewHost,
    Tab(u64),
    Theme,
}

struct PItem {
    icon: Icon,
    title: String,
    sub: String,
    group: &'static str,
    act: PAction,
}

pub struct SnippetRun {
    pub id: String,
    pub vars: Vec<(String, String)>,
    pub targets: HashSet<u64>,
}

impl SnippetRun {
    pub fn new(s: &Snippet, targets: Vec<u64>) -> SnippetRun {
        SnippetRun { id: s.id.clone(), vars: s.variables().into_iter().map(|v| (v, String::new())).collect(), targets: targets.into_iter().collect() }
    }
}

impl App {
    pub fn drawers(&mut self, ctx: &egui::Context, body: Rect) {
        self.track_edits();
        self.host_editor_ui(ctx, body);
        self.log_view_ui(ctx, body);
        self.pf_editor_ui(ctx);
        self.group_editor_ui(ctx);
        self.ssh_import_ui(ctx);
        self.key_dialog_ui(ctx);
        self.key_install_ui(ctx);
        self.snippet_editor_ui(ctx);
    }

    pub fn dialogs(&mut self, ctx: &egui::Context) {
        if !self.asks.is_empty() {
            self.ask_ui(ctx);
            return;
        }
        if self.v.confirm.is_some() {
            self.confirm_ui(ctx);
            return;
        }
        if self.v.snippet_run.is_some() {
            self.snippet_run_ui(ctx);
            return;
        }
        if self.sync.dialog.is_some() {
            self.sync_dialog_ui(ctx);
            return;
        }
        if self.lock.dialog.is_some() {
            self.lock_dialogs(ctx);
            return;
        }
        if self.v.palette.is_some() {
            self.palette_ui(ctx);
        }
    }

    // --- connection questions ------------------------------------------------------------

    fn ask_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        let mut result: Option<(Answer, bool)> = None;
        let Some(a) = self.asks.front_mut() else { return };
        let id = format!("ask-{:p}", a as *const _);
        match &a.ask {
            Ask::HostKey { host, port, key_type, fingerprint, .. } => {
                let changed = a.previous.clone();
                let (host, port, key_type, fingerprint) = (host.clone(), *port, key_type.clone(), fingerprint.clone());
                w::modal(ctx, &pal, &id, 500.0, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                        let c = if changed.is_some() { pal.red } else { pal.accent };
                        ui.painter().rect_filled(r, 10.0, c.gamma_multiply(0.14));
                        icons::paint(ui.painter(), r.shrink(10.0), if changed.is_some() { Icon::Alert } else { Icon::Shield }, c);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(if changed.is_some() { "The host key has changed" } else { "Verify this server" }).font(theme::semibold(17.0)).color(pal.text));
                            ui.label(egui::RichText::new(format!("{}{}", host, if port == 22 { String::new() } else { format!(":{}", port) })).size(12.5).color(pal.dim));
                        });
                    });
                    ui.add_space(12.0);
                    if changed.is_some() {
                        ui.add(egui::Label::new(egui::RichText::new("The server presented a different key than the one saved for it. This happens after a reinstall, but it is also what an attacker in the middle would look like. Continue only if you expected the change.").size(12.5).color(pal.text)).wrap());
                    } else {
                        ui.add(egui::Label::new(egui::RichText::new("This is the first connection to this server. Compare the fingerprint with the one your administrator gave you before trusting it.").size(12.5).color(pal.dim)).wrap());
                    }
                    ui.add_space(12.0);
                    fp_box(ui, &pal, &key_type, &fingerprint, if changed.is_some() { "New key" } else { "Fingerprint" });
                    if let Some(prev) = &changed {
                        ui.add_space(6.0);
                        fp_box(ui, &pal, &key_type, prev, "Saved key");
                    }
                    ui.add_space(18.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let main = if changed.is_some() { w::danger(ui, &pal, Some(Icon::Check), "Replace and connect") } else { w::primary(ui, &pal, Some(Icon::Check), "Trust and connect") };
                        if main.clicked() {
                            result = Some((Answer::Yes, true));
                        }
                        if w::secondary(ui, &pal, None, "Connect once").on_hover_text("Connect without saving the key").clicked() {
                            result = Some((Answer::Yes, false));
                        }
                        if w::ghost(ui, &pal, None, "Cancel").clicked() {
                            result = Some((Answer::No, false));
                        }
                    });
                });
                if ctx.input(|i| i.key_pressed(Key::Escape)) {
                    result = Some((Answer::No, false));
                }
            }
            Ask::Secret { title, prompt, secret, kind, .. } => {
                let (title, prompt, secret, kind) = (title.clone(), prompt.clone(), *secret, kind.clone());
                let can_remember = matches!(kind, SecretKind::Password | SecretKind::Passphrase(_));
                w::modal(ctx, &pal, &id, 440.0, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                        ui.painter().rect_filled(r, 10.0, pal.accent.gamma_multiply(0.14));
                        icons::paint(ui.painter(), r.shrink(10.0), match kind {
                            SecretKind::Username => Icon::User,
                            SecretKind::Passphrase(_) => Icon::Key,
                            _ => Icon::Lock,
                        }, pal.accent);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&title).font(theme::semibold(17.0)).color(pal.text));
                            ui.add(egui::Label::new(egui::RichText::new(&prompt).size(12.5).color(pal.dim)).wrap());
                        });
                    });
                    ui.add_space(14.0);
                    let resp = if secret { w::password_field(ui, &pal, &mut a.input, "", &id) } else { w::text_field(ui, &mut a.input, "") };
                    if !resp.has_focus() && !resp.lost_focus() && ui.input(|i| i.time) > 0.0 {
                        resp.request_focus();
                    }
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if can_remember {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let label = if matches!(kind, SecretKind::Passphrase(_)) { "Remember the passphrase" } else { "Remember the password" };
                            w::switch(ui, &pal, &mut a.remember, label);
                            ui.label(egui::RichText::new(label).size(12.5).color(pal.dim));
                        });
                    }
                    ui.add_space(18.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::primary(ui, &pal, None, "Continue").clicked() || enter {
                            result = Some((Answer::Text(a.input.clone(), a.remember), false));
                        }
                        if w::ghost(ui, &pal, None, "Cancel").clicked() {
                            result = Some((Answer::No, false));
                        }
                    });
                });
                if ctx.input(|i| i.key_pressed(Key::Escape)) {
                    result = Some((Answer::No, false));
                }
            }
        }
        if let Some((ans, trust)) = result {
            self.answer(ans, trust);
        }
    }

    // --- confirmations --------------------------------------------------------------------

    fn confirm_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        let Some(c) = self.v.confirm.as_ref() else { return };
        let (title, text, button) = (c.title.clone(), c.text.clone(), c.button.clone());
        let mut ok = false;
        let mut cancel = false;
        let (_, backdrop) = w::modal(ctx, &pal, "confirm", 420.0, |ui| {
            if w::dialog_header(ui, &pal, &title, "") {
                cancel = true;
            }
            ui.add_space(8.0);
            ui.add(egui::Label::new(egui::RichText::new(&text).size(13.0).color(pal.dim)).wrap());
            ui.add_space(18.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if w::danger(ui, &pal, None, &button).clicked() {
                    ok = true;
                }
                if w::ghost(ui, &pal, None, "Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if backdrop || ctx.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if ok {
            if let Some(c) = self.v.confirm.take() {
                self.exec_confirm(ctx, c.action);
            }
        } else if cancel {
            self.v.confirm = None;
        }
    }

    /// The open editor's contents, to compare with what it held when it opened.
    fn editor_state(&self) -> Option<(EditorKind, String)> {
        let j = |v: serde_json::Result<String>| v.unwrap_or_default();
        if let Some(e) = &self.v.host_editor {
            return Some((EditorKind::Host, j(serde_json::to_string(&(&e.host, &e.tag_buf, &e.env)))));
        }
        if let Some(e) = &self.v.group_editor {
            return Some((EditorKind::Group, j(serde_json::to_string(&e.group))));
        }
        if let Some(e) = &self.v.snippet_editor {
            return Some((EditorKind::Snippet, j(serde_json::to_string(&e.s))));
        }
        if let Some(e) = &self.v.pf_editor {
            return Some((EditorKind::Forward, j(serde_json::to_string(&(&e.pf, &e.bind_port, &e.dest_port)))));
        }
        None
    }

    fn track_edits(&mut self) {
        match self.editor_state() {
            None => self.v.edit_base = None,
            Some((k, fp)) => {
                if self.v.edit_base.as_ref().map(|(b, _)| *b != k).unwrap_or(true) {
                    self.v.edit_base = Some((k, fp));
                }
            }
        }
    }

    fn edits_unsaved(&self, kind: EditorKind) -> bool {
        match (self.editor_state(), &self.v.edit_base) {
            (Some((k, fp)), Some((b, base))) => k == kind && *b == kind && fp != *base,
            _ => false,
        }
    }

    /// Close an editor without saving, asking first if something in it was changed.
    pub fn close_editor(&mut self, kind: EditorKind) {
        if self.edits_unsaved(kind) {
            if self.v.confirm.is_none() {
                self.v.confirm = Some(Confirm::new("Discard your changes?", "What you changed here has not been saved.", "Discard changes", ConfirmAction::DiscardEdits(kind)));
            }
            return;
        }
        self.drop_editor(kind);
    }

    fn drop_editor(&mut self, kind: EditorKind) {
        match kind {
            EditorKind::Host => self.v.host_editor = None,
            EditorKind::Group => self.v.group_editor = None,
            EditorKind::Snippet => self.v.snippet_editor = None,
            EditorKind::Forward => self.v.pf_editor = None,
        }
        self.v.edit_base = None;
    }

    fn exec_confirm(&mut self, ctx: &egui::Context, a: ConfirmAction) {
        match a {
            ConfirmAction::RemoveDevice(id) => self.sync_remove(ctx, id),
            ConfirmAction::NewRecoveryKey => self.sync_renew_recovery(ctx),
            ConfirmAction::DiscardEdits(kind) => self.drop_editor(kind),
            ConfirmAction::CloseTab(id) => self.close_tab(id),
            ConfirmAction::DeleteHost(id) => {
                let label = self.db.host(&id).map(|h| h.display_label()).unwrap_or_default();
                self.db.hosts.retain(|h| h.id != id);
                for h in self.db.hosts.iter_mut() {
                    if h.jump_host_id.as_deref() == Some(&id) {
                        h.jump_host_id = None;
                    }
                }
                for p in self.db.port_forwards.iter_mut() {
                    if p.host_id == id {
                        p.host_id.clear();
                    }
                }
                self.toast(format!("Deleted {}", label), ToastKind::Info);
            }
            ConfirmAction::DeleteGroup(id) => {
                let parent = self.db.group(&id).and_then(|g| g.parent.clone());
                for h in self.db.hosts.iter_mut() {
                    if h.group.as_deref() == Some(&id) {
                        h.group = parent.clone();
                    }
                }
                for g in self.db.groups.iter_mut() {
                    if g.parent.as_deref() == Some(&id) {
                        g.parent = parent.clone();
                    }
                }
                self.db.groups.retain(|g| g.id != id);
                if self.v.group.as_deref() == Some(&id) {
                    self.v.group = parent;
                }
            }
            ConfirmAction::DeleteKey(id) => {
                self.db.keys.retain(|k| k.id != id);
                for h in self.db.hosts.iter_mut() {
                    if h.key_id.as_deref() == Some(&id) {
                        h.key_id = None;
                    }
                }
                for g in self.db.groups.iter_mut() {
                    if g.key_id.as_deref() == Some(&id) {
                        g.key_id = None;
                    }
                }
            }
            ConfirmAction::DeleteSnippet(id) => self.db.snippets.retain(|s| s.id != id),
            ConfirmAction::DeleteForward(id) => {
                self.forwards.stop(&id);
                self.db.port_forwards.retain(|p| p.id != id);
            }
            ConfirmAction::DeleteKnown(id) => self.db.known_hosts.retain(|k| k.id != id),
            ConfirmAction::DeleteLog(id) => {
                let _ = std::fs::remove_file(crate::store::log_path(&id));
                self.db.logs.retain(|l| l.id != id);
                if self.v.log_view.as_ref().map(|l| l.id == id).unwrap_or(false) {
                    self.v.log_view = None;
                }
            }
            ConfirmAction::ClearLogs => {
                let live: HashSet<String> = HashSet::new();
                for l in self.db.logs.iter() {
                    if l.ended != 0 && !live.contains(&l.id) {
                        let _ = std::fs::remove_file(crate::store::log_path(&l.id));
                    }
                }
                self.db.logs.retain(|l| l.ended == 0);
                self.v.log_view = None;
            }
            ConfirmAction::RestoreBackup(db) => {
                if self.demo || self.lock.booting {
                    return;
                }
                if let Err(e) = crate::store::restore(&self.db, &db) {
                    self.toast(e, ToastKind::Error);
                    return;
                }
                self.forwards.stop_all();
                self.db = *db;
                self.local_saved();
                self.sync_after_save(ctx.input(|i| i.time));
                self.toast("Backup restored.", ToastKind::Success);
                return;
            }
        }
        self.mark_dirty();
    }

    // --- command palette ------------------------------------------------------------------

    fn palette_items(&self, q: &str) -> Vec<PItem> {
        let q = q.trim().to_lowercase();
        let mut v = Vec::new();
        let matches = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        if !q.is_empty() {
            if let Some(t) = Target::quick(&q, &self.db) {
                if q.contains('@') || q.contains('.') || q.contains(':') {
                    v.push(PItem { icon: Icon::Bolt, title: format!("Connect to {}", q), sub: "Quick connect".into(), group: "Quick connect", act: PAction::Quick(t) });
                }
            }
        }
        for t in self.tabs.iter() {
            let title = t.title();
            if !q.is_empty() && matches(&title) {
                let kind = match &t.kind {
                    TabKind::Sftp(s) if s.files => "File manager",
                    TabKind::Sftp(_) => "SFTP session",
                    TabKind::Term(x) if x.local.is_some() => "Local terminal",
                    TabKind::Term(_) => "Terminal session",
                };
                v.push(PItem { icon: t.icon(), title: format!("Switch to {}", title), sub: kind.into(), group: "Sessions", act: PAction::Tab(t.id) });
            }
        }
        let mut hosts: Vec<_> = self.db.hosts.iter().collect();
        hosts.sort_by_key(|h| std::cmp::Reverse(h.last_connected));
        for h in hosts {
            let label = h.display_label();
            let hay = format!("{} {} {} {}", label, h.address, h.username, h.tags.join(" "));
            if matches(&hay) {
                v.push(PItem { icon: Icon::Server, title: label, sub: h.endpoint(), group: "Servers", act: PAction::Connect(h.id.clone()) });
            }
        }
        for (id, label) in self.shells.iter() {
            if matches(label) || matches("local terminal shell") {
                v.push(PItem { icon: Icon::Monitor, title: format!("Open {}", label), sub: "Local terminal".into(), group: "Local", act: PAction::Local(id.clone()) });
            }
        }
        for s in self.db.snippets.iter() {
            if !q.is_empty() && (matches(&s.label) || matches(&s.script)) {
                v.push(PItem { icon: Icon::Code, title: format!("Run {}", s.label), sub: s.script.lines().next().unwrap_or("").to_string(), group: "Commands", act: PAction::Snippet(s.id.clone()) });
            }
        }
        for p in [Page::Hosts, Page::Keychain, Page::Forwards, Page::Snippets, Page::KnownHosts, Page::History, Page::Settings] {
            if matches(p.title()) || matches("go to") {
                v.push(PItem { icon: p.icon(), title: format!("Go to {}", p.title()), sub: String::new(), group: "Navigate", act: PAction::Page(p) });
            }
        }
        if matches("new server host add") {
            v.push(PItem { icon: Icon::Plus, title: "New server".into(), sub: String::new(), group: "Actions", act: PAction::NewHost });
        }
        if matches("theme dark light toggle") {
            v.push(PItem { icon: if self.dark { Icon::Sun } else { Icon::Moon }, title: if self.dark { "Switch to light theme".into() } else { "Switch to dark theme".into() }, sub: String::new(), group: "Actions", act: PAction::Theme });
        }
        v
    }

    fn palette_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        let Some(pq) = self.v.palette.as_ref() else { return };
        let mut query = pq.query.clone();
        let mut sel = pq.sel;
        let items = self.palette_items(&query);
        let n = items.len();
        let (up, down, enter, esc) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, Key::ArrowDown), i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if n > 0 {
            if up {
                sel = (sel + n - 1) % n;
            }
            if down {
                sel = (sel + 1) % n;
            }
            sel = sel.min(n - 1);
        }
        let mut chosen: Option<PAction> = None;
        let screen = ctx.content_rect();
        let width = 600.0f32.min(screen.width() - 80.0);
        let t = motion::ease_out(motion::since_shown(ctx, egui::Id::new("palette")) / motion::MEDIUM);
        let area_rect = Rect::from_min_size(pos2(screen.center().x - width / 2.0, screen.top() + 90.0 - (1.0 - t) * 8.0), vec2(width, 0.0));
        let backdrop = egui::Area::new(egui::Id::new("palette-bg")).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, w::window_rounding(ctx), egui::Color32::from_black_alpha(((if pal.dark { 140.0 } else { 60.0 }) * t) as u8));
            resp.clicked()
        });
        egui::Area::new(egui::Id::new("palette")).order(egui::Order::Foreground).fixed_pos(area_rect.min).show(ctx, |ui| {
            ui.set_width(width);
            ui.multiply_opacity(t);
            egui::Frame::new().fill(pal.elevated).stroke(Stroke::new(1.0, pal.border_hi)).corner_radius(14.0).shadow(egui::Shadow { offset: [0, 12], blur: 40, spread: 0, color: egui::Color32::from_black_alpha(90) }).show(ui, |ui| {
                ui.set_width(width);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    icons::show(ui, Icon::Search, 17.0, pal.dim);
                    let te = ui.add(egui::TextEdit::singleline(&mut query).id(egui::Id::new("palette-q")).hint_text("Connect to a server, type user@host, run a command…").frame(egui::Frame::NONE).font(egui::FontId::proportional(15.0)).desired_width(width - 60.0).margin(egui::Margin::symmetric(4, 14)));
                    te.request_focus();
                    if te.changed() {
                        sel = 0;
                    }
                });
                ui.add_space(8.0);
                ui.painter().line_segment([pos2(ui.min_rect().left(), ui.cursor().top()), pos2(ui.min_rect().right(), ui.cursor().top())], Stroke::new(1.0, pal.border));
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                    let mut last_group = "";
                    for (i, it) in items.iter().enumerate() {
                        if it.group != last_group {
                            last_group = it.group;
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add_space(18.0);
                                ui.label(egui::RichText::new(it.group.to_uppercase()).font(theme::semibold(10.5)).color(pal.faint));
                            });
                        }
                        let host = matches!(it.act, PAction::Connect(_));
                        let (r, resp) = ui.allocate_exact_size(vec2(width, if host { 48.0 } else { 40.0 }), Sense::click());
                        let r = r.shrink2(vec2(8.0, 1.0));
                        let on = i == sel;
                        if on {
                            ui.painter().rect_filled(r, 8.0, pal.active);
                            ui.scroll_to_rect(r, None);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(r, 8.0, pal.hover);
                        }
                        let ir = Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), vec2(26.0, 26.0));
                        ui.painter().rect_filled(ir, 7.0, if on { pal.accent_soft } else { pal.control });
                        icons::paint(ui.painter(), ir.shrink(6.0), it.icon, if on { pal.accent } else { pal.dim });
                        if resp.clicked() {
                            chosen = Some(it.act.clone());
                        }
                        if let PAction::Connect(id) = &it.act {
                            let buttons = r.shrink2(vec2(10.0, 0.0));
                            let mut actions = ui.new_child(egui::UiBuilder::new().max_rect(buttons).layout(egui::Layout::right_to_left(egui::Align::Center)));
                            if w::button_sized(&mut actions, &pal, w::Kind::Secondary, None, "SFTP", 28.0).clicked() {
                                chosen = Some(PAction::Sftp(id.clone()));
                            }
                            if w::button_sized(&mut actions, &pal, w::Kind::Secondary, None, "Files", 28.0).clicked() {
                                chosen = Some(PAction::Files(id.clone()));
                            }
                            let p = ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(actions.min_rect().left() - 10.0, r.bottom())));
                            p.text(pos2(r.left() + 46.0, r.center().y - 8.0), Align2::LEFT_CENTER, &it.title, egui::FontId::proportional(13.5), pal.text);
                            p.text(pos2(r.left() + 46.0, r.center().y + 9.0), Align2::LEFT_CENTER, &it.sub, egui::FontId::proportional(12.0), pal.dim);
                        } else {
                            ui.painter().text(pos2(r.left() + 46.0, r.center().y), Align2::LEFT_CENTER, &it.title, egui::FontId::proportional(13.5), pal.text);
                            if !it.sub.is_empty() {
                                ui.painter().text(pos2(r.right() - 12.0, r.center().y), Align2::RIGHT_CENTER, &it.sub, egui::FontId::proportional(12.0), pal.faint);
                            }
                        }
                        if resp.contains_pointer() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                            sel = i;
                        }
                    }
                    if items.is_empty() {
                        ui.add_space(10.0);
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new("No results for this search").size(12.5).color(pal.dim));
                            if w::secondary(ui, &pal, Some(Icon::Close), "Clear search").clicked() {
                                query.clear();
                                sel = 0;
                            }
                        });
                        ui.add_space(10.0);
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    let hints: &[(&str, &str)] = if items.is_empty() {
                        &[("Esc", "close")]
                    } else if matches!(items.get(sel).map(|it| &it.act), Some(PAction::Connect(_))) {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        &[("↑↓", "navigate"), ("Enter", "Terminal"), ("Shift+Enter", "Files"), ("Ctrl+Enter", "SFTP"), ("Esc", "close")]
                    } else {
                        &[("↑↓", "navigate"), ("Enter", "open"), ("Esc", "close")]
                    };
                    for &(k, d) in hints {
                        w::kbd(ui, &pal, k);
                        ui.label(egui::RichText::new(d).size(11.5).color(pal.faint));
                        ui.add_space(8.0);
                    }
                });
                ui.add_space(10.0);
            });
        });
        if enter && n > 0 {
            let mods = ctx.input(|i| i.modifiers);
            chosen = Some(match &items[sel].act {
                PAction::Connect(id) if mods.ctrl => PAction::Sftp(id.clone()),
                PAction::Connect(id) if mods.shift => PAction::Files(id.clone()),
                action => action.clone(),
            });
        }
        if let Some(p) = self.v.palette.as_mut() {
            p.query = query;
            p.sel = sel;
        }
        if esc || backdrop.inner {
            self.v.palette = None;
        }
        if let Some(a) = chosen {
            self.v.palette = None;
            match a {
                PAction::Connect(id) => self.acts.push(Act::Connect(id)),
                PAction::Sftp(id) => self.acts.push(Act::Sftp(id)),
                PAction::Files(id) => self.acts.push(Act::Files(id)),
                PAction::Quick(t) => self.acts.push(Act::ConnectTarget(t)),
                PAction::Local(s) => self.acts.push(Act::Local(s)),
                PAction::Page(p) => self.acts.push(Act::Page(p)),
                PAction::Snippet(id) => self.acts.push(Act::Snippet { id, tab: None }),
                PAction::Tab(id) => {
                    self.active = Some(id);
                    self.focus_active();
                }
                PAction::NewHost => {
                    self.page = Page::Hosts;
                    self.active = None;
                    self.new_host();
                }
                PAction::Theme => {
                    self.db.settings.theme = if self.dark { "light".into() } else { "dark".into() };
                    self.mark_dirty();
                }
            }
        }
    }

    // --- snippets with variables ----------------------------------------------------------

    fn snippet_run_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        let Some(run) = self.v.snippet_run.as_mut() else { return };
        let Some(sn) = self.db.snippets.iter().find(|s| s.id == run.id).cloned() else {
            self.v.snippet_run = None;
            return;
        };
        let terms: Vec<(u64, String, String)> = self
            .tabs
            .iter()
            .filter(|t| matches!(t.kind, TabKind::Term(_)) && t.state() == TabState::Live)
            .map(|t| (t.id, t.title(), match &t.kind { TabKind::Term(x) => x.subtitle.clone(), _ => String::new() }))
            .collect();
        let mut go = false;
        let mut cancel = false;
        let (_, backdrop) = w::modal(ctx, &pal, "snippet-run", 520.0, |ui| {
            if w::dialog_header(ui, &pal, &format!("Run \"{}\"", sn.label), "Fill in the variables and pick the sessions to send it to.") {
                cancel = true;
            }
            ui.add_space(10.0);
            for (name, val) in run.vars.iter_mut() {
                w::form_label(ui, &pal, name);
                ui.add(w::field(val).desired_width(f32::INFINITY));
                ui.add_space(6.0);
            }
            let preview = sn.render(&run.vars);
            w::form_label(ui, &pal, "Command");
            egui::Frame::new().fill(pal.control).stroke(Stroke::new(1.0, pal.border)).corner_radius(8.0).inner_margin(10).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(preview).font(egui::FontId::monospace(12.5)).color(pal.text));
            });
            ui.add_space(10.0);
            w::form_label(ui, &pal, "Send to");
            for (id, title, sub) in terms.iter() {
                let mut on = run.targets.contains(id);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut on, "").changed() {
                        if on {
                            run.targets.insert(*id);
                        } else {
                            run.targets.remove(id);
                        }
                    }
                    ui.label(egui::RichText::new(title).color(pal.text));
                    ui.label(egui::RichText::new(sub).size(12.0).color(pal.faint));
                });
            }
            if terms.is_empty() {
                w::hint(ui, &pal, "No live terminal sessions.");
            }
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let n = run.targets.len();
                if w::primary(ui, &pal, Some(Icon::Send), &if n > 1 { format!("Run in {} sessions", n) } else { "Run".to_string() }).clicked() && n > 0 {
                    go = true;
                }
                if w::ghost(ui, &pal, None, "Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if go {
            let text = sn.render(&run.vars);
            let targets: Vec<u64> = run.targets.iter().copied().collect();
            for t in targets.iter() {
                self.acts.push(Act::Send(*t, text.clone()));
            }
            if let Some(&first) = targets.first() {
                self.active = Some(first);
                self.focus_active();
            }
            self.v.snippet_run = None;
        } else if cancel || backdrop || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.v.snippet_run = None;
        }
    }
}

fn fp_box(ui: &mut egui::Ui, pal: &theme::Palette, key_type: &str, fp: &str, label: &str) {
    egui::Frame::new().fill(pal.control).stroke(Stroke::new(1.0, pal.border)).corner_radius(8.0).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(label.to_uppercase()).font(theme::semibold(10.5)).color(pal.faint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                w::badge(ui, key_type, pal.dim, pal.window, Some(pal.border), None);
            });
        });
        ui.add_space(2.0);
        ui.add(egui::Label::new(egui::RichText::new(fp).font(egui::FontId::monospace(12.5)).color(pal.text)).wrap());
    });
    let _ = StrokeKind::Inside;
}
