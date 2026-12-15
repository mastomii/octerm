//! Small vector marks for the operating systems a server reports. Each is drawn on a 24×24
//! grid in one colour; `bg` is the colour under the mark, used for cut-outs.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

/// The canonical family for an `/etc/os-release` ID (or our own names).
pub fn family(os: &str) -> Option<&'static str> {
    Some(match os.trim().to_ascii_lowercase().as_str() {
        "ubuntu" | "pop" | "elementary" | "linuxmint" | "zorin" => "ubuntu",
        "debian" | "devuan" | "kali" | "parrot" => "debian",
        "raspbian" => "raspbian",
        "fedora" => "fedora",
        "centos" | "rhel" | "rocky" | "almalinux" | "ol" | "amzn" | "cloudlinux" => "rhel",
        "arch" | "endeavouros" | "garuda" | "artix" => "arch",
        "manjaro" | "manjaro-arm" => "manjaro",
        "alpine" => "alpine",
        "opensuse" | "opensuse-leap" | "opensuse-tumbleweed" | "sles" | "suse" => "suse",
        "nixos" => "nixos",
        "gentoo" | "void" | "slackware" | "linux" | "clear-linux-os" => "linux",
        "freebsd" | "openbsd" | "netbsd" | "dragonfly" => "bsd",
        "macos" | "darwin" => "macos",
        "windows" => "windows",
        _ => return None,
    })
}

/// Brand-ish colour of a family.
pub fn color(family: &str) -> Color32 {
    let rgb = match family {
        "ubuntu" => 0xE95420,
        "debian" => 0xD70A53,
        "raspbian" => 0xC51A4A,
        "fedora" => 0x51A2DA,
        "rhel" => 0x10B981,
        "arch" => 0x1793D1,
        "manjaro" => 0x35BF5C,
        "alpine" => 0x2F7FB6,
        "suse" => 0x73BA25,
        "nixos" => 0x7EBAE4,
        "linux" => 0xE5B53A,
        "bsd" => 0xD03A37,
        "macos" => 0xA1A1AA,
        "windows" => 0x0A84E0,
        _ => 0x3DDC97,
    };
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// Human name for a family, for badges and tooltips.
pub fn name(family: &str) -> &'static str {
    match family {
        "ubuntu" => "Ubuntu",
        "debian" => "Debian",
        "raspbian" => "Raspberry Pi OS",
        "fedora" => "Fedora",
        "rhel" => "Red Hat family",
        "arch" => "Arch Linux",
        "manjaro" => "Manjaro",
        "alpine" => "Alpine",
        "suse" => "openSUSE",
        "nixos" => "NixOS",
        "linux" => "Linux",
        "bsd" => "BSD",
        "macos" => "macOS",
        "windows" => "Windows",
        _ => "",
    }
}

