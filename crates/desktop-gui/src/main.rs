//! Echo desktop GUI (Milestone 18) — `eframe::App` front-end.
//!
//! The GUI is a real second consumer of `desktop-core::EchoApp`: a dedicated
//! Tokio runtime thread owns the connection lifecycle, forwards transport
//! events over a synchronous channel, and requests an egui repaint after each
//! forwarded event so the window updates without waiting for mouse input.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::thread;

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::EchoApp;
use eframe::egui;
use transport::keys;
use transport::{ConnectionState, Event};

const MAX_LOG_ENTRIES: usize = 200;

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
        Ok(app) => Arc::new(app),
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

struct PendingPairing {
    title: &'static str,
    code: Option<String>,
    detail: String,
}

/// The M18 shell window: live status, pairing controls, and event log.
struct EchoGui {
    core: Arc<EchoApp>,
    events: mpsc::Receiver<Event>,
    status: ConnectionState,
    pending_pairing: Option<PendingPairing>,
    log: VecDeque<String>,
}

impl EchoGui {
    fn new(cc: &eframe::CreationContext<'_>, core: Arc<EchoApp>) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        let repaint = cc.egui_ctx.clone();
        spawn_runtime_bridge(core.clone(), event_tx, repaint);

        tracing::info!("desktop-gui: eframe window starting");
        let mut gui = Self {
            core,
            events: event_rx,
            status: ConnectionState::Idle,
            pending_pairing: None,
            log: VecDeque::with_capacity(MAX_LOG_ENTRIES),
        };
        gui.push_log("GUI ready; starting connection lifecycle.".to_owned());
        gui
    }

    fn drain_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.apply_event(&event);
            self.push_log(event_summary(&event));
        }
    }

    fn apply_event(&mut self, event: &Event) {
        match event {
            Event::StateChanged { to, .. } => self.status = to.clone(),
            Event::PairingRequired {
                code,
                peer_fingerprint,
            } => {
                self.pending_pairing = Some(PendingPairing {
                    title: "First-connect pairing",
                    code: Some(code.clone()),
                    detail: format!("Fingerprint: {}", keys::fingerprint_hex(peer_fingerprint)),
                });
            }
            Event::TrustedPeerKeyChanged {
                device_id,
                old_fingerprint,
                new_fingerprint,
            } => {
                self.pending_pairing = Some(PendingPairing {
                    title: "Trusted device key changed",
                    code: None,
                    detail: format!(
                        "Device {device_id} changed from {} to {}.",
                        keys::fingerprint_hex(old_fingerprint),
                        keys::fingerprint_hex(new_fingerprint)
                    ),
                });
            }
            Event::PairingConfirmed
            | Event::PairingRejected
            | Event::UntrustedPeerRejected { .. } => {
                self.pending_pairing = None;
            }
            Event::Disconnected { reason } => {
                self.status = ConnectionState::Disconnected(reason.clone());
            }
            _ => {}
        }
    }

    fn push_log(&mut self, line: String) {
        if self.log.len() == MAX_LOG_ENTRIES {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    fn show_pairing_window(&mut self, ctx: &egui::Context) {
        let Some(prompt) = &self.pending_pairing else {
            return;
        };

        let title = prompt.title;
        let code = prompt.code.clone();
        let detail = prompt.detail.clone();
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(detail);
                if let Some(code) = code {
                    ui.add_space(6.0);
                    ui.label("Compare this code on both screens:");
                    ui.heading(code);
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Confirm").clicked() {
                        self.core.confirm_pairing();
                        self.pending_pairing = None;
                        self.push_log("Pairing confirmed from GUI.".to_owned());
                    }
                    if ui.button("Reject").clicked() {
                        self.core.reject_pairing();
                        self.pending_pairing = None;
                        self.push_log("Pairing rejected from GUI.".to_owned());
                    }
                });
            });
    }
}

impl eframe::App for EchoGui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_events();

        let device_id = self.core.device_id();
        let fingerprint = keys::fingerprint_hex(&self.core.local_fingerprint());

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Echo");
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label("Status:");
                let (label, color) = status_style(&self.status);
                ui.colored_label(color, egui::RichText::new(label).strong());
            });
            ui.monospace(format!("device id:   {device_id}"));
            ui.monospace(format!("fingerprint: {fingerprint}"));

            ui.separator();
            ui.heading("Event log");
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for line in &self.log {
                        ui.monospace(line);
                    }
                });
        });

        self.show_pairing_window(ui.ctx());
    }
}

