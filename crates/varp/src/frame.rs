//! The VARP frame layer.
//!
//! Every message — control, audio, spectrum, event — travels in the same
//! 24-byte-header envelope. One envelope, one parser, one set of fuzz targets.
//!
//! ```text
//!  offset  size  field
//!  ------  ----  -----------------------------------------
//!    0      1    magic          0x56 ('V')
//!    1      1    version        protocol major (1)
//!    2      2    type           u16 LE, high byte = plane
//!    4      2    flags          u16 LE, bitfield
//!    6      2    stream_id      u16 LE, 0 = control
//!    8      4    seq            u32 LE, per stream, monotonic
//!   12      8    sim_time_us    u64 LE, simulation clock (UTC µs)
//!   20      4    payload_len    u32 LE
//! ```
//!
//! All integers little-endian; the struct is byte-packed with no alignment
//! padding, so a frame can be written straight into a `Vec<u8>`.

use std::fmt;

use crate::{Result, VarpError};

/// First byte of every frame: ASCII `V`.
pub const MAGIC: u8 = 0x56;

/// Protocol major version, mirrored in byte 1 of every header.
pub const VERSION: u8 = 1;

/// Size of the fixed frame header.
pub const HEADER_LEN: usize = 24;

/// Hard ceiling on a single payload (1 MiB). Anything larger is a bug or an
/// attack; both deserve a clean disconnect rather than an allocation.
pub const MAX_PAYLOAD: usize = 1 << 20;

// ---------------------------------------------------------------------------
// Message types
// ---------------------------------------------------------------------------

/// A message type identifier.
///
/// This is a newtype rather than an enum **on purpose**: a v0.1 peer must be
/// able to receive, log and ignore a type invented by a v0.3 peer without
/// losing the bytes. `Unknown` variants keep them around.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MsgType(pub u16);

impl MsgType {
    // ---- 0x01xx session -------------------------------------------------
    /// Client → server: open a session.
    pub const HELLO: MsgType = MsgType(0x0101);
    /// Server → client: accept, advertising the server's own capabilities.
    pub const WELCOME: MsgType = MsgType(0x0102);
    /// Client → server: present a token.
    pub const AUTH: MsgType = MsgType(0x0103);
    /// Server → client: token verdict.
    pub const AUTH_RESULT: MsgType = MsgType(0x0104);
    /// Either direction: orderly shutdown.
    pub const BYE: MsgType = MsgType(0x0105);
    /// Server → client: something went wrong.
    pub const ERROR: MsgType = MsgType(0x0106);
    /// Either direction: round-trip probe.
    pub const PING: MsgType = MsgType(0x0107);
    /// Either direction: reply to [`MsgType::PING`].
    pub const PONG: MsgType = MsgType(0x0108);

    // ---- 0x02xx rig -----------------------------------------------------
    /// Client → server: declare callsign, licence, QTH, antenna.
    pub const STATION_DEFINE: MsgType = MsgType(0x0201);
    /// Client → server: change receiver/transmitter settings.
    pub const RIG_SET: MsgType = MsgType(0x0202);
    /// Server → client: authoritative rig state, including clamped values.
    pub const RIG_STATE: MsgType = MsgType(0x0203);
    /// Client → server: push-to-talk.
    pub const PTT: MsgType = MsgType(0x0204);
    /// Client → server: select VFO A/B.
    pub const VFO_SELECT: MsgType = MsgType(0x0205);
    /// Client → server: attach to a band shard.
    pub const BAND_JOIN: MsgType = MsgType(0x0206);
    /// Client → server: detach from a band shard.
    pub const BAND_LEAVE: MsgType = MsgType(0x0207);
    /// Server → client: band plan segments and the caller's privileges.
    pub const BAND_PLAN: MsgType = MsgType(0x0208);

