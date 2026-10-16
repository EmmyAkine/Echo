//! Trust store + SAS pairing (Milestone 13) and trust enforcement (Milestone 14).
//!
//! This module holds everything needed for *first-connect trust*: a
//! [`TrustStore`] trait for persisting "this fingerprint is a device I trust",
//! the [`pairing_code`] short-authentication-string derivation both peers show
//! so a human can compare them, and the [`PairingControl`] handle the
//! application layer uses to answer a pending confirm/reject prompt.
//!
//! The wire itself already runs over TLS from Milestone 12; M13 adds the
//! human-in-the-loop step: when a fresh peer connects, both sides block on a
//! oneshot until the human confirms the same 6-digit code on both screens.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::oneshot;
use uuid::Uuid;

/// A store of device fingerprints this peer has explicitly trusted.
///
/// Implementations are stateless file-backed wrappers over a path â€” exactly
/// like [`crate::IdentityStore`] and [`crate::keys::KeyStore`] â€” so every
/// method takes `&self` and the store can be shared behind an `Arc` while the
/// connection path calls `trust()` on it mid-handshake. (The roadmap sketches
/// `&mut self`, but that shape cannot flow through the shared-reference
/// dependency-injection pattern this codebase already uses, nor through the
/// `Arc<dyn TrustStore>` the pairing gate needs; the method set is the spec.)
///
/// Since Milestone 14 an entry also carries the trusted device's `device_id`
/// (the stable [`Uuid`] from its `DeviceInfo`), so a connecting peer can be
/// cross-referenced by identity as well as by fingerprint. That is what lets
/// the gate tell \"this exact key is trusted\" from \"these are the same
/// `device_id` but a *different* key\" â€” the M14 key-change detection.
pub trait TrustStore: Send + Sync {
    /// Whether `fingerprint` has previously been trusted (and persisted).
    fn is_trusted(&self, fingerprint: &[u8; 32]) -> bool;

    /// Persist a new trust entry for `fingerprint`, optionally associated with
    /// the trusted device's stable `device_id` and a human-readable name.
    ///
    /// Replaces any previous entry for the same fingerprint or the same
    /// `device_id` (no duplicate keys after a re-pair or a re-approval).
    fn trust(&self, fingerprint: [u8; 32], device_id: Option<Uuid>, display_name: String);

    /// Remove a trust entry, if present.
    fn forget(&self, fingerprint: &[u8; 32]);

    /// The fingerprint persisted for a trusted `device_id`, if such an entry
    /// exists. Lets the pairing gate detect \"same device, new key\".
    fn fingerprint_for_device(&self, device_id: &Uuid) -> Option<[u8; 32]>;
}

/// One trusted-device record as persisted by [`TrustStore`] implementations.
///
/// The trust file shape is a tiny JSON/text object mapping a lowercase-hex
/// fingerprint to `{display_name, paired_at}`:
///
/// ```json
/// {
///   "a1b2c3â€¦": { "display_name": "Echo Phone", "paired_at": 1693000000 }
/// }
/// ```
///
/// `paired_at` is seconds since the Unix epoch (first-paired timestamp; not
/// consumed yet, but useful for a future "manage paired devices" UI).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustRecord {
    pub display_name: String,
    pub paired_at: u64,
    pub device_id: Option<Uuid>,
}

/// Serialize a set of `(fingerprint_hex, record)` entries into the shared JSON
/// trust-file shape. The exact shape is deliberately tiny so both the desktop
/// and Android stores can use this one encoder without pulling in a JSON
/// library (none is in the local registry, and a new dependency download is
/// to be avoided for an MVP trust file).
pub fn encode_trust_json(entries: &[(String, TrustRecord)]) -> String {
    let mut body = String::new();
    for (i, (hex_fp, rec)) in entries.iter().enumerate() {
        if i > 0 {
            body.push_str(", ");
        }
        body.push('"');
        body.push_str(hex_fp);
        body.push_str("\":{\"display_name\":\"");
        body.push_str(&json_escape(&rec.display_name));
        body.push_str("\",\"paired_at\":");
        body.push_str(&rec.paired_at.to_string());
        if let Some(id) = &rec.device_id {
            body.push_str(",\"device_id\":\"");
            body.push_str(&id.to_string());
            body.push('"');
        }
        body.push('}');
    }
    format!("{{{body}}}")
}

