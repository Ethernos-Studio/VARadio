//! VARP — the VARadio Protocol.
//!
//! This crate is the **authoritative reference implementation** of the wire
//! protocol described in `docs/04-varp-protocol.md` and `proto/varp.cddl`.
//!
//! It is deliberately dependency-light (CBOR only) so that it can be embedded
//! in a server, a desktop client, a WASM web client, or a test harness.
//!
//! # Layout
//!
//! ```text
//! ┌─────────────────── 帧层 (frame) ────────────────────┐
//! │ 24-byte header + payload                            │
//! └─────────────────────────────────────────────────────┘
//!            │
//!            ▼
//! ┌─────────────────── 消息层 (msg) ────────────────────┐
//! │ CBOR map, integer keys, see proto/varp.cddl         │
//! └─────────────────────────────────────────────────────┘
//! ```
//!
//! # Example
//!
//! ```
//! use varp::{Caps, Hello, Message, MsgType, Profile};
//!
//! let hello = Message::Hello(Hello {
//!     proto_major: 1,
//!     proto_minor: 0,
//!     client_name: "varadio-web".into(),
//!     client_version: "0.1.0".into(),
//!     capabilities: Caps::OPUS | Caps::SPECTRUM,
//!     transports: vec!["wss".into()],
//!     profile: Profile::Standard,
//!     locale: Some("zh-CN".into()),
//! });
//!
//! let bytes = hello.to_bytes(0, 1, 1_700_000_000_000_000).unwrap();
//! let (decoded, header, used) = Message::from_bytes(&bytes).unwrap();
//!
//! assert_eq!(used, bytes.len());
//! assert_eq!(header.msg_type, MsgType::HELLO);
//! assert_eq!(decoded, hello);
//! ```

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod caps;
pub mod cbor;
pub mod error;
pub mod frame;
pub mod msg;
pub mod types;

pub use caps::Caps;
pub use error::VarpError;
pub use frame::{
    BatchWriter, Flags, Frame, FrameHeader, HEADER_LEN, MAGIC, MAX_PAYLOAD, MsgType, VERSION,
    decode_batch,
};
pub use msg::{
    Auth, AuthResult, BandJoin, BandLeave, Bye, Codec, Contributor, ErrorMsg, GeoPoint, Hello,
    Limits, Message, Ping, Pong, Ptt, PttSource, RigSet, RigState, RxAudio, RxMixInfo, Spectrum,
    StationDefine, TxAudio, TxMeter, Welcome,
};
pub use types::{AgcMode, ErrorCode, Mode, PROTO_MAJOR, PROTO_MINOR, Profile};

/// Shorthand result type used throughout the crate.
pub type Result<T> = std::result::Result<T, VarpError>;

/// The protocol identity string, e.g. `varp/1.0`.
pub const PROTO_ID: &str = "varp/1.0";

/// Human-readable protocol version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProtoVersion {
    /// Major version — a mismatch is fatal, the connection must be refused.
    pub major: u8,
    /// Minor version — additive only, never breaking.
    pub minor: u8,
}

impl ProtoVersion {
    /// The version this crate implements.
    pub const CURRENT: ProtoVersion = ProtoVersion {
        major: PROTO_MAJOR,
        minor: PROTO_MINOR,
    };

    /// Whether a peer speaking `self` can talk to a peer speaking `other`.
    ///
    /// Only the major number matters: minor versions are additive by contract.
    pub const fn is_compatible_with(self, other: ProtoVersion) -> bool {
        self.major == other.major
    }
}

impl std::fmt::Display for ProtoVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}
