//! Desktop productivity database tests.
//!
//! The test module is kept separate so the production module stays focused
//! on its runtime responsibilities.

    use super::*;

    fn store() -> ProductivityStore {
        ProductivityStore::from_connection(Connection::open_in_memory().unwrap()).unwrap()
    }

    #[test]
    fn sms_cache_upserts_and_orders_threads_and_messages() {
        let store = store();
        let old_thread = SmsThreadSummary {
            thread_id: "one".to_owned(),
            display_name: "+100".to_owned(),
            last_body: "old".to_owned(),
            timestamp_unix: 10,
            unread_count: 1,
        };
        let new_thread = SmsThreadSummary {
            thread_id: "two".to_owned(),
            display_name: "+200".to_owned(),
            last_body: "new".to_owned(),
            timestamp_unix: 20,
            unread_count: 0,
        };
        store
            .upsert_sms_threads(&[old_thread.clone(), new_thread.clone()])
            .unwrap();
        assert_eq!(
            store.sms_threads().unwrap(),
            vec![new_thread.clone(), old_thread]
        );
        assert_eq!(store.latest_sms_thread_timestamp().unwrap(), 20);
        let stale_thread = SmsThreadSummary {
            last_body: "stale".to_owned(),
            timestamp_unix: 15,
            unread_count: 9,
            ..new_thread.clone()
        };
        store.upsert_sms_threads(&[stale_thread]).unwrap();
        assert_eq!(store.sms_threads().unwrap()[0], new_thread);

        let later = SmsMessage {
            id: "m2".to_owned(),
            address: "+100".to_owned(),
            body: "later".to_owned(),
            timestamp_unix: 12,
            outgoing: true,
        };
        let earlier = SmsMessage {
            id: "m1".to_owned(),
            address: "+100".to_owned(),
            body: "earlier".to_owned(),
            timestamp_unix: 11,
            outgoing: false,
        };
        store
            .upsert_sms_messages("one", &[later.clone(), earlier.clone(), later.clone()])
            .unwrap();
        assert_eq!(store.sms_messages("one").unwrap(), vec![earlier, later]);
        assert_eq!(store.latest_sms_message_timestamp("one").unwrap(), 12);
    }

    #[test]
    fn call_cache_deduplicates_and_orders_entries() {
        let store = store();
        let older = CallLogEntry {
            number: "+100".to_owned(),
            contact_name: None,
            timestamp_unix: 10,
            duration_seconds: 3,
            direction: CallDirection::Incoming,
        };
        let newer = CallLogEntry {
            number: "+200".to_owned(),
            contact_name: Some("Ada".to_owned()),
            timestamp_unix: 20,
            duration_seconds: 0,
            direction: CallDirection::Missed,
        };
        store
            .upsert_call_logs(&[older.clone(), newer.clone(), newer.clone()])
            .unwrap();
        assert_eq!(store.call_logs().unwrap(), vec![newer, older]);
        assert_eq!(store.latest_call_timestamp().unwrap(), 20);
    }

    #[test]
    fn changing_productivity_source_clears_legacy_and_previous_phone_data() {
        let store = store();
        let call = CallLogEntry {
            number: "+100".to_owned(),
            contact_name: Some("Old phone".to_owned()),
            timestamp_unix: 10,
            duration_seconds: 2,
            direction: CallDirection::Incoming,
        };
        let thread = SmsThreadSummary {
            thread_id: "old-thread".to_owned(),
            display_name: "+100".to_owned(),
            last_body: "old".to_owned(),
            timestamp_unix: 10,
            unread_count: 0,
        };
        store.upsert_call_logs(&[call]).unwrap();
        store.upsert_sms_threads(&[thread]).unwrap();

        assert!(store.set_source_scope("phone-a:key-a").unwrap());
        assert!(store.call_logs().unwrap().is_empty());
        assert!(store.sms_threads().unwrap().is_empty());
        assert!(!store.set_source_scope("phone-a:key-a").unwrap());

        let fresh_thread = SmsThreadSummary {
            thread_id: "fresh-thread".to_owned(),
            display_name: "+200".to_owned(),
            last_body: "fresh".to_owned(),
            timestamp_unix: 20,
            unread_count: 0,
        };
        store.upsert_sms_threads(&[fresh_thread]).unwrap();
        assert!(store.set_source_scope("phone-b:key-b").unwrap());
        assert!(store.call_logs().unwrap().is_empty());
        assert!(store.sms_threads().unwrap().is_empty());
    }


