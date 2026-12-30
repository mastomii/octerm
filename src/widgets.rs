//! Reusable pieces of the interface: buttons, fields, badges, switches, modals, drawers, toasts
//! and the frameless window chrome. Every colour comes from the `Palette`.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui};

use crate::icons::{self, Icon};
use crate::motion;
use crate::theme::{self, Palette};

pub const CONTROL_H: f32 = 32.0;
pub const WINDOW_ROUNDING: f32 = 12.0;
pub const BADGE_H: f32 = 20.0;

pub fn focus_ring(ui: &Ui, pal: &Palette, resp: &Response) {
    if resp.enabled() && resp.has_focus() {
        ui.painter().rect_stroke(resp.rect.expand(2.0), 7.0, Stroke::new(1.5, pal.accent), StrokeKind::Outside);
    }
}

fn button_info(ui: &Ui, pal: &Palette, resp: &Response, label: &str) {
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, resp.enabled(), label));
    focus_ring(ui, pal, resp);
}

// --- window chrome ---------------------------------------------------------------------

pub fn is_maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false))
}

/// Corner radius of the window itself; square when maximized.
pub fn window_rounding(ctx: &egui::Context) -> f32 {
    if is_maximized(ctx) {
        0.0
    } else {
        WINDOW_ROUNDING
    }
}

/// Empty title-bar space: drag to move the window, double-click to maximize. Register it before
/// the bar's own widgets so those still get their clicks.
pub fn title_drag(ui: &mut Ui, rect: Rect, id: &str) {
    let r = ui.interact(rect, ui.id().with(id), Sense::click_and_drag());
    if r.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if r.double_clicked() {
        let max = is_maximized(ui.ctx());
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
    }
}

/// Minimize, maximize/restore and close, drawn with plain strokes. Lay out right to left.
pub fn window_buttons(ui: &mut Ui, pal: &Palette) {
    let ctx = ui.ctx().clone();
    let max = is_maximized(&ctx);
    ui.spacing_mut().item_spacing.x = 2.0;
    let button = |ui: &mut Ui, danger: bool| {
        let (rect, r) = ui.allocate_exact_size(vec2(36.0, 30.0), Sense::click());
        let t = motion::hover(ui, &r);
        ui.painter().rect_filled(rect, 7.0, (if danger { pal.red } else { pal.hover }).gamma_multiply(t));
        (rect, r, t)
    };
    let (rect, r, t) = button(ui, true);
    button_info(ui, pal, &r, "Close");
    let c = rect.center();
    let st = Stroke::new(1.2, motion::mix(pal.dim, Color32::WHITE, t));
    ui.painter().line_segment([c + vec2(-4.5, -4.5), c + vec2(4.5, 4.5)], st);
    ui.painter().line_segment([c + vec2(-4.5, 4.5), c + vec2(4.5, -4.5)], st);
    if r.on_hover_text("Close").clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    let (rect, r, t) = button(ui, false);
    button_info(ui, pal, &r, if max { "Restore" } else { "Maximize" });
    let c = rect.center();
    let st = Stroke::new(1.2, motion::mix(pal.dim, pal.text, t));
    if max {
        ui.painter().rect_stroke(Rect::from_center_size(c + vec2(-1.5, 1.5), vec2(8.0, 8.0)), 1.5, st, StrokeKind::Middle);
        ui.painter().line_segment([c + vec2(-1.5, -4.5), c + vec2(4.5, -4.5)], st);
        ui.painter().line_segment([c + vec2(4.5, -4.5), c + vec2(4.5, 1.5)], st);
    } else {
        ui.painter().rect_stroke(Rect::from_center_size(c, vec2(9.0, 9.0)), 1.5, st, StrokeKind::Middle);
    }
    if r.on_hover_text(if max { "Restore" } else { "Maximize" }).clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
    }
    let (rect, r, t) = button(ui, false);
    button_info(ui, pal, &r, "Minimize");
    let c = rect.center();
    let st = Stroke::new(1.2, motion::mix(pal.dim, pal.text, t));
    ui.painter().line_segment([c + vec2(-4.5, 0.0), c + vec2(4.5, 0.0)], st);
    if r.on_hover_text("Minimize").clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
}

/// Without a system frame the window needs its own resize edges.
pub fn resize_edges(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    use egui::CursorIcon as C;
    if is_maximized(ctx) {
        return;
    }
    let r = ctx.content_rect();
    let (e, k) = (5.0, 12.0);
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    let edges = [
        (rect(r.left() + k, r.top(), r.right() - k, r.top() + e), D::North, C::ResizeNorth),
        (rect(r.left() + k, r.bottom() - e, r.right() - k, r.bottom()), D::South, C::ResizeSouth),
        (rect(r.left(), r.top() + k, r.left() + e, r.bottom() - k), D::West, C::ResizeWest),
        (rect(r.right() - e, r.top() + k, r.right(), r.bottom() - k), D::East, C::ResizeEast),
        (rect(r.left(), r.top(), r.left() + k, r.top() + k), D::NorthWest, C::ResizeNorthWest),
        (rect(r.right() - k, r.top(), r.right(), r.top() + k), D::NorthEast, C::ResizeNorthEast),
        (rect(r.left(), r.bottom() - k, r.left() + k, r.bottom()), D::SouthWest, C::ResizeSouthWest),
        (rect(r.right() - k, r.bottom() - k, r.right(), r.bottom()), D::SouthEast, C::ResizeSouthEast),
    ];
    egui::Area::new(Id::new("resize-edges")).order(egui::Order::Foreground).fixed_pos(r.min).show(ctx, |ui| {
        for (i, (rect, dir, cursor)) in edges.into_iter().enumerate() {
            let resp = ui.interact(rect, Id::new(("edge", i)), Sense::drag()).on_hover_cursor(cursor);
            if resp.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
            }
        }
    });
}

