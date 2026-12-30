//! Checking and downloading never launch the installer. Only the toast button does.
use std::sync::mpsc;
use std::time::Duration;

use crate::app::App;
use crate::icons::Icon;
use crate::model::Settings;
use crate::theme::{self, Palette};
use crate::update::{self, Package, Release};
use crate::widgets::{self as w, ToastKind};

enum Message {
    Checked(Result<Option<Release>, String>),
    Progress(u64, u64),
    Downloaded(Result<Package, String>),
    Opened(Result<(), String>),
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Checking { manual: bool },
    Downloading { version: String, fraction: f32 },
    Ready { version: String, package: Option<Package> },
    Opening,
}

#[derive(Default)]
pub struct Updates {
    phase: Phase,
    rx: Option<mpsc::Receiver<Message>>,
    next_check: f64,
    requested: bool,
    dismissed: bool,
}

impl Updates {
    pub fn demo(&mut self, dialog: &str, settings: &mut Settings) {
        self.phase = match dialog {
            "update-download" => Phase::Downloading { version: "0.3.0".into(), fraction: 0.61 },
            "update-ready" => Phase::Ready { version: "0.3.0".into(), package: None },
            _ => return,
        };
        settings.auto_update = true;
    }

    pub fn settings(&mut self, ui: &mut egui::Ui, pal: &Palette, settings: &mut Settings) {
        ui.horizontal_wrapped(|ui| {
            if w::switch(ui, pal, &mut settings.auto_update, "Automatically check and download").changed() && settings.auto_update {
                self.next_check = 0.0;
            }
            ui.label("Automatically check and download");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = match self.phase {
                    Phase::Idle => "Check now",
                    Phase::Checking { .. } => "Checking…",
                    Phase::Downloading { .. } => "Downloading…",
                    Phase::Ready { .. } => "Show update",
                    Phase::Opening => "Opening…",
                };
                let enabled = matches!(self.phase, Phase::Idle | Phase::Ready { .. });
                if ui.add_enabled_ui(enabled, |ui| w::secondary(ui, pal, None, label)).inner.clicked() {
                    self.dismissed = false;
                    self.requested = matches!(self.phase, Phase::Idle);
                }
            });
        });
    }

    fn spawn(&mut self, ctx: &egui::Context, phase: Phase, task: impl FnOnce(&dyn Fn(Message)) + Send + 'static) {
        self.phase = phase;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || task(&|m| {
            let _ = tx.send(m);
            ctx.request_repaint();
        }));
    }

    fn due(&self, auto: bool, now: f64) -> bool {
        matches!(self.phase, Phase::Idle) && (self.requested || (auto && now >= self.next_check))
    }

    fn tick(&mut self, ctx: &egui::Context, auto: bool) -> Option<(String, ToastKind)> {
        let now = ctx.input(|i| i.time);
        if self.due(auto, now) {
            self.next_check = now + 24.0 * 3600.0;
            self.dismissed = false;
            let manual = std::mem::take(&mut self.requested);
            self.spawn(ctx, Phase::Checking { manual }, |send| send(Message::Checked(update::check())));
        }
        if auto && self.next_check > now {
            ctx.request_repaint_after(Duration::from_secs_f64(self.next_check - now));
        }
        while let Some(rx) = &self.rx {
            let msg = match rx.try_recv() {
                Ok(m) => m,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.rx = None;
                    self.phase = Phase::Idle;
                    return Some(("Update interrupted.".into(), ToastKind::Error));
                }
            };
            if let Message::Progress(done, total) = msg {
                if let Phase::Downloading { fraction, .. } = &mut self.phase {
                    *fraction = done as f32 / total.max(1) as f32;
                }
                continue;
            }
            self.rx = None;
            let previous = std::mem::take(&mut self.phase);
            match msg {
                Message::Checked(Ok(Some(release))) if auto => {
                    let phase = Phase::Downloading { version: release.version.clone(), fraction: 0.0 };
                    self.spawn(ctx, phase, move |send| {
                        send(Message::Downloaded(update::download(&release, |n, total| send(Message::Progress(n, total)))));
                    });
                }
                Message::Checked(Ok(Some(r))) => return Some((format!("Octerm {} is available.", r.version), ToastKind::Info)),
                Message::Checked(Ok(None)) if matches!(previous, Phase::Checking { manual: true }) =>
                    return Some(("Octerm is up to date.".into(), ToastKind::Success)),
                Message::Downloaded(Ok(package)) => {
                    if let Phase::Downloading { version, .. } = previous {
                        self.phase = Phase::Ready { version, package: Some(package) };
                    }
                }
                Message::Checked(Err(e)) | Message::Downloaded(Err(e)) | Message::Opened(Err(e)) =>
                    return Some((format!("Update failed: {e}"), ToastKind::Error)),
                _ => {}
            }
        }
        None
    }
}

