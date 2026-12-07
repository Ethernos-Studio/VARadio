//! VARP message payloads.
//!
//! Each message is a CBOR map with integer keys, declared in `proto/varp.cddl`.
//! The Rust structs below are the reference encoding; the field numbers are
//! part of the wire contract and may never be reused (see protocol §4.9).
//!
//! v0.1 implements the eight handshake messages. Every other type is carried
//! opaquely as [`Message::Unknown`] so that a newer peer's traffic survives
//! this build untouched — and so that a proxy can forward it.

use crate::Result;
use crate::caps::Caps;
use crate::cbor::{self, MapReader, MapWriter};
use crate::error::VarpError;
use crate::frame::{Flags, Frame, FrameHeader, MsgType};
use crate::types::{ErrorCode, Profile};

pub mod audio;
pub mod rig;

pub use audio::{Codec, Contributor, RxAudio, RxMixInfo, Spectrum, TxAudio, TxMeter};
pub use rig::{BandJoin, BandLeave, GeoPoint, Ptt, PttSource, RigSet, RigState, StationDefine};

// ---------------------------------------------------------------------------
// Payload structs
// ---------------------------------------------------------------------------

/// `HELLO` (0x0101, client → server) — open a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    /// Protocol major version the client speaks.
    pub proto_major: u32,
    /// Protocol minor version the client speaks.
    pub proto_minor: u32,
    /// Client implementation name, e.g. `varadio-web`.
    pub client_name: String,
    /// Client implementation version, e.g. `0.1.3`.
    pub client_version: String,
    /// What the client can do — see [`Caps`].
    pub capabilities: Caps,
    /// Transports the client can use: `wss`, `tcp`, `udp`.
    pub transports: Vec<String>,
    /// How much rendering the client wants done server-side.
    pub profile: Profile,
    /// BCP-47 locale, for server-side messages.
    pub locale: Option<String>,
}

impl Hello {
    fn to_map(&self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(8);
        w.put_u32(1, self.proto_major);
        w.put_u32(2, self.proto_minor);
        w.put_text(3, &self.client_name);
        w.put_text(4, &self.client_version);
        w.put_u64(5, self.capabilities.bits());
        w.put_text_array(6, &self.transports);
        w.put_u64(7, u64::from(self.profile.as_u8()));
        w.put_optional_text(8, self.locale.as_deref());
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            proto_major: r.req_u32(1, "proto_major")?,
            proto_minor: r.req_u32(2, "proto_minor")?,
            client_name: r.req_text(3, "client_name")?,
            client_version: r.req_text(4, "client_version")?,
            capabilities: Caps::from_bits(r.req_u64(5, "capabilities")?),
            transports: r.req_text_array(6, "transports")?,
            profile: Profile::from_u8(r.req_u64(7, "profile")? as u8),
            locale: r.opt_text(8, "locale")?,
        })
    }
}

/// Server-side limits the client must respect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How many band shards one session may attach to at once.
    pub max_bands_per_session: u32,
    /// Ceiling on transmit power, in watts.
    pub max_tx_power_w: u32,
    /// Ceiling on the audio bitrate the server will send, in bits/s.
    pub audio_bitrate_max: u32,
    /// Minimum spacing between PTT presses, in milliseconds.
    pub ptt_min_interval_ms: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bands_per_session: 2,
            max_tx_power_w: 1500,
            audio_bitrate_max: 64_000,
            ptt_min_interval_ms: 300,
        }
    }
}

impl Limits {
    fn to_map(self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(4);
        w.put_u32(1, self.max_bands_per_session);
        w.put_u32(2, self.max_tx_power_w);
        w.put_u32(3, self.audio_bitrate_max);
        w.put_u32(4, self.ptt_min_interval_ms);
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            max_bands_per_session: r.req_u32(1, "max_bands_per_session")?,
            max_tx_power_w: r.req_u32(2, "max_tx_power_w")?,
            audio_bitrate_max: r.req_u32(3, "audio_bitrate_max")?,
            ptt_min_interval_ms: r.req_u32(4, "ptt_min_interval_ms")?,
        })
    }
}

