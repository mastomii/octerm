//! The Octerm mark and wordmark, drawn from their vector artwork (`docs/brand/*.svg`).
//!
//! egui cannot fill shapes with holes, so the artwork is rasterised here: a small scanline
//! filler with 4×4 supersampling. The app draws the mark and wordmark as cached textures at the
//! exact pixel size on screen, and `--export-brand` writes the app icons from the same paths.

use egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions};

/// Brand colours.
pub const MINT: [u8; 4] = [0x2F, 0xE3, 0x9B, 255];
/// The mint for light backgrounds: bright mint is about 1.5:1 on white, this is about 4:1.
pub const MINT_DEEP: [u8; 4] = [0x0A, 0x8A, 0x5C, 255];
/// The prompt on the app icon.
pub const TILE: [u8; 4] = [0x1A, 0x1D, 0x23, 255];

/// "Oc" of the wordmark (Outfit SemiBold, as outlines), in the lockup's 330×100 grid.
const WORD_OC: &str = "M135.70186335403727 62.62111801242236Q131.16770186335404 62.62111801242236 127.53416149068323 60.54037267080746Q123.90062111801242 58.45962732919255 121.75776397515529 54.88819875776397Q119.61490683229813 51.316770186335404 119.61490683229813 46.90683229813665Q119.61490683229813 42.49689440993789 121.72670807453416 38.98757763975155Q123.83850931677019 35.47826086956522 127.50310559006212 33.39751552795031Q131.16770186335404 31.316770186335404 135.63975155279502 31.316770186335404Q140.2360248447205 31.316770186335404 143.8695652173913 33.39751552795031Q147.50310559006212 35.47826086956522 149.61490683229812 38.98757763975155Q151.72670807453414 42.49689440993789 151.72670807453414 46.90683229813665Q151.72670807453414 51.316770186335404 149.61490683229812 54.88819875776397Q147.50310559006212 58.45962732919255 143.8695652173913 60.54037267080746Q140.2360248447205 62.62111801242236 135.70186335403727 62.62111801242236ZM135.63975155279502 55.04347826086956Q137.93788819875778 55.04347826086956 139.70807453416148 54.01863354037267Q141.47826086956522 52.993788819875775 142.44099378881987 51.161490683229815Q143.40372670807454 49.329192546583855 143.40372670807454 46.96894409937888Q143.40372670807454 44.608695652173914 142.40993788819875 42.80745341614907Q141.41614906832297 41.006211180124225 139.67701863354037 39.98136645962733Q137.93788819875778 38.95652173913044 135.63975155279502 38.95652173913044Q133.40372670807454 38.95652173913044 131.66459627329192 39.98136645962733Q129.92546583850933 41.006211180124225 128.93167701863354 42.80745341614907Q127.93788819875776 44.608695652173914 127.93788819875776 46.96894409937888Q127.93788819875776 49.329192546583855 128.93167701863354 51.161490683229815Q129.92546583850933 52.993788819875775 131.66459627329192 54.01863354037267Q133.40372670807454 55.04347826086956 135.63975155279502 55.04347826086956ZM171.1055900621118 62.62111801242236Q166.50931677018633 62.62111801242236 162.8447204968944 60.57142857142857Q159.1801242236025 58.52173913043478 157.06832298136646 54.981366459627324Q154.95652173913044 51.440993788819874 154.95652173913044 47.03105590062112Q154.95652173913044 42.559006211180126 157.06832298136646 39.018633540372676Q159.1801242236025 35.47826086956522 162.87577639751552 33.39751552795031Q166.57142857142856 31.316770186335404 171.1055900621118 31.316770186335404Q174.64596273291926 31.316770186335404 177.6273291925466 32.62111801242236Q180.6086956521739 33.92546583850932 182.78260869565216 36.34782608695652L177.56521739130434 41.62732919254658Q176.38509316770185 40.32298136645963 174.7391304347826 39.63975155279503Q173.09316770186334 38.95652173913044 171.1055900621118 38.95652173913044Q168.8695652173913 38.95652173913044 167.09937888198758 39.98136645962733Q165.32919254658384 41.006211180124225 164.30434782608694 42.776397515527954Q163.27950310559007 44.54658385093168 163.27950310559007 46.96894409937888Q163.27950310559007 49.329192546583855 164.30434782608694 51.161490683229815Q165.32919254658384 52.993788819875775 167.09937888198758 54.01863354037267Q168.8695652173913 55.04347826086956 171.1055900621118 55.04347826086956Q173.1552795031056 55.04347826086956 174.80124223602485 54.329192546583855Q176.4472049689441 53.61490683229814 177.62732919254657 52.24844720496894L182.90683229813664 57.52795031055901Q180.6086956521739 60.01242236024845 177.6273291925466 61.316770186335404Q174.64596273291926 62.62111801242236 171.1055900621118 62.62111801242236Z";
/// "term" of the wordmark.
const WORD_TERM: &str = "M191.416149068323 62.0V19.515527950310556H199.55279503105592V62.0ZM184.39751552795033 39.14285714285714V32.0H206.57142857142858V39.14285714285714ZM224.7701863354037 62.62111801242236Q220.04968944099377 62.62111801242236 216.38509316770185 60.60248447204969Q212.72049689440993 58.58385093167702 210.5776397515528 55.04347826086956Q208.43478260869566 51.50310559006211 208.43478260869566 46.96894409937888Q208.43478260869566 42.49689440993789 210.51552795031057 38.98757763975155Q212.59627329192546 35.47826086956522 216.19875776397515 33.39751552795031Q219.80124223602485 31.316770186335404 224.2111801242236 31.316770186335404Q228.55900621118013 31.316770186335404 231.88198757763973 33.27329192546584Q235.20496894409936 35.22981366459628 237.09937888198755 38.61490683229814Q238.99378881987576 42.0 238.99378881987576 46.285714285714285Q238.99378881987576 47.09316770186335 238.9006211180124 47.931677018633536Q238.80745341614906 48.77018633540373 238.55900621118013 49.82608695652174L213.3416149068323 49.88819875776397V43.80124223602485L234.7701863354037 43.73913043478261L231.47826086956522 46.285714285714285Q231.35403726708074 43.61490683229813 230.51552795031057 41.81366459627329Q229.67701863354037 40.01242236024845 228.09316770186336 39.04968944099379Q226.50931677018633 38.086956521739125 224.2111801242236 38.086956521739125Q221.7888198757764 38.086956521739125 219.98757763975155 39.17391304347826Q218.1863354037267 40.26086956521739 217.22360248447205 42.21739130434783Q216.26086956521738 44.173913043478265 216.26086956521738 46.84472049689441Q216.26086956521738 49.577639751552795 217.28571428571428 51.59627329192547Q218.31055900621118 53.61490683229814 220.23602484472048 54.70186335403727Q222.1614906832298 55.7888198757764 224.70807453416148 55.7888198757764Q227.0062111801242 55.7888198757764 228.8695652173913 55.01242236024845Q230.73291925465838 54.2360248447205 232.09937888198758 52.683229813664596L236.88198757763973 57.46583850931677Q234.70807453416148 60.01242236024845 231.57142857142856 61.316770186335404Q228.43478260869566 62.62111801242236 224.7701863354037 62.62111801242236ZM244.0248447204969 62.0V32.0H252.16149068322983V62.0ZM252.16149068322983 45.41614906832298 248.9937888198758 43.30434782608695Q249.5527950310559 37.77639751552795 252.22360248447205 34.577639751552795Q254.8944099378882 31.37888198757764 259.9254658385093 31.37888198757764Q262.0993788819876 31.37888198757764 263.8385093167702 32.09316770186336Q265.5776397515528 32.80745341614907 267.00621118012424 34.422360248447205L261.9130434782609 40.26086956521739Q261.2298136645963 39.515527950310556 260.2670807453416 39.14285714285714Q259.30434782608694 38.77018633540373 258.0621118012422 38.77018633540373Q255.45341614906832 38.77018633540373 253.8074534161491 40.41614906832298Q252.16149068322983 42.06211180124224 252.16149068322983 45.41614906832298ZM269.80124223602485 62.0V32.0H277.9378881987578V62.0ZM289.36645962732916 62.0V44.29813664596273Q289.36645962732916 41.68944099378882 287.72049689440996 40.22981366459628Q286.0745341614907 38.77018633540373 283.6521739130435 38.77018633540373Q282.0372670807453 38.77018633540373 280.7329192546584 39.422360248447205Q279.42857142857144 40.07453416149068 278.68322981366464 41.316770186335404Q277.9378881987578 42.559006211180126 277.9378881987578 44.29813664596273L274.7701863354037 42.745341614906835Q274.7701863354037 39.267080745341616 276.2919254658385 36.72049689440994Q277.81366459627327 34.173913043478265 280.4223602484472 32.776397515527954Q283.03105590062114 31.37888198757764 286.3229813664596 31.37888198757764Q289.42857142857144 31.37888198757764 291.9751552795031 32.776397515527954Q294.52173913043475 34.173913043478265 296.0124223602484 36.68944099378882Q297.5031055900621 39.20496894409938 297.5031055900621 42.745341614906835V62.0ZM308.93167701863354 62.0V44.29813664596273Q308.93167701863354 41.68944099378882 307.2857142857143 40.22981366459628Q305.639751552795 38.77018633540373 303.2173913043478 38.77018633540373Q301.6645962732919 38.77018633540373 300.32919254658384 39.422360248447205Q298.99378881987576 40.07453416149068 298.2484472049689 41.316770186335404Q297.5031055900621 42.559006211180126 297.5031055900621 44.29813664596273L292.8447204968944 43.18012422360248Q293.09316770186336 39.577639751552795 294.77018633540376 36.93788819875776Q296.4472049689441 34.29813664596273 299.1801242236025 32.838509316770185Q301.9130434782609 31.37888198757764 305.2670807453416 31.37888198757764Q308.62111801242236 31.37888198757764 311.2919254658385 32.776397515527954Q313.9627329192547 34.173913043478265 315.51552795031057 36.78260869565217Q317.06832298136646 39.391304347826086 317.06832298136646 42.993788819875775V62.0Z";