impl App {
    /// Reserve the bottom of the toast stack for progress and the explicit install action.
    pub fn update_toast(&mut self, ctx: &egui::Context) -> f32 {
        let overlay = ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("overlay-open"))).unwrap_or(false);
        if self.lock.shown || overlay || self.v.palette.is_some() || egui::Popup::is_any_open(ctx) {
            return 0.0;
        }
        if !self.demo {
            if let Some((text, kind)) = self.updates.tick(ctx, self.db.settings.auto_update) {
                self.toast(text, kind);
            }
        }
        let (title, progress) = match &self.updates.phase {
            Phase::Downloading { version, fraction } => (format!("Downloading Octerm {version}  ·  {:.0}%", fraction * 100.0), Some(*fraction)),
            Phase::Ready { version, .. } if !self.updates.dismissed => (format!("Octerm {version} is ready"), None),
            _ => return 0.0,
        };
        let pal = &self.pal;
        let mut open = false;
        let toast = egui::Area::new(egui::Id::new("update-toast")).order(egui::Order::Foreground)
            .movable(false).anchor(egui::Align2::RIGHT_BOTTOM, [-20.0, -20.0]).show(ctx, |ui| {
                egui::Frame::new().fill(pal.elevated).stroke(egui::Stroke::new(1.0, pal.border_hi))
                    .corner_radius(10.0).inner_margin(12).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            crate::icons::show(ui, if progress.is_some() { Icon::Download } else { Icon::Check }, 16.0, pal.accent);
                            ui.label(egui::RichText::new(title).font(theme::semibold(13.0)).color(pal.text));
                            if progress.is_none() {
                                open = w::primary(ui, pal, None, update::install_label()).clicked();
                                self.updates.dismissed = w::small_icon(ui, pal, Icon::Close, "Dismiss").clicked();
                            }
                        });
                        if let Some(f) = progress {
                            w::progress(ui, pal, f, 268.0);
                        }
                    });
            });
        if open && !self.demo {
            if let Phase::Ready { package: Some(package), .. } = &self.updates.phase {
                let package = package.clone();
                self.updates.spawn(ctx, Phase::Opening, move |send| send(Message::Opened(update::install(&package))));
            }
        }
        toast.response.rect.height() + 8.0
    }
}

#[test]
fn manual_update_check_only_notifies_about_new_version() {
    let (tx, rx) = mpsc::channel();
    let mut updates = Updates { phase: Phase::Checking { manual: true }, rx: Some(rx), ..Default::default() };
    let mut release = Release::default();
    release.version = "9.0.0".into();
    tx.send(Message::Checked(Ok(Some(release)))).unwrap();
    let notification = updates.tick(&egui::Context::default(), false);
    assert!(matches!(notification, Some((text, ToastKind::Info)) if text.contains("9.0.0")));
    assert!(matches!(updates.phase, Phase::Idle));
    assert!(updates.rx.is_none());
}

#[test]
fn automatic_updates_are_opt_in_and_never_open_on_a_timer() {
    let mut settings = Settings::default();
    let mut updates = Updates::default();
    assert!(!updates.due(settings.auto_update, 1.0));
    updates.requested = true;
    assert!(updates.due(false, 1.0));
    updates.requested = false;
    updates.next_check = 120.0;
    assert!(!updates.due(true, 119.0));
    assert!(updates.due(true, 120.0));
    for dialog in ["update-download", "update-ready"] {
        updates.demo(dialog, &mut settings);
        assert!(!updates.due(true, 121.0));
        assert!(updates.tick(&egui::Context::default(), true).is_none());
        assert!(updates.rx.is_none());
    }
}
