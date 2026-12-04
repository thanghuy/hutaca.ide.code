#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Hutaca IDE: a small, fast IDE for running and debugging web (Angular,
//! React) and C# projects.
//!
//! `hutaca [folder]` opens the folder (or the last one).

mod app;
mod editor;
mod gallery;
mod icons;
mod termview;
mod theme;
mod ui;
mod widgets;

use std::path::PathBuf;

use app::HutacaApp;

impl eframe::App for HutacaApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_state(storage);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG_EDITOR.to_normalized_gamma_f32()
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("hutaca {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Usage: hutaca [FOLDER [FILE[:LINE]]...]\n       hutaca --design-system\n\nOpens FOLDER (or the last folder) in Hutaca IDE, and FILEs in it.\n--design-system shows the colors, icons and components the IDE is made of."
        );
        return Ok(());
    }
    // HUTACA_WINDOW_SIZE=1440x900: a fixed first size, for screenshots.
    let size = std::env::var("HUTACA_WINDOW_SIZE").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])
    });
    if args.iter().any(|a| a == "--design-system") {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Hutaca Design System")
                .with_inner_size(size.unwrap_or([1280.0, 900.0])),
            ..Default::default()
        };
        return eframe::run_native(
            "Hutaca Design System",
            options,
            Box::new(|cc| Ok(Box::new(gallery::Gallery::new(cc)))),
        );
    }
    let mut positional = args.iter().filter(|a| !a.starts_with('-')).cloned();
    let folder = positional.next().map(PathBuf::from);
    let files: Vec<String> = positional.collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hutaca IDE")
            .with_inner_size(size.unwrap_or([1440.0, 900.0]))
            .with_min_inner_size([760.0, 480.0])
            .with_icon(std::sync::Arc::new(egui::IconData {
                rgba: include_bytes!("../assets/icon-128.rgba").to_vec(),
                width: 128,
                height: 128,
            })),
        ..Default::default()
    };
    eframe::run_native("Hutaca IDE", options, Box::new(move |cc| Ok(Box::new(HutacaApp::new(cc, folder, files)))))
}
