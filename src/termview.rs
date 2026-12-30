//! A terminal tab: the session behind it, the vt100 screen, and the view that draws it and
//! turns keys, the mouse and the clipboard into bytes.


use egui::{pos2, vec2, Align2, Color32, CornerRadius, Event, EventFilter, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};
use unicode_segmentation::UnicodeSegmentation;

use crate::app::{Act, App, TabKind, TabState};
use crate::conn::{Asker, Target};
use crate::icons::{self, Icon};
use crate::model::{now_ms, Db, Host, LogEntry, Settings};
use crate::scheme::{self, Scheme};
use crate::term::{self, Backend, Cmd, Event as TEvent, Parser, SshOpts};
use crate::theme::{self, Palette};
use crate::widgets::{self as w, ToastKind};

const PAD: f32 = 10.0;
const TOOLBAR_H: f32 = 44.0;
const SIDE_W: f32 = 280.0;

#[derive(Clone, PartialEq)]
pub enum Conn {
    Connecting(String),
    Live,
    Ended(String),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
pub struct Sel {
    pub a: (i64, u16),
    pub b: (i64, u16),
}

impl Sel {
    fn ordered(&self) -> ((i64, u16), (i64, u16)) {
        if self.a <= self.b {
            (self.a, self.b)
        } else {
            (self.b, self.a)
        }
    }
    fn intersects_cell(&self, row: i64, col: u16, cell: &vt100::Cell) -> bool {
        let (s, e) = self.ordered();
        let first = col.saturating_sub(u16::from(cell.is_wide_continuation()));
        let last = col + u16::from(cell.is_wide());
        (row, last) >= s && (row, first) <= e
    }
}

struct Log {
    id: String,
    file: Option<crate::lock::LogWriter>,
}

pub struct TermTab {
    pub title: String,
    pub subtitle: String,
    pub host_id: String,
    pub target: Option<Target>,
    pub local: Option<String>,
    backend: Option<Backend>,
    pub parser: Parser,
    pub conn: Conn,
    pub cols: u16,
    pub rows: u16,
    pub scheme: String,
    env: Vec<(String, String)>,
    startup: String,
    pub os: String,
    pub sel: Option<Sel>,
    selecting: bool,
    bells_seen: u32,
    flash: f64,
    pub find_open: bool,
    pub find: String,
    find_hits: Vec<(i64, u16, u16)>,
    find_idx: usize,
    find_query: String,
    pub side: bool,
    side_search: String,
    log: Option<Log>,
    /// This session's access-log row, and the connection's two ends.
    access: Option<String>,
    link: crate::conn::Link,
    pub started: i64,
    pub bytes: u64,
    pub focus_req: bool,
    last_input: f64,
    wheel: f32,
    mouse_down: Option<u8>,
    pub demo: bool,
}

impl TermTab {
    fn blank(title: String, subtitle: String, s: &Settings) -> TermTab {
        TermTab {
            title,
            subtitle,
            host_id: String::new(),
            target: None,
            local: None,
            backend: None,
            parser: term::new_parser(32, 120, s.scrollback as usize),
            conn: Conn::Connecting("Starting…".into()),
            cols: 120,
            rows: 32,
            scheme: String::new(),
            env: Vec::new(),
            startup: String::new(),
            os: String::new(),
            sel: None,
            selecting: false,
            bells_seen: 0,
            flash: -10.0,
            find_open: false,
            find: String::new(),
            find_hits: Vec::new(),
            find_idx: 0,
            find_query: String::new(),
            side: false,
            side_search: String::new(),
            log: None,
            access: None,
            link: Default::default(),
            started: now_ms(),
            bytes: 0,
            focus_req: true,
            last_input: 0.0,
            wheel: 0.0,
            mouse_down: None,
            demo: false,
        }
    }

    pub fn ssh(t: Target, host: Option<&Host>, s: &Settings, asker: Asker, ctx: &egui::Context) -> TermTab {
        let mut tab = TermTab::blank(String::new(), String::new(), s);
        tab.configure_ssh(t, host);
        tab.spawn(s, asker, ctx);
        tab
    }

    fn configure_ssh(&mut self, t: Target, host: Option<&Host>) {
        self.title = t.label.clone();
        self.subtitle = format!("{}{}{}", if t.username.is_empty() { String::new() } else { format!("{}@", t.username) }, t.address, if t.port == 22 { String::new() } else { format!(":{}", t.port) });
        if let Some(h) = host {
            self.host_id = h.id.clone();
            self.scheme = h.color_scheme.clone();
            self.env = h.env.clone();
            self.startup = h.startup_command.clone();
            self.os = h.os.clone();
        }
        self.target = Some(t);
    }

    fn refresh_ssh(&mut self, db: &Db) -> Result<(), &'static str> {
        if self.host_id.is_empty() {
            return Ok(()); // Quick Connect has no saved profile.
        }
        self.target = None;
        let h = db.host(&self.host_id).ok_or("This server was removed.")?;
        if h.address.trim().is_empty() {
            return Err("This server has no address yet.");
        }
        self.configure_ssh(Target::from_host(db, h), Some(h));
        Ok(())
    }

    pub fn local(shell: &str, s: &Settings, ctx: &egui::Context) -> Result<TermTab, String> {
        let label = term::shell_label(shell);
        let mut tab = TermTab::blank(label.clone(), "This computer".into(), s);
        tab.local = Some(shell.to_string());
        tab.backend = Some(term::spawn_local(shell, tab.cols, tab.rows, ctx.clone())?);
        tab.conn = Conn::Live;
        tab.os = std::env::consts::OS.into();
        Ok(tab)
    }

    pub fn demo(title: &str, subtitle: &str, os: &str, bytes: &[u8], s: &Settings) -> TermTab {
        let mut tab = TermTab::blank(title.into(), subtitle.into(), s);
        tab.conn = Conn::Live;
        tab.demo = true;
        tab.os = os.into();
        tab.parser.process(bytes);
        tab
    }

    fn spawn(&mut self, s: &Settings, asker: Asker, ctx: &egui::Context) {
        let Some(t) = self.target.clone() else { return };
        let opts = SshOpts {
            cols: self.cols,
            rows: self.rows,
            term: s.terminal_emulation_type.clone(),
            env: self.env.clone(),
            startup: self.startup.clone(),
            detect_os: s.detect_os && !self.host_id.is_empty(),
        };
        self.conn = Conn::Connecting(format!("Connecting to {}…", t.address));
        self.backend = Some(term::spawn_ssh(t, asker, opts, ctx.clone()));
        self.started = now_ms();
        self.bytes = 0;
    }

    pub fn reconnect(&mut self, db: &Db, asker: Asker, ctx: &egui::Context) {
        self.backend = None;
        self.parser.process(b"\x1b[?1049l\x1b[?25h\x1b[0m\r\n");
        if let Some(shell) = self.local.clone() {
            match term::spawn_local(&shell, self.cols, self.rows, ctx.clone()) {
                Ok(b) => {
                    self.backend = Some(b);
                    self.conn = Conn::Live;
                }
                Err(e) => self.conn = Conn::Failed(e),
            }
        } else if let Err(reason) = self.refresh_ssh(db) {
            self.conn = Conn::Failed(reason.into());
        } else {
            self.spawn(&db.settings, asker, ctx);
        }
        self.focus_req = true;
    }

    pub fn state(&self) -> TabState {
        match self.conn {
            Conn::Connecting(_) => TabState::Busy,
            Conn::Live => TabState::Live,
            _ => TabState::Down,
        }
    }

    pub fn send(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(b) = &self.backend {
            b.send(Cmd::Input(bytes.to_vec()));
        }
    }

    /// Send typed or pasted text (newlines become carriage returns).
    pub fn send_text(&mut self, text: &str) {
        let t = text.replace("\r\n", "\r").replace('\n', "\r");
        self.send(t.as_bytes());
    }

    fn paste(&mut self, text: &str) {
        let t = text.replace("\r\n", "\r").replace('\n', "\r");
        if self.parser.screen().bracketed_paste() {
            let mut v = b"\x1b[200~".to_vec();
            v.extend_from_slice(t.as_bytes());
            v.extend_from_slice(b"\x1b[201~");
            self.send(&v);
        } else {
            self.send(t.as_bytes());
        }
    }

    fn start_log(&mut self, db: &mut Db) {
        if !db.settings.session_logs || self.log.is_some() {
            return;
        }
        let id = crate::model::new_id("log");
        db.logs.push(LogEntry {
            id: id.clone(),
            host_id: self.host_id.clone(),
            host_label: self.title.clone(),
            kind: if self.local.is_some() { "local".into() } else { "ssh".into() },
            started: now_ms(),
            ended: 0,
            bytes: 0,
        });
        let _ = std::fs::create_dir_all(crate::store::logs_dir());
        let file = crate::lock::LogWriter::create(&crate::store::log_path(&id));
        self.log = Some(Log { id, file });
    }

    pub fn finish_log(&mut self, db: &mut Db, _why: &str) {
        if let Some(a) = self.access.take() {
            crate::access::end(db, &a);
        }
        if let Some(l) = self.log.take() {
            if let Some(e) = db.logs.iter_mut().find(|e| e.id == l.id) {
                e.ended = now_ms();
                e.bytes = self.bytes;
            }
            // Started before the app password was set: seal it now that it is closed.
            drop(l.file);
            crate::lock::seal_log(&crate::store::log_path(&l.id));
        }
    }

