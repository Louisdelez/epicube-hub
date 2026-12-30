//! Epicube Hub : lanceur de jeux — interface native rendue avec wgpu (via egui/eframe).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod chunks;
mod config;
mod disks;
mod server_defaults;
mod game_auth;
mod icons;
mod installer;
mod offline;
mod report;

use eframe::egui;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Page de téléchargement de la dernière version.
/// Dépôt GitHub dont les releases fournissent les mises à jour de l'application.
pub const GITHUB_REPO: &str = "Louisdelez/epicube-hub";
/// Icône de l'application : 256 x 256 pixels, RGBA sans compression (packaging/icon/icon.png).
pub const ICON_RGBA: &[u8] = include_bytes!("../../packaging/icon/icon-256.rgba");
pub const ICON_SIZE: u32 = 256;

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
            .with_min_inner_size([820.0, 520.0])
            // Fenêtre et barre des tâches (Windows, Linux) ; sur macOS l'icône vient du paquet .app.
            .with_icon(egui::IconData { rgba: ICON_RGBA.to_vec(), width: ICON_SIZE, height: ICON_SIZE }),
        ..Default::default()
    };
    eframe::run_native(
        "Epicube Hub",
        options,
        Box::new(|cc| Ok(Box::new(app::HubApp::new(cc)))),
    )
}
