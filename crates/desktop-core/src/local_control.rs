use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use protocol::Packet;

pub const CONTROL_ADDR: &str = "127.0.0.1:7430";
pub const CONTROL_PROTOCOL_VERSION: u32 = 3;
pub const MAX_CONTROL_LINE_BYTES: usize = 64 * 1024;
const OWNER_FILE: &str = "echo-desktop-owner.tsv";

#[derive(Debug, Clone)]
pub struct OwnerRecord {
    pub pid: u32,
    pub kind: String,
    pub addr: String,
    pub token: String,
}

#[derive(Debug, Clone)]
pub enum ControlCommand {
    Ping,
    Status,
    Subscribe,
    List {
        path: String,
    },
    Thumbnail {
        path: String,
        max_dimension: u32,
    },
    Push {
        path: PathBuf,
        remote_path: String,
        wait_for_completion: bool,
    },
    Pull {
        remote_path: String,
        local_path: Option<PathBuf>,
        wait_for_completion: bool,
    },
    TransferStatus { transfer_id: uuid::Uuid },
    TransferPause { transfer_id: uuid::Uuid },
    TransferResume { transfer_id: uuid::Uuid },
    TransferCancel { transfer_id: uuid::Uuid },
    SendPacket {
        packet: Packet,
    },
    Shutdown,
    PairConfirm,
    PairReject,
}

impl ControlCommand {
    pub fn to_line(&self) -> String {
        match self {
            ControlCommand::Ping => "PING\n".to_string(),
            ControlCommand::Status => "STATUS\n".to_string(),
            ControlCommand::Subscribe => "SUBSCRIBE\n".to_string(),
            ControlCommand::List { path } => format!("LIST\t{}\n", escape(path)),
            ControlCommand::Thumbnail {
                path,
                max_dimension,
            } => format!("THUMBNAIL\t{max_dimension}\t{}\n", escape(path)),
            ControlCommand::Push {
                path,
                remote_path,
                wait_for_completion,
            } => {
                format!(
                    "PUSH\t{}\t{}\t{}\n",
                    escape(&path.to_string_lossy()),
                    escape(remote_path),
                    if *wait_for_completion { "wait" } else { "background" }
                )
            }
            ControlCommand::Pull {
                remote_path,
                local_path,
                wait_for_completion,
            } => format!(
                "PULL\t{}\t{}\t{}\n",
                escape(remote_path),
                escape(
                    &local_path
                        .as_ref()
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ),
                if *wait_for_completion { "wait" } else { "background" },
            ),
            ControlCommand::TransferStatus { transfer_id } => {
                format!("TRANSFER_STATUS\t{transfer_id}\n")
            }
            ControlCommand::TransferPause { transfer_id } => {
                format!("TRANSFER_PAUSE\t{transfer_id}\n")
            }
            ControlCommand::TransferResume { transfer_id } => {
                format!("TRANSFER_RESUME\t{transfer_id}\n")
            }
            ControlCommand::TransferCancel { transfer_id } => {
                format!("TRANSFER_CANCEL\t{transfer_id}\n")
            }
            ControlCommand::SendPacket { packet } => match bincode::serialize(packet) {
                Ok(bytes) => format!("PACKET\t{}\n", bytes_to_hex(&bytes)),
                Err(e) => response_err(&format!("packet serialization failed: {e}")),
            },
            ControlCommand::Shutdown => "SHUTDOWN\n".to_string(),
            ControlCommand::PairConfirm => "PAIR_CONFIRM\n".to_string(),
            ControlCommand::PairReject => "PAIR_REJECT\n".to_string(),
        }
    }

