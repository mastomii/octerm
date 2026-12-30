//! Finds the monospace fonts installed on this computer by reading a few bytes of each font
//! file (no font is loaded): the family name, weight, style and whether it is fixed-pitch.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// One family the terminal can use: its regular face and, when installed, its bold face.
#[derive(Clone)]
pub struct MonoFont {
    pub name: String,
    pub regular: PathBuf,
    pub bold: Option<PathBuf>,
}

/// Fonts that claim a fixed pitch but are symbol or pictograph sets.
const SKIP: &[&str] = &["marlett", "webdings", "wingdings", "symbol", "mt extra", "holomdl2", "segoe mdl2", "segoe fluent", "bookshelf", "ms reference specialty"];

struct Fonts {
    mono: Vec<MonoFont>,
    fallbacks: Vec<PathBuf>,
}

fn installed() -> &'static Fonts {
    static LIST: OnceLock<Fonts> = OnceLock::new();
    LIST.get_or_init(scan)
}

/// All monospace families, sorted by name. Scanned once, on first use.
pub fn all() -> &'static [MonoFont] {
    &installed().mono
}

pub fn fallbacks() -> &'static [PathBuf] {
    &installed().fallbacks
}

fn dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(windows) {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        v.push(Path::new(&windir).join("Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            v.push(Path::new(&local).join("Microsoft").join("Windows").join("Fonts"));
        }
    } else {
        v.push(PathBuf::from("/usr/share/fonts"));
        v.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            v.push(Path::new(&home).join(".local/share/fonts"));
            v.push(Path::new(&home).join("Library/Fonts"));
        }
        v.push(PathBuf::from("/Library/Fonts"));
        v.push(PathBuf::from("/System/Library/Fonts"));
    }
    v
}

struct Face {
    family: String,
    weight: u16,
    italic: bool,
    path: PathBuf,
}

fn scan() -> Fonts {
    let mut faces: Vec<Face> = Vec::new();
    let mut paths = std::collections::BTreeMap::new();
    let mut stack = dirs();
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            if matches!(ext.as_str(), "ttc" | "otf" | "ttf") {
                paths.insert(e.file_name().to_string_lossy().to_lowercase(), path.clone());
            }
            if ext != "ttf" && ext != "otf" {
                continue;
            }
            if let Some(f) = read_face(&path) {
                let low = f.family.to_lowercase();
                let proportional = low.contains("proportional") || low.ends_with(" propo") || low.contains("-ext");
                if !proportional && !SKIP.iter().any(|s| low.contains(s)) {
                    faces.push(f);
                }
            }
        }
    }
    let mut names: Vec<String> = faces.iter().map(|f| f.family.clone()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    let pick = |name: &str, target: u16, min: u16, max: u16| -> Option<PathBuf> {
        faces
            .iter()
            .filter(|f| f.family == name && !f.italic && f.weight >= min && f.weight <= max)
            .min_by_key(|f| (f.weight as i32 - target as i32).abs())
            .map(|f| f.path.clone())
    };
    let mono = names
        .into_iter()
        .filter_map(|name| {
            let regular = pick(&name, 400, 300, 500)?;
            let bold = pick(&name, 700, 600, 800);
            Some(MonoFont { name, regular, bold })
        })
        .collect();

    // One outline font per script when available. Face 0 of these collections
    // covers that script. Bitmap-only emoji fonts need a different renderer.
    let groups: &[&[&str]] = &[
        &["segoeui.ttf", "arial unicode.ttf", "dejavusans.ttf"],
        &["seguisym.ttf", "apple symbols.ttf", "notosanssymbols2-regular.ttf"],
        &["seguiemj.ttf", "notoemoji-regular.ttf", "symbola.ttf"],
        &["msyh.ttc", "simsun.ttc", "pingfang.ttc", "notosanscjk-regular.ttc", "wqy-zenhei.ttc", "yugothr.ttc", "msgothic.ttc"],
        &["malgun.ttf", "apple sd gothic neo.ttc", "nanumgothic.ttf"],
        &["leelawui.ttf", "notosansthai-regular.ttf", "thonburi.ttc"],
        &["nirmala.ttc", "notosansdevanagari-regular.ttf", "devanagari sangam mn.ttc"],
        &["javatext.ttf", "notosansjavanese-regular.ttf"],
        &["ebrima.ttf", "notosansethiopic-regular.ttf"],
    ];
    let mut fallbacks: Vec<_> = groups.iter().filter_map(|group| group.iter().find_map(|&name| paths.get(name))).cloned().collect();
    // Keep private-use icons behind normal text, including when a plain terminal font is selected.
    if let Some(path) = paths.get("symbolsnerdfontmono-regular.ttf").or_else(|| {
        paths.iter().find(|(name, _)| name.ends_with("nerdfontmono-regular.ttf")).map(|(_, path)| path)
    }) {
        fallbacks.push(path.clone());
    }
    Fonts { mono, fallbacks }
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes([*b.get(at)?, *b.get(at + 1)?, *b.get(at + 2)?, *b.get(at + 3)?]))
}