// --- brand -----------------------------------------------------------------------------

/// The Octerm mark: an ink tile holding a bold "O" ring and the mint cursor bar of the wordmark.
/// Show the hand cursor over anything clickable that did not choose its own cursor: buttons,
/// cards, chips, menu rows, close crosses. Widgets that are also dragged (tabs, sliders, the
/// title bar) and very large click areas (backdrops, the terminal) keep the arrow.
pub fn pointer_hand(ctx: &egui::Context) {
    if ctx.output(|o| o.cursor_icon) != egui::CursorIcon::Default {
        return;
    }
    let screen = ctx.content_rect().area();
    let hovered: Vec<Id> = ctx.interaction_snapshot(|i| i.hovered.iter().copied().collect());
    let hand = hovered.into_iter().filter_map(|id| ctx.read_response(id)).any(|r| r.sense.senses_click() && !r.sense.senses_drag() && r.enabled() && r.rect.area() < screen * 0.25);
    if hand {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// The mark: a dome on four tentacles with the `>_` prompt on it (see `brand`). `_bg` is kept
/// for callers; the cut-out prompt is transparent, so whatever is behind shows through.
pub fn paint_logo(p: &egui::Painter, rect: Rect, pal: &Palette, _bg: Color32) {
    crate::brand::paint_mark(p, rect, pal.dark);
}

pub fn logo(ui: &mut Ui, pal: &Palette, size: f32, bg: Color32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_logo(ui.painter(), rect, pal, bg);
    r
}

/// The wordmark: "oc" in the text colour and "term" in mint. `size` is the height of the "t",
/// so the lowercase letters stand a little over half of it. The box ends at the baseline, for
/// stacking text under it.
pub fn wordmark(ui: &mut Ui, pal: &Palette, size: f32) -> Response {
    wordmark_box(ui, pal, size, false)
}

/// The wordmark in a box whose middle is the middle of its lowercase letters, to centre it in a
/// row beside the mark.
pub fn wordmark_centred(ui: &mut Ui, pal: &Palette, size: f32) -> Response {
    wordmark_box(ui, pal, size, true)
}

fn wordmark_box(ui: &mut Ui, pal: &Palette, size: f32, centred: bool) -> Response {
    let h = crate::brand::word_box(size, centred).round();
    let (rect, r) = ui.allocate_exact_size(vec2(crate::brand::word_width(h, centred), h), Sense::hover());
    let oc = if pal.dark { Color32::WHITE } else { theme::rgb(0x0D1014) };
    crate::brand::paint_word(ui.painter(), rect, oc, pal.dark, centred);
    r
}

// --- buttons ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// A text button with an optional leading icon. Fill eases under the pointer, dips when pressed.
pub fn button(ui: &mut Ui, pal: &Palette, kind: Kind, icon: Option<Icon>, label: &str) -> Response {
    button_sized(ui, pal, kind, icon, label, CONTROL_H)
}

pub fn button_sized(ui: &mut Ui, pal: &Palette, kind: Kind, icon: Option<Icon>, label: &str, h: f32) -> Response {
    let font = if kind == Kind::Primary { theme::semibold(13.0) } else { FontId::proportional(13.0) };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let icon_w = if icon.is_some() { if label.is_empty() { 16.0 } else { 22.0 } } else { 0.0 };
    let pad = if label.is_empty() { (h - 16.0) / 2.0 } else { 13.0 };
    let w = (galley.size().x + icon_w + pad * 2.0).max(h);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let enabled = ui.is_enabled();
    let hot = if enabled { motion::hover(ui, &resp) } else { 0.0 };
    let down = if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 };
    let (fill, hot_fill, stroke, fg) = match kind {
        Kind::Primary => (pal.accent, motion::mix(pal.accent, if pal.dark { Color32::WHITE } else { Color32::BLACK }, if pal.dark { 0.14 } else { 0.1 }), Stroke::NONE, pal.on_accent),
        Kind::Secondary => (pal.control, pal.hover, Stroke::new(1.0, pal.border), pal.text),
        Kind::Ghost => (Color32::TRANSPARENT, pal.hover, Stroke::NONE, motion::mix(pal.dim, pal.text, hot)),
        Kind::Danger => (pal.red.gamma_multiply(0.12), pal.red.gamma_multiply(0.22), Stroke::new(1.0, pal.red.gamma_multiply(0.35)), pal.red),
    };
    let mut col = motion::mix(fill, hot_fill, hot);
    col = motion::mix(col, fill, down * 0.5);
    let p = ui.painter();
    p.rect(rect, 8.0, col, stroke, StrokeKind::Inside);
    let fg = if enabled { fg } else { fg.gamma_multiply(0.45) };
    let mut x = rect.left() + pad;
    if let Some(ic) = icon {
        let ir = Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(16.0, 16.0));
        icons::paint(p, ir, ic, fg);
        x += icon_w;
    }
    if !label.is_empty() {
        p.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    }
    button_info(ui, pal, &resp, label);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn primary(ui: &mut Ui, pal: &Palette, icon: Option<Icon>, label: &str) -> Response {
    button(ui, pal, Kind::Primary, icon, label)
}

pub fn secondary(ui: &mut Ui, pal: &Palette, icon: Option<Icon>, label: &str) -> Response {
    button(ui, pal, Kind::Secondary, icon, label)
}

pub fn ghost(ui: &mut Ui, pal: &Palette, icon: Option<Icon>, label: &str) -> Response {
    button(ui, pal, Kind::Ghost, icon, label)
}

pub fn danger(ui: &mut Ui, pal: &Palette, icon: Option<Icon>, label: &str) -> Response {
    button(ui, pal, Kind::Danger, icon, label)
}

/// A square bordered button with one icon, control height.
pub fn icon_button(ui: &mut Ui, pal: &Palette, icon: Icon, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(CONTROL_H, CONTROL_H), Sense::click());
    let enabled = ui.is_enabled();
    let t = if enabled { motion::hover(ui, &resp) } else { 0.0 };
    ui.painter().rect(rect, 8.0, motion::mix(pal.control, pal.hover, t), Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let col = if enabled { motion::mix(pal.dim, pal.text, t) } else { pal.faint };
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), icon, col);
    button_info(ui, pal, &resp, tip);
    let r = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
    if enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// A borderless icon button (toolbars, rows).
