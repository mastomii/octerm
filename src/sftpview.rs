//! The SFTP tab: this computer on the left, the server on the right, transfers below and a
//! small editor for remote text files. In "Files" mode the same tab is a file manager for the
//! server alone: one pane, uploads and downloads through the system pickers, cut and paste to
//! move things around, and files opened in a local app that upload back on every save.

use std::collections::HashSet;
use std::path::PathBuf;

use egui::{pos2, vec2, Align2, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::app::{App, TabKind, TabState};
use crate::conn::{Asker, Target};
use crate::icons::{self, Icon};
use crate::model::Db;
use crate::motion;
use crate::sftp::{self, Cmd, Entry, Event, Worker};
use crate::theme::{self, Palette};
use crate::widgets::{self as w, ToastKind};

const ROW_H: f32 = 30.0;

#[derive(Clone, PartialEq)]
pub enum SConn {
    Connecting(String),
    Ready,
    Failed(String),
    Closed,
}

#[derive(Default)]
pub struct Pane {
    pub path: String,
    pub entries: Vec<Entry>,
    pub sel: HashSet<String>,
    anchor: Option<usize>,
    pub filter: String,
    pub path_edit: Option<String>,
    pub error: String,
    pub loading: bool,
    pub hidden: bool,
}

impl Pane {
    fn listing_failed(&mut self, path: String, msg: String, background: bool, notes: &mut Vec<(String, ToastKind)>) {
        if background {
            if path == self.path {
                notes.push((format!("Cannot refresh {}: {}", path, msg), ToastKind::Error));
            }
            return;
        }
        self.loading = false;
        if !self.path.is_empty() && self.path != path {
            notes.push((format!("Cannot open {}: {}", path, msg), ToastKind::Error));
            return;
        }
        self.error = format!("Cannot open {}: {}", path, msg);
        self.path = path;
        self.entries.clear();
        self.sel.clear();
        self.anchor = None;
    }

    fn visible_rows(&mut self, filter_changed: bool) -> Vec<usize> {
        if filter_changed {
            self.anchor = None;
        }
        let q = self.filter.to_lowercase();
        let mut visible = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            if (self.hidden || !e.name.starts_with('.')) && (q.is_empty() || e.name.to_lowercase().contains(&q)) {
                visible.push(i);
            } else {
                self.sel.remove(&e.path);
            }
        }
        visible
    }

    fn selected(&self) -> Vec<Entry> {
        self.entries.iter().filter(|e| self.sel.contains(&e.path)).cloned().collect()
    }
}

pub struct JobView {
    pub id: u64,
    pub label: String,
    pub upload: bool,
    pub done: u64,
    pub total: u64,
    pub current: String,
    pub finished: Option<(bool, String)>,
}

enum Dialog {
    Mkdir { remote: bool, name: String },
    Touch { name: String },
    Rename { remote: bool, entry: Entry, name: String },
    Chmod { entry: Entry, bits: u32 },
    Delete { remote: bool, items: Vec<Entry> },
    /// Something would land on top of files that are already there.
    Replace { names: Vec<String>, place: String, then: Then },
}

/// What to do once replacing existing files is confirmed.
enum Then {
    Upload(Vec<PathBuf>),
    Download(Vec<Entry>, PathBuf),
    /// Move `entry` to `to`; `existing` is what sits there now (remote: removed first).
    Rename { remote: bool, entry: Entry, to: String, existing: Vec<Entry> },
    Paste { items: Vec<Entry>, existing: Vec<Entry> },
}

pub struct Editor {
    pub path: String,
    pub text: String,
    pub original: String,
    pub lang: crate::syntax::Lang,
    /// The last highlighted layout and the hash of what it was made from.
    hl: Option<(u64, egui::text::LayoutJob)>,
    /// Asking whether to throw away unsaved changes.
    asking: bool,
    saving: bool,
}

impl Editor {
    fn begin_save(&mut self) -> Option<Cmd> {
        if self.saving || self.text == self.original {
            return None;
        }
        self.saving = true;
        self.asking = false;
        Some(Cmd::WriteText(self.path.clone(), self.text.clone()))
    }

    fn finish_save(&mut self, result: Result<String, String>) -> (String, ToastKind) {
        self.saving = false;
        let name = sftp::file_name(&self.path);
        match result {
            Ok(saved) => {
                self.original = saved;
                (format!("Saved {}", name), ToastKind::Success)
            }
            Err(e) => (format!("Cannot save {}: {}", name, e), ToastKind::Error),
        }
    }

    pub fn guard_close(&mut self) -> bool {
        self.asking = !self.saving && self.text != self.original;
        self.saving || self.asking
    }
}

/// A remote file opened in a local app. Saved changes are uploaded back.
pub struct LocalEdit {
    pub remote: String,
    pub remote_dir: String,
    pub local: PathBuf,
    /// The download that fetches it; None once it is on this computer.
    fetch: Option<u64>,
    /// The upload in flight, if any.
    pub uploading: Option<u64>,
    seen: Option<std::time::SystemTime>,
    last_check: f64,
}

pub struct SftpTab {
    pub title: String,
    /// File manager mode: the server only, no local pane.
    pub files: bool,
    pub edits: Vec<LocalEdit>,
    /// Entries cut, waiting to be pasted into another folder.
    pub clip: Vec<Entry>,
    pub target: Target,
    worker: Option<Worker>,
    pub conn: SConn,
    pub remote: Pane,
    pub local: Pane,
    remote_active: bool,
    pub jobs: Vec<JobView>,
    next_job: u64,
    dialog: Option<Dialog>,
    pub editor: Option<Editor>,
    /// This session's access-log row, and the connection's two ends.
    access: Option<String>,
    link: crate::conn::Link,
}

#[derive(Clone)]
enum PAct {
    Open(Entry),
    Up,
    Refresh,
    Go(String),
    Mkdir,
    Touch,
    Rename(Entry),
    Delete(Vec<Entry>),
    Chmod(Entry),
    Edit(Entry),
    Transfer(Vec<Entry>),
    CopyPath(String),
    Reveal(String),
    UploadPick,
    LocalOpen(Entry),
    Cut(Vec<Entry>),
    Paste,
}

/// Files that are clearly not text: opened in a local app instead of the built-in editor.
fn binary_name(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "psd" | "pdf" | "zip" | "gz" | "tgz" | "tar" | "xz" | "bz2" | "7z" | "rar" | "jar" | "war" | "exe" | "dll" | "so" | "bin" | "iso" | "img" | "mp3" | "mp4" | "mkv" | "mov" | "avi" | "webm" | "wav" | "flac" | "ogg" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "db" | "sqlite" | "woff" | "woff2" | "ttf" | "otf" | "class" | "pyc" | "deb" | "rpm" | "apk"
    )
}

/// The user's Downloads folder (falls back to their home).
fn downloads_dir() -> PathBuf {
    let home = PathBuf::from(sftp::local_home());
    let d = home.join("Downloads");
    if d.is_dir() {
        d
    } else {
        home
    }
}

fn rjoin(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{}{}", dir, name)
    } else {
        format!("{}/{}", dir, name)
    }
}

impl SftpTab {
    pub fn new(t: Target, asker: Asker, ctx: &egui::Context) -> SftpTab {
        let mut s = SftpTab {
            title: t.label.clone(),
            files: false,
            edits: Vec::new(),
            clip: Vec::new(),
            target: t.clone(),
            worker: None,
            conn: SConn::Connecting("Connecting…".into()),
            remote: Pane::default(),
            remote_active: true,
            local: Pane { path: sftp::local_home(), ..Default::default() },
            jobs: Vec::new(),
            next_job: 1,
            dialog: None,
            editor: None,
            access: None,
            link: Default::default(),
        };
        s.refresh_local();
        s.worker = Some(sftp::spawn(t, asker, ctx.clone()));
        s
    }

    pub fn demo(t: Target, remote_path: &str, remote: Vec<Entry>) -> SftpTab {
        let mut s = SftpTab {
            title: t.label.clone(),
            files: false,
            edits: Vec::new(),
            clip: Vec::new(),
            target: t,
            worker: None,
            conn: SConn::Ready,
            remote: Pane { path: remote_path.into(), entries: remote, ..Default::default() },
            remote_active: true,
            local: Pane { path: sftp::local_home(), ..Default::default() },
            jobs: Vec::new(),
            next_job: 1,
            dialog: None,
            editor: None,
            access: None,
            link: Default::default(),
        };
        s.refresh_local();
        s
    }

    /// Screenshot mode: the built-in editor on a file.
    pub fn demo_editor(&mut self, path: &str, text: &str) {
        let lang = crate::syntax::detect(&sftp::file_name(path), text);
        self.editor = Some(Editor { path: path.into(), original: text.into(), text: text.into(), lang, hl: None, asking: false, saving: false });
    }