/// Parse [`encode_trust_json`] output back into `(hex_fingerprint, record)`
/// entries. Skips malformed entries rather than failing the whole store, so a
/// hand-edited trust file with one broken entry still loads the rest.
pub fn decode_trust_json(text: &str) -> Vec<(String, TrustRecord)> {
    let mut out = Vec::new();
    let mut i = skip_ws(text, 0);
    if !advance(text, &mut i, '{') {
        return out;
    }
    loop {
        i = skip_ws(text, i);
        if i < text.len() && text.as_bytes()[i] == b'}' {
            break; // trailing close brace
        }
        let Some(hex_fp) = read_string(text, &mut i) else {
            break;
        };
        i = skip_ws(text, i);
        if !advance(text, &mut i, ':') {
            break;
        }
        i = skip_ws(text, i);
        if !advance(text, &mut i, '{') {
            break;
        }
        let mut display_name = String::new();
        let mut paired_at: u64 = 0;
        let mut device_id: Option<Uuid> = None;
        loop {
            i = skip_ws(text, i);
            let Some(field) = read_string(text, &mut i) else {
                break;
            };
            i = skip_ws(text, i);
            if !advance(text, &mut i, ':') {
                break;
            }
            i = skip_ws(text, i);
            if field == "display_name" {
                if let Some(name) = read_string(text, &mut i) {
                    display_name = name;
                }
            } else if field == "paired_at" {
                if let Some(n) = read_u64(text, &mut i) {
                    paired_at = n;
                }
            } else if field == "device_id" {
                if let Some(s) = read_string(text, &mut i) {
                    device_id = Uuid::parse_str(&s).ok();
                }
            }
            i = skip_ws(text, i);
            if advance(text, &mut i, '}') {
                break;
            }
            if !advance(text, &mut i, ',') {
                break;
            }
        }
        // Only keep entries whose key looks like a 64-char fingerprint hex.
        if hex_fp.len() == 64 && oot_is_hex(&hex_fp) {
            out.push((
                hex_fp,
                TrustRecord {
                    display_name,
                    paired_at,
                    device_id,
                },
            ));
        }
        i = skip_ws(text, i);
        if !advance(text, &mut i, ',') {
            break;
        }
    }
    out
}

/// A [`TrustStore`] backed by a file holding the shared JSON trust shape.
///
/// Used by both the desktop build (a file in the working directory) and the
/// Android build (a file inside app-private storage), exactly like the
/// `IdentityStore` / `KeyStore` split: the JSON shape and the parse/emit logic
/// live here so both platforms share one implementation.
pub struct FileTrustStore {
    path: PathBuf,
}

impl FileTrustStore {
    /// Create a store rooted at `path` (the trust file to read and write).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn load(&self) -> Vec<(String, TrustRecord)> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => decode_trust_json(&text),
            Err(_) => Vec::new(),
        }
    }

    fn save(&self, entries: &[(String, TrustRecord)]) {
        let text = encode_trust_json(entries);
        let _ = std::fs::write(&self.path, text);
    }
}

impl TrustStore for FileTrustStore {
    fn is_trusted(&self, fingerprint: &[u8; 32]) -> bool {
        let hex = crate::keys::fingerprint_hex(fingerprint);
        self.load().iter().any(|(fp, _)| *fp == hex)
    }

    fn trust(&self, fingerprint: [u8; 32], device_id: Option<Uuid>, display_name: String) {
        let hex = crate::keys::fingerprint_hex(&fingerprint);
        let mut entries = self.load();
        // Replace any previous entry for the same fingerprint OR the same
        // device_id (no duplicate keys after a re-pair or a key-change
        // re-approval), preserving the rest of the file.
        entries.retain(|(fp, rec)| {
            fp != &hex && !(device_id.is_some() && rec.device_id == device_id)
        });
        entries.push((
            hex,
            TrustRecord {
                display_name,
                paired_at: now_secs(),
                device_id,
            },
        ));
        self.save(&entries);
    }