/// `WELCOME` (0x0102, server → client) — accept a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Welcome {
    /// Stable server identity, e.g. `varadio-cn-east-1`.
    pub server_id: String,
    /// Server implementation version.
    pub server_version: String,
    /// Protocol major version the server speaks.
    pub proto_major: u32,
    /// Protocol minor version the server speaks.
    pub proto_minor: u32,
    /// What the server can do.
    pub capabilities: Caps,
    /// Current simulation clock, UTC microseconds.
    pub sim_epoch_us: u64,
    /// Simulation time minus wall clock, in seconds. Non-zero for teaching
    /// scenarios that move the station to another hour of the day.
    pub sim_offset_s: i64,
    /// Opaque session identifier.
    pub session_id: u64,
    /// Operational limits.
    pub limits: Limits,
}

impl Welcome {
    fn to_map(&self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(9);
        w.put_text(1, &self.server_id);
        w.put_text(2, &self.server_version);
        w.put_u32(3, self.proto_major);
        w.put_u32(4, self.proto_minor);
        w.put_u64(5, self.capabilities.bits());
        w.put_u64(6, self.sim_epoch_us);
        w.put_i64(7, self.sim_offset_s);
        w.put_u64(8, self.session_id);
        w.put_value(9, self.limits.to_map());
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            server_id: r.req_text(1, "server_id")?,
            server_version: r.req_text(2, "server_version")?,
            proto_major: r.req_u32(3, "proto_major")?,
            proto_minor: r.req_u32(4, "proto_minor")?,
            capabilities: Caps::from_bits(r.req_u64(5, "capabilities")?),
            sim_epoch_us: r.req_u64(6, "sim_epoch_us")?,
            sim_offset_s: r.req_i64(7, "sim_offset_s")?,
            session_id: r.req_u64(8, "session_id")?,
            limits: Limits::from_map(&r.req_map(9, "limits")?)?,
        })
    }
}

/// `AUTH` (0x0103, client → server) — present a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Auth {
    /// Bearer token. Empty string means "guest", which may receive but not
    /// transmit.
    pub token: String,
}

impl Auth {
    fn to_map(&self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(1);
        w.put_text(1, &self.token);
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            token: r.req_text(1, "token")?,
        })
    }
}

/// `AUTH_RESULT` (0x0104, server → client) — token verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthResult {
    /// Whether the session may transmit.
    pub ok: bool,
    /// Stable account identifier (`guest-<id>` for anonymous sessions).
    pub user_id: String,
    /// Callsign bound to this session.
    pub callsign: String,
    /// Which callsign policy applies: `virtual-q`, `registered`, `verified`.
    pub callsign_policy: String,
    /// Human-readable extra context, e.g. why a token was rejected.
    pub detail: Option<String>,
}

impl AuthResult {
    fn to_map(&self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(5);
        w.put_bool(1, self.ok);
        w.put_text(2, &self.user_id);
        w.put_text(3, &self.callsign);
        w.put_text(4, &self.callsign_policy);
        w.put_optional_text(5, self.detail.as_deref());
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            ok: r.req_bool(1, "ok")?,
            user_id: r.req_text(2, "user_id")?,
            callsign: r.req_text(3, "callsign")?,
            callsign_policy: r.req_text(4, "callsign_policy")?,
            detail: r.opt_text(5, "detail")?,
        })
    }
}

/// `BYE` (0x0105, either direction) — orderly shutdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bye {
    /// Machine-readable reason: `shutdown`, `idle`, `protocol-error`, …
    pub reason: String,
}

impl Bye {
    fn to_map(&self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(1);
        w.put_text(1, &self.reason);
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            reason: r.req_text(1, "reason")?,
        })
    }
}

/// `ERROR` (0x0106, server → client).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorMsg {
    /// Numeric code — see [`ErrorCode`].
    pub code: ErrorCode,
    /// Short human-readable summary.
    pub message: String,
    /// Whether the session can continue after this error.
    pub recoverable: bool,
    /// Optional detail, e.g. which band and which privilege was missing.
    pub detail: Option<String>,
}