    /// Screenshot mode: the editor with an unsaved change, asking before it closes.
    pub fn demo_discard(&mut self) {
        if let Some(ed) = self.editor.as_mut() {
            ed.text.push_str("# edited\n");
            ed.asking = true;
        }
    }

    /// Screenshot mode: an upload that would replace files.
    pub fn demo_replace(&mut self) {
        self.dialog = Some(Dialog::Replace { names: vec!["docker-compose.yml".into(), ".env".into()], place: "/home/deploy".into(), then: Then::Upload(Vec::new()) });
    }

    /// Screenshot mode: a file that looks open on this computer.
    pub fn demo_edit(&mut self, remote: &str) {
        self.edits.push(LocalEdit { remote: remote.into(), remote_dir: sftp::parent(remote), local: PathBuf::new(), fetch: None, uploading: None, seen: None, last_check: f64::MAX });
    }

    /// Close this session's access-log row. True when it changed.
    pub fn finish_access(&mut self, db: &mut Db) -> bool {
        match self.access.take() {
            Some(a) => crate::access::end(db, &a),
            None => false,
        }
    }

    pub fn reconnect(&mut self, asker: Asker, ctx: &egui::Context) {
        self.worker = None;
        self.conn = SConn::Connecting("Connecting…".into());
        self.worker = Some(sftp::spawn_at(self.target.clone(), asker, ctx.clone(), self.remote.path.clone()));
    }

    pub fn state(&self) -> TabState {
        match self.conn {
            SConn::Connecting(_) => TabState::Busy,
            SConn::Ready => TabState::Live,
            _ => TabState::Down,
        }
    }

    fn send(&self, c: Cmd) {
        if let Some(w) = &self.worker {
            w.send(c);
        }
    }

    pub fn refresh_local(&mut self) {
        match sftp::local_list(&self.local.path) {
            Ok(v) => {
                self.local.entries = v;
                self.local.error.clear();
            }
            Err(e) => {
                self.local.error = e;
                self.local.entries.clear();
            }
        }
        self.local.sel.clear();
        self.local.anchor = None;
    }

    fn list_remote(&mut self, path: &str) {
        self.remote.loading = true;
        self.send(Cmd::List(path.to_string()));
    }