    // ---- 0x03xx audio ---------------------------------------------------
    /// Server → client: demodulated audio.
    pub const RX_AUDIO: MsgType = MsgType(0x0301);
    /// Client → server: microphone or data audio.
    pub const TX_AUDIO: MsgType = MsgType(0x0302);
    /// Either direction: codec and framing parameters.
    pub const AUDIO_CONFIG: MsgType = MsgType(0x0303);
    /// Server → client: who is inside the passband right now.
    pub const RX_MIX_INFO: MsgType = MsgType(0x0304);
    /// Server → client: PEP, average power, SWR, ALC.
    pub const TX_METER: MsgType = MsgType(0x0305);
    /// Server → client: CW sidetone.
    pub const SIDETONE: MsgType = MsgType(0x0306);
    /// Server → client: complex baseband (IQ profile).
    pub const RX_IQ: MsgType = MsgType(0x0307);

    // ---- 0x04xx spectrum ------------------------------------------------
    /// Server → client: spectrum bins.
    pub const SPECTRUM: MsgType = MsgType(0x0401);
    /// Either direction: spectrum windowing parameters.
    pub const SPECTRUM_CONFIG: MsgType = MsgType(0x0402);

    // ---- 0x05xx events --------------------------------------------------
    /// Server → client: a station entered the band.
    pub const STATION_JOINED: MsgType = MsgType(0x0501);
    /// Server → client: a station left the band.
    pub const STATION_LEFT: MsgType = MsgType(0x0502);
    /// Either direction: DX cluster spot.
    pub const SPOT: MsgType = MsgType(0x0503);
    /// Server → client: QSO started/finished.
    pub const QSO_EVENT: MsgType = MsgType(0x0504);
    /// Server → client: repeater parameters.
    pub const REPEATER_INFO: MsgType = MsgType(0x0505);
    /// Server → client: regulatory or operational warning.
    pub const WARNING: MsgType = MsgType(0x0506);
    /// Either direction: text (optionally carried by a data mode).
    pub const CHAT_TEXT: MsgType = MsgType(0x0507);
    /// Server → client: teaching scenario.
    pub const SCENARIO: MsgType = MsgType(0x0510);

    // ---- 0x06xx digital services ----------------------------------------
    /// Client → server: ask the server to decode an FT8 slot.
    pub const FT8_DECODE_REQ: MsgType = MsgType(0x0601);
    /// Server → client: decoded FT8 candidates.
    pub const FT8_DECODE_RES: MsgType = MsgType(0x0602);
    /// Client → server: ask the server to encode an FT8 message.
    pub const FT8_ENCODE_REQ: MsgType = MsgType(0x0603);
    /// Server → client: encoded FT8 audio.
    pub const FT8_ENCODE_RES: MsgType = MsgType(0x0604);
    /// Either direction: AX.25 / APRS frame.
    pub const APRS_PACKET: MsgType = MsgType(0x0605);

    // ---- 0x07xx simulation ----------------------------------------------
    /// Server → client: why a link is (not) working.
    pub const PROP_REPORT: MsgType = MsgType(0x0701);
    /// Server → client: MUF, SFI, Kp, day/night per band.
    pub const BAND_CONDITIONS: MsgType = MsgType(0x0702);
    /// Server → client: noise floor and its composition.
    pub const NOISE_FLOOR: MsgType = MsgType(0x0703);
    /// Either direction: clock synchronisation.
    pub const TIME_SYNC: MsgType = MsgType(0x0704);

    // ---- 0x08xx training ------------------------------------------------
    /// Server → client: coaching hint.
    pub const COACH_HINT: MsgType = MsgType(0x0801);
    /// Server → client: skill score.
    pub const SKILL_SCORE: MsgType = MsgType(0x0802);

    /// The numeric wire value.
    pub const fn as_u16(self) -> u16 {
        self.0
    }

    /// Which plane this type belongs to (`0x01` session … `0x08` training).
    pub const fn plane(self) -> u8 {
        (self.0 >> 8) as u8
    }

