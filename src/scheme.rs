//! Terminal colour schemes. "Octerm" follows the app theme (Night on dark, Day on light); the
//! rest are well-known open schemes.

use egui::Color32;

pub struct Scheme {
    pub name: &'static str,
    /// 16 ANSI colours: 8 normal then 8 bright.
    pub ansi: [u32; 16],
    pub bg: u32,
    pub fg: u32,
    pub cursor: u32,
    pub selection: u32,
}

pub fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const SCHEMES: &[Scheme] = &[
    Scheme {
        name: "Octerm Night",
        ansi: [
            0x1C232D, 0xF06A6A, 0x3DDC97, 0xE5B85C, 0x5DA9F6, 0xC28CF0, 0x4FCBD9, 0xC9D1DB, 0x4E5968, 0xFF8C8C, 0x6CF0B4, 0xF6CF7C, 0x86C1FF,
            0xD8AEFF, 0x7FE0EA, 0xF4F7FA,
        ],
        bg: 0x0D1117,
        fg: 0xD7DEE7,
        cursor: 0x3DDC97,
        selection: 0x1F4A39,
    },
    Scheme {
        name: "Octerm Day",
        ansi: [
            0x14171C, 0xC9302C, 0x0F8A5F, 0x9A6700, 0x1F6FD1, 0x8250DF, 0x1B7C83, 0x6B717B, 0x555B66, 0xA40E26, 0x1A7F37, 0x7D4E00, 0x218BFF,
            0xA475F9, 0x3192AA, 0x8A909A,
        ],
        bg: 0xF6F7F4,
        fg: 0x14171C,
        cursor: 0x0F8A5F,
        selection: 0xC9EAD9,
    },
    Scheme {
        name: "Tokyo Night",
        ansi: [
            0x15161E, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xA9B1D6, 0x414868, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7,
            0xBB9AF7, 0x7DCFFF, 0xC0CAF5,
        ],
        bg: 0x1A1B26,
        fg: 0xC0CAF5,
        cursor: 0xC0CAF5,
        selection: 0x33467C,
    },
    Scheme {
        name: "Dracula",
        ansi: [
            0x21222C, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2, 0x6272A4, 0xFF6E6E, 0x69FF94, 0xFFFFA5, 0xD6ACFF,
            0xFF92DF, 0xA4FFFF, 0xFFFFFF,
        ],
        bg: 0x282A36,
        fg: 0xF8F8F2,
        cursor: 0xF8F8F2,
        selection: 0x44475A,
    },
    Scheme {
        name: "Nord",
        ansi: [
            0x3B4252, 0xBF616A, 0xA3BE8C, 0xEBCB8B, 0x81A1C1, 0xB48EAD, 0x88C0D0, 0xE5E9F0, 0x4C566A, 0xBF616A, 0xA3BE8C, 0xEBCB8B, 0x81A1C1,
            0xB48EAD, 0x8FBCBB, 0xECEFF4,
        ],
        bg: 0x2E3440,
        fg: 0xD8DEE9,
        cursor: 0xD8DEE9,
        selection: 0x434C5E,
    },
    Scheme {
        name: "Gruvbox Dark",
        ansi: [
            0x282828, 0xCC241D, 0x98971A, 0xD79921, 0x458588, 0xB16286, 0x689D6A, 0xA89984, 0x928374, 0xFB4934, 0xB8BB26, 0xFABD2F, 0x83A598,
            0xD3869B, 0x8EC07C, 0xEBDBB2,
        ],
        bg: 0x282828,
        fg: 0xEBDBB2,
        cursor: 0xEBDBB2,
        selection: 0x504945,
    },
    Scheme {
        name: "One Dark",
        ansi: [
            0x282C34, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xABB2BF, 0x5C6370, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF,
            0xC678DD, 0x56B6C2, 0xFFFFFF,
        ],
        bg: 0x282C34,
        fg: 0xABB2BF,
        cursor: 0x528BFF,
        selection: 0x3E4451,
    },
    Scheme {
        name: "Catppuccin Mocha",
        ansi: [
            0x45475A, 0xF38BA8, 0xA6E3A1, 0xF9E2AF, 0x89B4FA, 0xF5C2E7, 0x94E2D5, 0xBAC2DE, 0x585B70, 0xF38BA8, 0xA6E3A1, 0xF9E2AF, 0x89B4FA,
            0xF5C2E7, 0x94E2D5, 0xA6ADC8,
        ],
        bg: 0x1E1E2E,
        fg: 0xCDD6F4,
        cursor: 0xF5E0DC,
        selection: 0x45475A,
    },
    Scheme {
        name: "Solarized Dark",
        ansi: [
            0x073642, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5, 0x586E75, 0xCB4B16, 0x93A1A1, 0x839496, 0x657B83,
            0x6C71C4, 0x93A1A1, 0xFDF6E3,
        ],
        bg: 0x002B36,
        fg: 0x839496,
        cursor: 0x93A1A1,
        selection: 0x0A4555,
    },
    Scheme {
        name: "Solarized Light",
        ansi: [
            0x073642, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5, 0x586E75, 0xCB4B16, 0x93A1A1, 0x839496, 0x657B83,
            0x6C71C4, 0x93A1A1, 0xFDF6E3,
        ],
        bg: 0xFDF6E3,
        fg: 0x657B83,
        cursor: 0x586E75,
        selection: 0xE6DFC8,
    },
    Scheme {
        name: "Classic",
        ansi: [
            0x000000, 0xCD3131, 0x0DBC79, 0xE5E510, 0x2472C8, 0xBC3FBC, 0x11A8CD, 0xE5E5E5, 0x666666, 0xF14C4C, 0x23D18B, 0xF5F543, 0x3B8EEA,
            0xD670D6, 0x29B8DB, 0xFFFFFF,
        ],
        bg: 0x0C0C0C,
        fg: 0xCCCCCC,
        cursor: 0xFFFFFF,
        selection: 0x264F78,
    },
];

/// The scheme for a stored name; "Octerm" (or anything unknown) follows the app theme.
pub fn resolve(name: &str, app_dark: bool) -> &'static Scheme {
    let lower = name.to_lowercase();
    if lower == "octerm" || lower.is_empty() {
        return if app_dark { &SCHEMES[0] } else { &SCHEMES[1] };
    }
    SCHEMES.iter().find(|s| s.name.to_lowercase() == lower).unwrap_or(if app_dark { &SCHEMES[0] } else { &SCHEMES[1] })
}

/// Names offered in settings, "Octerm" (auto) first.
pub fn names() -> Vec<&'static str> {
    let mut v = vec!["Octerm"];
    v.extend(SCHEMES.iter().map(|s| s.name));
    v
}

/// xterm 256-colour palette entry.
pub fn xterm256(i: u8, s: &Scheme) -> Color32 {
    match i {
        0..=15 => hex(s.ansi[i as usize]),
        16..=231 => {
            let n = i - 16;
            let lv = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(lv(n / 36), lv((n / 6) % 6), lv(n % 6))
        }
        _ => {
            let g = 8 + (i - 232) * 10;
            Color32::from_rgb(g, g, g)
        }
    }
}
