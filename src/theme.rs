//! Colours, type and spacing for Octerm.
//!
//! Surfaces are deep ink-navy (dark) or soft mist (light). The brand colour is Mint, the green
//! of the cursor in the Octerm wordmark, used for focus, the active tab and primary actions only. Inter is the interface
//! face (the wordmark is vector artwork, see `brand`), and the terminal uses a system monospace font.

use egui::{Color32, Context, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use egui::epaint::text::{has_emoji_presentation, FontPriority, GlyphBitmap, GlyphRasterizer, GlyphRasterizerRequest, RasterizedGlyph};
use twemoji_assets::png::PngTwemojiAsset;

pub const SIDEBAR_WIDTH: f32 = 248.0;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub window: Color32,
    pub content: Color32,
    pub elevated: Color32,
    pub control: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub border: Color32,
    pub border_hi: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub selection: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub red: Color32,
    pub blue: Color32,
    pub dark: bool,
}

impl Palette {
    /// Blend from `a` to `b` (0 = a, 1 = b) for the light/dark crossfade.
    pub fn blend(a: &Palette, b: &Palette, t: f32) -> Palette {
        let m = |x: Color32, y: Color32| crate::motion::mix(x, y, t);
        Palette {
            window: m(a.window, b.window),
            content: m(a.content, b.content),
            elevated: m(a.elevated, b.elevated),
            control: m(a.control, b.control),
            hover: m(a.hover, b.hover),
            active: m(a.active, b.active),
            border: m(a.border, b.border),
            border_hi: m(a.border_hi, b.border_hi),
            text: m(a.text, b.text),
            dim: m(a.dim, b.dim),
            faint: m(a.faint, b.faint),
            accent: m(a.accent, b.accent),
            accent_soft: m(a.accent_soft, b.accent_soft),
            on_accent: m(a.on_accent, b.on_accent),
            selection: m(a.selection, b.selection),
            green: m(a.green, b.green),
            amber: m(a.amber, b.amber),
            red: m(a.red, b.red),
            blue: m(a.blue, b.blue),
            dark: if t < 0.5 { a.dark } else { b.dark },
        }
    }

    /// Dark: deep ink-navy surfaces (#0D1117), cool white text, Mint #3DDC97 for focus and
    /// primary actions (the colour of the cursor in the wordmark).
    pub fn dark() -> Self {
        Palette {
            window: rgb(0x080B0F),
            content: rgb(0x0D1117),
            elevated: rgb(0x131920),
            control: rgb(0x111720),
            hover: rgb(0x19212B),
            active: rgb(0x212A36),
            border: rgb(0x1D242E),
            border_hi: rgb(0x2B3441),
            text: rgb(0xE6EDF3),
            dim: rgb(0x9AA6B4),
            faint: rgb(0x8492A1),
            accent: rgb(0x3DDC97),
            accent_soft: rgb(0x0F2A20),
            on_accent: rgb(0x05140D),
            selection: rgb(0x163A2B),
            green: rgb(0x3FB950),
            amber: rgb(0xD9A23C),
            red: rgb(0xF06A6A),
            blue: rgb(0x58A6FF),
            dark: true,
        }
    }

    /// Light: warm paper surfaces (#F4F5F2 page, white cards, #DADDD6 hairlines), ink text
    /// #14171C and a deep green #0E8059 for primary actions.
    pub fn light() -> Self {
        Palette {
            window: rgb(0xECEEE9),
            content: rgb(0xF6F7F4),
            elevated: rgb(0xFFFFFF),
            control: rgb(0xFFFFFF),
            hover: rgb(0xE8EAE4),
            active: rgb(0xDFE2DA),
            border: rgb(0xDFE2DB),
            border_hi: rgb(0xCDD1C8),
            text: rgb(0x14171C),
            dim: rgb(0x555B66),
            faint: rgb(0x5D6370),
            accent: rgb(0x0E8059),
            accent_soft: rgb(0xDDF1E7),
            on_accent: rgb(0xFFFFFF),
            selection: rgb(0xC9EAD9),
            green: rgb(0x1A7F37),
            amber: rgb(0x9A6700),
            red: rgb(0xC9302C),
            blue: rgb(0x1F6FD1),
            dark: false,
        }
    }
}