    /// Human-readable name, or `None` for a type this build does not know.
    pub const fn name(self) -> Option<&'static str> {
        Some(match self {
            MsgType::HELLO => "HELLO",
            MsgType::WELCOME => "WELCOME",
            MsgType::AUTH => "AUTH",
            MsgType::AUTH_RESULT => "AUTH_RESULT",
            MsgType::BYE => "BYE",
            MsgType::ERROR => "ERROR",
            MsgType::PING => "PING",
            MsgType::PONG => "PONG",
            MsgType::STATION_DEFINE => "STATION_DEFINE",
            MsgType::RIG_SET => "RIG_SET",
            MsgType::RIG_STATE => "RIG_STATE",
            MsgType::PTT => "PTT",
            MsgType::VFO_SELECT => "VFO_SELECT",
            MsgType::BAND_JOIN => "BAND_JOIN",
            MsgType::BAND_LEAVE => "BAND_LEAVE",
            MsgType::BAND_PLAN => "BAND_PLAN",
            MsgType::RX_AUDIO => "RX_AUDIO",
            MsgType::TX_AUDIO => "TX_AUDIO",
            MsgType::AUDIO_CONFIG => "AUDIO_CONFIG",
            MsgType::RX_MIX_INFO => "RX_MIX_INFO",
            MsgType::TX_METER => "TX_METER",
            MsgType::SIDETONE => "SIDETONE",
            MsgType::RX_IQ => "RX_IQ",
            MsgType::SPECTRUM => "SPECTRUM",
            MsgType::SPECTRUM_CONFIG => "SPECTRUM_CONFIG",
            MsgType::STATION_JOINED => "STATION_JOINED",
            MsgType::STATION_LEFT => "STATION_LEFT",
            MsgType::SPOT => "SPOT",
            MsgType::QSO_EVENT => "QSO_EVENT",
            MsgType::REPEATER_INFO => "REPEATER_INFO",
            MsgType::WARNING => "WARNING",
            MsgType::CHAT_TEXT => "CHAT_TEXT",
            MsgType::SCENARIO => "SCENARIO",
            MsgType::FT8_DECODE_REQ => "FT8_DECODE_REQ",
            MsgType::FT8_DECODE_RES => "FT8_DECODE_RES",
            MsgType::FT8_ENCODE_REQ => "FT8_ENCODE_REQ",
            MsgType::FT8_ENCODE_RES => "FT8_ENCODE_RES",
            MsgType::APRS_PACKET => "APRS_PACKET",
            MsgType::PROP_REPORT => "PROP_REPORT",
            MsgType::BAND_CONDITIONS => "BAND_CONDITIONS",
            MsgType::NOISE_FLOOR => "NOISE_FLOOR",
            MsgType::TIME_SYNC => "TIME_SYNC",
            MsgType::COACH_HINT => "COACH_HINT",
            MsgType::SKILL_SCORE => "SKILL_SCORE",
            _ => return None,
        })
    }

    /// Whether a peer that does not understand this type must disconnect.
    ///
    /// The handshake is the contract; everything else may be ignored.
    pub const fn is_mandatory(self) -> bool {
        matches!(self.0, 0x0101..=0x0108)
    }

    /// Whether this build has a structured codec for the type.
    pub const fn is_implemented(self) -> bool {
        matches!(
            self.0,
            0x0101..=0x0108      // session
                | 0x0201..=0x0204 // station, rig, ptt
                | 0x0206 | 0x0207 // band join/leave
                | 0x0301 | 0x0302 // rx/tx audio
                | 0x0304 | 0x0305 // mix info, tx meter
                | 0x0401          // spectrum
        )
    }
}

impl fmt::Display for MsgType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(n) => write!(f, "{n}(0x{:04x})", self.0),
            None => write!(f, "UNKNOWN(0x{:04x})", self.0),
        }
    }
}

// ---------------------------------------------------------------------------
// Flags
// ---------------------------------------------------------------------------