pub fn small_icon(ui: &mut Ui, pal: &Palette, icon: Icon, tip: &str) -> Response {
    small_icon_sized(ui, pal, icon, tip, 26.0)
}

pub fn small_icon_sized(ui: &mut Ui, pal: &Palette, icon: Icon, tip: &str, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let enabled = ui.is_enabled();
    let t = if enabled { motion::hover(ui, &resp) } else { 0.0 };
    ui.painter().rect_filled(rect, 6.0, pal.hover.gamma_multiply(t));
    let col = if enabled { motion::mix(pal.dim, pal.text, t) } else { pal.faint.gamma_multiply(0.6) };
    let is = (size * 0.58).round();
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(is, is)), icon, col);
    button_info(ui, pal, &resp, tip);
    let r = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
    if enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// Text-only action in accent colour.
pub fn link(ui: &mut Ui, pal: &Palette, label: &str) -> Response {
    let r = ui.add(egui::Label::new(RichText::new(label).color(pal.accent).size(13.0)).sense(Sense::click()));
    focus_ring(ui, pal, &r);
    if r.hovered() {
        let rect = r.rect;
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, pal.accent.gamma_multiply(0.6)));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// --- fields ----------------------------------------------------------------------------

/// A single-line text field with comfortable padding; every field in the app uses it.
pub fn field<'t>(text: &'t mut String) -> egui::TextEdit<'t> {
    egui::TextEdit::singleline(text).margin(egui::Margin::symmetric(10, 7))
}

/// A field that fills the available width.
pub fn text_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    ui.add(field(text).hint_text(hint).desired_width(ui.available_width()))
}

pub fn password_field(ui: &mut Ui, pal: &Palette, text: &mut String, hint: &str, id: &str) -> Response {
    let shown_id = ui.id().with(("reveal", id));
    let mut shown = ui.data(|d| d.get_temp::<bool>(shown_id)).unwrap_or(false);
    let r = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = ui.available_width() - CONTROL_H - 6.0;
            let r = ui.add(field(text).hint_text(hint).password(!shown).desired_width(w));
            if icon_button(ui, pal, if shown { Icon::Lock } else { Icon::Eye }, if shown { "Hide" } else { "Show" }).clicked() {
                shown = !shown;
            }
            r
        })
        .inner;
    ui.data_mut(|d| d.insert_temp(shown_id, shown));
    r
}

/// A search box: magnifier inside the field on the left.
pub fn search_field(ui: &mut Ui, pal: &Palette, text: &mut String, hint: &str, width: f32, id: &str) -> Response {
    let mut r = ui.add(
        egui::TextEdit::singleline(text)
            .id(Id::new(("search", id)))
            .hint_text(hint)
            .margin(egui::Margin { left: 32, right: 32, top: 7, bottom: 7 })
            .desired_width(width),
    );
    let ir = Rect::from_center_size(pos2(r.rect.left() + 17.0, r.rect.center().y), vec2(14.0, 14.0));
    icons::paint(ui.painter(), ir, Icon::Search, pal.faint);
    if !text.is_empty() {
        let cr = Rect::from_center_size(pos2(r.rect.right() - 16.0, r.rect.center().y), vec2(24.0, 24.0));
        let c = ui.interact(cr, Id::new(("search-clear", id)), Sense::click());
        button_info(ui, pal, &c, "Clear search");
        ui.painter().rect_filled(cr, 5.0, pal.hover.gamma_multiply(motion::hover(ui, &c)));
        icons::paint(ui.painter(), cr.shrink(6.0), Icon::Close, pal.dim);
        if c.clicked() {
            text.clear();
            r.mark_changed();
            r.request_focus();
        }
    }
    r
}

/// Label above a control, used by every form.
pub fn form_label(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(text).size(12.0).color(pal.dim));
    ui.add_space(-2.0);
}

/// A hint under a control.
pub fn hint(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(RichText::new(text).size(11.5).color(pal.faint));
}

/// A styled drop-down: `options` are (value, label) pairs. Returns true when changed.
pub fn select<T: PartialEq + Clone>(ui: &mut Ui, id: &str, value: &mut T, options: &[(T, String)], width: f32) -> bool {
    let current = options.iter().find(|(v, _)| v == value).map(|(_, l)| l.clone()).unwrap_or_default();
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).selected_text(current).width(width).height(320.0).show_ui(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (v, label) in options {
            if ui.selectable_label(v == value, label.as_str()).clicked() && v != value {
                *value = v.clone();
                changed = true;
            }
        }
    });
    changed
}

