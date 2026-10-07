//! Echo desktop GUI (Milestone 18) — `eframe::App` front-end.
//!
//! The GUI is a real second consumer of `desktop-core::EchoApp`: a dedicated
//! Tokio runtime thread owns the connection lifecycle, forwards transport
//! events over a synchronous channel, and requests an egui repaint after each
//! forwarded event so the window updates without waiting for mouse input.

use std::collections::{HashMap, VecDeque};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread;

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::local_control::{self, ControlCommand};
use desktop_core::EchoApp;
use eframe::egui;
use protocol::{
    CallLogEntry, DirEntry, MediaAction, Packet, SmsMessage, SmsThreadSummary, MAX_CHUNK_SIZE,
};
use transport::keys;
use transport::{ConnectionState, Event};
use uuid::Uuid;

const MAX_LOG_ENTRIES: usize = 200;
const DEFAULT_REMOTE_PATH: &str = "/storage/emulated/0/Download";
const THUMBNAIL_DIMENSION: u32 = 192;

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

struct IncomingOffer {
    transfer_id: Uuid,
    path: String,
    size_bytes: u64,
}

struct PushState {
    transfer_id: Uuid,
    display_path: String,
    bytes: Vec<u8>,
    next_sequence: u32,
    acked_sequence: u32,
    accepted: bool,
    complete_sent: bool,
}

struct TransferStatus {
    name: String,
    bytes_done: u64,
    bytes_total: u64,
    state: String,
}

/// The M18 shell window: live status, pairing controls, and event log.
struct EchoGui {
    core: Arc<EchoApp>,
    remote_owner: Arc<AtomicBool>,
    control_status: Arc<Mutex<ConnectionState>>,
    events: mpsc::Receiver<Event>,
    runtime_logs: mpsc::Receiver<String>,
    commands: mpsc::Receiver<ControlCommand>,
    status: ConnectionState,
    pending_pairing: Option<PendingPairing>,
    incoming_offer: Option<IncomingOffer>,
    remote_path: String,
    listing_path: Option<String>,
    entries: Vec<DirEntry>,
    selected_entry: Option<String>,
    local_push_path: String,
    push_state: Option<PushState>,
    transfers: HashMap<Uuid, TransferStatus>,
    thumbnail_bytes: HashMap<String, Vec<u8>>,
    thumbnail_textures: HashMap<String, egui::TextureHandle>,
    requested_thumbnails: HashMap<String, bool>,
    notifications: Vec<NotificationRow>,
    sms_threads: Vec<SmsThreadSummary>,
    sms_messages: Vec<SmsMessage>,
    selected_sms_thread: Option<String>,
    sms_to: String,
    sms_body: String,
    call_log: Vec<CallLogEntry>,
    clipboard_text: String,
    media_state: Option<MediaRow>,
    log: VecDeque<String>,
}

struct NotificationRow {
    id: String,
    app_name: String,
    title: String,
    body: String,
    timestamp_unix: u64,
}

struct MediaRow {
    app_name: String,
    title: String,
    artist: String,
    is_playing: bool,
}

impl EchoGui {
    fn new(cc: &eframe::CreationContext<'_>, core: Arc<EchoApp>) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        let (runtime_log_tx, runtime_log_rx) = mpsc::channel();
        let (command_tx, command_rx) = mpsc::channel();
        let repaint = cc.egui_ctx.clone();
        let remote_owner = Arc::new(AtomicBool::new(false));
        let control_status = Arc::new(Mutex::new(ConnectionState::Idle));
        spawn_runtime_bridge(
            core.clone(),
            event_tx,
            runtime_log_tx,
            command_tx,
            repaint,
            remote_owner.clone(),
            control_status.clone(),
        );

        tracing::info!("desktop-gui: eframe window starting");
        let mut gui = Self {
            core,
            remote_owner,
            control_status,
            events: event_rx,
            runtime_logs: runtime_log_rx,
            commands: command_rx,
            status: ConnectionState::Idle,
            pending_pairing: None,
            incoming_offer: None,
            remote_path: DEFAULT_REMOTE_PATH.to_owned(),
            listing_path: None,
            entries: Vec::new(),
            selected_entry: None,
            local_push_path: String::new(),
            push_state: None,
            transfers: HashMap::new(),
            thumbnail_bytes: HashMap::new(),
            thumbnail_textures: HashMap::new(),
            requested_thumbnails: HashMap::new(),
            notifications: Vec::new(),
            sms_threads: Vec::new(),
            sms_messages: Vec::new(),
            selected_sms_thread: None,
            sms_to: String::new(),
            sms_body: String::new(),
            call_log: Vec::new(),
            clipboard_text: String::new(),
            media_state: None,
            log: VecDeque::with_capacity(MAX_LOG_ENTRIES),
        };
        gui.push_log("GUI ready; starting connection lifecycle.".to_owned());
        gui
    }

