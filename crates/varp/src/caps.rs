//! Capability negotiation.
//!
//! Capabilities are a 64-bit bitmap exchanged in `HELLO`/`WELCOME`. The
//! effective set is the **intersection** of both sides; anything not negotiated
//! must be treated as unsupported.
//!
//! Bits above [`Caps::ALL_KNOWN`] are reserved and must be zero on the wire.
//! When the bitmap runs out, extensions move to `EXT_CAPS` (type `0x01ff`).

use std::fmt;

/// A 64-bit capability bitmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord, Hash)]
pub struct Caps(pub u64);

impl Caps {
    /// No capabilities.
    pub const NONE: Caps = Caps(0);

    /// Opus-encoded audio is acceptable.
    pub const OPUS: Caps = Caps(1 << 0);
    /// Raw PCM16 audio is acceptable.
    pub const PCM16: Caps = Caps(1 << 1);
    /// Opus in-band FEC is supported (packet-loss resilience).
    pub const OPUS_FEC: Caps = Caps(1 << 2);
    /// 12 kHz complex baseband (`cs16`).
    pub const IQ_12K: Caps = Caps(1 << 3);
    /// 48 kHz complex baseband (`cf32`).
    pub const IQ_48K: Caps = Caps(1 << 4);
    /// Spectrum frames (`SPECTRUM`).
    pub const SPECTRUM: Caps = Caps(1 << 5);
    /// Per-contributor mix information (`RX_MIX_INFO`).
    pub const MIX_INFO: Caps = Caps(1 << 6);
    /// Link reasoning detail (`PROP_REPORT`).
    pub const PROP_REPORT: Caps = Caps(1 << 7);
    /// Accepts server-side FT8 decoding.
    pub const FT8_SVC: Caps = Caps(1 << 8);
    /// Text-to-CW keying.
    pub const TEXT_KEYER: Caps = Caps(1 << 9);
    /// Coaching / teaching feedback.
    pub const COACH: Caps = Caps(1 << 10);
    /// Exam module.
    pub const EXAM: Caps = Caps(1 << 11);
    /// Two independent receiver streams.
    pub const DUAL_VFO: Caps = Caps(1 << 12);
    /// Satellite (Doppler/TLE) simulation.
    pub const SATELLITE: Caps = Caps(1 << 13);
    /// Audio may use UDP + FEC.
    pub const UDP_AUDIO: Caps = Caps(1 << 14);
    /// Scene replay.
    pub const REPLAY: Caps = Caps(1 << 15);
    /// Server-side IQ recording.
    pub const RECORD: Caps = Caps(1 << 16);
    /// Frequency-agile spectrum spanning more than one band.
    pub const WIDEBAND_SCOPE: Caps = Caps(1 << 17);

    /// Every bit defined by protocol v0.1.
    pub const ALL_KNOWN: Caps = Caps((1 << 18) - 1);

    /// Bit 18 and above: reserved, must not be set by a v0.1 implementation.
    pub const RESERVED_MASK: u64 = !Self::ALL_KNOWN.0;

    /// The raw bitmap.
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Build from a raw bitmap.
    pub const fn from_bits(bits: u64) -> Self {
        Caps(bits)
    }

    /// Whether **all** bits of `other` are present.
    pub const fn contains(self, other: Caps) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether any bit of `other` is present.
    pub const fn intersects(self, other: Caps) -> bool {
        self.0 & other.0 != 0
    }

    /// Set union — what the *union* of two implementations could do.
    pub const fn union(self, other: Caps) -> Caps {
        Caps(self.0 | other.0)
    }

    /// Set intersection — what two peers can *actually* do together.
    pub const fn intersection(self, other: Caps) -> Caps {
        Caps(self.0 & other.0)
    }

    /// Remove bits.
    pub const fn without(self, other: Caps) -> Caps {
        Caps(self.0 & !other.0)
    }

    /// Whether any reserved bit was set — a protocol violation.
    pub const fn has_reserved_bits(self) -> bool {
        self.0 & Self::RESERVED_MASK != 0
    }

    /// Names of the capabilities present, for logs and UIs.
    pub fn names(self) -> Vec<&'static str> {
        NAMES
            .iter()
            .filter(|(bit, _)| self.0 & (1 << bit) != 0)
            .map(|(_, n)| *n)
            .collect()
    }
}

impl std::ops::BitOr for Caps {
    type Output = Caps;
    fn bitor(self, rhs: Caps) -> Caps {
        self.union(rhs)
    }
}

impl std::ops::BitOrAssign for Caps {
    fn bitor_assign(&mut self, rhs: Caps) {
        self.0 |= rhs.0;
    }
}

impl std::ops::BitAnd for Caps {
    type Output = Caps;
    fn bitand(self, rhs: Caps) -> Caps {
        self.intersection(rhs)
    }
}

impl fmt::Display for Caps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.names();
        if names.is_empty() {
            f.write_str("(none)")
        } else {
            f.write_str(&names.join("|"))
        }
    }
}

/// `(bit index, wire name)` in protocol order. Index order is also the order
/// used by [`Caps::names`], which keeps logs stable.
const NAMES: &[(u32, &str)] = &[
    (0, "OPUS"),
    (1, "PCM16"),
    (2, "OPUS_FEC"),
    (3, "IQ_12K"),
    (4, "IQ_48K"),
    (5, "SPECTRUM"),
    (6, "MIX_INFO"),
    (7, "PROP_REPORT"),
    (8, "FT8_SVC"),
    (9, "TEXT_KEYER"),
    (10, "COACH"),
    (11, "EXAM"),
    (12, "DUAL_VFO"),
    (13, "SATELLITE"),
    (14, "UDP_AUDIO"),
    (15, "REPLAY"),
    (16, "RECORD"),
    (17, "WIDEBAND_SCOPE"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersection_is_the_negotiated_set() {
        let client = Caps::OPUS | Caps::SPECTRUM | Caps::MIX_INFO;
        let server = Caps::OPUS | Caps::PCM16 | Caps::MIX_INFO;
        assert_eq!(client & server, Caps::OPUS | Caps::MIX_INFO);
        assert!(!(client & server).contains(Caps::SPECTRUM));
    }

    #[test]
    fn names_follow_bit_order() {
        assert_eq!(
            (Caps::OPUS | Caps::SPECTRUM).names(),
            vec!["OPUS", "SPECTRUM"]
        );
        assert_eq!(Caps::NONE.names().len(), 0);
        assert_eq!(Caps::NONE.to_string(), "(none)");
    }

    #[test]
    fn reserved_bits_are_detectable() {
        assert!(!Caps::ALL_KNOWN.has_reserved_bits());
        assert!(Caps::from_bits(1 << 40).has_reserved_bits());
        assert!(Caps::from_bits(u64::MAX).has_reserved_bits());
    }
}
