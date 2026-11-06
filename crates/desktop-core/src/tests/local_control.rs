//! Local-control protocol and command parsing tests.
//!
//! The test module is separate from production code so the transport
//! implementation remains easy to scan.

    use super::*;

    #[test]
    fn request_framing_round_trips() {
        let command = ControlCommand::List {
            path: "/storage/emulated/0/My Photos".to_owned(),
        };
        let (request_id, parsed) =
            ControlCommand::parse_request(&command.to_request_line("request-123")).unwrap();
        assert_eq!(request_id.as_deref(), Some("request-123"));
        assert!(
            matches!(parsed, ControlCommand::List { path } if path == "/storage/emulated/0/My Photos")
        );
    }

    #[test]
    fn legacy_commands_remain_parseable() {
        let (request_id, command) = ControlCommand::parse_request("STATUS\n").unwrap();
        assert!(request_id.is_none());
        assert!(matches!(command, ControlCommand::Status));
    }

    #[test]
    fn response_request_id_is_extractable() {
        let response = response_ok("request_id=abc state=Connected");
        let message = decode_response_message(&response).unwrap();
        assert_eq!(
            message
                .split_whitespace()
                .find_map(|field| field.strip_prefix("request_id=")),
            Some("abc")
        );
    }

    #[test]
    fn authentication_framing_round_trips() {
        let line = authenticated_line("secret-token", "STATUS\n");
        let (token, command) = parse_authenticated_line(&line).unwrap();
        assert_eq!(token, "secret-token");
        assert_eq!(command, "STATUS");
    }

    #[test]
    fn unauthenticated_lines_are_rejected() {
        assert!(parse_authenticated_line("STATUS\n").is_err());
    }

    #[test]
    fn extra_command_fields_are_rejected() {
        assert!(ControlCommand::parse("STATUS\tunexpected\n").is_err());
    }

    #[test]
    fn background_transfer_mode_round_trips() {
        let command = ControlCommand::Pull {
            remote_path: "/storage/emulated/0/Download/file.bin".to_owned(),
            local_path: None,
            wait_for_completion: false,
        };
        let parsed = ControlCommand::parse(&command.to_line()).unwrap();
        assert!(matches!(
            parsed,
            ControlCommand::Pull {
                wait_for_completion: false,
                ..
            }
        ));
        let legacy = ControlCommand::parse("PULL\t/remote/file\t\n").unwrap();
        assert!(matches!(
            legacy,
            ControlCommand::Pull {
                wait_for_completion: true,
                ..
            }
        ));
    }

    #[test]
    fn phone_notification_packet_round_trips_through_local_control() {
        let command = ControlCommand::SendPacket {
            packet: Packet::ShowPhoneNotification {
                id: "desktop-cli:test".to_owned(),
                app_name: "Echo Desktop".to_owned(),
                title: "Test notification".to_owned(),
                body: "Hello from the CLI".to_owned(),
            },
        };
        let parsed = ControlCommand::parse(&command.to_line()).unwrap();
        assert!(matches!(
            parsed,
            ControlCommand::SendPacket {
                packet: Packet::ShowPhoneNotification {
                    id,
                    app_name,
                    title,
                    body,
                }
            } if id == "desktop-cli:test"
                && app_name == "Echo Desktop"
                && title == "Test notification"
                && body == "Hello from the CLI"
        ));
    }