    pub fn parse(line: &str) -> Result<Self, String> {
        let line = line.trim_end_matches(['\r', '\n']);
        let fields: Vec<&str> = line.split('\t').collect();
        let expected = match fields.first().copied() {
            Some("PING" | "STATUS" | "SUBSCRIBE" | "SHUTDOWN" | "PAIR_CONFIRM" | "PAIR_REJECT") => 1,
            Some("LIST") => 2,
            Some("THUMBNAIL") => 3,
            Some("PUSH" | "PULL") => 0,
            Some("TRANSFER_STATUS" | "TRANSFER_PAUSE" | "TRANSFER_RESUME" | "TRANSFER_CANCEL") => 2,
            Some("PACKET") => 2,
            Some(_) => return Err("invalid control command shape".to_owned()),
            None => return Err("empty command".to_owned()),
        };
        let valid_shape = if matches!(fields.first().copied(), Some("PUSH" | "PULL")) {
            matches!(fields.len(), 3 | 4)
        } else {
            fields.len() == expected
        };
        if !valid_shape {
            return Err("invalid control command field count".to_owned());
        }
        let mut parts = fields.into_iter();
        match parts.next() {
            Some("PING") => Ok(ControlCommand::Ping),
            Some("STATUS") => Ok(ControlCommand::Status),
            Some("SUBSCRIBE") => Ok(ControlCommand::Subscribe),
            Some("LIST") => Ok(ControlCommand::List {
                path: unescape(parts.next().ok_or("LIST missing path")?)?,
            }),
            Some("THUMBNAIL") => {
                let max_dimension = parts
                    .next()
                    .ok_or("THUMBNAIL missing max dimension")?
                    .parse::<u32>()
                    .map_err(|e| format!("bad max dimension: {e}"))?;
                Ok(ControlCommand::Thumbnail {
                    max_dimension,
                    path: unescape(parts.next().ok_or("THUMBNAIL missing path")?)?,
                })
            }
            Some("PUSH") => Ok(ControlCommand::Push {
                path: PathBuf::from(unescape(parts.next().ok_or("PUSH missing local path")?)?),
                remote_path: unescape(parts.next().ok_or("PUSH missing remote path")?)?,
                wait_for_completion: parse_wait_mode(parts.next())?,
            }),
            Some("PULL") => {
                let remote_path = unescape(parts.next().ok_or("PULL missing remote path")?)?;
                let local_path = unescape(parts.next().ok_or("PULL missing local path")?)?;
                Ok(ControlCommand::Pull {
                    remote_path,
                    local_path: (!local_path.is_empty()).then_some(PathBuf::from(local_path)),
                    wait_for_completion: parse_wait_mode(parts.next())?,
                })
            }
            Some("TRANSFER_STATUS") => Ok(ControlCommand::TransferStatus {
                transfer_id: parse_transfer_id(parts.next().ok_or("TRANSFER_STATUS missing id")?)?,
            }),
            Some("TRANSFER_PAUSE") => Ok(ControlCommand::TransferPause {
                transfer_id: parse_transfer_id(parts.next().ok_or("TRANSFER_PAUSE missing id")?)?,
            }),
            Some("TRANSFER_RESUME") => Ok(ControlCommand::TransferResume {
                transfer_id: parse_transfer_id(parts.next().ok_or("TRANSFER_RESUME missing id")?)?,
            }),
            Some("TRANSFER_CANCEL") => Ok(ControlCommand::TransferCancel {
                transfer_id: parse_transfer_id(parts.next().ok_or("TRANSFER_CANCEL missing id")?)?,
            }),
            Some("PACKET") => {
                let bytes = hex_to_bytes(parts.next().ok_or("PACKET missing payload")?)?;
                let packet = bincode::deserialize::<Packet>(&bytes)
                    .map_err(|e| format!("bad packet payload: {e}"))?;
                Ok(ControlCommand::SendPacket { packet })
            }
            Some("SHUTDOWN") => Ok(ControlCommand::Shutdown),
            Some("PAIR_CONFIRM") => Ok(ControlCommand::PairConfirm),
            Some("PAIR_REJECT") => Ok(ControlCommand::PairReject),
            Some(other) => Err(format!("unknown command {other}")),
            None => Err("empty command".to_string()),
        }
    }