/// Paint the mark of `family` centred in `rect`.
pub fn paint(p: &Painter, rect: Rect, family: &str, c: Color32, bg: Color32) {
    let side = rect.width().min(rect.height());
    let s = side / 24.0;
    let o = rect.center() - vec2(12.0 * s, 12.0 * s);
    let at = |x: f32, y: f32| -> Pos2 { pos2(o.x + x * s, o.y + y * s) };
    let disc = |x: f32, y: f32, r: f32, col: Color32| p.circle_filled(at(x, y), r * s, col);
    let ring = |x: f32, y: f32, r: f32, w: f32, col: Color32| p.circle_stroke(at(x, y), r * s, Stroke::new(w * s, col));
    let poly = |pts: &[(f32, f32)], col: Color32| {
        p.add(Shape::convex_polygon(pts.iter().map(|(x, y)| at(*x, *y)).collect(), col, Stroke::NONE));
    };
    let path = |pts: &[(f32, f32)], w: f32, col: Color32| {
        p.add(Shape::line(pts.iter().map(|(x, y)| at(*x, *y)).collect(), Stroke::new(w * s, col)));
    };
    let arc_pts = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32, n: usize| -> Vec<(f32, f32)> {
        (0..=n)
            .map(|i| {
                let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };
    match family {
        "ubuntu" => {
            // A ring broken by three friends.
            ring(12.0, 12.0, 6.6, 2.4, c);
            for a in [0.0f32, 120.0, 240.0] {
                let r = a.to_radians();
                let (x, y) = (12.0 + 8.2 * r.cos(), 12.0 + 8.2 * r.sin());
                disc(x, y, 3.6, bg);
                disc(x, y, 2.4, c);
            }
        }
        "debian" => {
            // A swirl that tightens inwards.
            let n = 60;
            let pts: Vec<(f32, f32)> = (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    let a = (-40.0 + 560.0 * t).to_radians();
                    let r = 8.6 - 6.2 * t;
                    (12.0 + r * a.cos(), 12.0 - r * a.sin())
                })
                .collect();
            path(&pts, 2.4, c);
        }
        "raspbian" => {
            for (x, y) in [(12.0, 9.5), (8.6, 12.4), (15.4, 12.4), (10.2, 16.2), (13.8, 16.2), (12.0, 19.2)] {
                disc(x, y, 2.6, c);
            }
            poly(&[(12.0, 6.5), (7.0, 3.0), (10.0, 6.8)], c);
            poly(&[(12.0, 6.5), (17.0, 3.0), (14.0, 6.8)], c);
        }
        "fedora" => {
            disc(12.0, 12.0, 9.5, c);
            // The "f": a hook and a cross bar in the background colour.
            let mut hook = arc_pts(15.2, 9.2, 2.6, 180.0, 330.0, 10);
            hook.insert(0, (12.6, 18.2));
            hook.insert(1, (12.6, 9.2));
            path(&hook, 2.2, bg);
            path(&[(9.4, 12.6), (15.4, 12.6)], 2.2, bg);
        }
        "rhel" => {
            // Four tilted tiles, a pinwheel.
            for (dx, dy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let cx = 12.0 + dx * 4.4;
                let cy = 12.0 + dy * 4.4;
                poly(&[(cx, cy - 3.6), (cx + 3.6, cy), (cx, cy + 3.6), (cx - 3.6, cy)], c);
            }
        }
        "arch" => {
            poly(&[(12.0, 2.5), (21.5, 21.0), (2.5, 21.0)], c);
            // Notch at the foot.
            poly(&[(12.0, 13.5), (15.6, 21.2), (8.4, 21.2)], bg);
        }
        "manjaro" => {
            let r = |x: f32, y: f32, w: f32, h: f32| p.rect_filled(Rect::from_min_size(at(x, y), vec2(w * s, h * s)), 0.6 * s, c);
            r(3.5, 3.5, 6.5, 17.0);
            r(11.0, 3.5, 9.5, 6.5);
            r(11.0, 11.5, 4.0, 9.0);
            r(16.5, 11.5, 4.0, 9.0);
        }
        "alpine" => {
            poly(&[(9.0, 5.0), (16.5, 19.5), (1.5, 19.5)], c);
            poly(&[(16.0, 9.0), (22.5, 19.5), (9.5, 19.5)], c);
            path(&[(6.0, 13.6), (9.0, 10.8), (11.0, 12.6)], 1.6, bg);
        }
        "suse" => {
            // A rounded body with an eye: the chameleon, kept simple.
            p.rect_filled(Rect::from_min_size(at(3.0, 7.0), vec2(16.0 * s, 10.5 * s)), 5.0 * s, c);
            disc(17.5, 10.5, 3.6, bg);
            disc(17.5, 10.5, 2.0, c);
            path(&[(5.0, 17.0), (5.0, 20.0)], 1.8, c);
            path(&[(13.0, 17.0), (13.0, 20.0)], 1.8, c);
        }
        "nixos" => {
            for k in 0..6 {
                let a = (k as f32 * 60.0 + 30.0).to_radians();
                let (x0, y0) = (12.0 + 2.2 * a.cos(), 12.0 + 2.2 * a.sin());
                let (x1, y1) = (12.0 + 9.0 * a.cos(), 12.0 + 9.0 * a.sin());
                path(&[(x0, y0), (x1, y1)], 2.4, c);
                let b = a + 1.05;
                path(&[(x1, y1), (x1 + 3.0 * b.cos(), y1 + 3.0 * b.sin())], 2.0, c);
            }
        }
        "linux" => {
            // A penguin: body, belly, eyes, beak, feet.
            p.add(Shape::ellipse_filled(at(12.0, 12.5), vec2(7.0 * s, 9.5 * s), c));
            p.add(Shape::ellipse_filled(at(12.0, 15.0), vec2(4.6 * s, 6.0 * s), bg));
            disc(9.9, 8.0, 1.2, bg);
            disc(14.1, 8.0, 1.2, bg);
            poly(&[(10.6, 10.4), (13.4, 10.4), (12.0, 12.4)], theme_amber());
            p.add(Shape::ellipse_filled(at(9.0, 21.6), vec2(2.8 * s, 1.3 * s), theme_amber()));
            p.add(Shape::ellipse_filled(at(15.0, 21.6), vec2(2.8 * s, 1.3 * s), theme_amber()));
        }
        "bsd" => {
            disc(12.0, 13.0, 8.0, c);
            poly(&[(4.0, 9.0), (3.0, 2.5), (8.5, 6.0)], c);
            poly(&[(20.0, 9.0), (21.0, 2.5), (15.5, 6.0)], c);
            disc(9.5, 11.5, 1.4, bg);
            disc(14.5, 11.5, 1.4, bg);
        }
        "macos" => {
            // Apple: two lobes and a base, a bite on the right, a leaf on top.
            disc(9.0, 13.5, 6.2, c);
            disc(15.0, 13.5, 6.2, c);
            p.add(Shape::ellipse_filled(at(12.0, 17.0), vec2(7.0 * s, 4.6 * s), c));
            disc(21.4, 12.2, 3.6, bg);
            disc(12.0, 7.6, 2.0, bg);
            poly(&[(12.2, 6.6), (14.6, 2.2), (16.2, 2.0), (13.8, 6.4)], c);
        }
        "windows" => {
            let g = 1.4;
            let h = (20.0 - g) / 2.0;
            for (x, y) in [(2.0, 2.0), (2.0 + h + g, 2.0), (2.0, 2.0 + h + g), (2.0 + h + g, 2.0 + h + g)] {
                p.rect_filled(Rect::from_min_size(at(x, y), vec2(h * s, h * s)), 1.0 * s, c);
            }
        }
        _ => {}
    }
}

fn theme_amber() -> Color32 {
    Color32::from_rgb(0xF5, 0xB0, 0x2E)
}