impl ErrorMsg {
    /// Build an error from a code and message.
    pub fn new(code: ErrorCode, message: impl Into<String>, recoverable: bool) -> Self {
        Self {
            code,
            message: message.into(),
            recoverable,
            detail: None,
        }
    }

    /// Attach detail.
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    fn to_map(&self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(4);
        w.put_u32(1, self.code.as_u32());
        w.put_text(2, &self.message);
        w.put_bool(3, self.recoverable);
        w.put_optional_text(4, self.detail.as_deref());
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            code: ErrorCode(r.req_u32(1, "code")?),
            message: r.req_text(2, "message")?,
            recoverable: r.req_bool(3, "recoverable")?,
            detail: r.opt_text(4, "detail")?,
        })
    }
}

/// `PING` (0x0107, either direction) — round-trip probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ping {
    /// Sender's monotonic clock, microseconds. Echoed back verbatim.
    pub t0_us: u64,
}

impl Ping {
    fn to_map(self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(1);
        w.put_u64(1, self.t0_us);
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            t0_us: r.req_u64(1, "t0_us")?,
        })
    }
}

/// `PONG` (0x0108, either direction) — reply to [`Ping`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pong {
    /// The `t0_us` from the ping, returned unchanged.
    pub t0_us: u64,
    /// Server simulation clock when the pong was generated.
    pub t1_us: u64,
}

impl Pong {
    fn to_map(self) -> ciborium::Value {
        let mut w = MapWriter::with_capacity(2);
        w.put_u64(1, self.t0_us);
        w.put_u64(2, self.t1_us);
        w.build()
    }

    fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            t0_us: r.req_u64(1, "t0_us")?,
            t1_us: r.req_u64(2, "t1_us")?,
        })
    }
}

// ---------------------------------------------------------------------------
// Message enum
// ---------------------------------------------------------------------------

/// A decoded VARP payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Session open request.
    Hello(Hello),
    /// Session accepted.
    Welcome(Welcome),
    /// Token presentation.
    Auth(Auth),
    /// Token verdict.
    AuthResult(AuthResult),
    /// Orderly shutdown.
    Bye(Bye),
    /// Error report.
    Error(ErrorMsg),
    /// Round-trip probe.
    Ping(Ping),
    /// Round-trip reply.
    Pong(Pong),
    /// Station identity, position and antenna.
    StationDefine(StationDefine),
    /// Requested receiver/transmitter settings.
    RigSet(RigSet),
    /// Authoritative settings after clamping.
    RigState(RigState),
    /// Push-to-talk.
    Ptt(Ptt),
    /// Attach to a band.
    BandJoin(BandJoin),
    /// Detach from a band.
    BandLeave(BandLeave),
    /// Demodulated audio.
    RxAudio(RxAudio),
    /// Microphone or data audio.
    TxAudio(TxAudio),
    /// Transmitter meter readings.
    TxMeter(TxMeter),
    /// Who is inside the passband.
    RxMixInfo(RxMixInfo),
    /// Band scope bins.
    Spectrum(Spectrum),
    /// A type this build does not implement; bytes preserved verbatim.
    Unknown {
        /// The wire type.
        msg_type: MsgType,
        /// The undecoded payload.
        payload: Vec<u8>,
    },
}

impl Message {
    /// The wire type of this message.
    pub fn msg_type(&self) -> MsgType {
        match self {
            Message::Hello(_) => MsgType::HELLO,
            Message::Welcome(_) => MsgType::WELCOME,
            Message::Auth(_) => MsgType::AUTH,
            Message::AuthResult(_) => MsgType::AUTH_RESULT,
            Message::Bye(_) => MsgType::BYE,
            Message::Error(_) => MsgType::ERROR,
            Message::Ping(_) => MsgType::PING,
            Message::Pong(_) => MsgType::PONG,
            Message::StationDefine(_) => MsgType::STATION_DEFINE,
            Message::RigSet(_) => MsgType::RIG_SET,
            Message::RigState(_) => MsgType::RIG_STATE,
            Message::Ptt(_) => MsgType::PTT,
            Message::BandJoin(_) => MsgType::BAND_JOIN,
            Message::BandLeave(_) => MsgType::BAND_LEAVE,
            Message::RxAudio(_) => MsgType::RX_AUDIO,
            Message::TxAudio(_) => MsgType::TX_AUDIO,
            Message::TxMeter(_) => MsgType::TX_METER,
            Message::RxMixInfo(_) => MsgType::RX_MIX_INFO,
            Message::Spectrum(_) => MsgType::SPECTRUM,
            Message::Unknown { msg_type, .. } => *msg_type,
        }
    }