    pub fn poll(&mut self, db: &mut Db, notes: &mut Vec<(String, ToastKind)>) -> bool {
        let mut dirty = false;
        let Some(wk) = &self.worker else { return false };
        let mut evs = Vec::new();
        loop {
            match wk.rx.try_recv() {
                Ok(e) => evs.push(e),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    evs.push(Event::Closed);
                    break;
                }
            }
        }
        for e in evs {
            match e {
                Event::Status(s) => {
                    if matches!(self.conn, SConn::Connecting(_)) {
                        self.conn = SConn::Connecting(s);
                    }
                }
                Event::Authenticated { password, passphrase, link } => {
                    self.link = link;
                    if let Some((pw, remember)) = password {
                        self.target.password = pw.clone();
                        if remember {
                            if let Some(h) = db.hosts.iter_mut().find(|h| h.id == self.target.host_id) {
                                h.password = pw;
                                dirty = true;
                            }
                        }
                    }
                    if let Some((kid, pass, remember)) = passphrase {
                        if let Some(k) = self.target.key.as_mut() {
                            k.passphrase = pass.clone();
                        }
                        if remember {
                            if let Some(k) = db.keys.iter_mut().find(|k| k.id == kid) {
                                k.passphrase = pass;
                                dirty = true;
                            }
                        }
                    }
                }
                Event::Ready { path } => {
                    self.conn = SConn::Ready;
                    self.finish_access(db);
                    self.access = crate::access::begin(db, &self.target, if self.files { "files" } else { "sftp" }, &self.link);
                    dirty = true;
                    // The worker already requests this listing on connect.
                    self.remote.path = path;
                    self.remote.loading = true;
                }
                Event::ListingFailed { path, msg, background } => self.remote.listing_failed(path, msg, background, notes),
                Event::Listing { path, entries, background } => {
                    // A refresh after a background upload only matters if that folder is open.
                    if background && (path != self.remote.path || self.remote.loading || !self.remote.error.is_empty()) {
                        continue;
                    }
                    if path != self.remote.path {
                        self.remote.sel.clear();
                        self.remote.filter.clear();
                    }
                    self.remote.path = path;
                    self.remote.entries = entries;
                    self.remote.anchor = None;
                    self.remote.loading = false;
                    self.remote.error.clear();
                    let paths: HashSet<String> = self.remote.entries.iter().map(|e| e.path.clone()).collect();
                    self.remote.sel.retain(|p| paths.contains(p));
                }
                Event::Info(m) => notes.push((m, ToastKind::Success)),
                Event::TouchFailed { path, msg } => {
                    if self.dialog.is_none() && self.remote.path == sftp::parent(&path) {
                        self.dialog = Some(Dialog::Touch { name: sftp::file_name(&path) });
                    }
                    notes.push((format!("Cannot create {}: {}", path, msg), ToastKind::Error));
                }
                Event::Error(e) => notes.push((e, ToastKind::Error)),
                Event::Job { job, done, total, current } => {
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job) {
                        j.done = done;
                        j.total = total;
                        j.current = current;
                    }
                }
                Event::JobDone { job, ok, msg } => {
                    let mut upload = false;
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.id == job) {
                        j.finished = Some((ok, msg.clone()));
                        upload = j.upload;
                    }
                    // Downloads and uploads that belong to files opened locally.
                    if let Some(i) = self.edits.iter().position(|x| x.fetch == Some(job)) {
                        if ok {
                            let ed = &mut self.edits[i];
                            ed.fetch = None;
                            ed.seen = std::fs::metadata(&ed.local).and_then(|m| m.modified()).ok();
                            if let Err(e) = open_local(&ed.local.to_string_lossy()) {
                                notes.push((format!("Cannot open {}: {}", sftp::file_name(&ed.remote), e), ToastKind::Error));
                            }
                        } else {
                            notes.push((msg, ToastKind::Error));
                            self.edits.remove(i);
                        }
                        self.jobs.retain(|j| j.id != job);
                        continue;
                    }
                    if let Some(ed) = self.edits.iter_mut().find(|x| x.uploading == Some(job)) {
                        ed.uploading = None;
                        let name = sftp::file_name(&ed.remote);
                        notes.push((if ok { format!("Saved {} to the server", name) } else { msg }, if ok { ToastKind::Success } else { ToastKind::Error }));
                        self.jobs.retain(|j| j.id != job);
                        continue;
                    }
                    notes.push((msg, if ok { ToastKind::Success } else { ToastKind::Error }));
                    // Uploads already trigger a background listing in the worker.
                    if !upload && !self.files {
                        self.refresh_local();
                    }
                }
                Event::Text { path, text } => {
                    if self.editor.is_some() {
                        continue;
                    }
                    let lang = crate::syntax::detect(&sftp::file_name(&path), &text);
                    self.editor = Some(Editor { path, original: text.clone(), text, lang, hl: None, asking: false, saving: false });
                }
                Event::TextSaved { path, result } => {
                    if let Some(ed) = self.editor.as_mut().filter(|ed| ed.path == path && ed.saving) {
                        notes.push(ed.finish_save(result));
                    }
                }
                Event::Failed(e) => {
                    self.conn = SConn::Failed(e);
                    dirty |= self.finish_access(db);
                }
                Event::Closed => {
                    if matches!(self.conn, SConn::Ready | SConn::Connecting(_)) {
                        self.conn = SConn::Closed;
                    }
                    dirty |= self.finish_access(db);
                }
            }
        }
        if self.conn != SConn::Ready {
            if let Some(ed) = self.editor.as_mut().filter(|ed| ed.saving) {
                notes.push(ed.finish_save(Err("Connection interrupted.".into())));
            }
        }
        dirty
    }

    fn start_job(&mut self, upload: bool, label: String) -> u64 {
        let id = self.next_job;
        self.next_job += 1;
        self.jobs.push(JobView { id, label, upload, done: 0, total: 0, current: String::new(), finished: None });
        id
    }

    /// Entries of the remote folder on screen named like `names`.
    fn remote_clashes(&self, names: &[String]) -> Vec<Entry> {
        self.remote.entries.iter().filter(|e| names.iter().any(|n| *n == e.name)).cloned().collect()
    }

    fn upload(&mut self, items: Vec<PathBuf>) {
        if items.is_empty() || self.conn != SConn::Ready {
            return;
        }
        let names: Vec<String> = items.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
        let clash: Vec<String> = self.remote_clashes(&names).into_iter().map(|e| e.name).collect();
        if !clash.is_empty() {
            self.dialog = Some(Dialog::Replace { names: clash, place: self.remote.path.clone(), then: Then::Upload(items) });
            return;
        }
        self.upload_now(items);
    }

    fn upload_now(&mut self, items: Vec<PathBuf>) {
        let label = if items.len() == 1 { items[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { format!("{} items", items.len()) };
        let job = self.start_job(true, format!("Upload {}", label));
        self.send(Cmd::Upload { job, items, remote_dir: self.remote.path.clone() });
    }

    fn download(&mut self, items: Vec<Entry>) {
        if self.files {
            // No local pane: ask where to put them, starting in Downloads.
            if items.is_empty() {
                return;
            }
            if let Some(dir) = rfd::FileDialog::new().set_title("Download to…").set_directory(downloads_dir()).pick_folder() {
                self.download_to(items, dir);
            }
            return;
        }
        if self.local.path.is_empty() {
            return;
        }
        let dir = PathBuf::from(&self.local.path);
        self.download_to(items, dir);
    }

    fn download_to(&mut self, items: Vec<Entry>, dir: PathBuf) {
        if items.is_empty() {
            return;
        }
        let clash: Vec<String> = items.iter().filter(|e| dir.join(&e.name).exists()).map(|e| e.name.clone()).collect();
        if !clash.is_empty() {
            self.dialog = Some(Dialog::Replace { names: clash, place: dir.display().to_string(), then: Then::Download(items, dir) });
            return;
        }
        self.download_now(items, dir);
    }

    fn download_now(&mut self, items: Vec<Entry>, dir: PathBuf) {
        let label = if items.len() == 1 { items[0].name.clone() } else { format!("{} items", items.len()) };
        let job = self.start_job(false, format!("Download {}", label));
        self.send(Cmd::Download { job, items, local_dir: dir });
    }

    /// Fetch a remote file into a private temp folder and open it with its local app; every
    /// save is then uploaded back (see `watch_edits`).
    fn open_on_computer(&mut self, e: Entry) {
        if e.is_dir || self.conn != SConn::Ready {
            return;
        }
        if let Some(ed) = self.edits.iter().find(|x| x.remote == e.path) {
            if ed.fetch.is_none() {
                let _ = open_local(&ed.local.to_string_lossy());
            }
            return;
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&self.target.host_id, &self.target.address, sftp::parent(&e.path)).hash(&mut h);
        let dir = std::env::temp_dir().join("octerm-edit").join(format!("{:016x}", h.finish()));
        if let Err(err) = std::fs::create_dir_all(&dir) {
            self.jobs.push(JobView { id: 0, label: format!("Open {}", e.name), upload: false, done: 0, total: 0, current: String::new(), finished: Some((false, err.to_string())) });
            return;
        }
        let job = self.start_job(false, format!("Open {}", e.name));
        self.edits.push(LocalEdit { remote: e.path.clone(), remote_dir: sftp::parent(&e.path), local: dir.join(&e.name), fetch: Some(job), uploading: None, seen: None, last_check: 0.0 });
        self.send(Cmd::Download { job, items: vec![e], local_dir: dir });
    }

    /// Upload local copies that changed since they were last seen. Checks about once a second.
    fn watch_edits(&mut self, now: f64) {
        if self.conn != SConn::Ready {
            return;
        }
        let mut uploads = Vec::new();
        for (i, ed) in self.edits.iter_mut().enumerate() {
            if ed.fetch.is_some() || ed.uploading.is_some() || now - ed.last_check < 1.0 {
                continue;
            }
            ed.last_check = now;
            let m = std::fs::metadata(&ed.local).and_then(|m| m.modified()).ok();
            if m.is_some() && m != ed.seen {
                ed.seen = m;
                uploads.push(i);
            }
        }
        for i in uploads {
            let (local, dir, name) = (self.edits[i].local.clone(), self.edits[i].remote_dir.clone(), sftp::file_name(&self.edits[i].remote));
            let job = self.start_job(true, format!("Save {}", name));
            self.edits[i].uploading = Some(job);
            self.send(Cmd::Upload { job, items: vec![local], remote_dir: dir });
        }
    }

    fn handle(&mut self, remote: bool, a: PAct, ctx: &egui::Context) {
        match a {
            PAct::Open(e) => {
                if e.is_dir {
                    if remote {
                        self.list_remote(&e.path);
                    } else {
                        self.local.path = e.path.clone();
                        self.local.filter.clear();
                        self.refresh_local();
                    }
                } else if remote && binary_name(&e.name) {
                    self.open_on_computer(e);
                } else if remote {
                    self.send(Cmd::ReadText(e.path.clone()));
                } else {
                    let _ = open_local(&e.path);
                }
            }
            PAct::Up => {
                if remote {
                    let p = sftp::parent(&self.remote.path);
                    self.list_remote(&p);
                } else {
                    self.local.path = sftp::local_parent(&self.local.path);
                    self.refresh_local();
                }
            }
            PAct::Refresh => {
                if remote {
                    let p = self.remote.path.clone();
                    self.list_remote(&p);
                } else {
                    self.refresh_local();
                }
            }
            PAct::Go(p) => {
                if remote {
                    self.list_remote(&p);
                } else {
                    self.local.path = p;
                    self.refresh_local();
                }
            }
            PAct::Mkdir => self.dialog = Some(Dialog::Mkdir { remote, name: String::new() }),
            PAct::Touch => self.dialog = Some(Dialog::Touch { name: String::new() }),
            PAct::Rename(e) => self.dialog = Some(Dialog::Rename { remote, name: e.name.clone(), entry: e }),
            PAct::Delete(items) => {
                if !items.is_empty() {
                    self.dialog = Some(Dialog::Delete { remote, items });
                }
            }
            PAct::Chmod(e) => self.dialog = Some(Dialog::Chmod { bits: e.perm.unwrap_or(0o644) & 0o7777, entry: e }),
            PAct::Edit(e) => self.send(Cmd::ReadText(e.path)),
            PAct::Transfer(items) => {
                if remote {
                    self.download(items);
                } else {
                    self.upload(items.into_iter().map(|e| PathBuf::from(e.path)).collect());
                }
            }
            PAct::CopyPath(p) => ctx.copy_text(p),
            PAct::UploadPick => {
                if self.conn == SConn::Ready {
                    if let Some(files) = rfd::FileDialog::new().set_title(format!("Upload to {}", self.remote.path)).set_directory(sftp::local_home()).pick_files() {
                        self.upload(files);
                    }
                }
            }
            PAct::LocalOpen(e) => self.open_on_computer(e),
            PAct::Cut(items) => self.clip = items,
            PAct::Paste => {
                let here = self.remote.path.clone();
                let items: Vec<Entry> = std::mem::take(&mut self.clip).into_iter().filter(|e| sftp::parent(&e.path) != here && e.path != here && !here.starts_with(&format!("{}/", e.path))).collect();
                let existing = self.remote_clashes(&items.iter().map(|e| e.name.clone()).collect::<Vec<_>>());
                if existing.is_empty() {
                    for e in items {
                        self.send(Cmd::Rename(e.path.clone(), rjoin(&here, &e.name)));
                    }
                } else {
                    self.dialog = Some(Dialog::Replace { names: existing.iter().map(|e| e.name.clone()).collect(), place: here, then: Then::Paste { items, existing } });
                }
            }
            PAct::Reveal(p) => {
                let _ = open_local(&p);
            }
        }
    }
}

fn open_local(path: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer").arg(path).spawn().map(|_| ())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(path).spawn().map(|_| ())
    }
}

fn crumbs(path: &str, remote: bool) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if remote {
        v.push(("/".to_string(), "/".to_string()));
        let mut acc = String::new();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            acc = format!("{}/{}", acc, part);
            v.push((part.to_string(), acc.clone()));
        }
    } else {
        v.push(("This PC".to_string(), String::new()));
        let mut acc = PathBuf::new();
        for comp in std::path::Path::new(path).components() {
            acc.push(comp.as_os_str());
            let name = comp.as_os_str().to_string_lossy().trim_end_matches('\\').to_string();
            if name.is_empty() {
                continue;
            }
            let mut p = acc.to_string_lossy().into_owned();
            if p.len() == 2 && p.ends_with(':') {
                p.push('\\');
            }
            v.push((name, p));
        }
    }
    v
}

fn pane_focus(ui: &Ui, remote_active: &mut bool, local: Rect, remote: Rect) {
    if ui.input(|i| i.pointer.any_pressed()) {
        if ui.rect_contains_pointer(local) {
            *remote_active = false;
        } else if ui.rect_contains_pointer(remote) {
            *remote_active = true;
        }
    } else if !ui.ctx().egui_wants_keyboard_input() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F6)) {
        *remote_active = !*remote_active;
    }
}

