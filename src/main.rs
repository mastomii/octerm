//! Octerm: an SSH client for the desktop. Hosts, keys, terminal sessions, SFTP and port
//! forwarding, kept in one local vault.
//!
//! `octerm --screenshot out.png [--page hosts|keys|forwards|snippets|known|history|settings[-terminal|-ssh|-data|-about]|group|list]
//! [--tab term|sftp|files] [--dialog host|newhost|palette|key|hostkey|changed|password|forward|snippet|import|find|snippets] [--light]`
//! renders sample data off-screen and writes a PNG (used to check the interface).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(deprecated)]

mod access;
mod app;
mod brand;
#[cfg(test)]
mod e2e;
mod conn;
mod demo;
mod dialogs;
mod fontscan;
mod forward;
mod hosts;
mod icons;
mod keys;
mod lock;
mod lockview;
mod model;
mod motion;
mod osicon;
mod pages;
mod scheme;
mod settings;
mod sftp;
mod sftpview;
mod shell;
mod sshconfig;
mod store;
mod term;
mod termview;
mod theme;
mod vault;
mod syntax;
mod sync;
mod syncview;
mod update;
mod updateview;
mod widgets;

use app::{App, Launch};

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        App::logic(self, ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame_ui(ui);
        widgets::pointer_hand(ui.ctx());
        self.run_acts();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.forwards.stop_all();
        for (_, a) in std::mem::take(&mut self.fwd_access) {
            crate::access::end(&mut self.db, &a);
            self.dirty = true;
        }
        let ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        for id in ids {
            self.close_tab(id);
        }
        if self.dirty {
            self.save_now();
        }
    }
}

fn icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let dec = png::Decoder::new(std::io::Cursor::new(&bytes[..]));
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba {
        return None;
    }
    buf.truncate(info.buffer_size());
    Some(egui::IconData { rgba: buf, width: info.width, height: info.height })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut launch = Launch::default();
    let mut i = 1;
    while i < args.len() {
        let next = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--export-brand" => {
                // Write the app icons (png, ico, icns) into the given folder from the vector artwork.
                match brand::export(std::path::Path::new(&next)) {
                    Ok(()) => std::process::exit(0),
                    Err(e) => {
                        eprintln!("{}", e);
                        std::process::exit(1);
                    }
                }
            }
            "--screenshot" => {
                launch.shot = Some(next);
                i += 1;
            }
            "--page" => {
                launch.page = next;
                i += 1;
            }
            "--tab" => {
                launch.tab = next;
                i += 1;
            }
            "--dialog" => {
                launch.dialog = next;
                i += 1;
            }
            "--light" => launch.light = true,
            _ => {}
        }
        i += 1;
    }
    let shot_mode = launch.shot.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Octerm")
        .with_app_id("octerm")
        .with_inner_size([1360.0, 840.0])
        .with_min_inner_size([980.0, 600.0])
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(true);
    if let Some(ic) = icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(ic));
    }
    if shot_mode {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    // Open in the middle of the screen the window appears on.
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    let result = eframe::run_native("Octerm", options, Box::new(move |cc| Ok(Box::new(App::new(cc, launch)) as Box<dyn eframe::App>)));
    if let Err(e) = result {
        eprintln!("Octerm could not start: {e}");
        std::process::exit(1);
    }
}
