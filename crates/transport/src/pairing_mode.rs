//! Milestone 16: an explicit, time-boxed pairing window.
//!
//! The phone/listener consults this handle in two places before ever showing a
//! human a pairing prompt: when answering a discovery probe from an unknown
//! fingerprint, and after a direct TLS connect from an untrusted peer. When the
//! window is closed, unknown peers are ignored / rejected with no prompt at
//! all — a stranger's probe on a shared network gets silence, and a stranger
//! who bypasses discovery and hits the TCP port gets torn down before any
//! `PairingRequired`.
//!
//! It is deliberately a *shared* handle (`Arc<PairingMode>`) threaded into the
//! phone role, so the UI (`--simulate-phone` stdin or the Android "Add a new
//! PC" button) can open the window and the discovery/connect paths can observe
//! it from any thread.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

/// A shared, time-boxed pairing window. It is open for `duration` after
/// [`PairingMode::open`] is called, and becomes closed again once the deadline
/// passes or [`PairingMode::close`] is called.
pub struct PairingMode {
    deadline: Arc<Mutex<Option<Instant>>>,
}

impl PairingMode {
    /// Create a pairing window that starts closed.
    pub fn new() -> Self {
        Self {
            deadline: Arc::new(Mutex::new(None)),
        }
    }

    /// Open the pairing window for `duration`, measured from now.
    pub fn open(&self, duration: Duration) {
        *self.deadline.lock().unwrap() = Some(Instant::now() + duration);
    }

    /// Close the pairing window immediately, if it was open.
    pub fn close(&self) {
        *self.deadline.lock().unwrap() = None;
    }

    /// Whether the pairing window is currently open (i.e. a deadline is set and
    /// has not yet passed). An expired deadline is cleared as a side effect so
    /// the mode does not linger in a stale "open" state.
    pub fn is_open(&self) -> bool {
        let now = Instant::now();
        let mut slot = self.deadline.lock().unwrap();
        match slot.as_ref() {
            Some(until) if *until > now => true,
            _ => {
                *slot = None;
                false
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/pairing_mode.rs"]
mod tests;