type Pt = [f32; 2];
/// A closed outline; a shape is one or more of them, filled with the non-zero rule like SVG:
/// overlapping parts (the bar and stem of a "t") join, and counter-wound inner outlines (the
/// hole of an "o") stay open.
type Poly = Vec<Pt>;

/// Parse the absolute path commands the artwork uses (M L H V Q Z) into closed outlines.
fn parse(d: &str) -> Vec<Poly> {
    let mut toks: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in d.chars() {
        if c.is_ascii_alphabetic() {
            if !cur.is_empty() {
                toks.push(std::mem::take(&mut cur));
            }
            toks.push(c.to_string());
        } else if c == ' ' || c == ',' {
            if !cur.is_empty() {
                toks.push(std::mem::take(&mut cur));
            }
        } else if c == '-' && !cur.is_empty() && !cur.ends_with('e') {
            toks.push(std::mem::take(&mut cur));
            cur.push(c);
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    let mut out: Vec<Poly> = Vec::new();
    let mut poly: Poly = Vec::new();
    let mut pos: Pt = [0.0, 0.0];
    let mut cmd = 'M';
    let mut i = 0;
    let num = |i: &mut usize| -> f32 {
        let v = toks.get(*i).and_then(|t| t.parse().ok()).unwrap_or(0.0);
        *i += 1;
        v
    };
    while i < toks.len() {
        let t = &toks[i];
        if t.len() == 1 && t.chars().next().unwrap().is_ascii_alphabetic() {
            cmd = t.chars().next().unwrap();
            i += 1;
            if cmd == 'Z' {
                if poly.len() > 2 {
                    out.push(std::mem::take(&mut poly));
                }
                poly.clear();
                continue;
            }
        }
        match cmd {
            'M' => {
                if poly.len() > 2 {
                    out.push(std::mem::take(&mut poly));
                }
                poly.clear();
                pos = [num(&mut i), num(&mut i)];
                poly.push(pos);
                cmd = 'L';
            }
            'L' => {
                pos = [num(&mut i), num(&mut i)];
                poly.push(pos);
            }
            'H' => {
                pos = [num(&mut i), pos[1]];
                poly.push(pos);
            }
            'V' => {
                pos = [pos[0], num(&mut i)];
                poly.push(pos);
            }
            'Q' => {
                let c = [num(&mut i), num(&mut i)];
                let e = [num(&mut i), num(&mut i)];
                for k in 1..=8 {
                    let t = k as f32 / 8.0;
                    let u = 1.0 - t;
                    poly.push([u * u * pos[0] + 2.0 * u * t * c[0] + t * t * e[0], u * u * pos[1] + 2.0 * u * t * c[1] + t * t * e[1]]);
                }
                pos = e;
            }
            _ => i += 1,
        }
    }
    if poly.len() > 2 {
        out.push(poly);
    }
    out
}

fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Poly {
    let mut p = Vec::new();
    let corners = [(x + w - r, y + r, -90.0f32), (x + w - r, y + h - r, 0.0), (x + r, y + h - r, 90.0), (x + r, y + r, 180.0)];
    for (cx, cy, start) in corners {
        for k in 0..=6 {
            let a = (start + 90.0 * k as f32 / 6.0).to_radians();
            p.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
    }
    p
}

/// The mark, in its 100×100 grid: a dome on four tentacles.
fn mark_shapes() -> Vec<Vec<Poly>> {
    let mut dome = Vec::new();
    for k in 0..=32 {
        let a = std::f32::consts::PI * (1.0 + k as f32 / 32.0);
        dome.push([50.0 + 40.0 * a.cos(), 50.0 + 40.0 * a.sin()]);
    }
    dome.push([90.0, 54.0]);
    for k in 1..=6 {
        let a = (k as f32 / 6.0) * std::f32::consts::FRAC_PI_2;
        dome.push([82.0 + 8.0 * a.cos(), 54.0 + 8.0 * a.sin()]);
    }
    dome.push([18.0, 62.0]);
    for k in 1..=6 {
        let a = std::f32::consts::FRAC_PI_2 + (k as f32 / 6.0) * std::f32::consts::FRAC_PI_2;
        dome.push([18.0 + 8.0 * a.cos(), 54.0 + 8.0 * a.sin()]);
    }
    vec![
        vec![dome],
        vec![round_rect(22.0, 55.0, 8.0, 29.0, 4.0)],
        vec![round_rect(38.0, 55.0, 8.0, 37.0, 4.0)],
        vec![round_rect(54.0, 55.0, 8.0, 37.0, 4.0)],
        vec![round_rect(70.0, 55.0, 8.0, 29.0, 4.0)],
    ]
}

/// The `>_` prompt on the dome: polylines and their stroke width.
fn prompt() -> (Vec<Vec<Pt>>, f32) {
    (vec![vec![[34.0, 31.0], [42.0, 38.0], [34.0, 45.0]], vec![[48.0, 45.0], [60.0, 45.0]]], 3.4)
}

/// One layer: shapes filled in `color`, with the prompt either cut out (`prompt: None`, so what
/// is below shows) or painted in a colour.
pub struct Layer {
    shapes: Vec<Vec<Poly>>,
    color: [u8; 4],
    cut: Option<(Vec<Vec<Pt>>, f32, Option<[u8; 4]>)>,
}

/// Where the row at `y` crosses the outlines of `shape` and which way each edge runs, sorted.
fn crossings(shape: &[Poly], y: f32, xs: &mut Vec<(f32, i32)>) {
    xs.clear();
    for poly in shape {
        let n = poly.len();
        for k in 0..n {
            let (a, b) = (poly[k], poly[(k + 1) % n]);
            let dir = if a[1] <= y && b[1] > y {
                1
            } else if b[1] <= y && a[1] > y {
                -1
            } else {
                continue;
            };
            xs.push((a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]), dir));
        }
    }
    xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
}

fn near_lines(lines: &[Vec<Pt>], half: f32, p: Pt) -> bool {
    for l in lines {
        for w in l.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx * dx + dy * dy;
            let t = if len == 0.0 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len).clamp(0.0, 1.0) };
            let (qx, qy) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
            if qx * qx + qy * qy <= half * half {
                return true;
            }
        }
    }
    false
}

