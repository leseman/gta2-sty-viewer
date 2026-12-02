//! Standalone GTA2 STY viewer.
//!
//! This is the application scaffold. The STY parser and the font/glyph views
//! are added in phase 1.

use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let path = std::env::args().nth(1).map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 800.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "GTA2 STY Viewer",
        options,
        Box::new(move |_cc| Ok(Box::new(App::new(path)))),
    )
}

struct App {
    path: Option<PathBuf>,
}

impl App {
    fn new(path: Option<PathBuf>) -> Self {
        Self { path }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("GTA2 STY Viewer");
            ui.add_space(8.0);
            ui.label("Standalone viewer for GTA2 .sty files, including the frontend fstyle.sty.");
            ui.add_space(16.0);

            match &self.path {
                Some(path) => {
                    ui.label("Requested file:");
                    ui.monospace(path.display().to_string());
                }
                None => {
                    ui.label("No file given. Pass a path on the command line:");
                    ui.monospace("cargo run --release -- \"/path/to/GTA2/data/fstyle.sty\"");
                }
            }

            ui.add_space(16.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label("Phase 1 scaffold: STY parsing and glyph views are next.");
        });
    }
}
