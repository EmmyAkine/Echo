//! Echo wire protocol.
//!
//! This crate is the contract every other Echo crate depends on: the
//! [`Packet`] types, the [`encode_frame`] / [`decode_frame`] framing codec,
//! and the capability advertisement types. It contains no sockets and no I/O
//! — a device's ability to speak this protocol is proven entirely by these
//! types and their round-trip tests.

use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Version of the wire protocol spoken by this build. Bump whenever the wire
/// format changes in an incompatible way.
pub const PROTOCOL_VERSION: u8 = 1;

/// Upper bound on a frame's declared length. Frames declaring more than this
/// are rejected *before* any payload is read or allocated.
pub const MAX_FRAME_SIZE: u32 = 16 * 1024 * 1024;

/// Operating platform of a device.
///
/// More platforms will be added later — never assume only these two exist
/// (this is why it is an enum, not a bool).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Platform {
    Windows,
    Android,
}

bitflags! {
    /// Capabilities a device can advertise. None of these features are
    /// implemented yet — this type only lets a device declare which it
    /// *would* support.
    ///
    /// bitflags 2.x provides serde support via its `serde` feature, which
    /// makes the generated flags types (including the internal bit wrapper)
    /// implement `Serialize`/`Deserialize` when the macros derive them.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Capabilities: u32 {
        const CLIPBOARD     = 1 << 0;
        const FILE_TRANSFER = 1 << 1;
        const NOTIFICATIONS = 1 << 2;
        const SMS           = 1 << 3;
        const BATTERY       = 1 << 4;
        const CAMERA        = 1 << 5;
        const SCREEN_SHARE  = 1 << 6;
    }
}

/// Every message carried over an Echo connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Packet {
    Hello,
    Goodbye,
    Ping,
    Pong,
    DeviceInfo {
        device_id: Uuid,
        name: String,
        platform: Platform,
        protocol_version: u8,
        tcp_port: u16,
        capabilities: Capabilities,
    },
    Error {
        message: String,
    },
}

