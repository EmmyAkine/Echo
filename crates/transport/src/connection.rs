// TLS connection handling for the phone role.
//
// Discovery and socket setup remain in phone.rs; this module owns the
// post-accept handshake, trust gate, packet loop, and live event forwarding.

use super::*;

pub(crate) async fn accept_phone_connection(
    stream: tokio::net::TcpStream,
    peer: std::net::SocketAddr,
    is_control: bool,
    tls: Arc<ServerConfig>,
    stop: Arc<Notify>,
    peer_disconnect: Option<Arc<Notify>>,
    status: Option<StatusSink>,
    pairing: PairingContext,
    pairing_mode: Arc<PairingMode>,
    thumbnail_provider: Option<ThumbnailProvider>,
    productivity_provider: Option<Arc<ProductivityProvider>>,
    share_requests: Option<Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<String>>>>,
) {
    tracing::info!(%peer, "accepted TCP connection");
    let acceptor = tokio_rustls::TlsAcceptor::from(tls);
    let tls_stream = match acceptor.accept(stream).await {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!(error = %error, %peer, "TLS accept/handshake failed");
            return;
        }
    };
    tracing::info!(%peer, "TLS handshake complete");
    let unified = tokio_rustls::TlsStream::Server(tls_stream);
    handle_phone_connection(
        unified,
        is_control,
        stop,
        peer_disconnect,
        &status,
        &pairing,
        pairing_mode,
        thumbnail_provider,
        productivity_provider,
        share_requests,
    )
    .await;
}