    fn drain_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.apply_event(&event);
            if let Ok(mut status) = self.control_status.lock() {
                *status = self.status.clone();
            }
            self.push_log(event_summary(&event));
        }
    }

    fn drain_runtime_logs(&mut self) {
        while let Ok(line) = self.runtime_logs.try_recv() {
            self.push_log(line);
        }
    }

    fn drain_commands(&mut self) {
        while let Ok(command) = self.commands.try_recv() {
            match command {
                ControlCommand::Ping => {
                    self.push_log("Local control: ping".to_owned());
                }
                ControlCommand::Status => {
                    self.push_log("Local control: status".to_owned());
                }
                ControlCommand::Subscribe => {
                    self.push_log("Local control: subscribe".to_owned());
                }
                ControlCommand::PairConfirm | ControlCommand::PairReject => {
                    self.push_log("Local control: pairing command".to_owned());
                }
                ControlCommand::List { path } => {
                    self.remote_path = path;
                    self.request_listing();
                }
                ControlCommand::Thumbnail {
                    path,
                    max_dimension: _,
                } => {
                    self.request_thumbnail(path);
                }
                ControlCommand::Push { path } => {
                    self.local_push_path = path.to_string_lossy().into_owned();
                    self.start_push();
                }
                ControlCommand::SendPacket { packet } => {
                    self.send_packet_command(packet, "Local control packet");
                }
                ControlCommand::Shutdown => {
                    self.push_log("Local control: shutdown".to_owned());
                }
            }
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
            Event::DirectoryListingReceived { path, entries } => {
                self.listing_path = Some(path.clone());
                self.remote_path = path.clone();
                self.entries = entries.clone();
                self.selected_entry = None;
                self.requested_thumbnails.clear();
                self.thumbnail_bytes.clear();
                self.thumbnail_textures.clear();
            }
            Event::ThumbnailDataReceived { path, jpeg_bytes } => {
                self.thumbnail_bytes
                    .insert(path.clone(), jpeg_bytes.clone());
            }
            Event::FileOfferReceived {
                transfer_id,
                path,
                size_bytes,
            } => {
                self.incoming_offer = Some(IncomingOffer {
                    transfer_id: *transfer_id,
                    path: path.clone(),
                    size_bytes: *size_bytes,
                });
                self.transfers.insert(
                    *transfer_id,
                    TransferStatus {
                        name: path.clone(),
                        bytes_done: 0,
                        bytes_total: *size_bytes,
                        state: "waiting".to_owned(),
                    },
                );
            }
            Event::FileAcceptReceived { transfer_id } => {
                if let Some(state) = self.push_state.as_mut() {
                    if *transfer_id == state.transfer_id {
                        state.accepted = true;
                        if let Some(transfer) = self.transfers.get_mut(transfer_id) {
                            transfer.state = "sending".to_owned();
                        }
                    }
                }
            }
            Event::FileChunkAckReceived {
                transfer_id,
                sequence,
            } => {
                if let Some(state) = self.push_state.as_mut() {
                    if *transfer_id == state.transfer_id {
                        state.acked_sequence = state.acked_sequence.max(sequence + 1);
                        let done = (state.acked_sequence as usize * MAX_CHUNK_SIZE)
                            .min(state.bytes.len()) as u64;
                        if let Some(transfer) = self.transfers.get_mut(transfer_id) {
                            transfer.bytes_done = done;
                        }
                    }
                }
            }
            Event::TransferProgress {
                transfer_id,
                bytes_done,
                bytes_total,
            } => {
                let entry = self
                    .transfers
                    .entry(*transfer_id)
                    .or_insert_with(|| TransferStatus {
                        name: transfer_id.to_string(),
                        bytes_done: 0,
                        bytes_total: *bytes_total,
                        state: "receiving".to_owned(),
                    });
                entry.bytes_done = *bytes_done;
                entry.bytes_total = *bytes_total;
                entry.state = "receiving".to_owned();
            }
            Event::TransferComplete { transfer_id } => {
                if let Some(transfer) = self.transfers.get_mut(transfer_id) {
                    transfer.bytes_done = transfer.bytes_total;
                    transfer.state = "complete".to_owned();
                }
                if self
                    .push_state
                    .as_ref()
                    .is_some_and(|state| state.transfer_id == *transfer_id)
                {
                    self.push_state = None;
                }
            }
            Event::FileRejectReceived {
                transfer_id,
                reason,
            }
            | Event::FileCancelReceived {
                transfer_id,
                reason,
            }
            | Event::TransferFailed {
                transfer_id,
                reason,
            } => {
                if let Some(transfer) = self.transfers.get_mut(transfer_id) {
                    transfer.state = format!("failed: {reason}");
                }
                if self
                    .push_state
                    .as_ref()
                    .is_some_and(|state| state.transfer_id == *transfer_id)
                {
                    self.push_state = None;
                }
            }
            Event::NotificationPosted {
                id,
                app_name,
                title,
                body,
                timestamp_unix,
            } => {
                self.notifications.retain(|row| row.id != *id);
                self.notifications.push(NotificationRow {
                    id: id.clone(),
                    app_name: app_name.clone(),
                    title: title.clone(),
                    body: body.clone(),
                    timestamp_unix: *timestamp_unix,
                });
            }
            Event::NotificationDismissed { id } => {
                self.notifications.retain(|row| row.id != *id);
            }
            Event::SmsThreadListReceived { threads } => {
                self.sms_threads = threads.clone();
            }
            Event::SmsMessagesReceived {
                thread_id,
                messages,
            } => {
                self.selected_sms_thread = Some(thread_id.clone());
                self.sms_messages = messages.clone();
            }
            Event::SmsReceived { thread_id, message } => {
                if self.selected_sms_thread.as_deref() == Some(thread_id.as_str()) {
                    self.sms_messages.push(message.clone());
                }
            }
            Event::CallLogEntriesReceived { entries } => {
                self.call_log = entries.clone();
            }
            Event::CallLogEntryAdded { entry } => {
                self.call_log.insert(0, entry.clone());
            }
            Event::ClipboardUpdateReceived { text, .. } => {
                if let Some(text) = text {
                    self.clipboard_text = text.clone();
                }
            }
            Event::MediaStateChanged {
                app_name,
                title,
                artist,
                is_playing,
            } => {
                self.media_state = Some(MediaRow {
                    app_name: app_name.clone(),
                    title: title.clone(),
                    artist: artist.clone(),
                    is_playing: *is_playing,
                });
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
                        let _ = local_control::send_command(&ControlCommand::PairConfirm);
                        self.pending_pairing = None;
                        self.push_log("Pairing confirmed from GUI.".to_owned());
                    }
                    if ui.button("Reject").clicked() {
                        let _ = local_control::send_command(&ControlCommand::PairReject);
                        self.pending_pairing = None;
                        self.push_log("Pairing rejected from GUI.".to_owned());
                    }
                });
            });
    }

    fn request_listing(&mut self) {
        let path = self.remote_path.trim().to_owned();
        if path.is_empty() {
            self.push_log("File Explorer: remote path is empty.".to_owned());
            return;
        }
        if self.send_to_remote_owner(ControlCommand::List { path: path.clone() }) {
            self.push_log(format!(
                "File Explorer: sent list to active owner for {path}"
            ));
            return;
        }
        match self
            .core
            .send_packet(Packet::ListDirectory { path: path.clone() })
        {
            Ok(()) => self.push_log(format!("File Explorer: requested {path}")),
            Err(e) => self.push_log(format!("File Explorer: list failed to send: {e}")),
        }
    }

    fn request_thumbnail(&mut self, path: String) {
        if self.requested_thumbnails.contains_key(&path) || self.thumbnail_bytes.contains_key(&path)
        {
            return;
        }
        if self.send_to_remote_owner(ControlCommand::Thumbnail {
            path: path.clone(),
            max_dimension: THUMBNAIL_DIMENSION,
        }) {
            self.requested_thumbnails.insert(path, true);
            return;
        }
        match self.core.send_packet(Packet::RequestThumbnail {
            path: path.clone(),
            max_dimension: THUMBNAIL_DIMENSION,
        }) {
            Ok(()) => {
                self.requested_thumbnails.insert(path, true);
            }
            Err(e) => self.push_log(format!("File Explorer: thumbnail request failed: {e}")),
        }
    }

    fn start_push(&mut self) {
        if self.send_to_remote_owner(ControlCommand::Push {
            path: PathBuf::from(self.local_push_path.trim()),
        }) {
            return;
        }
        match build_push_state(Path::new(self.local_push_path.trim())) {
            Ok(state) => {
                let transfer_id = state.transfer_id;
                let name = state.display_path.clone();
                let bytes_total = state.bytes.len() as u64;
                match self.core.send_packet(Packet::FileOffer {
                    transfer_id,
                    path: name.clone(),
                    size_bytes: bytes_total,
                }) {
                    Ok(()) => {
                        self.transfers.insert(
                            transfer_id,
                            TransferStatus {
                                name,
                                bytes_done: 0,
                                bytes_total,
                                state: "offered".to_owned(),
                            },
                        );
                        self.push_state = Some(state);
                    }
                    Err(e) => self.push_log(format!("File Explorer: push offer failed: {e}")),
                }
            }
            Err(e) => self.push_log(format!("File Explorer: could not read local file: {e}")),
        }
    }

    fn pump_push_window(&mut self) {
        let Some(state) = self.push_state.as_mut() else {
            return;
        };
        if !state.accepted || state.complete_sent {
            return;
        }
        let total_chunks = total_chunks(state.bytes.len());
        while state.next_sequence < total_chunks
            && state.next_sequence.saturating_sub(state.acked_sequence) < 8
        {
            let start = state.next_sequence as usize * MAX_CHUNK_SIZE;
            let end = (start + MAX_CHUNK_SIZE).min(state.bytes.len());
            let data = state.bytes[start..end].to_vec();
            let sequence = state.next_sequence;
            if let Err(e) = self.core.send_packet(Packet::FileChunk {
                transfer_id: state.transfer_id,
                sequence,
                data,
            }) {
                self.push_log(format!("File Explorer: chunk send failed: {e}"));
                return;
            }
            state.next_sequence += 1;
        }
        if state.acked_sequence == total_chunks && !state.complete_sent {
            if let Err(e) = self.core.send_packet(Packet::FileComplete {
                transfer_id: state.transfer_id,
            }) {
                self.push_log(format!("File Explorer: completion send failed: {e}"));
            } else {
                state.complete_sent = true;
            }
        }
    }

    fn show_incoming_offer_window(&mut self, ctx: &egui::Context) {
        let Some(offer) = self.incoming_offer.as_ref() else {
            return;
        };
        let transfer_id = offer.transfer_id;
        let path = offer.path.clone();
        let size_bytes = offer.size_bytes;
        egui::Window::new("Incoming File")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(path);
                ui.label(format_size(size_bytes));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Accept").clicked() {
                        self.send_packet_command(Packet::FileAccept { transfer_id }, "File accept");
                        self.incoming_offer = None;
                    }
                    if ui.button("Reject").clicked() {
                        self.send_packet_command(
                            Packet::FileReject {
                                transfer_id,
                                reason: "rejected in desktop GUI".to_owned(),
                            },
                            "File reject",
                        );
                        self.incoming_offer = None;
                    }
                });
            });
    }

    fn show_file_explorer(&mut self, ui: &mut egui::Ui) {
        ui.heading("File Explorer");
        ui.horizontal(|ui| {
            ui.label("Remote path");
            let response = ui.text_edit_singleline(&mut self.remote_path);
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.request_listing();
            }
            if ui.button("List").clicked() {
                self.request_listing();
            }
            if ui.button("Up").clicked() {
                self.remote_path = parent_path(&self.remote_path);
                self.request_listing();
            }
        });

        ui.horizontal(|ui| {
            ui.label("Local file");
            ui.text_edit_singleline(&mut self.local_push_path);
            let enabled = !self.local_push_path.trim().is_empty() && self.push_state.is_none();
            if ui.add_enabled(enabled, egui::Button::new("Push")).clicked() {
                self.start_push();
            }
        });

        if !self.transfers.is_empty() {
            ui.add_space(4.0);
            for transfer in self.transfers.values() {
                ui.horizontal(|ui| {
                    ui.label(&transfer.name);
                    let fraction = if transfer.bytes_total == 0 {
                        1.0
                    } else {
                        transfer.bytes_done as f32 / transfer.bytes_total as f32
                    };
                    ui.add(
                        egui::ProgressBar::new(fraction.clamp(0.0, 1.0))
                            .desired_width(160.0)
                            .text(format!(
                                "{} / {}",
                                format_size(transfer.bytes_done),
                                format_size(transfer.bytes_total)
                            )),
                    );
                    ui.label(&transfer.state);
                });
            }
        }

        ui.separator();
        if is_photo_folder(
            self.listing_path.as_deref().unwrap_or(&self.remote_path),
            &self.entries,
        ) {
            self.show_thumbnail_grid(ui);
        } else {
            self.show_file_list(ui);
        }
    }

    fn show_file_list(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("file-list")
            .striped(true)
            .min_col_width(80.0)
            .show(ui, |ui| {
                ui.strong("Name");
                ui.strong("Size");
                ui.strong("Modified");
                ui.end_row();
                let entries = self.entries.clone();
                for entry in entries {
                    let selected = self.selected_entry.as_deref() == Some(entry.name.as_str());
                    let name = if entry.is_dir {
                        format!("{}/", entry.name)
                    } else {
                        entry.name.clone()
                    };
                    let response = ui.selectable_label(selected, name);
                    if response.double_clicked() && entry.is_dir {
                        self.remote_path = join_remote_path(&self.remote_path, &entry.name);
                        self.request_listing();
                    } else if response.clicked() {
                        self.selected_entry = Some(entry.name.clone());
                    }
                    ui.label(if entry.is_dir {
                        "-".to_owned()
                    } else {
                        format_size(entry.size_bytes)
                    });
                    ui.label(entry.modified_unix.to_string());
                    ui.end_row();
                }
            });
    }

    fn show_thumbnail_grid(&mut self, ui: &mut egui::Ui) {
        let entries = self.entries.clone();
        egui::ScrollArea::vertical()
            .id_salt("echo-file-thumbnail-scroll")
            .max_height(260.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for entry in entries
                        .iter()
                        .filter(|entry| !entry.is_dir && is_image_name(&entry.name))
                    {
                        let full_path = join_remote_path(&self.remote_path, &entry.name);
                        self.request_thumbnail(full_path.clone());
                        ui.vertical(|ui| {
                            if let Some(texture) = self.texture_for_thumbnail(ui.ctx(), &full_path)
                            {
                                ui.image((texture.id(), egui::vec2(96.0, 96.0)));
                            } else {
                                ui.add_sized([96.0, 96.0], egui::Label::new("Loading"));
                            }
                            ui.add_sized([96.0, 34.0], egui::Label::new(entry.name.clone()).wrap());
                        });
                    }
                });
            });
    }

    fn texture_for_thumbnail(
        &mut self,
        ctx: &egui::Context,
        path: &str,
    ) -> Option<&egui::TextureHandle> {
        if !self.thumbnail_textures.contains_key(path) {
            let bytes = self.thumbnail_bytes.get(path)?;
            let image = image::load_from_memory(bytes).ok()?.to_rgba8();
            let size = [image.width() as usize, image.height() as usize];
            let pixels = image.into_raw();
            let color = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
            let texture = ctx.load_texture(path.to_owned(), color, egui::TextureOptions::LINEAR);
            self.thumbnail_textures.insert(path.to_owned(), texture);
        }
        self.thumbnail_textures.get(path)
    }

    fn show_productivity(&mut self, ui: &mut egui::Ui) {
        ui.heading("Productivity");
        egui::CollapsingHeader::new("Notifications")
            .id_salt("echo-productivity-notifications")
            .default_open(true)
            .show(ui, |ui| {
                if self.notifications.is_empty() {
                    ui.label("No mirrored notifications");
                }
                let rows: Vec<_> = self
                    .notifications
                    .iter()
                    .map(|row| {
                        (
                            row.id.clone(),
                            row.app_name.clone(),
                            row.title.clone(),
                            row.body.clone(),
                            row.timestamp_unix,
                        )
                    })
                    .collect();
                for (id, app_name, title, body, timestamp_unix) in rows {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.strong(format!("{app_name}: {title}"));
                            ui.label(body);
                            ui.small(format!("timestamp: {timestamp_unix}"));
                        });
                        if ui.button("Dismiss").clicked() {
                            self.send_packet_command(
                                Packet::NotificationDismissed { id: id.clone() },
                                "Notifications: dismiss",
                            );
                            self.notifications.retain(|row| row.id != id);
                        }
                    });
                }
            });

        egui::CollapsingHeader::new("SMS")
            .id_salt("echo-productivity-sms")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Refresh threads").clicked() {
                        self.send_packet_command(Packet::RequestSmsThreads, "SMS: refresh threads");
                    }
                    ui.label("To");
                    ui.text_edit_singleline(&mut self.sms_to);
                });
                ui.text_edit_multiline(&mut self.sms_body);
                if ui.button("Send SMS").clicked()
                    && !self.sms_to.trim().is_empty()
                    && !self.sms_body.trim().is_empty()
                {
                    self.send_packet_command(
                        Packet::SendSms {
                            to: self.sms_to.trim().to_owned(),
                            body: self.sms_body.clone(),
                        },
                        "SMS: send",
                    );
                    self.sms_body.clear();
                }
                ui.separator();
                let threads = self.sms_threads.clone();
                for thread in threads {
                    if ui
                        .selectable_label(
                            self.selected_sms_thread.as_deref() == Some(thread.thread_id.as_str()),
                            format!(
                                "{}: {} ({})",
                                thread.display_name, thread.last_body, thread.unread_count
                            ),
                        )
                        .clicked()
                    {
                        self.send_packet_command(
                            Packet::RequestSmsMessages {
                                thread_id: thread.thread_id.clone(),
                            },
                            "SMS: request messages",
                        );
                    }
                }
                for message in &self.sms_messages {
                    ui.label(format!(
                        "{}: {}",
                        if message.outgoing {
                            "me"
                        } else {
                            &message.address
                        },
                        message.body
                    ));
                }
            });

        egui::CollapsingHeader::new("Call Log")
            .id_salt("echo-productivity-call-log")
            .show(ui, |ui| {
                if ui.button("Refresh call log").clicked() {
                    self.send_packet_command(Packet::RequestCallLog, "Call Log: refresh");
                }
                for entry in &self.call_log {
                    ui.label(format!(
                        "{}{} duration={}s timestamp={}",
                        entry
                            .contact_name
                            .as_ref()
                            .map(|name| format!("{name} ({})", entry.number))
                            .unwrap_or_else(|| entry.number.clone()),
                        if entry.missed { " missed" } else { "" },
                        entry.duration_seconds,
                        entry.timestamp_unix
                    ));
                }
            });

        egui::CollapsingHeader::new("Clipboard")
            .id_salt("echo-productivity-clipboard")
            .show(ui, |ui| {
                ui.text_edit_multiline(&mut self.clipboard_text);
                if ui.button("Send text clipboard").clicked() {
                    self.send_packet_command(
                        Packet::ClipboardUpdate {
                            content_type: protocol::ClipboardType::Text,
                            text: Some(self.clipboard_text.clone()),
                            image_jpeg: None,
                        },
                        "Clipboard: send text",
                    );
                }
            });

        egui::CollapsingHeader::new("Media")
            .id_salt("echo-productivity-media")
            .show(ui, |ui| {
                if let Some(media) = &self.media_state {
                    ui.strong(format!("{} - {}", media.title, media.artist));
                    ui.label(format!(
                        "{} ({})",
                        media.app_name,
                        if media.is_playing {
                            "playing"
                        } else {
                            "paused"
                        }
                    ));
                } else {
                    ui.label("No media state");
                }
                ui.horizontal(|ui| {
                    if ui.button("Play/Pause").clicked() {
                        self.send_media_command(MediaAction::PlayPause);
                    }
                    if ui.button("Previous").clicked() {
                        self.send_media_command(MediaAction::Previous);
                    }
                    if ui.button("Next").clicked() {
                        self.send_media_command(MediaAction::Next);
                    }
                });
            });
    }

    fn send_media_command(&mut self, action: MediaAction) {
        self.send_packet_command(Packet::MediaCommand { action }, "Media: command");
    }

    fn send_packet_command(&mut self, packet: Packet, label: &str) {
        if self.send_to_remote_owner(ControlCommand::SendPacket {
            packet: packet.clone(),
        }) {
            return;
        }
        match self.core.send_packet(packet) {
            Ok(()) => self.push_log(format!("{label} sent.")),
            Err(e) => self.push_log(format!("{label} failed to send: {e}")),
        }
    }

    fn send_to_remote_owner(&mut self, command: ControlCommand) -> bool {
        if !self.remote_owner.load(Ordering::Relaxed) {
            return false;
        }
        match local_control::send_command(&command) {
            Ok(response) => self.push_log(format!("Active owner: {response}")),
            Err(e) => self.push_log(format!("Active owner command failed: {e}")),
        }
        true
    }
}

