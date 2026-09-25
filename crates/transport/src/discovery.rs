//! UDP discovery — a tiny connectionless request/response for finding peers.
//!
//! The outbound probe (Milestone 16) is `[magic][requester_fingerprint]` where
//! `requester_fingerprint` is the M11 cert fingerprint of the device sending
//! the probe. The fingerprint is public (it is exchanged during TLS anyway), so
//! broadcasting it is safe, and it lets the *listener* decide — without any
//! higher-layer handshake — whether this requester is already trusted (reply
//! immediately) or only allowed in while pairing mode is open (Milestone 16).
//! The *reply* carries structured data, so it uses the full `protocol` frame
//! format.

use protocol::Packet;
use std::net::SocketAddr;

/// Magic bytes identifying an Echo discovery request (Milestone 16 bump).
pub const DISCOVERY_MAGIC: &[u8] = b"ECHO_DISCOVER_V2";

/// Number of fingerprint bytes carried after the magic in a discovery request.
pub const REQUESTER_FP_LEN: usize = 32;

/// Send one discovery request to `broadcast_addr`, advertising our own cert
/// `fingerprint` (Milestone 16) so the listener can gate its reply on it.
pub async fn broadcast_discovery(
    socket: &tokio::net::UdpSocket,
    broadcast_addr: SocketAddr,
    fingerprint: &[u8; 32],
) -> std::io::Result<()> {
    let mut payload = vec![0u8; DISCOVERY_MAGIC.len() + REQUESTER_FP_LEN];
    for i in 0..DISCOVERY_MAGIC.len() {
        payload[i] = DISCOVERY_MAGIC[i];
    }
    for i in 0..REQUESTER_FP_LEN {
        payload[DISCOVERY_MAGIC.len() + i] = fingerprint[i];
    }
    socket
        .send_to(&payload, broadcast_addr)
        .await
        .map(|_| ())
}

/// Parse a Milestone 16 discovery request (`[magic][fingerprint]`) and return
/// the requester's advertised cert fingerprint, or `None` if `buf` is not a
/// well-formed V2 probe.
pub fn parse_request(buf: &[u8]) -> Option<[u8; 32]> {
    let m = DISCOVERY_MAGIC.len();
    if buf.len() < m + REQUESTER_FP_LEN || buf[..m] != *DISCOVERY_MAGIC {
        return None;
    }
    let mut fp: [u8; 32] = [0u8; 32];
    for i in 0..REQUESTER_FP_LEN {
        fp[i] = buf[m + i];
    }
    Some(fp)
}

/// Wait for the next discovery request and return the requester's address.
///
/// Any datagram that does not carry [`DISCOVERY_MAGIC`] is ignored and
/// listening continues.
pub async fn listen_for_discovery(socket: &tokio::net::UdpSocket) -> std::io::Result<SocketAddr> {
    let mut buf = vec![0u8; 256];
    loop {
        let (n, from) = socket.recv_from(&mut buf).await?;
        if buf[..n] == *DISCOVERY_MAGIC {
            return Ok(from);
        }
    }
}

/// Send a framed [`Packet::DeviceInfo`] reply to `to`.
pub async fn send_device_info(
    socket: &tokio::net::UdpSocket,
    to: SocketAddr,
    device: &Packet,
) -> std::io::Result<()> {
    let frame = protocol::encode_frame(device);
    socket.send_to(&frame, to).await.map(|_| ())
}

/// Compute a directed-broadcast copy of `addr` on its `/24` subnet (same port).
/// The phone uses this to force its `DeviceInfo` reply back onto the requester's
/// LAN even when a non-LAN interface (e.g. cellular data) is the OS default
/// route: a directed broadcast is emitted on the interface owning that subnet.
pub fn directed_broadcast(addr: SocketAddr) -> SocketAddr {
    if let std::net::IpAddr::V4(ip4) = addr.ip() {
        let o = ip4.octets();
        format!("{}.{}.{}.255:{}", o[0], o[1], o[2], addr.port())
            .parse::<SocketAddr>()
            .expect("requester is a valid IPv4 address")
    } else {
        addr
    }
}

#[cfg(test)]
mod tests {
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
}

