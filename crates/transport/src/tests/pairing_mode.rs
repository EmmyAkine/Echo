//! Pairing-window lifecycle tests.
//!
//! The test module is separate from production code so the transport
//! implementation remains easy to scan.

    use super::*;

    #[test]
    fn mode_begins_closed_and_close_closes() {
        let m = PairingMode::new();
        assert!(!m.is_open());
        m.open(Duration::from_secs(60));
        assert!(m.is_open());
        m.close();
        assert!(!m.is_open());
    }

    #[tokio::test]
    async fn mode_expires_after_deadline() {
        let m = PairingMode::new();
        m.open(Duration::from_millis(1));
        assert!(m.is_open());
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!m.is_open());
    }



