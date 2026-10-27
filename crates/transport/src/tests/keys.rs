//! Identity and certificate-key tests.
//!
//! The test module is separate from production code so the transport
//! implementation remains easy to scan.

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



