//! Parsing for the interactive Echo CLI shell.

use desktop_core::local_control::ControlCommand;
use protocol::Packet;
use std::path::PathBuf;

/// A parsed interactive-shell input.
#[derive(Debug)]
pub(crate) enum ShellCommand {
    Command(ControlCommand),
    Help,
    Quit,
}

/// Build the desktop-originated notification packet sent to the connected
/// Android phone. The desktop CLI is only a local-control client; the running
/// desktop GUI owns the Echo connection and sends this packet over it.
pub(crate) fn show_phone_notification_command(
    title: &str,
    body: &str,
) -> Result<ControlCommand, String> {
    if title.trim().is_empty() {
        return Err("notification title must not be empty".to_owned());
    }
    if body.trim().is_empty() {
        return Err("notification body must not be empty".to_owned());
    }

    Ok(ControlCommand::SendPacket {
        packet: Packet::ShowPhoneNotification {
            id: format!("desktop-cli:{}", uuid::Uuid::new_v4()),
            app_name: "Echo Desktop".to_owned(),
            title: title.to_owned(),
            body: body.to_owned(),
        },
    })
}

/// Converts one shell line into a command or a user-facing validation error.
pub(crate) fn parse_shell_command(line: &str) -> Result<ShellCommand, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("empty command".to_owned());
    }
    let args = shell_words(trimmed)?;
    let command = args.first().map(String::as_str).unwrap_or_default();
    match command {
        "help" | "h" | "?" => Ok(ShellCommand::Help),
        "quit" | "exit" => Ok(ShellCommand::Quit),
        "status" | "st" => Ok(ShellCommand::Command(ControlCommand::Status)),
        "list" | "ls" if args.len() == 2 => Ok(ShellCommand::Command(ControlCommand::List {
            path: args[1].clone(),
        })),
        "push" | "send" if args.len() >= 2 => Ok(ShellCommand::Command(ControlCommand::Push {
            path: PathBuf::from(&args[1]),
            remote_path: args.get(2).cloned().unwrap_or_default(),
            wait_for_completion: false,
        })),
        "pull" if args.len() >= 2 => {
            let local_path = args.get(2).cloned().unwrap_or_default();
            Ok(ShellCommand::Command(ControlCommand::Pull {
                remote_path: args[1].clone(),
                local_path: (!local_path.is_empty()).then_some(PathBuf::from(local_path)),
                wait_for_completion: false,
            }))
        }
        "notify" | "notification" if args.len() == 3 => Ok(ShellCommand::Command(
            show_phone_notification_command(&args[1], &args[2])?,
        )),
        "transfer" if args.len() == 3 => {
            let transfer_id = uuid::Uuid::parse_str(&args[2])
                .map_err(|error| format!("invalid transfer id: {error}"))?;
            let command = match args[1].as_str() {
                "status" => ControlCommand::TransferStatus { transfer_id },
                "pause" => ControlCommand::TransferPause { transfer_id },
                "resume" => ControlCommand::TransferResume { transfer_id },
                "cancel" => ControlCommand::TransferCancel { transfer_id },
                action => return Err(format!("unknown transfer action `{action}`")),
            };
            Ok(ShellCommand::Command(command))
        }
        "list" | "ls" => Err("usage: list <remote-path>".to_owned()),
        "push" | "send" => Err("usage: push <local-path> [remote-path]".to_owned()),
        "pull" => Err("usage: pull <remote-path> [local-path]".to_owned()),
        "notify" | "notification" => Err("usage: notify <title> <body>".to_owned()),
        other => Err(format!("unknown command `{other}`; type `help`")),
    }
}

/// Splits shell words while preserving quoted paths and escaped characters.
pub(crate) fn shell_words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match quote {
            Some(q) if ch == q => quote = None,
            Some('"') if ch == '\\' => {
                if matches!(chars.peek(), Some('"') | Some('\\')) {
                    escaped = true;
                } else {
                    current.push('\\');
                }
            }
            Some(_) => current.push(ch),
            None => match ch {
                '\\' if matches!(
                    chars.peek(),
                    Some(' ') | Some('\t') | Some('\\') | Some('"') | Some('\'')
                ) =>
                {
                    escaped = true
                }
                '\\' => current.push('\\'),
                '\'' | '"' => quote = Some(ch),
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        words.push(std::mem::take(&mut current));
                    }
                }
                c => current.push(c),
            },
        }
    }
    if escaped {
        return Err("unterminated escape".to_owned());
    }
    if quote.is_some() {
        return Err("unterminated quote".to_owned());
    }
    if !current.is_empty() {
        words.push(current);
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_shell_command_builds_phone_notification_packet() {
        let ShellCommand::Command(ControlCommand::SendPacket {
            packet:
                Packet::ShowPhoneNotification {
                    id,
                    app_name,
                    title,
                    body,
                },
        }) = parse_shell_command(r#"notify "Echo test" "Hello from the desktop""#).unwrap()
        else {
            panic!("expected a phone notification packet");
        };

        assert!(id.starts_with("desktop-cli:"));
        assert_eq!(app_name, "Echo Desktop");
        assert_eq!(title, "Echo test");
        assert_eq!(body, "Hello from the desktop");
    }

    #[test]
    fn notify_shell_command_requires_title_and_body() {
        assert_eq!(
            parse_shell_command("notify only-title").unwrap_err(),
            "usage: notify <title> <body>"
        );
        assert_eq!(
            parse_shell_command(r#"notify "" "body""#).unwrap_err(),
            "usage: notify <title> <body>"
        );
    }
}