/// Header flag bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord, Hash)]
pub struct Flags(pub u16);

impl Flags {
    /// No flags.
    pub const NONE: Flags = Flags(0);
    /// Payload is zstd-compressed.
    pub const COMPRESSED: Flags = Flags(0x0001);
    /// The stream has a discontinuity; reset the jitter buffer.
    pub const DISCONTINUITY: Flags = Flags(0x0002);
    /// The sender wants an acknowledgement.
    pub const ACK_REQUIRED: Flags = Flags(0x0004);
    /// More fragments follow.
    pub const FRAGMENT: Flags = Flags(0x0008);
    /// Final fragment of a message.
    pub const LAST_FRAGMENT: Flags = Flags(0x0010);
    /// Safe to retransmit on an unreliable transport.
    pub const IDEMPOTENT: Flags = Flags(0x0020);
    /// Unknown types bearing this bit are fatal.
    pub const MUST_UNDERSTAND: Flags = Flags(0x0040);
    /// Prioritise (PTT, warnings).
    pub const URGENT: Flags = Flags(0x0080);

    /// The raw bits.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Whether **all** bits of `other` are set.
    pub const fn contains(self, other: Flags) -> bool {
        self.0 & other.0 == other.0
    }

    /// Set bits from `other`.
    pub fn insert(&mut self, other: Flags) {
        self.0 |= other.0;
    }
}

impl std::ops::BitOr for Flags {
    type Output = Flags;
    fn bitor(self, rhs: Flags) -> Flags {
        Flags(self.0 | rhs.0)
    }
}

impl fmt::Display for Flags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 0 {
            return f.write_str("none");
        }
        let mut parts = Vec::new();
        for (bit, name) in [
            (Flags::COMPRESSED, "COMPRESSED"),
            (Flags::DISCONTINUITY, "DISCONTINUITY"),
            (Flags::ACK_REQUIRED, "ACK_REQUIRED"),
            (Flags::FRAGMENT, "FRAGMENT"),
            (Flags::LAST_FRAGMENT, "LAST_FRAGMENT"),
            (Flags::IDEMPOTENT, "IDEMPOTENT"),
            (Flags::MUST_UNDERSTAND, "MUST_UNDERSTAND"),
            (Flags::URGENT, "URGENT"),
        ] {
            if self.contains(bit) {
                parts.push(name);
            }
        }
        f.write_str(&parts.join("|"))
    }
}

// ---------------------------------------------------------------------------
// Header
// ---------------------------------------------------------------------------

/// The fixed 24-byte frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    /// Protocol major version (must be [`VERSION`]).
    pub version: u8,
    /// Message type.
    pub msg_type: MsgType,
    /// Header flags.
    pub flags: Flags,
    /// Logical stream (0 = control).
    pub stream_id: u16,
    /// Per-stream sequence number.
    pub seq: u32,
    /// Simulation clock in UTC microseconds.
    pub sim_time_us: u64,
    /// Payload length in bytes.
    pub payload_len: u32,
}

impl FrameHeader {
    /// Build a header for a payload of `payload_len` bytes.
    pub fn new(
        msg_type: MsgType,
        flags: Flags,
        stream_id: u16,
        seq: u32,
        sim_time_us: u64,
        payload_len: u32,
    ) -> Self {
        Self {
            version: VERSION,
            msg_type,
            flags,
            stream_id,
            seq,
            sim_time_us,
            payload_len,
        }
    }

    /// Total on-wire size of the frame, header included.
    pub const fn total_len(&self) -> usize {
        HEADER_LEN + self.payload_len as usize
    }

