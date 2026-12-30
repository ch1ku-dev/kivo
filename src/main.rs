#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod drives;
mod icons;
mod model;
mod scanner;
mod shell;
mod theme;
mod treemap;
mod window_fx;

use egui::{IconData, ViewportBuilder};

const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/kivo_icon_32.rgba");

fn load_app_icon() -> IconData {
    IconData {
        rgba: APP_ICON_RGBA.to_vec(),
        width: 32,
        height: 32,
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("KIVO")
            .with_inner_size([1160.0, 720.0])
            .with_min_inner_size([780.0, 480.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_icon(load_app_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "KIVO",
        options,
        Box::new(|cc| Ok(Box::new(app::KivoApp::new(cc)))),
    )
}