pub fn apply(ctx: &Context, p: &Palette) {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.dark_mode = p.dark;
    v.override_text_color = Some(p.text);
    v.panel_fill = p.content;
    v.window_fill = p.elevated;
    v.window_stroke = Stroke::new(1.0, p.border_hi);
    v.extreme_bg_color = p.control;
    v.text_edit_bg_color = Some(p.control);
    v.faint_bg_color = p.hover;
    v.code_bg_color_set(p.hover);
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.amber;
    v.error_fg_color = p.red;
    v.selection.bg_fill = p.selection;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 30,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 120 } else { 40 }),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 110 } else { 35 }),
    };
    v.text_cursor.stroke = Stroke::new(2.0, p.accent);

    let r = CornerRadius::same(7);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.elevated;
    w.noninteractive.weak_bg_fill = p.elevated;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.dim);
    w.noninteractive.corner_radius = r;
    w.inactive.bg_fill = p.control;
    w.inactive.weak_bg_fill = p.control;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = r;
    w.inactive.expansion = 0.0;
    w.hovered.bg_fill = p.hover;
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_stroke = Stroke::new(1.0, p.border_hi);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = p.active;
    w.active.weak_bg_fill = p.active;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;
    w.open.bg_fill = p.active;
    w.open.weak_bg_fill = p.active;
    w.open.bg_stroke = Stroke::new(1.0, p.border_hi);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    w.open.corner_radius = r;

    let mut style = egui::Style::default();
    style.visuals = v;
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(13.5)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Heading, semibold(21.0)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(8.0, 7.0);
    s.button_padding = egui::vec2(12.0, 6.0);
    s.window_margin = egui::Margin::same(14);
    s.menu_margin = egui::Margin::same(6);
    s.interact_size.y = 30.0;
    s.combo_width = 140.0;
    s.icon_width = 15.0;
    s.icon_width_inner = 8.0;
    s.icon_spacing = 7.0;
    s.scroll.bar_width = 8.0;
    s.scroll.floating = true;
    style.interaction.selectable_labels = false;
    style.animation_time = 0.14;
    ctx.set_theme(if p.dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    ctx.all_styles_mut(|st| *st = style.clone());
}

/// `Visuals::code_bg_color` moved into a struct in recent egui; keep the call site tidy.
trait CodeBg {
    fn code_bg_color_set(&mut self, c: Color32);
}
impl CodeBg for egui::Visuals {
    fn code_bg_color_set(&mut self, c: Color32) {
        self.code.bg_color = c;
    }
}

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Inter SemiBold.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// The terminal face chosen in settings.
pub fn term(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("term".into()))
}

/// Bold variant of the terminal face (falls back to the regular face).
pub fn term_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("term-bold".into()))
}

/// Name of the monospace face that ships inside egui, always available.
pub const BUILTIN_MONO: &str = "Hack (built-in)";

/// Terminal font names that can be offered: every installed monospace family, then Hack.
pub fn mono_font_names() -> Vec<String> {
    let mut v: Vec<String> = crate::fontscan::all().iter().map(|f| f.name.clone()).collect();
    v.push(BUILTIN_MONO.to_string());
    v
}

fn fonts_dir() -> std::path::PathBuf {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    std::path::Path::new(&windir).join("Fonts")
}

fn emoji_asset(cluster: &str) -> Option<&'static PngTwemojiAsset> {
    // Twemoji's lookup reads at most ten scalars. Never render just a prefix.
    if cluster.is_ascii() || cluster.chars().nth(10).is_some() {
        return None;
    }
    if cluster.is_ascii() {
        return None;
    }
    let joined = cluster.contains('\u{200d}');
    if cluster.contains('\u{fe0e}') || !(joined || cluster.ends_with('\u{20e3}') || has_emoji_presentation(cluster)) {
        return None;
    }
    // Twemoji omits VS16 on symbols, keycaps and a few joined sequences.
    PngTwemojiAsset::from_emoji(cluster).or_else(|| {
        let mut normalized = cluster.replace('\u{fe0f}', "");
        if joined {
            if let Some(asset) = PngTwemojiAsset::from_emoji(&normalized) {
                return Some(asset);
            }
            normalized = normalized.split('\u{200d}').map(|part| {
                if !has_emoji_presentation(part) && PngTwemojiAsset::from_emoji(part).is_some() {
                    format!("{part}\u{fe0f}")
                } else {
                    part.to_owned()
                }
            }).collect::<Vec<_>>().join("\u{200d}");
        }
        PngTwemojiAsset::from_emoji(&normalized)
    })
}

