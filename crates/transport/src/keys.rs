//! Persistent keypair + self-signed certificate helpers (Milestone 11).
//!
//! M13/M14 anchor trust in an unforgeable keypair rather than a random UUID.
//! This module supplies a stable, persisted Ed25519 keypair — separately from,
//! and before, TLS itself — and derives a self-signed X.509 certificate plus
//! its SHA-256 fingerprint for pairing codes and trust comparisons. No pairing,
//! handshake, or trust enforcement lives here; that's M13/M14.

use ed25519_dalek::SigningKey;
use rcgen::{Certificate, CertificateParams};
use sha2::{Digest, Sha256};

/// Mirror of [`crate::IdentityStore`] for the cryptographic keypair.
///
/// Each platform supplies its own storage (a file on desktop, app-private
/// storage on Android) without `transport` knowing anything about filesystems —
/// the same dependency-injection principle as `IdentityStore`.
pub trait KeyStore: Send + Sync {
    /// Return the persisted signing key, creating and persisting a new one if
    /// none exists yet.
    fn get_or_create_keypair(&self) -> SigningKey;
}

/// Generate a fresh Ed25519 signing key from the OS RNG.
pub fn new_signing_key() -> SigningKey {
    let seed: [u8; 32] = rand::random();
    SigningKey::from_bytes(&seed)
}

/// Build a self-signed X.509 certificate tied to `keypair`.
///
/// The certificate DER is regenerable from the persisted key seed on every
/// run, so it does not itself need to be persisted. The subject alt name
/// carries a placeholder `echo.local`; the important property is that the cert
/// public key is derived from `keypair`, not a fresh key rcgen generated.
pub fn build_self_signed_cert(keypair: &SigningKey) -> Result<Certificate, rcgen::Error> {
    let der: rustls_pki_types::PrivatePkcs8KeyDer = seed_only_pkcs8_der(&keypair.to_bytes()).into();
    let key_pair = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&der, &rcgen::PKCS_ED25519)?;
    let params = CertificateParams::new(vec!["echo.local".to_string()])?;
    params.self_signed(&key_pair)
}

/// SHA-256 of the DER-encoded certificate. This is the value M13/M14 use for
/// pairing codes and trust comparisons, so pick it and stay consistent.
pub fn cert_fingerprint(cert_der: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(cert_der);
    let out = hasher.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

/// Format a fingerprint as lowercase hex (for startup logging / pairing codes).
pub fn fingerprint_hex(fp: &[u8; 32]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(64);
    for b in fp {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Hex-encode a signing key's 32-byte seed (for persistence in a readable
/// file, shared by the desktop and Android stores so both use one shape).
pub fn seed_hex(key: &SigningKey) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(64);
    for b in key.to_bytes() {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Parse a lowercase-hex seed back into an Ed25519 signing key. Returns `None`
/// if the text is not exactly 64 hex characters.
pub fn seed_from_hex(hex: &str) -> Option<SigningKey> {
    let t = hex.trim();
    if t.len() != 64 {
        return None;
    }
    let mut bytes = [0u8; 32];
    for i in 0..32 {
        bytes[i] = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(SigningKey::from_bytes(&bytes))
}

/// Encode an Ed25519 *seed* (32 bytes) as a PKCS#8 v1 `PrivateKeyInfo`.
///
/// This is the minimal seed-only form `ring`'s Ed25519 parser
/// (`from_pkcs8_maybe_unchecked`) accepts: the `privateKey` field is just the
/// raw seed inside an `OCTET STRING`, with the public key derived on import.
/// It is a hand-rolled DER because the only alternative is pulling in a full
/// ASN.1 writer for a constant 48-byte layout.
fn seed_only_pkcs8_der(seed: &[u8; 32]) -> Vec<u8> {
    let mut der = Vec::with_capacity(48);
    der.extend_from_slice(&[0x30, 0x2e]); // SEQUENCE(46)
    der.extend_from_slice(&[0x02, 0x01, 0x00]); // version INTEGER 0
    der.extend_from_slice(&[0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70]); // SEQUENCE { OID 1.3.101.112 } = id-Ed25519
    der.push(0x04);
    der.push(0x22); // privateKey OCTET STRING, length 34
    der.push(0x04);
    der.push(0x20); // inner OCTET STRING, length 32 (the seed)
    der.extend_from_slice(seed);
    der
}

//noinspection SpellCheckingInspection
/// Load a signing key's seed as an owned PKCS#8 `PrivateKeyDer`, the shape
/// rustls's config builders want for mutual TLS (Milestone 12). Same DER bytes
/// `build_self_signed_cert` feeds to rcgen/ring, so the key material is
/// consistent across cert generation and TLS config.
pub fn pkcs8_der(key: &SigningKey) -> rustls_pki_types::PrivatePkcs8KeyDer<'static> {
    seed_only_pkcs8_der(&key.to_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_der_roundtrip_is_48_bytes() {
        let seed = [0x42u8; 32];
        let der = seed_only_pkcs8_der(&seed);
        assert_eq!(der.len(), 48);
        // Re-parsing the same seed must reproduce the same key (accepted without
        // error) and expose the public point, as an SPKI, identical to the one
        // ed25519-dalek derives from the same seed — a cross-crate check that the
        // hand-rolled DER isn't corrupting the seed.
        let gk = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(
            &der.into(),
            &rcgen::PKCS_ED25519,
        )
        .expect("ring should accept seed-only PKCS#8");
        assert_eq!(gk.public_key_der(), expected_ed25519_spki(&seed));
    }

    /// The X.509 `SubjectPublicKeyInfo` that ed25519-dalek's public key should
    /// map to, built independently of rcgen so the test isn't self-referential.
    fn expected_ed25519_spki(seed: &[u8; 32]) -> Vec<u8> {
        use ed25519_dalek::VerifyingKey;
        let raw = VerifyingKey::from(&SigningKey::from_bytes(seed))
            .to_bytes(); // 32-byte compressed point
        let mut spki = vec![
            0x30, 0x2a, // SEQUENCE(42)
            0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, // AlgorithmIdentifier { id-Ed25519 }
            0x03, 0x21, 0x00, // BIT STRING(33) = 0 unused-bits byte + 32-byte point
        ];
        spki.extend_from_slice(&raw);
        spki
    }

    #[test]
    fn build_cert_then_fingerprint() {
        let key = new_signing_key();
        let cert = build_self_signed_cert(&key).expect("self-signed cert builds");
        let fp = cert_fingerprint(cert.der().as_ref());
        assert_eq!(fp.len(), 32);
        // Fingerprint is stable for the same cert bytes.
        assert_eq!(fp, cert_fingerprint(cert.der().as_ref()));
        // (fingerprint_hex gives lowercase hex with no separators)
        assert_eq!(fingerprint_hex(&fp).len(), 64);
    }
}