/// One file list with its header. Returns what the user asked for.
/// `files`: the pane is the whole file manager (server only); `clip` is how many entries are cut.
#[allow(clippy::too_many_arguments)]
fn pane_ui(ui: &mut Ui, pal: &Palette, p: &mut Pane, remote: bool, ready: bool, id: &str, other_ready: bool, files: Option<(&str, usize)>, active: bool) -> Vec<PAct> {
    let mut out = Vec::new();
    let full = ui.max_rect();
    let previous_filter = p.filter.clone();
    let previous_hidden = p.hidden;
    let mut transfer = false;
    let mut delete = false;
    // Header: title + actions.
    ui.horizontal(|ui| {
        icons::show(ui, if remote { Icon::Server } else { Icon::Monitor }, 15.0, pal.accent);
        let title = match files {
            Some((t, _)) => t.to_string(),
            None => if remote { "Remote" } else { "Local" }.to_string(),
        };
        let label = ui.label(egui::RichText::new(title).font(theme::semibold(13.5)).color(pal.text));
        if files.is_none() {
            label.on_hover_text("F6 switches between Local and Remote");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let selected = ready && p.error.is_empty() && !p.sel.is_empty();
            if let Some((_, clip)) = files {
                ui.spacing_mut().item_spacing.x = 6.0;
                if w::button_sized(ui, pal, w::Kind::Primary, Some(Icon::Upload), "Upload", 28.0).on_hover_text("Choose files on this computer to upload here (or drop them on the window)").clicked() && ready {
                    out.push(PAct::UploadPick);
                }
                transfer = ui.add_enabled_ui(selected, |ui| w::button_sized(ui, pal, w::Kind::Secondary, Some(Icon::Download), "Download", 28.0))
                    .inner.on_hover_text("Save the selection on this computer").on_disabled_hover_text("Select files or folders first").clicked();
                if clip > 0 && w::button_sized(ui, pal, w::Kind::Secondary, Some(Icon::Copy), &format!("Paste {}", clip), 28.0).on_hover_text("Move the cut items into this folder").clicked() {
                    out.push(PAct::Paste);
                }
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.x = 2.0;
            } else {
                let (icon, label, tip) = if remote {
                    (Icon::Download, "Download", "Copy the selection to the local folder")
                } else {
                    (Icon::Upload, "Upload", "Copy the selection to the remote folder")
                };
                transfer = ui.add_enabled_ui(selected && other_ready, |ui| w::button_sized(ui, pal, w::Kind::Secondary, Some(icon), label, 28.0))
                    .inner.on_hover_text(tip).clicked();
            }
            delete = ui.add_enabled_ui(selected, |ui| w::small_icon(ui, pal, Icon::Trash, "Delete selection")).inner.clicked();
            if w::small_icon(ui, pal, Icon::FolderPlus, "New folder").clicked() {
                out.push(PAct::Mkdir);
            }
            if remote && w::small_icon(ui, pal, Icon::File, "New file").clicked() {
                out.push(PAct::Touch);
            }
            if w::small_icon(ui, pal, Icon::Eye, if p.hidden { "Hide dotfiles" } else { "Show dotfiles" }).clicked() {
                p.hidden = !p.hidden;
            }
            if w::small_icon(ui, pal, Icon::Refresh, "Refresh").clicked() {
                out.push(PAct::Refresh);
            }
        });
    });
    ui.add_space(6.0);
    // Path bar: up, breadcrumbs (click to edit), filter.
    ui.horizontal(|ui| {
        if w::small_icon(ui, pal, Icon::ArrowUp, "Parent folder").clicked() {
            out.push(PAct::Up);
        }
        let avail = ui.available_width() - 150.0;
        let (r, resp) = ui.allocate_exact_size(vec2(avail.max(120.0), 30.0), Sense::click());
        if let Some(edit) = p.path_edit.as_mut() {
            let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(r));
            let te = cui.add(w::field(edit).desired_width(r.width()).font(egui::FontId::monospace(12.0)));
            if !te.has_focus() && !te.lost_focus() {
                te.request_focus();
            }
            if te.lost_focus() {
                if cui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    out.push(PAct::Go(edit.clone()));
                }
                p.path_edit = None;
            }
        } else {
            ui.painter().rect(r, 8.0, pal.control, Stroke::new(1.0, pal.border), StrokeKind::Inside);
            let parts = crumbs(&p.path, remote);
            let mut x = r.left() + 10.0;
            let clip = ui.painter().with_clip_rect(r.shrink(2.0));
            // Show the tail of long paths.
            let widths: Vec<f32> = parts.iter().map(|(n, _)| ui.painter().layout_no_wrap(n.clone(), egui::FontId::proportional(12.5), pal.text).size().x + 18.0).collect();
            let total: f32 = widths.iter().sum();
            let mut start = 0;
            let mut tw = total;
            while tw > r.width() - 20.0 && start + 1 < parts.len() {
                tw -= widths[start];
                start += 1;
            }
            let mut crumb_click = None;
            for (i, (name, path)) in parts.iter().enumerate().skip(start) {
                let last = i + 1 == parts.len();
                let g = clip.layout_no_wrap(name.clone(), egui::FontId::proportional(12.5), if last { pal.text } else { pal.dim });
                let cr = Rect::from_min_size(pos2(x - 4.0, r.top() + 4.0), vec2(g.size().x + 8.0, r.height() - 8.0));
                let hov = ui.rect_contains_pointer(cr);
                if hov && !last {
                    clip.rect_filled(cr, 5.0, pal.hover);
                }
                clip.galley(pos2(x, r.center().y - g.size().y / 2.0), g.clone(), pal.text);
                if hov && resp.clicked() && !last {
                    crumb_click = Some(path.clone());
                }
                x += g.size().x + 6.0;
                if !last {
                    clip.text(pos2(x, r.center().y), Align2::LEFT_CENTER, "›", egui::FontId::proportional(12.5), pal.faint);
                    x += 12.0;
                }
            }
            if let Some(c) = crumb_click {
                out.push(PAct::Go(c));
            } else if resp.clicked() {
                p.path_edit = Some(p.path.clone());
            }
            resp.on_hover_text("Click a folder to go there, or click empty space to type a path");
        }
        w::search_field(ui, pal, &mut p.filter, "Filter", ui.available_width(), &format!("{}-filter", id));
    });
    // Resolve toolbar clicks after this frame's filter and dotfile toggle.
    let visible = p.visible_rows(previous_hidden != p.hidden || previous_filter != p.filter);
    if !p.sel.is_empty() {
        if transfer {
            out.push(PAct::Transfer(p.selected()));
        }
        if delete {
            out.push(PAct::Delete(p.selected()));
        }
    }
    ui.add_space(8.0);

    // Column header.
    let list_rect = Rect::from_min_max(ui.cursor().min, full.max);
    // Reserve room for the icon, filename and size before adding optional columns.
    let nx = list_rect.left() + 12.0;
    let name_x = nx + 26.0;
    let right = list_rect.right() - 10.0;
    let spare = right - name_x - 144.0 - 100.0;
    let show_date = spare >= 132.0;
    let show_perm = remote && spare >= 132.0 + 96.0;
    let px = right - if show_perm { 96.0 } else { 0.0 };
    let dx = px - if show_date { 132.0 } else { 0.0 };
    let size_right = dx - 12.0;
    let head = Rect::from_min_size(list_rect.min, vec2(list_rect.width(), 26.0));
    {
        let pnt = ui.painter();
        pnt.rect_filled(head, egui::CornerRadius { nw: 8, ne: 8, ..Default::default() }, pal.control);
        let f = theme::semibold(11.0);
        pnt.text(pos2(name_x, head.center().y), Align2::LEFT_CENTER, "NAME", f.clone(), pal.faint);
        pnt.text(pos2(size_right, head.center().y), Align2::RIGHT_CENTER, "SIZE", f.clone(), pal.faint);
        if show_date {
            pnt.text(pos2(dx, head.center().y), Align2::LEFT_CENTER, "MODIFIED", f.clone(), pal.faint);
        }
        if show_perm {
            pnt.text(pos2(px, head.center().y), Align2::LEFT_CENTER, "PERMISSIONS", f, pal.faint);
        }
        let border = if active && files.is_none() { pal.accent } else { pal.border };
        pnt.rect_stroke(list_rect, 8.0, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    let body = Rect::from_min_max(pos2(list_rect.left() + 1.0, head.bottom()), list_rect.max - vec2(1.0, 1.0));
    let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
    if !ready {
        return out;
    }
    if !p.error.is_empty() && !p.loading {
        bui.add_space(20.0);
        bui.vertical_centered(|ui| {
            icons::show(ui, Icon::Alert, 22.0, pal.red);
            ui.add(egui::Label::new(egui::RichText::new(&p.error).size(12.5).color(pal.dim)).wrap());
            if remote && w::button_sized(ui, pal, w::Kind::Secondary, Some(Icon::Refresh), "Retry", 28.0).clicked() {
                out.push(PAct::Refresh);
            }
        });
        return out;
    }
    if visible.is_empty() && !p.loading && !(remote && p.path.is_empty()) {
        bui.add_space(((body.height() - 56.0) * 0.5).clamp(0.0, 48.0));
        bui.vertical_centered(|ui| {
            let mut action = |message, icon, label| {
                ui.label(egui::RichText::new(message).size(12.5).color(pal.dim));
                ui.add_space(4.0);
                w::button_sized(ui, pal, w::Kind::Secondary, Some(icon), label, 28.0).clicked()
            };
            if !p.filter.is_empty() {
                if action("Nothing matches the filter", Icon::Close, "Clear filter") {
                    p.filter.clear();
                    p.anchor = None;
                }
            } else if !p.entries.is_empty() {
                if action("All files are hidden", Icon::Eye, "Show hidden files") {
                    p.hidden = true;
                    p.anchor = None;
                }
            } else if p.path.is_empty() {
                if action("No drives available", Icon::Refresh, "Refresh") {
                    out.push(PAct::Refresh);
                }
            } else if action("This folder is empty", Icon::FolderPlus, "New folder") {
                out.push(PAct::Mkdir);
            }
        });
    }
    let mods = bui.input(|i| i.modifiers);
    let rows = if visible.is_empty() { 0 } else { visible.len() + 1 };
    egui::ScrollArea::vertical().id_salt((id, "list")).auto_shrink([false, false]).show_rows(&mut bui, ROW_H, rows, |ui, range| {
        for vi in range {
            let w_ = ui.available_width();
            if vi == visible.len() {
                // Empty space below the list: clears the selection.
                let (_, resp) = ui.allocate_exact_size(vec2(w_, ROW_H), Sense::click());
                if resp.clicked() {
                    p.sel.clear();
                    p.anchor = None;
                }
                continue;
            }
            let i = visible[vi];
            let e = p.entries[i].clone();
            let (r, resp) = ui.allocate_exact_size(vec2(w_, ROW_H), Sense::click());
            let selected = p.sel.contains(&e.path);
            let h = motion::hover(ui, &resp);
            let fill = if selected { pal.selection } else { pal.hover.gamma_multiply(h) };
            ui.painter().rect_filled(r.shrink2(vec2(4.0, 1.0)), 6.0, fill);
            let icon = if e.is_dir { Icon::Folder } else { Icon::File };
            icons::paint(ui.painter(), Rect::from_center_size(pos2(nx + 8.0, r.center().y), vec2(16.0, 16.0)), icon, if e.is_dir { pal.accent } else { pal.dim });
            let mut name_w = dx - 100.0 - name_x;
            if !e.is_dir {
                let size = ui.painter().text(pos2(size_right, r.center().y), Align2::RIGHT_CENTER, w::fmt_bytes(e.size), egui::FontId::proportional(12.0), pal.dim);
                name_w = name_w.min(size.left() - 12.0 - name_x);
            }
            let mut name = e.name.clone();
            if e.is_link {
                name.push_str("  ↗");
            }
            let font = egui::FontId::proportional(13.0);
            let shown = w::elide(ui.painter(), &name, &font, name_w);
            let resp = if shown != name || !show_date || (remote && !show_perm) {
                resp.on_hover_ui(|ui| {
                    ui.label(&name);
                    if e.mtime > 0 {
                        ui.label(format!("Modified  {}", w::fmt_date(e.mtime * 1000)));
                    }
                    if remote && e.perm.is_some() {
                        ui.monospace(sftp::fmt_mode(e.perm));
                    }
                })
            } else {
                resp
            };
            ui.painter().with_clip_rect(r).text(pos2(name_x, r.center().y), Align2::LEFT_CENTER, shown, font, pal.text);
            if show_date && e.mtime > 0 {
                ui.painter().text(pos2(dx, r.center().y), Align2::LEFT_CENTER, w::fmt_date(e.mtime * 1000), egui::FontId::proportional(12.0), pal.dim);
            }
            if show_perm {
                ui.painter().text(pos2(px, r.center().y), Align2::LEFT_CENTER, sftp::fmt_mode(e.perm), egui::FontId::monospace(11.5), pal.faint);
            }
            if resp.clicked() {
                if mods.ctrl {
                    if !p.sel.remove(&e.path) {
                        p.sel.insert(e.path.clone());
                    }
                    p.anchor = Some(vi);
                } else if mods.shift && p.anchor.is_some() {
                    let a = p.anchor.unwrap_or(vi);
                    let (lo, hi) = (a.min(vi), a.max(vi));
                    p.sel.clear();
                    for k in lo..=hi {
                        if let Some(&ix) = visible.get(k) {
                            p.sel.insert(p.entries[ix].path.clone());
                        }
                    }
                } else {
                    p.sel.clear();
                    p.sel.insert(e.path.clone());
                    p.anchor = Some(vi);
                }
            }
            if resp.double_clicked() {
                out.push(PAct::Open(e.clone()));
            }
            if resp.secondary_clicked() && !selected {
                p.sel.clear();
                p.sel.insert(e.path.clone());
                p.anchor = Some(vi);
            }
            resp.context_menu(|ui| {
                ui.set_min_width(200.0);
                let items = if p.sel.contains(&e.path) { p.selected() } else { vec![e.clone()] };
                if e.is_dir && ui.button("Open").clicked() {
                    out.push(PAct::Open(e.clone()));
                    ui.close();
                }
                if remote {
                    if ui.button(format!("Download{}", if items.len() > 1 { format!(" {} items", items.len()) } else { String::new() })).clicked() {
                        out.push(PAct::Transfer(items.clone()));
                        ui.close();
                    }
                    if !e.is_dir && ui.button("Open on this computer").on_hover_text("Opens in its own app; every save uploads back").clicked() {
                        out.push(PAct::LocalOpen(e.clone()));
                        ui.close();
                    }
                    if !e.is_dir && ui.button("Edit here").clicked() {
                        out.push(PAct::Edit(e.clone()));
                        ui.close();
                    }
                    if files.is_some() && ui.button(format!("Cut{}", if items.len() > 1 { format!(" {} items", items.len()) } else { String::new() })).on_hover_text("Then open another folder and press Paste").clicked() {
                        out.push(PAct::Cut(items.clone()));
                        ui.close();
                    }
                    if ui.button("Permissions…").clicked() {
                        out.push(PAct::Chmod(e.clone()));
                        ui.close();
                    }
                } else {
                    if other_ready && ui.button(format!("Upload{}", if items.len() > 1 { format!(" {} items", items.len()) } else { String::new() })).clicked() {
                        out.push(PAct::Transfer(items.clone()));
                        ui.close();
                    }
                    if ui.button("Show in Explorer").clicked() {
                        out.push(PAct::Reveal(if e.is_dir { e.path.clone() } else { sftp::local_parent(&e.path) }));
                        ui.close();
                    }
                }
                if ui.button("Rename…").clicked() {
                    out.push(PAct::Rename(e.clone()));
                    ui.close();
                }
                if ui.button("Copy path").clicked() {
                    out.push(PAct::CopyPath(e.path.clone()));
                    ui.close();
                }
                ui.separator();
                if ui.button(egui::RichText::new("Delete").color(pal.red)).clicked() {
                    out.push(PAct::Delete(items));
                    ui.close();
                }
            });
        }
    });
    // Keyboard: Delete, Backspace (up), F2, Enter.
    if active && !ui.ctx().egui_wants_keyboard_input() && !egui::Popup::is_any_open(ui.ctx()) {
        let sel = p.selected();
        ui.input(|i| {
            if i.key_pressed(egui::Key::Delete) && !sel.is_empty() {
                out.push(PAct::Delete(sel.clone()));
            }
            if i.key_pressed(egui::Key::Backspace) {
                out.push(PAct::Up);
            }
            if i.key_pressed(egui::Key::F2) && sel.len() == 1 {
                out.push(PAct::Rename(sel[0].clone()));
            }
            if i.key_pressed(egui::Key::F5) {
                out.push(PAct::Refresh);
            }
            if i.key_pressed(egui::Key::Enter) && sel.len() == 1 {
                out.push(PAct::Open(sel[0].clone()));
            }
            if files.is_some() && i.modifiers.ctrl && i.key_pressed(egui::Key::X) && !sel.is_empty() {
                out.push(PAct::Cut(sel.clone()));
            }
            if files.is_some_and(|(_, c)| c > 0) && i.modifiers.ctrl && i.key_pressed(egui::Key::V) {
                out.push(PAct::Paste);
            }
        });
        if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::A)) {
            for &ix in visible.iter() {
                p.sel.insert(p.entries[ix].path.clone());
            }
        }
    }
    out
}

