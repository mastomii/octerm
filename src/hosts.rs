//! The hosts page (groups, grid and list views, search and sort), the host editor drawer, the
//! group editor and importing `~/.ssh/config`.

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::app::{Act, App};
use crate::dialogs::{Confirm, ConfirmAction};
use crate::icons::{self, Icon};
use crate::model::{new_id, now_ms, Group, Host};
use crate::motion;
use crate::sshconfig;
use crate::theme::{self, Palette};
use crate::widgets::{self as w, ToastKind};

pub struct HostEditor {
    pub host: Host,
    pub is_new: bool,
    /// Text typed after the tag chips, not yet a tag.
    pub tag_buf: String,
    pub env: String,
    pub error: String,
    /// The open tab: 0 general, 1 login, 2 advanced.
    pub tab: usize,
}

pub struct GroupEditor {
    pub group: Group,
    pub is_new: bool,
}

pub struct SshImport {
    pub path: String,
    pub entries: Vec<(sshconfig::Entry, bool)>,
    pub error: String,
}

const CARD_W: f32 = 270.0;
const CARD_H: f32 = 86.0;

/// The host's tile: the OS mark once the server has told us its OS, the label's initials
/// before that.
pub fn host_tile(p: &egui::Painter, rect: Rect, pal: &Palette, h: &Host) {
    os_tile(p, rect, pal, &h.os, &h.display_label());
}

/// A tile for `os` (an os-release ID); falls back to the initials of `label`.
pub fn os_tile(p: &egui::Painter, rect: Rect, pal: &Palette, os: &str, label: &str) {
    let fam = crate::osicon::family(os);
    let c = fam.map(crate::osicon::color).unwrap_or(pal.accent);
    let fill = motion::mix(pal.elevated, c, if pal.dark { 0.16 } else { 0.12 });
    let r = rect.width() * 0.28;
    p.rect(rect, r, fill, Stroke::new(1.0, c.gamma_multiply(0.30)), StrokeKind::Inside);
    match fam {
        Some(f) => crate::osicon::paint(p, rect.shrink(rect.width() * 0.22), f, c, fill),
        None => {
            p.text(rect.center(), Align2::CENTER_CENTER, monogram(label), theme::semibold(rect.width() * 0.36), motion::mix(c, pal.text, 0.35));
        }
    }
}

/// Two letters for a tile: the initials of the first two words, or the first two letters.
pub fn monogram(label: &str) -> String {
    let words: Vec<&str> = label.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let m: String = if words.len() >= 2 {
        words.iter().take(2).filter_map(|w| w.chars().next()).flat_map(|c| c.to_uppercase()).collect()
    } else {
        let mut it = label.chars().filter(|c| c.is_alphanumeric());
        let a = it.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        let b = it.next().map(|c| c.to_lowercase().to_string()).unwrap_or_default();
        a + &b
    };
    if m.is_empty() {
        "#".into()
    } else {
        m
    }
}

impl App {
    pub fn new_host(&mut self) {
        let mut h = Host::blank(self.db.settings.default_port);
        h.group = self.v.group.clone();
        self.v.host_editor = Some(HostEditor { host: h, is_new: true, tag_buf: String::new(), env: String::new(), error: String::new(), tab: 0 });
    }

    pub fn edit_host(&mut self, id: &str) {
        if let Some(h) = self.db.host(id).cloned() {
            let env = h.env.iter().map(|(k, v)| format!("{}={}", k, v)).collect::<Vec<_>>().join("\n");
            self.v.host_editor = Some(HostEditor { host: h, is_new: false, tag_buf: String::new(), env, error: String::new(), tab: 0 });
        }
    }

    fn duplicate_host(&mut self, id: &str) {
        if let Some(mut h) = self.db.host(id).cloned() {
            h.id = new_id("host");
            h.label = format!("{} (copy)", h.display_label());
            h.created = now_ms();
            h.updated = h.created;
            h.last_connected = 0;
            self.db.hosts.push(h);
            self.mark_dirty();
        }
    }