/// Rasterise `layers` (drawn in order) over the `view` area of their grid into a `w`×`h`
/// RGBA image (not premultiplied).
pub fn render(layers: &[Layer], view: [f32; 4], w: usize, h: usize) -> Vec<u8> {
    const S: usize = 4;
    let (vx, vy, vw, vh) = (view[0], view[1], view[2] - view[0], view[3] - view[1]);
    let mut acc = vec![[0f32; 4]; w * h];
    let mut xs = Vec::new();
    let mut rows: Vec<Vec<(f32, i32)>> = Vec::new();
    for py in 0..h {
        for sy in 0..S {
            let y = vy + (py as f32 + (sy as f32 + 0.5) / S as f32) / h as f32 * vh;
            rows.clear();
            for l in layers {
                for shape in &l.shapes {
                    crossings(shape, y, &mut xs);
                    rows.push(xs.clone());
                }
            }
            for px in 0..w {
                for sx in 0..S {
                    let x = vx + (px as f32 + (sx as f32 + 0.5) / S as f32) / w as f32 * vw;
                    let mut col: Option<[u8; 4]> = None;
                    let mut r = 0;
                    for l in layers {
                        let mut inside = false;
                        for _ in &l.shapes {
                            let wind: i32 = rows[r].iter().take_while(|c| c.0 < x).map(|c| c.1).sum();
                            inside |= wind != 0;
                            r += 1;
                        }
                        if !inside {
                            continue;
                        }
                        match &l.cut {
                            Some((lines, width, paint)) if near_lines(lines, width / 2.0, [x, y]) => {
                                if let Some(c) = paint {
                                    col = Some(*c);
                                }
                            }
                            _ => col = Some(l.color),
                        }
                    }
                    if let Some(c) = col {
                        let a = c[3] as f32 / 255.0;
                        let px_acc = &mut acc[py * w + px];
                        px_acc[0] += c[0] as f32 * a;
                        px_acc[1] += c[1] as f32 * a;
                        px_acc[2] += c[2] as f32 * a;
                        px_acc[3] += a;
                    }
                }
            }
        }
    }
    let n = (S * S) as f32;
    let mut out = Vec::with_capacity(w * h * 4);
    for a in acc {
        let alpha = a[3] / n;
        if alpha <= 0.0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            out.extend_from_slice(&[(a[0] / a[3]).round() as u8, (a[1] / a[3]).round() as u8, (a[2] / a[3]).round() as u8, (alpha * 255.0).round() as u8]);
        }
    }
    out
}

