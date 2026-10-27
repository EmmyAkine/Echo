//! Trust-store and pairing-gate tests.
//!
//! The test module is separate from production code so the transport
//! implementation remains easy to scan.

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