impl App {
    pub fn sftp_view(&mut self, ui: &mut Ui, idx: usize) {
        let pal = self.pal.clone();
        let ctx = ui.ctx().clone();
        let tab_id = self.tabs[idx].id;
        let mut reconnect = false;
        let mut close = false;
        let TabKind::Sftp(s) = &mut self.tabs[idx].kind else { return };
        let full = ui.max_rect();
        let ready = s.conn == SConn::Ready;

        // Files dropped on the window go to the remote folder.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() && ready {
            s.upload(dropped);
        }
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());

        let jobs_h = if s.jobs.is_empty() { 0.0 } else { (34.0 + 40.0 * s.jobs.len().min(4) as f32).min(200.0) };
        let content = Rect::from_min_max(full.min + vec2(18.0, 16.0), full.max - vec2(18.0, 16.0 + jobs_h));
        // Files opened on this computer: a strip above the transfers.
        let edits_h = if s.edits.is_empty() { 0.0 } else { 46.0 };
        let content = Rect::from_min_max(content.min, content.max - vec2(0.0, edits_h));
        let gap = 16.0;
        let (lrect, rrect) = if s.files {
            (Rect::NOTHING, content)
        } else {
            let half = (content.width() - gap) / 2.0;
            let l = Rect::from_min_size(content.min, vec2(half, content.height()));
            (l, Rect::from_min_size(pos2(l.right() + gap, content.top()), vec2(half, content.height())))
        };

        let overlay = s.dialog.is_some() || s.editor.is_some() || !self.asks.is_empty() || egui::Popup::is_any_open(&ctx)
            || self.v.confirm.is_some() || self.v.palette.is_some() || self.v.snippet_run.is_some()
            || self.sync.dialog.is_some() || self.lock.dialog.is_some() || self.v.host_editor.is_some()
            || self.v.group_editor.is_some() || self.v.ssh_import.is_some() || self.v.key_dialog.is_some()
            || self.v.key_install.is_some() || self.v.snippet_editor.is_some() || self.v.pf_editor.is_some() || self.v.log_view.is_some();
        if !s.files && !overlay {
            pane_focus(ui, &mut s.remote_active, lrect, rrect);
        }
        // Enter can dismiss a path/filter field before the list processes keys.
        let keyboard = !overlay && !ctx.egui_wants_keyboard_input() && s.local.path_edit.is_none() && s.remote.path_edit.is_none();
        let lacts = if s.files {
            Vec::new()
        } else {
            let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(lrect).layout(egui::Layout::top_down(egui::Align::Min)));
            pane_ui(&mut lui, &pal, &mut s.local, false, true, &format!("l{}", tab_id), ready, None, keyboard && !s.remote_active)
        };
        let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(rrect).layout(egui::Layout::top_down(egui::Align::Min)));
        let files_title = format!("Files on {}", s.title);
        let files = if s.files { Some((files_title.as_str(), s.clip.len())) } else { None };
        let racts = pane_ui(&mut rui, &pal, &mut s.remote, true, ready, &format!("r{}", tab_id), true, files, keyboard && (s.files || s.remote_active));
        for a in lacts {
            s.handle(false, a, &ctx);
        }
        for a in racts {
            s.handle(true, a, &ctx);
        }
        if !s.edits.is_empty() {
            let now = ctx.input(|i| i.time);
            s.watch_edits(now);
            ctx.request_repaint_after(std::time::Duration::from_millis(1000));
            let er = Rect::from_min_size(pos2(content.left(), content.bottom() + 8.0), vec2(content.width(), 34.0));
            let mut eui = ui.new_child(egui::UiBuilder::new().max_rect(er).layout(egui::Layout::left_to_right(egui::Align::Center)));
            eui.spacing_mut().item_spacing.x = 6.0;
            icons::show(&mut eui, Icon::Edit, 14.0, pal.accent);
            eui.label(egui::RichText::new("Open on this computer").font(theme::semibold(12.0)).color(pal.text));
            eui.label(egui::RichText::new("saves upload automatically").size(11.5).color(pal.faint));
            let mut stop = None;
            for (i, ed) in s.edits.iter().enumerate() {
                let name = sftp::file_name(&ed.remote);
                let (dot, tip) = if ed.fetch.is_some() {
                    (pal.amber, "Downloading…")
                } else if ed.uploading.is_some() {
                    (pal.amber, "Uploading your changes…")
                } else {
                    (pal.green, "In sync with the server")
                };
                let g = eui.painter().layout_no_wrap(name.clone(), egui::FontId::proportional(12.0), pal.text);
                let (r, resp) = eui.allocate_exact_size(vec2(g.size().x + 44.0, 24.0), Sense::click());
                let hot = motion::hover(&eui, &resp);
                eui.painter().rect(r, 12.0, motion::mix(pal.control, pal.hover, hot), Stroke::new(1.0, pal.border), StrokeKind::Inside);
                eui.painter().circle_filled(pos2(r.left() + 12.0, r.center().y), 3.5, dot);
                eui.painter().galley(pos2(r.left() + 21.0, r.center().y - g.size().y / 2.0), g, pal.text);
                let x = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(14.0, 14.0));
                let xr = eui.interact(x, egui::Id::new(("edit-x", tab_id, i)), Sense::click());
                icons::paint(eui.painter(), x.shrink(2.5), Icon::Close, motion::mix(pal.faint, pal.text, motion::hover(&eui, &xr)));
                if xr.on_hover_text("Stop syncing this file").clicked() {
                    stop = Some(i);
                } else if resp.on_hover_text(format!("{}\n{}\nClick to open it again.", tip, ed.remote)).clicked() && ed.fetch.is_none() {
                    let _ = open_local(&ed.local.to_string_lossy());
                }
            }
            if let Some(i) = stop {
                s.edits.remove(i);
            }
        }
        if s.remote.loading && ready {
            let c = pos2(rrect.right() - 22.0, rrect.top() + 82.0);
            w::paint_spinner(ui.painter(), c, 7.0, pal.accent, ui.input(|i| i.time));
            ctx.request_repaint();
        }

        // Remote pane states.
        let body = Rect::from_min_max(pos2(rrect.left(), rrect.top() + 110.0), rrect.max);
        match s.conn.clone() {
            SConn::Connecting(st) => {
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(body.shrink(30.0)).layout(egui::Layout::top_down(egui::Align::Center)));
                cui.add_space(40.0);
                w::spinner(&mut cui, &pal, 22.0);
                cui.add_space(10.0);
                let font = theme::semibold(14.0);
                let shown = w::elide(cui.painter(), &format!("Connecting to {}", s.title), &font, cui.available_width());
                cui.label(egui::RichText::new(shown).font(font).color(pal.text));
                cui.label(egui::RichText::new(st).size(12.5).color(pal.dim));
            }
            SConn::Failed(_) | SConn::Closed => {
                let msg = if let SConn::Failed(e2) = &s.conn { e2.clone() } else { "The SFTP session ended.".to_string() };
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(body.shrink(30.0)).layout(egui::Layout::top_down(egui::Align::Center)));
                cui.add_space(40.0);
                icons::show(&mut cui, Icon::Alert, 24.0, pal.red);
                cui.add_space(6.0);
                cui.label(egui::RichText::new("Not connected").font(theme::semibold(14.0)).color(pal.text));
                cui.add(egui::Label::new(egui::RichText::new(msg).size(12.5).color(pal.dim)).wrap());
                cui.add_space(10.0);
                cui.horizontal(|ui| {
                    if w::primary(ui, &pal, Some(Icon::Refresh), "Reconnect").clicked() {
                        reconnect = true;
                    }
                    if w::ghost(ui, &pal, None, "Close tab").clicked() {
                        close = true;
                    }
                });
            }
            _ => {}
        }
        if hovering_files && ready {
            let p = ui.painter();
            p.rect(rrect.expand(4.0), 12.0, pal.accent.gamma_multiply(0.08), Stroke::new(1.5, pal.accent), StrokeKind::Inside);
            p.text(rrect.center(), Align2::CENTER_CENTER, format!("Drop to upload to {}", s.remote.path), theme::semibold(14.0), pal.accent);
        }

        // Transfers.
        if !s.jobs.is_empty() {
            let jr = Rect::from_min_max(pos2(full.left() + 18.0, full.bottom() - jobs_h - 8.0), pos2(full.right() - 18.0, full.bottom() - 12.0));
            ui.painter().rect(jr, 10.0, pal.elevated, Stroke::new(1.0, pal.border), StrokeKind::Inside);
            let mut jui = ui.new_child(egui::UiBuilder::new().max_rect(jr.shrink2(vec2(14.0, 8.0))).layout(egui::Layout::top_down(egui::Align::Min)));
            let mut cancel = None;
            let mut clear = false;
            jui.horizontal(|ui| {
                ui.label(egui::RichText::new("Transfers").font(theme::semibold(12.5)).color(pal.text));
                let active = s.jobs.iter().filter(|j| j.finished.is_none()).count();
                if active > 0 {
                    w::count_badge(ui, &pal, active);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::link(ui, &pal, "Clear finished").clicked() {
                        clear = true;
                    }
                });
            });
            egui::ScrollArea::vertical().id_salt(("jobs", tab_id)).show(&mut jui, |ui| {
                for j in s.jobs.iter().rev() {
                    ui.horizontal(|ui| {
                        ui.set_min_height(34.0);
                        icons::show(ui, if j.upload { Icon::Upload } else { Icon::Download }, 14.0, pal.dim);
                        ui.label(egui::RichText::new(&j.label).size(12.5).color(pal.text));
                        let frac = if j.total > 0 { j.done as f32 / j.total as f32 } else { 0.0 };
                        match &j.finished {
                            None => {
                                w::progress(ui, &pal, frac, 160.0);
                                ui.label(egui::RichText::new(format!("{} / {}", w::fmt_bytes(j.done), w::fmt_bytes(j.total))).size(11.5).color(pal.dim));
                                if !j.current.is_empty() {
                                    ui.label(egui::RichText::new(&j.current).size(11.5).color(pal.faint));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if w::small_icon(ui, &pal, Icon::Close, "Cancel").clicked() {
                                        cancel = Some(j.id);
                                    }
                                });
                            }
                            Some((ok, msg)) => {
                                ui.label(egui::RichText::new(msg).size(11.5).color(if *ok { pal.green } else { pal.red }));
                            }
                        }
                    });
                }
            });
            if let Some(c) = cancel {
                s.send(Cmd::Cancel(c));
            }
            if clear {
                s.jobs.retain(|j| j.finished.is_none());
            }
        }

        // Dialogs.
        let mut dialog_done = false;
        let mut next_dialog: Option<Dialog> = None;
        let remote_path = s.remote.path.clone();
        let local_path = s.local.path.clone();
        if let Some(d) = s.dialog.as_mut() {
            let (title, sub) = match d {
                Dialog::Mkdir { .. } => ("New folder", ""),
                Dialog::Touch { .. } => ("New file", ""),
                Dialog::Rename { .. } => ("Rename", ""),
                Dialog::Chmod { .. } => ("Permissions", ""),
                Dialog::Delete { .. } => ("Delete", "This cannot be undone."),
                Dialog::Replace { .. } => ("Replace existing files?", "This cannot be undone."),
            };
            let mut submit = false;
            let (_, backdrop) = w::modal(&ctx, &pal, "sftp-dialog", 420.0, |ui| {
                if w::dialog_header(ui, &pal, title, sub) {
                    dialog_done = true;
                }
                ui.add_space(10.0);
                match d {
                    Dialog::Mkdir { name, .. } | Dialog::Touch { name } | Dialog::Rename { name, .. } => {
                        let te = ui.add(w::field(name).desired_width(f32::INFINITY));
                        if !te.has_focus() && !te.lost_focus() {
                            te.request_focus();
                        }
                        if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                    }
                    Dialog::Chmod { entry, bits } => {
                        ui.label(egui::RichText::new(&entry.name).color(pal.dim));
                        ui.add_space(6.0);
                        egui::Grid::new("chmod").spacing(vec2(18.0, 8.0)).show(ui, |ui| {
                            ui.label("");
                            for h in ["Read", "Write", "Execute"] {
                                ui.label(egui::RichText::new(h).size(12.0).color(pal.dim));
                            }
                            ui.end_row();
                            for (who, shift) in [("Owner", 6), ("Group", 3), ("Others", 0)] {
                                ui.label(who);
                                for b in [4u32, 2, 1] {
                                    let mask = b << shift;
                                    let mut on = *bits & mask != 0;
                                    if ui.checkbox(&mut on, "").changed() {
                                        if on {
                                            *bits |= mask;
                                        } else {
                                            *bits &= !mask;
                                        }
                                    }
                                }
                                ui.end_row();
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(format!("Octal {:03o}  ·  {}", *bits & 0o777, &sftp::fmt_mode(Some(*bits))[1..])).font(egui::FontId::monospace(12.0)).color(pal.dim));
                    }
                    Dialog::Delete { items, remote } => {
                        let names: Vec<String> = items.iter().take(6).map(|e| e.name.clone()).collect();
                        ui.label(egui::RichText::new(format!(
                            "Delete {} from {}?",
                            if items.len() == 1 { format!("\"{}\"", names[0]) } else { format!("{} items", items.len()) },
                            if *remote { "the server" } else { "this computer" }
                        )).color(pal.text));
                        if items.iter().any(|e| e.is_dir) {
                            ui.label(egui::RichText::new("Folders are deleted with everything inside them.").size(12.5).color(pal.dim));
                        }
                    }
                    Dialog::Replace { names, place, .. } => {
                        let list = names.iter().take(5).map(|n| format!("\"{}\"", n)).collect::<Vec<_>>().join(", ");
                        let more = if names.len() > 5 { format!(" and {} more", names.len() - 5) } else { String::new() };
                        ui.add(egui::Label::new(egui::RichText::new(format!("{}{} already {} in {}.", list, more, if names.len() == 1 { "exists" } else { "exist" }, place)).color(pal.text)).wrap());
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new("Replacing overwrites them. A folder that is replaced loses what was in it.").size(12.5).color(pal.dim));
                    }
                }
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let is_delete = matches!(d, Dialog::Delete { .. });
                    let ok = if is_delete {
                        w::danger(ui, &pal, Some(Icon::Trash), "Delete")
                    } else if matches!(d, Dialog::Replace { .. }) {
                        w::danger(ui, &pal, None, "Replace")
                    } else { w::primary(ui, &pal, None, if matches!(d, Dialog::Chmod { .. }) { "Apply" } else { "Save" }) };
                    if ok.clicked() {
                        submit = true;
                    }
                    if w::ghost(ui, &pal, None, "Cancel").clicked() {
                        dialog_done = true;
                    }
                });
            });
            if backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                dialog_done = true;
            }
            if submit {
                dialog_done = true;
                let d = s.dialog.take();
                match d {
                    Some(Dialog::Mkdir { remote: true, name }) if !name.trim().is_empty() => s.send(Cmd::Mkdir(rjoin(&remote_path, name.trim()))),
                    Some(Dialog::Mkdir { remote: false, name }) if !name.trim().is_empty() => {
                        let p = std::path::Path::new(&local_path).join(name.trim());
                        if let Err(e) = std::fs::create_dir_all(&p) {
                            self.acts.push(crate::app::Act::Toast(e.to_string(), ToastKind::Error));
                        }
                        s.refresh_local();
                    }
                    Some(Dialog::Touch { name }) if !name.trim().is_empty() => s.send(Cmd::Touch(rjoin(&remote_path, name.trim()))),
                    Some(Dialog::Rename { remote: true, entry, name }) if !name.trim().is_empty() && name != entry.name => {
                        let n = name.trim();
                        let to = if n.starts_with('/') { n.to_string() } else { rjoin(&sftp::parent(&entry.path), n) };
                        let existing: Vec<Entry> = if sftp::parent(&to) == remote_path { s.remote_clashes(&[sftp::file_name(&to).to_string()]) } else { Vec::new() };
                        if existing.is_empty() {
                            s.send(Cmd::Rename(entry.path.clone(), to))
                        } else {
                            next_dialog = Some(Dialog::Replace { names: vec![sftp::file_name(&to).to_string()], place: remote_path.clone(), then: Then::Rename { remote: true, entry, to, existing } });
                        }
                    }
                    Some(Dialog::Rename { remote: false, entry, name }) if !name.trim().is_empty() && name != entry.name => {
                        let to = std::path::Path::new(&entry.path).with_file_name(name.trim());
                        if to.exists() {
                            next_dialog = Some(Dialog::Replace { names: vec![name.trim().to_string()], place: local_path.clone(), then: Then::Rename { remote: false, entry, to: to.display().to_string(), existing: Vec::new() } });
                        } else {
                            if let Err(e) = std::fs::rename(&entry.path, to) {
                                self.acts.push(crate::app::Act::Toast(e.to_string(), ToastKind::Error));
                            }
                            s.refresh_local();
                        }
                    }
                    Some(Dialog::Replace { then, .. }) => match then {
                        Then::Upload(items) => s.upload_now(items),
                        Then::Download(items, dir) => s.download_now(items, dir),
                        Then::Rename { remote: true, entry, to, existing } => {
                            s.send(Cmd::Delete(existing));
                            s.send(Cmd::Rename(entry.path.clone(), to));
                        }
                        Then::Rename { remote: false, entry, to, .. } => {
                            let target = std::path::Path::new(&to);
                            if target.is_dir() {
                                let _ = std::fs::remove_dir_all(target);
                            }
                            if let Err(e) = std::fs::rename(&entry.path, target) {
                                self.acts.push(crate::app::Act::Toast(e.to_string(), ToastKind::Error));
                            }
                            s.refresh_local();
                        }
                        Then::Paste { items, existing } => {
                            s.send(Cmd::Delete(existing));
                            for e in items {
                                s.send(Cmd::Rename(e.path.clone(), rjoin(&remote_path, &e.name)));
                            }
                        }
                    },
                    Some(Dialog::Chmod { entry, bits }) => s.send(Cmd::Chmod(entry.path, bits)),
                    Some(Dialog::Delete { remote: true, items }) => {
                        s.remote.sel.clear();
                        s.send(Cmd::Delete(items));
                    }
                    Some(Dialog::Delete { remote: false, items }) => {
                        let mut errs = Vec::new();
                        for e in items.iter() {
                            let r = if e.is_dir { std::fs::remove_dir_all(&e.path) } else { std::fs::remove_file(&e.path) };
                            if let Err(x) = r {
                                errs.push(format!("{}: {}", e.name, x));
                            }
                        }
                        if !errs.is_empty() {
                            self.acts.push(crate::app::Act::Toast(errs.join("; "), ToastKind::Error));
                        }
                        s.refresh_local();
                    }
                    _ => {}
                }
            }
        }
        if dialog_done {
            s.dialog = next_dialog;
        }

        // Editor.
        let mut close_editor = false;
        let mut discard = false;
        if let Some(ed) = s.editor.as_mut() {
            let changed = ed.text != ed.original;
            let mut save = false;
            let (_, _) = w::modal(&ctx, &pal, "sftp-editor", (full.width() - 120.0).clamp(500.0, 1000.0), |ui| {
                ui.horizontal(|ui| {
                    icons::show(ui, Icon::File, 16.0, pal.accent);
                    ui.label(egui::RichText::new(sftp::file_name(&ed.path)).font(theme::semibold(15.0)).color(pal.text));
                    if changed {
                        w::badge(ui, "edited", pal.amber, pal.amber.gamma_multiply(0.12), None, Some(pal.amber));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::small_icon(ui, &pal, Icon::Close, "Close").clicked() {
                            close_editor = true;
                        }
                        use crate::syntax::Lang::*;
                        let langs: Vec<(crate::syntax::Lang, String)> = [Plain, Shell, Python, Js, Json, Yaml, Ini, Toml, Env, Nginx, Docker, Sql, Rust, Go, C, Php, Ruby, Lua, Markup, Css, Markdown].into_iter().map(|l| (l, l.label().to_string())).collect();
                        w::select(ui, "editor-lang", &mut ed.lang, &langs, 190.0);
                    });
                });
                ui.label(egui::RichText::new(&ed.path).size(11.5).color(pal.faint));
                ui.add_space(8.0);
                let h = (full.height() - 260.0).max(240.0);
                egui::Frame::new().fill(pal.control).stroke(Stroke::new(1.0, pal.border)).corner_radius(8.0).inner_margin(8).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(h).show(ui, |ui| {
                        let (lang, hl) = (ed.lang, &mut ed.hl);
                        let colors = crate::syntax::Colors::for_theme(pal.dark, pal.text);
                        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                            use std::hash::{Hash, Hasher};
                            let text = buf.as_str();
                            let mut hs = std::collections::hash_map::DefaultHasher::new();
                            (text, lang, pal.dark).hash(&mut hs);
                            let key = hs.finish();
                            if hl.as_ref().map(|(k, _)| *k) != Some(key) {
                                *hl = Some((key, crate::syntax::highlight(text, lang, egui::FontId::monospace(13.0), &colors)));
                            }
                            let mut job = hl.as_ref().map(|(_, j)| j.clone()).unwrap_or_default();
                            job.wrap.max_width = wrap;
                            ui.fonts_mut(|f| f.layout_job(job))
                        };
                        ui.add(egui::TextEdit::multiline(&mut ed.text).code_editor().frame(egui::Frame::NONE).desired_width(f32::INFINITY).desired_rows((h / 18.0) as usize).layouter(&mut layouter));
                    });
                });
                ui.add_space(12.0);
                if ed.text == ed.original {
                    ed.asking = false;
                }
                if ed.saving {
                    ui.label("Saving…");
                } else if ed.asking {
                    ui.horizontal(|ui| {
                        icons::show(ui, Icon::Alert, 15.0, pal.amber);
                        ui.label(egui::RichText::new("Discard your changes? They are not saved on the server.").size(13.0).color(pal.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if w::danger(ui, &pal, None, "Discard changes").clicked() {
                                discard = true;
                            }
                            if w::ghost(ui, &pal, None, "Keep editing").clicked() {
                                ed.asking = false;
                            }
                        });
                    });
                } else {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ready {
                            save = w::primary(ui, &pal, Some(Icon::Check), "Save to server").clicked() || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S));
                        } else if matches!(s.conn, SConn::Connecting(_)) {
                            ui.label("Connecting…");
                        } else {
                            reconnect = w::primary(ui, &pal, Some(Icon::Refresh), "Reconnect").clicked();
                        }
                        if w::ghost(ui, &pal, None, if ed.text != ed.original { "Discard" } else { "Close" }).clicked() {
                            close_editor = true;
                        }
                        if ready {
                            ui.label(egui::RichText::new("Ctrl+S saves").size(11.5).color(pal.faint));
                        }
                    });
                }
            });
            // Closing with unsaved changes asks first.
            if close_editor && !discard && ed.guard_close() {
                close_editor = false;
            }
            if save && !ed.asking && s.worker.is_some() {
                if let Some(cmd) = ed.begin_save() {
                    s.send(cmd);
                }
            }
        }
        if close_editor || discard {
            s.editor = None;
        }
        if reconnect {
            self.acts.push(crate::app::Act::Reconnect(tab_id));
        }
        if close {
            self.request_close(tab_id);
        }
    }
}