    /// A sensible header flag set for this message.
    pub fn default_flags(&self) -> Flags {
        if self.msg_type().is_mandatory() {
            Flags::MUST_UNDERSTAND
        } else {
            Flags::NONE
        }
    }

    /// Encode just the CBOR payload.
    pub fn encode_payload(&self) -> Result<Vec<u8>> {
        let value = match self {
            Message::Hello(m) => m.to_map(),
            Message::Welcome(m) => m.to_map(),
            Message::Auth(m) => m.to_map(),
            Message::AuthResult(m) => m.to_map(),
            Message::Bye(m) => m.to_map(),
            Message::Error(m) => m.to_map(),
            Message::Ping(m) => m.to_map(),
            Message::Pong(m) => m.to_map(),
            Message::StationDefine(m) => m.to_map(),
            Message::RigSet(m) => {
                let mut w = MapWriter::with_capacity(15);
                m.write_into(&mut w);
                w.build()
            }
            Message::RigState(m) => m.to_map(),
            Message::Ptt(m) => m.to_map(),
            Message::BandJoin(m) => m.to_map(),
            Message::BandLeave(m) => m.to_map(),
            Message::RxAudio(m) => m.to_map(),
            Message::TxAudio(m) => m.to_map(),
            Message::TxMeter(m) => m.to_map(),
            Message::RxMixInfo(m) => m.to_map(),
            Message::Spectrum(m) => m.to_map(),
            Message::Unknown { payload, .. } => return Ok(payload.clone()),
        };
        cbor::to_vec(&value)
    }

    /// Decode a payload of the given type.
    ///
    /// Unknown types become [`Message::Unknown`] rather than an error: that is
    /// what makes the protocol forward-compatible.
    pub fn decode_payload(msg_type: MsgType, payload: &[u8]) -> Result<Self> {
        if !msg_type.is_implemented() {
            return Ok(Message::Unknown {
                msg_type,
                payload: payload.to_vec(),
            });
        }
        let value = cbor::from_slice(payload)?;
        let r = MapReader::new(value)?;
        Ok(match msg_type {
            MsgType::HELLO => Message::Hello(Hello::from_map(&r)?),
            MsgType::WELCOME => Message::Welcome(Welcome::from_map(&r)?),
            MsgType::AUTH => Message::Auth(Auth::from_map(&r)?),
            MsgType::AUTH_RESULT => Message::AuthResult(AuthResult::from_map(&r)?),
            MsgType::BYE => Message::Bye(Bye::from_map(&r)?),
            MsgType::ERROR => Message::Error(ErrorMsg::from_map(&r)?),
            MsgType::PING => Message::Ping(Ping::from_map(&r)?),
            MsgType::PONG => Message::Pong(Pong::from_map(&r)?),
            MsgType::STATION_DEFINE => Message::StationDefine(StationDefine::from_map(&r)?),
            MsgType::RIG_SET => Message::RigSet(RigSet::read(&r)?),
            MsgType::RIG_STATE => Message::RigState(RigState::from_map(&r)?),
            MsgType::PTT => Message::Ptt(Ptt::from_map(&r)?),
            MsgType::BAND_JOIN => Message::BandJoin(BandJoin::from_map(&r)?),
            MsgType::BAND_LEAVE => Message::BandLeave(BandJoin::from_map(&r)?),
            MsgType::RX_AUDIO => Message::RxAudio(RxAudio::from_map(&r)?),
            MsgType::TX_AUDIO => Message::TxAudio(TxAudio::from_map(&r)?),
            MsgType::TX_METER => Message::TxMeter(TxMeter::from_map(&r)?),
            MsgType::RX_MIX_INFO => Message::RxMixInfo(RxMixInfo::from_map(&r)?),
            MsgType::SPECTRUM => Message::Spectrum(Spectrum::from_map(&r)?),
            other => Message::Unknown {
                msg_type: other,
                payload: payload.to_vec(),
            },
        })
    }