/// A slider: a thin track, the filled part in the accent, a round knob.
pub fn slider(ui: &mut Ui, pal: &Palette, value: &mut f32, min: f32, max: f32, step: f32, width: f32) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(width - 14.0, 4.0));
    if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
            let mut v = min + t * (max - min);
            if step > 0.0 {
                v = (v / step).round() * step;
            }
            v = v.clamp(min, max);
            if (v - *value).abs() > f32::EPSILON {
                *value = v;
                resp.mark_changed();
            }
        }
    }
    let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
    let h = motion::hover(ui, &resp);
    let p = ui.painter();
    p.rect_filled(track, 2.0, pal.active);
    let kx = track.left() + track.width() * t;
    p.rect_filled(Rect::from_min_max(track.min, pos2(kx, track.max.y)), 2.0, pal.accent);
    let r = 7.0 + h * 1.0;
    p.circle(pos2(kx, track.center().y), r, if pal.dark { theme::rgb(0xE6EDF3) } else { Color32::WHITE }, Stroke::new(2.0, pal.accent));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A pill switch. Returns the response; `on` flips when clicked.
pub fn switch(ui: &mut Ui, pal: &Palette, on: &mut bool, label: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(34.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = motion::toggle(ui.ctx(), resp.id, *on, motion::MEDIUM);
    let hot = motion::hover(ui, &resp);
    let off_fill = motion::mix(pal.active, pal.border_hi, hot);
    ui.painter().rect_filled(rect, 10.0, motion::mix(off_fill, pal.accent, t));
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 7.0, if pal.dark { motion::mix(pal.dim, Color32::WHITE, t) } else { Color32::WHITE });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, resp.enabled(), *on, label));
    focus_ring(ui, pal, &resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[test]
fn focused_switch_reports_keyboard_change() {
    let ctx = egui::Context::default();
    let mut on = false;
    let pal = Palette::dark();
    let mut first = ctx.run_ui(egui::RawInput::default(), |ui| {
        switch(ui, &pal, &mut on, "Visual bell").request_focus();
    });
    first.textures_delta.clear();
    let press = egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let mut second = ctx.run_ui(egui::RawInput { events: vec![press], ..Default::default() }, |ui| {
        switch(ui, &pal, &mut on, "Visual bell");
    });
    second.textures_delta.clear();
    assert!(on);
    assert!(second.platform_output.events.iter().any(|event| {
        let info = event.widget_info();
        info.role == egui::Role::Switch && info.label.as_deref() == Some("Visual bell") && info.selected == Some(true)
    }));
}

/// A settings-style row: title and description on the left, a switch on the right.
pub fn switch_row(ui: &mut Ui, pal: &Palette, title: &str, desc: &str, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).size(13.5).color(pal.text));
            if !desc.is_empty() {
                ui.label(RichText::new(desc).size(12.0).color(pal.faint));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if switch(ui, pal, on, title).clicked() {
                changed = true;
            }
        });
    });
    changed
}

/// A segmented control: one track, the chosen segment raised. Returns the clicked index.
pub fn segmented(ui: &mut Ui, pal: &Palette, id: &str, labels: &[&str], selected: usize) -> Option<usize> {
    let font = FontId::proportional(12.5);
    let galleys: Vec<_> = labels.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), pal.text)).collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 22.0).collect();
    let pad = 3.0;
    let total = widths.iter().sum::<f32>() + pad * 2.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, CONTROL_H), Sense::hover());
    ui.painter().rect(rect, 8.0, pal.control, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let mut x = rect.left() + pad;
    let segs: Vec<Rect> = widths
        .iter()
        .map(|w| {
            let seg = Rect::from_min_size(pos2(x, rect.top() + pad), vec2(*w, CONTROL_H - pad * 2.0));
            x += w;
            seg
        })
        .collect();
    let gid = ui.id().with(("segmented", id));
    if let Some(sel) = segs.get(selected) {
        let l = motion::glide(ui.ctx(), gid.with("l"), sel.left());
        let r = motion::glide(ui.ctx(), gid.with("r"), sel.right());
        let thumb = Rect::from_x_y_ranges(l..=r, sel.y_range());
        ui.painter().rect(thumb, 6.0, pal.active, Stroke::new(1.0, pal.border_hi), StrokeKind::Inside);
    }
    let mut clicked = None;
    for (i, (g, seg)) in galleys.into_iter().zip(segs).enumerate() {
        let r = ui.interact(seg, gid.with(i), Sense::click());
        let on = i == selected;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, r.enabled(), on, labels[i]));
        focus_ring(ui, pal, &r);
        let hot = if on { 0.0 } else { motion::hover(ui, &r) };
        let color = if on { pal.text } else { motion::mix(pal.dim, pal.text, hot) };
        ui.painter().galley(seg.center() - g.size() / 2.0, g, color);
        if r.clicked() && !on {
            clicked = Some(i);
        }
    }
    clicked
}