    fn forget(&self, fingerprint: &[u8; 32]) {
        let hex = crate::keys::fingerprint_hex(fingerprint);
        let mut entries = self.load();
        entries.retain(|(fp, _)| fp != &hex);
        self.save(&entries);
    }

    fn fingerprint_for_device(&self, device_id: &Uuid) -> Option<[u8; 32]> {
        self.load()
            .into_iter()
            .find(|(_, rec)| rec.device_id.as_ref() == Some(device_id))
            .and_then(|(hex, _)| hex_to_fingerprint(&hex))
    }
}

/// Decode a lowercase-hex fingerprint (64 chars) back into `[u8; 32]`.
fn hex_to_fingerprint(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !oot_is_hex(hex) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Seconds since the Unix epoch, used for a trust record's `paired_at`.
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Escape a string for the double-quoted JSON values this module writes.
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for &b in s.as_bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ => out.push(b as char),
        }
    }
    out
}

/// Read a JSON string literal starting at `text[i]` (which must be the open
/// quote); on success advances `i` past the closing quote and returns the
/// unescaped content.
fn read_string(text: &str, i: &mut usize) -> Option<String> {
    let bytes = text.as_bytes();
    if *i >= text.len() || bytes[*i] != b'"' {
        return None;
    }
    *i += 1;
    let mut out = String::new();
    loop {
        if *i >= text.len() {
            return None;
        }
        match bytes[*i] {
            b'"' => {
                *i += 1;
                return Some(out);
            }
            b'\\' => {
                *i += 1;
                if *i >= text.len() {
                    return None;
                }
                let c = bytes[*i];
                *i += 1;
                match c {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    // Unknown escapes stay literal (skip the backslash).
                    _ => {
                        out.push('\\');
                        out.push(c as char);
                    }
                }
            }
            b => {
                out.push(b as char);
                *i += 1;
            }
        }
    }
}

/// Read an unsigned decimal integer at `text[i]`.
fn read_u64(text: &str, i: &mut usize) -> Option<u64> {
    let bytes = text.as_bytes();
    let start = *i;
    let mut n: u64 = 0;
    while *i < text.len() && bytes[*i].is_ascii_digit() {
        n = n.saturating_mul(10).saturating_add((bytes[*i] - b'0') as u64);
        *i += 1;
    }
    if *i == start {
        None
    } else {
        Some(n)
    }
}

fn skip_ws(text: &str, mut i: usize) -> usize {
    let bytes = text.as_bytes();
    while i < text.len()
        && (bytes[i] == b' ' || bytes[i] == b'\t' || bytes[i] == b'\n' || bytes[i] == b'\r')
    {
        i += 1;
    }
    i
}

/// Advance past a single expected byte; false (and unchanged) if it's missing.
fn advance(text: &str, i: &mut usize, expect: char) -> bool {
    if *i < text.len() && text.as_bytes()[*i] == expect as u8 {
        *i += 1;
        true
    } else {
        false
    }
}

fn ascii_hex_digit(b: u8) -> bool {
    (b >= b'0' && b <= b'9') || (b >= b'a' && b <= b'f') || (b >= b'A' && b <= b'F')
}

fn oot_is_hex(s: &str) -> bool {
    s.bytes().all(ascii_hex_digit)
}

/// Short-authentication-string (SAS) pairing code for two device fingerprints.
///
/// Both peers call this with their own fingerprint and the remote's. The two
/// byte arrays are sorted into a canonical (lower, higher) pair first, so the
/// result is identical regardless of which peer is "local" â€” this is the
/// number a human compares on both screens.
///
/// Algorithm: canonical-sort â†’ concatenate â†’ SHA-256 â†’ first 3 bytes as a
/// big-endian integer â†’ modulo 1_000_000 â†’ zero-padded 6-digit decimal.
pub fn pairing_code(local_fp: &[u8; 32], remote_fp: &[u8; 32]) -> String {
    let (lower, higher) = if local_fp <= remote_fp {
        (local_fp, remote_fp)
    } else {
        (remote_fp, local_fp)
    };
    let mut hasher = Sha256::new();
    hasher.update(lower);
    hasher.update(higher);
    let digest = hasher.finalize();
    let value = ((digest[0] as u32) << 16) | ((digest[1] as u32) << 8) | (digest[2] as u32);
    format!("{:06}", value % 1_000_000)
}

