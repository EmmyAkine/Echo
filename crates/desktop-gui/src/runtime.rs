//! Connection runtime and local-control server orchestration.
//!
//! These functions are kept together so their responsibility is visible to
//! contributors without requiring them to read the application bootstrap.

use super::*;
use crate::storage::{persist_clipboard_sync_setting, DeviceFeatureSettings, DesktopSettings};
use std::collections::VecDeque;

pub(crate) async fn run_runtime(
    core: Arc<EchoApp>,
    status: Arc<Mutex<ConnectionState>>,
    connected_device_name: Arc<Mutex<Option<String>>>,
    connected_device_id: Arc<Mutex<Option<Uuid>>>,
    pending_pairing: Arc<Mutex<Option<UiEvent>>>,
    notifications: Arc<NotificationStore>,
    productivity: Arc<ProductivityStore>,
    clipboard_enabled: Arc<AtomicBool>,
    clipboard_configured: Arc<AtomicBool>,
    clipboard_suppression: Arc<Mutex<Option<String>>>,
    cli_control_enabled: Arc<AtomicBool>,
    settings: Arc<Mutex<DesktopSettings>>,
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    mut command_rx: tokio::sync::mpsc::UnboundedReceiver<GuiCommand>,
    app_handle: tauri::AppHandle,
    telemetry_logs_enabled: bool,
) {
    let subscribers = Subscribers::default();
    if let Err(error) = start_control_server(command_tx.clone(), subscribers.clone(), cli_control_enabled) {
        tracing::error!(%error, "GUI local control server could not start");
        emit_log(&app_handle, format!("Local control unavailable: {error}"));
        return;
    }

    // IPC commands and CLI commands share this same runtime command queue.
    let mut events = core.subscribe();
    let mut run_task = Some(core.start_connection());
    let mut current_status = ConnectionState::Idle;
    let mut push_state: Option<PushState> = None;
    let mut pull_state: Option<PullState> = None;
    let mut queued_phone_pulls: VecDeque<String> = VecDeque::new();
    let mut list_state: Option<ListState> = None;
    let mut refresh_call_log_on_connected = false;
    let mut refresh_sms_threads_on_connected = false;
    let mut refresh_sms_messages = false;

    loop {
        tokio::select! {
            _ = async {
                match &mut run_task {
                    Some(task) => { let _ = task.await; }
                    None => std::future::pending::<()>().await,
                }
            } => {
                run_task = None;
                current_status = ConnectionState::Disconnected("connection attempt ended".to_owned());
                if let Ok(mut value) = status.lock() { *value = current_status.clone(); }
            },
            command = command_rx.recv() => {
                let Some(command) = command else { break; };
                if let GuiCommand::ConnectDevice { device_id, response } = &command {
                    let _ = core.send_goodbye();
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    core.reject_pairing();
                    if let Some(task) = run_task.take() {
                        task.abort();
                        let _ = task.await;
                    }
                    if let Ok(mut pairing) = pending_pairing.lock() { *pairing = None; }
                    if let Ok(mut name) = connected_device_name.lock() { *name = None; }
                    if let Ok(mut value) = connected_device_id.lock() { *value = None; }
                    current_status = ConnectionState::Idle;
                    if let Ok(mut value) = status.lock() { *value = current_status.clone(); }
                    emit_log(&app_handle, format!("Connecting to selected mobile device {device_id}…"));
                    run_task = Some(core.start_connection_to(Some(*device_id)));
                    let _ = response.send(local_control::response_ok("targeted connection started"));
                    continue;
                }
                if let GuiCommand::RestartConnection { response } = &command {
                    let _ = core.send_goodbye();
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    core.reject_pairing();
                    if let Some(task) = run_task.take() {
                        task.abort();
                        let _ = task.await;
                    }
                    if let Ok(mut pairing) = pending_pairing.lock() { *pairing = None; }
                    current_status = ConnectionState::Idle;
                    if let Ok(mut value) = status.lock() { *value = ConnectionState::Idle; }
                    run_task = Some(core.start_connection());
                    let _ = response.send(local_control::response_ok("connection lifecycle restarted"));
                    continue;
                }
                if let GuiCommand::SetConnectionEnabled { enabled, response } = &command {
                    if *enabled {
                        if run_task.is_none() {
                            current_status = ConnectionState::Idle;
                            if let Ok(mut value) = status.lock() { *value = ConnectionState::Idle; }
                            run_task = Some(core.start_connection());
                            let _ = response.send(local_control::response_ok("connection lifecycle resumed"));
                        } else {
                            let _ = response.send(local_control::response_ok("connection lifecycle is already running"));
                        }
                    } else {
                        let _ = core.send_goodbye();
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                        core.reject_pairing();
                        if let Some(task) = run_task.take() {
                            task.abort();
                            let _ = task.await;
                        }
                        if let Ok(mut pairing) = pending_pairing.lock() { *pairing = None; }
                        if let Ok(mut name) = connected_device_name.lock() { *name = None; }
                        if let Ok(mut value) = connected_device_id.lock() { *value = None; }
                        current_status = ConnectionState::Disconnected("Disconnected by you".to_owned());
                        if let Ok(mut value) = status.lock() { *value = current_status.clone(); }
                        let _ = response.send(local_control::response_ok("connection lifecycle stopped"));
                    }
                    continue;
                }
                let previous_push_id = push_state.as_ref().map(|state| state.transfer_id);
                let previous_pull_id = pull_state.as_ref().map(|state| state.transfer_id);
                handle_command(&core, command, &mut push_state, &mut pull_state, &mut list_state, &current_status);
                if let Some(state) = &push_state {
                    if Some(state.transfer_id) != previous_push_id {
                        emit_transfer_started(&app_handle, state.transfer_id, &state.display_path, state.bytes_total);
                    }
                } else if let Some(state) = &pull_state {
                    if Some(state.transfer_id) != previous_pull_id {
                        emit_transfer_started(&app_handle, state.transfer_id, "remote file", state.expected_size.unwrap_or(0));
                    }
                }
            }
            event = events.recv() => match event {
                Ok(event) => {
                    match &event {
                        Event::ShareFileRequested { path } => {
                            queued_phone_pulls.push_back(path.clone());
                            start_next_phone_pull(&core, &mut queued_phone_pulls, &mut pull_state);
                            tracing::info!(remote_path = %path, queued = queued_phone_pulls.len(), "phone share handed to existing pull queue");
                        }
                        Event::NotificationPosted { id, package_name, app_name, title, body, timestamp_unix, app_icon_base64, can_reply, actions } => {
                            let notification = protocol::NotificationPostedData {
                                id: id.clone(), package_name: package_name.clone(), app_name: app_name.clone(),
                                title: title.clone(), body: body.clone(), timestamp_unix: *timestamp_unix,
                                app_icon_base64: app_icon_base64.clone(), can_reply: *can_reply, actions: actions.clone(),
                            };
                            if let Err(error) = notifications.upsert(&notification) { tracing::warn!(%error, "notification cache update failed"); }
                            let preferences = settings.lock().map(|value| value.clone()).unwrap_or_default();
                            show_native_notification(&app_handle, id, app_name, title, body, &preferences);
                        }
                        Event::NotificationDismissed { id } => {
                            if let Err(error) = notifications.remove(id) { tracing::warn!(%error, "notification cache removal failed"); }
                        }
                        Event::NotificationSyncResponse { notifications: snapshot } => {
                            if let Err(error) = notifications.replace_snapshot(snapshot) { tracing::warn!(%error, "notification cache reconciliation failed"); }
                        }
                        Event::PeerIdentityValidated { device_id, fingerprint } => {
                            if let Ok(mut value) = connected_device_id.lock() { *value = Some(*device_id); }
                            apply_device_features(*device_id, &settings, &clipboard_enabled, &clipboard_configured);
                            let source_scope = format!(
                                "{}:{}",
                                device_id,
                                transport::keys::fingerprint_hex(fingerprint),
                            );
                            match productivity.set_source_scope(&source_scope) {
                                Ok(scope_changed) => {
                                    let call_cache_empty = productivity
                                        .call_logs()
                                        .map(|entries| entries.is_empty())
                                        .unwrap_or(true);
                                    let sms_cache_empty = productivity
                                        .sms_threads()
                                        .map(|threads| threads.is_empty())
                                        .unwrap_or(true);
                                    refresh_call_log_on_connected = scope_changed || call_cache_empty;
                                    refresh_sms_threads_on_connected = scope_changed || sms_cache_empty;
                                    refresh_sms_messages = scope_changed || sms_cache_empty;
                                    if scope_changed {
                                        tracing::info!(%device_id, "productivity cache scope changed; requesting fresh phone data");
                                        let _ = app_handle.emit("echo://productivity-cache-reset", ());
                                    }
                                }
                                Err(error) => tracing::warn!(%error, %device_id, "could not validate productivity cache scope"),
                            }
                        }
                        Event::SmsThreadListReceived { threads } => {
                            if let Err(error) = productivity.upsert_sms_threads(threads) {
                                tracing::warn!(%error, "SMS thread cache update failed");
                            } else if !threads.is_empty() {
                                let _ = app_handle.emit("echo://sms-threads-updated", threads);
                            }
                            if refresh_sms_messages {
                                refresh_sms_messages = false;
                                for thread in threads {
                                    queue_runtime_packet(
                                        &command_tx,
                                        Packet::SyncSmsMessagesRequest {
                                            thread_id: thread.thread_id.clone(),
                                            since_timestamp_unix: 0,
                                        },
                                    );
                                }
                            }
                        }
                        Event::SmsMessagesReceived { thread_id, messages } => {
                            if let Err(error) = productivity.upsert_sms_messages(thread_id, messages) {
                                tracing::warn!(%thread_id, %error, "SMS message cache update failed");
                            } else if !messages.is_empty() {
                                let payload = SmsMessagesUpdate {
                                    thread_id: thread_id.clone(),
                                    messages: messages.clone(),
                                };
                                let _ = app_handle.emit("echo://sms-messages-updated", payload);
                                if let Ok(Some(thread)) = productivity.sms_thread(thread_id) {
                                    let _ = app_handle.emit("echo://sms-threads-updated", vec![thread]);
                                }
                            }
                        }
                        Event::SmsReceived { thread_id, message } => {
                            if let Err(error) = productivity.upsert_sms_messages(
                                thread_id,
                                std::slice::from_ref(message),
                            ) {
                                tracing::warn!(%thread_id, %error, "live SMS cache update failed");
                            } else {
                                let payload = SmsMessagesUpdate {
                                    thread_id: thread_id.clone(),
                                    messages: vec![message.clone()],
                                };
                                let _ = app_handle.emit("echo://sms-messages-updated", payload);
                                if let Ok(Some(thread)) = productivity.sms_thread(thread_id) {
                                    let _ = app_handle.emit("echo://sms-threads-updated", vec![thread]);
                                }
                            }
                        }
                        Event::SmsSubscriptionsReceived { subscriptions } => {
                            let _ = app_handle.emit(
                                "echo://sms-subscriptions-updated",
                                subscriptions,
                            );
                        }
                        Event::CallLogEntriesReceived { entries } => {
                            if let Err(error) = productivity.upsert_call_logs(entries) {
                                tracing::warn!(%error, "call-log cache update failed");
                            } else if !entries.is_empty() {
                                let _ = app_handle.emit("echo://call-logs-updated", entries);
                            }
                        }
                        Event::CallLogEntryAdded { entry } => {
                            if let Err(error) = productivity.upsert_call_logs(std::slice::from_ref(entry)) {
                                tracing::warn!(%error, "live call-log cache update failed");
                            } else {
                                let _ = app_handle.emit(
                                    "echo://call-logs-updated",
                                    vec![entry.clone()],
                                );
                            }
                        }
                        Event::DeviceTelemetryReceived { telemetry } => {
                            let _ = app_handle.emit("echo://device-telemetry", telemetry);
                        }
                        Event::DeviceActionResultReceived { action, success, message } => {
                            let _ = app_handle.emit(
                                "echo://quick-action-result",
                                serde_json::json!({
                                    "action": action,
                                    "success": success,
                                    "message": message,
                                }),
                            );
                        }
                        Event::ClipboardUpdateReceived {
                            content_type: protocol::ClipboardType::Text,
                            text: Some(text),
                            ..
                        } => {
                            tracing::info!(characters = text.chars().count(), "phone clipboard packet reached desktop runtime");
                            if !clipboard_enabled.load(Ordering::Relaxed) {
                                tracing::info!("phone clipboard update ignored because sync is disabled");
                                continue;
                            }
                            if let Ok(mut value) = clipboard_suppression.lock() {
                                *value = Some(text.clone());
                            }
                            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text.clone())) {
                                Ok(()) => {
                                    tracing::info!("phone clipboard text written to Windows clipboard");
                                    let _ = app_handle.emit("echo://clipboard-received", ());
                                }
                                Err(error) => {
                                    if let Ok(mut value) = clipboard_suppression.lock() {
                                        *value = None;
                                    }
                                    tracing::warn!(%error, "could not update Windows clipboard");
                                }
                            }
                        }
                        _ => {}
                    }
                    if let Event::PeerIdentityValidated { device_id, .. } = &event {
                        if let Ok(mut name) = connected_device_name.lock() {
                            *name = core.trusted_device_name(*device_id);
                        }
                    }
                    if let Event::DeviceInfoReceived { device_id, name, .. } = &event {
                        let name = name.trim();
                        if !name.is_empty() {
                            core.update_trusted_device_name(*device_id, name);
                            if let Ok(mut connected_name) = connected_device_name.lock() {
                                *connected_name = Some(name.to_owned());
                            }
                        }
                    }
                    if let Event::StateChanged { to, .. } = &event {
                        current_status = to.clone();
                        if let Ok(mut value) = status.lock() { *value = to.clone(); }
                        if matches!(to, ConnectionState::Connected) {
                            if refresh_call_log_on_connected {
                                refresh_call_log_on_connected = false;
                                queue_runtime_packet(
                                    &command_tx,
                                    Packet::SyncCallLogRequest {
                                        since_timestamp_unix: 0,
                                    },
                                );
                            }
                            if refresh_sms_threads_on_connected {
                                refresh_sms_threads_on_connected = false;
                                queue_runtime_packet(
                                    &command_tx,
                                    Packet::SyncSmsThreadsRequest {
                                        since_timestamp_unix: 0,
                                    },
                                );
                            }
                        }
                    } else if let Event::Disconnected { reason } = &event {
                        current_status = ConnectionState::Disconnected(reason.clone());
                        if let Ok(mut value) = status.lock() { *value = current_status.clone(); }
                        if let Ok(mut name) = connected_device_name.lock() { *name = None; }
                        if let Ok(mut value) = connected_device_id.lock() { *value = None; }
                        queued_phone_pulls.clear();
                    }
                    apply_push_event(&core, &event, &mut push_state);
                    if let Some(progress) = push_progress_event(&event, &push_state) {
                        emit_event(
                            &app_handle,
                            &progress,
                            &pending_pairing,
                            telemetry_logs_enabled,
                        );
                        broadcast_event(&subscribers, &progress);
                    }
                    apply_pull_event(&event, &mut pull_state);
                    start_next_phone_pull(&core, &mut queued_phone_pulls, &mut pull_state);
                    apply_list_event(&event, &mut list_state);
                    emit_event(
                        &app_handle,
                        &event,
                        &pending_pairing,
                        telemetry_logs_enabled,
                    );
                    broadcast_event(&subscribers, &event);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    emit_log(&app_handle, format!("Event stream lagged; skipped {skipped} events."));
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }
}

fn start_next_phone_pull(
    core: &EchoApp,
    queued_phone_pulls: &mut VecDeque<String>,
    pull_state: &mut Option<PullState>,
) {
    if pull_state.is_some() {
        return;
    }
    while let Some(path) = queued_phone_pulls.pop_front() {
        let (response, _ignored) = std_mpsc::channel();
        start_pull(core, path.clone(), None, response, pull_state, false);
        if pull_state.is_some() {
            break;
        }
        tracing::warn!(remote_path = %path, "queued phone share could not be started");
    }
}

fn apply_device_features(
    device_id: uuid::Uuid,
    settings: &Arc<Mutex<DesktopSettings>>,
    clipboard_enabled: &Arc<AtomicBool>,
    clipboard_configured: &Arc<AtomicBool>,
) {
    let Ok(mut preferences) = settings.lock() else {
        tracing::warn!(%device_id, "could not lock settings while applying device features");
        return;
    };
    let key = device_id.to_string();
    let features = preferences
        .device_features
        .entry(key)
        .or_insert_with(DeviceFeatureSettings::default)
        .clone();
    preferences.notifications_sync = features.notifications_sync;
    preferences.messages = features.messages;
    preferences.calls = features.calls;
    preferences.files = features.files;
    preferences.audio = features.audio;
    clipboard_enabled.store(features.clipboard_sync, Ordering::Relaxed);
    clipboard_configured.store(true, Ordering::Relaxed);
    if let Err(error) = persist_clipboard_sync_setting(features.clipboard_sync) {
        tracing::warn!(%device_id, %error, "could not persist active device clipboard setting");
    }
    if let Err(error) = crate::storage::persist_desktop_settings(&preferences) {
        tracing::warn!(%device_id, %error, "could not persist active device feature settings");
    }
}

fn queue_runtime_packet(
    command_tx: &tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    packet: Packet,
) {
    let (response, _ignored) = std_mpsc::channel();
    let _ = command_tx.send(GuiCommand::Control {
        command: ControlCommand::SendPacket { packet },
        response,
    });
}

pub(crate) fn start_control_server(
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    subscribers: Subscribers,
    cli_control_enabled: Arc<AtomicBool>,
) -> std::io::Result<thread::JoinHandle<()>> {
    let listener = std::net::TcpListener::bind(local_control::CONTROL_ADDR)?;
    let auth_token = local_control::register_owner("desktop-gui")?;
    Ok(thread::Builder::new()
        .name("echo-gui-control".to_owned())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let command_tx = command_tx.clone();
                let subscribers = subscribers.clone();
                let auth_token = auth_token.clone();
                let cli_control_enabled = cli_control_enabled.clone();
                let _ = thread::spawn(move || {
                    handle_control_stream(stream, command_tx, subscribers, &auth_token, &cli_control_enabled)
                });
            }
        })?)
}

