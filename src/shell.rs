//! The window: a frameless background with the sidebar on the left and a rounded content card
//! holding the tab strip and the current page or session.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::app::{App, Page, TabKind, TabState};
use crate::icons::{self, Icon};
use crate::motion;
use crate::theme::{self, Palette, SIDEBAR_WIDTH};
use crate::widgets as w;

const GUTTER: f32 = 8.0;
const CARD_ROUNDING: u8 = 12;
const TAB_BAR_H: f32 = 46.0;
const NAV_ROW_H: f32 = 34.0;

pub fn state_color(pal: &Palette, s: TabState) -> Color32 {
    match s {
        TabState::Busy => pal.amber,
        TabState::Live => pal.green,
        TabState::Down => pal.red,
    }
}

fn tab_step(i: &mut egui::InputState) -> i32 {
    // egui ignores extra Shift when matching Ctrl+Tab, so consume the specific chord first.
    if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) || i.consume_key(Modifiers::CTRL, Key::PageUp) {
        -1
    } else if i.consume_key(Modifiers::CTRL, Key::Tab) || i.consume_key(Modifiers::CTRL, Key::PageDown) {
        1
    } else {
        0
    }
}

impl App {
    pub fn frame_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let pal = self.pal.clone();
        let screen = ctx.content_rect();
        let rounding = w::window_rounding(&ctx);

        // Window background.
        ui.painter().rect(screen, rounding, pal.window, Stroke::new(1.0, if pal.dark { pal.border } else { pal.border_hi }), StrokeKind::Inside);

        if self.lock.shown {
            self.lock_screen(ui);
            let mut toasts = std::mem::take(&mut self.toasts);
            w::toasts(&ctx, &pal, &mut toasts, 0.0);
            self.toasts = toasts;
            return;
        }
        self.shortcuts(&ctx);