/// Error raised while decoding a frame from raw bytes.
#[derive(Debug)]
pub enum FrameError {
    /// Not enough bytes were present — either for the length field itself or
    /// for the full frame the length declared.
    Truncated { expected: usize, got: usize },
    /// The declared frame length exceeds [`MAX_FRAME_SIZE`].
    TooLarge { declared: u32 },
    /// The `protocol_version` byte is not a version we speak.
    BadProtocolVersion { got: u8, expected: u8 },
    /// The packet-type byte does not correspond to any known variant.
    UnknownPacketType(u8),
    /// The packet-type byte disagrees with the variant decoded from the payload.
    TypeMismatch { declared: u8, actual: u8 },
    /// The payload failed to deserialize as a [`Packet`].
    Deserialize(bincode::Error),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::Truncated { expected, got } => {
                write!(f, "truncated frame: expected {expected} bytes, got {got}")
            }
            FrameError::TooLarge { declared } => write!(
                f,
                "frame declares {declared} bytes, exceeding MAX_FRAME_SIZE ({MAX_FRAME_SIZE})"
            ),
            FrameError::BadProtocolVersion { got, expected } => {
                write!(
                    f,
                    "unsupported protocol version {got} (this build speaks {expected})"
                )
            }
            FrameError::UnknownPacketType(t) => {
                write!(f, "unknown packet type byte 0x{t:02x}")
            }
            FrameError::TypeMismatch { declared, actual } => write!(
                f,
                "type byte 0x{declared:02x} disagrees with decoded variant 0x{actual:02x}"
            ),
            FrameError::Deserialize(e) => write!(f, "payload deserialization failed: {e}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl Packet {
    // Stable, hand-assigned wire discriminants for each variant. Do *not*
    // rely on `as u8` over the enum: source-level variant order is incidental
    // and reordering variants would silently corrupt the wire format.
    pub const TYPE_HELLO: u8 = 0x01;
    pub const TYPE_GOODBYE: u8 = 0x02;
    pub const TYPE_PING: u8 = 0x03;
    pub const TYPE_PONG: u8 = 0x04;
    pub const TYPE_DEVICE_INFO: u8 = 0x05;
    pub const TYPE_ERROR: u8 = 0x06;

    /// The stable [`u8`] discriminant this variant is serialized with.
    pub fn packet_type_id(&self) -> u8 {
        match self {
            Packet::Hello => Self::TYPE_HELLO,
            Packet::Goodbye => Self::TYPE_GOODBYE,
            Packet::Ping => Self::TYPE_PING,
            Packet::Pong => Self::TYPE_PONG,
            Packet::DeviceInfo { .. } => Self::TYPE_DEVICE_INFO,
            Packet::Error { .. } => Self::TYPE_ERROR,
        }
    }

    fn is_known_type(t: u8) -> bool {
        matches!(
            t,
            Self::TYPE_HELLO
                | Self::TYPE_GOODBYE
                | Self::TYPE_PING
                | Self::TYPE_PONG
                | Self::TYPE_DEVICE_INFO
                | Self::TYPE_ERROR
        )
    }
}

/// Serialize a packet into a frame:
/// `[u32 LE length][u8 protocol_version][u8 packet_type][bincode payload]`.
/// The `length` field covers everything after itself (version + type + payload).
pub fn encode_frame(packet: &Packet) -> Vec<u8> {
    let payload = bincode::serialize(packet).expect("serializing an in-memory Packet cannot fail");
    let content_len = 1 + 1 + payload.len() as u32; // version + type + payload
    let mut out = Vec::with_capacity(4 + content_len as usize);
    out.extend_from_slice(&content_len.to_le_bytes());
    out.push(PROTOCOL_VERSION);
    out.push(packet.packet_type_id());
    out.extend_from_slice(&payload);
    out
}

/// Decode one frame from `bytes`, which must start at a frame boundary.
pub fn decode_frame(bytes: &[u8]) -> Result<Packet, FrameError> {
    const LENGTH_FIELD: usize = 4;
    const PAYLOAD_OFFSET: usize = LENGTH_FIELD + 1 + 1; // length + version + type

    if bytes.len() < LENGTH_FIELD {
        return Err(FrameError::Truncated {
            expected: LENGTH_FIELD,
            got: bytes.len(),
        });
    }

    let declared = u32::from_le_bytes(
        bytes[..LENGTH_FIELD]
            .try_into()
            .expect("slice is exactly 4 bytes"),
    );

    // Reject oversized declarations *before* reading or allocating the payload.
    if declared > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge { declared });
    }

    // `declared` covers version + type + payload, so the whole frame
    // (including the 4-byte length prefix) is LENGTH_FIELD + declared.
    let total = LENGTH_FIELD + declared as usize;
    if bytes.len() < total {
        return Err(FrameError::Truncated {
            expected: total,
            got: bytes.len(),
        });
    }

    let version = bytes[LENGTH_FIELD];
    if version != PROTOCOL_VERSION {
        return Err(FrameError::BadProtocolVersion {
            got: version,
            expected: PROTOCOL_VERSION,
        });
    }

    let packet_type = bytes[LENGTH_FIELD + 1];
    if !Packet::is_known_type(packet_type) {
        return Err(FrameError::UnknownPacketType(packet_type));
    }

    let payload = &bytes[PAYLOAD_OFFSET..total];
    let packet: Packet = bincode::deserialize(payload).map_err(FrameError::Deserialize)?;

    // The wire-level type byte is authoritative; confirm it agrees with the
    // variant bincode decoded from the payload.
    let actual = packet.packet_type_id();
    if actual != packet_type {
        return Err(FrameError::TypeMismatch {
            declared: packet_type,
            actual,
        });
    }

    Ok(packet)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_device_info() -> Packet {
        Packet::DeviceInfo {
            device_id: Uuid::new_v4(),
            name: "Test Device".to_string(),
            platform: Platform::Android,
            protocol_version: PROTOCOL_VERSION,
            tcp_port: 7420,
            capabilities: Capabilities::CLIPBOARD | Capabilities::NOTIFICATIONS,
        }
    }

    fn all_variants() -> Vec<Packet> {
        vec![
            Packet::Hello,
            Packet::Goodbye,
            Packet::Ping,
            Packet::Pong,
            sample_device_info(),
            Packet::Error {
                message: "something went wrong".to_string(),
            },
        ]
    }

    #[test]
    fn round_trip_every_packet_variant() {
        for packet in all_variants() {
            let bytes = encode_frame(&packet);
            let decoded =
                decode_frame(&bytes).unwrap_or_else(|e| panic!("decoding {packet:?} failed: {e}"));
            assert_eq!(packet, decoded, "round trip changed the packet");
        }
    }

    #[test]
    fn device_info_fields_survive_round_trip() {
        let packet = sample_device_info();
        let decoded = decode_frame(&encode_frame(&packet)).expect("decode");

        let Packet::DeviceInfo {
            device_id,
            name,
            platform,
            protocol_version,
            tcp_port,
            capabilities,
        } = &packet
        else {
            unreachable!("sample_device_info always builds DeviceInfo");
        };
        let Packet::DeviceInfo {
            device_id: d2,
            name: n2,
            platform: p2,
            protocol_version: v2,
            tcp_port: t2,
            capabilities: c2,
        } = decoded
        else {
            panic!("expected DeviceInfo, got {decoded:?}");
        };

        assert_eq!(&d2, device_id);
        assert_eq!(&n2, name);
        assert_eq!(&p2, platform);
        assert_eq!(&v2, protocol_version);
        assert_eq!(&t2, tcp_port);
        assert_eq!(&c2, capabilities);
    }

    #[test]
    fn packet_type_ids_are_stable() {
        assert_eq!(Packet::Hello.packet_type_id(), Packet::TYPE_HELLO);
        assert_eq!(Packet::Goodbye.packet_type_id(), Packet::TYPE_GOODBYE);
        assert_eq!(Packet::Ping.packet_type_id(), Packet::TYPE_PING);
        assert_eq!(Packet::Pong.packet_type_id(), Packet::TYPE_PONG);
        assert_eq!(
            sample_device_info().packet_type_id(),
            Packet::TYPE_DEVICE_INFO
        );
        assert_eq!(
            Packet::Error {
                message: String::new()
            }
            .packet_type_id(),
            Packet::TYPE_ERROR
        );
    }

    #[test]
    fn capabilities_flag_combination_and_checking() {
        let caps = Capabilities::CLIPBOARD | Capabilities::FILE_TRANSFER;
        assert!(caps.contains(Capabilities::CLIPBOARD));
        assert!(caps.contains(Capabilities::FILE_TRANSFER));
        assert!(!caps.contains(Capabilities::NOTIFICATIONS));
        assert!(!caps.contains(Capabilities::SMS));
        assert!(!caps.contains(Capabilities::BATTERY));
        assert!(!caps.contains(Capabilities::CAMERA));
        assert!(!caps.contains(Capabilities::SCREEN_SHARE));

        // Every advertised flag is a distinct, non-overlapping bit.
        let all = Capabilities::all().bits();
        let sum = Capabilities::CLIPBOARD.bits()
            | Capabilities::FILE_TRANSFER.bits()
            | Capabilities::NOTIFICATIONS.bits()
            | Capabilities::SMS.bits()
            | Capabilities::BATTERY.bits()
            | Capabilities::CAMERA.bits()
            | Capabilities::SCREEN_SHARE.bits();
        assert_eq!(all, sum, "capability bits must not overlap");
        assert_eq!(sum.count_ones(), 7, "expected exactly 7 distinct flags");
    }

    #[test]
    fn capabilities_round_trip_through_device_info() {
        let packet = Packet::DeviceInfo {
            device_id: Uuid::new_v4(),
            name: "Cap Test".to_string(),
            platform: Platform::Windows,
            protocol_version: PROTOCOL_VERSION,
            tcp_port: 4555,
            capabilities: Capabilities::CLIPBOARD | Capabilities::NOTIFICATIONS,
        };
        let decoded = decode_frame(&encode_frame(&packet)).expect("decode");
        let Packet::DeviceInfo { capabilities, .. } = decoded else {
            panic!("expected DeviceInfo, got {decoded:?}");
        };
        assert!(capabilities.contains(Capabilities::CLIPBOARD));
        assert!(capabilities.contains(Capabilities::NOTIFICATIONS));
        assert!(!capabilities.contains(Capabilities::FILE_TRANSFER));
    }

    #[test]
    fn frame_layout_is_length_version_type_payload() {
        let bytes = encode_frame(&Packet::Ping);
        let declared = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        assert_eq!(
            declared as usize,
            bytes.len() - 4,
            "length covers version+type+payload"
        );
        assert_eq!(bytes[4], PROTOCOL_VERSION);
        assert_eq!(bytes[5], Packet::TYPE_PING);
    }

    #[test]
    fn rejects_frame_declaring_more_than_max_frame_size() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(MAX_FRAME_SIZE + 1).to_le_bytes());
        // The version/type/payload bytes are irrelevant — the length check
        // must fire before anything reads them.
        bytes.push(PROTOCOL_VERSION);
        bytes.push(Packet::TYPE_PING);

        match decode_frame(&bytes) {
            Err(FrameError::TooLarge { declared }) => {
                assert_eq!(declared, MAX_FRAME_SIZE + 1);
            }
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }

    #[test]
    fn rejects_truncated_frame() {
        // Head truncated: not even the 4-byte length field is present.
        assert!(matches!(
            decode_frame(&[0x00, 0x01]),
            Err(FrameError::Truncated {
                expected: 4,
                got: 2
            })
        ));

        // Tail truncated: the length field claims more bytes than are present.
        let encoded = encode_frame(&Packet::Ping);
        let cut = &encoded[..encoded.len() - 2];
        assert!(matches!(
            decode_frame(cut),
            Err(FrameError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_unsupported_protocol_version() {
        let mut bytes = encode_frame(&Packet::Ping);
        bytes[4] = PROTOCOL_VERSION + 1;
        match decode_frame(&bytes) {
            Err(FrameError::BadProtocolVersion { got, expected }) => {
                assert_eq!(got, PROTOCOL_VERSION + 1);
                assert_eq!(expected, PROTOCOL_VERSION);
            }
            other => panic!("expected BadProtocolVersion, got {other:?}"),
        }
    }

    #[test]
    fn rejects_unknown_packet_type() {
        let ping = encode_frame(&Packet::Ping);
        let content_len = (ping.len() - 4) as u32;

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&content_len.to_le_bytes());
        bytes.push(PROTOCOL_VERSION);
        bytes.push(0x7F); // no such packet type
        bytes.extend_from_slice(&ping[6..]); // bincode payload of Ping

        assert!(matches!(
            decode_frame(&bytes),
            Err(FrameError::UnknownPacketType(0x7F))
        ));
    }

    #[test]
    fn rejects_type_byte_mismatching_variant() {
        let pong = encode_frame(&Packet::Pong);
        let content_len = (pong.len() - 4) as u32;

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&content_len.to_le_bytes());
        bytes.push(PROTOCOL_VERSION);
        bytes.push(Packet::TYPE_PING); // lies: the payload is really a Pong
        bytes.extend_from_slice(&pong[6..]);

        assert!(matches!(
            decode_frame(&bytes),
            Err(FrameError::TypeMismatch {
                declared: 0x03,
                actual: 0x04
            })
        ));
    }
}