    /// Drain the backend. Returns true when the database changed.
    pub fn poll(&mut self, db: &mut Db, notes: &mut Vec<(String, ToastKind)>) -> bool {
        let mut dirty = false;
        if self.local.is_some() && self.log.is_none() && self.conn == Conn::Live && !self.demo {
            self.start_log(db);
            dirty = self.log.is_some();
        }
        let Some(b) = &self.backend else { return dirty };
        let mut events = Vec::new();
        while let Ok(e) = b.rx.try_recv() {
            events.push(e);
            if events.len() > 4096 {
                break;
            }
        }
        for e in events {
            match e {
                TEvent::Status(s) => {
                    if matches!(self.conn, Conn::Connecting(_)) {
                        self.conn = Conn::Connecting(s);
                    }
                }
                TEvent::Authenticated { password, passphrase, link } => {
                    self.link = link;
                    if let Some((pw, remember)) = password {
                        if let Some(t) = self.target.as_mut() {
                            t.password = pw.clone();
                        }
                        if remember && !self.host_id.is_empty() {
                            if let Some(h) = db.hosts.iter_mut().find(|h| h.id == self.host_id) {
                                h.password = pw;
                                dirty = true;
                            }
                        }
                    }
                    if let Some((key_id, pass, remember)) = passphrase {
                        if let Some(k) = self.target.as_mut().and_then(|t| t.key.as_mut()) {
                            k.passphrase = pass.clone();
                        }
                        if remember {
                            if let Some(k) = db.keys.iter_mut().find(|k| k.id == key_id) {
                                k.passphrase = pass;
                                dirty = true;
                            }
                        }
                    }
                }
                TEvent::Connected => {
                    self.conn = Conn::Live;
                    self.focus_req = true;
                    self.start_log(db);
                    if let Some(t) = self.target.as_ref().filter(|_| self.access.is_none() && !self.demo) {
                        self.access = crate::access::begin(db, t, "ssh", &self.link);
                    }
                    dirty = true;
                }
                TEvent::Os(os) => {
                    self.os = os.clone();
                    if let Some(h) = db.hosts.iter_mut().find(|h| h.id == self.host_id) {
                        if h.os != os {
                            h.os = os;
                            dirty = true;
                        }
                    }
                }
                TEvent::Data(d) => {
                    self.bytes += d.len() as u64;
                    if let Some(f) = self.log.as_mut().and_then(|l| l.file.as_mut()) {
                        f.write(&d);
                    }
                    self.parser.process(&d);
                    let replies = std::mem::take(&mut self.parser.callbacks_mut().replies);
                    self.send(&replies);
                }
                TEvent::Closed(why) => {
                    self.conn = Conn::Ended(if why.is_empty() { "The session ended.".into() } else { why });
                    self.finish_log(db, "closed");
                    dirty = true;
                }
                TEvent::Failed(why) => {
                    notes.push((format!("{}: {}", self.title, why), ToastKind::Error));
                    self.conn = Conn::Failed(why);
                    self.finish_log(db, "failed");
                    dirty = true;
                }
            }
        }
        dirty
    }

    // --- text helpers ---------------------------------------------------------------------

    /// The cells of an absolute row (0 = top of the live screen, negative = scrollback).
    fn row_cells(&mut self, abs: i64) -> Option<(Vec<String>, bool)> {
        let rows = self.rows as i64;
        let cur = self.parser.screen().scrollback() as i64;
        let mut vr = abs + cur;
        let mut moved = false;
        if vr < 0 || vr >= rows {
            let want = (-abs).max(0);
            self.parser.screen_mut().set_scrollback(want as usize);
            let got = self.parser.screen().scrollback() as i64;
            vr = abs + got;
            moved = true;
        }
        let out = if vr >= 0 && vr < rows {
            let s = self.parser.screen();
            let cells: Vec<String> = (0..self.cols)
                .map(|c| match s.cell(vr as u16, c) {
                    Some(cell) if cell.is_wide_continuation() => String::new(),
                    Some(cell) if cell.has_contents() => cell.contents().to_owned(),
                    _ => " ".to_string(),
                })
                .collect();
            Some((cells, s.row_wrapped(vr as u16)))
        } else {
            None
        };
        if moved {
            self.parser.screen_mut().set_scrollback(cur as usize);
        }
        out
    }

    fn selection_text(&mut self) -> String {
        let Some(sel) = self.sel else { return String::new() };
        let (s, e) = sel.ordered();
        let mut out = String::new();
        for row in s.0..=e.0 {
            let Some((cells, wrapped)) = self.row_cells(row) else { continue };
            let c0 = if row == s.0 { s.1 as usize } else { 0 };
            let c0 = lead_column(&cells, c0);
            let c1 = if row == e.0 { (e.1 as usize + 1).min(cells.len()) } else { cells.len() };
            let line: String = cells[c0.min(c1)..c1].concat();
            if row == e.0 || wrapped {
                out.push_str(if row == e.0 { line.trim_end() } else { &line });
            } else {
                out.push_str(line.trim_end());
                out.push('\n');
            }
        }
        out
    }

    fn all_lines(&mut self) -> Vec<(i64, String)> {
        let cur = self.parser.screen().scrollback();
        self.parser.screen_mut().set_scrollback(usize::MAX);
        let len = self.parser.screen().scrollback() as i64;
        let mut out = Vec::new();
        let rows = self.rows as i64;
        let mut off = len;
        let mut next = -len;
        loop {
            self.parser.screen_mut().set_scrollback(off as usize);
            let lines: Vec<String> = self.parser.screen().rows(0, self.cols).collect();
            for (vr, l) in lines.into_iter().enumerate() {
                let abs = vr as i64 - off;
                if abs >= next {
                    out.push((abs, l));
                    next = abs + 1;
                }
            }
            if off == 0 {
                break;
            }
            off = (off - rows).max(0);
        }
        self.parser.screen_mut().set_scrollback(cur);
        out
    }

    fn run_find(&mut self) {
        self.find_query = self.find.clone();
        self.find_hits.clear();
        self.find_idx = 0;
        let q = self.find.to_lowercase();
        if q.is_empty() {
            return;
        }
        for (abs, line) in self.all_lines() {
            let lower = line.to_lowercase();
            let mut hits = lower.match_indices(q.as_str()).peekable();
            if hits.peek().is_none() {
                continue;
            }
            if line.is_ascii() {
                self.find_hits.extend(hits.map(|(i, _)| (abs, i as u16, q.len() as u16)));
                continue;
            }
            let Some((cells, _)) = self.row_cells(abs) else { continue };
            let columns = find_columns(&cells, &lower);
            for (i, _) in hits {
                if let (Some(&(start, _)), Some(&(_, end))) = (columns.get(i), columns.get(i + q.len() - 1)) {
                    self.find_hits.push((abs, start, end - start));
                }
            }
        }
        // Start from the newest match.
        if !self.find_hits.is_empty() {
            self.find_idx = self.find_hits.len() - 1;
            self.reveal_hit();
        }
    }

    fn reveal_hit(&mut self) {
        if let Some(&(abs, _, _)) = self.find_hits.get(self.find_idx) {
            let rows = self.rows as i64;
            let sb = self.parser.screen().scrollback() as i64;
            let vr = abs + sb;
            if vr < 0 || vr >= rows {
                let want = (rows / 2 - abs).max(0);
                self.parser.screen_mut().set_scrollback(want as usize);
            }
        }
    }

    fn scroll_by(&mut self, lines: i64) {
        let cur = self.parser.screen().scrollback() as i64;
        self.parser.screen_mut().set_scrollback((cur + lines).max(0) as usize);
    }

    fn word_at(&mut self, abs: i64, col: u16) -> Option<Sel> {
        let (cells, _) = self.row_cells(abs)?;
        let is_word = |i: usize| {
            let s = &cells[lead_column(&cells, i)];
            let c = s.chars().next().unwrap_or(' ');
            !(c.is_whitespace() || "\"'`()[]{}<>|,;".contains(c)
                || egui::epaint::text::has_emoji_presentation(s) || s.ends_with('\u{20e3}'))
        };
        let col = lead_column(&cells, (col as usize).min(cells.len().saturating_sub(1)));
        if !is_word(col) {
            let last = col + usize::from(cells.get(col + 1).is_some_and(String::is_empty));
            return Some(Sel { a: (abs, col as u16), b: (abs, last as u16) });
        }
        let mut s = col;
        while s > 0 && is_word(s - 1) {
            s -= 1;
        }
        let mut e = col;
        while e + 1 < cells.len() && is_word(e + 1) {
            e += 1;
        }
        Some(Sel { a: (abs, s as u16), b: (abs, e as u16) })
    }
}

// row_cells represents a continuation as "" and an ordinary blank as " ".
fn lead_column(cells: &[String], col: usize) -> usize {
    col.saturating_sub(usize::from(cells.get(col).is_some_and(String::is_empty)))
}