        // Sidebar: slides out to the left when hidden; the card takes the room.
        let open = motion::toggle(&ctx, Id::new("sidebar-open"), !self.db.settings.sidebar_hidden, 0.24);
        let side_w = SIDEBAR_WIDTH * open;
        if open > 0.01 {
            let side = Rect::from_min_size(pos2(screen.left() - SIDEBAR_WIDTH + side_w, screen.top()), vec2(SIDEBAR_WIDTH, screen.height()));
            let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(side).layout(egui::Layout::top_down(egui::Align::Min)));
            sui.set_clip_rect(Rect::from_min_max(screen.min, pos2(screen.left() + side_w, screen.bottom())));
            sui.set_opacity(open);
            self.sidebar(&mut sui, side);
        }

        // Content card.
        let card = Rect::from_min_max(pos2(screen.left() + side_w.max(GUTTER), screen.top() + GUTTER), pos2(screen.right() - GUTTER, screen.bottom() - GUTTER));
        let p = ui.painter();
        if pal.dark {
            p.rect_filled(card.translate(vec2(0.0, 2.0)).expand(1.0), CARD_ROUNDING as f32 + 1.0, Color32::from_black_alpha(70));
        } else {
            p.rect_filled(card.translate(vec2(0.0, 1.0)).expand(1.0), CARD_ROUNDING as f32 + 1.0, Color32::from_black_alpha(14));
        }
        p.rect(card, CARD_ROUNDING, pal.content, Stroke::new(1.0, pal.border), StrokeKind::Inside);

        let bar = Rect::from_min_size(card.min, vec2(card.width(), TAB_BAR_H));
        self.tab_bar(ui, bar);
        ui.painter().line_segment([pos2(card.left() + 1.0, bar.bottom()), pos2(card.right() - 1.0, bar.bottom())], Stroke::new(1.0, pal.border));

        let body = Rect::from_min_max(pos2(card.left() + 1.0, bar.bottom() + 1.0), card.max - vec2(1.0, 1.0));
        let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        bui.set_clip_rect(body);
        match self.active_index() {
            Some(i) => match self.tabs[i].kind {
                TabKind::Term(_) => self.term_view(&mut bui, i),
                TabKind::Sftp(_) => self.sftp_view(&mut bui, i),
            },
            None => self.page_ui(&mut bui, body),
        }

        self.drawers(&ctx, body);
        self.dialogs(&ctx);
        let update_height = self.update_toast(&ctx);
        let mut toasts = std::mem::take(&mut self.toasts);
        w::toasts(&ctx, &pal, &mut toasts, update_height);
        self.toasts = toasts;
        w::resize_edges(&ctx);
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        let mut open_palette = false;
        let mut local = false;
        let mut close = false;
        let mut settings = false;
        let mut toggle_side = false;
        let mut lock = false;
        // Only keys a terminal program never receives: Ctrl+Shift combinations, Ctrl+Tab, Ctrl+,
        // and Ctrl+PgUp/PgDn (the Windows Terminal and GNOME Terminal set). Plain Ctrl+letter
        // keys belong to the shell and the programs in it (nano, vim, emacs, readline, tmux).
        let next = ctx.input_mut(|i| {
            if i.consume_key(ctrl_shift, Key::P) {
                open_palette = true;
            }
            if i.consume_key(ctrl_shift, Key::L) {
                lock = true;
            }
            if i.consume_key(ctrl_shift, Key::T) {
                local = true;
            }
            if i.consume_key(ctrl_shift, Key::W) {
                close = true;
            }
            if i.consume_key(Modifiers::CTRL, Key::Comma) {
                settings = true;
            }
            if i.consume_key(ctrl_shift, Key::B) {
                toggle_side = true;
            }
            tab_step(i)
        });
        if lock {
            self.lock_now();
        }
        if toggle_side {
            self.db.settings.sidebar_hidden = !self.db.settings.sidebar_hidden;
            self.mark_dirty();
        }
        if open_palette {
            self.v.palette = if self.v.palette.is_some() { None } else { Some(crate::dialogs::CmdPalette::default()) };
        }
        if local {
            let shell = self.db.settings.local_shell.clone();
            self.open_local(&shell);
        }
        if close {
            if let Some(id) = self.active {
                self.request_close(id);
            }
        }
        if next != 0 {
            // Cycle through the vault and every tab.
            let mut ids: Vec<Option<u64>> = vec![None];
            ids.extend(self.tabs.iter().map(|t| Some(t.id)));
            let cur = ids.iter().position(|x| *x == self.active).unwrap_or(0) as i32;
            let n = ids.len() as i32;
            self.active = ids[((cur + next + n) % n) as usize];
            self.focus_active();
        }
        if settings {
            self.page = Page::Settings;
            self.active = None;
        }
    }

    pub fn focus_active(&mut self) {
        if let Some(i) = self.active_index() {
            if let TabKind::Term(t) = &mut self.tabs[i].kind {
                t.focus_req = true;
            }
        }
    }

    // --- sidebar ----------------------------------------------------------------------------

    fn sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        let pal = self.pal.clone();
        let ctx = ui.ctx().clone();
        // Brand row doubles as the title bar.
        let brand = Rect::from_min_size(rect.min, vec2(rect.width(), 58.0));
        w::title_drag(ui, brand, "side-drag");
        {
            let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(brand.shrink2(vec2(20.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
            bui.spacing_mut().item_spacing.x = 0.0;
            w::logo(&mut bui, &pal, 24.0, pal.window);
            bui.add_space(5.0);
            w::wordmark_centred(&mut bui, &pal, 15.0);
        }
        let inner = Rect::from_min_max(pos2(rect.left() + 12.0, brand.bottom()), pos2(rect.right() - 8.0, rect.bottom() - 10.0));
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 78.0), inner.max);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut ui;
        // Short windows need room for sessions. Keep the navigation hit targets full size.
        let compact = rect.height() < 700.0;
        if compact {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.spacing_mut().interact_size.y = 17.0;
        }

        // Quick connect.
        let (qr, qresp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        qresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, qresp.enabled(), "Quick connect"));
        w::focus_ring(ui, &pal, &qresp);
        let h = motion::hover(ui, &qresp);
        ui.painter().rect(qr, 9.0, motion::mix(pal.control, pal.hover, h), Stroke::new(1.0, motion::mix(pal.border, pal.border_hi, h)), StrokeKind::Inside);
        icons::paint(ui.painter(), Rect::from_center_size(pos2(qr.left() + 18.0, qr.center().y), vec2(15.0, 15.0)), Icon::Bolt, pal.accent);
        ui.painter().text(pos2(qr.left() + 34.0, qr.center().y), Align2::LEFT_CENTER, "Quick connect", egui::FontId::proportional(13.0), pal.dim);
        let kb = ui.painter().layout_no_wrap("Ctrl Shift P".into(), egui::FontId::proportional(10.5), pal.faint);
        let kr = Rect::from_min_size(pos2(qr.right() - kb.size().x - 18.0, qr.center().y - 9.0), vec2(kb.size().x + 10.0, 18.0));
        ui.painter().rect(kr, 5.0, pal.window, Stroke::new(1.0, pal.border), StrokeKind::Inside);
        ui.painter().galley(kr.min + vec2(5.0, 9.0 - kb.size().y / 2.0), kb, pal.faint);
        if qresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.v.palette = Some(crate::dialogs::CmdPalette::default());
        }
        ui.add_space(if compact { 8.0 } else { 14.0 });

        // Navigation.
        let vault_active = self.active.is_none();
        let running = self.forwards.running.len();
        let nav = [
            (Page::Hosts, Some(self.db.hosts.len())),
            (Page::Keychain, Some(self.db.keys.len())),
            (Page::Forwards, if running > 0 { Some(running) } else { Some(self.db.port_forwards.len()) }),
            (Page::Snippets, Some(self.db.snippets.len())),
            (Page::KnownHosts, Some(self.db.known_hosts.len())),
        ];
        section_label(ui, &pal, "Workspace");
        let mut rows = Vec::new();
        for (page, count) in nav {
            let r = nav_row(ui, &pal, page.icon(), page.title(), count, vault_active && self.page == page, page == Page::Forwards && running > 0);
            rows.push((page, r));
        }
        ui.add_space(if compact { 6.0 } else { 10.0 });
        section_label(ui, &pal, "Activity");
        let r = nav_row(ui, &pal, Icon::History, "History", Some(self.db.logs.len()), vault_active && self.page == Page::History, false);
        rows.push((Page::History, r));
        // Sliding indicator for the active page.
        if let Some((_, r)) = rows.iter().find(|(p, _)| vault_active && *p == self.page) {
            let y = motion::glide(&ctx, Id::new("nav-ind"), r.rect.center().y);
            let ir = Rect::from_center_size(pos2(r.rect.left() + 1.5, y), vec2(3.0, 16.0));
            ui.painter().rect_filled(ir, 2.0, pal.accent);
        }
        for (p, r) in rows {
            if r.clicked() {
                self.page = p;
                self.active = None;
            }
        }

        // Open sessions.
        ui.add_space(if compact { 6.0 } else { 10.0 });
        section_label(ui, &pal, "Sessions");
        let mut activate = None;
        let mut close = None;
        if self.tabs.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(egui::RichText::new("No open sessions").size(12.5).color(pal.faint));
            });
        }
        let list_h = (foot.top() - 14.0 - ui.cursor().top()).max(0.0);
        egui::ScrollArea::vertical().id_salt("side-sessions").min_scrolled_height(0.0).max_height(list_h).show(ui, |ui| {
            for t in self.tabs.iter() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                let on = self.active == Some(t.id);
                let h = motion::hover(ui, &resp);
                let fill = if on { pal.active } else { pal.hover.gamma_multiply(h) };
                ui.painter().rect_filled(r, 8.0, fill);
                ui.painter().circle_filled(pos2(r.left() + 16.0, r.center().y), 3.5, state_color(&pal, t.state()));
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 34.0, r.center().y), vec2(14.0, 14.0)), t.icon(), if on { pal.text } else { pal.dim });
                let title = t.title();
                let font = egui::FontId::proportional(13.0);
                let shown = w::elide(ui.painter(), &title, &font, r.width() - 48.0 - 30.0);
                let g = ui.painter().layout_no_wrap(shown.clone(), font, if on { pal.text } else { pal.dim });
                ui.painter().galley(pos2(r.left() + 48.0, r.center().y - g.size().y / 2.0), g, pal.text);
                let resp = if shown != title { resp.on_hover_text(title) } else { resp };
                if resp.hovered() || on {
                    let cr = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(20.0, 20.0));
                    let ch = ui.rect_contains_pointer(cr);
                    if ch {
                        ui.painter().rect_filled(cr, 5.0, pal.border_hi);
                    }
                    icons::paint(ui.painter(), cr.shrink(5.0), Icon::Close, if ch { pal.text } else { pal.faint });
                    if ch && resp.clicked() {
                        close = Some(t.id);
                        continue;
                    }
                }
                if resp.clicked() {
                    activate = Some(t.id);
                }
                if resp.middle_clicked() {
                    close = Some(t.id);
                }
            }
        });
        if let Some(id) = activate {
            self.active = Some(id);
            self.focus_active();
        }
        if let Some(id) = close {
            self.request_close(id);
        }

        // Footer: settings, theme, status.
        let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(foot).layout(egui::Layout::top_down(egui::Align::Min)));
        ui.painter().line_segment([pos2(foot.left() + 4.0, foot.top() - 6.0), pos2(foot.right() - 4.0, foot.top() - 6.0)], Stroke::new(1.0, pal.border));
        let sr = nav_row(&mut fui, &pal, Icon::Settings, "Settings", None, vault_active && self.page == Page::Settings, false);
        if vault_active && self.page == Page::Settings {
            fui.painter().rect_filled(Rect::from_center_size(pos2(sr.rect.left() + 1.5, sr.rect.center().y), vec2(3.0, 16.0)), 2.0, pal.accent);
        }
        if sr.clicked() {
            self.page = Page::Settings;
            self.active = None;
        }
        fui.horizontal(|ui| {
            ui.add_space(10.0);
            let live = self.tabs.iter().filter(|t| t.state() == TabState::Live).count();
            if live > 0 {
                let (dr, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                ui.painter().circle_filled(dr.center(), 3.5, pal.green);
                let txt = format!("{} live session{}", live, if live == 1 { "" } else { "s" });
                ui.label(egui::RichText::new(txt).size(12.0).color(pal.dim));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dark = self.dark;
                if w::small_icon(ui, &pal, if dark { Icon::Sun } else { Icon::Moon }, if dark { "Light theme" } else { "Dark theme" }).clicked() {
                    self.db.settings.theme = if dark { "light".into() } else { "dark".into() };
                    self.mark_dirty();
                }
                if (crate::lock::enabled() || self.lock.demo_on) && w::small_icon(ui, &pal, Icon::Lock, "Lock now (Ctrl+Shift+L)").clicked() {
                    self.lock_now();
                }
            });
        });
    }

    // --- tab strip --------------------------------------------------------------------------

    fn tab_bar(&mut self, ui: &mut Ui, bar: Rect) {
        let pal = self.pal.clone();
        let ctx = ui.ctx().clone();
        w::title_drag(ui, bar, "tabbar-drag");
        let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(10.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut tui;
        ui.spacing_mut().item_spacing.x = 2.0;
        let right_w = 3.0 * 38.0 + 12.0;
        let avail = bar.width() - 20.0 - right_w - 46.0 - 38.0;
        let hidden = self.db.settings.sidebar_hidden;
        if w::icon_button(ui, &pal, Icon::Sidebar, if hidden { "Show the side menu (Ctrl+Shift+B)" } else { "Hide the side menu (Ctrl+Shift+B)" }).clicked() {
            self.db.settings.sidebar_hidden = !hidden;
            self.mark_dirty();
        }
        ui.add_space(4.0);
        let home_font = if self.active.is_none() { theme::semibold(13.0) } else { egui::FontId::proportional(13.0) };
        let home_w = ui.painter().layout_no_wrap(self.page.title().to_string(), home_font.clone(), pal.text).size().x + 50.0;
        let n = self.tabs.len().max(1) as f32;
        let tab_w = ((avail - home_w) / n).clamp(96.0, 210.0);
        let mut active_rect: Option<Rect> = None;

        // Vault / home tab.
        let (hr, hresp) = ui.allocate_exact_size(vec2(home_w, 34.0), Sense::click());
        let on = self.active.is_none();
        let h = motion::hover(ui, &hresp);
        if !on {
            ui.painter().rect_filled(hr, 8.0, pal.hover.gamma_multiply(h));
        }
        icons::paint(ui.painter(), Rect::from_center_size(pos2(hr.left() + 18.0, hr.center().y), vec2(15.0, 15.0)), Icon::Grid, if on { pal.accent } else { pal.dim });
        ui.painter().text(pos2(hr.left() + 34.0, hr.center().y), Align2::LEFT_CENTER, self.page.title(), home_font, if on { pal.text } else { pal.dim });
        if on {
            active_rect = Some(hr);
        }
        if hresp.clicked() {
            self.active = None;
        }

        // Session tabs.
        let mut activate = None;
        let mut close = None;
        let shown = ((avail - home_w) / tab_w).floor().max(1.0) as usize;
        for t in self.tabs.iter().take(shown.max(1)) {
            ui.painter().line_segment([pos2(ui.cursor().min.x, bar.center().y - 9.0), pos2(ui.cursor().min.x, bar.center().y + 9.0)], Stroke::new(1.0, pal.border));
            let (r, resp) = ui.allocate_exact_size(vec2(tab_w, 34.0), Sense::click());
            let on = self.active == Some(t.id);
            let h = motion::hover(ui, &resp);
            if !on {
                ui.painter().rect_filled(r, 8.0, pal.hover.gamma_multiply(h));
            } else {
                active_rect = Some(r);
            }
            let st = t.state();
            let dot = state_color(&pal, st);
            if st == TabState::Busy {
                w::paint_spinner(ui.painter(), pos2(r.left() + 16.0, r.center().y), 5.0, dot, ui.input(|i| i.time));
                ctx.request_repaint();
            } else {
                ui.painter().circle_filled(pos2(r.left() + 16.0, r.center().y), 3.5, dot);
            }
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 33.0, r.center().y), vec2(14.0, 14.0)), t.icon(), if on { pal.text } else { pal.dim });
            let font = if on { theme::semibold(12.5) } else { egui::FontId::proportional(12.5) };
            let shown = w::elide(ui.painter(), &t.title(), &font, r.width() - 46.0 - 32.0);
            let g = ui.painter().layout_no_wrap(shown, font, if on { pal.text } else { pal.dim });
            ui.painter().galley(pos2(r.left() + 46.0, r.center().y - g.size().y / 2.0), g, pal.text);
            let cr = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(20.0, 20.0));
            let ch = ui.rect_contains_pointer(cr);
            if resp.hovered() || on {
                if ch {
                    ui.painter().rect_filled(cr, 5.0, pal.border_hi);
                }
                icons::paint(ui.painter(), cr.shrink(5.5), Icon::Close, if ch { pal.text } else { pal.faint });
            }
            if resp.clicked() {
                if ch {
                    close = Some(t.id);
                } else {
                    activate = Some(t.id);
                }
            }
            if resp.middle_clicked() {
                close = Some(t.id);
            }
            let title = t.title();
            resp.on_hover_text(title);
        }
        if self.tabs.len() > shown {
            let more = self.tabs.len() - shown;
            let r = w::button_sized(ui, &pal, w::Kind::Ghost, None, &format!("+{}", more), 28.0);
            r.on_hover_text("More sessions are listed in the sidebar");
        }
        ui.add_space(4.0);
        if w::icon_button(ui, &pal, Icon::Plus, "Quick connect (Ctrl+Shift+P)").clicked() {
            self.v.palette = Some(crate::dialogs::CmdPalette::default());
        }
        // Underline under the active tab.
        if let Some(ar) = active_rect {
            let x0 = motion::glide(&ctx, Id::new("tab-ul-x0"), ar.left() + 10.0);
            let x1 = motion::glide(&ctx, Id::new("tab-ul-x1"), ar.right() - 10.0);
            ui.painter().rect_filled(Rect::from_min_max(pos2(x0, bar.bottom() - 2.0), pos2(x1, bar.bottom())), CornerRadius::same(1), pal.accent);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            w::window_buttons(ui, &pal);
        });
        if let Some(id) = activate {
            self.active = Some(id);
            self.focus_active();
        }
        if let Some(id) = close {
            self.request_close(id);
        }
    }

    // --- pages ------------------------------------------------------------------------------

    fn page_ui(&mut self, ui: &mut Ui, body: Rect) {
        let id = Id::new(("page", self.page as u8));
        let t = motion::ease_out(motion::since_shown(ui.ctx(), id) / motion::SLOW);
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
        let shift = (1.0 - t) * 8.0;
        let inner = Rect::from_min_max(body.min + vec2(32.0, 26.0 + shift), body.max - vec2(32.0, 0.0));
        let mut pui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
        pui.set_clip_rect(body);
        pui.multiply_opacity(t);
        match self.page {
            Page::Hosts => self.hosts_page(&mut pui),
            Page::Keychain => self.keychain_page(&mut pui),
            Page::Forwards => self.forwards_page(&mut pui),
            Page::Snippets => self.snippets_page(&mut pui),
            Page::KnownHosts => self.known_page(&mut pui),
            Page::History => self.history_page(&mut pui),
            Page::Settings => self.settings_page(&mut pui),
        }
    }
}

