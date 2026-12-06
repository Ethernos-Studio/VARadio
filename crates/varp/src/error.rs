//! Protocol errors.
//!
//! Parsing never panics on hostile input: every failure path returns one of
//! these variants. `varadiod` maps them onto `ERROR` messages with the codes in
//! [`varp::types::ErrorCode`] where it makes sense.

use thiserror::Error;

/// Everything that can go wrong while framing or decoding VARP.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum VarpError {
    /// The buffer is shorter than the fixed header.
    #[error("buffer too short: need {need} bytes, have {have}")]
    ShortBuffer {
        /// Bytes required.
        need: usize,
        /// Bytes actually available.
        have: usize,
    },

    /// The first byte was not `'V'`.
    #[error("bad magic byte 0x{0:02x}, expected 0x56")]
    BadMagic(u8),

    /// The peer speaks a different protocol major version.
    #[error("unsupported protocol major version {0}")]
    UnsupportedVersion(u8),

    /// A declared payload length exceeds [`varp::MAX_PAYLOAD`].
    #[error("payload length {len} exceeds limit {max}")]
    PayloadTooLarge {
        /// Declared length.
        len: u32,
        /// Configured ceiling.
        max: usize,
    },

    /// The header promised more bytes than the buffer contains.
    #[error("truncated payload: header says {expected} bytes, got {actual}")]
    TruncatedPayload {
        /// Length declared in the header.
        expected: u32,
        /// Bytes actually present.
        actual: usize,
    },

    /// CBOR-level failure (malformed map, unexpected tag, trailing data, …).
    #[error("cbor: {0}")]
    Cbor(String),

    /// The payload was not a CBOR map at all.
    #[error("payload is not a cbor map")]
    NotAMap,

    /// A mandatory field was absent.
    #[error("missing required field `{field}` (key {key})")]
    MissingField {
        /// Field name as it appears in `proto/varp.cddl`.
        field: &'static str,
        /// Integer map key.
        key: i64,
    },

    /// A field was present but had the wrong CBOR type.
    #[error("field `{field}` (key {key}) has the wrong type")]
    WrongType {
        /// Field name as it appears in `proto/varp.cddl`.
        field: &'static str,
        /// Integer map key.
        key: i64,
    },

    /// A numeric field did not fit its declared range.
    #[error("field `{field}` is out of range: {value}")]
    OutOfRange {
        /// Field name.
        field: &'static str,
        /// Offending value.
        value: i64,
    },

    /// A WebSocket batch header disagreed with the frames that followed.
    #[error("batch declares {declared} frames but only {found} parsed")]
    BatchMismatch {
        /// Count from the batch prefix.
        declared: u16,
        /// Frames actually parsed before the buffer ran out.
        found: usize,
    },

    /// The stream ended in the middle of a declared batch.
    #[error("batch truncated after {found} of {declared} frames")]
    BatchTruncated {
        /// Count from the batch prefix.
        declared: u16,
        /// Frames actually parsed.
        found: usize,
    },

    /// A message type was required by `MUST_UNDERSTAND` but is unknown here.
    #[error("unrecognised message type 0x{0:04x} marked MUST_UNDERSTAND")]
    UnknownMandatory(u16),
}

impl VarpError {
    /// Whether the peer can keep the connection open after this error.
    ///
    /// Truncation and bad magic are fatal; a malformed *message* is not — the
    /// stream is still framed correctly.
    pub const fn is_fatal(&self) -> bool {
        matches!(
            self,
            VarpError::ShortBuffer { .. }
                | VarpError::BadMagic(_)
                | VarpError::UnsupportedVersion(_)
                | VarpError::PayloadTooLarge { .. }
                | VarpError::TruncatedPayload { .. }
                | VarpError::BatchMismatch { .. }
                | VarpError::BatchTruncated { .. }
                | VarpError::UnknownMandatory(_)
        )
    }
}
