//! Epicube Hub : lanceur de jeux — interface native rendue avec wgpu (via egui/eframe).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod config;
mod server_defaults;
mod game_auth;
mod installer;
mod report;

use eframe::egui;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Page de téléchargement de la dernière version.
/// Dépôt GitHub dont les releases fournissent les mises à jour de l'application.
pub const GITHUB_REPO: &str = "Louisdelez/epicube-hub";
pub const RELEASES_URL: &str = "https://github.com/Louisdelez/epicube-hub/releases/latest";

fn main() -> eframe::Result {
    // `epicube-hub --version` : utile pour vérifier un binaire avant de le publier.
    if std::env::args().any(|a| a == "--version") {
        println!("{VERSION}");
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Epicube Hub")
            .with_inner_size([1080.0, 680.0])
            .with_min_inner_size([820.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Epicube Hub",
        options,
        Box::new(|cc| Ok(Box::new(app::HubApp::new(cc)))),
    )
}
