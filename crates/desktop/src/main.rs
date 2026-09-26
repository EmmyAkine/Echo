mod identity;

use identity::FileIdentityStore;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncBufReadExt;
use tracing_subscriber::EnvFilter;
use transport::keys as keys;
use transport::keys::KeyStore;
use transport::pairing_mode::PairingMode;
use transport::trust::{FileTrustStore, PairingContext, TrustStore};
use transport::{manager::ConnectionManager, Event, IdentityStore};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Stable device identity (Milestone 4): same UUID across restarts, so
    // `DeviceInfo` advertisements identify this device consistently.
    let identity = FileIdentityStore::new(PathBuf::from("echo_device_id"));
    let device_id = identity.get_or_create_device_id();
    tracing::info!(%device_id, "device id loaded");

    // Persistent Ed25519 keypair + self-signed cert (Milestone 11): anchor for
    // trust via the SHA-256 fingerprint (M13/M14 pairing), and the identity
    // material for mutual TLS (Milestone 12).
    let keystore = identity::FileKeyStore::new(PathBuf::from("echo_device_key"));
    let key = keystore.get_or_create_keypair();
    let cert = match keys::build_self_signed_cert(&key) {
        Ok(cert) => cert,
        Err(e) => {
            tracing::error!(error = %e, "failed to build self-signed device cert; cannot run TLS");
            return;
        }
    };
    let local_fp = keys::cert_fingerprint(cert.der().as_ref());
    tracing::info!(fingerprint = %keys::fingerprint_hex(&local_fp), "device cert fingerprint");

    // Mutual-TLS configs (Milestone 12): accept-any verifier on both sides for
    // now — M13 replaces it with a fingerprint-pinning trust check.
    let tls_client = match transport::tls::client_config(&key, &cert) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "failed to build TLS client config");
            return;
        }
    };
    let tls_server = match transport::tls::server_config(&key, &cert) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "failed to build TLS server config");
            return;
        }
    };

    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--simulate-phone") => simulate_phone(&identity, tls_server, local_fp).await,
        Some("--help") | Some("-h") => {
            println!("usage: desktop [--simulate-phone]");
            println!("  default: unified lifecycle mode (discover -> connect -> heartbeat)");
        }
        // Unified lifecycle mode (Milestone 6): anything else drives the
        // ConnectionManager through discovery, connect, heartbeat, and the
        // clean-disconnect path.
        _ => run_manager(tls_client, local_fp).await,
    }
}

/// Print a clear terminal banner that a decision is required, and that the
/// transport/trust layer is verified. Used for every interactive security
/// prompt on the desktop so the user never sees a silent stdin block.
fn print_security_prompt(title: &str, detail: &str) {
    println!("──────────────────────────────────────────────");
    println!("  SECURITY VERIFICATION — INPUT REQUIRED");
    println!("  {title}");
    println!("  {detail}");
    println!("  Transport security is active: mutual TLS + fingerprint pinning.");
    println!("  Type 'y' to approve, or anything else to reject.");
    println!("  (auto-rejects after 60 seconds if unanswered)");
    print!("  > ");
    let _ = std::io::Write::flush(&mut std::io::stdout());
}

/// Unified desktop mode: drive the [`ConnectionManager`] (which wraps every
/// connection in mutual TLS), log every event it emits, and finish when the
/// lifecycle reaches a terminal state.
async fn run_manager(tls_client: transport::tls::TlsClientConfig, local_fp: [u8; 32]) {
    let (event_tx, _) = tokio::sync::broadcast::channel::<Event>(32);
    let mut events = event_tx.subscribe();
    let trust: Arc<dyn TrustStore> =
        Arc::new(FileTrustStore::new(PathBuf::from("echo_trust.json")));
    let pairing = PairingContext::new(local_fp, trust);
    let control = pairing.control.clone();
    let mut manager = ConnectionManager::new(tls_client, pairing);

    let mut run_task = tokio::spawn(async move { manager.run(event_tx).await });

    // The M13 pairing gate blocks until the human answers; answer `y`/`n` on
    // stdin against the same `PairingControl` the manager installed.
    let mut stdin = tokio::io::BufReader::new(tokio::io::stdin());
    loop {
        tokio::select! {
            _ = &mut run_task => {
                tracing::info!("connection manager finished; press Ctrl-C to exit");
                break;
            }
            res = events.recv() => match res {
                Ok(Event::PairingRequired { code, peer_fingerprint }) => {
                    tracing::warn!(
                        code = %code, fingerprint = %keys::fingerprint_hex(&peer_fingerprint),
                        "first-connect pairing required"
                    );
                    print_security_prompt(
                        "FIRST-CONNECT PAIRING",
                        &format!(
                            "A device asked to connect. Its fingerprint: {}. Compare the pairing code on BOTH screens: {}.",
                            keys::fingerprint_hex(&peer_fingerprint),
                            code,
                        ),
                    );
                    let mut line = String::new();
                    if stdin.read_line(&mut line).await.is_ok() {
                        match line.trim() {
                            "y" | "Y" | "yes" => {
                                tracing::info!("pairing confirmed on stdin");
                                control.confirm_pairing("");
                            }
                            _ => {
                                tracing::warn!("pairing rejected on stdin");
                                control.reject_pairing();
                            }
                        }
                    } else {
                        control.reject_pairing();
                    }
                }
                Ok(Event::TrustedPeerKeyChanged {
                    device_id,
                    old_fingerprint,
                    new_fingerprint,
                }) => {
                    tracing::error!(
                        %device_id,
                        old = %keys::fingerprint_hex(&old_fingerprint),
                        new = %keys::fingerprint_hex(&new_fingerprint),
                        "TRUSTED DEVICE CHANGED ITS KEY - re-approval required"
                    );
                    print_security_prompt(
                        "TRUSTED DEVICE CHANGED ITS KEY — RE-APPROVAL REQUIRED",
                        &format!(
                            "Device {device_id} presented a different identity key. Approve only if this is expected (e.g. a factory reset)."
                        ),
                    );
                    let mut line = String::new();
                    if stdin.read_line(&mut line).await.is_ok() {
                        match line.trim() {
                            "y" | "Y" | "yes" => {
                                tracing::info!("key change accepted on stdin");
                                control.confirm_pairing("");
                            }
                            _ => {
                                tracing::warn!("key change rejected on stdin");
                                control.reject_pairing();
                            }
                        }
                    } else {
                        control.reject_pairing();
                    }
                }
                Ok(event) => log_event(&event),
                Err(_) => {
                    tracing::warn!("event stream closed");
                    break;
                }
            },
        }
    }
    wait_for_ctrl_c().await;
}

