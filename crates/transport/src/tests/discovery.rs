//! Discovery packet parsing tests.
//!
//! The test module is separate from production code so the transport
//! implementation remains easy to scan.

    use super::*;

    #[test]
    fn parse_request_extracts_fingerprint() {
        let mut fp: [u8; 32] = [0u8; 32];
        for i in 0..32 {
            fp[i] = i as u8;
        }
        let mut payload = vec![0u8; DISCOVERY_MAGIC.len() + REQUESTER_FP_LEN];
        for i in 0..DISCOVERY_MAGIC.len() {
            payload[i] = DISCOVERY_MAGIC[i];
        }
        for i in 0..REQUESTER_FP_LEN {
            payload[DISCOVERY_MAGIC.len() + i] = fp[i];
        }
        assert_eq!(parse_request(&payload), Some(fp));
    }

    #[test]
    fn parse_request_rejects_wrong_magic_or_short() {
        // Wrong length (and wrong magic): not a well-formed V2 probe.
        assert!(parse_request(b"garbage bytes here").is_none());
        // Correct magic but too short to carry a fingerprint.
        let mut magic_only = vec![0u8; DISCOVERY_MAGIC.len()];
        for i in 0..DISCOVERY_MAGIC.len() {
            magic_only[i] = DISCOVERY_MAGIC[i];
        }
        assert!(parse_request(&magic_only).is_none());
    }



