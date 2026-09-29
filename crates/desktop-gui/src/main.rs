//! Echo desktop GUI (Milestone 17) — `eframe::App` front-end.
//!
//! M17's goal for this crate is a window that opens and closes cleanly, wired to
//! `desktop-core::EchoApp`; real content (status, pairing dialog, live event
//! log) is M18. The app holds a live [`EchoApp`] so the shared core is exactly
//! the one the CLI uses; the connection lifecycle is not started here (that is
//! `EchoApp::start_connection`, exercised by the CLI) so no tokio runtime is
//! required yet.

use std::path::PathBuf;

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::EchoApp;
use eframe::egui;

fn main() -> eframe::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let core = match EchoApp::new(
        FileIdentityStore::new(PathBuf::from("echo_device_id")),
        FileKeyStore::new(PathBuf::from("echo_device_key")),
        PathBuf::from("echo_trust.json"),
    ) {
        Ok(app) => app,
        Err(e) => {
            tracing::error!(error = %e, "desktop-gui could not start");
            std::process::exit(1);
        }
    };

    let mut options = eframe::NativeOptions::default();
    // Pin the OpenGL renderer: eframe's default (wgpu) intermittently crashed
    // with STATUS_ACCESS_VIOLATION (0xc0000005) during Vulkan device creation
    // on the Intel UHD 620 — the log stopped right after adapter enumeration.
    // `Glow` uses the driver's mature OpenGL 4.6 path instead. If a future
    // host needs wgpu, switch this to `Renderer::Wgpu` behind an env check.
    options.renderer = eframe::Renderer::Glow;
    eframe::run_native(
        "Echo",
        options,
        Box::new(move |cc| Ok(Box::new(EchoGui::new(cc, core)))),
    )
}

/// The (M17) shell window: a placeholder surface over the shared [`EchoApp`].
struct EchoGui {
    core: EchoApp,
}

impl EchoGui {
    fn new(cc: &eframe::CreationContext<'_>, core: EchoApp) -> Self {
        // Customize egui here with cc.egui_ctx (fonts, style, …) — M18.
        let _ = cc;
        tracing::info!("desktop-gui: eframe window starting");
        Self { core }
    }
}

impl eframe::App for EchoGui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let device_id = self.core.device_id();
        let fingerprint = self
            .core
            .local_fingerprint()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Echo");
            ui.label("Desktop companion — Milestone 17 scaffold.");
            ui.separator();
            ui.monospace(format!("device id:   {device_id}"));
            ui.monospace(format!("fingerprint: {fingerprint}"));
            ui.label("Status, pairing, and the live event log arrive in Milestone 18.");
        });
    }
}