#[test]
fn remote_listing_failure_preserves_only_valid_views() {
    let mut p = Pane::default();
    let mut notes = Vec::new();
    p.listing_failed("/home".into(), "denied".into(), false, &mut notes);
    assert_eq!(p.path, "/home");
    assert!(p.error.contains("denied") && notes.is_empty());
    p.error.clear();
    p.sel.insert("/home/file".into());
    p.anchor = Some(0);
    p.loading = true;
    p.listing_failed("/home".into(), "busy".into(), true, &mut notes);
    assert!(p.loading && p.error.is_empty() && !p.sel.is_empty());
    p.listing_failed("/private".into(), "denied".into(), false, &mut notes);
    assert_eq!(p.path, "/home");
    assert!(!p.loading && p.error.is_empty() && !p.sel.is_empty());
    assert_eq!(notes.len(), 2);
    p.listing_failed("/home".into(), "unavailable".into(), false, &mut notes);
    assert!(p.error.contains("unavailable") && p.sel.is_empty() && p.anchor.is_none());
}

#[test]
fn sftp_focus_stays_on_clicked_pane_until_switched() {
    use egui::{Event, Key, Modifiers, PointerButton, RawInput};
    let ctx = egui::Context::default();
    let left = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 200.0));
    let right = left.translate(vec2(220.0, 0.0));
    let mut remote = true;
    let mut frame = |events| {
        let mut output = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| pane_focus(ui, &mut remote, left, right));
        output.textures_delta.clear();
        remote
    };
    let click = |pressed| Event::PointerButton { pos: left.center(), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(vec![]);
    assert!(!frame(vec![Event::PointerMoved(left.center()), click(true)]));
    assert!(!frame(vec![click(false), Event::PointerMoved(right.center())]));
    assert!(frame(vec![Event::Key { key: Key::F6, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]));
}

#[test]
fn file_selection_tracks_filter_and_dotfiles() {
    let mut p = Pane::default();
    for name in [".env", "main.rs", "notes.txt"] {
        p.entries.push(Entry { name: name.into(), path: format!("/{}", name), is_dir: false, is_link: false, size: 0, perm: None, mtime: 0 });
        p.sel.insert(format!("/{}", name));
    }
    p.anchor = Some(2);
    assert_eq!(p.visible_rows(true), [1, 2]);
    assert_eq!(p.selected().len(), 2);
    assert!(p.anchor.is_none());
    p.anchor = Some(1);
    p.filter = "NOTES".into();
    assert_eq!(p.visible_rows(true), [2]);
    assert!(p.anchor.is_none());
    assert_eq!(p.sel, HashSet::from(["/notes.txt".to_string()]));
    p.filter = "missing".into();
    assert!(p.visible_rows(true).is_empty());
    p.filter.clear();
    p.hidden = true;
    assert_eq!(p.visible_rows(true), [0, 1, 2]);
    assert!(p.selected().is_empty());
}

#[test]
fn editor_saves_only_confirmed_text_and_retries_failures() {
    let mut ed = Editor {
        path: "/notes".into(), original: "old".into(), text: "draft".into(),
        lang: crate::syntax::Lang::Plain, hl: None, asking: false, saving: false,
    };
    assert!(ed.begin_save().is_some());
    assert!(ed.begin_save().is_none());
    assert!(ed.guard_close() && !ed.asking);
    ed.finish_save(Err("Connection interrupted".into()));
    assert_eq!((&*ed.original, &*ed.text), ("old", "draft"));
    assert!(ed.guard_close() && ed.asking);
    let Some(Cmd::WriteText(_, snapshot)) = ed.begin_save() else { panic!("retry failed") };
    ed.text.push('!');
    ed.finish_save(Ok(snapshot));
    assert_eq!((&*ed.original, &*ed.text), ("draft", "draft!"));
    assert!(ed.guard_close());
    let Some(Cmd::WriteText(_, snapshot)) = ed.begin_save() else { panic!("save failed") };
    ed.finish_save(Ok(snapshot));
    assert!(!ed.guard_close());
}