impl eframe::App for EchoGui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_runtime_logs();
        self.drain_events();
        self.drain_commands();
        self.pump_push_window();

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
            self.show_file_explorer(ui);

            ui.separator();
            self.show_productivity(ui);

            ui.separator();
            ui.heading("Event log");
            egui::ScrollArea::vertical()
                .id_salt("echo-event-log-scroll")
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for line in &self.log {
                        ui.monospace(line);
                    }
                });
        });

        self.show_pairing_window(ui.ctx());
        self.show_incoming_offer_window(ui.ctx());
    }
}

fn spawn_runtime_bridge(
    _core: Arc<EchoApp>,
    gui_events: mpsc::Sender<Event>,
    gui_logs: mpsc::Sender<String>,
    _gui_commands: mpsc::Sender<ControlCommand>,
    repaint: egui::Context,
    remote_owner: Arc<AtomicBool>,
    _control_status: Arc<Mutex<ConnectionState>>,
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
                ensure_daemon_running();
                remote_owner.store(true, Ordering::Relaxed);
                let _ = gui_logs.send(format!(
                    "Using desktop daemon through local control at {}.",
                    local_control::CONTROL_ADDR
                ));
                match local_control::send_command(&ControlCommand::Status) {
                    Ok(response) => {
                        let _ = gui_logs.send(format!("Desktop daemon status: {response}"));
                        if !response.contains("control=") {
                            let _ = gui_logs.send(
                                "Desktop daemon is from an older build; restart it.".to_owned(),
                            );
                        }
                    }
                    Err(e) => {
                        let _ = gui_logs.send(format!("Desktop daemon status failed: {e}"));
                    }
                }
                repaint.request_repaint();

                loop {
                    match local_control::subscribe_events() {
                        Ok(mut reader) => {
                            let _ =
                                gui_logs.send("Desktop daemon event stream connected.".to_owned());
                            repaint.request_repaint();

                            loop {
                                let mut line = String::new();
                                match reader.read_line(&mut line) {
                                    Ok(0) => break,
                                    Ok(_) => {
                                        if let Some((kind, fields)) =
                                            local_control::decode_event_fields(&line)
                                        {
                                            handle_daemon_event_fields(
                                                kind,
                                                fields,
                                                &gui_events,
                                                &gui_logs,
                                            );
                                            repaint.request_repaint();
                                        }
                                    }
                                    Err(e) => {
                                        let _ = gui_logs.send(format!(
                                            "Desktop daemon event stream failed: {e}"
                                        ));
                                        repaint.request_repaint();
                                        break;
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            let _ = gui_logs
                                .send(format!("Desktop daemon event stream unavailable: {e}"));
                            repaint.request_repaint();
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
            });
        })
        .expect("desktop-gui tokio runtime thread should spawn");
}

fn handle_daemon_event_fields(
    kind: String,
    fields: Vec<String>,
    gui_events: &mpsc::Sender<Event>,
    gui_logs: &mpsc::Sender<String>,
) {
    match kind.as_str() {
        "LOG" => {
            if let Some(message) = fields.first() {
                let _ = gui_logs.send(format!("Daemon: {message}"));
            }
        }
        "STATE" if fields.len() == 2 => {
            if let (Some(from), Some(to)) = (
                parse_daemon_state(&fields[0]),
                parse_daemon_state(&fields[1]),
            ) {
                let _ = gui_events.send(Event::StateChanged { from, to });
            }
        }
        "CONNECTED" if fields.len() == 1 => match Uuid::parse_str(&fields[0]) {
            Ok(device_id) => {
                let _ = gui_events.send(Event::Connected { device_id });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon connected event had bad device id: {e}"));
            }
        },
        "DISCONNECTED" if fields.len() == 1 => {
            let _ = gui_events.send(Event::Disconnected {
                reason: fields[0].clone(),
            });
        }
        "PAIRING_REQUIRED" if fields.len() == 2 => match fingerprint_from_hex(&fields[1]) {
            Ok(peer_fingerprint) => {
                let _ = gui_events.send(Event::PairingRequired {
                    code: fields[0].clone(),
                    peer_fingerprint,
                });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon pairing event had bad fingerprint: {e}"));
            }
        },
        "PAIRING_CONFIRMED" => {
            let _ = gui_events.send(Event::PairingConfirmed);
        }
        "PAIRING_REJECTED" => {
            let _ = gui_events.send(Event::PairingRejected);
        }
        "DIRECTORY_LISTING" if fields.len() == 2 => {
            match local_control::hex_to_bytes(&fields[1]).and_then(|bytes| {
                bincode::deserialize::<Vec<DirEntry>>(&bytes).map_err(|e| e.to_string())
            }) {
                Ok(entries) => {
                    let _ = gui_events.send(Event::DirectoryListingReceived {
                        path: fields[0].clone(),
                        entries,
                    });
                }
                Err(e) => {
                    let _ = gui_logs.send(format!("Daemon directory listing decode failed: {e}"));
                }
            }
        }
        "THUMBNAIL" if fields.len() == 2 => match local_control::hex_to_bytes(&fields[1]) {
            Ok(jpeg_bytes) => {
                let _ = gui_events.send(Event::ThumbnailDataReceived {
                    path: fields[0].clone(),
                    jpeg_bytes,
                });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon thumbnail decode failed: {e}"));
            }
        },
        "FILE_OFFER" if fields.len() == 3 => {
            match (Uuid::parse_str(&fields[0]), fields[2].parse::<u64>()) {
                (Ok(transfer_id), Ok(size_bytes)) => {
                    let _ = gui_events.send(Event::FileOfferReceived {
                        transfer_id,
                        path: fields[1].clone(),
                        size_bytes,
                    });
                }
                (Err(e), _) => {
                    let _ = gui_logs.send(format!("Daemon file offer had bad transfer id: {e}"));
                }
                (_, Err(e)) => {
                    let _ = gui_logs.send(format!("Daemon file offer had bad size: {e}"));
                }
            }
        }
        "FILE_ACCEPT" if fields.len() == 1 => match Uuid::parse_str(&fields[0]) {
            Ok(transfer_id) => {
                let _ = gui_events.send(Event::FileAcceptReceived { transfer_id });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon file accept had bad transfer id: {e}"));
            }
        },
        "FILE_REJECT" if fields.len() == 2 => match Uuid::parse_str(&fields[0]) {
            Ok(transfer_id) => {
                let _ = gui_events.send(Event::FileRejectReceived {
                    transfer_id,
                    reason: fields[1].clone(),
                });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon file reject had bad transfer id: {e}"));
            }
        },
        "FILE_CANCEL" if fields.len() == 2 => match Uuid::parse_str(&fields[0]) {
            Ok(transfer_id) => {
                let _ = gui_events.send(Event::FileCancelReceived {
                    transfer_id,
                    reason: fields[1].clone(),
                });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon file cancel had bad transfer id: {e}"));
            }
        },
        "TRANSFER_PROGRESS" if fields.len() == 3 => {
            match (
                Uuid::parse_str(&fields[0]),
                fields[1].parse::<u64>(),
                fields[2].parse::<u64>(),
            ) {
                (Ok(transfer_id), Ok(bytes_done), Ok(bytes_total)) => {
                    let _ = gui_events.send(Event::TransferProgress {
                        transfer_id,
                        bytes_done,
                        bytes_total,
                    });
                }
                _ => {
                    let _ = gui_logs.send("Daemon transfer progress decode failed.".to_owned());
                }
            }
        }
        "TRANSFER_COMPLETE" if fields.len() == 1 => match Uuid::parse_str(&fields[0]) {
            Ok(transfer_id) => {
                let _ = gui_events.send(Event::TransferComplete { transfer_id });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon transfer complete had bad transfer id: {e}"));
            }
        },
        "TRANSFER_FAILED" if fields.len() == 2 => match Uuid::parse_str(&fields[0]) {
            Ok(transfer_id) => {
                let _ = gui_events.send(Event::TransferFailed {
                    transfer_id,
                    reason: fields[1].clone(),
                });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon transfer failed had bad transfer id: {e}"));
            }
        },
        "NOTIFICATION_POSTED" if fields.len() == 5 => match fields[4].parse::<u64>() {
            Ok(timestamp_unix) => {
                let _ = gui_events.send(Event::NotificationPosted {
                    id: fields[0].clone(),
                    app_name: fields[1].clone(),
                    title: fields[2].clone(),
                    body: fields[3].clone(),
                    timestamp_unix,
                });
            }
            Err(e) => {
                let _ = gui_logs.send(format!("Daemon notification event had bad timestamp: {e}"));
            }
        },
        "NOTIFICATION_DISMISSED" if fields.len() == 1 => {
            let _ = gui_events.send(Event::NotificationDismissed {
                id: fields[0].clone(),
            });
        }
        "SMS_THREADS" if fields.len() == 1 => {
            match local_control::hex_to_bytes(&fields[0]).and_then(|bytes| {
                bincode::deserialize::<Vec<SmsThreadSummary>>(&bytes).map_err(|e| e.to_string())
            }) {
                Ok(threads) => {
                    let _ = gui_events.send(Event::SmsThreadListReceived { threads });
                }
                Err(e) => {
                    let _ = gui_logs.send(format!("Daemon SMS thread decode failed: {e}"));
                }
            }
        }
        "SMS_MESSAGES" if fields.len() == 2 => {
            match local_control::hex_to_bytes(&fields[1]).and_then(|bytes| {
                bincode::deserialize::<Vec<SmsMessage>>(&bytes).map_err(|e| e.to_string())
            }) {
                Ok(messages) => {
                    let _ = gui_events.send(Event::SmsMessagesReceived {
                        thread_id: fields[0].clone(),
                        messages,
                    });
                }
                Err(e) => {
                    let _ = gui_logs.send(format!("Daemon SMS message decode failed: {e}"));
                }
            }
        }
        "SMS_RECEIVED" if fields.len() == 2 => {
            match local_control::hex_to_bytes(&fields[1]).and_then(|bytes| {
                bincode::deserialize::<SmsMessage>(&bytes).map_err(|e| e.to_string())
            }) {
                Ok(message) => {
                    let _ = gui_events.send(Event::SmsReceived {
                        thread_id: fields[0].clone(),
                        message,
                    });
                }
                Err(e) => {
                    let _ = gui_logs.send(format!("Daemon SMS receive decode failed: {e}"));
                }
            }
        }
        "CALL_LOG" if fields.len() == 1 => {
            match local_control::hex_to_bytes(&fields[0]).and_then(|bytes| {
                bincode::deserialize::<Vec<CallLogEntry>>(&bytes).map_err(|e| e.to_string())
            }) {
                Ok(entries) => {
                    let _ = gui_events.send(Event::CallLogEntriesReceived { entries });
                }
                Err(e) => {
                    let _ = gui_logs.send(format!("Daemon call log decode failed: {e}"));
                }
            }
        }
        "CALL_LOG_ENTRY" if fields.len() == 1 => {
            match local_control::hex_to_bytes(&fields[0]).and_then(|bytes| {
                bincode::deserialize::<CallLogEntry>(&bytes).map_err(|e| e.to_string())
            }) {
                Ok(entry) => {
                    let _ = gui_events.send(Event::CallLogEntryAdded { entry });
                }
                Err(e) => {
                    let _ = gui_logs.send(format!("Daemon call log entry decode failed: {e}"));
                }
            }
        }
        "CLIPBOARD" if fields.len() == 3 => {
            let image_jpeg = if fields[2].is_empty() {
                None
            } else {
                match local_control::hex_to_bytes(&fields[2]) {
                    Ok(bytes) => Some(bytes),
                    Err(e) => {
                        let _ = gui_logs.send(format!("Daemon clipboard image decode failed: {e}"));
                        None
                    }
                }
            };
            let _ = gui_events.send(Event::ClipboardUpdateReceived {
                content_type: if fields[0] == "Image" {
                    protocol::ClipboardType::Image
                } else {
                    protocol::ClipboardType::Text
                },
                text: if fields[1].is_empty() {
                    None
                } else {
                    Some(fields[1].clone())
                },
                image_jpeg,
            });
        }
        "MEDIA_STATE" if fields.len() == 4 => {
            let _ = gui_events.send(Event::MediaStateChanged {
                app_name: fields[0].clone(),
                title: fields[1].clone(),
                artist: fields[2].clone(),
                is_playing: fields[3] == "true",
            });
        }
        _ => {
            let _ = gui_logs.send(format!("Daemon sent unsupported event {kind}."));
        }
    }
}

fn parse_daemon_state(state: &str) -> Option<ConnectionState> {
    match state {
        "idle" => Some(ConnectionState::Idle),
        "discovering" => Some(ConnectionState::Discovering),
        "connecting" => Some(ConnectionState::Connecting),
        "connected" => Some(ConnectionState::Connected),
        "reconnecting" => Some(ConnectionState::Reconnecting),
        other => other
            .strip_prefix("disconnected:")
            .map(|reason| ConnectionState::Disconnected(reason.to_owned())),
    }
}

fn fingerprint_from_hex(hex: &str) -> Result<[u8; 32], String> {
    let bytes = local_control::hex_to_bytes(hex)?;
    bytes
        .try_into()
        .map_err(|bytes: Vec<u8>| format!("expected 32 bytes, got {}", bytes.len()))
}

fn ensure_daemon_running() {
    if local_control::active_owner_record()
        .as_ref()
        .is_some_and(|owner| owner.kind == "desktop-daemon")
    {
        return;
    }
    if let Err(e) = spawn_daemon() {
        tracing::warn!(error = %e, "failed to start desktop daemon");
        return;
    }
    for _ in 0..300 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if local_control::active_owner_record()
            .as_ref()
            .is_some_and(|owner| owner.kind == "desktop-daemon")
        {
            return;
        }
    }
    tracing::warn!("desktop daemon did not become ready");
}

fn spawn_daemon() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let daemon_exe = exe.with_file_name(format!("desktop-daemon{}", std::env::consts::EXE_SUFFIX));
    if daemon_exe.exists() {
        Command::new(daemon_exe)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        return Ok(());
    }

    Command::new("cargo")
        .args(["run", "-p", "desktop-daemon"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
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

fn build_push_state(path: &Path) -> std::io::Result<PushState> {
    let bytes = std::fs::read(path)?;
    let display_path = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "upload.bin".to_owned());
    Ok(PushState {
        transfer_id: Uuid::new_v4(),
        display_path,
        bytes,
        next_sequence: 0,
        acked_sequence: 0,
        accepted: false,
        complete_sent: false,
    })
}

fn total_chunks(byte_len: usize) -> u32 {
    if byte_len == 0 {
        0
    } else {
        byte_len.div_ceil(MAX_CHUNK_SIZE) as u32
    }
}

fn format_size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    if bytes >= MIB {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    } else if bytes >= KIB {
        format!("{:.1} KiB", bytes as f64 / KIB as f64)
    } else {
        format!("{bytes} B")
    }
}

fn parent_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some(("", _)) | None => "/".to_owned(),
        Some((parent, _)) => parent.to_owned(),
    }
}