fn spawn_runtime_bridge(
    core: Arc<EchoApp>,
    gui_events: mpsc::Sender<Event>,
    repaint: egui::Context,
) {
    thread::Builder::new()
        .name("echo-gui-tokio".to_owned())
        .spawn(move || {
            let runtime = match tokio::runtime::Runtime::new() {
                Ok(runtime) => runtime,
                Err(e) => {
                    tracing::error!(error = %e, "failed to start desktop-gui tokio runtime");
                    return;
                }
            };

            runtime.block_on(async move {
                let mut events = core.subscribe();
                let mut run_task = core.start_connection();

                loop {
                    tokio::select! {
                        _ = &mut run_task => {
                            tracing::warn!("desktop-gui connection manager finished");
                            break;
                        }
                        event = events.recv() => match event {
                            Ok(event) => {
                                if gui_events.send(event).is_err() {
                                    break;
                                }
                                repaint.request_repaint();
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                                tracing::warn!(skipped, "desktop-gui event bridge lagged");
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        }
                    }
                }
            });
        })
        .expect("desktop-gui tokio runtime thread should spawn");
}

fn status_style(state: &ConnectionState) -> (&'static str, egui::Color32) {
    match state {
        ConnectionState::Idle => ("Idle", egui::Color32::LIGHT_GRAY),
        ConnectionState::Discovering => ("Discovering", egui::Color32::from_rgb(120, 180, 255)),
        ConnectionState::Connecting => ("Connecting", egui::Color32::from_rgb(255, 190, 90)),
        ConnectionState::Connected => ("Connected", egui::Color32::from_rgb(100, 210, 130)),
        ConnectionState::Reconnecting => ("Reconnecting", egui::Color32::from_rgb(255, 150, 90)),
        ConnectionState::Disconnected(_) => {
            ("Disconnected", egui::Color32::from_rgb(255, 110, 110))
        }
    }
}

fn event_summary(event: &Event) -> String {
    match event {
        Event::StateChanged { from, to } => {
            format!("state: {} -> {}", state_text(from), state_text(to))
        }
        Event::Connected { device_id } => format!("connected: {device_id}"),
        Event::Disconnected { reason } => format!("disconnected: {reason}"),
        Event::PingReceived => "ping received".to_owned(),
        Event::PongReceived => "pong received".to_owned(),
        Event::DeviceInfoReceived {
            device_id,
            name,
            platform,
            capabilities,
        } => format!("device info: {device_id} {name} {platform:?} capabilities={capabilities:?}"),
        Event::ErrorReceived { message } => format!("error: {message}"),
        Event::ReconnectAttempt {
            attempt,
            next_delay,
        } => format!("reconnect attempt {attempt}; next in {next_delay:?}"),
        Event::PairingRequired {
            code,
            peer_fingerprint,
        } => format!(
            "pairing required: code={code} fingerprint={}",
            keys::fingerprint_hex(peer_fingerprint)
        ),
        Event::PairingConfirmed => "pairing confirmed".to_owned(),
        Event::PairingRejected => "pairing rejected".to_owned(),
        Event::TrustedPeerKeyChanged {
            device_id,
            old_fingerprint,
            new_fingerprint,
        } => format!(
            "trusted peer key changed: {device_id} {} -> {}",
            keys::fingerprint_hex(old_fingerprint),
            keys::fingerprint_hex(new_fingerprint)
        ),
        Event::UntrustedPeerRejected { fingerprint } => {
            format!(
                "untrusted peer rejected: {}",
                keys::fingerprint_hex(fingerprint)
            )
        }
        Event::PairingModeOpened { seconds_remaining } => {
            format!("pairing mode opened: {seconds_remaining}s")
        }
        Event::PairingModeClosed => "pairing mode closed".to_owned(),
        Event::DirectoryListingReceived { path, entries } => {
            format!("directory listing: {path} ({} entries)", entries.len())
        }
        Event::ListDirectoryRequested { path } => format!("directory requested: {path}"),
        Event::FileOfferReceived {
            transfer_id,
            path,
            size_bytes,
        } => format!("file offer: {transfer_id} {path} ({size_bytes} bytes)"),
        Event::FileAcceptReceived { transfer_id } => format!("file accepted: {transfer_id}"),
        Event::FileRejectReceived {
            transfer_id,
            reason,
        } => format!("file rejected: {transfer_id} {reason}"),
        Event::FileChunkReceived {
            transfer_id,
            sequence,
            data,
        } => format!(
            "file chunk: {transfer_id} seq={sequence} bytes={}",
            data.len()
        ),
        Event::FileChunkAckReceived {
            transfer_id,
            sequence,
        } => format!("file chunk ack: {transfer_id} seq={sequence}"),
        Event::FileCompleteReceived { transfer_id } => format!("file complete: {transfer_id}"),
        Event::FileCancelReceived {
            transfer_id,
            reason,
        } => format!("file canceled: {transfer_id} {reason}"),
        Event::ThumbnailDataReceived { path, jpeg_bytes } => {
            format!("thumbnail: {path} ({} bytes)", jpeg_bytes.len())
        }
        Event::ThumbnailRequested {
            path,
            max_dimension,
        } => format!("thumbnail requested: {path} max={max_dimension}"),
        Event::TransferProgress {
            transfer_id,
            bytes_done,
            bytes_total,
        } => format!("transfer progress: {transfer_id} {bytes_done}/{bytes_total}"),
        Event::TransferComplete { transfer_id } => format!("transfer complete: {transfer_id}"),
        Event::TransferFailed {
            transfer_id,
            reason,
        } => format!("transfer failed: {transfer_id} {reason}"),
    }
}

fn state_text(state: &ConnectionState) -> String {
    match state {
        ConnectionState::Idle => "Idle".to_owned(),
        ConnectionState::Discovering => "Discovering".to_owned(),
        ConnectionState::Connecting => "Connecting".to_owned(),
        ConnectionState::Connected => "Connected".to_owned(),
        ConnectionState::Reconnecting => "Reconnecting".to_owned(),
        ConnectionState::Disconnected(reason) => format!("Disconnected({reason})"),
    }
}