/// What the human decided about a pending pairing prompt.
#[derive(Debug, Clone)]
pub enum PairingDecision {
    /// Trust the peer. `display_name` is the name to persist; an empty string
    /// means "fall back to the caller's default name".
    Confirm { display_name: String },
    /// Refuse the connection. The pairing gate tears the link down and the
    /// connection attempt ends without reconnection backoff.
    Reject,
}

/// Application-layer handle for answering an in-flight pairing prompt.
///
/// The pairing gate (inside [`crate::manager::ConnectionManager`] or
/// [`crate::phone`]) installs a `oneshot` sender here while it blocks on the
/// receiver. The UI layer holds a clone of this handle and calls
/// [`PairingControl::confirm_pairing`] / [`PairingControl::reject_pairing`]
/// when the human answers â€” from a stdin prompt on desktop or from the JNI
/// confirm/reject buttons on Android. The handle is deliberately detached from
/// the connection code so it works after the manager has been moved into its
/// own task.
#[derive(Clone, Default)]
pub struct PairingControl {
    pending: Arc<Mutex<Option<oneshot::Sender<PairingDecision>>>>,
}

impl PairingControl {
    /// Create an empty control (no pairing in flight).
    pub fn new() -> Self {
        Self {
            pending: Arc::new(Mutex::new(None)),
        }
    }

    /// Whether a pairing prompt is currently awaiting an answer.
    pub fn pending(&self) -> bool {
        self.pending.lock().unwrap().is_some()
    }

    /// Answer a pending prompt with "trust this device". Does nothing if no
    /// pairing is currently awaiting a decision.
    pub fn confirm_pairing(&self, display_name: &str) {
        if let Some(tx) = self.pending.lock().unwrap().take() {
            let _ = tx.send(PairingDecision::Confirm {
                display_name: display_name.to_string(),
            });
        }
    }

    /// Answer a pending prompt with "refuse this device". Does nothing if no
    /// pairing is currently awaiting a decision.
    pub fn reject_pairing(&self) {
        if let Some(tx) = self.pending.lock().unwrap().take() {
            let _ = tx.send(PairingDecision::Reject);
        }
    }
}

/// Everything the M13 pairing gate needs in one value, injected by the
/// platform that owns the actual storage (desktop file / Android app storage).
#[derive(Clone)]
pub struct PairingContext {
    /// This device's own cert fingerprint (the value its peer will pair with).
    pub local_fp: [u8; 32],
    /// The platform's persistent trust store.
    pub trust: Arc<dyn TrustStore>,
    /// Handle the application layer uses to answer prompts.
    pub control: PairingControl,
}

impl PairingContext {
    /// Convenience: is `peer_fp` already trusted?
    pub fn is_trusted(&self, peer_fp: &[u8; 32]) -> bool {
        self.trust.is_trusted(peer_fp)
    }

    /// Bundle a trust store and a fresh pairing prompt handle for this device.
    pub fn new(local_fp: [u8; 32], trust: Arc<dyn TrustStore>) -> Self {
        Self {
            local_fp,
            trust,
            control: PairingControl::new(),
        }
    }
}
/// How the M13/14 trust gate classifies a connecting peer before any `Hello`.
///
/// Kept as a pure, unit-testable decision (Milestone 14 DoD) so the enforcement
/// path can be verified without spinning up a socket: a caller feeds in the
/// pairing context, the peer's certificate fingerprint, and its `device_id`,
/// and gets back one of the three admission verdicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateDecision {
    /// The presented fingerprint is already in the trust store: admit the peer
    /// with no human in the loop.
    Trusted,
    /// The peer is unrecognized and has no prior entry: show a first-time SAS
    /// pairing prompt (`PairingRequired`).
    PairRequired,
    /// The peer claims a `device_id` that was previously trusted but presented a
    /// *different* certificate fingerprint: surface the old/new fingerprints as
    /// the more serious `TrustedPeerKeyChanged` re-approval.
    KeyChange { old_fingerprint: [u8; 32] },
}