    /// Encode to a complete frame, using [`Message::default_flags`].
    pub fn to_bytes(&self, stream_id: u16, seq: u32, sim_time_us: u64) -> Result<Vec<u8>> {
        self.to_bytes_with_flags(self.default_flags(), stream_id, seq, sim_time_us)
    }

    /// Encode to a complete frame with explicit flags.
    pub fn to_bytes_with_flags(
        &self,
        flags: Flags,
        stream_id: u16,
        seq: u32,
        sim_time_us: u64,
    ) -> Result<Vec<u8>> {
        let payload = self.encode_payload()?;
        let frame = Frame::with_payload(
            self.msg_type(),
            flags,
            stream_id,
            seq,
            sim_time_us,
            &payload,
        )?;
        frame.to_bytes()
    }

    /// Decode one complete frame from `buf`, returning the message, its header
    /// and the number of bytes consumed.
    pub fn from_bytes(buf: &[u8]) -> Result<(Message, FrameHeader, usize)> {
        let (frame, used) = Frame::decode(buf)?;
        let msg = Message::decode_payload(frame.header.msg_type, frame.payload)?;
        Ok((msg, frame.header, used))
    }

    /// Decode one frame, refusing a `MUST_UNDERSTAND` type we cannot handle.
    ///
    /// Use this on the server side: silently ignoring a mandatory message
    /// would leave the peer waiting forever.
    pub fn from_bytes_strict(buf: &[u8]) -> Result<(Message, FrameHeader, usize)> {
        let (frame, used) = Frame::decode(buf)?;
        if frame.header.flags.contains(Flags::MUST_UNDERSTAND)
            && !frame.header.msg_type.is_implemented()
        {
            return Err(VarpError::UnknownMandatory(frame.header.msg_type.0));
        }
        let msg = Message::decode_payload(frame.header.msg_type, frame.payload)?;
        Ok((msg, frame.header, used))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AgcMode, Mode};

    fn hello() -> Hello {
        Hello {
            proto_major: 1,
            proto_minor: 0,
            client_name: "varadio-web".into(),
            client_version: "0.1.0".into(),
            capabilities: Caps::OPUS | Caps::SPECTRUM | Caps::MIX_INFO,
            transports: vec!["wss".into()],
            profile: Profile::Standard,
            locale: Some("zh-CN".into()),
        }
    }

    #[test]
    fn hello_payload_roundtrip() {
        let m = Message::Hello(hello());
        let payload = m.encode_payload().unwrap();
        let back = Message::decode_payload(MsgType::HELLO, &payload).unwrap();
        assert_eq!(m, back);
    }

    #[test]
    fn hello_omits_absent_locale() {
        let mut h = hello();
        h.locale = None;
        let payload = Message::Hello(h.clone()).encode_payload().unwrap();
        let value = cbor::from_slice(&payload).unwrap();
        let r = MapReader::new(value).unwrap();
        assert!(!r.keys().contains(&8), "key 8 must be absent, not null");
        assert_eq!(
            Message::decode_payload(MsgType::HELLO, &payload).unwrap(),
            Message::Hello(h)
        );
    }

    #[test]
    fn welcome_roundtrip_includes_limits() {
        let m = Message::Welcome(Welcome {
            server_id: "varadio-dev".into(),
            server_version: "0.1.0".into(),
            proto_major: 1,
            proto_minor: 0,
            capabilities: Caps::OPUS | Caps::PCM16,
            sim_epoch_us: 1_700_000_000_000_000,
            sim_offset_s: -3600,
            session_id: 42,
            limits: Limits::default(),
        });
        let payload = m.encode_payload().unwrap();
        assert_eq!(
            Message::decode_payload(MsgType::WELCOME, &payload).unwrap(),
            m
        );
    }

