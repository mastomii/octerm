//! Line icons drawn with the painter on a 24-unit grid (in the spirit of Lucide), so they stay
//! crisp at every size and take any colour. No font glyphs, no image files.

use egui::{epaint::PathStroke, pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Server,
    Key,
    Terminal,
    Folder,
    FolderPlus,
    File,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    ArrowUp,
    Plus,
    Search,
    Settings,
    Sun,
    Moon,
    Sidebar,
    Close,
    Play,
    Stop,
    Copy,
    Trash,
    Edit,
    Upload,
    Download,
    Refresh,
    Forward,
    History,
    Shield,
    Code,
    Grid,
    List,
    Bolt,
    Lock,
    User,
    Check,
    Alert,
    Monitor,
    Eye,
    Send,
    Import,
    Layers,
    Sort,
    Info,
    Cloud,
    Phone,
}

/// Paint `icon` centred in `rect` (a square works best) with strokes of `color`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    let s = side / 24.0;
    let o = rect.center() - vec2(12.0 * s, 12.0 * s);
    let at = |x: f32, y: f32| -> Pos2 { pos2(o.x + x * s, o.y + y * s) };
    let w = (1.75 * s).clamp(1.1, 2.4);
    let st = Stroke::new(w, color);
    let line = |pts: &[(f32, f32)]| {
        let v: Vec<Pos2> = pts.iter().map(|(x, y)| at(*x, *y)).collect();
        p.add(Shape::line(v, PathStroke::new(w, color)));
    };
    let closed = |pts: &[(f32, f32)]| {
        let v: Vec<Pos2> = pts.iter().map(|(x, y)| at(*x, *y)).collect();
        p.add(Shape::closed_line(v, PathStroke::new(w, color)));
    };
    let rrect = |x: f32, y: f32, ww: f32, hh: f32, r: f32| {
        p.rect_stroke(Rect::from_min_size(at(x, y), vec2(ww * s, hh * s)), r * s, st, StrokeKind::Middle);
    };
    let circle = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r * s, st);
    };
    let dot = |x: f32, y: f32, r: f32| {
        p.circle_filled(at(x, y), r * s, color);
    };
    let arc = |cx: f32, cy: f32, r: f32, from: f32, to: f32| {
        let n = 18;
        let v: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / n as f32).to_radians();
                at(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        p.add(Shape::line(v, PathStroke::new(w, color)));
    };
    match icon {
        Icon::Server => {
            rrect(3.0, 3.5, 18.0, 7.0, 2.0);
            rrect(3.0, 13.5, 18.0, 7.0, 2.0);
            dot(7.0, 7.0, 1.1);
            dot(7.0, 17.0, 1.1);
            line(&[(11.0, 7.0), (17.0, 7.0)]);
            line(&[(11.0, 17.0), (17.0, 17.0)]);
        }
        Icon::Key => {
            circle(7.5, 15.5, 4.5);
            line(&[(10.7, 12.3), (20.0, 3.0)]);
            line(&[(16.0, 7.0), (19.0, 10.0)]);
            line(&[(18.5, 4.5), (21.0, 7.0)]);
        }
        Icon::Terminal => {
            rrect(2.5, 4.0, 19.0, 16.0, 2.5);
            line(&[(6.5, 9.0), (9.5, 12.0), (6.5, 15.0)]);
            line(&[(12.0, 15.5), (17.0, 15.5)]);
        }
        Icon::Folder => {
            closed(&[(3.0, 6.5), (3.0, 18.5), (21.0, 18.5), (21.0, 8.5), (12.0, 8.5), (10.0, 5.5), (4.0, 5.5)]);
        }
        Icon::FolderPlus => {
            closed(&[(3.0, 6.5), (3.0, 18.5), (21.0, 18.5), (21.0, 8.5), (12.0, 8.5), (10.0, 5.5), (4.0, 5.5)]);
            line(&[(12.0, 11.0), (12.0, 16.0)]);
            line(&[(9.5, 13.5), (14.5, 13.5)]);
        }
        Icon::File => {
            closed(&[(6.0, 2.5), (14.0, 2.5), (19.0, 7.5), (19.0, 21.5), (6.0, 21.5)]);
            line(&[(14.0, 2.5), (14.0, 7.5), (19.0, 7.5)]);
            line(&[(9.0, 13.0), (16.0, 13.0)]);
            line(&[(9.0, 17.0), (14.0, 17.0)]);
        }
        Icon::ChevronRight => line(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]),
        Icon::ChevronDown => line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        Icon::ChevronUp => line(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)]),
        Icon::ArrowUp => {
            line(&[(12.0, 19.0), (12.0, 5.0)]);
            line(&[(6.0, 11.0), (12.0, 5.0), (18.0, 11.0)]);
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Search => {
            circle(10.5, 10.5, 6.5);
            line(&[(15.5, 15.5), (20.5, 20.5)]);
        }
        Icon::Settings => {
            circle(12.0, 12.0, 3.0);
            // Eight short teeth around a ring.
            circle(12.0, 12.0, 7.0);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                line(&[(12.0 + 7.0 * a.cos(), 12.0 + 7.0 * a.sin()), (12.0 + 9.5 * a.cos(), 12.0 + 9.5 * a.sin())]);
            }
        }
        Icon::Sun => {
            circle(12.0, 12.0, 4.0);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                line(&[(12.0 + 7.0 * a.cos(), 12.0 + 7.0 * a.sin()), (12.0 + 9.0 * a.cos(), 12.0 + 9.0 * a.sin())]);
            }
        }
        Icon::Moon => {
            // A closed crescent: the outer disc from 3 o'clock round to 12 o'clock, then the
            // inner bite back again.
            let mut pts: Vec<(f32, f32)> = Vec::new();
            let n = 24;
            for i in 0..=n {
                let a = (270.0 * i as f32 / n as f32).to_radians();
                pts.push((12.0 + 8.6 * a.cos(), 12.0 + 8.6 * a.sin()));
            }
            let (cx, cy, r) = (16.3, 7.7, 6.08);
            for i in 1..n {
                let a = (225.0 - 180.0 * i as f32 / n as f32).to_radians();
                pts.push((cx + r * a.cos(), cy + r * a.sin()));
            }
            closed(&pts);
        }
        Icon::Sidebar => {
            rrect(3.0, 4.0, 18.0, 16.0, 2.5);
            line(&[(9.5, 4.5), (9.5, 19.5)]);
            line(&[(5.5, 8.0), (7.0, 8.0)]);
            line(&[(5.5, 11.0), (7.0, 11.0)]);
        }
        Icon::Close => {
            line(&[(6.5, 6.5), (17.5, 17.5)]);
            line(&[(17.5, 6.5), (6.5, 17.5)]);
        }
        Icon::Play => closed(&[(7.0, 4.5), (19.0, 12.0), (7.0, 19.5)]),
        Icon::Stop => rrect(6.0, 6.0, 12.0, 12.0, 2.0),
        Icon::Copy => {
            rrect(8.5, 8.5, 12.5, 12.5, 2.0);
            line(&[(5.5, 15.5), (4.5, 15.5), (3.0, 14.0), (3.0, 4.5), (4.5, 3.0), (14.0, 3.0), (15.5, 4.5), (15.5, 5.5)]);
        }
        Icon::Trash => {
            line(&[(3.5, 6.5), (20.5, 6.5)]);
            line(&[(9.0, 6.5), (9.0, 3.5), (15.0, 3.5), (15.0, 6.5)]);
            closed(&[(5.5, 6.5), (6.5, 20.5), (17.5, 20.5), (18.5, 6.5)]);
            line(&[(10.0, 10.5), (10.0, 16.5)]);
            line(&[(14.0, 10.5), (14.0, 16.5)]);
        }
        Icon::Edit => {
            closed(&[(16.5, 3.5), (20.5, 7.5), (8.5, 19.5), (3.5, 20.5), (4.5, 15.5)]);
            line(&[(14.0, 6.0), (18.0, 10.0)]);
        }
        Icon::Upload => {
            line(&[(12.0, 15.0), (12.0, 3.5)]);
            line(&[(7.0, 8.5), (12.0, 3.5), (17.0, 8.5)]);
            line(&[(3.5, 15.0), (3.5, 20.5), (20.5, 20.5), (20.5, 15.0)]);
        }
        Icon::Download => {
            line(&[(12.0, 3.5), (12.0, 15.0)]);
            line(&[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]);
            line(&[(3.5, 15.0), (3.5, 20.5), (20.5, 20.5), (20.5, 15.0)]);
        }
        Icon::Refresh => {
            arc(12.0, 12.0, 8.0, -60.0, 250.0);
            line(&[(15.2, 3.4), (16.4, 6.9), (19.8, 5.4)]);
        }
        Icon::Forward => {
            line(&[(3.5, 8.0), (18.5, 8.0)]);
            line(&[(15.0, 4.5), (18.5, 8.0), (15.0, 11.5)]);
            line(&[(20.5, 16.0), (5.5, 16.0)]);
            line(&[(9.0, 12.5), (5.5, 16.0), (9.0, 19.5)]);
        }
        Icon::History => {
            arc(12.0, 12.0, 8.5, 160.0, 520.0);
            line(&[(3.0, 8.0), (3.6, 12.6), (7.5, 10.8)]);
            line(&[(12.0, 7.5), (12.0, 12.0), (15.0, 14.0)]);
        }
        Icon::Shield => {
            closed(&[(12.0, 2.5), (20.0, 5.5), (20.0, 11.5), (17.5, 17.0), (12.0, 21.5), (6.5, 17.0), (4.0, 11.5), (4.0, 5.5)]);
            line(&[(8.5, 12.0), (11.0, 14.5), (15.5, 9.5)]);
        }
        Icon::Code => {
            line(&[(8.0, 7.0), (3.0, 12.0), (8.0, 17.0)]);
            line(&[(16.0, 7.0), (21.0, 12.0), (16.0, 17.0)]);
            line(&[(13.5, 4.5), (10.5, 19.5)]);
        }
        Icon::Grid => {
            rrect(3.5, 3.5, 7.0, 7.0, 1.5);
            rrect(13.5, 3.5, 7.0, 7.0, 1.5);
            rrect(3.5, 13.5, 7.0, 7.0, 1.5);
            rrect(13.5, 13.5, 7.0, 7.0, 1.5);
        }
        Icon::List => {
            for y in [6.0, 12.0, 18.0] {
                dot(4.5, y, 1.1);
                line(&[(8.5, y), (20.5, y)]);
            }
        }
        Icon::Bolt => closed(&[(13.5, 2.5), (4.5, 13.5), (11.5, 13.5), (10.5, 21.5), (19.5, 10.5), (12.5, 10.5)]),
        Icon::Lock => {
            rrect(4.5, 10.5, 15.0, 10.5, 2.0);
            line(&[(8.0, 10.5), (8.0, 7.5)]);
            arc(12.0, 7.5, 4.0, 180.0, 360.0);
            line(&[(16.0, 7.5), (16.0, 10.5)]);
        }
        Icon::User => {
            circle(12.0, 8.0, 4.0);
            arc(12.0, 21.0, 7.5, 200.0, 340.0);
        }
        Icon::Check => line(&[(5.0, 12.5), (10.0, 17.5), (19.5, 7.0)]),
        Icon::Alert => {
            closed(&[(12.0, 3.0), (21.5, 20.0), (2.5, 20.0)]);
            line(&[(12.0, 9.5), (12.0, 14.0)]);
            dot(12.0, 17.0, 1.1);
        }
        Icon::Info => {
            circle(12.0, 12.0, 9.0);
            line(&[(12.0, 11.0), (12.0, 16.5)]);
            dot(12.0, 7.8, 1.1);
        }
        Icon::Cloud => {
            arc(7.5, 14.5, 4.0, 90.0, 250.0);
            arc(12.5, 11.5, 5.5, 195.0, 345.0);
            arc(17.5, 14.5, 4.0, 280.0, 450.0);
            line(&[(7.5, 18.5), (17.5, 18.5)]);
        }
        Icon::Phone => {
            rrect(6.5, 2.5, 11.0, 19.0, 2.5);
            line(&[(10.5, 18.0), (13.5, 18.0)]);
        }
        Icon::Monitor => {
            rrect(2.5, 3.5, 19.0, 13.0, 2.0);
            line(&[(8.0, 20.5), (16.0, 20.5)]);
            line(&[(12.0, 16.5), (12.0, 20.5)]);
        }
        Icon::Eye => {
            let up: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let x = 2.0 + 20.0 * i as f32 / 16.0;
                    let t = (x - 12.0) / 10.0;
                    (x, 12.0 - 7.0 * (1.0 - t * t))
                })
                .collect();
            line(&up);
            let down: Vec<(f32, f32)> = up.iter().map(|(x, y)| (*x, 24.0 - y)).collect();
            line(&down);
            circle(12.0, 12.0, 3.0);
        }
        Icon::Send => {
            closed(&[(21.0, 3.0), (14.5, 21.0), (11.0, 13.0), (3.0, 9.5)]);
            line(&[(11.0, 13.0), (21.0, 3.0)]);
        }
        Icon::Import => {
            line(&[(12.0, 3.0), (12.0, 14.0)]);
            line(&[(7.5, 9.5), (12.0, 14.0), (16.5, 9.5)]);
            rrect(3.5, 14.0, 17.0, 6.5, 2.0);
        }
        Icon::Layers => {
            closed(&[(12.0, 3.0), (21.0, 8.0), (12.0, 13.0), (3.0, 8.0)]);
            line(&[(3.0, 12.5), (12.0, 17.5), (21.0, 12.5)]);
            line(&[(3.0, 16.5), (12.0, 21.5), (21.0, 16.5)]);
        }
        Icon::Sort => {
            line(&[(7.0, 4.0), (7.0, 20.0)]);
            line(&[(3.5, 7.5), (7.0, 4.0), (10.5, 7.5)]);
            line(&[(17.0, 20.0), (17.0, 4.0)]);
            line(&[(13.5, 16.5), (17.0, 20.0), (20.5, 16.5)]);
        }
    }
}

/// Allocate a square of `size` and paint the icon in it.
pub fn show(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    paint(ui.painter(), rect, icon, color);
    r
}