fn color_emoji(request: &GlyphRasterizerRequest<'_>) -> Option<RasterizedGlyph> {
    let png = emoji_asset(request.cluster)?;
    let mut pixels = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8();
    // Resize premultiplied pixels so transparent edges don't darken small glyphs.
    for pixel in pixels.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for c in &mut pixel.0[..3] {
            *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
        }
    }
    let size = request.font_size_px.round().clamp(1.0, egui::epaint::text::MAX_GLYPH_SIZE as f32);
    let scaled = image::imageops::resize(&pixels, size as u32, size as u32, image::imageops::FilterType::Triangle);
    Some(RasterizedGlyph {
        bitmap: GlyphBitmap {
            image: egui::ColorImage::from_rgba_premultiplied([size as usize; 2], &scaled),
            offset_px: egui::vec2(0.0, -(size * 0.85).round()),
            is_color: true,
        },
        advance_px: size,
    })
}

/// Load Inter, symbol fallbacks and the terminal face `mono` (a display name
/// from `mono_font_names`). Returns true when a real bold face was found for the terminal.
pub fn install_fonts(ctx: &Context, mono: &str) -> bool {
    use egui::FontData;
    use std::sync::Arc;
    let mut fonts = egui::FontDefinitions::default();
    let put = |fonts: &mut egui::FontDefinitions, name: &str, data: FontData| {
        fonts.font_data.insert(name.to_string(), Arc::new(data));
    };
    put(&mut fonts, "inter", FontData::from_static(include_bytes!("../assets/fonts/Inter-Regular.ttf")));
    put(&mut fonts, "inter-semi", FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")));
    let dir = fonts_dir();
    let load = |name: &str| std::fs::read(dir.join(name)).ok();
    // Share the font bytes across families and terminal font changes. CJK
    // collections in particular can be tens of megabytes each.
    static FALLBACKS: std::sync::OnceLock<Vec<FontData>> = std::sync::OnceLock::new();
    let mut fallback = Vec::new();
    let faces = FALLBACKS.get_or_init(|| {
        crate::fontscan::fallbacks().iter().filter_map(|p| std::fs::read(p).ok().map(FontData::from_owned)).collect()
    });
    for (i, face) in faces.iter().enumerate() {
        let name = format!("fallback-{i}");
        put(&mut fonts, &name, face.clone());
        fallback.push(name);
    }
    let defaults = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let builtin_mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let chain = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(fallback.iter().cloned());
        v.extend(defaults.iter().cloned());
        v.push("Hack".into()); // Box drawing characters on systems without symbol fonts.
        v
    };
    fonts.families.insert(FontFamily::Proportional, chain("inter"));
    fonts.families.insert(FontFamily::Name("semibold".into()), chain("inter-semi"));

    // Interface monospace: Cascadia Mono or Consolas when present.
    let mut ui_mono = builtin_mono.clone();
    for name in ["CascadiaMono.ttf", "consola.ttf"] {
        if let Some(b) = load(name) {
            put(&mut fonts, "ui-mono", FontData::from_owned(b));
            ui_mono.insert(0, "ui-mono".into());
            break;
        }
    }
    ui_mono.extend(fallback.iter().cloned());
    fonts.families.insert(FontFamily::Monospace, ui_mono);

    // Terminal face.
    let mut term = builtin_mono.clone();
    let mut term_bold = builtin_mono.clone();
    let mut has_bold = false;
    if mono == BUILTIN_MONO {
        // egui's own Hack: nothing to load.
    } else if let Some(choice) = crate::fontscan::all().iter().find(|f| f.name == mono) {
        if let Ok(b) = std::fs::read(&choice.regular) {
            put(&mut fonts, "term", FontData::from_owned(b));
            term.insert(0, "term".into());
            term_bold.insert(0, "term".into());
        }
        if let Some(Ok(b)) = choice.bold.as_ref().map(std::fs::read) {
            put(&mut fonts, "term-b", FontData::from_owned(b));
            term_bold.insert(0, "term-b".into());
            has_bold = true;
        }
    } else if let Some(b) = load("CascadiaMono.ttf").or_else(|| load("consola.ttf")) {
        put(&mut fonts, "term", FontData::from_owned(b));
        term.insert(0, "term".into());
        term_bold.insert(0, "term".into());
    }
    // Every face, interface and terminal alike: light hinting snaps stems vertically only, so
    // glyphs keep their designed shapes and spacing while staying crisp. egui's default
    // ("normal") hinting also fits them horizontally, which squeezes and breaks letters such as
    // a, e and s apart at 100% display scale; no hinting at all turns them blurry.
    for fd in fonts.font_data.values_mut() {
        let d = Arc::make_mut(fd);
        d.tweak.hinting_target = egui::epaint::text::HintingTarget::Smooth(egui::epaint::text::SmoothHinting { light: true, symmetric_rendering: false, preserve_linear_metrics: false });
    }
    term.extend(fallback.iter().cloned());
    term_bold.extend(fallback.iter().cloned());
    fonts.families.insert(FontFamily::Name("term".into()), term);
    fonts.families.insert(FontFamily::Name("term-bold".into()), term_bold);
    ctx.set_fonts(fonts);
    ctx.add_glyph_rasterizer(GlyphRasterizer::new("octerm::emoji", color_emoji).with_priority(FontPriority::Highest));
    has_bold
}