    #[test]
    fn all_messages_roundtrip() {
        let cases = vec![
            Message::Hello(hello()),
            Message::Auth(Auth {
                token: "guest".into(),
            }),
            Message::AuthResult(AuthResult {
                ok: true,
                user_id: "guest-7".into(),
                callsign: "Q1ABC".into(),
                callsign_policy: "virtual-q".into(),
                detail: None,
            }),
            Message::Bye(Bye {
                reason: "shutdown".into(),
            }),
            Message::Error(
                ErrorMsg::new(ErrorCode::BAD_PAYLOAD, "bad", false).with_detail("key 3"),
            ),
            Message::Ping(Ping { t0_us: 123 }),
            Message::Pong(Pong {
                t0_us: 123,
                t1_us: 456,
            }),
        ];
        for m in cases {
            let bytes = m.to_bytes(0, 1, 1_700_000_000_000_000).unwrap();
            let (back, header, used) = Message::from_bytes(&bytes).unwrap();
            assert_eq!(back, m);
            assert_eq!(used, bytes.len());
            assert_eq!(header.seq, 1);
            assert_eq!(header.sim_time_us, 1_700_000_000_000_000);
        }
    }

    #[test]
    fn unknown_type_survives_opaque() {
        let payload = vec![0xA1, 0x18, 0x63, 0x05];
        let m = Message::decode_payload(MsgType(0x0901), &payload).unwrap();
        match &m {
            Message::Unknown {
                msg_type,
                payload: p,
            } => {
                assert_eq!(*msg_type, MsgType(0x0901));
                assert_eq!(p, &payload);
            }
            other => panic!("expected Unknown, got {other:?}"),
        }
        assert_eq!(m.encode_payload().unwrap(), payload);
    }

    #[test]
    fn strict_mode_rejects_unknown_mandatory() {
        let payload = vec![0xA0];
        let frame = Frame::with_payload(MsgType(0x0901), Flags::MUST_UNDERSTAND, 0, 1, 0, &payload)
            .unwrap()
            .to_bytes()
            .unwrap();
        assert!(matches!(
            Message::from_bytes_strict(&frame),
            Err(VarpError::UnknownMandatory(0x0901))
        ));
        // The lenient path still works.
        assert!(Message::from_bytes(&frame).is_ok());
    }

    #[test]
    fn missing_field_is_reported_by_name() {
        let mut w = MapWriter::new();
        w.put_u32(1, 1);
        let payload = cbor::to_vec(&w.build()).unwrap();
        match Message::decode_payload(MsgType::HELLO, &payload) {
            Err(VarpError::MissingField {
                field: "proto_minor",
                key: 2,
            }) => {}
            other => panic!("expected MissingField(proto_minor), got {other:?}"),
        }
    }

    #[test]
    fn error_detail_is_optional_not_null() {
        let m = Message::Error(ErrorMsg::new(ErrorCode::AUTH_FAILED, "nope", true));
        let payload = m.encode_payload().unwrap();
        let r = MapReader::new(cbor::from_slice(&payload).unwrap()).unwrap();
        assert!(!r.keys().contains(&4));
    }