/// Icon-only segmented control (e.g. grid / list).
pub fn icon_segmented(ui: &mut Ui, pal: &Palette, id: &str, items: &[(Icon, &str)], selected: usize) -> Option<usize> {
    let pad = 3.0;
    let seg_w = 30.0;
    let (rect, _) = ui.allocate_exact_size(vec2(seg_w * items.len() as f32 + pad * 2.0, CONTROL_H), Sense::hover());
    ui.painter().rect(rect, 8.0, pal.control, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let gid = ui.id().with(("isegmented", id));
    let seg = |i: usize| Rect::from_min_size(pos2(rect.left() + pad + seg_w * i as f32, rect.top() + pad), vec2(seg_w, CONTROL_H - pad * 2.0));
    let sel = seg(selected.min(items.len() - 1));
    let l = motion::glide(ui.ctx(), gid.with("l"), sel.left());
    ui.painter().rect(
        Rect::from_min_size(pos2(l, sel.top()), sel.size()),
        6.0,
        pal.active,
        Stroke::new(1.0, pal.border_hi),
        StrokeKind::Inside,
    );
    let mut clicked = None;
    for (i, (ic, tip)) in items.iter().enumerate() {
        let r = ui.interact(seg(i), gid.with(i), Sense::click()).on_hover_text(*tip);
        let on = i == selected;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, r.enabled(), on, *tip));
        focus_ring(ui, pal, &r);
        let hot = motion::hover(ui, &r);
        let col = if on { pal.text } else { motion::mix(pal.faint, pal.text, hot) };
        icons::paint(ui.painter(), Rect::from_center_size(seg(i).center(), vec2(15.0, 15.0)), *ic, col);
        if r.clicked() && !on {
            clicked = Some(i);
        }
    }
    clicked
}

// --- tags ------------------------------------------------------------------------------

const TAG_H: f32 = 20.0;

pub fn tag_width(p: &egui::Painter, tag: &str) -> f32 {
    p.layout_no_wrap(tag.to_string(), FontId::proportional(11.5), Color32::PLACEHOLDER).size().x + 25.0
}

/// A tag chip: a soft neutral pill with the tag's colour as a small dot.
pub fn paint_tag(p: &egui::Painter, pal: &Palette, left: f32, cy: f32, tag: &str) -> Rect {
    let rect = Rect::from_min_size(pos2(left, cy - TAG_H / 2.0), vec2(tag_width(p, tag), TAG_H));
    paint_tag_in(p, pal, rect, tag);
    rect
}

fn paint_tag_in(p: &egui::Painter, pal: &Palette, rect: Rect, tag: &str) {
    let c = theme::tag_color(pal, tag);
    p.rect(rect, TAG_H / 2.0, motion::mix(pal.control, c, if pal.dark { 0.10 } else { 0.08 }), Stroke::new(1.0, motion::mix(pal.border, c, 0.18)), StrokeKind::Inside);
    p.circle_filled(pos2(rect.left() + 10.0, rect.center().y), 3.0, c);
    let g = p.layout_no_wrap(tag.to_string(), FontId::proportional(11.5), pal.text);
    p.galley(pos2(rect.left() + 17.0, rect.center().y - g.size().y / 2.0), g, pal.text);
}

/// Tags as chips with a text box after them. A comma or Enter turns the typed text into a
/// chip, Backspace in an empty box removes the last one, × removes any. Existing tags that
/// match what is typed are offered underneath. Returns true when `tags` changed.
pub fn tag_input(ui: &mut Ui, pal: &Palette, id: &str, tags: &mut Vec<String>, buf: &mut String, width: f32, known: &[String]) -> bool {
    let mut changed = false;
    let text_id = Id::new(("tag-input", id));
    let focused = ui.memory(|m| m.has_focus(text_id));
    let add = |tags: &mut Vec<String>, t: &str| -> bool {
        let t = t.trim().trim_matches(',').trim();
        if t.is_empty() || tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            return false;
        }
        tags.push(t.to_string());
        true
    };
    let frame = egui::Frame::new()
        .fill(pal.control)
        .stroke(Stroke::new(1.0, if focused { pal.accent.gamma_multiply(0.7) } else { pal.border }))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(6, 5));
    let resp = frame
        .show(ui, |ui| {
            ui.set_width(width - 14.0);
            ui.set_min_height(CONTROL_H - 12.0);
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            ui.horizontal_wrapped(|ui| {
                let mut remove = None;
                for (i, t) in tags.iter().enumerate() {
                    let w = tag_width(ui.painter(), t) + 14.0;
                    let (r, _) = ui.allocate_exact_size(vec2(w, TAG_H), Sense::hover());
                    paint_tag_in(ui.painter(), pal, r, t);
                    let x = Rect::from_center_size(pos2(r.right() - 10.0, r.center().y), vec2(14.0, 14.0));
                    let xr = ui.interact(x, Id::new(("tag-x", id, i)), Sense::click());
                    let hot = motion::hover(ui, &xr);
                    icons::paint(ui.painter(), x.shrink(2.5), Icon::Close, motion::mix(pal.faint, pal.text, hot));
                    if xr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        remove = Some(i);
                    }
                }
                if let Some(i) = remove {
                    tags.remove(i);
                    changed = true;
                }
                let was_empty = buf.is_empty();
                let te = ui.add(
                    egui::TextEdit::singleline(buf)
                        .id(text_id)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::symmetric(4, 0))
                        .font(egui::FontId::proportional(13.0))
                        .vertical_align(egui::Align::Center)
                        .min_size(vec2(0.0, TAG_H))
                        .desired_width((ui.max_rect().right() - ui.cursor().left() - 14.0).max(90.0))
                        .hint_text(if tags.is_empty() { "Type a tag, then comma or Enter" } else { "Add a tag" }),
                );
                if te.changed() {
                    changed |= split_tags(tags, buf);
                }
                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    changed |= add(tags, buf);
                    buf.clear();
                    te.request_focus();
                }
                if te.has_focus() && was_empty && ui.input(|i| i.key_pressed(egui::Key::Backspace)) && tags.pop().is_some() {
                    changed = true;
                }
            });
        })
        .response;
    if resp.interact(Sense::click()).clicked() {
        ui.memory_mut(|m| m.request_focus(text_id));
    }
    // Suggestions: tags used elsewhere, filtered by what is typed.
    let q = buf.trim().to_lowercase();
    let sugg: Vec<&String> = known.iter().filter(|k| !tags.iter().any(|t| t.eq_ignore_ascii_case(k)) && (q.is_empty() || k.to_lowercase().contains(&q))).take(8).collect();
    if !sugg.is_empty() {
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            ui.label(egui::RichText::new("Used before").size(11.5).color(pal.faint));
            for k in sugg {
                let w = tag_width(ui.painter(), k);
                let (r, resp) = ui.allocate_exact_size(vec2(w, TAG_H), Sense::click());
                let h = motion::hover(ui, &resp);
                let mut pp = ui.painter().clone();
                pp.set_opacity(0.55 + 0.45 * h);
                paint_tag(&pp, pal, r.left(), r.center().y, k);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    changed |= add(tags, k);
                    buf.clear();
                }
            }
        });
    }
    changed
}

