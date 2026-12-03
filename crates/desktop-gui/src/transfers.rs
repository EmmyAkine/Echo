//! File transfer state machines and filesystem helpers.
//!
//! These functions are kept together so their responsibility is visible to
//! contributors without requiring them to read the application bootstrap.

use super::*;
use crate::storage::load_desktop_settings;

pub(crate) fn start_push(
    core: &EchoApp,
    path: &Path,
    remote_path: String,
    response: std_mpsc::Sender<String>,
    push_state: &mut Option<PushState>,
    wait_for_completion: bool,
) {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => {
            let _ = response.send(local_control::response_err(
                "push source is not a file; specify a local file path",
            ));
            return;
        }
        Err(error) => {
            let _ = response.send(local_control::response_err(&format!(
                "push failed to read local file: {error}"
            )));
            return;
        }
    };
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) => {
            let _ = response.send(local_control::response_err(&format!(
                "push failed to open local file: {error}"
            )));
            return;
        }
    };
    let display_path = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "upload.bin".to_owned());
    let remote_path = if remote_path.trim().is_empty() {
        format!("/storage/emulated/0/Download/Echo Phone Files/{display_path}")
    } else {
        remote_path
    };
    start_push_source(
        core,
        remote_path,
        None,
        Some(file),
        metadata.len(),
        response,
        push_state,
        wait_for_completion,
    );
}

pub(crate) fn start_push_bytes(
    core: &EchoApp,
    display_path: String,
    bytes: Vec<u8>,
    response: std_mpsc::Sender<String>,
    push_state: &mut Option<PushState>,
) {
    let bytes_total = bytes.len() as u64;
    start_push_source(
        core,
        display_path,
        Some(bytes),
        None,
        bytes_total,
        response,
        push_state,
        true,
    );
}

pub(crate) fn start_push_source(
    core: &EchoApp,
    display_path: String,
    bytes: Option<Vec<u8>>,
    file: Option<File>,
    bytes_total: u64,
    response: std_mpsc::Sender<String>,
    push_state: &mut Option<PushState>,
    wait_for_completion: bool,
) {
    if push_state.is_some() {
        let _ = response.send(local_control::response_err(
            "another file transfer is already in progress",
        ));
        return;
    }
    let mut response = Some(response);
    let mut state = PushState {
        transfer_id: Uuid::new_v4(),
        display_path,
        bytes,
        file,
        bytes_total,
        next_sequence: 0,
        acked_sequence: 0,
        bytes_sent: 0,
        accepted: false,
        complete_sent: false,
        paused: false,
        owner_response: if wait_for_completion {
            response.take()
        } else {
            None
        },
    };
    match core.send_transfer_packet(Packet::FileOffer {
        transfer_id: state.transfer_id,
        path: state.display_path.clone(),
        size_bytes: state.bytes_total,
    }) {
        Ok(()) => {
            if !wait_for_completion {
                let _ = response.take().expect("background response sender").send(
                    local_control::response_ok(&format!(
                        "transfer_id={} state=running push started",
                        state.transfer_id
                    )),
                );
            }
            *push_state = Some(state);
        }
        Err(error) => {
            if let Some(sender) = state.owner_response.take().or_else(|| response.take()) {
                let _ = sender.send(local_control::response_err(&format!(
                    "push offer failed: {error}"
                )));
            }
        }
    }
}

pub(crate) fn default_download_dir() -> PathBuf {
    if let Some(path) = load_desktop_settings().received_files_location {
        return PathBuf::from(path);
    }
    let downloads = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Downloads");
    downloads.join("Echo Phone Downloads")
}

pub(crate) fn incoming_receive_dir() -> PathBuf {
    if let Some(path) = load_desktop_settings().received_files_location {
        return PathBuf::from(path);
    }
    std::env::var_os("ECHO_RECEIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .map(|path| PathBuf::from(path).join("Echo").join("received"))
                .unwrap_or_else(|| std::env::temp_dir().join("Echo").join("received"))
        })
}