// Match offsets are UTF-8 bytes in the lowercased row. Map each byte to
// the columns of its complete grapheme so highlighting can't split it.
fn find_columns(cells: &[String], lower: &str) -> Vec<(u16, u16)> {
    let mut columns = Vec::with_capacity(lower.len());
    for (col, text) in cells.iter().enumerate() {
        if columns.len() >= lower.len() {
            break;
        }
        let wide = cells.get(col + 1).is_some_and(String::is_empty);
        let end = col + if wide { 2 } else { 1 };
        let bytes: usize = text.chars().flat_map(char::to_lowercase).map(char::len_utf8).sum();
        columns.resize(columns.len() + bytes, (col as u16, end as u16));
    }
    for (offset, grapheme) in lower.grapheme_indices(true) {
        let Some(span) = columns.get_mut(offset..offset + grapheme.len()) else { break };
        let bounds = (span[0].0, span[span.len() - 1].1);
        span.fill(bounds);
    }
    columns
}

fn copy(ctx: &egui::Context, text: String) {
    if !text.is_empty() {
        ctx.copy_text(text);
    }
}

fn clipboard() -> String {
    arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default()
}

fn vcolor(c: vt100::Color, s: &Scheme, fg: bool, bold: bool, brighten: bool) -> Color32 {
    match c {
        vt100::Color::Default => scheme::hex(if fg { s.fg } else { s.bg }),
        vt100::Color::Idx(i) => {
            let i = if fg && bold && brighten && i < 8 { i + 8 } else { i };
            scheme::xterm256(i, s)
        }
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

const KEYWORDS: &[(&str, u8)] = &[
    ("error", 0),
    ("errors", 0),
    ("failed", 0),
    ("failure", 0),
    ("fatal", 0),
    ("denied", 0),
    ("refused", 0),
    ("panic", 0),
    ("exception", 0),
    ("warning", 1),
    ("warn", 1),
    ("deprecated", 1),
    ("ok", 2),
    ("success", 2),
    ("succeeded", 2),
    ("done", 2),
    ("passed", 2),
    ("running", 2),
];

/// Keyword colour (0 red, 1 amber, 2 green) per cell of a row.
fn keyword_marks(chars: &[char]) -> Vec<Option<u8>> {
    let mut marks = vec![None; chars.len()];
    let lower: Vec<char> = chars.iter().map(|c| c.to_ascii_lowercase()).collect();
    let mut i = 0;
    while i < lower.len() {
        if lower[i].is_ascii_alphabetic() && (i == 0 || !lower[i - 1].is_ascii_alphanumeric()) {
            let mut j = i;
            while j < lower.len() && lower[j].is_ascii_alphabetic() {
                j += 1;
            }
            if j == lower.len() || !lower[j].is_ascii_alphanumeric() {
                let word: String = lower[i..j].iter().collect();
                if let Some((_, k)) = KEYWORDS.iter().find(|(w, _)| *w == word) {
                    for m in marks.iter_mut().take(j).skip(i) {
                        *m = Some(*k);
                    }
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    marks
}

struct PaintCell {
    fg: Color32,
    bg: Option<Color32>,
    bold: bool,
    italic: bool,
    under: bool,
    text: String,
    wide: bool,
    skip: bool,
}

impl PaintCell {
    fn span(&self) -> usize {
        if self.wide { 2 } else { 1 }
    }
}

// Block and underline cover the visible glyph. Keep the PTY position for the bar and DSR.
fn cursor_glyph(screen: &vt100::Screen) -> Option<(u16, u16, &vt100::Cell)> {
    let (row, col) = screen.cursor_position();
    let (rows, cols) = screen.size();
    let visible = usize::from(row) + screen.scrollback();
    if visible >= usize::from(rows.get()) {
        return None;
    }
    let row = visible as u16;
    // While a wrap is pending vt100 reports the column just beyond the right edge.
    let mut col = col.min(cols.get() - 1);
    if screen.cell(row, col)?.is_wide_continuation() {
        col = col.saturating_sub(1);
    }
    Some((row, col, screen.cell(row, col)?))
}

// vt100 can spread one grapheme across several cells. Shape it together while
// keeping every following glyph at its original terminal column.
fn paint_unicode_run(cells: &[PaintCell], mut draw: impl FnMut(usize, usize, &str)) -> usize {
    let first = &cells[0];
    let mut run = String::new();
    let mut cols = first.span();
    while let Some(cell) = cells.get(cols) {
        if cell.skip || cell.text.is_ascii() || cell.fg != first.fg || cell.bg != first.bg
            || cell.bold != first.bold || cell.italic != first.italic || cell.under != first.under
        {
            break;
        }
        if run.is_empty() {
            run.push_str(&first.text);
        }
        run.push_str(&cell.text);
        cols += cell.span();
    }
    if run.is_empty() {
        draw(0, cols, &first.text);
        return cols;
    }

    // Only split where both the grapheme and the vt100 cell end.
    let (mut start, mut col) = (0, 0);
    let (mut byte_start, mut byte_end) = (0, 0);
    for (offset, grapheme) in run.grapheme_indices(true) {
        let end = offset + grapheme.len();
        while byte_end < end {
            byte_end += cells[col].text.len();
            col += cells[col].span();
        }
        if byte_end == end {
            draw(start, col - start, &run[byte_start..end]);
            start = col;
            byte_start = end;
        }
    }
    cols
}

impl App {
    pub fn term_view(&mut self, ui: &mut Ui, idx: usize) {
        let tab_id = self.tabs[idx].id;
        let settings = self.db.settings.clone();
        let pal = self.pal.clone();
        let dark = self.dark;
        let bold_face = self.term_bold;
        let snippets: Vec<(String, String, String)> = self.db.snippets.iter().map(|s| (s.id.clone(), s.label.clone(), s.script.clone())).collect();
        let host_exists = { if let TabKind::Term(t) = &self.tabs[idx].kind { self.db.host(&t.host_id).is_some() } else { false } };
        let mut acts: Vec<Act> = Vec::new();
        let mut log_closed = false;
        let mut zoom: Option<f32> = None;
        let mut edit_host: Option<String> = None;
        let TabKind::Term(t) = &mut self.tabs[idx].kind else { return };
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        let full = ui.max_rect();
        let sch = scheme::resolve(if t.scheme.is_empty() { &settings.color_scheme } else { &t.scheme }, dark);
        let bg = scheme::hex(sch.bg);

        // --- toolbar ---
        let bar = Rect::from_min_size(full.min, vec2(full.width(), TOOLBAR_H));
        {
            let p = ui.painter();
            p.line_segment([pos2(bar.left(), bar.bottom() - 0.5), pos2(bar.right(), bar.bottom() - 0.5)], Stroke::new(1.0, pal.border));
        }
        // Lay out actions first so even a long route cannot push them out of the toolbar.
        let mut info = bar.shrink2(vec2(16.0, 0.0));
        let mut actions = ui.new_child(egui::UiBuilder::new().max_rect(info).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
            let ui = &mut actions;
            ui.spacing_mut().item_spacing.x = 4.0;
            if w::icon_button(ui, &pal, Icon::Code, "Commands").clicked() {
                t.side = !t.side;
            }
            if w::icon_button(ui, &pal, Icon::Search, "Find (Ctrl+Shift+F)").clicked() {
                t.find_open = !t.find_open;
            }
            if t.local.is_none() && t.target.is_some() && w::icon_button(ui, &pal, Icon::Folder, "Browse this server's files").clicked() {
                acts.push(Act::FilesFromTab(tab_id));
            }
            if w::icon_button(ui, &pal, Icon::Trash, "Clear scrollback").clicked() {
                t.parser.screen_mut().clear_scrollback();
                t.sel = None;
            }
            if t.state() == TabState::Down {
                if w::button_sized(ui, &pal, w::Kind::Primary, Some(Icon::Refresh), "Reconnect", 28.0).clicked() {
                    acts.push(Act::Reconnect(tab_id));
                }
            } else if t.state() == TabState::Live && w::icon_button(ui, &pal, Icon::Stop, "Disconnect").clicked() {
                t.backend = None;
                t.conn = Conn::Ended("Disconnected.".into());
                // Dropping the backend also drops the receiver for its close event.
                log_closed = t.log.is_some() || t.access.is_some();
                t.finish_log(&mut self.db, "disconnected");
            }
        }
        info.max.x = actions.min_rect().left() - ui.spacing().item_spacing.x;
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(info).layout(egui::Layout::left_to_right(egui::Align::Center)));
        bar_ui.set_clip_rect(info.intersect(ui.clip_rect()));
        {
            let ui = &mut bar_ui;
            let (dot, label) = match &t.conn {
                Conn::Connecting(_) => (pal.amber, "Connecting"),
                Conn::Live => (pal.green, if t.local.is_some() { "Local" } else { "Connected" }),
                Conn::Ended(_) => (pal.faint, "Ended"),
                Conn::Failed(_) => (pal.red, "Failed"),
            };
            w::status_pill(ui, label, dot);
            ui.add_space(4.0);
            let title_font = theme::semibold(13.5);
            let title = w::elide(ui.painter(), &t.title, &title_font, ui.available_width() * 0.45);
            let l = ui.label(egui::RichText::new(&title).font(title_font).color(pal.text));
            // Jump servers this session goes through, nearest first: "via 10.0.4.5".
            let mut hops: Vec<&Target> = Vec::new();
            let mut j = t.target.as_ref().and_then(|x| x.jump.as_deref());
            while let Some(h) = j {
                hops.push(h);
                j = h.jump.as_deref();
            }
            let available = ui.available_width();
            let endpoint_w = if hops.is_empty() { available } else { (available - ui.spacing().item_spacing.x) * 0.5 };
            let subtitle = w::elide(ui.painter(), &t.subtitle, &egui::FontId::proportional(12.5), endpoint_w);
            let endpoint = ui.label(egui::RichText::new(&subtitle).size(12.5).color(pal.dim));
            if subtitle != t.subtitle {
                endpoint.on_hover_text(&t.subtitle);
            }
            if !hops.is_empty() && ui.available_width() >= 48.0 {
                hops.reverse();
                let text = format!("via {}", hops.iter().map(|h| h.address.as_str()).collect::<Vec<_>>().join(" → "));
                let font = egui::FontId::proportional(11.5);
                let shown = w::elide(ui.painter(), &text, &font, ui.available_width() - 32.0);
                let g = ui.painter().layout_no_wrap(shown, font, pal.dim);
                let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 32.0, 22.0), egui::Sense::hover());
                ui.painter().rect(r, 11.0, pal.control, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
                icons::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 13.0, r.center().y), egui::vec2(13.0, 13.0)), Icon::Layers, pal.accent);
                ui.painter().galley(egui::pos2(r.left() + 24.0, r.center().y - g.size().y / 2.0), g, pal.dim);
                let tip = hops.iter().map(|h| format!("{}  ({}{}{})", h.label, if h.username.is_empty() { String::new() } else { format!("{}@", h.username) }, h.address, if h.port == 22 { String::new() } else { format!(":{}", h.port) })).collect::<Vec<_>>().join("\n");
                resp.on_hover_text(format!("Connected through jump server:\n{}", tip));
            }
            let family = crate::osicon::family(&t.os);
            let os = match family {
                Some(fam) => crate::osicon::name(fam),
                None => t.os.as_str(),
            };
            let os_w = w::badge_width(ui.painter(), os, false) + if family.is_some() { 16.0 } else { 0.0 };
            let show_os = !os.is_empty() && os_w <= ui.available_width();
            if !os.is_empty() && !show_os {
                l.on_hover_text(format!("{}\n{}\n{}", t.title, t.subtitle, os));
            } else if title != t.title {
                l.on_hover_text(&t.title);
            }
            if let Some(fam) = family.filter(|_| show_os) {
                let g = ui.painter().layout_no_wrap(os.to_string(), egui::FontId::proportional(11.5), pal.dim);
                let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x + 32.0, 22.0), egui::Sense::hover());
                ui.painter().rect(r, 11.0, pal.control, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
                let mark = egui::Rect::from_center_size(egui::pos2(r.left() + 13.0, r.center().y), egui::vec2(13.0, 13.0));
                crate::osicon::paint(ui.painter(), mark, fam, crate::osicon::color(fam), pal.control);
                ui.painter().galley(egui::pos2(r.left() + 24.0, r.center().y - g.size().y / 2.0), g, pal.dim);
            } else if show_os {
                w::badge(ui, &t.os, pal.dim, pal.control, Some(pal.border), None);
            }
        }

        // --- body ---
        let mut body = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.max);
        if t.side {
            let side = Rect::from_min_max(pos2(body.right() - SIDE_W, body.top()), body.max);
            body.max.x = side.left();
            ui.painter().rect_filled(side, CornerRadius { se: 12, ..Default::default() }, pal.elevated);
            ui.painter().line_segment([side.left_top(), side.left_bottom()], Stroke::new(1.0, pal.border));
            let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(side.shrink(14.0)).layout(egui::Layout::top_down(egui::Align::Min)));
            {
                let ui = &mut sui;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Commands").font(theme::semibold(14.0)).color(pal.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::small_icon(ui, &pal, Icon::Close, "Hide").clicked() {
                            t.side = false;
                        }
                        if w::small_icon(ui, &pal, Icon::Settings, "Manage commands").clicked() {
                            acts.push(Act::Page(crate::app::Page::Snippets));
                        }
                    });
                });
                ui.add_space(6.0);
                w::search_field(ui, &pal, &mut t.side_search, "Filter", ui.available_width(), &format!("snip-{}", tab_id));
                ui.add_space(8.0);
                let q = t.side_search.to_lowercase();
                egui::ScrollArea::vertical().id_salt(("side", tab_id)).show(ui, |ui| {
                    let mut any = false;
                    for (id, label, script) in snippets.iter() {
                        if !q.is_empty() && !label.to_lowercase().contains(&q) && !script.to_lowercase().contains(&q) {
                            continue;
                        }
                        any = true;
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
                        let h = crate::motion::hover(ui, &resp);
                        ui.painter().rect(r, 8.0, crate::motion::mix(pal.control, pal.hover, h), Stroke::new(1.0, pal.border), StrokeKind::Inside);
                        ui.painter().text(r.left_top() + vec2(10.0, 9.0), Align2::LEFT_TOP, label, theme::semibold(12.5), pal.text);
                        let first = script.lines().next().unwrap_or("");
                        let g = ui.painter().layout_no_wrap(first.to_string(), egui::FontId::monospace(11.5), pal.dim);
                        ui.painter().with_clip_rect(r.shrink(6.0)).galley(r.left_top() + vec2(10.0, 29.0), g, pal.dim);
                        if resp.on_hover_text("Run in this session").clicked() {
                            acts.push(Act::Snippet { id: id.clone(), tab: Some(tab_id) });
                        }
                        ui.add_space(2.0);
                    }
                    if !any {
                        w::hint(ui, &pal, if snippets.is_empty() { "No commands yet. Save the commands you use often in Commands." } else { "Nothing matches." });
                    }
                });
            }
        }

        // Terminal surface.
        let surface = body;
        ui.painter().rect_filled(surface, CornerRadius { sw: 12, se: if t.side { 0 } else { 12 }, ..Default::default() }, bg);
        let size = settings.font_size.clamp(8.0, 32.0);
        let font = theme::term(size);
        let bfont = if bold_face { theme::term_bold(size) } else { font.clone() };
        let (cw, rh) = ctx.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        let ch = (rh * settings.line_height.clamp(1.0, 2.0)).round();
        let inner = surface.shrink2(vec2(PAD + 4.0, PAD));
        let cols = ((inner.width() / cw).floor() as u16).clamp(20, 500);
        let rows = ((inner.height() / ch).floor() as u16).clamp(4, 300);
        if cols != t.cols || rows != t.rows {
            t.cols = cols;
            t.rows = rows;
            t.parser.screen_mut().set_size(std::num::NonZeroU16::new(rows).unwrap(), std::num::NonZeroU16::new(cols).unwrap());
            if let Some(b) = &t.backend {
                b.send(Cmd::Resize(cols, rows));
            }
            t.sel = None;
        }
        let origin = inner.min;
        let id = ui.id().with(("term", tab_id));
        let resp = ui.interact(surface, id, Sense::click_and_drag());
        if t.focus_req {
            resp.request_focus();
            t.focus_req = false;
        }
        let focused = resp.has_focus();
        if focused {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
        }
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Text);
        }

        let cell_at = |p: Pos2, sb: i64| -> (i64, u16) {
            let c = (((p.x - origin.x) / cw).floor() as i64).clamp(0, cols as i64 - 1) as u16;
            let r = (((p.y - origin.y) / ch).floor() as i64).clamp(0, rows as i64 - 1);
            (r - sb, c)
        };

        // --- mouse ---
        let screen_mode = t.parser.screen().mouse_protocol_mode();
        let sgr = t.parser.screen().mouse_protocol_encoding() == vt100::MouseProtocolEncoding::Sgr;
        let shift = ui.input(|i| i.modifiers.shift);
        let report = screen_mode != vt100::MouseProtocolMode::None && !shift && t.state() == TabState::Live;
        let mouse_seq = |b: u8, c: u16, r: u16, press: bool| -> Vec<u8> {
            if sgr {
                format!("\x1b[<{};{};{}{}", b, c + 1, r + 1, if press { 'M' } else { 'm' }).into_bytes()
            } else {
                let b = if press { b } else { 3 };
                vec![0x1b, b'[', b'M', 32 + b, (33 + c.min(222)) as u8, (33 + r.min(222)) as u8]
            }
        };
        let sb = t.parser.screen().scrollback() as i64;
        if report {
            if let Some(p) = resp.interact_pointer_pos() {
                let (abs, c) = cell_at(p, sb);
                let r = (abs + sb).max(0) as u16;
                for (btn, code) in [(egui::PointerButton::Primary, 0u8), (egui::PointerButton::Middle, 1), (egui::PointerButton::Secondary, 2)] {
                    if ui.input(|i| i.pointer.button_pressed(btn)) {
                        t.mouse_down = Some(code);
                        let s = mouse_seq(code, c, r, true);
                        t.send(&s);
                    }
                    if ui.input(|i| i.pointer.button_released(btn)) && t.mouse_down == Some(code) {
                        t.mouse_down = None;
                        let s = mouse_seq(code, c, r, false);
                        t.send(&s);
                    }
                }
                if resp.dragged() && matches!(screen_mode, vt100::MouseProtocolMode::ButtonMotion | vt100::MouseProtocolMode::AnyMotion) && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                    let s = mouse_seq(32 + t.mouse_down.unwrap_or(0), c, r, true);
                    t.send(&s);
                }
            }
            if resp.clicked() || resp.drag_started() {
                resp.request_focus();
            }
        } else {
            if resp.drag_started_by(egui::PointerButton::Primary) {
                if let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos()) {
                    let c = cell_at(p, sb);
                    t.sel = Some(Sel { a: c, b: c });
                    t.selecting = true;
                }
                resp.request_focus();
            }
            if t.selecting && resp.dragged_by(egui::PointerButton::Primary) {
                if let Some(p) = resp.interact_pointer_pos() {
                    if p.y < inner.top() {
                        t.scroll_by(1);
                    } else if p.y > inner.bottom() {
                        t.scroll_by(-1);
                    }
                    let sb = t.parser.screen().scrollback() as i64;
                    let c = cell_at(p, sb);
                    if let Some(s) = t.sel.as_mut() {
                        s.b = c;
                    }
                }
            }
            if t.selecting && resp.drag_stopped() {
                t.selecting = false;
                if let Some(s) = t.sel.filter(|s| s.a == s.b) {
                    let screen = t.parser.screen();
                    let row = s.a.0 + screen.scrollback() as i64;
                    let cell = u16::try_from(row).ok().and_then(|r| screen.cell(r, s.a.1));
                    if !cell.is_some_and(|cell| cell.is_wide() || cell.is_wide_continuation()) {
                        t.sel = None;
                    }
                }
                if settings.copy_on_select {
                    let s = t.selection_text();
                    copy(&ctx, s);
                }
            }
            if resp.clicked_by(egui::PointerButton::Primary) {
                resp.request_focus();
                if !resp.double_clicked() && !resp.triple_clicked() {
                    t.sel = None;
                }
            }
            if resp.double_clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let (abs, c) = cell_at(p, sb);
                    t.sel = t.word_at(abs, c);
                    if settings.copy_on_select {
                        let s = t.selection_text();
                        copy(&ctx, s);
                    }
                }
            }
            if resp.triple_clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let (abs, _) = cell_at(p, sb);
                    t.sel = Some(Sel { a: (abs, 0), b: (abs, cols - 1) });
                }
            }
        }
        if settings.right_click_to_paste && !report {
            if resp.secondary_clicked() {
                let s = t.selection_text();
                if t.sel.is_some() && !s.is_empty() {
                    copy(&ctx, s);
                    t.sel = None;
                } else {
                    let c = clipboard();
                    t.paste(&c);
                }
            }
        } else if !report {
            resp.context_menu(|ui| {
                ui.set_min_width(190.0);
                if ui.add_enabled(t.sel.is_some(), egui::Button::new("Copy").shortcut_text("Ctrl+Shift+C")).clicked() {
                    let s = t.selection_text();
                    copy(&ctx, s);
                    ui.close();
                }
                if ui.add(egui::Button::new("Paste").shortcut_text("Ctrl+Shift+V")).clicked() {
                    let c = clipboard();
                    t.paste(&c);
                    ui.close();
                }
                if ui.button("Select all").clicked() {
                    let len = { t.parser.screen_mut().set_scrollback(usize::MAX); let l = t.parser.screen().scrollback() as i64; t.parser.screen_mut().set_scrollback(0); l };
                    t.sel = Some(Sel { a: (-len, 0), b: (rows as i64 - 1, cols - 1) });
                    ui.close();
                }
                ui.separator();
                if ui.add(egui::Button::new("Find…").shortcut_text("Ctrl+Shift+F")).clicked() {
                    t.find_open = true;
                    ui.close();
                }
                if ui.button("Clear scrollback").clicked() {
                    t.parser.screen_mut().clear_scrollback();
                    ui.close();
                }
                if t.local.is_none() && ui.button("Browse files").clicked() {
                    acts.push(Act::FilesFromTab(tab_id));
                    ui.close();
                }
                if t.local.is_none() && ui.button("Open SFTP").clicked() {
                    acts.push(Act::SftpFromTab(tab_id));
                    ui.close();
                }
            });
        }

        // Wheel: application scrolling, alternate-screen arrows or scrollback.
        if resp.hovered() {
            let dy: f32 = ui.input(|i| {
                i.events
                    .iter()
                    .map(|e| match e {
                        Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, .. } => delta.y,
                        Event::MouseWheel { unit: egui::MouseWheelUnit::Page, delta, .. } => delta.y * rows as f32,
                        Event::MouseWheel { delta, .. } => delta.y / ch,
                        _ => 0.0,
                    })
                    .sum()
            });
            if dy != 0.0 {
                t.wheel += dy;
                let lines = t.wheel.trunc() as i64;
                if lines != 0 {
                    t.wheel -= lines as f32;
                    if report {
                        if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
                            let (abs, c) = cell_at(p, sb);
                            let r = (abs + sb).max(0) as u16;
                            for _ in 0..lines.abs().min(10) {
                                let s = mouse_seq(if lines > 0 { 64 } else { 65 }, c, r, true);
                                t.send(&s);
                            }
                        }
                    } else if t.parser.screen().alternate_screen() {
                        let app_cursor = t.parser.screen().application_cursor();
                        let k = if lines > 0 { Key::ArrowUp } else { Key::ArrowDown };
                        for _ in 0..lines.abs().min(10) {
                            let s = term::encode_key(k, Modifiers::NONE, app_cursor, false);
                            t.send(&s);
                        }
                    } else {
                        t.scroll_by(lines * 3);
                    }
                }
            }
        }

        // --- keyboard ---
        if focused {
            let events = ui.input(|i| i.events.clone());
            let app_cursor = t.parser.screen().application_cursor();
            let mut typed = false;
            for ev in events {
                match ev {
                    Event::Text(s) => {
                        t.send(s.as_bytes());
                        typed = true;
                    }
                    Event::Key { key, pressed: true, modifiers: m, .. } => {
                        if m.ctrl && m.shift {
                            match key {
                                Key::C => {
                                    let s = t.selection_text();
                                    copy(&ctx, s);
                                    continue;
                                }
                                Key::V => {
                                    let c = clipboard();
                                    t.paste(&c);
                                    continue;
                                }
                                Key::F => {
                                    t.find_open = true;
                                    continue;
                                }
                                _ => {}
                            }
                        }
                        if m.ctrl && !m.shift && !m.alt {
                            match key {
                                Key::Plus | Key::Equals => {
                                    zoom = Some(1.0);
                                    continue;
                                }
                                Key::Minus => {
                                    zoom = Some(-1.0);
                                    continue;
                                }
                                Key::Num0 => {
                                    zoom = Some(0.0);
                                    continue;
                                }
                                _ => {}
                            }
                        }
                        if m.shift && !m.ctrl && matches!(key, Key::PageUp | Key::PageDown) {
                            let n = (rows as i64 - 1).max(1);
                            t.scroll_by(if key == Key::PageUp { n } else { -n });
                            continue;
                        }
                        let bytes = term::encode_key(key, m, app_cursor, settings.option_is_meta);
                        if !bytes.is_empty() {
                            t.send(&bytes);
                            typed = true;
                        }
                    }
                    Event::Copy => {
                        if t.sel.is_some() {
                            let s = t.selection_text();
                            copy(&ctx, s);
                            t.sel = None;
                        } else {
                            t.send(&[0x03]);
                            typed = true;
                        }
                    }
                    Event::Cut => {
                        if ui.input(|i| i.modifiers.shift) {
                            t.send(b"\x1b[3;2~");
                        } else {
                            t.send(&[0x18]);
                        }
                        typed = true;
                    }
                    Event::Paste(s) => {
                        t.paste(&s);
                        typed = true;
                    }
                    _ => {}
                }
            }
            if typed {
                t.last_input = now;
                if t.parser.screen().scrollback() != 0 {
                    t.parser.screen_mut().set_scrollback(0);
                }
                if !t.selecting {
                    t.sel = None;
                }
            }
        }

        // --- paint ---
        let painter = ui.painter_at(surface);
        let screen = t.parser.screen();
        let sb = screen.scrollback() as i64;
        let sel_bg = scheme::hex(sch.selection);
        let hit_bg = theme::rgb(0xB58A1B);
        let cur_hit = t.find_hits.get(t.find_idx).copied();
        let ty = ((ch - rh) / 2.0).round();
        let reds = [pal.red, pal.amber, pal.green];
        for r in 0..rows {
            let y = origin.y + r as f32 * ch;
            let abs = r as i64 - sb;
            let mut chars: Vec<char> = Vec::with_capacity(cols as usize);
            for c in 0..cols {
                let ch_ = screen.cell(r, c).map(|x| x.contents().chars().next().unwrap_or(' ')).unwrap_or(' ');
                chars.push(ch_);
            }
            let marks = if settings.keywords_highlighting { keyword_marks(&chars) } else { Vec::new() };
            let mut cells: Vec<PaintCell> = Vec::with_capacity(cols as usize);
            for c in 0..cols {
                let Some(cell) = screen.cell(r, c) else {
                    cells.push(PaintCell { fg: Color32::TRANSPARENT, bg: None, bold: false, italic: false, under: false, text: String::new(), wide: false, skip: true });
                    continue;
                };
                let bold = cell.bold();
                let mut fg = vcolor(cell.fgcolor(), sch, true, bold, settings.brighten_bold_text);
                let mut bgc = if cell.bgcolor() == vt100::Color::Default { None } else { Some(vcolor(cell.bgcolor(), sch, false, false, false)) };
                if cell.inverse() {
                    let b = bgc.unwrap_or(bg);
                    bgc = Some(fg);
                    fg = b;
                }
                if cell.dim() {
                    fg = fg.gamma_multiply(0.6);
                }
                if cell.fgcolor() == vt100::Color::Default && !cell.inverse() {
                    if let Some(Some(k)) = marks.get(c as usize) {
                        fg = reds[*k as usize];
                    }
                }
                if let Some(s) = t.sel {
                    if s.intersects_cell(abs, c, cell) {
                        bgc = Some(sel_bg);
                    }
                }
                for &(hr, hc, hl) in t.find_hits.iter() {
                    if hr == abs && c >= hc && c < hc + hl {
                        bgc = Some(if Some((hr, hc, hl)) == cur_hit { theme::rgb(0xE0A526) } else { hit_bg.gamma_multiply(0.7) });
                        fg = Color32::from_rgb(0x10, 0x10, 0x10);
                    }
                }
                cells.push(PaintCell {
                    fg,
                    bg: bgc,
                    bold,
                    italic: cell.italic(),
                    under: cell.underline(),
                    text: if cell.has_contents() { cell.contents().to_owned() } else { String::new() },
                    wide: cell.is_wide(),
                    skip: cell.is_wide_continuation(),
                });
            }
            // Backgrounds, merged into runs.
            let mut c = 0usize;
            while c < cells.len() {
                if let Some(b) = cells[c].bg {
                    let mut e = c + 1;
                    while e < cells.len() && cells[e].bg == Some(b) {
                        e += 1;
                    }
                    let x0 = origin.x + c as f32 * cw;
                    let x1 = origin.x + e as f32 * cw;
                    painter.rect_filled(Rect::from_min_max(pos2(x0.floor(), y), pos2(x1.ceil(), y + ch)), 0.0, b);
                    c = e;
                } else {
                    c += 1;
                }
            }
            // Text: runs of plain ASCII in one style, otherwise one grapheme at a time.
            let mut c = 0usize;
            while c < cells.len() {
                let cell = &cells[c];
                if cell.skip || cell.text.is_empty() || cell.text == " " {
                    c += 1;
                    continue;
                }
                let x = origin.x + c as f32 * cw;
                let f = if cell.bold { bfont.clone() } else { font.clone() };
                let ascii = cell.text.len() == 1 && cell.text.as_bytes()[0].is_ascii_graphic();
                if ascii {
                    let mut e = c + 1;
                    let mut s = cell.text.clone();
                    while e < cells.len() {
                        let n = &cells[e];
                        let n_ascii = n.text.is_empty() || (n.text.len() == 1 && n.text.as_bytes()[0].is_ascii());
                        if n.skip || !n_ascii || n.fg != cell.fg || n.bold != cell.bold || n.italic != cell.italic || n.under != cell.under {
                            break;
                        }
                        s.push_str(if n.text.is_empty() { " " } else { &n.text });
                        e += 1;
                    }
                    let trimmed = s.trim_end();
                    painter.text(pos2(x, y + ty), Align2::LEFT_TOP, trimmed, f, cell.fg);
                    if cell.under {
                        let x1 = origin.x + (c + trimmed.chars().count()) as f32 * cw;
                        painter.line_segment([pos2(x, y + ch - 2.0), pos2(x1, y + ch - 2.0)], Stroke::new(1.0, cell.fg));
                    }
                    c = e;
                } else {
                    c += paint_unicode_run(&cells[c..], |offset, span, text| {
                        let left = x + cw * offset as f32;
                        let width = cw * span as f32;
                        let center = pos2(left + width / 2.0, y + ch / 2.0);
                        painter.text(center, Align2::CENTER_CENTER, text, f.clone(), cell.fg);
                        if cell.under {
                            painter.line_segment([pos2(left, y + ch - 2.0), pos2(left + width, y + ch - 2.0)], Stroke::new(1.0, cell.fg));
                        }
                    });
                }
            }
        }

        // Cursor.
        if let Some((row, col, cell)) = cursor_glyph(screen).filter(|_| !screen.hide_cursor() && t.state() == TabState::Live) {
            let style = match screen.cursor_style() {
                vt100::CursorStyle::BlinkUnderline | vt100::CursorStyle::SteadyUnderline => "underline",
                vt100::CursorStyle::BlinkVerticalBar | vt100::CursorStyle::SteadyVerticalBar => "bar",
                vt100::CursorStyle::BlinkBlock | vt100::CursorStyle::SteadyBlock => "block",
                vt100::CursorStyle::Default => settings.cursor_style.as_str(),
            };
            let blink = settings.cursor_blink && focused && ctx.input(|i| i.focused);
            let since_input = now - t.last_input;
            let on = !blink || since_input < 0.6 || ((now / 0.55) as i64) % 2 == 0;
            if blink {
                // Wake only when the cursor changes: at the end of the solid spell after typing,
                // or at the next blink edge.
                let next = if since_input < 0.6 { 0.6 - since_input } else { 0.55 - (now % 0.55) };
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(next + 0.005));
            }
            let x = origin.x + col as f32 * cw;
            let y = origin.y + row as f32 * ch;
            let rect = Rect::from_min_size(pos2(x, y), vec2(cw * if cell.is_wide() { 2.0 } else { 1.0 }, ch));
            let ccol = scheme::hex(sch.cursor);
            if !focused {
                painter.rect_stroke(rect.shrink(0.5), 1.0, Stroke::new(1.0, ccol), StrokeKind::Inside);
            } else if on {
                match style {
                    "bar" => {
                        let bar_x = origin.x + (screen.cursor_position().1 as f32 * cw).min(cols as f32 * cw - 2.0);
                        painter.rect_filled(Rect::from_min_size(pos2(bar_x, y), vec2(2.0, ch)), 0.0, ccol);
                    }
                    "underline" => {
                        painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.max), 0.0, ccol);
                    }
                    _ => {
                        painter.rect_filled(rect, 1.0, ccol);
                        if cell.has_contents() {
                            let f = if cell.bold() { bfont.clone() } else { font.clone() };
                            if cell.is_wide() {
                                painter.text(rect.center(), Align2::CENTER_CENTER, cell.contents(), f, bg);
                            } else {
                                painter.text(pos2(x, y + ty), Align2::LEFT_TOP, cell.contents(), f, bg);
                            }
                        }
                    }
                }
            }
        }

        // Scroll position.
        if sb > 0 {
            let label = format!("↑ {} lines", sb);
            let g = painter.layout_no_wrap(label, egui::FontId::proportional(11.5), pal.text);
            let r = Rect::from_min_size(pos2(surface.right() - g.size().x - 34.0, surface.top() + 10.0), g.size() + vec2(16.0, 8.0));
            painter.rect(r, 10.0, pal.elevated, Stroke::new(1.0, pal.border_hi), StrokeKind::Inside);
            painter.galley(r.min + vec2(8.0, 4.0), g, pal.text);
        }

        // Bell.
        let bells = t.parser.callbacks().bells;
        if bells != t.bells_seen {
            t.bells_seen = bells;
            if settings.visual_bell {
                t.flash = now;
            }
        }
        if now - t.flash < 0.25 {
            let a = 1.0 - ((now - t.flash) / 0.25) as f32;
            painter.rect_filled(surface, 0.0, pal.accent.gamma_multiply(0.12 * a));
            ctx.request_repaint();
        }

        // --- find bar ---
        if t.find_open {
            let fr = Rect::from_min_size(pos2(surface.right() - 380.0, surface.top() + 10.0), vec2(360.0, 40.0));
            let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(fr).layout(egui::Layout::left_to_right(egui::Align::Center)));
            fui.painter().rect(fr, 10.0, pal.elevated, Stroke::new(1.0, pal.border_hi), StrokeKind::Inside);
            fui.add_space(10.0);
            icons::show(&mut fui, Icon::Search, 14.0, pal.dim);
            let fid = egui::Id::new(("find", tab_id));
            let te = fui.add(egui::TextEdit::singleline(&mut t.find)
                    .id(fid)
                    .hint_text("Find in scrollback")
                    .frame(egui::Frame::NONE)
                    .font(egui::FontId::proportional(13.0))
                    .margin(egui::Margin::symmetric(6, 0))
                    .vertical_align(egui::Align::Center)
                    .min_size(vec2(0.0, 28.0))
                    .desired_width(170.0));
            if t.find_query.is_empty() && t.find.is_empty() && !te.has_focus() && !te.lost_focus() {
                te.request_focus();
            }
            if t.find != t.find_query {
                t.run_find();
            }
            let enter = te.lost_focus() && fui.input(|i| i.key_pressed(Key::Enter));
            let n = t.find_hits.len();
            fui.label(egui::RichText::new(if n == 0 { "0/0".to_string() } else { format!("{}/{}", t.find_idx + 1, n) }).size(11.5).color(pal.dim));
            let up = w::small_icon(&mut fui, &pal, Icon::ChevronUp, "Previous").clicked();
            let down = w::small_icon(&mut fui, &pal, Icon::ChevronDown, "Next").clicked();
            let close = w::small_icon(&mut fui, &pal, Icon::Close, "Close (Esc)").clicked() || (te.has_focus() || te.lost_focus()) && fui.input(|i| i.key_pressed(Key::Escape));
            if n > 0 && (up || (enter && fui.input(|i| i.modifiers.shift))) {
                t.find_idx = (t.find_idx + n - 1) % n;
                t.reveal_hit();
            } else if n > 0 && (down || enter) {
                t.find_idx = (t.find_idx + 1) % n;
                t.reveal_hit();
            }
            if enter {
                te.request_focus();
            }
            if close {
                t.find_open = false;
                t.find.clear();
                t.find_query.clear();
                t.find_hits.clear();
                t.focus_req = true;
            }
        }

        // --- connection overlays ---
        match t.conn.clone() {
            Conn::Connecting(status) => {
                let card = Rect::from_center_size(surface.center(), vec2(380.0, 150.0));
                overlay_card(ui, &pal, card, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        w::spinner(ui, &pal, 18.0);
                        let font = theme::semibold(14.5);
                        let full = format!("Connecting to {}", t.title);
                        let shown = w::elide(ui.painter(), &full, &font, ui.available_width() - 4.0);
                        let l = ui.label(egui::RichText::new(&shown).font(font).color(pal.text));
                        if shown != full {
                            l.on_hover_text(full);
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(status).size(12.5).color(pal.dim));
                    ui.add_space(12.0);
                    if w::secondary(ui, &pal, None, "Cancel").clicked() {
                        acts.push(Act::ForceClose(tab_id));
                    }
                });
            }
            Conn::Failed(why) => {
                let card = Rect::from_center_size(surface.center(), vec2(440.0, 190.0));
                overlay_card(ui, &pal, card, |ui| {
                    ui.horizontal(|ui| {
                        icons::show(ui, Icon::Alert, 18.0, pal.red);
                        ui.label(egui::RichText::new("Could not connect").font(theme::semibold(15.0)).color(pal.text));
                    });
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(egui::RichText::new(why).size(12.5).color(pal.dim)).wrap());
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if w::primary(ui, &pal, Some(Icon::Refresh), "Try again").clicked() {
                            acts.push(Act::Reconnect(tab_id));
                        }
                        if host_exists && w::secondary(ui, &pal, Some(Icon::Edit), "Edit server").clicked() {
                            edit_host = Some(t.host_id.clone());
                        }
                        if w::ghost(ui, &pal, None, "Close").clicked() {
                            acts.push(Act::ForceClose(tab_id));
                        }
                    });
                });
            }
            Conn::Ended(why) => {
                let bar = Rect::from_min_size(pos2(surface.center().x - 260.0, surface.bottom() - 64.0), vec2(520.0, 46.0));
                let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(14.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
                ui.painter().rect(bar, 12.0, pal.elevated, Stroke::new(1.0, pal.border_hi), StrokeKind::Inside);
                icons::show(&mut bui, Icon::Info, 15.0, pal.dim);
                bui.label(egui::RichText::new(why).size(12.5).color(pal.text));
                bui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::button_sized(ui, &pal, w::Kind::Ghost, None, "Close", 28.0).clicked() {
                        acts.push(Act::ForceClose(tab_id));
                    }
                    if w::button_sized(ui, &pal, w::Kind::Primary, Some(Icon::Refresh), "Reconnect", 28.0).clicked() {
                        acts.push(Act::Reconnect(tab_id));
                    }
                });
            }
            Conn::Live => {}
        }

        if log_closed {
            self.mark_dirty();
        }
        if let Some(z) = zoom {
            let s = &mut self.db.settings.font_size;
            *s = if z == 0.0 { 14.0 } else { (*s + z).clamp(9.0, 28.0) };
            self.mark_dirty();
        }
        if let Some(h) = edit_host {
            self.edit_host(&h);
        }
        self.acts.extend(acts);
    }
}