/// Move every comma-terminated piece of `buf` into `tags` (trimmed, no duplicates, case
/// ignored); what follows the last comma stays in `buf`. Returns true when a tag was added.
pub fn split_tags(tags: &mut Vec<String>, buf: &mut String) -> bool {
    if !buf.contains(',') {
        return false;
    }
    let mut added = false;
    let parts: Vec<String> = buf.split(',').map(|x| x.to_string()).collect();
    for p in &parts[..parts.len() - 1] {
        let t = p.trim();
        if !t.is_empty() && !tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            tags.push(t.to_string());
            added = true;
        }
    }
    *buf = parts.last().cloned().unwrap_or_default().trim_start().to_string();
    added
}

#[cfg(test)]
mod tag_tests {
    #[test]
    fn comma_splits_tags() {
        let mut tags = vec!["prod".to_string()];
        let mut buf = "web, EU,  , Prod,db".to_string();
        assert!(super::split_tags(&mut tags, &mut buf));
        assert_eq!(tags, ["prod", "web", "EU"]);
        assert_eq!(buf, "db");
        let mut buf = "cache".to_string();
        assert!(!super::split_tags(&mut tags, &mut buf));
        assert_eq!(buf, "cache");
    }
}

// --- badges ----------------------------------------------------------------------------

pub fn badge_width(p: &egui::Painter, text: &str, dot: bool) -> f32 {
    let w = p.layout_no_wrap(text.to_string(), FontId::proportional(11.5), Color32::WHITE).size().x;
    (w + 16.0 + if dot { 11.0 } else { 0.0 }).max(BADGE_H)
}

/// Paint a badge whose left edge is at `left`, vertically centred on `cy`.
#[allow(clippy::too_many_arguments)]
pub fn paint_badge(p: &egui::Painter, left: f32, cy: f32, text: &str, fg: Color32, fill: Color32, border: Option<Color32>, dot: Option<Color32>) -> Rect {
    let w = badge_width(p, text, dot.is_some());
    let rect = Rect::from_min_size(pos2(left, cy - BADGE_H / 2.0), vec2(w, BADGE_H));
    p.rect(rect, BADGE_H / 2.0, fill, border.map(|c| Stroke::new(1.0, c)).unwrap_or(Stroke::NONE), StrokeKind::Inside);
    let mut x = rect.left() + 8.0;
    if let Some(d) = dot {
        p.circle_filled(pos2(x + 3.0, rect.center().y), 3.0, d);
        x += 11.0;
    }
    let g = p.layout_no_wrap(text.to_string(), FontId::proportional(11.5), fg);
    p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
    rect
}

pub fn badge(ui: &mut Ui, text: &str, fg: Color32, fill: Color32, border: Option<Color32>, dot: Option<Color32>) -> Response {
    let w = badge_width(ui.painter(), text, dot.is_some());
    let (rect, r) = ui.allocate_exact_size(vec2(w, BADGE_H), Sense::hover());
    paint_badge(ui.painter(), rect.left(), rect.center().y, text, fg, fill, border, dot);
    r
}

pub fn count_badge(ui: &mut Ui, pal: &Palette, n: usize) {
    badge(ui, &n.to_string(), pal.dim, pal.hover, None, None);
}

/// A tag or state: tinted fill, faint border in the same hue, a dot.
pub fn status_pill(ui: &mut Ui, text: &str, color: Color32) -> Response {
    badge(ui, text, color, color.gamma_multiply(0.12), Some(color.gamma_multiply(0.35)), Some(color))
}

/// A small keyboard-shortcut chip.
pub fn kbd(ui: &mut Ui, pal: &Palette, text: &str) {
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(11.0), pal.dim);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 10.0, 18.0), Sense::hover());
    ui.painter().rect(rect, 4.0, pal.hover, Stroke::new(1.0, pal.border_hi), StrokeKind::Inside);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, pal.dim);
}

// --- containers ------------------------------------------------------------------------

/// A form section title with a hairline.
pub fn section(ui: &mut Ui, pal: &Palette, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title.to_uppercase()).size(11.0).color(pal.faint).font(theme::semibold(11.0)));
    ui.add_space(2.0);
}

