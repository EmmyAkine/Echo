//! Echo desktop GUI (Milestone 17) — scaffold front-end.
//!
//! M17's goal for this crate is a single empty window that opens and closes
//! cleanly; real content (status, pairing dialog, live event log) is M18.
//!
//! The intended shape (per the M17 milestone prompt) is an `eframe::App` window
//! driven by `desktop-core::EchoApp`, e.g.:
//!
//!     eframe::run_native("Echo", |ctx| { /* placeholder label */ });
//!
//! together with `egui`/`eframe` as dependencies of `desktop-gui`. Neither crate
//! is vendored in this repo's offline toolchain, so wiring them in would break
//! `cargo build --workspace` (the hard M17 DoD). Until they are available the
//! crate is a workspace `member` as a stub (keeping the shared build green):
//!   1. Add `eframe`/`egui` to this Cargo.toml.
//!   2. Swap the stub below for the `eframe::App` window.
//!
//! This stub still exercises `desktop-core::EchoApp` construction so the crate
//! always compiles whatever the frame backend.

use std::path::PathBuf;

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::EchoApp;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    match EchoApp::new(
        FileIdentityStore::new(PathBuf::from("echo_device_id")),
        FileKeyStore::new(PathBuf::from("echo_device_key")),
        PathBuf::from("echo_trust.json"),
    ) {
        Ok(_) => tracing::info!(
            "desktop-gui scaffold: desktop-core wired; GUI frame (eframe/egui) deferred to M17 deps / M18 content"
        ),
        Err(e) => tracing::error!(error = %e, "desktop-gui could not start"),
    }
}