fn join_remote_path(base: &str, name: &str) -> String {
    if base == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", base.trim_end_matches('/'), name)
    }
}

fn is_photo_folder(path: &str, entries: &[DirEntry]) -> bool {
    let lower = path.to_lowercase();
    if lower.contains("dcim") || lower.contains("camera") {
        return true;
    }
    let file_count = entries.iter().filter(|entry| !entry.is_dir).count();
    if file_count == 0 {
        return false;
    }
    let image_count = entries
        .iter()
        .filter(|entry| !entry.is_dir && is_image_name(&entry.name))
        .count();
    image_count * 2 > file_count
}

fn is_image_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".webp")
        || lower.ends_with(".heic")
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
        Event::NotificationPosted {
            app_name,
            title,
            body,
            ..
        } => format!("notification: {app_name}: {title} - {body}"),
        Event::NotificationDismissed { id } => format!("notification dismissed: {id}"),
        Event::SmsThreadsRequested => "SMS threads requested".to_owned(),
        Event::SmsThreadListReceived { threads } => {
            format!("SMS thread list: {} threads", threads.len())
        }
        Event::SmsMessagesRequested { thread_id } => {
            format!("SMS messages requested: {thread_id}")
        }
        Event::SmsMessagesReceived {
            thread_id,
            messages,
        } => format!("SMS messages: {thread_id} ({} messages)", messages.len()),
        Event::SendSmsRequested { to, body } => {
            format!("send SMS requested: {to} ({} bytes)", body.len())
        }
        Event::SmsReceived { thread_id, message } => {
            format!("SMS received: {thread_id} {}", message.body)
        }
        Event::CallLogRequested => "call log requested".to_owned(),
        Event::CallLogEntriesReceived { entries } => {
            format!("call log entries: {}", entries.len())
        }
        Event::CallLogEntryAdded { entry } => {
            format!("call log entry: {} missed={}", entry.number, entry.missed)
        }
        Event::ClipboardUpdateReceived {
            content_type,
            text,
            image_jpeg,
        } => format!(
            "clipboard update: {content_type:?} text={} image_bytes={}",
            text.as_ref().map(|s| s.len()).unwrap_or(0),
            image_jpeg.as_ref().map(|b| b.len()).unwrap_or(0)
        ),
        Event::MediaStateChanged {
            app_name,
            title,
            artist,
            is_playing,
        } => format!("media: {app_name}: {title} - {artist} playing={is_playing}"),
        Event::MediaCommandReceived { action } => format!("media command: {action:?}"),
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