fn log_event(event: &Event) {
    match event {
        Event::StateChanged { from, to } => tracing::info!(?from, ?to, "state change"),
        Event::Connected { device_id } => tracing::info!(%device_id, "connected"),
        Event::Disconnected { reason } => tracing::info!(%reason, "disconnected"),
        Event::PingReceived => tracing::info!("ping received"),
        Event::PongReceived => tracing::info!("pong received"),
        Event::DeviceInfoReceived {
            device_id,
            name,
            platform,
            capabilities,
        } => tracing::info!(%device_id, %name, ?platform, ?capabilities, "device info received"),
        Event::ErrorReceived { message } => tracing::warn!(%message, "error event"),
        Event::ReconnectAttempt {
            attempt,
            next_delay,
        } => tracing::info!(attempt, next_delay = ?next_delay, "reconnect attempt scheduled"),
        Event::PairingRequired {
            code,
            peer_fingerprint,
        } => tracing::warn!(
            %code, fingerprint = %keys::fingerprint_hex(peer_fingerprint),
            "pairing required"
        ),
        Event::PairingConfirmed => tracing::info!("pairing confirmed"),
        Event::PairingRejected => tracing::warn!("pairing rejected"),
        Event::TrustedPeerKeyChanged {
            device_id,
            old_fingerprint,
            new_fingerprint,
        } => tracing::error!(
            %device_id,
            old = %keys::fingerprint_hex(old_fingerprint),
            new = %keys::fingerprint_hex(new_fingerprint),
            "trusted device changed its key (re-approval prompted)"
        ),
        Event::UntrustedPeerRejected { fingerprint } => tracing::warn!(
            fingerprint = %keys::fingerprint_hex(fingerprint),
            "untrusted peer rejected (or pairing timed out)"
        ),
        Event::PairingModeOpened { seconds_remaining } => tracing::info!(
            seconds_remaining,
            "pairing mode opened"
        ),
        Event::PairingModeClosed => tracing::info!("pairing mode closed"),
    }
}

/// Simulated phone mode — delegates to the shared [`transport::phone`] role so
/// the desktop simulator and the Android device run identical phone-side code
/// (Milestone 9). A non-empty line on stdin still triggers a clean shutdown,
/// except for the `pair` command (Milestone 16), which opens the shared
/// pairing-mode window so an untrusted peer can be paired for 120 s.
async fn simulate_phone(
    identity: &dyn IdentityStore,
    tls: transport::tls::TlsServerConfig,
    local_fp: [u8; 32],
) {
    let pairing_mode = Arc::new(PairingMode::new());
    let (shutdown_tx, shutdown_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    // A sender is kept alive here so stdin EOF can never be mistaken for a
    // shutdown request; `pair` opens the pairing window, any other non-empty
    // line requests a clean shutdown.
    let _keep_alive = shutdown_tx.clone();
    let pairing_mode_input = pairing_mode.clone();
    tokio::spawn(async move {
        let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line).await {
                Ok(0) => return, // stdin EOF: never triggered
                Ok(_) if line.trim().is_empty() => continue,
                Ok(_) => match line.trim() {
                    "pair" => {
                        tracing::info!("pairing mode opened for 120s (type anything else to stop/exit)");
                        pairing_mode_input.open(Duration::from_secs(120));
                    }
                    _ => {
                        let _ = shutdown_tx.send(());
                        return;
                    }
                },
                Err(_) => return,
            }
        }
    });

    let pairing = PairingContext::new(
        local_fp,
        Arc::new(FileTrustStore::new(PathBuf::from("echo_trust.json"))),
    );
    transport::phone::run_phone(identity, "Simulated Phone", tls, shutdown_rx, None, pairing, pairing_mode)
        .await;
}

async fn wait_for_ctrl_c() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("Ctrl-C received; exiting cleanly"),
        Err(e) => tracing::warn!(error = %e, "failed to wait for Ctrl-C"),
    }
}