fn section_label(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(egui::RichText::new(text.to_uppercase()).font(theme::semibold(10.5)).color(pal.faint));
    });
    ui.add_space(2.0);
}

fn nav_row(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, count: Option<usize>, on: bool, live: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), NAV_ROW_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, resp.enabled(), on, label));
    w::focus_ring(ui, pal, &resp);
    let h = motion::hover(ui, &resp);
    let fill = if on { pal.active } else { pal.hover.gamma_multiply(h) };
    ui.painter().rect_filled(r, 8.0, fill);
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), vec2(16.0, 16.0)), icon, if on { pal.accent } else { motion::mix(pal.dim, pal.text, h) });
    ui.painter().text(pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, label, if on { theme::semibold(13.0) } else { egui::FontId::proportional(13.0) }, if on { pal.text } else { motion::mix(pal.dim, pal.text, h) });
    if let Some(n) = count {
        if n > 0 {
            let s = n.to_string();
            let g = ui.painter().layout_no_wrap(s, egui::FontId::proportional(11.0), if live { pal.on_accent } else { pal.faint });
            let br = Rect::from_min_size(pos2(r.right() - g.size().x - 22.0, r.center().y - 9.0), vec2(g.size().x + 12.0, 18.0));
            if live {
                ui.painter().rect_filled(br, 9.0, pal.accent);
            } else {
                ui.painter().rect(br, 9.0, Color32::TRANSPARENT, Stroke::new(1.0, pal.border), StrokeKind::Inside);
            }
            ui.painter().galley(br.min + vec2(6.0, 9.0 - g.size().y / 2.0), g, pal.faint);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[test]
fn tab_shortcuts_consume_the_correct_direction() {
    for (key, modifiers, step) in [
        (Key::Tab, Modifiers::CTRL | Modifiers::SHIFT, -1),
        (Key::Tab, Modifiers::CTRL, 1),
        (Key::PageUp, Modifiers::CTRL, -1),
        (Key::PageDown, Modifiers::CTRL, 1),
        (Key::Tab, Modifiers::NONE, 0),
    ] {
        let mut input = egui::InputState::default();
        input.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
        assert_eq!(tab_step(&mut input), step);
        assert_eq!(input.events.is_empty(), step != 0);
    }
}