fn read_at(f: &mut File, offset: u64, len: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}

/// Read the family, weight, italic flag and fixed-pitch flag of one font file.
fn read_face(path: &Path) -> Option<Face> {
    let mut f = File::open(path).ok()?;
    let head = read_at(&mut f, 0, 12)?;
    let n = be16(&head, 4)? as usize;
    if n == 0 || n > 64 {
        return None;
    }
    let dir = read_at(&mut f, 12, n * 16)?;
    let table = |tag: &[u8; 4]| -> Option<(u64, usize)> {
        (0..n).find(|i| &dir[i * 16..i * 16 + 4] == tag).map(|i| (be32(&dir, i * 16 + 8).unwrap_or(0) as u64, be32(&dir, i * 16 + 12).unwrap_or(0) as usize))
    };
    // Fixed pitch: `post.isFixedPitch`, or PANOSE proportion "monospaced" in OS/2.
    let mut fixed = false;
    if let Some((off, len)) = table(b"post") {
        if len >= 16 {
            fixed = be32(&read_at(&mut f, off, 16)?, 12)? != 0;
        }
    }
    let (mut weight, mut italic) = (400u16, false);
    if let Some((off, len)) = table(b"OS/2") {
        if len >= 64 {
            let os2 = read_at(&mut f, off, 64)?;
            weight = be16(&os2, 4)?;
            // PANOSE starts at byte 32; byte 3 of it is the proportion, 9 = monospaced.
            if os2[32] == 2 && os2[35] == 9 {
                fixed = true;
            }
            let sel = be16(&os2, 62)?;
            italic = sel & 1 != 0 || sel & 0x200 != 0;
        }
    }
    if !fixed {
        return None;
    }
    let (off, len) = table(b"name")?;
    if len > 512 * 1024 {
        return None;
    }
    let name = read_at(&mut f, off, len)?;
    let count = be16(&name, 2)? as usize;
    let strings = be16(&name, 4)? as usize;
    // Prefer the typographic family (16) over the legacy one (1); English Windows strings.
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let r = 6 + i * 12;
        let (pid, eid, lang, nid) = (be16(&name, r)?, be16(&name, r + 2)?, be16(&name, r + 4)?, be16(&name, r + 6)?);
        if nid != 1 && nid != 16 {
            continue;
        }
        if pid == 3 && eid == 0 {
            return None; // a symbol font
        }
        let (l, o) = (be16(&name, r + 8)? as usize, be16(&name, r + 10)? as usize);
        let bytes = name.get(strings + o..strings + o + l)?;
        let text = if pid == 3 || pid == 0 {
            let u: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&u)
        } else if pid == 1 {
            bytes.iter().map(|b| *b as char).collect()
        } else {
            continue;
        };
        let english = (pid == 3 && lang == 0x409) || pid == 1 || pid == 0;
        let rank = (if nid == 16 { 2 } else { 0 }) + if english { 1 } else { 0 };
        if !text.trim().is_empty() && best.as_ref().map(|(b, _)| rank > *b).unwrap_or(true) {
            best = Some((rank, text.trim().to_string()));
        }
    }
    let family = best?.1;
    Some(Face { family, weight, italic, path: path.to_path_buf() })
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_monospace_fonts() {
        let t = std::time::Instant::now();
        let all = super::all();
        eprintln!("{} families in {:?}", all.len(), t.elapsed());
        for f in all {
            eprintln!("  {}  bold: {}", f.name, f.bold.is_some());
        }
        if cfg!(windows) {
            assert!(all.iter().any(|f| f.name == "Consolas" && f.bold.is_some()), "Consolas with its bold face");
        }
    }
}