/// Serve one manager-initiated TLS connection from the phone side: run the M13
/// trust gate on the peer's cert fingerprint, then send `Hello`, reply `Pong`
/// to heartbeats, and send a clean `Goodbye` on shutdown.
///
/// `stream` is already TLS-wrapped (`TlsStream<TcpStream>`) by the caller —
/// the framing/message code never sees plaintext.
pub(crate) async fn handle_phone_connection(
    stream: tokio_rustls::TlsStream<tokio::net::TcpStream>,
    is_control: bool,
    stop: Arc<Notify>,
    peer_disconnect: Option<Arc<Notify>>,
    status: &Option<StatusSink>,
    pairing: &PairingContext,
    pairing_mode: Arc<PairingMode>,
    thumbnail_provider: Option<ThumbnailProvider>,
    productivity_provider: Option<Arc<ProductivityProvider>>,
    share_requests: Option<Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<String>>>>,
) {
    // Milestone 13: before any `Hello`, get the peer's cert fingerprint from
    // the completed TLS session and check the trust store. The phone side
    // surfaces the pairing prompt through the status sink (the on-screen dev
    // log / Android EchoStatusListener); the app layer answers via the shared
    // PairingControl.
    let Some(peer_fp) = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|certs| certs.first())
        .map(|der| keys::cert_fingerprint(der.as_ref()))
    else {
        tracing::warn!("peer presented no certificate; cannot establish trust; closing connection");
        return;
    };
    report(
        status,
        &format!("peer_fingerprint={}", keys::fingerprint_hex(&peer_fp)),
    );

    if !pairing.is_trusted(&peer_fp) {
        // Milestone 16: the pairing prompt must only ever appear while the
        // pairing window is open. If it is closed, a stranger who completed a
        // TLS handshake (e.g. connected straight to the TCP port, bypassing
        // discovery) gets the same treatment as one whose probe was ignored:
        // torn down with no human prompt at all.
        if !pairing_mode.is_open() {
            report(
                status,
                &format!(
                    "UNTRUSTED_REJECTED fingerprint={}",
                    keys::fingerprint_hex(&peer_fp)
                ),
            );
            tracing::warn!(
                fingerprint = %keys::fingerprint_hex(&peer_fp),
                "untrusted peer connected while pairing mode closed; tearing down without prompting"
            );
            return;
        }

        let code = trust::pairing_code(&pairing.local_fp, &peer_fp);
        tracing::warn!(
            code = %code,
            fingerprint = %keys::fingerprint_hex(&peer_fp),
            "peer not trusted; pairing required"
        );
        report(
            status,
            &format!(
                "PAIRING_REQUIRED code={code} peer_fingerprint={}",
                keys::fingerprint_hex(&peer_fp)
            ),
        );
        match trust::await_pairing(pairing, &peer_fp, None, "Unknown device").await {
            PairingOutcome::Confirmed => {
                report(status, "PAIRING_CONFIRMED");
                tracing::info!(
                    fingerprint = %keys::fingerprint_hex(&peer_fp),
                    "pairing confirmed; sending Hello"
                );
            }
            PairingOutcome::Rejected => {
                report(status, "PAIRING_REJECTED");
                tracing::warn!(
                    fingerprint = %keys::fingerprint_hex(&peer_fp),
                    "pairing rejected; closing connection (no retry)"
                );
                return;
            }
            PairingOutcome::TimedOut => {
                report(status, "PAIRING_TIMEOUT");
                tracing::warn!(
                    fingerprint = %keys::fingerprint_hex(&peer_fp),
                    "pairing timed out after 60s; closing connection (no retry)"
                );
                return;
            }
        }
    }

    // Guard: we send `Hello` only if the peer is already trusted, or a fresh
    // `PairingConfirmed` just trusted it in this same attempt. The phone role
    // gates purely on fingerprint (it hasn't seen the peer's `DeviceInfo` yet,
    // so identical `device_id` / different-key detection happens on the manager
    // side which discovers the peer's UUID before pairing).
    debug_assert!(
        pairing.is_trusted(&peer_fp),
        "no path to Hello without a trusted peer"
    );

    let conn = match Connection::from_stream(stream).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "failed to spawn Connection");
            return;
        }
    };
    let mut events = conn.subscribe();
    let sender = conn.outgoing_sender();
    let mut incoming: HashMap<uuid::Uuid, IncomingTransfer> = HashMap::new();
    let mut outgoing: HashMap<uuid::Uuid, OutgoingTransfer> = HashMap::new();
    let mut notification_events = is_control
        .then(|| {
            productivity_provider
                .as_ref()
                .and_then(|provider| provider.notification_events.as_ref())
                .map(broadcast::Sender::subscribe)
        })
        .flatten();
    let mut device_events = is_control
        .then(|| {
            productivity_provider
                .as_ref()
                .and_then(|provider| provider.device_events.as_ref())
                .map(broadcast::Sender::subscribe)
        })
        .flatten();
    tracing::debug!(
        is_control,
        subscribed = notification_events.is_some(),
        "phone connection notification subscription initialized"
    );
    let _ = conn.send(Packet::Hello);
    tracing::info!("sent Hello; awaiting manager handshake and heartbeats");

    loop {
        tokio::select! {
            _ = stop.notified() => {
                tracing::info!("clean shutdown requested; sending Goodbye");
                let _ = conn.send(Packet::Goodbye);
                return;
            }
            _ = async {
                match peer_disconnect.as_ref() {
                    Some(signal) => signal.notified().await,
                    None => std::future::pending().await,
                }
            } => {
                tracing::info!("peer disconnect requested; sending Goodbye");
                let _ = conn.send(Packet::Goodbye);
                report(status, "disconnected: local request");
                return;
            }
            share = async {
                match share_requests.as_ref() {
                    Some(receiver) => receiver.lock().await.recv().await,
                    None => std::future::pending().await,
                }
            }, if share_requests.is_some() => {
                if let Some(path) = share {
                    if sender.send(Packet::ShareFileRequest { path }).is_err() {
                        return;
                    }
                }
            }
            res = events.recv() => match res {
                Ok(Event::Connected { device_id }) => {
                    tracing::info!(%device_id, "manager handshake complete");
                    report(status, &format!("connected to {}", device_id));
                }
                Ok(Event::DeviceInfoReceived { device_id, name, .. }) => {
                    tracing::info!(%device_id, %name, "received peer DeviceInfo");
                    report(status, &format!("peer_info device_id={} name={}", device_id, name));
                }
                Ok(Event::PeerIdentityValidated { .. }) => {}
                Ok(Event::ComputerTelemetryReceived { telemetry }) => {
                    report(
                        status,
                        &format!(
                            "computer_telemetry wifi_connected={} wifi_link_mbps={} battery_level={} on_ac_power={}",
                            telemetry.wifi_connected,
                            telemetry
                                .wifi_link_mbps
                                .map(|value| value.to_string())
                                .unwrap_or_else(|| "unknown".to_owned()),
                            telemetry
                                .battery_level
                                .map(|value| value.to_string())
                                .unwrap_or_else(|| "unknown".to_owned()),
                            telemetry.on_ac_power,
                        ),
                    );
                }
                Ok(Event::DeviceActionResultReceived {
                    action,
                    success,
                    message,
                }) => {
                    let action_name = match action {
                        protocol::QuickActionType::ToggleDoNotDisturb => "toggle_do_not_disturb",
                        protocol::QuickActionType::CycleSoundProfile => "cycle_sound_profile",
                        protocol::QuickActionType::ToggleMediaControls => "toggle_media_controls",
                        protocol::QuickActionType::FindMyPhone => "find_my_phone",
                        protocol::QuickActionType::LockPc => "lock_pc",
                    };
                    report(
                        status,
                        &format!(
                            "remote_action_result action={} success={} message={}",
                            action_name, success, message
                        ),
                    );
                }
                Ok(Event::PingReceived) => {
                    tracing::info!("received Ping; replying Pong");
                    let _ = conn.send(Packet::Pong);
                    if HEARTBEAT_VISIBLE.load(Ordering::Relaxed) {
                        report(status, "heartbeat: Ping received -> Pong sent");
                    }
                }
                Ok(Event::PongReceived) => {
                    tracing::info!("received Pong");
                    if HEARTBEAT_VISIBLE.load(Ordering::Relaxed) {
                        report(status, "heartbeat: Pong received");
                    }
                }
                Ok(Event::ShareFileRequested { .. }) => {}
                Ok(Event::ListDirectoryRequested { path }) => {
                    let sender = sender.clone();
                    tokio::task::spawn_blocking(move || {
                        let packet = match directory_entries(&path) {
                            Ok(entries) => Packet::DirectoryListing { path, entries },
                            Err(e) => Packet::Error {
                                message: format!("list directory failed for {path}: {e}"),
                            },
                        };
                        let _ = sender.send(packet);
                    });
                }
                Ok(Event::ThumbnailRequested {
                    path,
                    max_dimension,
                }) => {
                    let sender = sender.clone();
                    let thumbnail_provider = thumbnail_provider.clone();
                    tokio::task::spawn_blocking(move || {
                        let thumbnail = is_video_path(&path)
                            .then(|| thumbnail_provider.as_ref().map(|provider| provider(&path, max_dimension)))
                            .flatten();
                        let result = match thumbnail {
                            Some(result) => result,
                            None => thumbnail_jpeg(&path, max_dimension),
                        };
                        let packet = match result {
                            Ok(jpeg_bytes) => Packet::ThumbnailData { path, jpeg_bytes },
                            Err(e) => Packet::Error {
                                message: format!("thumbnail failed for {path}: {e}"),
                            },
                        };
                        let _ = sender.send(packet);
                    });
                }
                Ok(Event::FileRequestReceived { transfer_id, path }) => {
                    match std::fs::File::open(&path).and_then(|file| {
                        file.metadata().and_then(|metadata| {
                            if metadata.is_file() {
                                Ok((file, metadata.len()))
                            } else {
                                Err(std::io::Error::new(
                                    std::io::ErrorKind::IsADirectory,
                                    "remote path is not a file",
                                ))
                            }
                        })
                    }) {
                        Ok((file, size_bytes)) => {
                            let offer_path = path.clone();
                            outgoing.insert(
                                transfer_id,
                                OutgoingTransfer {
                                    transfer_id,
                                    file,
                                    bytes_total: size_bytes,
                                    next_sequence: 0,
                                    acked_sequence: 0,
                                    accepted: false,
                                    complete_sent: false,
                                    paused: false,
                                },
                            );
                            report(
                                status,
                                &format!("TRANSFER_PROGRESS {transfer_id} 0/{size_bytes}"),
                            );
                            if conn
                                .send(Packet::FileOffer {
                                    transfer_id,
                                    path: offer_path,
                                    size_bytes,
                                })
                                .is_err()
                            {
                                report(
                                    status,
                                    &format!("TRANSFER_FAILED {transfer_id}: transfer channel closed"),
                                );
                                outgoing.remove(&transfer_id);
                            }
                        }
                        Err(error) => {
                            let reason = format!("pull failed for {path}: {error}");
                            let _ = conn.send(Packet::FileReject {
                                transfer_id,
                                reason: reason.clone(),
                            });
                            report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                        }
                    }
                }
                Ok(Event::FileAcceptReceived { transfer_id }) => {
                    if let Some(transfer) = outgoing.get_mut(&transfer_id) {
                        transfer.accepted = true;
                        if let Err(reason) = pump_outgoing(&conn, transfer) {
                            let _ = conn.send(Packet::FileCancel { transfer_id, reason: reason.to_string() });
                            report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                            outgoing.remove(&transfer_id);
                        } else {
                            let bytes_done = (transfer.acked_sequence as u64)
                                .saturating_mul(MAX_CHUNK_SIZE as u64)
                                .min(transfer.bytes_total);
                            report(
                                status,
                                &format!("TRANSFER_PROGRESS {transfer_id} {bytes_done}/{}", transfer.bytes_total),
                            );
                            if transfer.complete_sent {
                                report(status, &format!("TRANSFER_COMPLETE {transfer_id}"));
                                outgoing.remove(&transfer_id);
                            }
                        }
                    }
                }
                Ok(Event::FileChunkAckReceived { transfer_id, sequence }) => {
                    if let Some(transfer) = outgoing.get_mut(&transfer_id) {
                        transfer.acked_sequence = transfer.acked_sequence.max(sequence + 1);
                        if let Err(reason) = pump_outgoing(&conn, transfer) {
                            let _ = conn.send(Packet::FileCancel { transfer_id, reason: reason.to_string() });
                            report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                            outgoing.remove(&transfer_id);
                        } else {
                            let bytes_done = (transfer.acked_sequence as u64)
                                .saturating_mul(MAX_CHUNK_SIZE as u64)
                                .min(transfer.bytes_total);
                            report(
                                status,
                                &format!("TRANSFER_PROGRESS {transfer_id} {bytes_done}/{}", transfer.bytes_total),
                            );
                            if transfer.complete_sent {
                                report(status, &format!("TRANSFER_COMPLETE {transfer_id}"));
                                outgoing.remove(&transfer_id);
                            }
                        }
                    }
                }
                Ok(Event::FileRejectReceived { transfer_id, reason }) => {
                    if outgoing.remove(&transfer_id).is_some() {
                        report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                    }
                }
                Ok(Event::FilePauseReceived { transfer_id }) => {
                    if let Some(transfer) = outgoing.get_mut(&transfer_id) {
                        transfer.paused = true;
                    }
                }
                Ok(Event::FileResumeReceived { transfer_id }) => {
                    if let Some(transfer) = outgoing.get_mut(&transfer_id) {
                        transfer.paused = false;
                        if let Err(reason) = pump_outgoing(&conn, transfer) {
                            let _ = conn.send(Packet::FileCancel { transfer_id, reason });
                            outgoing.remove(&transfer_id);
                        }
                    }
                }
                Ok(Event::NotificationDismissed { id }) => {
                    report(status, &format!("NOTIFICATION_DISMISSED {id}"));
                }
                Ok(Event::ShowPhoneNotificationRequested {
                    id,
                    app_name,
                    title,
                    body,
                }) => {
                    let result = productivity_provider
                        .as_ref()
                        .and_then(|provider| provider.show_phone_notification.as_ref())
                        .ok_or_else(|| "phone notification provider is unavailable".to_owned())
                        .and_then(|show| show(id, app_name, title, body));
                    if let Err(message) = result {
                        tracing::warn!(%message, "failed to show desktop notification on phone");
                    }
                }
                Ok(Event::NotificationSyncRequested)
                => {
                    if !is_control {
                        let _ = conn.send(Packet::Error {
                            message: "notification sync is only available on the control connection".to_owned(),
                        });
                        continue;
                    }
                    let notifications = productivity_provider
                        .as_ref()
                        .and_then(|provider| provider.notification_snapshot.as_ref())
                        .and_then(|snapshot| snapshot().ok())
                        .unwrap_or_default();
                    tracing::info!(count = notifications.len(), "notification sync requested; sending snapshot");
                    let _ = conn.send(Packet::NotificationSyncResponse { notifications });
                }
                Ok(Event::NotificationActionRequested { id, action_type }) => {
                    if !is_control {
                        let _ = conn.send(Packet::Error {
                            message: "notification actions are only available on the control connection".to_owned(),
                        });
                        continue;
                    }
                    let result = productivity_provider
                        .as_ref()
                        .and_then(|provider| provider.notification_action.as_ref())
                        .ok_or_else(|| "notification action provider is unavailable".to_owned())
                        .and_then(|action| action(id, action_type));
                    if let Err(message) = result {
                        let _ = conn.send(Packet::Error { message });
                    }
                }
                Ok(Event::NotificationSyncResponse { .. }) => {}
                Ok(Event::SmsThreadsRequested) => {
                    tracing::info!("SMS threads request received on phone");
                    let threads = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_threads)(0) {
                            Ok(threads) => {
                                tracing::info!(count = threads.len(), "SMS threads query succeeded");
                                threads
                            }
                            Err(error) => {
                                tracing::warn!(%error, "SMS threads query failed");
                                Vec::new()
                            }
                        },
                        None => {
                            tracing::warn!("SMS threads provider is unavailable");
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::SmsThreadList {
                        threads: threads.clone(),
                    });
                    tracing::info!(count = threads.len(), "SMS threads response sent");
                    report(status, "SMS_THREADS_REQUESTED");
                }
                Ok(Event::SmsMessagesRequested { thread_id }) => {
                    tracing::info!(%thread_id, "SMS messages request received on phone");
                    let messages = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_messages)(thread_id.clone(), 0) {
                            Ok(messages) => {
                                tracing::info!(%thread_id, count = messages.len(), "SMS messages query succeeded");
                                messages
                            }
                            Err(error) => {
                                tracing::warn!(%thread_id, %error, "SMS messages query failed");
                                Vec::new()
                            }
                        },
                        None => {
                            tracing::warn!(%thread_id, "SMS messages provider is unavailable");
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::SmsMessages {
                        thread_id: thread_id.clone(),
                        messages: messages.clone(),
                    });
                    tracing::info!(%thread_id, count = messages.len(), "SMS messages response sent");
                    report(status, &format!("SMS_MESSAGES_REQUESTED {thread_id}"));
                }
                Ok(Event::SendSmsRequested { to, body }) => {
                    tracing::info!(%to, bytes = body.len(), "SMS send request received on phone");
                    let result = productivity_provider
                        .as_ref()
                        .ok_or_else(|| "SMS send provider is unavailable".to_owned())
                        .and_then(|provider| (provider.send_sms)(to.clone(), body, None));
                    match result {
                        Ok(()) => {
                            tracing::info!(%to, "SMS queued through Android");
                            report(status, &format!("SMS_SEND_QUEUED {to}"));
                        }
                        Err(error) => {
                            tracing::warn!(%to, %error, "SMS send failed");
                            let _ = conn.send(Packet::Error {
                                message: format!("send SMS failed for {to}: {error}"),
                            });
                        }
                    }
                }
                Ok(Event::SmsSubscriptionsRequested) => {
                    let subscriptions = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_subscriptions)() {
                            Ok(subscriptions) => subscriptions,
                            Err(error) => {
                                tracing::warn!(%error, "SMS subscription query failed");
                                let _ = conn.send(Packet::Error {
                                    message: format!("SMS subscription query failed: {error}"),
                                });
                                Vec::new()
                            }
                        },
                        None => Vec::new(),
                    };
                    let _ = conn.send(Packet::SmsSubscriptions {
                        subscriptions: subscriptions.clone(),
                    });
                    tracing::info!(count = subscriptions.len(), "SMS subscriptions sent");
                }
                Ok(Event::SendSmsViaSubscriptionRequested {
                    to,
                    body,
                    subscription_id,
                }) => {
                    let result = productivity_provider
                        .as_ref()
                        .ok_or_else(|| "SMS send provider is unavailable".to_owned())
                        .and_then(|provider| {
                            (provider.send_sms)(to.clone(), body, subscription_id)
                        });
                    match result {
                        Ok(()) => tracing::info!(%to, ?subscription_id, "SMS queued through Android"),
                        Err(error) => {
                            tracing::warn!(%to, ?subscription_id, %error, "SMS send failed");
                            let _ = conn.send(Packet::Error {
                                message: format!("send SMS failed for {to}: {error}"),
                            });
                        }
                    }
                }
                Ok(Event::CallLogRequested) => {
                    tracing::info!("Call log request received on phone");
                    let entries = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.call_log)(0) {
                            Ok(entries) => {
                                tracing::info!(count = entries.len(), "Call log query succeeded");
                                entries
                            }
                            Err(error) => {
                                tracing::warn!(%error, "Call log query failed");
                                Vec::new()
                            }
                        },
                        None => {
                            tracing::warn!("Call log provider is unavailable");
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::CallLogEntries {
                        entries: entries.clone(),
                    });
                    tracing::info!(count = entries.len(), "Call log response sent");
                    report(status, "CALL_LOG_REQUESTED");
                }
                Ok(Event::SmsThreadsSyncRequested {
                    since_timestamp_unix,
                }) => {
                    tracing::info!(since_timestamp_unix, "SMS thread delta requested on phone");
                    let threads = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_threads)(since_timestamp_unix) {
                            Ok(threads) => threads,
                            Err(error) => {
                                tracing::warn!(%error, "SMS thread delta query failed");
                                let _ = conn.send(Packet::Error {
                                    message: format!("SMS thread sync failed: {error}"),
                                });
                                Vec::new()
                            }
                        },
                        None => {
                            let message = "SMS threads provider is unavailable".to_owned();
                            tracing::warn!(%message);
                            let _ = conn.send(Packet::Error { message });
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::SmsThreadsSyncResponse {
                        threads: threads.clone(),
                    });
                    tracing::info!(
                        since_timestamp_unix,
                        count = threads.len(),
                        "SMS thread delta sent"
                    );
                }
                Ok(Event::SmsMessagesSyncRequested {
                    thread_id,
                    since_timestamp_unix,
                }) => {
                    tracing::info!(%thread_id, since_timestamp_unix, "SMS message delta requested on phone");
                    let messages = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_messages)(
                            thread_id.clone(),
                            since_timestamp_unix,
                        ) {
                            Ok(messages) => messages,
                            Err(error) => {
                                tracing::warn!(%thread_id, %error, "SMS message delta query failed");
                                let _ = conn.send(Packet::Error {
                                    message: format!("SMS message sync failed for {thread_id}: {error}"),
                                });
                                Vec::new()
                            }
                        },
                        None => {
                            let message = "SMS messages provider is unavailable".to_owned();
                            tracing::warn!(%message);
                            let _ = conn.send(Packet::Error { message });
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::SmsMessagesSyncResponse {
                        thread_id: thread_id.clone(),
                        messages: messages.clone(),
                    });
                    tracing::info!(
                        %thread_id,
                        since_timestamp_unix,
                        count = messages.len(),
                        "SMS message delta sent"
                    );
                }
                Ok(Event::CallLogSyncRequested {
                    since_timestamp_unix,
                }) => {
                    tracing::info!(since_timestamp_unix, "Call-log delta requested on phone");
                    let entries = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.call_log)(since_timestamp_unix) {
                            Ok(entries) => entries,
                            Err(error) => {
                                tracing::warn!(%error, "Call-log delta query failed");
                                let _ = conn.send(Packet::Error {
                                    message: format!("call-log sync failed: {error}"),
                                });
                                Vec::new()
                            }
                        },
                        None => {
                            let message = "Call-log provider is unavailable".to_owned();
                            tracing::warn!(%message);
                            let _ = conn.send(Packet::Error { message });
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::CallLogSyncResponse {
                        entries: entries.clone(),
                    });
                    tracing::info!(
                        since_timestamp_unix,
                        count = entries.len(),
                        "Call-log delta sent"
                    );
                }
                Ok(Event::DeviceTelemetryRequested) => {
                    let result = productivity_provider
                        .as_ref()
                        .ok_or_else(|| "device telemetry provider is unavailable".to_owned())
                        .and_then(|provider| (provider.device_telemetry)());
                    match result {
                        Ok(telemetry) => {
                            let _ = conn.send(Packet::DeviceTelemetryUpdate { telemetry });
                        }
                        Err(message) => {
                            let _ = conn.send(Packet::Error { message });
                        }
                    }
                }
                Ok(Event::DeviceActionRequested { action }) => {
                    let result = productivity_provider
                        .as_ref()
                        .ok_or_else(|| "quick actions are unavailable".to_owned())
                        .and_then(|provider| (provider.quick_action)(action));
                    let (success, message) = match result {
                        Ok(message) => (true, message),
                        Err(message) => (false, message),
                    };
                    let _ = conn.send(Packet::DeviceActionResult {
                        action,
                        success,
                        message,
                    });
                }
                Ok(Event::ClipboardUpdateReceived {
                    content_type,
                    text,
                    image_jpeg,
                }) => {
                    tracing::info!(
                        content_type = ?content_type,
                        text_characters = text.as_ref().map(|value| value.chars().count()).unwrap_or(0),
                        "clipboard packet received on phone control connection"
                    );
                    report(
                        status,
                        &format!(
                            "clipboard: desktop packet received ({} text characters)",
                            text.as_ref().map(|value| value.chars().count()).unwrap_or(0)
                        ),
                    );
                    if matches!(content_type, protocol::ClipboardType::Text) {
                        if let Some(text) = text {
                            if let Some(provider) = productivity_provider.as_ref() {
                                if let Err(message) = (provider.set_clipboard_text)(text) {
                                    tracing::warn!(%message, "clipboard provider rejected desktop text");
                                    report(status, &format!("clipboard: Android write failed: {message}"));
                                    let _ = conn.send(Packet::Error { message });
                                } else {
                                    tracing::info!("clipboard provider wrote desktop text on phone");
                                    report(status, "clipboard: desktop text written on phone");
                                }
                            } else {
                                tracing::warn!("clipboard packet arrived without an Android provider");
                            }
                        }
                    } else {
                        report(
                            status,
                            &format!("clipboard image received ({} bytes)", image_jpeg.as_ref().map(|b| b.len()).unwrap_or(0)),
                        );
                    }
                }
                Ok(Event::MediaCommandReceived { action }) => {
                    report(status, &format!("MEDIA_COMMAND {:?}", action));
                }
                Ok(Event::FileOfferReceived {
                    transfer_id,
                    path,
                    size_bytes,
                }) => match incoming_transfer_paths(&path).and_then(|(final_path, temp_path)| {
                    #[cfg(unix)]
                    let reservation = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&final_path);
                    #[cfg(not(unix))]
                    let reservation = Ok(());

                    reservation.and_then(|reservation| {
                        let _ = reservation;
                        match OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&temp_path)
                        {
                            Ok(file) => Ok((final_path, temp_path, file)),
                            Err(error) => {
                                #[cfg(unix)]
                                let _ = std::fs::remove_file(&final_path);
                                Err(error)
                            }
                        }
                    })
                }) {
                    Ok((final_path, temp_path, file)) => {
                        tracing::info!(
                            %transfer_id,
                            ?final_path,
                            size_bytes,
                            "accepting incoming file"
                        );
                        incoming.insert(
                            transfer_id,
                            IncomingTransfer {
                                final_path,
                                temp_path,
                                file,
                                next_sequence: 0,
                                bytes_done: 0,
                                bytes_total: size_bytes,
                            },
                        );
                        let _ = conn.send(Packet::FileAccept { transfer_id });
                    }
                    Err(e) => {
                        let reason = format!("failed to prepare receive path: {e}");
                        let _ = conn.send(Packet::FileReject {
                            transfer_id,
                            reason: reason.clone(),
                        });
                        report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                    }
                },
                Ok(Event::FileChunkReceived {
                    transfer_id,
                    sequence,
                    data,
                }) => {
                    let Some(transfer) = incoming.get_mut(&transfer_id) else {
                        let _ = conn.send(Packet::FileCancel {
                            transfer_id,
                            reason: "chunk for unknown transfer".to_string(),
                        });
                        continue;
                    };
                    if sequence != transfer.next_sequence {
                        let reason = format!(
                            "unexpected sequence {sequence}, expected {}",
                            transfer.next_sequence
                        );
                        let failed = incoming.remove(&transfer_id).expect("entry exists");
                        cleanup_incoming_transfer(failed);
                        let _ = conn.send(Packet::FileCancel {
                            transfer_id,
                            reason: reason.clone(),
                        });
                        report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                        continue;
                    }
                    if let Err(e) = transfer.file.write_all(&data) {
                        let reason = format!("failed to write chunk: {e}");
                        let failed = incoming.remove(&transfer_id).expect("entry exists");
                        cleanup_incoming_transfer(failed);
                        let _ = conn.send(Packet::FileCancel {
                            transfer_id,
                            reason: reason.clone(),
                        });
                        report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                        continue;
                    }
                    transfer.next_sequence += 1;
                    transfer.bytes_done += data.len() as u64;
                    let _ = conn.send(Packet::FileChunkAck {
                        transfer_id,
                        sequence,
                    });
                    report(
                        status,
                        &format!(
                            "TRANSFER_PROGRESS {transfer_id} {}/{}",
                            transfer.bytes_done, transfer.bytes_total
                        ),
                    );
                }
                Ok(Event::FileCompleteReceived { transfer_id }) => {
                    let Some(mut transfer) = incoming.remove(&transfer_id) else {
                        continue;
                    };
                    let result = transfer
                        .file
                        .flush()
                        .and_then(|_| transfer.file.seek(SeekFrom::End(0)).map(|_| ()))
                        .and_then(|_| std::fs::rename(&transfer.temp_path, &transfer.final_path));
                    match result {
                        Ok(()) => {
                            tracing::info!(%transfer_id, ?transfer.final_path, "incoming file complete");
                            let _ = conn.send(Packet::FileComplete { transfer_id });
                            // The Android UI needs the completed file itself, not an
                            // opaque transport UUID. Keep the path last so its spaces
                            // can be read losslessly by the platform status bridge.
                            report(
                                status,
                                &format!(
                                    "TRANSFER_RECEIVED transfer_id={transfer_id} path={}",
                                    transfer.final_path.display()
                                ),
                            );
                        }
                        Err(e) => {
                            let reason = format!("failed to finalize incoming file: {e}");
                            cleanup_incoming_transfer(transfer);
                            report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                        }
                    }
                }
                Ok(Event::FileCancelReceived {
                    transfer_id,
                    reason,
                }) => {
                    if let Some(transfer) = incoming.remove(&transfer_id) {
                        cleanup_incoming_transfer(transfer);
                    }
                    report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                    outgoing.remove(&transfer_id);
                }
                // StateChanged/ReconnectAttempt are emitted only by the
                // manager's own event channel, never by a connection's loop.
                // Pairing events surface here via the status sink; any
                // on-channel copy during steady state is ignored.
                Ok(Event::StateChanged { .. })
                | Ok(Event::ReconnectAttempt { .. })
                | Ok(Event::PairingRequired { .. })
                | Ok(Event::PairingConfirmed)
                | Ok(Event::PairingRejected)
                | Ok(Event::TrustedPeerKeyChanged { .. })
                | Ok(Event::UntrustedPeerRejected { .. })
                | Ok(Event::PairingModeOpened { .. })
                | Ok(Event::PairingModeClosed)
                | Ok(Event::DirectoryListingReceived { .. })
                | Ok(Event::ThumbnailDataReceived { .. })
                | Ok(Event::TransferProgress { .. })
                | Ok(Event::TransferComplete { .. })
                | Ok(Event::TransferFailed { .. })
                | Ok(Event::NotificationPosted { .. })
                | Ok(Event::SmsThreadListReceived { .. })
                | Ok(Event::SmsMessagesReceived { .. })
                | Ok(Event::SmsSubscriptionsReceived { .. })
                | Ok(Event::SmsReceived { .. })
                | Ok(Event::CallLogEntriesReceived { .. })
                | Ok(Event::CallLogEntryAdded { .. })
                | Ok(Event::DeviceTelemetryReceived { .. })
                | Ok(Event::ComputerTelemetryRequested)
                | Ok(Event::MediaStateChanged { .. }) => {}
                Ok(Event::ErrorReceived { message }) => {
                    tracing::warn!(%message, "received Error event");
                }
                Ok(Event::Disconnected { reason }) => {
                    tracing::info!(%reason, "manager disconnected");
                    report(status, &format!("disconnected: {reason}"));
                    return;
                }
                Err(_) => {
                    tracing::warn!("event stream closed");
                    return;
                }
            },
            notification = next_notification(&mut notification_events) => {
                match notification {
                    Some(notification) => {
                        let packet = if notification.dismissed {
                            Packet::NotificationDismissed { id: notification.id }
                        } else {
                            Packet::NotificationPosted {
                                id: notification.id,
                                package_name: notification.package_name,
                                app_name: notification.app_name,
                                title: notification.title,
                                body: notification.body,
                                timestamp_unix: notification.timestamp_unix,
                                app_icon_base64: notification.app_icon_base64,
                                can_reply: notification.can_reply,
                                actions: notification.actions,
                            }
                        };
                        let _ = conn.send(packet);
                    }
                    None => notification_events = None,
                }
            }
            device_event = next_device_event(&mut device_events) => {
                match device_event {
                    Some(DeviceLiveEvent::Telemetry(telemetry)) => {
                        let _ = conn.send(Packet::DeviceTelemetryUpdate { telemetry });
                    }
                    Some(DeviceLiveEvent::RequestComputerTelemetry) => {
                        let _ = conn.send(Packet::RequestComputerTelemetry);
                    }
                    Some(DeviceLiveEvent::ActionRequest(action)) => {
                        let _ = conn.send(Packet::DeviceActionRequest { action });
                    }
                    Some(DeviceLiveEvent::ClipboardText(text)) => {
                        tracing::info!(characters = text.chars().count(), "sending phone clipboard packet to desktop");
                        report(
                            status,
                            &format!(
                                "clipboard: sending {} phone text characters to desktop",
                                text.chars().count()
                            ),
                        );
                        let _ = conn.send(Packet::ClipboardUpdate {
                            content_type: protocol::ClipboardType::Text,
                            text: Some(text),
                            image_jpeg: None,
                        });
                    }
                    None => device_events = None,
                }
            }
        }
    }
}