    /// Serialise the header, appending it to `out`.
    pub fn write_to(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[MAGIC, self.version]);
        out.extend_from_slice(&self.msg_type.0.to_le_bytes());
        out.extend_from_slice(&self.flags.0.to_le_bytes());
        out.extend_from_slice(&self.stream_id.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.sim_time_us.to_le_bytes());
        out.extend_from_slice(&self.payload_len.to_le_bytes());
    }

    /// Parse a header from the start of `buf`.
    ///
    /// Validates the magic byte, the protocol major version and the payload
    /// ceiling; does **not** check that the payload itself is present.
    pub fn decode(buf: &[u8]) -> Result<Self> {
        if buf.len() < HEADER_LEN {
            return Err(VarpError::ShortBuffer {
                need: HEADER_LEN,
                have: buf.len(),
            });
        }
        if buf[0] != MAGIC {
            return Err(VarpError::BadMagic(buf[0]));
        }
        if buf[1] != VERSION {
            return Err(VarpError::UnsupportedVersion(buf[1]));
        }
        let payload_len = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
        if payload_len as usize > MAX_PAYLOAD {
            return Err(VarpError::PayloadTooLarge {
                len: payload_len,
                max: MAX_PAYLOAD,
            });
        }
        Ok(Self {
            version: buf[1],
            msg_type: MsgType(u16::from_le_bytes([buf[2], buf[3]])),
            flags: Flags(u16::from_le_bytes([buf[4], buf[5]])),
            stream_id: u16::from_le_bytes([buf[6], buf[7]]),
            seq: u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
            sim_time_us: u64::from_le_bytes([
                buf[12], buf[13], buf[14], buf[15], buf[16], buf[17], buf[18], buf[19],
            ]),
            payload_len,
        })
    }
}

// ---------------------------------------------------------------------------
// Frame
// ---------------------------------------------------------------------------

/// One framed message, borrowing its payload from the receive buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    /// The parsed header.
    pub header: FrameHeader,
    /// The payload (never longer than [`MAX_PAYLOAD`]).
    pub payload: &'a [u8],
}

impl<'a> Frame<'a> {
    /// Wrap an existing header and payload.
    pub const fn new(header: FrameHeader, payload: &'a [u8]) -> Self {
        Self { header, payload }
    }

    /// Build a frame, enforcing the payload ceiling.
    pub fn with_payload(
        msg_type: MsgType,
        flags: Flags,
        stream_id: u16,
        seq: u32,
        sim_time_us: u64,
        payload: &'a [u8],
    ) -> Result<Self> {
        if payload.len() > MAX_PAYLOAD {
            return Err(VarpError::PayloadTooLarge {
                len: payload.len() as u32,
                max: MAX_PAYLOAD,
            });
        }
        Ok(Self {
            header: FrameHeader::new(
                msg_type,
                flags,
                stream_id,
                seq,
                sim_time_us,
                payload.len() as u32,
            ),
            payload,
        })
    }

    /// Parse one frame from the start of `buf`.
    ///
    /// Returns the frame and the number of bytes consumed, so a caller can
    /// loop over a streamed buffer.
    pub fn decode(buf: &'a [u8]) -> Result<(Self, usize)> {
        let header = FrameHeader::decode(buf)?;
        let want = header.payload_len as usize;
        let available = buf.len().saturating_sub(HEADER_LEN);
        if available < want {
            return Err(VarpError::TruncatedPayload {
                expected: header.payload_len,
                actual: available,
            });
        }
        let end = HEADER_LEN + want;
        Ok((
            Self {
                header,
                payload: &buf[HEADER_LEN..end],
            },
            end,
        ))
    }

    /// Append the encoded frame to `out`.
    pub fn encode_into(&self, out: &mut Vec<u8>) -> Result<()> {
        if self.payload.len() > MAX_PAYLOAD {
            return Err(VarpError::PayloadTooLarge {
                len: self.payload.len() as u32,
                max: MAX_PAYLOAD,
            });
        }
        let mut header = self.header;
        header.payload_len = self.payload.len() as u32;
        header.write_to(out);
        out.extend_from_slice(self.payload);
        Ok(())
    }

