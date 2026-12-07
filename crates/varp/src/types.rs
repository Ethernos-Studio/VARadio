//! Shared enumerations and constants.
//!
//! The numeric values here are **wire values** and are frozen once published.
//! See `proto/varp.cddl`; additions only ever append.

/// Protocol major version implemented by this crate.
pub const PROTO_MAJOR: u8 = 1;
/// Protocol minor version implemented by this crate.
pub const PROTO_MINOR: u8 = 0;

/// How much of the radio simulation a client wants rendered server-side.
///
/// This is the single most consequential negotiation in VARP: it decides how
/// much CPU the server spends per listener and how much bandwidth the listener
/// consumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Profile {
    /// Server demodulates, encodes Opus. 3 kB/s. Works in a browser tab.
    Thin = 0,
    /// Server demodulates, ships raw PCM16. More bandwidth, zero codec loss.
    #[default]
    Standard = 1,
    /// Server ships complex baseband; the client does its own DSP.
    /// 12 kHz `cs16` ≈ 48 kB/s. For SDR software and hardware hackers.
    Iq = 2,
}

impl Profile {
    /// Decode a wire value, falling back to [`Profile::Standard`] for values
    /// introduced by a newer peer (forward compatibility).
    pub const fn from_u8(v: u8) -> Profile {
        match v {
            0 => Profile::Thin,
            2 => Profile::Iq,
            _ => Profile::Standard,
        }
    }

    /// The wire value.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Rough downstream bitrate in bits per second for one listener.
    pub const fn approx_downstream_bps(self) -> u32 {
        match self {
            Profile::Thin => 24_000,
            Profile::Standard => 256_000,
            Profile::Iq => 384_000,
        }
    }
}

/// Error codes carried by [`crate::Message::Error`].
///
/// Values are grouped by origin so that a client can react generically:
/// `1xxx` protocol, `2xxx` regulatory, `3xxx` operational, `4xxx` capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorCode(pub u32);

impl ErrorCode {
    /// Major version mismatch.
    pub const PROTO_MISMATCH: ErrorCode = ErrorCode(1001);
    /// A capability required by the server is missing on the client.
    pub const CAP_MISSING: ErrorCode = ErrorCode(1002);
    /// Authentication failed or expired.
    pub const AUTH_FAILED: ErrorCode = ErrorCode(1003);
    /// The message was understood but its payload was malformed.
    pub const BAD_PAYLOAD: ErrorCode = ErrorCode(1004);
    /// A message arrived out of the expected handshake order.
    pub const BAD_STATE: ErrorCode = ErrorCode(1005);

    /// Unknown band identifier.
    pub const BAND_UNKNOWN: ErrorCode = ErrorCode(2001);
    /// The operator's licence does not permit this frequency/mode.
    pub const NO_PRIVILEGE: ErrorCode = ErrorCode(2002);
    /// Frequency outside the band plan.
    pub const FREQ_OUT_OF_BAND: ErrorCode = ErrorCode(2003);
    /// Requested power exceeds what the licence allows.
    pub const POWER_EXCEEDED: ErrorCode = ErrorCode(2004);

    /// PTT pressed faster than `ptt_min_interval_ms`.
    pub const PTT_RATE_LIMITED: ErrorCode = ErrorCode(3001);
    /// Transmission disabled by a moderator.
    pub const TX_INHIBITED: ErrorCode = ErrorCode(3002);

    /// The shard for that band is not running.
    pub const SHARD_UNAVAILABLE: ErrorCode = ErrorCode(4001);
    /// Too many listeners on that shard.
    pub const OVER_CAPACITY: ErrorCode = ErrorCode(4002);

    /// The numeric wire value.
    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// An emission mode.
///
/// Values are frozen wire constants. Only [`Mode::Usb`] and [`Mode::Lsb`] are
/// implemented at M1; the rest are registered so that a client can name them
/// and so that the server can refuse them with a precise error rather than
/// "unknown number 7".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Mode {
    /// A1A — Morse.
    Cw = 0,
    /// J3E — single sideband, upper.
    #[default]
    Usb = 1,
    /// J3E — single sideband, lower.
    Lsb = 2,
    /// A3E — amplitude modulation.
    Am = 3,
    /// F3E — wideband frequency modulation.
    Fm = 4,
    /// F3E — narrowband frequency modulation.
    Fmn = 5,
    /// F1B — frequency-shift keying teletype.
    Rtty = 6,
    /// BPSK31.
    Psk31 = 7,
    /// FT8.
    Ft8 = 8,
    /// FT4.
    Ft4 = 9,
    /// AX.25 packet / APRS.
    Aprs = 10,
    /// Digital voice (DMR, D-STAR, FreeDV).
    Dv = 11,
}

impl Mode {
    /// Decode a wire value; unknown values become `None` rather than a guess.
    pub const fn from_u8(value: u8) -> Option<Mode> {
        Some(match value {
            0 => Mode::Cw,
            1 => Mode::Usb,
            2 => Mode::Lsb,
            3 => Mode::Am,
            4 => Mode::Fm,
            5 => Mode::Fmn,
            6 => Mode::Rtty,
            7 => Mode::Psk31,
            8 => Mode::Ft8,
            9 => Mode::Ft4,
            10 => Mode::Aprs,
            11 => Mode::Dv,
            _ => return None,
        })
    }

    /// The wire value.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Human name, as used in `RIG_STATE` diagnostics and the UI.
    pub const fn name(self) -> &'static str {
        match self {
            Mode::Cw => "CW",
            Mode::Usb => "USB",
            Mode::Lsb => "LSB",
            Mode::Am => "AM",
            Mode::Fm => "FM",
            Mode::Fmn => "FMN",
            Mode::Rtty => "RTTY",
            Mode::Psk31 => "PSK31",
            Mode::Ft8 => "FT8",
            Mode::Ft4 => "FT4",
            Mode::Aprs => "APRS",
            Mode::Dv => "DV",
        }
    }

    /// Whether the simulation can actually demodulate this mode today.
    pub const fn is_implemented(self) -> bool {
        matches!(self, Mode::Usb | Mode::Lsb | Mode::Cw)
    }

    /// Default IF bandwidth in hertz for this mode.
    pub const fn default_bandwidth_hz(self) -> u32 {
        match self {
            Mode::Cw => 500,
            Mode::Usb | Mode::Lsb => 2400,
            Mode::Am => 6000,
            Mode::Fm | Mode::Fmn => 12_500,
            _ => 2400,
        }
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Automatic gain control speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum AgcMode {
    /// Fixed gain; the operator rides the RF gain by hand.
    Off = 0,
    /// Short attack and release — for CW and fast fading.
    Fast = 1,
    /// Long release — the normal SSB setting.
    #[default]
    Slow = 2,
}

impl AgcMode {
    /// Decode a wire value, defaulting to [`AgcMode::Slow`].
    pub const fn from_u8(value: u8) -> AgcMode {
        match value {
            0 => AgcMode::Off,
            1 => AgcMode::Fast,
            _ => AgcMode::Slow,
        }
    }

    /// The wire value.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}
