// Hide console window on Windows release & debug desktop launches
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![allow(float_literal_f32_fallback)]

mod app;
mod crew;
mod managers;
mod notify;
mod theme;
mod tiling;
mod types;
mod ui;

#[cfg(test)]
mod qa_stress_and_security_tests;
#[cfg(test)]
mod qa_button_and_functional_tests;
#[cfg(test)]
mod qa_v32_upgrade_tests;

use app::AqroApp;
use std::sync::Arc;

fn load_window_icon() -> Option<Arc<egui::IconData>> {
    let icon_bytes = include_bytes!("../public/icon.png");
    let img = image::load_from_memory(icon_bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Aqro — Agent Fleet & Terminal Orchestrator")
        .with_decorations(false) // Custom Apple-inspired unified frameless window chrome
        .with_inner_size([1360.0, 840.0])
        .with_min_inner_size([860.0, 560.0])
        // Required so the GL config has an alpha channel for the floating attention bubble's
        // soft rounded edges. The main window itself is painted fully opaque.
        .with_transparent(true);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Aqro",
        native_options,
        Box::new(|cc| Ok(Box::new(AqroApp::new(cc)))),
    )
}