/// The mark in `ink`, with the prompt cut out (`prompt` None) or painted.
pub fn mark_layer(ink: [u8; 4], prompt_color: Option<[u8; 4]>) -> Layer {
    let (lines, width) = prompt();
    Layer { shapes: mark_shapes(), color: ink, cut: Some((lines, width, prompt_color)) }
}

/// The app icon: the mint mark alone on a transparent background, filling the icon, with the
/// prompt in dark grey so it reads on light and dark taskbars alike. `px` pixels wide.
pub fn app_icon(px: usize) -> Vec<u8> {
    render(&[mark_layer(MINT, Some(TILE))], MARK_VIEW, px, px)
}

/// The mark's area in its grid, a square around the artwork.
const MARK_VIEW: [f32; 4] = [8.0, 9.0, 92.0, 93.0];
/// The wordmark's area in the lockup grid.
/// From the top of the "t" (y 18) to just under the baseline.
const WORD_VIEW: [f32; 4] = [118.0, 18.0, 319.0, 64.0];
/// The same, carried on below the baseline as far again as the "t" rises above the lowercase
/// letters (y 31.3 to 62.6): the middle of this box is the middle of those letters, so centred
/// beside the mark the word looks centred.
const WORD_VIEW_CENTRED: [f32; 4] = [118.0, 18.0, 319.0, 76.0];