    pub fn to_request_line(&self, request_id: &str) -> String {
        let command = self.to_line();
        format!("REQ\t{}\t{}", escape(request_id), command)
    }

    pub fn parse_request(line: &str) -> Result<(Option<String>, Self), String> {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if let Some(rest) = trimmed.strip_prefix("REQ\t") {
            let (request_id, command) = rest.split_once('\t').ok_or("REQ missing command")?;
            let request_id = unescape(request_id)?;
            if request_id.is_empty() || request_id.len() > 128 {
                return Err("REQ has invalid request id".to_owned());
            }
            Ok((Some(request_id), Self::parse(command)?))
        } else {
            Ok((None, Self::parse(trimmed)?))
        }
    }
}

pub fn send_command(command: &ControlCommand) -> std::io::Result<String> {
    let addr = active_owner_record()
        .map(|owner| (owner.addr, owner.token))
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no running desktop GUI is registered",
            )
        })?;
    send_command_to_addr(&addr.0, &addr.1, command)
}

pub fn subscribe_events() -> std::io::Result<BufReader<TcpStream>> {
    let addr = active_owner_record()
        .map(|owner| (owner.addr, owner.token))
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no running desktop GUI is registered",
            )
        })?;
    let (addr, token) = addr;
    let addr: SocketAddr = addr.parse().map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("bad control address {addr}: {e}"),
        )
    })?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(authenticated_line(&token, &ControlCommand::Subscribe.to_line()).as_bytes())?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut response = String::new();
    reader.read_line(&mut response)?;
    if !response.starts_with("OK\t") {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            decode_response_message(&response)
                .unwrap_or_else(|| response.trim_end_matches(['\r', '\n']).to_owned()),
        ));
    }
    Ok(reader)
}

pub fn decode_event_line(line: &str) -> Option<String> {
    decode_prefixed_payload(line, "EVENT\t")
}

pub fn response_event_fields(kind: &str, fields: &[String]) -> String {
    let mut line = String::from("EVENT");
    line.push('\t');
    line.push_str(&escape(kind));
    for field in fields {
        line.push('\t');
        line.push_str(&escape(field));
    }
    line.push('\n');
    line
}

pub fn decode_event_fields(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim_end_matches(['\r', '\n']);
    let rest = line.strip_prefix("EVENT\t")?;
    let mut parts = rest.split('\t');
    let kind = unescape(parts.next()?).ok()?;
    let mut fields = Vec::new();
    for part in parts {
        fields.push(unescape(part).ok()?);
    }
    Some((kind, fields))
}

pub fn decode_response_message(line: &str) -> Option<String> {
    decode_prefixed_payload(line, "OK\t").or_else(|| decode_prefixed_payload(line, "ERR\t"))
}

fn send_command_to_addr(
    addr: &str,
    token: &str,
    command: &ControlCommand,
) -> std::io::Result<String> {
    let addr: SocketAddr = addr.parse().map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("bad control address {addr}: {e}"),
        )
    })?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(250))?;
    // A transfer response is completed by an authoritative terminal event;
    // it must not be cut off by an arbitrary wall-clock timeout.
    let read_timeout = match command {
        ControlCommand::Push { .. } | ControlCommand::Pull { .. } => None,
        _ => Some(Duration::from_secs(5)),
    };
    stream.set_read_timeout(read_timeout)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let request_id = uuid::Uuid::new_v4().to_string();
    let request = command.to_request_line(&request_id);
    stream.write_all(authenticated_line(token, &request).as_bytes())?;
    stream.flush()?;

    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response)?;
    let response_id = decode_response_message(&response).and_then(|message| {
        message
            .split_whitespace()
            .find_map(|field| field.strip_prefix("request_id=").map(str::to_owned))
    });
    if response_id.as_deref() != Some(request_id.as_str()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "control response request id does not match request",
        ));
    }
    Ok(response.trim_end_matches(['\r', '\n']).to_string())
}