pub(crate) fn handle_control_stream(
    mut stream: std::net::TcpStream,
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    subscribers: Subscribers,
    auth_token: &str,
    cli_control_enabled: &AtomicBool,
) {
    let mut line = String::new();
    let response = match stream.try_clone() {
        Ok(clone) => match std::io::BufReader::new(clone)
            .take(local_control::MAX_CONTROL_LINE_BYTES as u64 + 1)
            .read_line(&mut line)
        {
            Ok(0) => local_control::response_err("empty command"),
            Ok(_) if line.len() > local_control::MAX_CONTROL_LINE_BYTES => {
                local_control::response_err("control command exceeds maximum size")
            }
            Ok(_) if !cli_control_enabled.load(Ordering::Relaxed) => {
                local_control::response_err("local CLI control is disabled in Settings")
            }
            Ok(_) => match local_control::parse_authenticated_line(&line) {
                Ok((token, _command_line)) if token != auth_token => {
                    local_control::response_err("control authentication failed")
                }
                Ok((_token, command_line)) => match ControlCommand::parse_request(command_line) {
                    Ok((_request_id, ControlCommand::Subscribe)) => {
                        handle_subscription(stream, subscribers);
                        return;
                    }
                    Ok((request_id, command)) => {
                        let response = match command {
                            ControlCommand::Ping => local_control::response_ok("desktop-gui"),
                            command => {
                                let (response_tx, response_rx) = std_mpsc::channel();
                                if command_tx
                                    .send(GuiCommand::Control {
                                        command,
                                        response: response_tx,
                                    })
                                    .is_err()
                                {
                                    local_control::response_err(
                                        "desktop GUI command loop is unavailable",
                                    )
                                } else {
                                    response_rx.recv().unwrap_or_else(|_| {
                                        local_control::response_err(
                                            "desktop GUI command loop is unavailable",
                                        )
                                    })
                                }
                            }
                        };
                        request_id.map_or(response.clone(), |id| correlate_response(&response, &id))
                    }
                    Err(error) => local_control::response_err(&error),
                },
                Err(error) => local_control::response_err(&error),
            },
            Err(error) => local_control::response_err(&format!("read failed: {error}")),
        },
        Err(error) => local_control::response_err(&format!("clone failed: {error}")),
    };
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

pub(crate) fn correlate_response(response: &str, request_id: &str) -> String {
    let message = local_control::decode_response_message(response)
        .unwrap_or_else(|| "malformed GUI response".to_owned());
    let message = format!("request_id={request_id} {message}");
    if response.starts_with("OK\t") {
        local_control::response_ok(&message)
    } else {
        local_control::response_err(&message)
    }
}

pub(crate) fn handle_subscription(mut stream: std::net::TcpStream, subscribers: Subscribers) {
    // A bounded queue prevents a stalled CLI subscriber from growing memory
    // without limit. A slow subscriber is removed once its queue is full.
    let (event_tx, event_rx) = std_mpsc::sync_channel(256);
    if let Ok(mut values) = subscribers.lock() {
        values.push(event_tx);
    }
    let _ = stream.write_all(local_control::response_ok("subscribed").as_bytes());
    let _ = stream.flush();
    while let Ok(line) = event_rx.recv() {
        if stream
            .write_all(line.as_bytes())
            .and_then(|_| stream.flush())
            .is_err()
        {
            break;
        }
    }
}

pub(crate) fn handle_command(
    core: &EchoApp,
    command: GuiCommand,
    push_state: &mut Option<PushState>,
    pull_state: &mut Option<PullState>,
    list_state: &mut Option<ListState>,
    status: &ConnectionState,
) {
    let requires_phone = match &command {
        GuiCommand::Control { command, .. } => matches!(
            command,
            ControlCommand::List { .. }
                | ControlCommand::Thumbnail { .. }
                | ControlCommand::Push { .. }
                | ControlCommand::Pull { .. }
                | ControlCommand::TransferPause { .. }
                | ControlCommand::TransferResume { .. }
                | ControlCommand::TransferCancel { .. }
                | ControlCommand::SendPacket { .. }
        ),
        GuiCommand::PushBytes { .. } => true,
        GuiCommand::StartPull { .. } => true,
        GuiCommand::TransferControl { .. } => true,
        GuiCommand::RestartConnection { .. } => false,
        GuiCommand::ConnectDevice { .. } => false,
        GuiCommand::SetConnectionEnabled { .. } => false,
    };
    if requires_phone && !matches!(status, ConnectionState::Connected) {
        let response = match command {
            GuiCommand::Control { response, .. }
            | GuiCommand::PushBytes { response, .. }
            | GuiCommand::StartPull { response, .. }
            | GuiCommand::TransferControl { response, .. }
            | GuiCommand::ConnectDevice { response, .. }
            | GuiCommand::RestartConnection { response }
            | GuiCommand::SetConnectionEnabled { response, .. } => response,
        };
        let _ = response.send(local_control::response_err(&format!(
            "phone is not actively connected; state={}",
            state_text(status)
        )));
        return;
    }
    match command {
        GuiCommand::ConnectDevice { response, .. } => {
            let _ = response.send(local_control::response_err(
                "targeted connection must be handled by the runtime",
            ));
        }
        GuiCommand::RestartConnection { response } => {
            let _ = response.send(local_control::response_err(
                "connection restart must be handled by the runtime",
            ));
        }
        GuiCommand::SetConnectionEnabled { response, .. } => {
            let _ = response.send(local_control::response_err(
                "connection toggle must be handled by the runtime",
            ));
        }
        GuiCommand::PushBytes {
            bytes,
            remote_path,
            response,
        } => start_push_bytes(core, remote_path, bytes, response, push_state),
        GuiCommand::StartPull {
            remote_path,
            local_path,
            response,
        } => start_pull(core, remote_path, local_path, response, pull_state, false),
        GuiCommand::TransferControl { action, response } => {
            control_transfer(core, action, push_state, pull_state, response)
        }
        GuiCommand::Control { command, response } => match command {
            ControlCommand::Status => {
                let _ = response.send(local_control::response_ok(&format!(
                    "owner=desktop-gui control={} state={}",
                    local_control::CONTROL_PROTOCOL_VERSION,
                    state_text(status)
                )));
            }
            ControlCommand::List { path } => start_list(core, path, response, list_state),
            ControlCommand::Thumbnail {
                path,
                max_dimension,
            } => send_packet_response(
                core,
                Packet::RequestThumbnail {
                    path,
                    max_dimension,
                },
                response,
                "thumbnail requested",
            ),
            ControlCommand::SendPacket { packet } => {
                send_packet_response(core, packet, response, "packet sent")
            }
            ControlCommand::Push {
                path,
                remote_path,
                wait_for_completion,
            } => start_push(
                core,
                &path,
                remote_path,
                response,
                push_state,
                wait_for_completion,
            ),
            ControlCommand::Pull {
                remote_path,
                local_path,
                wait_for_completion,
            } => start_pull(
                core,
                remote_path,
                local_path,
                response,
                pull_state,
                wait_for_completion,
            ),
            ControlCommand::TransferStatus { transfer_id } => {
                report_transfer_status(transfer_id, push_state, pull_state, response)
            }
            ControlCommand::TransferPause { transfer_id } => control_transfer_for_id(
                core,
                transfer_id,
                TransferAction::Pause,
                push_state,
                pull_state,
                response,
            ),
            ControlCommand::TransferResume { transfer_id } => control_transfer_for_id(
                core,
                transfer_id,
                TransferAction::Resume,
                push_state,
                pull_state,
                response,
            ),
            ControlCommand::TransferCancel { transfer_id } => control_transfer_for_id(
                core,
                transfer_id,
                TransferAction::Cancel,
                push_state,
                pull_state,
                response,
            ),
            ControlCommand::PairConfirm => {
                core.confirm_pairing();
                let _ = response.send(local_control::response_ok("pairing confirmed"));
            }
            ControlCommand::PairReject => {
                core.reject_pairing();
                let _ = response.send(local_control::response_ok("pairing rejected"));
            }
            ControlCommand::Ping => {
                let _ = response.send(local_control::response_ok("desktop-gui"));
            }
            ControlCommand::Subscribe => {
                let _ = response.send(local_control::response_err(
                    "subscribe is a streaming command",
                ));
            }
            ControlCommand::Shutdown => {
                let _ = response.send(local_control::response_err("close the GUI to stop Echo"));
            }
        },
    }
}

pub(crate) fn send_packet_response(
    core: &EchoApp,
    packet: Packet,
    response: std_mpsc::Sender<String>,
    label: &str,
) {
    let result = core.send_packet(packet);
    let _ = response.send(match result {
        Ok(()) => local_control::response_ok(label),
        Err(error) => local_control::response_err(&format!("command failed: {error}")),
    });
}

pub(crate) fn report_transfer_status(
    transfer_id: Uuid,
    push_state: &Option<PushState>,
    pull_state: &Option<PullState>,
    response: std_mpsc::Sender<String>,
) {
    if let Some(state) = push_state
        .as_ref()
        .filter(|state| state.transfer_id == transfer_id)
    {
        let phase = if state.paused { "paused" } else { "active" };
        let _ = response.send(local_control::response_ok(&format!(
            "transfer_id={transfer_id} kind=push state={phase} bytes_done={} bytes_total={}",
            state.bytes_sent, state.bytes_total
        )));
    } else if let Some(state) = pull_state
        .as_ref()
        .filter(|state| state.transfer_id == transfer_id)
    {
        let phase = if state.paused { "paused" } else { "active" };
        let _ = response.send(local_control::response_ok(&format!(
            "transfer_id={transfer_id} kind=pull state={phase} bytes_total={}",
            state.expected_size.unwrap_or(0)
        )));
    } else {
        let _ = response.send(local_control::response_err(
            "transfer not found or already terminal",
        ));
    }
}

pub(crate) fn control_transfer_for_id(
    core: &EchoApp,
    transfer_id: Uuid,
    action: TransferAction,
    push_state: &mut Option<PushState>,
    pull_state: &mut Option<PullState>,
    response: std_mpsc::Sender<String>,
) {
    let matches_push = push_state
        .as_ref()
        .is_some_and(|state| state.transfer_id == transfer_id);
    let matches_pull = pull_state
        .as_ref()
        .is_some_and(|state| state.transfer_id == transfer_id);
    if !matches_push && !matches_pull {
        let _ = response.send(local_control::response_err(
            "transfer not found or already terminal",
        ));
        return;
    }
    control_transfer(core, action, push_state, pull_state, response);
}

pub(crate) fn start_list(
    core: &EchoApp,
    path: String,
    response: std_mpsc::Sender<String>,
    list_state: &mut Option<ListState>,
) {
    if list_state.is_some() {
        let _ = response.send(local_control::response_err(
            "another directory listing is already in progress",
        ));
        return;
    }
    if let Err(error) = core.send_packet(Packet::ListDirectory { path: path.clone() }) {
        let _ = response.send(local_control::response_err(&format!(
            "list request failed: {error}"
        )));
        return;
    }
    *list_state = Some(ListState {
        path,
        owner_response: Some(response),
    });
}

pub(crate) fn apply_list_event(event: &Event, list_state: &mut Option<ListState>) {
    let Some(state) = list_state.as_mut() else {
        return;
    };
    match event {
        Event::DirectoryListingReceived { path, entries } if path == &state.path => {
            let response = match serde_json::to_string(entries) {
                Ok(payload) if payload.len() <= local_control::MAX_CONTROL_LINE_BYTES => {
                    local_control::response_ok(&format!("listing={payload}"))
                }
                Ok(_) => {
                    local_control::response_err("directory listing exceeds control response size")
                }
                Err(error) => {
                    local_control::response_err(&format!("could not encode listing: {error}"))
                }
            };
            if let Some(sender) = state.owner_response.take() {
                let _ = sender.send(response);
            }
            *list_state = None;
        }
        Event::ErrorReceived { message } if message.starts_with("list directory failed for ") => {
            if let Some(sender) = state.owner_response.take() {
                let _ = sender.send(local_control::response_err(message));
            }
            *list_state = None;
        }
        Event::Disconnected { reason } => {
            if let Some(sender) = state.owner_response.take() {
                let _ = sender.send(local_control::response_err(&format!(
                    "list failed: phone disconnected: {reason}"
                )));
            }
            *list_state = None;
        }
        _ => {}
    }
}
