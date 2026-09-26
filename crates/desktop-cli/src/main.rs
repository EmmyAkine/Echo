//! Echo desktop CLI (Milestone 17) — thin terminal front-end.
//!
//! All application logic now lives in `desktop-core::EchoApp`; this binary only
//! handles console concerns (tracing init, arg parsing, the stdin pairing loop,
//! security prompts, and event logging) and drives the shared app via its small
//! public API. Behavior is identical to the pre-split `desktop` binary (M16).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncBufReadExt;
use tracing_subscriber::EnvFilter;
use transport::keys as keys;
use transport::Event;

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::EchoApp;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Build the shared desktop app: loads/creates identity, signing key, cert
    // and the mutual-TLS configs, and opens the event channel.
    let app = match EchoApp::new(
        FileIdentityStore::new(PathBuf::from("echo_device_id")),
        FileKeyStore::new(PathBuf::from("echo_device_key")),
        PathBuf::from("echo_trust.json"),
    ) {
        Ok(app) => app,
        Err(e) => {
            tracing::error!(error = %e, "desktop core failed to start");
            return;
        }
    };

    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--simulate-phone") => simulate_phone(&app).await,
        Some("--help") | Some("-h") => {
            println!("usage: desktop-cli [--simulate-phone]");
            println!("  default: unified lifecycle mode (discover -> connect -> heartbeat)");
        }
        // Unified lifecycle mode (Milestone 6): drive the ConnectionManager
        // through discovery, connect, heartbeat, and reconnection.
        _ => run_manager(&app).await,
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
/// Unified desktop mode: subscribe to the lifecycle events from
/// [`EchoApp`], spawn the always-on connection loop, and answer any pairing
/// prompt on stdin through the app's shared pairing control.
async fn run_manager(app: &EchoApp) {
    let mut events = app.subscribe();
    let control = app.pairing_control();
    let mut run_task = app.start_connection();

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
/// (Milestone 9). The `pair` command (Milestone 16) opens the shared pairing
/// window so an untrusted peer can be paired for 120 s.
async fn simulate_phone(app: &EchoApp) {
    let pairing_mode = Arc::new(transport::pairing_mode::PairingMode::new());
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

    let pairing = transport::trust::PairingContext::new(
        app.local_fingerprint(),
        Arc::new(transport::trust::FileTrustStore::new(PathBuf::from("echo_trust.json"))),
    );
    transport::phone::run_phone(
        app.identity_store(),
        "Simulated Phone",
        app.server_config(),
        shutdown_rx,
        None,
        pairing,
        pairing_mode,
    )
    .await;
}

async fn wait_for_ctrl_c() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("Ctrl-C received; exiting cleanly"),
        Err(e) => tracing::warn!(error = %e, "failed to wait for Ctrl-C"),
    }
}