/// Page title row with an optional count badge and a subtitle beneath.
pub fn page_title(ui: &mut Ui, pal: &Palette, title: &str, count: Option<usize>, subtitle: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(theme::semibold(22.0)).color(pal.text));
        if let Some(n) = count {
            ui.add_space(2.0);
            count_badge(ui, pal, n);
        }
    });
    if !subtitle.is_empty() {
        ui.add_space(-2.0);
        ui.label(RichText::new(subtitle).size(13.0).color(pal.dim));
    }
}

/// An empty state: big icon in a soft tile, a title, a line of text and an optional action.
pub fn empty_state(ui: &mut Ui, pal: &Palette, icon: Icon, title: &str, text: &str, action: Option<(&str, Icon)>) -> bool {
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        ui.add_space(48.0);
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
        ui.painter().rect(rect, 16.0, pal.accent_soft, Stroke::new(1.0, pal.accent.gamma_multiply(0.25)), StrokeKind::Inside);
        icons::paint(ui.painter(), rect.shrink(16.0), icon, pal.accent);
        ui.add_space(12.0);
        ui.label(RichText::new(title).font(theme::semibold(16.0)).color(pal.text));
        if !text.is_empty() {
            ui.add_space(2.0);
            ui.label(RichText::new(text).size(13.0).color(pal.dim));
        }
        if let Some((label, ic)) = action {
            ui.add_space(12.0);
            if primary(ui, pal, Some(ic), label).clicked() {
                clicked = true;
            }
        }
    });
    clicked
}

pub fn no_matches(ui: &mut Ui, pal: &Palette, query: &mut String) {
    if empty_state(ui, pal, Icon::Search, "No results for this search", "", Some(("Clear search", Icon::Close))) {
        query.clear();
    }
}

// --- overlays --------------------------------------------------------------------------

/// A centred modal over a dimmed backdrop. Returns (content result, backdrop clicked).
pub fn modal<R>(ctx: &egui::Context, pal: &Palette, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    ctx.data_mut(|d| d.insert_temp(Id::new("overlay-open"), true));
    let t = motion::ease_out(motion::since_shown(ctx, Id::new(("modal", id))) / motion::SLOW);
    let backdrop = egui::Area::new(Id::new(("modal-backdrop", id)))
        .order(egui::Order::Middle)
        .fixed_pos(Pos2::ZERO)
        .show(ctx, |ui| {
            let rect = ctx.content_rect();
            let r = ui.allocate_rect(rect, Sense::click());
            let veil = if pal.dark { Color32::from_black_alpha((150.0 * t) as u8) } else { Color32::from_rgba_unmultiplied(0x14, 0x17, 0x1C, (46.0 * t) as u8) };
            ui.painter().rect_filled(rect, window_rounding(ctx), veil);
            r.clicked()
        })
        .inner;
    let inner = egui::Area::new(Id::new(("modal", id)))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, [0.0, (1.0 - t) * 14.0])
        .show(ctx, |ui| {
            ui.set_opacity(t);
            egui::Frame::new()
                .fill(pal.elevated)
                .corner_radius(14.0)
                .stroke(Stroke::new(1.0, pal.border_hi))
                .shadow(egui::epaint::Shadow { offset: [0, 16], blur: 40, spread: 0, color: Color32::from_black_alpha(((if pal.dark { 110.0 } else { 38.0 }) * t) as u8) })
                .inner_margin(22)
                .show(ui, |ui| {
                    ui.set_width(width);
                    add(ui)
                })
                .inner
        })
        .inner;
    (inner, backdrop)
}

/// The header of a modal or drawer: title, subtitle and a close button. Returns true on close.
pub fn dialog_header(ui: &mut Ui, pal: &Palette, title: &str, subtitle: &str) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).font(theme::semibold(17.0)).color(pal.text));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).size(12.5).color(pal.dim));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if small_icon(ui, pal, Icon::Close, "Close (Esc)").clicked() {
                close = true;
            }
        });
    });
    close
}

/// A panel that slides in from the right edge of `area`, over the content.
pub fn drawer<R>(ctx: &egui::Context, pal: &Palette, id: &str, area: Rect, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ctx.data_mut(|d| d.insert_temp(Id::new("overlay-open"), true));
    let t = motion::ease_out(motion::since_shown(ctx, Id::new(("drawer", id))) / motion::SLOW);
    let w = width.min(area.width() - 40.0);
    let x = area.right() - w * t - 8.0 * t;
    let rect = Rect::from_min_size(pos2(x, area.top() + 8.0), vec2(w, area.height() - 16.0));
    egui::Area::new(Id::new(("drawer-shade", id))).order(egui::Order::Middle).fixed_pos(area.min).show(ctx, |ui| {
        ui.painter().rect_filled(area, CornerRadius { nw: 0, ne: 0, sw: 0, se: 12 }, Color32::from_black_alpha((if pal.dark { 70.0 } else { 25.0 } * t) as u8));
    });
    egui::Area::new(Id::new(("drawer", id)))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.set_opacity(t.max(0.2));
            egui::Frame::new()
                .fill(pal.elevated)
                .corner_radius(12.0)
                .stroke(Stroke::new(1.0, pal.border_hi))
                .shadow(egui::epaint::Shadow { offset: [-6, 10], blur: 34, spread: 0, color: Color32::from_black_alpha(if pal.dark { 120 } else { 40 }) })
                .inner_margin(egui::Margin::symmetric(22, 18))
                .show(ui, |ui| {
                    ui.set_width(rect.width() - 44.0);
                    ui.set_height(rect.height() - 36.0);
                    add(ui)
                })
                .inner
        })
        .inner
}

