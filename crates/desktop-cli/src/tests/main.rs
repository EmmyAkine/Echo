//! CLI behavior and presentation tests.
//!
//! These tests intentionally remain close to the CLI implementation while
//! keeping the executable entrypoint focused on runtime orchestration.

use super::*;
use crate::commands::shell_words;

    #[test]
    fn shell_words_preserves_quoted_windows_paths() {
        assert_eq!(
            shell_words(
                r#"push "C:\\Users\\Ada Lovelace\\photo.jpg" "/Download/My Photos/photo.jpg""#
            )
            .unwrap(),
            vec![
                "push",
                r#"C:\Users\Ada Lovelace\photo.jpg"#,
                "/Download/My Photos/photo.jpg",
            ]
        );
    }

    #[test]
    fn shell_words_preserves_single_backslashes_in_windows_paths() {
        assert_eq!(
            shell_words(
                r#"push "C:\Users\Emmy2\Downloads\Echo Phone Downloads\HS\_Tools\_3.5.1.exe""#
            )
            .unwrap(),
            vec![
                "push",
                r#"C:\Users\Emmy2\Downloads\Echo Phone Downloads\HS\_Tools\_3.5.1.exe"#
            ]
        );
    }

    #[test]
    fn shell_words_rejects_unterminated_quotes() {
        assert!(shell_words(r#"list "/storage/emulated/0"#).is_err());
    }

    #[test]
    fn list_human_output_is_a_table_not_raw_json() {
        let response = local_control::response_ok(
            r#"request_id=test listing=[{"name":"photo.jpg","is_dir":false,"size_bytes":2048,"modified_unix":1700000000}]"#,
        );
        let output = format_response(&response, "list", false);
        assert!(output.contains("TYPE"));
        assert!(output.contains("photo.jpg"));
        assert!(!output.trim_start().starts_with('['));
    }

    #[test]
    fn json_output_has_stable_envelope() {
        let response = local_control::response_ok("request_id=test state=Connected control=3");
        let value: serde_json::Value =
            serde_json::from_str(&format_response(&response, "status", true)).unwrap();
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["command"], "status");
        assert_eq!(value["success"], true);
        assert_eq!(value["data"]["android"], "Connected");
    }

    #[test]
    fn error_codes_map_to_stable_exit_categories() {
        assert_eq!(classify_response_error("ERR\tremote file not found\n"), 6);
        assert_eq!(
            error_code("push failed to read local file: The system cannot find the file specified"),
            "LOCAL_NOT_FOUND"
        );
        assert_eq!(classify_response_error("ERR\tphone disconnected\n"), 4);
        assert_eq!(classify_response_error("ERR\ttransfer canceled\n"), 9);
    }

    #[test]
    fn transfer_success_output_exposes_terminal_identity() {
        let response = local_control::response_ok(
            "request_id=test transfer_id=550e8400-e29b-41d4-a716-446655440000 state=completed push complete",
        );
        let output = format_response(&response, "push", false);
        assert!(output.contains("Upload complete"));
        assert!(output.contains("Transfer ID"));
        assert!(output.contains("550e8400-e29b-41d4-a716-446655440000"));
        assert!(!output.contains("request_id="));
    }

    #[test]
    fn human_output_can_be_colored_without_changing_no_color_text() {
        let plain = "Echo Status\n\nAndroid       Connected\n\nAndroid is ready.";
        let colored = colorize_human_output(plain, true);
        assert!(colored.contains("\x1b[1mEcho Status\x1b[0m"));
        assert!(colored.contains("\x1b[32mAndroid       Connected\x1b[0m"));
        assert_eq!(colorize_human_output(plain, false), plain);
    }

    #[test]
    fn json_output_never_contains_terminal_escape_codes() {
        let response = local_control::response_ok("request_id=test state=Connected control=3");
        let output = format_response(&response, "status", true);
        assert!(!output.contains('\x1b'));
    }

    #[test]
    fn shell_hides_background_telemetry_and_raw_listing_events() {
        assert!(!should_display_event("EVENT\tLOG\ttelemetry"));
        assert!(!should_display_event("EVENT\tDIRECTORY_LISTING\t/path\t[]"));
        assert!(should_display_event("EVENT\tTRANSFER_COMPLETE\tid"));
    }

    #[test]
    fn shell_progress_key_identifies_one_transfer() {
        assert_eq!(
            transfer_progress_key("transfer abc: 65536 / 100000 bytes"),
            Some("abc")
        );
        assert_eq!(transfer_progress_key("transfer abc complete"), None);
    }

    #[test]
    fn transfer_progress_is_human_readable() {
        let output = format_event_line_with_elapsed(
            "EVENT\tTRANSFER_PROGRESS\tabc\t5242880\t10485760",
            Duration::from_secs(2),
        );
        assert!(output.contains("50.0% | 5.0 MB / 10.0 MB"));
        assert!(output.contains("2.50 MB/s | ETA 2s"));
        assert!(!output.contains("5242880 / 10485760 bytes"));
    }

