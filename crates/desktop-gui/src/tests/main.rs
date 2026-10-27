//! GUI command, transfer, and event tests.
//!
//! The test module is kept separate so the production module stays focused
//! on its runtime responsibilities.

    use super::*;
    use rusqlite::Connection;

    fn notification(id: &str, timestamp_unix: u64) -> protocol::NotificationPostedData {
        protocol::NotificationPostedData {
            id: id.to_owned(),
            package_name: "com.example.messages".to_owned(),
            app_name: "Messages".to_owned(),
            title: "Ada".to_owned(),
            body: "Lunch?".to_owned(),
            timestamp_unix,
            app_icon_base64: Some("aWNvbg==".to_owned()),
            can_reply: true,
            actions: vec![protocol::NotificationAction {
                action_id: "like".to_owned(),
                title: "Like".to_owned(),
            }],
        }
    }

    #[test]
    fn notification_store_upserts_reconciles_and_clears() {
        let store =
            NotificationStore::from_connection(Connection::open_in_memory().unwrap()).unwrap();
        let mut first = notification("one", 10);
        store.upsert(&first).unwrap();
        first.body = "Updated".to_owned();
        store.upsert(&first).unwrap();
        assert_eq!(store.list().unwrap(), vec![first.clone()]);

        let second = notification("two", 20);
        store
            .replace_snapshot(std::slice::from_ref(&second))
            .unwrap();
        assert_eq!(store.list().unwrap(), vec![second.clone()]);

        store.remove(&second.id).unwrap();
        assert!(store.list().unwrap().is_empty());
        store.upsert(&first).unwrap();
        store.clear().unwrap();
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn native_notification_metadata_is_stable_and_readable() {
        assert_eq!(
            native_notification_id("android-key"),
            native_notification_id("android-key")
        );
        assert_ne!(
            native_notification_id("android-key"),
            native_notification_id("other-key")
        );
        assert_eq!(
            native_notification_title("WhatsApp", "Ada"),
            "WhatsApp \u{2022} Ada"
        );
        assert_eq!(native_notification_title("", ""), "Echo Phone");
    }

    #[test]
    fn download_collision_gets_numbered_name() {
        let directory = std::env::temp_dir().join(format!("echo-cli-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("photo.jpg"), b"existing").unwrap();
        std::fs::write(directory.join("photo (1).jpg"), b"existing").unwrap();

        assert_eq!(
            collision_free_destination(&directory, Path::new("photo.jpg")),
            directory.join("photo (2).jpg")
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn push_progress_reports_queued_bytes_for_matching_transfer() {
        let transfer_id = Uuid::new_v4();
        let state = PushState {
            transfer_id,
            display_path: "photo.jpg".to_owned(),
            bytes: None,
            file: None,
            bytes_total: 150_000,
            next_sequence: 2,
            acked_sequence: 1,
            bytes_sent: 131_072,
            accepted: true,
            complete_sent: false,
            paused: false,
            owner_response: None,
        };

        let progress = push_progress_event(
            &Event::FileChunkAckReceived {
                transfer_id,
                sequence: 0,
            },
            &Some(state),
        )
        .expect("matching ACK should produce push progress");
        match progress {
            Event::TransferProgress {
                transfer_id: actual_id,
                bytes_done,
                bytes_total,
            } => {
                assert_eq!(actual_id, transfer_id);
                assert_eq!(bytes_done, 131_072);
                assert_eq!(bytes_total, 150_000);
            }
            other => panic!("expected transfer progress, got {other:?}"),
        }
    }

    #[test]
    fn push_progress_ignores_other_transfer_ack() {
        let transfer_id = Uuid::new_v4();
        let state = PushState {
            transfer_id,
            display_path: "photo.jpg".to_owned(),
            bytes: None,
            file: None,
            bytes_total: 1,
            next_sequence: 1,
            acked_sequence: 0,
            bytes_sent: 1,
            accepted: true,
            complete_sent: false,
            paused: false,
            owner_response: None,
        };

        assert!(push_progress_event(
            &Event::FileChunkAckReceived {
                transfer_id: Uuid::new_v4(),
                sequence: 0,
            },
            &Some(state),
        )
        .is_none());
    }