fn word_view(centred: bool) -> [f32; 4] {
    if centred { WORD_VIEW_CENTRED } else { WORD_VIEW }
}

/// Box height for a "t" `size` high.
pub fn word_box(size: f32, centred: bool) -> f32 {
    let v = word_view(centred);
    size * (v[3] - v[1]) / (WORD_VIEW[3] - WORD_VIEW[1])
}

fn c32(c: Color32) -> [u8; 4] {
    [c.r(), c.g(), c.b(), 255]
}

fn texture(ctx: &Context, key: String, w: usize, h: usize, make: impl FnOnce() -> Vec<u8>) -> TextureHandle {
    let id = egui::Id::new(("brand", key.clone()));
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let img = ColorImage::from_rgba_unmultiplied([w, h], &make());
    let t = ctx.load_texture(key, img, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

fn pixels(ctx: &Context, rect: Rect) -> (usize, usize) {
    let ppp = ctx.pixels_per_point();
    (((rect.width() * ppp).round() as usize).max(1), ((rect.height() * ppp).round() as usize).max(1))
}

/// Paint the mark in `rect` (square), with the prompt cut out: bright mint on dark, deep mint
/// on light.
pub fn paint_mark(p: &egui::Painter, rect: Rect, dark: bool) {
    let (w, h) = pixels(p.ctx(), rect);
    let t = texture(p.ctx(), format!("mark-{}-{}x{}", dark, w, h), w, h, || render(&[mark_layer(if dark { MINT } else { MINT_DEEP }, None)], MARK_VIEW, w, h));
    p.image(t.id(), rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
}

/// Width of the wordmark for a given height.
pub fn word_width(height: f32, centred: bool) -> f32 {
    let v = word_view(centred);
    height * (v[2] - v[0]) / (v[3] - v[1])
}

/// Paint the wordmark ("Oc" in `oc`, "term" in brand mint) in `rect`.
pub fn paint_word(p: &egui::Painter, rect: Rect, oc: Color32, dark: bool, centred: bool) {
    let (w, h) = pixels(p.ctx(), rect);
    let term = if dark { MINT } else { MINT_DEEP };
    let oc = c32(oc);
    let t = texture(p.ctx(), format!("word-{:?}-{}-{}-{}x{}", oc, dark, centred, w, h), w, h, || {
        let a = Layer { shapes: vec![parse(WORD_OC)], color: oc, cut: None };
        let b = Layer { shapes: vec![parse(WORD_TERM)], color: term, cut: None };
        render(&[a, b], word_view(centred), w, h)
    });
    p.image(t.id(), rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
}

/// Write the icons the builds and installers use: `icon.png` (256 px), `octerm.ico` (Windows),
/// `octerm.icns` (macOS) and `icon-512.png` (Linux).
pub fn export(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let png = |px: usize| -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, px as u32, px as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().map_err(|e| e.to_string())?;
            wr.write_image_data(&app_icon(px)).map_err(|e| e.to_string())?;
        }
        Ok(out)
    };
    std::fs::write(dir.join("icon.png"), png(256)?).map_err(|e| e.to_string())?;
    // An .ico with PNG images inside, which Windows reads from Vista on.
    let sizes = [16usize, 20, 24, 32, 40, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|s| png(*s)).collect::<Result<_, _>>()?;
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (s, img) in sizes.iter().zip(&images) {
        let b = if *s >= 256 { 0u8 } else { *s as u8 };
        ico.extend_from_slice(&[b, b, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(img.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += img.len();
    }
    for img in &images {
        ico.extend_from_slice(img);
    }
    std::fs::write(dir.join("octerm.ico"), ico).map_err(|e| e.to_string())?;
    // An .icns for the macOS app bundle: PNG images, each under its own type code.
    let entries: [(&[u8; 4], usize); 10] = [
        (b"icp4", 16),
        (b"icp5", 32),
        (b"ic11", 32),
        (b"ic12", 64),
        (b"ic07", 128),
        (b"ic13", 256),
        (b"ic08", 256),
        (b"ic14", 512),
        (b"ic09", 512),
        (b"ic10", 1024),
    ];
    let mut body = Vec::new();
    for (code, px) in entries {
        let img = png(px)?;
        body.extend_from_slice(code);
        body.extend_from_slice(&((img.len() + 8) as u32).to_be_bytes());
        body.extend_from_slice(&img);
    }
    let mut icns = Vec::new();
    icns.extend_from_slice(b"icns");
    icns.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    icns.extend_from_slice(&body);
    std::fs::write(dir.join("octerm.icns"), icns).map_err(|e| e.to_string())?;
    // The Linux desktop icon.
    std::fs::write(dir.join("icon-512.png"), png(512)?).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_wordmark_parses_into_letters() {
        // "Oc": the O (two outlines) and the c; "term": t (two parts), e (two), r (two), m (three).
        assert!(super::parse(super::WORD_OC).len() >= 3);
        assert!(super::parse(super::WORD_TERM).len() >= 7);
    }

    #[test]
    fn overlapping_strokes_join() {
        // Where the bar of the "t" crosses its stem (x 195, y 35) must be filled, not a hole.
        let l = super::Layer { shapes: vec![super::parse(super::WORD_TERM)], color: [0, 0, 0, 255], cut: None };
        let img = super::render(&[l], [194.0, 34.0, 196.0, 36.0], 2, 2);
        assert!(img.chunks(4).all(|p| p[3] == 255), "{:?}", img);
        // And the counter of the "e" stays open.
        let l = super::Layer { shapes: vec![super::parse(super::WORD_TERM)], color: [0, 0, 0, 255], cut: None };
        let img = super::render(&[l], [223.0, 40.5, 225.0, 41.5], 2, 1);
        assert!(img.chunks(4).all(|p| p[3] == 0), "{:?}", img);
    }

    #[test]
    fn the_icon_is_the_mark_alone() {
        let img = super::app_icon(64);
        assert_eq!(img[3], 0, "the corner is see-through");
        let dome = (20 * 64 + 32) * 4;
        assert_eq!(&img[dome..dome + 4], &super::MINT[..]);
    }
}

#[cfg(test)]
mod preview {
    /// Writes the wordmark big, to look at: `cargo test write_word_preview -- --ignored`.
    #[test]
    #[ignore]
    fn write_word_preview() {
        let (w, h) = (1206usize, 276usize);
        let a = super::Layer { shapes: vec![super::parse(super::WORD_OC)], color: [255, 255, 255, 255], cut: None };
        let b = super::Layer { shapes: vec![super::parse(super::WORD_TERM)], color: super::MINT, cut: None };
        let img = super::render(&[a, b], super::WORD_VIEW, w, h);
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&img).unwrap();
        }
        std::fs::write(std::env::temp_dir().join("octerm-word.png"), out).unwrap();
    }
}