/// Classify a connecting peer (`peer_fp`, `device_id`) against `ctx`'s trust
/// store. The single decision point the manager's `connect` path branches on.
pub fn classify_peer(ctx: &PairingContext, peer_fp: &[u8; 32], device_id: &Uuid) -> GateDecision {
    // Exact fingerprint match is always admitted, whatever the device_id: it is
    // the thing we persisted, so the peer is the device we already trusted.
    if ctx.is_trusted(peer_fp) {
        return GateDecision::Trusted;
    }
    match ctx.trust.fingerprint_for_device(device_id) {
        // Same device_id we've trusted before, but this isn't that key: a
        // replaced/reset device or an interception, never silently re-trusted.
        Some(known) if known != *peer_fp => GateDecision::KeyChange {
            old_fingerprint: known,
        },
        // Unknown device, or the stored key already equals the presented one
        // (transitively trusted but unreachable here because it would have hit
        // the `is_trusted` branch): first-time / plain re-pair.
        _ => GateDecision::PairRequired,
    }
}



/// Install a pairing prompt and block until the human confirms or rejects, or
/// the M14 pairing timeout elapses.
///
/// Called by both connection sides *after* the M12 TLS handshake and *before*
/// any `Hello`. On `Confirmed` the peer fingerprint is persisted via
/// [`TrustStore::trust`] (using `default_name` when the UI gave none) and the
/// caller proceeds to the normal handshake; on `Rejected` or `TimedOut` the
/// caller tears the connection down without retrying (a deliberate refusal or
/// abandonment is not an M7-class drop).
///
/// `device_id` is the peer's stable [`Uuid`] if known (the manager learns it
/// from discovery; the phone role has not yet seen a `DeviceInfo` and passes
/// `None`). It is persisted alongside the fingerprint so future connections
/// can be cross-referenced by identity.
pub async fn await_pairing(
    ctx: &PairingContext,
    peer_fp: &[u8; 32],
    device_id: Option<Uuid>,
    default_name: &str,
) -> PairingOutcome {
    let (tx, rx) = oneshot::channel();
    *ctx.control.pending.lock().unwrap() = Some(tx);
    let decision = match tokio::time::timeout(PAIRING_TIMEOUT, rx).await {
        // The human answered before the timeout.
        Ok(Ok(d)) => d,
        // The control handle was dropped while we waited; nothing to trust.
        Ok(Err(_closed)) => PairingDecision::Reject,
        // 60 s elapsed with no answer: treat as a refusal, surfaced as timeout.
        Err(_elapsed) => {
            // Drop the dead pending sender so a late UI answer is a no-op.
            let _ = ctx.control.pending.lock().unwrap().take();
            return PairingOutcome::TimedOut;
        }
    };
    match decision {
        PairingDecision::Confirm { display_name } => {
            let name = if display_name.is_empty() {
                default_name.to_string()
            } else {
                display_name
            };
            ctx.trust.trust(*peer_fp, device_id, name);
            PairingOutcome::Confirmed
        }
        PairingDecision::Reject => PairingOutcome::Rejected,
    }
}

/// How long the pairing gate waits for a human to answer a prompt before
/// treating it as a refusal (Milestone 14).
pub const PAIRING_TIMEOUT: Duration = Duration::from_secs(60);

