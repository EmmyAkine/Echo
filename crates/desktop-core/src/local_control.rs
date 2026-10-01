use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

pub const CONTROL_ADDR: &str = "127.0.0.1:7430";

#[derive(Debug, Clone)]
pub enum ControlCommand {
    Ping,
    Status,
    List { path: String },
    Thumbnail { path: String, max_dimension: u32 },
    Push { path: PathBuf },
}

impl ControlCommand {
    pub fn to_line(&self) -> String {
        match self {
            ControlCommand::Ping => "PING\n".to_string(),
            ControlCommand::Status => "STATUS\n".to_string(),
            ControlCommand::List { path } => format!("LIST\t{}\n", escape(path)),
            ControlCommand::Thumbnail {
                path,
                max_dimension,
            } => format!("THUMBNAIL\t{max_dimension}\t{}\n", escape(path)),
            ControlCommand::Push { path } => {
                format!("PUSH\t{}\n", escape(&path.to_string_lossy()))
            }
        }
    }

    pub fn parse(line: &str) -> Result<Self, String> {
        let line = line.trim_end_matches(['\r', '\n']);
        let mut parts = line.split('\t');
        match parts.next() {
            Some("PING") => Ok(ControlCommand::Ping),
            Some("STATUS") => Ok(ControlCommand::Status),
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
                path: PathBuf::from(unescape(parts.next().ok_or("PUSH missing path")?)?),
            }),
            Some(other) => Err(format!("unknown command {other}")),
            None => Err("empty command".to_string()),
        }
    }
}

pub fn send_command(command: &ControlCommand) -> std::io::Result<String> {
    let addr: SocketAddr = CONTROL_ADDR.parse().expect("static control address");
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(250))?;
    let read_timeout = match command {
        ControlCommand::Push { .. } => Duration::from_secs(35),
        _ => Duration::from_secs(2),
    };
    stream.set_read_timeout(Some(read_timeout))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(command.to_line().as_bytes())?;
    stream.flush()?;

    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response)?;
    Ok(response.trim_end_matches(['\r', '\n']).to_string())
}

pub fn response_ok(message: &str) -> String {
    format!("OK\t{}\n", escape(message))
}

pub fn response_err(message: &str) -> String {
    format!("ERR\t{}\n", escape(message))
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