#[test]
fn fallback_glyphs_reach_interface_and_both_terminal_faces() {
    let ctx = Context::default();
    install_fonts(&ctx, BUILTIN_MONO);
    let mut output = ctx.run_ui(Default::default(), |ui| {
        ui.fonts_mut(|fonts| {
            for family in [FontFamily::Proportional, FontFamily::Monospace, FontFamily::Name("semibold".into()), FontFamily::Name("term".into()), FontFamily::Name("term-bold".into())] {
                let font = egui::FontId::new(14.0, family);
                assert!(fonts.has_glyphs(&font, "éΩЖ─│😀🚀"));
                for sample in ["😀", "🇮🇩", "👩🏽‍💻", "👨‍👩‍👧‍👦", "👁️‍🗨️", "1️⃣", "1\u{20e3}", "❤️", "🏳️‍🌈", "🏳‍🌈"] {
                    let galley = fonts.layout_no_wrap(sample.into(), font.clone(), Color32::WHITE);
                    assert!(galley.rows[0].row.glyphs[0].is_color, "{sample} in {font:?}");
                }
                let plain = fonts.layout_no_wrap("A1#♥✔😀\u{fe0e}".into(), font.clone(), Color32::WHITE);
                assert!(plain.rows[0].row.glyphs.iter().all(|g| !g.is_color));
                for (name, sample) in [
                    ("msyh.ttc", "中文日本語"),
                    ("malgun.ttf", "한국어"),
                    ("leelawui.ttf", "ไทย"),
                    ("nirmala.ttc", "हबতత"),
                    ("JetBrainsMonoNerdFontMono-Regular.ttf", ""),
                ] {
                    if crate::fontscan::fallbacks().iter().any(|p| p.file_name().is_some_and(|s| s.eq_ignore_ascii_case(std::ffi::OsStr::new(name)))) {
                        assert!(fonts.has_glyphs(&font, sample), "missing {sample} from {name} in {font:?}");
                    }
                }
            }
        });
    });
    output.textures_delta.clear();
}

/// Colour for a host tag. Well-known environment names get fixed hues, the rest a stable
/// hue picked from the text.
pub fn tag_color(p: &Palette, tag: &str) -> Color32 {
    match tag.to_ascii_lowercase().as_str() {
        "prod" | "production" | "live" => p.red,
        "staging" | "stage" | "uat" => p.amber,
        "dev" | "development" => p.green,
        "test" | "testing" | "qa" => p.blue,
        "local" | "home" | "lab" | "homelab" => p.dim,
        other => {
            let h = other.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
            let hues = [p.accent, p.blue, p.green, p.amber, rgb(0xC98BF0), rgb(0x4FC1D9)];
            hues[(h as usize) % hues.len()]
        }
    }
}