/// The outcome of one pairing-gate wait, reported by [`await_pairing`] so the
/// caller can distinguish a human rejection from a silent timeout (both end
/// the connection attempt without reconnection backoff, but surface differently).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingOutcome {
    /// The human confirmed; the peer fingerprint was persisted to the store and
    /// the connection proceeds to the normal `Hello` handshake.
    Confirmed,
    /// The human explicitly rejected the prompt; tear the connection down.
    Rejected,
    /// The M14 pairing timeout elapsed with no answer; behave exactly as an
    /// explicit reject, but surface it as a timeout.
    TimedOut,
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys;

    fn fp(seed: u8) -> [u8; 32] {
        [seed; 32]
    }

    #[test]
    fn pairing_code_is_6_digit_decimal_and_order_independent() {
        let a = fp(1);
        let b = fp(2);
        let code = pairing_code(&a, &b);
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
        // Swapping local/remote must not change the code (canonical sort).
        assert_eq!(code, pairing_code(&b, &a));
    }

    #[test]
    fn pairing_code_differentiates_pairs() {
        let a = fp(0x11);
        let b = fp(0x22);
        let c = fp(0x33);
        let ab = pairing_code(&a, &b);
        assert_ne!(ab, pairing_code(&a, &a), "pairing with self must differ");
        assert_ne!(ab, pairing_code(&b, &c), "different pair must differ");
        assert_eq!(pairing_code(&b, &a), ab);
    }

    #[test]
    fn trust_json_round_trip() {
        let entries = vec![
            (
                keys::fingerprint_hex(&fp(7)),
                TrustRecord {
                    display_name: "Echo Phone".to_string(),
                    paired_at: 1_693_000_000,
                    device_id: Some(Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000").unwrap()),
                },
            ),
            (
                keys::fingerprint_hex(&fp(8)),
                TrustRecord {
                    display_name: "Desktop \"Quoted\" \\ name".to_string(),
                    paired_at: 0,
                    device_id: None,
                },
            ),
        ];
        let text = encode_trust_json(&entries);
        assert!(text.starts_with('{') && text.ends_with('}'));
        assert_eq!(decode_trust_json(&text), entries);
    }

    #[test]
    fn trust_json_tolerates_bad_entries() {
        let good = (
            keys::fingerprint_hex(&fp(3)),
            TrustRecord {
                display_name: "Phone".to_string(),
                paired_at: 42,
                device_id: None,
            },
        );
        let bad = "{\"zzz\":{\"display_name\":\"broken\"}}";
        let text = format!("{}, {}", encode_trust_json(&[good.clone()]), bad);
        assert_eq!(decode_trust_json(&text), vec![good]);
    }

    #[cfg(test)]
    struct MemStore {
        inner: std::sync::Mutex<
            std::collections::HashMap<String, (std::option::Option<Uuid>, String)>,
        >,
    }

    #[cfg(test)]
    impl TrustStore for MemStore {
        fn is_trusted(&self, fingerprint: &[u8; 32]) -> bool {
            self.inner
                .lock()
                .unwrap()
                .contains_key(&keys::fingerprint_hex(fingerprint))
        }
        fn trust(&self, fingerprint: [u8; 32], device_id: Option<Uuid>, display_name: String) {
            let mut guard = self.inner.lock().unwrap();
            let hex = keys::fingerprint_hex(&fingerprint);
            // Mirror FileTrustStore: no duplicate entries for the same device_id.
            if let Some(id) = &device_id {
                guard.retain(|_, (d, _)| d.as_ref() != Some(id));
            }
            guard.insert(hex, (device_id, display_name));
        }
        fn forget(&self, fingerprint: &[u8; 32]) {
            self.inner.lock().unwrap().remove(&keys::fingerprint_hex(fingerprint));
        }
        fn fingerprint_for_device(&self, device_id: &Uuid) -> Option<[u8; 32]> {
            let guard = self.inner.lock().unwrap();
            for (hex, (id, _)) in guard.iter() {
                if id.as_ref() == Some(device_id) {
                    let mut out = [0u8; 32];
                    for (i, byte) in out.iter_mut().enumerate() {
                        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
                    }
                    return Some(out);
                }
            }
            None
        }
    }

    fn mem_ctx() -> (PairingContext, PairingControl) {
        let control = PairingControl::new();
        let ctx = PairingContext {
            local_fp: fp(0xAA),
            trust: Arc::new(MemStore {
                inner: std::sync::Mutex::new(std::collections::HashMap::new()),
            }),
            control: control.clone(),
        };
        (ctx, control)
    }

    // Drives `await_pairing` concurrently: it installs its prompt and blocks, so
    // the test answers the prompt only after it has been installed.
    async fn drive_await_pairing(
        ctx: &PairingContext,
        peer_fp: [u8; 32],
        device_id: Option<Uuid>,
    ) -> tokio::task::JoinHandle<PairingOutcome> {
        let c = PairingContext {
            local_fp: ctx.local_fp,
            trust: ctx.trust.clone(),
            control: ctx.control.clone(),
        };
        tokio::spawn(async move { await_pairing(&c, &peer_fp, device_id, "Unknown device").await })
    }

    #[tokio::test]
    async fn await_pairing_confirm_trusts_and_resolves() {
        let (ctx, control) = mem_ctx();
        let peer_fp = fp(0xBB);
        let device_id = Uuid::parse_str("550e8400-e29b-41d4-a716-446655440001").unwrap();
        assert!(!ctx.is_trusted(&peer_fp));

        let task = drive_await_pairing(&ctx, peer_fp, Some(device_id)).await;
        // Wait for the gate to install its prompt, then answer "trust it".
        while !control.pending() {
            tokio::task::yield_now().await;
        }
        control.confirm_pairing("Desktop");

        assert_eq!(task.await.unwrap(), PairingOutcome::Confirmed);
        assert!(ctx.is_trusted(&peer_fp));
        // The device_id must be persisted and cross-reference back to the fp.
        assert_eq!(ctx.trust.fingerprint_for_device(&device_id), Some(peer_fp));
    }

    #[tokio::test]
    async fn await_pairing_reject_is_err_and_does_not_trust() {
        let (ctx, control) = mem_ctx();
        let peer_fp = fp(0xCC);

        let task = drive_await_pairing(&ctx, peer_fp, None).await;
        while !control.pending() {
            tokio::task::yield_now().await;
        }
        control.reject_pairing();

        assert_eq!(task.await.unwrap(), PairingOutcome::Rejected);
        assert!(!ctx.is_trusted(&peer_fp));
    }

    #[test]
    fn trust_cross_ref_by_device_and_rekey() {
        // M14: once an entry carries a device_id, fingerprints can be found by
        // identity, and re-keying a device replaces rather than duplicates.
        let store = MemStore {
            inner: std::sync::Mutex::new(std::collections::HashMap::new()),
        };
        let id = Uuid::parse_str("550e8400-e29b-41d4-a716-446655440002").unwrap();
        let old = fp(0x21);
        let new = fp(0x22);

        let t: &dyn TrustStore = &store;
        t.trust(old, Some(id), "Phone".to_string());
        assert_eq!(t.fingerprint_for_device(&id), Some(old));
        assert!(t.is_trusted(&old));

        // Same device_id, different key: re-approval replaces the old entry.
        t.trust(new, Some(id), "Phone".to_string());
        assert_eq!(t.fingerprint_for_device(&id), Some(new));
        assert!(!t.is_trusted(&old));
        assert!(t.is_trusted(&new));
    }

    #[test]
    fn classify_peer_enforces_trust() {
        // M14 enforcement classification: the gate must admit a known key,
        // prompt for an unknown device, and (critically for M14) flag a trusted
        // device that presents a *different* key instead of re-trusting it.
        let (ctx, _control) = mem_ctx();
        let a = fp(0x31);
        let b = fp(0x32);
        let c = fp(0x33);
        let id_a = Uuid::parse_str("550e8400-e29b-41d4-a716-446655440003").unwrap();
        let id_b = Uuid::parse_str("550e8400-e29b-41d4-a716-446655440004").unwrap();

        // Pre-seed the store: device `id_a` is trusted with key `a`.
        ctx.trust.trust(a, Some(id_a), "Phone".to_string());

        // 1. Known fingerprint, matching id -> admitted immediately.
        assert_eq!(classify_peer(&ctx, &a, &id_a), GateDecision::Trusted);
        // 2. Same fingerprint, different id claim -> still trusted (the key is
        //    authoritative; an attacker cannot forge the persisted key).
        assert_eq!(classify_peer(&ctx, &a, &id_b), GateDecision::Trusted);
        // 3. Unknown device + unknown key -> first-time pairing prompt.
        assert_eq!(classify_peer(&ctx, &c, &id_b), GateDecision::PairRequired);
        // 4. M14: known device_id but a *different* key -> the serious signal.
        assert_eq!(
            classify_peer(&ctx, &b, &id_a),
            GateDecision::KeyChange {
                old_fingerprint: a
            }
        );
    }
}