pub(crate) fn collision_free_destination(directory: &Path, name: &Path) -> PathBuf {
    let stem = name
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "download".to_owned());
    let extension = name
        .extension()
        .map(|value| format!(".{}", value.to_string_lossy()))
        .unwrap_or_default();
    let candidate = directory.join(name);
    if !candidate.exists() {
        return candidate;
    }
    for index in 1..=10_000 {
        let candidate = directory.join(format!("{stem} ({index}){extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    directory.join(format!("{stem} ({}){extension}", Uuid::new_v4()))
}

pub(crate) fn start_pull(
    core: &EchoApp,
    remote_path: String,
    local_path: Option<PathBuf>,
    response: std_mpsc::Sender<String>,
    pull_state: &mut Option<PullState>,
    wait_for_completion: bool,
) {
    if remote_path.trim().is_empty() {
        let _ = response.send(local_control::response_err("pull requires a remote path"));
        return;
    }
    if pull_state.is_some() {
        let _ = response.send(local_control::response_err(
            "another pull is already in progress",
        ));
        return;
    }
    let local_dir = local_path.unwrap_or_else(default_download_dir);
    if let Err(error) = std::fs::create_dir_all(&local_dir) {
        let _ = response.send(local_control::response_err(&format!(
            "pull failed to prepare local directory: {error}"
        )));
        return;
    }
    let transfer_id = Uuid::new_v4();
    match core.send_transfer_packet(Packet::FileRequest {
        transfer_id,
        path: remote_path.clone(),
    }) {
        Ok(()) => {
            *pull_state = Some(PullState {
                transfer_id,
                local_dir,
                source_path: None,
                expected_size: None,
                paused: false,
                owner_response: if wait_for_completion {
                    Some(response)
                } else {
                    let _ = response.send(local_control::response_ok(&format!(
                        "transfer_id={transfer_id} state=running pull started"
                    )));
                    None
                },
            });
        }
        Err(error) => {
            let _ = response.send(local_control::response_err(&format!(
                "pull request failed: {error}"
            )));
        }
    }
}

pub(crate) fn control_transfer(
    core: &EchoApp,
    action: TransferAction,
    push_state: &mut Option<PushState>,
    pull_state: &mut Option<PullState>,
    response: std_mpsc::Sender<String>,
) {
    match action {
        TransferAction::Pause => {
            if let Some(state) = push_state.as_mut() {
                state.paused = true;
                let _ = response.send(local_control::response_ok("transfer paused"));
            } else if let Some(state) = pull_state.as_mut() {
                match core.send_transfer_packet(Packet::FilePause {
                    transfer_id: state.transfer_id,
                }) {
                    Ok(()) => {
                        state.paused = true;
                        let _ = response.send(local_control::response_ok("transfer paused"));
                    }
                    Err(error) => {
                        let _ = response.send(local_control::response_err(&format!(
                            "pause failed: {error}"
                        )));
                    }
                }
            } else {
                let _ = response.send(local_control::response_err("no transfer is in progress"));
            }
        }
        TransferAction::Resume => {
            if let Some(state) = push_state.as_mut() {
                state.paused = false;
                match pump_push(core, state) {
                    Ok(()) => {
                        let _ = response.send(local_control::response_ok("transfer resumed"));
                    }
                    Err(error) => {
                        let _ = response.send(local_control::response_err(&error));
                    }
                }
            } else if let Some(state) = pull_state.as_mut() {
                match core.send_transfer_packet(Packet::FileResume {
                    transfer_id: state.transfer_id,
                }) {
                    Ok(()) => {
                        state.paused = false;
                        let _ = response.send(local_control::response_ok("transfer resumed"));
                    }
                    Err(error) => {
                        let _ = response.send(local_control::response_err(&format!(
                            "resume failed: {error}"
                        )));
                    }
                }
            } else {
                let _ = response.send(local_control::response_err("no transfer is in progress"));
            }
        }
        TransferAction::Cancel => {
            if let Some(mut state) = push_state.take() {
                let _ = core.send_transfer_packet(Packet::FileCancel {
                    transfer_id: state.transfer_id,
                    reason: "canceled by desktop user".to_owned(),
                });
                respond_push(&mut state, local_control::response_err("transfer canceled"));
                let _ = response.send(local_control::response_ok("transfer canceled"));
            } else if let Some(mut state) = pull_state.take() {
                let _ = core.send_transfer_packet(Packet::FileCancel {
                    transfer_id: state.transfer_id,
                    reason: "canceled by desktop user".to_owned(),
                });
                if let Some(source_path) = &state.source_path {
                    cleanup_pull_source(source_path);
                }
                respond_pull(&mut state, local_control::response_err("transfer canceled"));
                let _ = response.send(local_control::response_ok("transfer canceled"));
            } else {
                let _ = response.send(local_control::response_err("no transfer is in progress"));
            }
        }
    }
}

pub(crate) fn apply_push_event(core: &EchoApp, event: &Event, push_state: &mut Option<PushState>) {
    let Some(state) = push_state.as_mut() else {
        return;
    };
    match event {
        Event::FileAcceptReceived { transfer_id } if *transfer_id == state.transfer_id => {
            state.accepted = true;
            if let Err(reason) = pump_push(core, state) {
                respond_push(state, local_control::response_err(&reason));
                *push_state = None;
            }
        }
        Event::FileChunkAckReceived {
            transfer_id,
            sequence,
        } if *transfer_id == state.transfer_id => {
            state.acked_sequence = state.acked_sequence.max(sequence + 1);
            if let Err(reason) = pump_push(core, state) {
                respond_push(state, local_control::response_err(&reason));
                *push_state = None;
            }
        }
        Event::FileRejectReceived {
            transfer_id,
            reason,
        }
        | Event::FileCancelReceived {
            transfer_id,
            reason,
        } if *transfer_id == state.transfer_id => {
            respond_push(
                state,
                local_control::response_err(&format!("push rejected: {reason}")),
            );
            *push_state = None;
        }
        Event::TransferComplete { transfer_id } if *transfer_id == state.transfer_id => {
            respond_push(state, local_control::response_ok("push complete"));
            *push_state = None;
        }
        Event::TransferFailed {
            transfer_id,
            reason,
        } if *transfer_id == state.transfer_id => {
            respond_push(
                state,
                local_control::response_err(&format!("push failed: {reason}")),
            );
            *push_state = None;
        }
        Event::Disconnected { reason } => {
            respond_push(
                state,
                local_control::response_err(&format!("push failed: phone disconnected: {reason}")),
            );
            *push_state = None;
        }
        _ => {}
    }
}

pub(crate) fn push_progress_event(event: &Event, push_state: &Option<PushState>) -> Option<Event> {
    let state = push_state.as_ref()?;
    let event_transfer_id = match event {
        Event::FileAcceptReceived { transfer_id }
        | Event::FileChunkAckReceived { transfer_id, .. } => transfer_id,
        _ => return None,
    };
    if *event_transfer_id != state.transfer_id {
        return None;
    }
    Some(Event::TransferProgress {
        transfer_id: state.transfer_id,
        bytes_done: state.bytes_sent,
        bytes_total: state.bytes_total,
    })
}

pub(crate) fn apply_pull_event(event: &Event, pull_state: &mut Option<PullState>) {
    let Some(state) = pull_state.as_mut() else {
        return;
    };
    match event {
        Event::FileOfferReceived {
            transfer_id,
            path,
            size_bytes,
        } if *transfer_id == state.transfer_id => {
            let name = Path::new(path)
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "download.bin".to_owned());
            state.source_path = Some(incoming_receive_dir().join(name));
            state.expected_size = Some(*size_bytes);
        }
        Event::TransferComplete { transfer_id } if *transfer_id == state.transfer_id => {
            let Some(source_path) = state.source_path.take() else {
                respond_pull(
                    state,
                    local_control::response_err("pull completed without a received file"),
                );
                *pull_state = None;
                return;
            };
            if let Some(expected_size) = state.expected_size {
                match std::fs::metadata(&source_path) {
                    Ok(metadata) if metadata.len() == expected_size => {}
                    Ok(metadata) => {
                        cleanup_pull_source(&source_path);
                        respond_pull(
                            state,
                            local_control::response_err(&format!(
                                "pull received {} bytes, expected {}",
                                metadata.len(),
                                expected_size
                            )),
                        );
                        *pull_state = None;
                        return;
                    }
                    Err(error) => {
                        cleanup_pull_source(&source_path);
                        respond_pull(
                            state,
                            local_control::response_err(&format!(
                                "pull could not verify received file: {error}"
                            )),
                        );
                        *pull_state = None;
                        return;
                    }
                }
            }
            let Some(name) = source_path.file_name().map(|value| value.to_owned()) else {
                cleanup_pull_source(&source_path);
                respond_pull(
                    state,
                    local_control::response_err("pull received an invalid filename"),
                );
                *pull_state = None;
                return;
            };
            let destination = collision_free_destination(&state.local_dir, Path::new(&name));
            match std::fs::rename(&source_path, &destination) {
                Ok(()) => match std::fs::metadata(&destination) {
                    Ok(metadata)
                        if state
                            .expected_size
                            .map_or(true, |size| metadata.len() == size) =>
                    {
                        let _ = std::fs::remove_dir(incoming_receive_dir());
                        respond_pull(
                            state,
                            local_control::response_ok(&format!(
                                "pull complete: {}",
                                destination.display()
                            )),
                        );
                    }
                    Ok(metadata) => {
                        let _ = std::fs::remove_file(&destination);
                        respond_pull(
                            state,
                            local_control::response_err(&format!(
                                "pull destination verification failed: {} bytes",
                                metadata.len()
                            )),
                        );
                    }
                    Err(error) => respond_pull(
                        state,
                        local_control::response_err(&format!(
                            "pull destination verification failed: {error}"
                        )),
                    ),
                },
                Err(error) => {
                    cleanup_pull_source(&source_path);
                    respond_pull(
                        state,
                        local_control::response_err(&format!(
                            "pull failed to save {}: {error}",
                            destination.display()
                        )),
                    );
                }
            }
            *pull_state = None;
        }
        Event::FileRejectReceived {
            transfer_id,
            reason,
        }
        | Event::FileCancelReceived {
            transfer_id,
            reason,
        } if *transfer_id == state.transfer_id => {
            if let Some(source_path) = &state.source_path {
                cleanup_pull_source(source_path);
            }
            respond_pull(
                state,
                local_control::response_err(&format!("pull failed: {reason}")),
            );
            *pull_state = None;
        }
        Event::TransferFailed {
            transfer_id,
            reason,
        } if *transfer_id == state.transfer_id => {
            if let Some(source_path) = &state.source_path {
                cleanup_pull_source(source_path);
            }
            respond_pull(
                state,
                local_control::response_err(&format!("pull failed: {reason}")),
            );
            *pull_state = None;
        }
        Event::Disconnected { reason } => {
            if let Some(source_path) = &state.source_path {
                cleanup_pull_source(source_path);
            }
            respond_pull(
                state,
                local_control::response_err(&format!("pull failed: phone disconnected: {reason}")),
            );
            *pull_state = None;
        }
        _ => {}
    }
}

pub(crate) fn respond_pull(state: &mut PullState, response: String) {
    if let Some(sender) = state.owner_response.take() {
        let _ = sender.send(augment_transfer_response(state.transfer_id, response));
    }
}

pub(crate) fn cleanup_pull_source(source_path: &Path) {
    let _ = std::fs::remove_file(source_path);
    let _ = std::fs::remove_file(source_path.with_extension("echo-part"));
    if let Some(parent) = source_path.parent() {
        let _ = std::fs::remove_dir(parent);
    }
}

pub(crate) fn pump_push(core: &EchoApp, state: &mut PushState) -> Result<(), String> {
    if !state.accepted || state.complete_sent || state.paused {
        return Ok(());
    }
    let total = state.bytes_total.div_ceil(MAX_CHUNK_SIZE as u64) as u32;
    while state.next_sequence < total
        && state.next_sequence.saturating_sub(state.acked_sequence) < 8
    {
        let start = state.next_sequence as usize * MAX_CHUNK_SIZE;
        let remaining = state.bytes_total.saturating_sub(start as u64) as usize;
        let chunk_len = remaining.min(MAX_CHUNK_SIZE);
        let data = if let Some(bytes) = &state.bytes {
            bytes[start..start + chunk_len].to_vec()
        } else if let Some(file) = state.file.as_mut() {
            let mut data = vec![0u8; chunk_len];
            file.seek(SeekFrom::Start(start as u64))
                .and_then(|_| file.read_exact(&mut data))
                .map_err(|error| format!("push failed while reading local file: {error}"))?;
            data
        } else {
            return Err("push has no local file source".to_owned());
        };
        if core
            .send_transfer_packet(Packet::FileChunk {
                transfer_id: state.transfer_id,
                sequence: state.next_sequence,
                data,
            })
            .is_err()
        {
            return Err("push failed while sending a file chunk".to_owned());
        }
        state.bytes_sent = (state.bytes_sent + chunk_len as u64).min(state.bytes_total);
        state.next_sequence += 1;
    }
    if state.acked_sequence == total && !state.complete_sent {
        core.send_transfer_packet(Packet::FileComplete {
            transfer_id: state.transfer_id,
        })
        .map_err(|error| format!("push failed while completing transfer: {error}"))?;
        state.complete_sent = true;
    }
    Ok(())
}

pub(crate) fn respond_push(state: &mut PushState, response: String) {
    if let Some(sender) = state.owner_response.take() {
        let _ = sender.send(augment_transfer_response(state.transfer_id, response));
    }
}

pub(crate) fn augment_transfer_response(transfer_id: Uuid, response: String) -> String {
    let message =
        local_control::decode_response_message(&response).unwrap_or_else(|| response.clone());
    let state = if response.starts_with("OK\t") {
        "completed"
    } else if message.to_ascii_lowercase().contains("cancel") {
        "canceled"
    } else {
        "failed"
    };
    let message = format!("transfer_id={transfer_id} state={state} {message}");
    if response.starts_with("OK\t") {
        local_control::response_ok(&message)
    } else {
        local_control::response_err(&message)
    }
}