// --- loaders ---------------------------------------------------------------------------

/// An arc chasing itself round a ring.
pub fn paint_spinner(p: &egui::Painter, c: Pos2, r: f32, color: Color32, time: f64) {
    let start = (time as f32 * 5.0) % std::f32::consts::TAU;
    let n = 24;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = start + i as f32 / n as f32 * 4.4;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.circle_stroke(c, r, Stroke::new(2.0, color.gamma_multiply(0.18)));
    p.add(egui::Shape::line(pts, egui::epaint::PathStroke::new(2.0, color)));
}

pub fn spinner(ui: &mut Ui, pal: &Palette, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let time = ui.input(|i| i.time);
    paint_spinner(ui.painter(), rect.center(), size / 2.0 - 1.5, pal.accent, time);
    ui.ctx().request_repaint();
}

/// A thin progress bar.
pub fn progress(ui: &mut Ui, pal: &Palette, frac: f32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 2.0, pal.active);
    let w = rect.width() * frac.clamp(0.0, 1.0);
    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), 2.0, pal.accent);
}

// --- toasts ----------------------------------------------------------------------------

#[derive(Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub born: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

/// Draw toasts stacked at the bottom right; drops the ones that have expired.
pub fn toasts(ctx: &egui::Context, pal: &Palette, list: &mut Vec<Toast>, bottom_offset: f32) {
    let now = ctx.input(|i| i.time);
    list.retain(|t| now - t.born < 4.5);
    if list.is_empty() {
        return;
    }
    let screen = ctx.content_rect();
    let mut y = screen.bottom() - 20.0 - bottom_offset;
    for (i, t) in list.iter().enumerate().rev() {
        let age = (now - t.born) as f32;
        let a_in = motion::ease_out(age / 0.22);
        let a_out = motion::ease_out((4.5 - age) / 0.35);
        let alpha = a_in.min(a_out);
        let (icon, col) = match t.kind {
            ToastKind::Info => (Icon::Info, pal.accent),
            ToastKind::Success => (Icon::Check, pal.green),
            ToastKind::Error => (Icon::Alert, pal.red),
        };
        let font = FontId::proportional(13.0);
        let g = ctx.fonts_mut(|f| f.layout(t.text.clone(), font, pal.text, 340.0));
        let h = g.size().y + 24.0;
        let w = g.size().x + 64.0;
        let rect = Rect::from_min_size(pos2(screen.right() - 20.0 - w + (1.0 - a_in) * 30.0, y - h), vec2(w, h));
        y -= h + 8.0;
        egui::Area::new(Id::new(("toast", i))).order(egui::Order::Tooltip).fixed_pos(rect.min).interactable(false).show(ctx, |ui| {
            ui.set_opacity(alpha);
            let p = ui.painter();
            p.add(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if pal.dark { 110 } else { 35 }) }.as_shape(rect, 10.0));
            p.rect(rect, 10.0, pal.elevated, Stroke::new(1.0, pal.border_hi), StrokeKind::Inside);
            p.rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 10.0), vec2(3.0, rect.height() - 20.0)), 2.0, col);
            icons::paint(p, Rect::from_center_size(pos2(rect.left() + 26.0, rect.top() + 12.0 + 9.0), vec2(16.0, 16.0)), icon, col);
            p.galley(pos2(rect.left() + 44.0, rect.top() + 12.0), g, pal.text);
        });
    }
    ctx.request_repaint();
}

/// Human-readable byte counts.
pub fn fmt_bytes(n: u64) -> String {
    const K: f64 = 1024.0;
    let f = n as f64;
    if f < K {
        format!("{} B", n)
    } else if f < K * K {
        format!("{:.1} KB", f / K)
    } else if f < K * K * K {
        format!("{:.1} MB", f / K / K)
    } else {
        format!("{:.2} GB", f / K / K / K)
    }
}

/// "3 min ago" style relative time for a unix-millisecond timestamp.
pub fn ago(ms: i64) -> String {
    if ms <= 0 {
        return "never".into();
    }
    let now = crate::model::now_ms();
    let s = ((now - ms) / 1000).max(0);
    if s < 45 {
        "just now".into()
    } else if s < 3600 {
        format!("{} min ago", (s + 30) / 60)
    } else if s < 86_400 {
        format!("{} h ago", s / 3600)
    } else if s < 86_400 * 30 {
        format!("{} d ago", s / 86_400)
    } else {
        fmt_date(ms)
    }
}

pub fn fmt_date(ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(ms).single() {
        Some(t) => t.format("%Y-%m-%d %H:%M").to_string(),
        None => "-".into(),
    }
}

/// `text` cut to fit `max_w` in `font`, ending in "…" when it was cut.
pub fn elide(p: &egui::Painter, text: &str, font: &FontId, max_w: f32) -> String {
    let width = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    if max_w <= 0.0 {
        return String::new();
    }
    if width(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |n: usize| format!("{}…", chars[..n].iter().collect::<String>().trim_end());
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if width(&cut(mid)) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

pub fn fmt_duration(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    if s < 60 {
        format!("{}s", s)
    } else if s < 3600 {
        if s % 60 == 0 {
            format!("{}m", s / 60)
        } else {
            format!("{}m {}s", s / 60, s % 60)
        }
    } else {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    }
}

/// Open a web address in the default browser, or a file or folder with its default app.
pub fn open_url(url: &str) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (verb, target) = (wide("open"), wide(url));
        unsafe {
            ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), target.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(url).spawn();
    }
}