pub(crate) async fn next_device_event(
    receiver: &mut Option<broadcast::Receiver<DeviceLiveEvent>>,
) -> Option<DeviceLiveEvent> {
    match receiver {
        Some(receiver) => loop {
            match receiver.recv().await {
                Ok(event) => break Some(event),
                Err(broadcast::error::RecvError::Lagged(count)) => {
                    tracing::warn!(count, "device event stream lagged; dropped old updates");
                }
                Err(broadcast::error::RecvError::Closed) => break None,
            }
        },
        None => std::future::pending().await,
    }
}

pub(crate) async fn next_notification(
    receiver: &mut Option<broadcast::Receiver<NotificationEvent>>,
) -> Option<NotificationEvent> {
    match receiver {
        Some(receiver) => loop {
            match receiver.recv().await {
                Ok(notification) => break Some(notification),
                Err(broadcast::error::RecvError::Lagged(count)) => {
                    tracing::warn!(
                        count,
                        "notification stream lagged; dropped old notifications"
                    );
                }
                Err(broadcast::error::RecvError::Closed) => break None,
            }
        },
        None => std::future::pending().await,
    }
}
/// Reply to one discovery request with our `DeviceInfo`: a unicast reply to the
/// requester plus a directed-broadcast copy so the reply reaches the requester's
/// LAN even when a non-LAN interface (e.g. mobile data) is the OS default route.
/// Shared by the trusted-peer and pairing-mode-open reply paths (Milestone 16).
pub(crate) async fn reply_to_discovery(
    udp: &tokio::net::UdpSocket,
    requester: std::net::SocketAddr,
    info: &Packet,
    status: &Option<StatusSink>,
) {
    report(
        status,
        &format!("discovered {}; replying DeviceInfo", requester.ip()),
    );
    let mirror = crate::discovery::directed_broadcast(requester);
    if let Err(e) = crate::discovery::send_device_info(udp, requester, info).await {
        tracing::warn!(error = %e, "failed to send DeviceInfo reply");
    }
    if let Err(e) = crate::discovery::send_device_info(udp, mirror, info).await {
        tracing::warn!(error = %e, "failed to send DeviceInfo broadcast reply");
    }
    tracing::info!("sent DeviceInfo reply (unicast + LAN broadcast fallback)");
}