    /// Encode to a fresh buffer.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.header.total_len());
        self.encode_into(&mut out)?;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// WebSocket batching
// ---------------------------------------------------------------------------

/// One WebSocket binary message carries `u16 count` followed by that many
/// frames. This removes the "is this a frame or a frame count?" ambiguity that
/// a magic-byte sniff would otherwise create.
#[derive(Debug, Default, Clone)]
pub struct BatchWriter {
    buf: Vec<u8>,
    count: u16,
}

impl BatchWriter {
    /// Start an empty batch.
    pub fn new() -> Self {
        Self {
            buf: vec![0, 0],
            count: 0,
        }
    }

    /// Append an already-encoded frame.
    pub fn push_encoded(&mut self, frame_bytes: &[u8]) -> Result<()> {
        if self.count == u16::MAX {
            return Err(VarpError::Cbor(
                "batch overflow: more than 65535 frames".into(),
            ));
        }
        // Guard against a caller passing a partially-written frame.
        Frame::decode(frame_bytes)?;
        self.buf.extend_from_slice(frame_bytes);
        self.count = self.count.saturating_add(1);
        Ok(())
    }

    /// Append a frame directly.
    pub fn push(&mut self, frame: &Frame<'_>) -> Result<()> {
        let mut tmp = Vec::with_capacity(frame.header.total_len());
        frame.encode_into(&mut tmp)?;
        self.push_encoded(&tmp)
    }

    /// Number of frames queued.
    pub const fn len(&self) -> u16 {
        self.count
    }

