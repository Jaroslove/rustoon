mod animation;
mod app;
mod export;
mod rig;
mod tools;

use app::RustoonApp;

fn main() -> eframe::Result<()> {
    env_logger::init();

    let native_options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Rustoon — 2D Animation Editor")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Rustoon",
        native_options,
        Box::new(|cc| Ok(Box::new(RustoonApp::new(cc)))),
    )
}
