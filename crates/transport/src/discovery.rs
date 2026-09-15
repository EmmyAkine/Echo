//! UDP discovery — a tiny connectionless request/response for finding peers.
//!
//! The outbound probe is a bare magic-byte packet (fixed, tiny,
//! connectionless). The *reply* carries structured data, so it uses the full
//! `protocol` frame format.

use protocol::Packet;
use std::net::SocketAddr;

/// Magic bytes identifying an Echo discovery request.
pub const DISCOVERY_MAGIC: &[u8] = b"ECHO_DISCOVER_V1";

/// Send one discovery request to `broadcast_addr`.
pub async fn broadcast_discovery(
    socket: &tokio::net::UdpSocket,
    broadcast_addr: SocketAddr,
) -> std::io::Result<()> {
    socket
        .send_to(DISCOVERY_MAGIC, broadcast_addr)
        .await
        .map(|_| ())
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