    /// Whether the batch is empty.
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Finish, writing the count prefix.
    pub fn finish(mut self) -> Vec<u8> {
        let [lo, hi] = self.count.to_le_bytes();
        self.buf[0] = lo;
        self.buf[1] = hi;
        self.buf
    }
}

/// Parse a WebSocket binary message into its frames.
pub fn decode_batch(buf: &[u8]) -> Result<Vec<Frame<'_>>> {
    if buf.len() < 2 {
        return Err(VarpError::ShortBuffer {
            need: 2,
            have: buf.len(),
        });
    }
    let declared = u16::from_le_bytes([buf[0], buf[1]]);
    let mut out = Vec::with_capacity(declared as usize);
    let mut cursor = 2usize;
    while out.len() < declared as usize {
        if cursor >= buf.len() {
            return Err(VarpError::BatchTruncated {
                declared,
                found: out.len(),
            });
        }
        let rest = &buf[cursor..];
        let (frame, used) = Frame::decode(rest)?;
        // Re-borrow from `buf` rather than from the temporary `rest`.
        let start = cursor;
        let payload_start = start + HEADER_LEN;
        let payload_end = payload_start + used - HEADER_LEN;
        out.push(Frame {
            header: frame.header,
            payload: &buf[payload_start..payload_end],
        });
        cursor += used;
    }
    if cursor != buf.len() {
        return Err(VarpError::BatchMismatch {
            declared,
            found: out.len(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let header = FrameHeader::new(MsgType::PING, Flags::URGENT, 0, 7, 1_700_000_000_123_456, 3);
        let mut out = Vec::new();
        header.write_to(&mut out);
        out.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
        out
    }

    #[test]
    fn header_is_24_bytes() {
        assert_eq!(HEADER_LEN, 24);
        assert_eq!(sample().len(), 24 + 3);
    }

    #[test]
    fn header_roundtrip() {
        let bytes = sample();
        let h = FrameHeader::decode(&bytes).unwrap();
        assert_eq!(h.version, VERSION);
        assert_eq!(h.msg_type, MsgType::PING);
        assert_eq!(h.flags, Flags::URGENT);
        assert_eq!(h.seq, 7);
        assert_eq!(h.sim_time_us, 1_700_000_000_123_456);
        assert_eq!(h.payload_len, 3);
        assert_eq!(h.total_len(), bytes.len());
    }

    #[test]
    fn frame_roundtrip_preserves_payload() {
        let bytes = sample();
        let (frame, used) = Frame::decode(&bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(frame.payload, &[0xAA, 0xBB, 0xCC]);
        assert_eq!(frame.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn bad_magic_is_rejected() {
        let mut bytes = sample();
        bytes[0] = 0x42;
        assert!(matches!(
            Frame::decode(&bytes),
            Err(VarpError::BadMagic(0x42))
        ));
    }

    #[test]
    fn wrong_version_is_rejected() {
        let mut bytes = sample();
        bytes[1] = 2;
        assert!(matches!(
            Frame::decode(&bytes),
            Err(VarpError::UnsupportedVersion(2))
        ));
    }

    #[test]
    fn short_buffer_is_rejected() {
        let bytes = [0x56u8, 0x01];
        assert!(matches!(
            FrameHeader::decode(&bytes),
            Err(VarpError::ShortBuffer { need: 24, have: 2 })
        ));
    }

    #[test]
    fn truncated_payload_is_rejected() {
        let bytes = sample();
        let (short, _) = bytes.split_at(bytes.len() - 1);
        assert!(matches!(
            Frame::decode(short),
            Err(VarpError::TruncatedPayload {
                expected: 3,
                actual: 2
            })
        ));
    }

    #[test]
    fn oversized_payload_is_rejected() {
        let mut bytes = sample();
        bytes[20..24].copy_from_slice(&(MAX_PAYLOAD as u32 + 1).to_le_bytes());
        assert!(matches!(
            FrameHeader::decode(&bytes),
            Err(VarpError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn batch_roundtrip() {
        let bytes = sample();
        let (frame, _) = Frame::decode(&bytes).unwrap();

        let mut w = BatchWriter::new();
        w.push(&frame).unwrap();
        w.push(&frame).unwrap();
        w.push(&frame).unwrap();
        let batch = w.finish();

        let frames = decode_batch(&batch).unwrap();
        assert_eq!(frames.len(), 3);
        for f in frames {
            assert_eq!(f.header.msg_type, MsgType::PING);
            assert_eq!(f.payload, &[0xAA, 0xBB, 0xCC]);
        }
    }

    #[test]
    fn batch_count_mismatch_is_rejected() {
        let bytes = sample();
        let (frame, _) = Frame::decode(&bytes).unwrap();
        let mut w = BatchWriter::new();
        w.push(&frame).unwrap();
        let mut batch = w.finish();
        batch[0] = 2; // claim two, ship one
        assert!(matches!(
            decode_batch(&batch),
            Err(VarpError::BatchTruncated { declared: 2, .. })
        ));
    }

    #[test]
    fn batch_with_trailing_junk_is_rejected() {
        let bytes = sample();
        let (frame, _) = Frame::decode(&bytes).unwrap();
        let mut w = BatchWriter::new();
        w.push(&frame).unwrap();
        let mut batch = w.finish();
        batch.push(0x00);
        assert!(matches!(
            decode_batch(&batch),
            Err(VarpError::BatchMismatch { declared: 1, .. })
        ));
    }

    #[test]
    fn unknown_type_keeps_its_number_and_plane() {
        let t = MsgType(0x09AB);
        assert_eq!(t.plane(), 0x09);
        assert_eq!(t.name(), None);
        assert!(!t.is_mandatory());
        assert!(!t.is_implemented());
        assert_eq!(t.to_string(), "UNKNOWN(0x09ab)");
    }

    #[test]
    fn mandatory_types_are_the_handshake() {
        for t in [
            MsgType::HELLO,
            MsgType::WELCOME,
            MsgType::AUTH,
            MsgType::AUTH_RESULT,
            MsgType::BYE,
            MsgType::ERROR,
            MsgType::PING,
            MsgType::PONG,
        ] {
            assert!(t.is_mandatory(), "{t} must be mandatory");
            assert!(t.is_implemented(), "{t} must be implemented");
        }
        assert!(!MsgType::RIG_SET.is_mandatory());
    }
}