pub fn register_owner(kind: &str) -> std::io::Result<String> {
    let record = OwnerRecord {
        pid: std::process::id(),
        kind: kind.to_owned(),
        addr: CONTROL_ADDR.to_owned(),
        token: uuid::Uuid::new_v4().to_string(),
    };
    std::fs::write(
        owner_record_path(),
        format!(
            "{}\t{}\t{}\t{}\n",
            record.pid,
            escape(&record.kind),
            escape(&record.addr),
            escape(&record.token)
        ),
    )?;
    Ok(record.token)
}

pub fn active_owner_record() -> Option<OwnerRecord> {
    let record = read_owner_record()?;
    if record.kind != "desktop-gui" {
        return None;
    }
    match send_command_to_addr(&record.addr, &record.token, &ControlCommand::Status) {
        Ok(response) if is_current_gui_status(&response) => Some(record),
        _ => None,
    }
}

fn is_current_gui_status(response: &str) -> bool {
    let Some(message) = response.strip_prefix("OK\t") else {
        return false;
    };
    let fields: Vec<&str> = message.split_whitespace().collect();
    fields.contains(&"owner=desktop-gui")
        && fields.contains(&format!("control={CONTROL_PROTOCOL_VERSION}").as_str())
}

fn read_owner_record() -> Option<OwnerRecord> {
    let text = std::fs::read_to_string(owner_record_path()).ok()?;
    let mut parts = text.trim_end_matches(['\r', '\n']).split('\t');
    let pid = parts.next()?.parse::<u32>().ok()?;
    let kind = unescape(parts.next()?).ok()?;
    let addr = unescape(parts.next()?).ok()?;
    let token = unescape(parts.next()?).ok()?;
    Some(OwnerRecord { pid, kind, addr, token })
}

fn owner_record_path() -> PathBuf {
    std::env::temp_dir().join(OWNER_FILE)
}

pub fn response_ok(message: &str) -> String {
    format!("OK\t{}\n", escape(message))
}

pub fn response_err(message: &str) -> String {
    format!("ERR\t{}\n", escape(message))
}

pub fn response_event(message: &str) -> String {
    response_event_fields("LOG", &[message.to_owned()])
}

pub fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

pub fn hex_to_bytes(hex: &str) -> Result<Vec<u8>, String> {
    let bytes = hex.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err("hex string has odd length".to_owned());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let high = hex_value(pair[0])?;
        let low = hex_value(pair[1])?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn hex_value(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(format!("bad hex byte {byte}")),
    }
}

fn parse_transfer_id(value: &str) -> Result<uuid::Uuid, String> {
    uuid::Uuid::parse_str(value).map_err(|error| format!("invalid transfer id: {error}"))
}

fn parse_wait_mode(value: Option<&str>) -> Result<bool, String> {
    match value {
        None | Some("wait") => Ok(true),
        Some("background") => Ok(false),
        Some(other) => Err(format!("invalid transfer mode {other}")),
    }
}

fn decode_prefixed_payload(line: &str, prefix: &str) -> Option<String> {
    line.trim_end_matches(['\r', '\n'])
        .strip_prefix(prefix)
        .and_then(|payload| unescape(payload).ok())
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => return Err(format!("bad escape \\{other}")),
            None => return Err("trailing escape".to_string()),
        }
    }
    Ok(out)
}

pub fn authenticated_line(token: &str, command_line: &str) -> String {
    format!("AUTH\t{}\t{}", escape(token), command_line)
}

pub fn parse_authenticated_line(line: &str) -> Result<(String, &str), String> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let rest = trimmed
        .strip_prefix("AUTH\t")
        .ok_or("missing control authentication")?;
    let (token, command) = rest.split_once('\t').ok_or("AUTH missing command")?;
    let token = unescape(token)?;
    if token.is_empty() || token.len() > 128 {
        return Err("invalid control authentication token".to_owned());
    }
    Ok((token, command))
}

#[cfg(test)]
mod tests {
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
}