    fn m1_messages() -> Vec<Message> {
        vec![
            Message::StationDefine(StationDefine {
                callsign: "Q1ABC".into(),
                license: "general".into(),
                region: "IARU-R3".into(),
                position: GeoPoint::from_degrees(31.2304, 121.4737),
                antenna_id: "dipole-40".into(),
                max_power_w: 100,
                qth: Some("Shanghai".into()),
            }),
            Message::RigSet(RigSet {
                rx_freq_hz: Some(7_030_000),
                mode: Some(Mode::Usb),
                power_w: Some(100),
                ..RigSet::default()
            }),
            Message::RigState(RigState {
                settings: RigSet {
                    rx_freq_hz: Some(7_030_000),
                    tx_freq_hz: Some(7_030_000),
                    mode: Some(Mode::Lsb),
                    filter_bw_hz: Some(2400),
                    agc: Some(AgcMode::Slow),
                    power_w: Some(100),
                    notch_hz: Some(vec![-600, 900]),
                    ..RigSet::default()
                },
                s_meter_dbm: -73,
                snr_db_x10: 243,
                rejection: Some("clamped to licence limit".into()),
                fo_f2_hz: 5_200_000,
                muf_1500_hz: 9_400_000,
            }),
            Message::Ptt(Ptt {
                on: true,
                source: PttSource::Mic,
            }),
            Message::BandJoin(BandJoin { band: "40m".into() }),
            Message::BandLeave(BandJoin { band: "40m".into() }),
            Message::RxAudio(RxAudio {
                codec: Codec::Pcm16,
                channels: 1,
                sample_rate: 16_000,
                frame_samples: 320,
                tx_origin: 7,
                data: vec![0x01, 0x02, 0xfd, 0xff],
            }),
            Message::TxAudio(TxAudio {
                codec: Codec::Pcm16,
                channels: 1,
                sample_rate: 16_000,
                frame_samples: 320,
                data: vec![0x10, 0x20],
            }),
            Message::TxMeter(TxMeter {
                pep_w_x10: 1000,
                avg_w_x10: 500,
                swr_x100: 112,
                alc_pct: 12,
            }),
            Message::RxMixInfo(RxMixInfo {
                contributors: vec![
                    Contributor {
                        station_id: 3,
                        callsign: "Q2XYZ".into(),
                        offset_hz: -220,
                        level_dbm: -74,
                        snr_db_x10: 180,
                        mode: Mode::Lsb,
                        distance_km: 1766,
                    },
                    Contributor {
                        station_id: 9,
                        callsign: "Q7DEF".into(),
                        offset_hz: 1400,
                        level_dbm: -103,
                        snr_db_x10: 30,
                        mode: Mode::Usb,
                        distance_km: 900,
                    },
                ],
            }),
            Message::Spectrum(Spectrum {
                freq_start_hz: 7_000_000,
                bin_width_hz: 50,
                bin_count: 512,
                base_dbm: -140,
                bins: vec![0, 64, 128, 255],
            }),
        ]
    }

    #[test]
    fn m1_messages_roundtrip() {
        for message in m1_messages() {
            let ty = message.msg_type();
            assert!(ty.is_implemented(), "{ty} must be marked implemented");
            let payload = message.encode_payload().unwrap();
            let decoded = Message::decode_payload(ty, &payload).unwrap();
            assert_eq!(decoded, message, "roundtrip failed for {ty}");

            // And again through a whole frame.
            let bytes = message.to_bytes(1, 42, 1_700_000_000_000_000).unwrap();
            let (back, header, used) = Message::from_bytes(&bytes).unwrap();
            assert_eq!(used, bytes.len());
            assert_eq!(header.msg_type, ty);
            assert_eq!(back, message);
        }
    }

    #[test]
    fn rig_set_absent_fields_stay_absent() {
        let sparse = RigSet {
            mode: Some(Mode::Cw),
            ..RigSet::default()
        };
        let payload = Message::RigSet(sparse.clone()).encode_payload().unwrap();
        let r = MapReader::new(cbor::from_slice(&payload).unwrap()).unwrap();
        assert_eq!(r.len(), 1, "only the present field may be encoded");
        assert_eq!(r.keys(), vec![3]);

        let decoded = Message::decode_payload(MsgType::RIG_SET, &payload).unwrap();
        assert_eq!(decoded, Message::RigSet(sparse));
    }

    #[test]
    fn rig_set_merge_is_partial() {
        let mut base = RigSet {
            rx_freq_hz: Some(7_030_000),
            mode: Some(Mode::Lsb),
            power_w: Some(100),
            ..RigSet::default()
        };
        base.merge_from(&RigSet {
            mode: Some(Mode::Usb),
            ..RigSet::default()
        });
        assert_eq!(base.mode, Some(Mode::Usb));
        assert_eq!(
            base.rx_freq_hz,
            Some(7_030_000),
            "untouched fields must survive"
        );
        assert_eq!(base.power_w, Some(100));
    }

    #[test]
    fn unknown_mode_is_rejected_not_guessed() {
        let mut w = MapWriter::new();
        w.put_u64(3, 200); // not a registered mode
        let payload = cbor::to_vec(&w.build()).unwrap();
        assert!(matches!(
            Message::decode_payload(MsgType::RIG_SET, &payload),
            Err(VarpError::OutOfRange { field: "mode", .. })
        ));
    }
}
