#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod drives;
mod model;
mod scanner;
mod shell;
mod theme;
mod treemap;

use egui::ViewportBuilder;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("KIVO")
            .with_inner_size([1120.0, 700.0])
            .with_min_inner_size([820.0, 520.0]),
        ..Default::default()
    };

    eframe::run_native(
        "KIVO",
        options,
        Box::new(|cc| Ok(Box::new(app::KivoApp::new(cc)))),
    )
}