fn overlay_card(ui: &mut Ui, pal: &Palette, rect: Rect, add: impl FnOnce(&mut Ui)) {
    let p = ui.painter();
    p.rect_filled(rect.translate(vec2(0.0, 6.0)).expand(4.0), 16.0, Color32::from_black_alpha(60));
    p.rect(rect, 14.0, pal.elevated, Stroke::new(1.0, pal.border_hi), StrokeKind::Inside);
    let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(20.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    add(&mut cui);
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK_FLAG: &str = "\u{1f3f4}";
    const FLAG_TAGS: [&str; 3] = [
        "\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}", // gbeng
        "\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}", // gbsct
        "\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}", // gbwls
    ];

    #[test]
    fn subdivision_flags_survive_byte_splits_copy_and_find() {
        for tags in FLAG_TAGS {
            let flag = format!("{BLACK_FLAG}{tags}");
            let mut tab = TermTab::blank(String::new(), String::new(), &Settings::default());
            for byte in BLACK_FLAG.bytes() {
                tab.parser.process(&[byte]);
            }
            assert_eq!(tab.parser.screen().cell(0, 0).unwrap().contents(), BLACK_FLAG);
            for byte in tags.bytes().chain([b'X']) {
                tab.parser.process(&[byte]);
            }
            let screen = tab.parser.screen();
            assert_eq!(screen.cursor_position(), (0, 3));
            assert_eq!(screen.cell(0, 0).unwrap().contents(), flag);
            assert_eq!(screen.cell(0, 2).unwrap().contents(), "X");
            tab.sel = Some(Sel { a: (0, 0), b: (0, 2) });
            assert_eq!(tab.selection_text(), format!("{flag}X"));
            tab.find = flag;
            tab.run_find();
            assert_eq!(tab.find_hits, [(0, 0, 2)]);
            tab.find = "x".into();
            tab.run_find();
            assert_eq!(tab.find_hits, [(0, 2, 1)]);
        }
    }

    #[test]
    fn emoji_use_two_columns_across_split_reads_and_cursor_reports() {
        let emoji = ["😀", "👍🏿", "👩🏽‍💻", "🇮🇩", "🇯🇵", "❤️", "1️⃣", "🏴‍☠️", "👨‍👩‍👧‍👦", "🧑🏽‍🤝‍🧑🏾"];
        let text = format!("\x1b[2;4H{}\x1b[6nX", emoji.concat());
        for chunk in [1, 2, 7, 19, text.len()] {
            let mut parser = term::new_parser(3, 40, 0);
            for bytes in text.as_bytes().chunks(chunk) {
                parser.process(bytes);
            }
            let screen = parser.screen();
            for (index, expected) in emoji.iter().enumerate() {
                let col = 3 + 2 * index as u16;
                let cell = screen.cell(1, col).unwrap();
                assert_eq!(cell.contents(), *expected, "chunk {chunk}, column {col}");
                assert!(cell.is_wide());
                assert!(screen.cell(1, col + 1).unwrap().is_wide_continuation());
            }
            assert_eq!(screen.cell(1, 23).unwrap().contents(), "X");
            assert_eq!(screen.cursor_position(), (1, 24));
            assert_eq!(parser.callbacks().replies.as_slice(), b"\x1b[2;24R");
        }
    }

    #[test]
    fn emoji_wrap_as_a_unit_at_the_right_edge() {
        for emoji in ["👩🏽‍💻", "🇮🇩", "❤️", "1️⃣"] {
            for prefix in ["123456", "1234567"] {
                let mut parser = term::new_parser(3, 8, 0);
                for byte in format!("{prefix}{emoji}X").bytes() {
                    parser.process(&[byte]);
                }
                let screen = parser.screen();
                let (row, col, x) = if prefix.len() == 6 { (0, 6, 0) } else { (1, 0, 2) };
                assert_eq!(screen.cell(row, col).unwrap().contents(), emoji, "{prefix}{emoji}");
                assert!(screen.cell(row, col + 1).unwrap().is_wide_continuation());
                assert_eq!(screen.cell(1, x).unwrap().contents(), "X");
                assert_eq!(screen.cursor_position(), (1, x + 1));
            }
        }
    }

    #[test]
    fn widening_at_the_margin_survives_scroll_and_overwrite() {
        let mut p = term::new_parser(2, 8, 8);
        p.process("\r\n1234567🇮🇩X".as_bytes());
        assert_eq!(p.screen().contents(), "1234567\n🇮🇩X");
        assert_eq!(p.screen().cursor_position(), (1, 3));
        p.process("\x1b[2;1H中Q\x1b[1;8H❤️".as_bytes());
        assert_eq!(p.screen().cell(1, 0).unwrap().contents(), "❤️");
        assert!(p.screen().cell(1, 1).unwrap().is_wide_continuation());
        assert_eq!(p.screen().cell(1, 2).unwrap().contents(), "Q");
    }

    #[test]
    fn search_highlights_terminal_columns_and_whole_graphemes() {
        let text = "AaX\r\nİ中e\u{301}👩🏽‍💻X🇮🇩X";
        let mut tab = TermTab::demo("", "", "", text.as_bytes(), &Settings::default());
        for (query, start, width) in [
            ("i\u{307}", 0, 1),
            ("中", 1, 2),
            ("e", 3, 1),
            ("👩🏽‍💻", 4, 2),
            ("💻", 4, 2),
            ("🇮🇩", 7, 2),
            ("🇮🇩x", 7, 3),
        ] {
            tab.find = query.into();
            tab.run_find();
            assert_eq!(tab.find_hits, [(1, start, width)], "{query}");
        }
        tab.find = "x".into();
        tab.run_find();
        assert_eq!(tab.find_hits, [(0, 2, 1), (1, 6, 1), (1, 9, 1)]);
    }

    #[test]
    fn cursor_uses_visible_wide_glyph_without_moving_the_pty() {
        let mut p = term::new_parser(2, 8, 8);
        p.process("old\r\npast\r\nA\x1b[1m😀\x1b[0mB\r\n\x1b[1;3H".as_bytes());
        for offset in [0, 1] {
            p.screen_mut().set_scrollback(offset);
            let (row, col, cell) = cursor_glyph(p.screen()).unwrap();
            assert_eq!((row, col), (offset as u16, 1));
            assert!(cell.is_wide() && cell.bold());
            assert_eq!(cell.contents(), "😀");
            assert_eq!(p.screen().cursor_position(), (0, 2));
        }
        p.screen_mut().set_scrollback(2);
        assert!(cursor_glyph(p.screen()).is_none());
        p.screen_mut().set_scrollback(0);
        p.process(b"\x1b[6n\x1b[1;4H");
        assert_eq!(p.callbacks().replies.as_slice(), b"\x1b[1;3R");
        let (row, col, cell) = cursor_glyph(p.screen()).unwrap();
        assert_eq!((row, col, cell.contents()), (0, 3, "B"));
        assert!(!cell.is_wide());
    }

    #[test]
    fn cursor_stays_on_the_last_glyph_until_wrap() {
        for (text, lead, glyph) in [("12345678", 7, "8"), ("123456🇮🇩", 6, "🇮🇩")] {
            let mut p = term::new_parser(2, 8, 0);
            p.process(text.as_bytes());
            let (row, col, cell) = cursor_glyph(p.screen()).unwrap();
            assert_eq!((row, col, cell.contents()), (0, lead, glyph));
            assert_eq!(p.screen().cursor_position(), (0, 8));
            p.process(b"X");
            assert_eq!(p.screen().cursor_position(), (1, 1));
        }
    }

    #[test]
    fn wide_selections_copy_and_highlight_both_columns_in_either_direction() {
        let mut tab = TermTab::demo("", "", "", "A😀B".as_bytes(), &Settings::default());
        for (a, b, expected, highlighted) in [
            (1, 1, "😀", 1..=2),
            (2, 2, "😀", 1..=2),
            (1, 2, "😀", 1..=2),
            (2, 1, "😀", 1..=2),
            (3, 2, "😀B", 1..=3),
            (2, 3, "😀B", 1..=3),
            (0, 1, "A😀", 0..=2),
            (3, 3, "B", 3..=3),
        ] {
            let sel = Sel { a: (0, a), b: (0, b) };
            tab.sel = Some(sel);
            assert_eq!(tab.selection_text(), expected, "{a} -> {b}");
            for col in 0..4 {
                let cell = tab.parser.screen().cell(0, col).unwrap();
                assert_eq!(sel.intersects_cell(0, col, cell), highlighted.contains(&col), "{a} -> {b}, column {col}");
            }
        }
    }

    #[test]
    fn double_click_respects_emoji_and_cjk_word_boundaries() {
        for emoji in ["😀", "👩🏽‍💻", "🇮🇩", "1️⃣"] {
            let text = format!("abc{emoji}中文");
            let mut tab = TermTab::demo("", "", "", text.as_bytes(), &Settings::default());
            for (col, expected) in [(2, "abc"), (3, emoji), (4, emoji), (5, "中文"), (6, "中文"), (8, "中文")] {
                tab.sel = tab.word_at(0, col);
                assert_eq!(tab.selection_text(), expected, "{text}, column {col}");
            }
        }
    }

    #[test]
    fn search_maps_wide_cells_in_scrollback() {
        let text = format!("中X中X{}", "\r\n".repeat(33));
        let mut settings = Settings::default();
        settings.scrollback = 100;
        let mut tab = TermTab::demo("", "", "", text.as_bytes(), &settings);
        tab.find = "x".into();
        tab.run_find();
        assert_eq!(tab.find_hits, [(-2, 2, 1), (-2, 5, 1)]);
    }

    #[test]
    fn mixed_flag_chunks_preserve_plain_and_pirate_flags() {
        let text = format!("A{BLACK_FLAG}🏴‍☠️{BLACK_FLAG}{}{BLACK_FLAG}{}X", FLAG_TAGS[1], FLAG_TAGS[2]);
        for chunk in [3, 7, 23, text.len()] {
            let mut tab = TermTab::blank(String::new(), String::new(), &Settings::default());
            for bytes in text.as_bytes().chunks(chunk) {
                tab.parser.process(bytes);
            }
            tab.sel = Some(Sel { a: (0, 0), b: (0, 20) });
            assert_eq!(tab.selection_text(), text);
        }
    }

    #[test]
    fn incomplete_and_literal_flag_tags_round_trip() {
        let tags = FLAG_TAGS[0];
        let marker = "\u{e007f}\u{e0065}";
        let partial = &tags[..12];
        let text = format!("{BLACK_FLAG}{marker}{BLACK_FLAG}{partial}{BLACK_FLAG}{tags}X{BLACK_FLAG}{partial}");
        let mut tab = TermTab::demo("", "", "", text.as_bytes(), &Settings::default());
        tab.sel = Some(Sel { a: (0, 0), b: (0, 8) });
        assert_eq!(tab.selection_text(), text);
    }

    fn parsed_cells(text: &str) -> Vec<PaintCell> {
        let mut parser = vt100::Parser::default();
        parser.process(text.as_bytes());
        let screen = parser.screen();
        (0..screen.cursor_position().1).map(|col| {
            let cell = screen.cell(0, col).unwrap();
            PaintCell {
                fg: Color32::WHITE, bg: None, bold: cell.bold(), italic: cell.italic(),
                under: cell.underline(), text: cell.contents().to_owned(),
                wide: cell.is_wide(), skip: cell.is_wide_continuation(),
            }
        }).collect()
    }

    #[test]
    fn joined_graphemes_preserve_terminal_columns() {
        let parts = ["👩🏽‍💻", "🇮🇩", "🇯🇵", "क्ष", "中", "e\u{301}"];
        let cells = parsed_cells(&(parts.concat() + "X"));
        let mut expected = parts.into_iter();
        let mut next = 0;
        let cols = paint_unicode_run(&cells, |offset, span, text| {
            assert_eq!(Some(text), expected.next());
            assert_eq!(offset, next);
            assert_eq!(span, parsed_cells(text).len());
            next += span;
        });
        assert_eq!(expected.next(), None);
        assert_eq!(cols, next);
        assert_eq!(cells[cols].text, "X");
    }

    #[test]
    fn graphemes_stop_at_style_and_selection_boundaries() {
        // Model two independently styled cells, regardless of how the parser joins flags.
        let mut cells = parsed_cells("ab");
        cells[0].text = "🇮".into();
        cells[1].text = "🇩".into();
        cells[1].bold = true;
        assert_eq!(paint_unicode_run(&cells, |_, _, text| assert_eq!(text, "🇮")), 1);
        cells[1].bold = false;
        cells[1].bg = Some(Color32::BLUE);
        assert_eq!(paint_unicode_run(&cells, |_, _, text| assert_eq!(text, "🇮")), 1);
    }

    #[test]
    fn idle_shell_without_logs_does_not_trigger_saves() {
        let mut db = Db::default();
        db.settings.session_logs = false;
        let mut tab = TermTab::blank(String::new(), String::new(), &db.settings);
        tab.local = Some("test".into());
        tab.conn = Conn::Live;
        for _ in 0..60 {
            assert!(!tab.poll(&mut db, &mut Vec::new()));
        }
        assert!(db.logs.is_empty());
    }

    #[test]
    fn retry_reloads_saved_server_and_keeps_quick_connect() {
        let mut db = Db::default();
        let mut h = Host::blank(0);
        h.address = "old.example".into();
        h.group = Some("group".into());
        let mut tab = TermTab::blank(String::new(), String::new(), &db.settings);
        tab.configure_ssh(Target::from_host(&db, &h), Some(&h));

        db.groups.push(crate::model::Group { id: "group".into(), username: "deploy".into(), port: 2222, ..Default::default() });
        h.address = "new.example".into();
        h.label = "Updated".into();
        h.startup_command = "pwd".into();
        h.env.push(("LANG".into(), "C".into()));
        h.color_scheme = "Nord".into();
        db.hosts.push(h);
        tab.refresh_ssh(&db).unwrap();
        assert_eq!(tab.target.as_ref().unwrap().address, "new.example");
        assert_eq!(tab.title, "Updated");
        assert_eq!(tab.subtitle, "deploy@new.example:2222");
        assert_eq!(tab.startup, "pwd");
        assert_eq!(tab.env, db.hosts[0].env);
        assert_eq!(tab.scheme, "Nord");

        db.hosts.clear();
        assert!(tab.refresh_ssh(&db).is_err());
        assert!(tab.target.is_none());

        let mut quick = TermTab::blank(String::new(), String::new(), &db.settings);
        quick.configure_ssh(Target::quick("dev@quick.example", &db).unwrap(), None);
        quick.refresh_ssh(&db).unwrap();
        assert_eq!(quick.target.as_ref().unwrap().address, "quick.example");
    }
}