    pub fn hosts_page(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();
        // Header.
        ui.horizontal(|ui| {
            w::page_title(ui, &pal, "Servers", Some(self.db.hosts.len()), "");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if w::primary(ui, &pal, Some(Icon::Plus), "New server").clicked() {
                    self.new_host();
                }
                if w::secondary(ui, &pal, Some(Icon::FolderPlus), "New group").clicked() {
                    let g = Group { id: new_id("grp"), name: String::new(), parent: self.v.group.clone(), username: String::new(), port: 0, password: String::new(), key_id: None, jump_host_id: None, created: now_ms() };
                    self.v.group_editor = Some(GroupEditor { group: g, is_new: true });
                }
                if w::icon_button(ui, &pal, Icon::Monitor, "Open a local terminal (Ctrl+Shift+T)").clicked() {
                    let s = self.db.settings.local_shell.clone();
                    self.acts.push(Act::Local(s));
                }
                if w::icon_button(ui, &pal, Icon::Import, "Import from ~/.ssh/config").clicked() {
                    self.open_ssh_import();
                }
            });
        });
        ui.add_space(14.0);

        // Toolbar: search, sort, view.
        ui.horizontal(|ui| {
            w::search_field(ui, &pal, &mut self.v.host_search, "Search servers, addresses, tags", 340.0, "host-search");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let view = if self.db.settings.hosts_view == "list" { 1 } else { 0 };
                if let Some(v) = w::icon_segmented(ui, &pal, "hosts-view", &[(Icon::Grid, "Grid"), (Icon::List, "List")], view) {
                    self.db.settings.hosts_view = if v == 1 { "list".into() } else { "grid".into() };
                    self.mark_dirty();
                }
                ui.add_space(6.0);
                if w::small_icon(ui, &pal, Icon::Sort, if self.db.settings.host_sort.reverse { "Descending" } else { "Ascending" }).clicked() {
                    self.db.settings.host_sort.reverse = !self.db.settings.host_sort.reverse;
                    self.mark_dirty();
                }
                let opts: Vec<(String, String)> = [("Label", "Sort by name"), ("Address", "Sort by address"), ("Recent", "Recently used"), ("Date", "Date added")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                if w::select(ui, "host-sort", &mut self.db.settings.host_sort.by, &opts, 140.0) {
                    self.mark_dirty();
                }
            });
        });
        ui.add_space(14.0);

        let q = self.v.host_search.trim().to_lowercase();
        // Breadcrumb for the current group.
        if q.is_empty() {
            if let Some(gid) = self.v.group.clone() {
                if self.db.group(&gid).is_none() {
                    self.v.group = None;
                } else {
                    let chain: Vec<(String, String)> = self.db.group_chain(&Some(gid.clone())).iter().map(|g| (g.id.clone(), g.name.clone())).collect();
                    ui.horizontal(|ui| {
                        if w::link(ui, &pal, "All servers").clicked() {
                            self.v.group = None;
                        }
                        for (i, (id, name)) in chain.iter().enumerate() {
                            ui.label(egui::RichText::new("›").color(pal.faint));
                            if i + 1 == chain.len() {
                                ui.label(egui::RichText::new(name).font(theme::semibold(13.0)).color(pal.text));
                                if w::small_icon(ui, &pal, Icon::Edit, "Edit group").clicked() {
                                    if let Some(g) = self.db.group(id).cloned() {
                                        self.v.group_editor = Some(GroupEditor { group: g, is_new: false });
                                    }
                                }
                            } else if w::link(ui, &pal, name).clicked() {
                                self.v.group = Some(id.clone());
                            }
                        }
                    });
                    ui.add_space(10.0);
                }
            }
        }

        let groups: Vec<Group> = if q.is_empty() { self.db.groups.iter().filter(|g| g.parent == self.v.group).cloned().collect() } else { self.db.groups.iter().filter(|g| g.name.to_lowercase().contains(&q)).cloned().collect() };
        let hosts: Vec<Host> = self
            .db
            .sorted_hosts()
            .into_iter()
            .filter(|h| {
                if q.is_empty() {
                    h.group == self.v.group
                } else {
                    let hay = format!("{} {} {} {} {} {}", h.display_label(), h.address, h.username, h.tags.join(" "), h.os, self.db.group_name(&h.group)).to_lowercase();
                    q.split_whitespace().all(|t| hay.contains(t))
                }
            })
            .cloned()
            .collect();

        if self.db.hosts.is_empty() && self.db.groups.is_empty() {
            ui.add_space(40.0);
            if w::empty_state(ui, &pal, Icon::Server, "Nothing saved yet", "Add a server to connect with one click. Passwords and keys are sealed with your Windows account before they touch the disk.", Some(("Add your first server", Icon::Plus))) {
                self.new_host();
            }
            ui.add_space(10.0);
            ui.vertical_centered(|ui| {
                if w::link(ui, &pal, "or import servers from ~/.ssh/config").clicked() {
                    self.open_ssh_import();
                }
            });
            return;
        }

        let list = self.db.settings.hosts_view == "list";
        egui::ScrollArea::vertical().id_salt("hosts-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(2.0);
            if !groups.is_empty() {
                w::section(ui, &pal, "Groups");
                ui.add_space(6.0);
                self.group_grid(ui, &groups);
                ui.add_space(18.0);
            }
            if !hosts.is_empty() {
                w::section(ui, &pal, if q.is_empty() { "Servers" } else { "Results" });
                ui.add_space(6.0);
                if list {
                    self.host_list(ui, &hosts);
                } else {
                    self.host_grid(ui, &hosts);
                }
            } else if groups.is_empty() {
                ui.add_space(30.0);
                let (title, text) = if q.is_empty() { ("This group is empty", "Create a server here, or move servers into the group from their editor.") } else { ("No servers match", "Try a part of the name, address, user or a tag.") };
                if w::empty_state(ui, &pal, if q.is_empty() { Icon::Folder } else { Icon::Search }, title, text, if q.is_empty() { Some(("New server", Icon::Plus)) } else { None }) {
                    self.new_host();
                }
            }
            ui.add_space(24.0);
        });
    }

    fn group_grid(&mut self, ui: &mut Ui, groups: &[Group]) {
        let pal = self.pal.clone();
        let avail = ui.available_width();
        let per = ((avail + 12.0) / (CARD_W + 12.0)).floor().max(1.0) as usize;
        let cw = (avail - 12.0 * (per as f32 - 1.0)) / per as f32;
        let mut enter = None;
        let mut edit = None;
        let mut del = None;
        for chunk in groups.chunks(per) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for g in chunk {
                    let (r, resp) = ui.allocate_exact_size(vec2(cw, 58.0), Sense::click());
                    let h = motion::hover(ui, &resp);
                    ui.painter().rect(r, 10.0, motion::mix(pal.elevated, pal.hover, h), Stroke::new(1.0, motion::mix(pal.border, pal.border_hi, h)), StrokeKind::Inside);
                    let ir = Rect::from_center_size(pos2(r.left() + 29.0, r.center().y), vec2(34.0, 34.0));
                    ui.painter().rect_filled(ir, 9.0, pal.accent_soft);
                    icons::paint(ui.painter(), ir.shrink(9.0), Icon::Folder, pal.accent);
                    ui.painter().text(pos2(r.left() + 56.0, r.center().y - 8.0), Align2::LEFT_CENTER, &g.name, theme::semibold(13.5), pal.text);
                    let n = self.db.hosts_in_tree(&g.id);
                    let mut sub = format!("{} server{}", n, if n == 1 { "" } else { "s" });
                    if !g.username.is_empty() {
                        sub.push_str(&format!("  ·  {}", g.username));
                    }
                    ui.painter().text(pos2(r.left() + 56.0, r.center().y + 9.0), Align2::LEFT_CENTER, sub, egui::FontId::proportional(12.0), pal.dim);
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), vec2(14.0, 14.0)), Icon::ChevronRight, pal.faint.gamma_multiply(0.5 + h * 0.5));
                    if resp.clicked() {
                        enter = Some(g.id.clone());
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Open").clicked() {
                            enter = Some(g.id.clone());
                            ui.close();
                        }
                        if ui.button("Edit group…").clicked() {
                            edit = Some(g.clone());
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(egui::RichText::new("Delete group").color(pal.red)).clicked() {
                            del = Some(g.clone());
                            ui.close();
                        }
                    });
                }
            });
            ui.add_space(12.0);
        }
        if let Some(g) = enter {
            self.v.group = Some(g);
            self.v.host_search.clear();
        }
        if let Some(g) = edit {
            self.v.group_editor = Some(GroupEditor { group: g, is_new: false });
        }
        if let Some(g) = del {
            self.v.confirm = Some(Confirm::new("Delete this group?", &format!("\"{}\" will be removed. Its servers and sub-groups move up one level; nothing else is deleted.", g.name), "Delete group", ConfirmAction::DeleteGroup(g.id)));
        }
    }

    fn host_menu(&mut self, ui: &mut Ui, h: &Host, out: &mut Vec<HostAct>) {
        let pal = self.pal.clone();
        if ui.button("Connect").clicked() {
            out.push(HostAct::Connect(h.id.clone()));
            ui.close();
        }
        if ui.button("Browse files").clicked() {
            out.push(HostAct::Files(h.id.clone()));
            ui.close();
        }
        if ui.button("Open SFTP").clicked() {
            out.push(HostAct::Sftp(h.id.clone()));
            ui.close();
        }
        ui.separator();
        if ui.button("Edit…").clicked() {
            out.push(HostAct::Edit(h.id.clone()));
            ui.close();
        }
        if ui.button("Duplicate").clicked() {
            out.push(HostAct::Duplicate(h.id.clone()));
            ui.close();
        }
        if ui.button("Copy address").clicked() {
            ui.ctx().copy_text(h.endpoint());
            ui.close();
        }
        ui.separator();
        if ui.button(egui::RichText::new("Delete").color(pal.red)).clicked() {
            out.push(HostAct::Delete(h.id.clone()));
            ui.close();
        }
    }

    fn apply_host_acts(&mut self, acts: Vec<HostAct>) {
        for a in acts {
            match a {
                HostAct::Connect(id) => self.acts.push(Act::Connect(id)),
                HostAct::Sftp(id) => self.acts.push(Act::Sftp(id)),
                HostAct::Files(id) => self.acts.push(Act::Files(id)),
                HostAct::Edit(id) => self.edit_host(&id),
                HostAct::Duplicate(id) => self.duplicate_host(&id),
                HostAct::Delete(id) => {
                    let label = self.db.host(&id).map(|h| h.display_label()).unwrap_or_default();
                    self.v.confirm = Some(Confirm::new("Delete this server?", &format!("\"{}\" and its saved password will be removed.", label), "Delete server", ConfirmAction::DeleteHost(id)));
                }
            }
        }
    }

    fn host_grid(&mut self, ui: &mut Ui, hosts: &[Host]) {
        let pal = self.pal.clone();
        let avail = ui.available_width();
        let per = ((avail + 12.0) / (CARD_W + 12.0)).floor().max(1.0) as usize;
        let cw = (avail - 12.0 * (per as f32 - 1.0)) / per as f32;
        let mut out = Vec::new();
        let since = motion::since_shown(ui.ctx(), egui::Id::new(("hostgrid", self.v.group.clone())));
        for (ci, chunk) in hosts.chunks(per).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (k, h) in chunk.iter().enumerate() {
                    let idx = ci * per + k;
                    let t = motion::stagger(since, idx.min(16));
                    let (r0, resp) = ui.allocate_exact_size(vec2(cw, CARD_H), Sense::click());
                    let r = r0.translate(vec2(0.0, (1.0 - t) * 6.0));
                    if t < 1.0 {
                        ui.ctx().request_repaint();
                    }
                    let hv = motion::hover(ui, &resp);
                    let pnt = ui.painter().clone();
                    let pnt = { let mut p = pnt; p.set_opacity(t); p };
                    pnt.rect(r, 12.0, motion::mix(pal.elevated, pal.hover, hv * 0.6), Stroke::new(1.0, motion::mix(pal.border, pal.accent.gamma_multiply(0.6), hv)), StrokeKind::Inside);
                    let tr = Rect::from_min_size(r.left_top() + vec2(14.0, 16.0), vec2(40.0, 40.0));
                    host_tile(&pnt, tr, &pal, h);
                    let tx = tr.right() + 12.0;
                    let text_w = r.right() - tx - 40.0;
                    let label = h.display_label();
                    let font = theme::semibold(13.5);
                    let shown = w::elide(&pnt, &label, &font, text_w);
                    let cut = shown != label;
                    let g = pnt.layout_no_wrap(shown, font, pal.text);
                    pnt.galley(pos2(tx, r.top() + 17.0), g, pal.text);
                    if cut {
                        resp.clone().on_hover_text(label);
                    }
                    let eff = self.db.effective(h);
                    let mut sub = eff.endpoint();
                    if eff.username.is_empty() {
                        sub = h.endpoint();
                    }
                    let sub_font = egui::FontId::proportional(12.0);
                    let g = pnt.layout_no_wrap(w::elide(&pnt, &sub, &sub_font, text_w + 30.0), sub_font, pal.dim);
                    pnt.galley(pos2(tx, r.top() + 37.0), g, pal.dim);
                    // Bottom line: tags or last connection.
                    let mut x = tx;
                    let cy = r.bottom() - 17.0;
                    let mut shown = 0;
                    for tag in h.tags.iter().take(3) {
                        let bw = w::tag_width(&pnt, tag);
                        if x + bw > r.right() - 12.0 {
                            break;
                        }
                        w::paint_tag(&pnt, &pal, x, cy, tag);
                        x += bw + 5.0;
                        shown += 1;
                    }
                    if shown == 0 {
                        let txt = if h.last_connected > 0 { format!("Used {}", w::ago(h.last_connected)) } else { "Never connected".to_string() };
                        pnt.text(pos2(tx, cy), Align2::LEFT_CENTER, txt, egui::FontId::proportional(11.5), pal.faint);
                    }
                    if h.key_id.is_some() {
                        icons::paint(&pnt, Rect::from_center_size(pos2(r.right() - 20.0, cy), vec2(13.0, 13.0)), Icon::Key, pal.faint);
                    }
                    // Hover actions.
                    let er = Rect::from_center_size(pos2(r.right() - 22.0, r.top() + 22.0), vec2(26.0, 26.0));
                    let fr = er.translate(vec2(-30.0, 0.0));
                    let mut on_edit = false;
                    let mut on_files = false;
                    if resp.hovered() || hv > 0.01 {
                        let eh = ui.rect_contains_pointer(er);
                        let fh = ui.rect_contains_pointer(fr);
                        on_edit = eh;
                        on_files = fh;
                        pnt.rect_filled(fr, 7.0, if fh { pal.active } else { pal.control.gamma_multiply(hv) });
                        icons::paint(&pnt, fr.shrink(7.0), Icon::Folder, if fh { pal.text } else { pal.dim.gamma_multiply(hv) });
                        pnt.rect_filled(er, 7.0, if eh { pal.active } else { pal.control.gamma_multiply(hv) });
                        icons::paint(&pnt, er.shrink(7.0), Icon::Edit, if eh { pal.text } else { pal.dim.gamma_multiply(hv) });
                    }
                    if resp.clicked() {
                        if on_edit {
                            out.push(HostAct::Edit(h.id.clone()));
                        } else if on_files {
                            out.push(HostAct::Files(h.id.clone()));
                        } else {
                            out.push(HostAct::Connect(h.id.clone()));
                        }
                    }
                    let resp = resp.on_hover_text(if on_edit { "Edit".to_string() } else if on_files { "Browse files".to_string() } else { format!("Connect to {}", h.endpoint()) });
                    resp.context_menu(|ui| self.host_menu(ui, h, &mut out));
                }
            });
            ui.add_space(12.0);
        }
        self.apply_host_acts(out);
    }

    fn host_list(&mut self, ui: &mut Ui, hosts: &[Host]) {
        let pal = self.pal.clone();
        let mut out = Vec::new();
        let full_w = ui.available_width();
        let head = |ui: &mut Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(full_w, 26.0), Sense::hover());
            let f = theme::semibold(10.5);
            let p = ui.painter();
            p.text(pos2(r.left() + 56.0, r.center().y), Align2::LEFT_CENTER, "NAME", f.clone(), pal.faint);
            p.text(pos2(r.left() + full_w * 0.36, r.center().y), Align2::LEFT_CENTER, "ADDRESS", f.clone(), pal.faint);
            p.text(pos2(r.left() + full_w * 0.62, r.center().y), Align2::LEFT_CENTER, "TAGS", f.clone(), pal.faint);
            p.text(pos2(r.right() - 120.0, r.center().y), Align2::LEFT_CENTER, "LAST USED", f, pal.faint);
        };
        head(ui);
        for h in hosts.iter() {
            let (r, resp) = ui.allocate_exact_size(vec2(full_w, 48.0), Sense::click());
            let hv = motion::hover(ui, &resp);
            ui.painter().rect_filled(r, 8.0, pal.hover.gamma_multiply(hv));
            ui.painter().line_segment([pos2(r.left() + 8.0, r.bottom()), pos2(r.right() - 8.0, r.bottom())], Stroke::new(1.0, pal.border.gamma_multiply(0.7)));
            host_tile(ui.painter(), Rect::from_center_size(pos2(r.left() + 28.0, r.center().y), vec2(30.0, 30.0)), &pal, h);
            let p = ui.painter();
            let label = h.display_label();
            let name_font = theme::semibold(13.0);
            let shown = w::elide(p, &label, &name_font, full_w * 0.35 - 64.0);
            if shown != label {
                resp.clone().on_hover_text(&label);
            }
            p.text(pos2(r.left() + 56.0, r.center().y), Align2::LEFT_CENTER, shown, name_font, pal.text);
            let end_font = egui::FontId::proportional(12.5);
            p.text(pos2(r.left() + full_w * 0.36, r.center().y), Align2::LEFT_CENTER, w::elide(p, &self.db.effective(h).endpoint(), &end_font, full_w * 0.25 - 8.0), end_font, pal.dim);
            let mut x = r.left() + full_w * 0.62;
            for tag in h.tags.iter().take(3) {
                let bw = w::tag_width(p, tag);
                if x + bw > r.right() - 130.0 {
                    break;
                }
                w::paint_tag(p, &pal, x, r.center().y, tag);
                x += bw + 5.0;
            }
            p.text(pos2(r.right() - 120.0, r.center().y), Align2::LEFT_CENTER, if h.last_connected > 0 { w::ago(h.last_connected) } else { "—".into() }, egui::FontId::proportional(12.0), pal.faint);
            let er = Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), vec2(26.0, 26.0));
            let eh = ui.rect_contains_pointer(er);
            if hv > 0.01 {
                ui.painter().rect_filled(er, 7.0, if eh { pal.active } else { Color32::TRANSPARENT });
                icons::paint(ui.painter(), er.shrink(7.0), Icon::Edit, pal.dim.gamma_multiply(hv));
            }
            if resp.clicked() {
                out.push(if eh { HostAct::Edit(h.id.clone()) } else { HostAct::Connect(h.id.clone()) });
            }
            resp.context_menu(|ui| self.host_menu(ui, h, &mut out));
        }
        self.apply_host_acts(out);
    }

    // --- host editor ------------------------------------------------------------------------

    pub fn host_editor_ui(&mut self, ctx: &egui::Context, _body: Rect) {
        let pal = self.pal.clone();
        if self.v.host_editor.is_none() {
            return;
        }
        let keys: Vec<(Option<String>, String)> = std::iter::once((None, "None: password or agent".to_string())).chain(self.db.keys.iter().map(|k| (Some(k.id.clone()), format!("{}  ·  {}", k.label, k.algorithm)))).collect();
        let groups: Vec<(Option<String>, String)> = std::iter::once((None, "No group".to_string())).chain(self.db.groups.iter().map(|g| (Some(g.id.clone()), self.db.group_path(&Some(g.id.clone()))))).collect();
        let editing_id = self.v.host_editor.as_ref().map(|e| e.host.id.clone()).unwrap_or_default();
        let jumps: Vec<(Option<String>, String)> = std::iter::once((None, "Direct connection".to_string())).chain(self.db.hosts.iter().filter(|h| h.id != editing_id).map(|h| (Some(h.id.clone()), h.display_label()))).collect();
        let schemes: Vec<(String, String)> = std::iter::once((String::new(), "Default".to_string())).chain(crate::scheme::names().into_iter().map(|n| (n.to_string(), n.to_string()))).collect();
        let mut known_tags: Vec<String> = self.db.hosts.iter().flat_map(|h| h.tags.iter().cloned()).collect();
        known_tags.sort_by_key(|t| t.to_lowercase());
        known_tags.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let mut save = false;
        let mut save_connect = false;
        let mut close = false;
        let mut delete = false;
        let inherited = {
            let e = self.v.host_editor.as_ref().unwrap();
            let mut probe = e.host.clone();
            probe.username.clear();
            probe.password.clear();
            probe.key_id = None;
            let eff = self.db.effective(&probe);
            (eff.username, !eff.password.is_empty(), eff.key_id.and_then(|k| self.db.key(&k).map(|k| k.label.clone())))
        };
        let ed = self.v.host_editor.as_mut().unwrap();
        const W: f32 = 600.0;
        const BODY_H: f32 = 318.0;
        w::modal(ctx, &pal, "host-editor", W, |ui| {
            ui.set_width(W);
            // Header: a live preview of the card.
            ui.horizontal(|ui| {
                let (tr, _) = ui.allocate_exact_size(vec2(46.0, 46.0), Sense::hover());
                let label = if ed.host.label.trim().is_empty() { ed.host.address.clone() } else { ed.host.label.clone() };
                os_tile(ui.painter(), tr, &pal, &ed.host.os, if label.is_empty() { "?" } else { &label });
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.add_space(3.0);
                    let title = if !label.trim().is_empty() { label.clone() } else if ed.is_new { "New server".to_string() } else { ed.host.display_label() };
                    ui.label(egui::RichText::new(title).font(theme::semibold(17.0)).color(pal.text));
                    let user = if ed.host.username.trim().is_empty() { inherited.0.clone() } else { ed.host.username.trim().to_string() };
                    let addr = if ed.host.address.trim().is_empty() { "address".to_string() } else { ed.host.address.trim().to_string() };
                    let mut line = if user.is_empty() { addr } else { format!("{}@{}", user, addr) };
                    if ed.host.port != 22 {
                        line.push_str(&format!(":{}", ed.host.port));
                    }
                    ui.label(egui::RichText::new(line).font(egui::FontId::monospace(12.0)).color(pal.dim));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if w::small_icon(ui, &pal, Icon::Close, "Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(14.0);
            if let Some(t) = w::segmented(ui, &pal, "he-tabs", &["General", "Login", "Advanced"], ed.tab) {
                ed.tab = t;
            }
            ui.add_space(14.0);

            let gap = 14.0;
            let half = (W - gap) / 2.0;
            let (body_rect, _) = ui.allocate_exact_size(vec2(W, BODY_H), Sense::hover());
            let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(body_rect).layout(egui::Layout::top_down(egui::Align::Min)));
            egui::ScrollArea::vertical().id_salt(("he-body", ed.tab)).auto_shrink([false, false]).show(&mut bui, |ui| {
                ui.set_width(W - 8.0);
                let fw = W - 8.0;
                let half = half - 4.0;
                ui.spacing_mut().item_spacing.y = 4.0;
                match ed.tab {
                    0 => {
                        field_block(ui, &pal, "Name", fw, |ui| {
                            ui.add(w::field(&mut ed.host.label).hint_text("e.g. Production web").desired_width(fw));
                        });
                        pair(ui, gap, fw - 110.0 - gap, 110.0, |ui| {
                            field_block(ui, &pal, "Address", fw - 110.0 - gap, |ui| {
                                let r = ui.add(w::field(&mut ed.host.address).hint_text("hostname or IP").desired_width(fw - 110.0 - gap));
                                if ed.is_new && ed.host.address.is_empty() && ed.host.label.is_empty() && !r.has_focus() && !r.lost_focus() {
                                    r.request_focus();
                                }
                            });
                        }, |ui| {
                            field_block(ui, &pal, "Port", 110.0, |ui| {
                                let mut port = ed.host.port.to_string();
                                if ui.add(w::field(&mut port).desired_width(110.0)).changed() {
                                    ed.host.port = port.trim().parse().unwrap_or(ed.host.port);
                                }
                            });
                        });
                        pair(ui, gap, half, half, |ui| {
                            field_block(ui, &pal, "Group", half, |ui| {
                                w::select(ui, "he-group", &mut ed.host.group, &groups, half - 4.0);
                            });
                        }, |ui| {
                            field_block(ui, &pal, "Terminal colours", half, |ui| {
                                w::select(ui, "he-scheme", &mut ed.host.color_scheme, &schemes, half - 4.0);
                            });
                        });
                        field_block(ui, &pal, "Tags", fw, |ui| {
                            w::tag_input(ui, &pal, "he-tags", &mut ed.host.tags, &mut ed.tag_buf, fw, &known_tags);
                        });
                    }
                    1 => {
                        pair(ui, gap, half, half, |ui| {
                            field_block(ui, &pal, "Username", half, |ui| {
                                let hint = if inherited.0.is_empty() { "asked when connecting".to_string() } else { format!("{} (from group)", inherited.0) };
                                ui.add(w::field(&mut ed.host.username).hint_text(hint).desired_width(half));
                            });
                        }, |ui| {
                            field_block(ui, &pal, "Password", half, |ui| {
                                w::password_field(ui, &pal, &mut ed.host.password, if inherited.1 { "from group" } else { "optional" }, "he-pass");
                            });
                        });
                        field_block(ui, &pal, "Key", fw, |ui| {
                            w::select(ui, "he-key", &mut ed.host.key_id, &keys, fw - 4.0);
                        });
                        let note = if ed.host.key_id.is_some() {
                            "The key is tried first; the password is used if the server asks for it.".to_string()
                        } else if let Some(k) = &inherited.2 {
                            format!("Uses the key \"{}\" from its group.", k)
                        } else {
                            "Without a key or password, Octerm tries the Windows SSH agent and then asks you.".to_string()
                        };
                        info_note(ui, &pal, &note, fw);
                        ui.add_space(6.0);
                        w::switch_row(ui, &pal, "Agent forwarding", "Let the server use the keys in your local agent", &mut ed.host.agent_forwarding);
                    }
                    _ => {
                        pair(ui, gap, half, half, |ui| {
                            field_block(ui, &pal, "Jump server", half, |ui| {
                                w::select(ui, "he-jump", &mut ed.host.jump_host_id, &jumps, half - 4.0);
                            });
                        }, |ui| {
                            field_block(ui, &pal, "Keep-alive (seconds, 0 = off)", half, |ui| {
                                let mut ka = ed.host.keepalive.to_string();
                                if ui.add(w::field(&mut ka).desired_width(half)).changed() {
                                    ed.host.keepalive = ka.trim().parse().unwrap_or(ed.host.keepalive);
                                }
                            });
                        });
                        field_block(ui, &pal, "Startup command", fw, |ui| {
                            ui.add(w::field(&mut ed.host.startup_command).hint_text("runs after login, e.g. tmux attach || tmux").desired_width(fw).font(egui::FontId::monospace(12.5)));
                        });
                        w::switch_row(ui, &pal, "Compression", "Helps on slow links", &mut ed.host.compression);
                        ui.add_space(12.0);
                        pair(ui, gap, half, half, |ui| {
                            field_block(ui, &pal, "Environment", half, |ui| {
                                ui.add(w::field(&mut ed.env).hint_text("LANG=en_US.UTF-8").desired_rows(3).desired_width(half).font(egui::FontId::monospace(12.5)));
                            });
                        }, |ui| {
                            field_block(ui, &pal, "Notes", half, |ui| {
                                ui.add(egui::TextEdit::multiline(&mut ed.host.notes).hint_text("anything worth remembering").desired_rows(3).desired_width(half).margin(egui::Margin::symmetric(10, 7)));
                            });
                        });
                        w::hint(ui, &pal, "Environment: one NAME=value per line; servers accept only names allowed by AcceptEnv.");
                    }
                }
            });

            ui.add_space(12.0);
            if !ed.error.is_empty() {
                ui.label(egui::RichText::new(&ed.error).color(pal.red).size(12.5));
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                if !ed.is_new && w::ghost(ui, &pal, Some(Icon::Trash), "Delete").clicked() {
                    delete = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::primary(ui, &pal, Some(Icon::Play), "Save & connect").clicked() {
                        save = true;
                        save_connect = true;
                    }
                    if w::secondary(ui, &pal, None, "Save").clicked() {
                        save = true;
                    }
                    if w::ghost(ui, &pal, None, "Cancel").clicked() {
                        close = true;
                    }
                });
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.asks.is_empty() && self.v.confirm.is_none() {
            close = true;
        }
        if delete {
            let id = ed.host.id.clone();
            let label = ed.host.display_label();
            self.v.host_editor = None;
            self.v.confirm = Some(Confirm::new("Delete this server?", &format!("\"{}\" and its saved password will be removed.", label), "Delete server", ConfirmAction::DeleteHost(id)));
            return;
        }
        if save {
            if ed.host.address.trim().is_empty() {
                ed.error = "Enter an address.".into();
                ed.tab = 0;
                return;
            }
            let pending = std::mem::take(&mut ed.tag_buf);
            for t in pending.split(',') {
                let t = t.trim();
                if !t.is_empty() && !ed.host.tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                    ed.host.tags.push(t.to_string());
                }
            }
            ed.host.address = ed.host.address.trim().to_string();
            ed.host.username = ed.host.username.trim().to_string();
            ed.host.env = ed.env.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).filter(|(k, _)| !k.is_empty()).collect();
            ed.host.updated = now_ms();
            let host = ed.host.clone();
            let id = host.id.clone();
            match self.db.hosts.iter_mut().find(|h| h.id == id) {
                Some(h) => *h = host,
                None => self.db.hosts.push(host),
            }
            self.v.host_editor = None;
            self.mark_dirty();
            if save_connect {
                self.acts.push(Act::Connect(id));
            } else {
                self.toast("Server saved.", ToastKind::Success);
            }
        } else if close {
            self.close_editor(crate::dialogs::EditorKind::Host);
        }
    }

    // --- group editor -----------------------------------------------------------------------

    pub fn group_editor_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        if self.v.group_editor.is_none() || !self.asks.is_empty() || self.v.confirm.is_some() {
            return;
        }
        let gid = self.v.group_editor.as_ref().map(|g| g.group.id.clone()).unwrap_or_default();
        // A group cannot sit inside itself or its own descendants.
        let parents: Vec<(Option<String>, String)> = std::iter::once((None, "Top level".to_string()))
            .chain(self.db.groups.iter().filter(|g| !self.db.group_chain(&Some(g.id.clone())).iter().any(|c| c.id == gid)).map(|g| (Some(g.id.clone()), self.db.group_path(&Some(g.id.clone())))))
            .collect();
        let keys: Vec<(Option<String>, String)> = std::iter::once((None, "None".to_string())).chain(self.db.keys.iter().map(|k| (Some(k.id.clone()), k.label.clone()))).collect();
        let jumps: Vec<(Option<String>, String)> = std::iter::once((None, "Direct connection".to_string())).chain(self.db.hosts.iter().map(|h| (Some(h.id.clone()), h.display_label()))).collect();
        let mut save = false;
        let mut close = false;
        let mut delete = false;
        let ge = self.v.group_editor.as_mut().unwrap();
        let (_, backdrop) = w::modal(ctx, &pal, "group-editor", 460.0, |ui| {
            if w::dialog_header(ui, &pal, if ge.is_new { "New group" } else { "Edit group" }, "Servers in a group inherit the settings you fill in here.") {
                close = true;
            }
            ui.add_space(8.0);
            let fw = ui.available_width();
            w::form_label(ui, &pal, "Name");
            let r = ui.add(w::field(&mut ge.group.name).hint_text("e.g. Production").desired_width(fw));
            if ge.is_new && ge.group.name.is_empty() && !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            w::form_label(ui, &pal, "Inside");
            w::select(ui, "ge-parent", &mut ge.group.parent, &parents, fw - 14.0);
            ui.add_space(6.0);
            w::section(ui, &pal, "Defaults for servers");
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    w::form_label(ui, &pal, "Username");
                    ui.add(w::field(&mut ge.group.username).desired_width(fw - 110.0));
                });
                ui.vertical(|ui| {
                    w::form_label(ui, &pal, "Port");
                    let mut p = if ge.group.port == 0 { String::new() } else { ge.group.port.to_string() };
                    if ui.add(w::field(&mut p).hint_text("22").desired_width(90.0)).changed() {
                        ge.group.port = p.trim().parse().unwrap_or(0);
                    }
                });
            });
            w::form_label(ui, &pal, "Password");
            w::password_field(ui, &pal, &mut ge.group.password, "optional", "ge-pass");
            w::form_label(ui, &pal, "Key");
            w::select(ui, "ge-key", &mut ge.group.key_id, &keys, fw - 14.0);
            w::form_label(ui, &pal, "Jump server");
            w::select(ui, "ge-jump", &mut ge.group.jump_host_id, &jumps, fw - 14.0);
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if !ge.is_new && w::ghost(ui, &pal, Some(Icon::Trash), "Delete").clicked() {
                    delete = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::primary(ui, &pal, None, "Save").clicked() {
                        save = true;
                    }
                    if w::ghost(ui, &pal, None, "Cancel").clicked() {
                        close = true;
                    }
                });
            });
        });
        if backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if delete {
            let g = ge.group.clone();
            self.v.group_editor = None;
            self.v.confirm = Some(Confirm::new("Delete this group?", &format!("\"{}\" will be removed. Its servers and sub-groups move up one level.", g.name), "Delete group", ConfirmAction::DeleteGroup(g.id)));
        } else if save {
            if ge.group.name.trim().is_empty() {
                return;
            }
            ge.group.name = ge.group.name.trim().to_string();
            let g = ge.group.clone();
            match self.db.groups.iter_mut().find(|x| x.id == g.id) {
                Some(x) => *x = g,
                None => self.db.groups.push(g),
            }
            self.v.group_editor = None;
            self.mark_dirty();
        } else if close {
            self.close_editor(crate::dialogs::EditorKind::Group);
        }
    }

    // --- ~/.ssh/config import ---------------------------------------------------------------

    pub fn open_ssh_import(&mut self) {
        let path = sshconfig::default_path();
        let (entries, error) = match sshconfig::parse(&path) {
            Ok(v) => (v.into_iter().map(|e| (e, true)).collect(), String::new()),
            Err(e) => (Vec::new(), e),
        };
        let mut imp = SshImport { path: path.to_string_lossy().into_owned(), entries, error };
        for (e, on) in imp.entries.iter_mut() {
            if self.db.hosts.iter().any(|h| h.label == e.alias || (h.address == e.hostname && h.port == e.port && h.username == e.user)) {
                *on = false;
            }
        }
        self.v.ssh_import = Some(imp);
    }

    pub fn ssh_import_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal.clone();
        if self.v.ssh_import.is_none() || !self.asks.is_empty() {
            return;
        }
        let mut close = false;
        let mut go = false;
        let mut browse = false;
        let existing: Vec<(String, String, u16, String)> = self.db.hosts.iter().map(|h| (h.label.clone(), h.address.clone(), h.port, h.username.clone())).collect();
        let imp = self.v.ssh_import.as_mut().unwrap();
        let (_, backdrop) = w::modal(ctx, &pal, "ssh-import", 560.0, |ui| {
            if w::dialog_header(ui, &pal, "Import from SSH config", &imp.path) {
                close = true;
            }
            ui.add_space(8.0);
            if !imp.error.is_empty() {
                ui.label(egui::RichText::new(&imp.error).color(pal.dim).size(12.5));
            } else if imp.entries.is_empty() {
                ui.label(egui::RichText::new("No Host entries were found in this file.").color(pal.dim));
            }
            egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                for (e, on) in imp.entries.iter_mut() {
                    let exists = existing.iter().any(|(l, a, p, u)| *l == e.alias || (*a == e.hostname && *p == e.port && *u == e.user));
                    ui.horizontal(|ui| {
                        ui.checkbox(on, "");
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(&e.alias).font(theme::semibold(13.0)).color(pal.text));
                                if exists {
                                    w::badge(ui, "already added", pal.dim, pal.control, Some(pal.border), None);
                                }
                                if e.identity.is_some() {
                                    w::badge(ui, "key", pal.accent, pal.accent_soft, None, None);
                                }
                                if !e.proxy_jump.is_empty() {
                                    w::badge(ui, &format!("via {}", e.proxy_jump), pal.blue, pal.blue.gamma_multiply(0.12), None, None);
                                }
                            });
                            ui.label(egui::RichText::new(format!("{}{}:{}", if e.user.is_empty() { String::new() } else { format!("{}@", e.user) }, e.hostname, e.port)).size(12.0).color(pal.dim));
                        });
                    });
                    ui.add_space(4.0);
                }
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if w::ghost(ui, &pal, Some(Icon::Folder), "Choose file…").clicked() {
                    browse = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let n = imp.entries.iter().filter(|(_, on)| *on).count();
                    if w::primary(ui, &pal, Some(Icon::Import), &format!("Import {} server{}", n, if n == 1 { "" } else { "s" })).clicked() && n > 0 {
                        go = true;
                    }
                    if w::ghost(ui, &pal, None, "Cancel").clicked() {
                        close = true;
                    }
                });
            });
        });
        if browse {
            if let Some(p) = rfd::FileDialog::new().set_title("Choose an SSH config file").pick_file() {
                match sshconfig::parse(&p) {
                    Ok(v) => {
                        imp.entries = v.into_iter().map(|e| (e, true)).collect();
                        imp.error.clear();
                    }
                    Err(e) => imp.error = e,
                }
                imp.path = p.to_string_lossy().into_owned();
            }
        }
        if go {
            let chosen: Vec<sshconfig::Entry> = imp.entries.iter().filter(|(_, on)| *on).map(|(e, _)| e.clone()).collect();
            self.v.ssh_import = None;
            self.import_ssh_entries(chosen);
        } else if close || backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.v.ssh_import = None;
        }
    }

    fn import_ssh_entries(&mut self, entries: Vec<sshconfig::Entry>) {
        let mut added: Vec<(String, String)> = Vec::new();
        let mut keys_added = 0;
        let mut key_errors = Vec::new();
        for e in entries.iter() {
            let mut h = Host::blank(e.port);
            h.label = e.alias.clone();
            h.address = e.hostname.clone();
            h.username = e.user.clone();
            h.compression = e.compression;
            h.agent_forwarding = e.forward_agent;
            if e.keepalive > 0 {
                h.keepalive = e.keepalive;
            }
            h.tags = vec!["ssh-config".into()];
            if let Some(path) = &e.identity {
                let existing = self.db.keys.iter().find(|k| k.label == path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).map(|k| k.id.clone());
                if let Some(id) = existing {
                    h.key_id = Some(id);
                } else if let Ok(text) = std::fs::read_to_string(path) {
                    let label = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "key".into());
                    match crate::keys::import(&label, &text, "", false) {
                        Ok(k) => {
                            h.key_id = Some(k.id.clone());
                            self.db.keys.push(k);
                            keys_added += 1;
                        }
                        Err(err) => key_errors.push(format!("{}: {}", label, err)),
                    }
                }
            }
            added.push((e.alias.clone(), h.id.clone()));
            self.db.hosts.push(h);
        }
        // ProxyJump by alias.
        for e in entries.iter().filter(|e| !e.proxy_jump.is_empty()) {
            let jump_alias = e.proxy_jump.split(',').next().unwrap_or("").split('@').next_back().unwrap_or("").split(':').next().unwrap_or("").to_string();
            let jump_id = added.iter().find(|(a, _)| *a == jump_alias).map(|(_, id)| id.clone()).or_else(|| self.db.hosts.iter().find(|h| h.label == jump_alias).map(|h| h.id.clone()));
            if let (Some(jid), Some((_, hid))) = (jump_id, added.iter().find(|(a, _)| *a == e.alias)) {
                if let Some(h) = self.db.hosts.iter_mut().find(|h| h.id == *hid) {
                    h.jump_host_id = Some(jid);
                }
            }
        }
        self.mark_dirty();
        let mut msg = format!("Imported {} server{}", added.len(), if added.len() == 1 { "" } else { "s" });
        if keys_added > 0 {
            msg.push_str(&format!(" and {} key{}", keys_added, if keys_added == 1 { "" } else { "s" }));
        }
        self.toast(msg, ToastKind::Success);
        for e in key_errors {
            self.toast(e, ToastKind::Error);
        }
    }
}

enum HostAct {
    Connect(String),
    Sftp(String),
    Files(String),
    Edit(String),
    Duplicate(String),
    Delete(String),
}

/// A small caption over a control, with a little room below.
fn field_block(ui: &mut Ui, pal: &Palette, label: &str, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(width);
        ui.label(egui::RichText::new(label).size(12.0).color(pal.dim));
        ui.add_space(1.0);
        add(ui);
        ui.add_space(10.0);
    });
}

/// Two columns side by side.
fn pair(ui: &mut Ui, gap: f32, lw: f32, rw: f32, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.allocate_ui_with_layout(vec2(lw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(lw);
            left(ui);
        });
        ui.allocate_ui_with_layout(vec2(rw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(rw);
            right(ui);
        });
    });
}

/// A quiet note in a tinted box.
fn info_note(ui: &mut Ui, pal: &Palette, text: &str, width: f32) {
    egui::Frame::new().fill(pal.accent.gamma_multiply(if pal.dark { 0.07 } else { 0.06 })).corner_radius(8.0).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
        ui.set_width(width - 24.0);
        ui.horizontal(|ui| {
            icons::show(ui, Icon::Info, 15.0, pal.accent);
            ui.add_space(4.0);
            ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(pal.dim)).wrap());
        });
    });
}
