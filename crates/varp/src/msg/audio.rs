//! Audio, meters and spectrum — the sample plane.
//!
//! M1 transports uncompressed PCM16 at 16 kHz. That is deliberately boring:
//! the point of M1 is to prove the *physics* end of the pipe, and a codec in
//! the middle only adds ways to be wrong. Opus becomes the THIN profile when
//! listener count makes bandwidth matter.

use ciborium::Value;

use crate::Result;
use crate::cbor::{MapReader, MapWriter};
use crate::types::Mode;

/// Audio encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Codec {
    /// Little-endian signed 16-bit PCM.
    #[default]
    Pcm16 = 0,
    /// Opus.
    Opus = 1,
}

impl Codec {
    /// Decode a wire value.
    pub const fn from_u8(value: u8) -> Codec {
        match value {
            1 => Codec::Opus,
            _ => Codec::Pcm16,
        }
    }

    /// The wire value.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// `RX_AUDIO` (0x0301, server → client) — demodulated audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RxAudio {
    /// Sample encoding.
    pub codec: Codec,
    /// Interleaved channel count (always 1 for now).
    pub channels: u8,
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Samples per channel in this frame.
    pub frame_samples: u32,
    /// The station that dominates this frame, or 0 if it is just noise.
    pub tx_origin: u32,
    /// Encoded samples.
    pub data: Vec<u8>,
}

impl RxAudio {
    pub(crate) fn to_map(&self) -> Value {
        let mut w = MapWriter::with_capacity(6);
        w.put_u64(1, u64::from(self.codec.as_u8()));
        w.put_u64(2, u64::from(self.channels));
        w.put_u32(3, self.sample_rate);
        w.put_u32(4, self.frame_samples);
        w.put_u32(5, self.tx_origin);
        w.put_bytes(6, &self.data);
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            codec: Codec::from_u8(r.req_u64(1, "codec")? as u8),
            channels: r.req_u64(2, "channels")? as u8,
            sample_rate: r.req_u32(3, "sample_rate")?,
            frame_samples: r.req_u32(4, "frame_samples")?,
            tx_origin: r.req_u32(5, "tx_origin")?,
            data: r.req_bytes(6, "data")?,
        })
    }
}

/// `TX_AUDIO` (0x0302, client → server) — microphone or data audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxAudio {
    /// Sample encoding.
    pub codec: Codec,
    /// Interleaved channel count.
    pub channels: u8,
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Samples per channel in this frame.
    pub frame_samples: u32,
    /// Encoded samples.
    pub data: Vec<u8>,
}

impl TxAudio {
    pub(crate) fn to_map(&self) -> Value {
        let mut w = MapWriter::with_capacity(5);
        w.put_u64(1, u64::from(self.codec.as_u8()));
        w.put_u64(2, u64::from(self.channels));
        w.put_u32(3, self.sample_rate);
        w.put_u32(4, self.frame_samples);
        w.put_bytes(5, &self.data);
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            codec: Codec::from_u8(r.req_u64(1, "codec")? as u8),
            channels: r.req_u64(2, "channels")? as u8,
            sample_rate: r.req_u32(3, "sample_rate")?,
            frame_samples: r.req_u32(4, "frame_samples")?,
            data: r.req_bytes(5, "data")?,
        })
    }
}

/// `TX_METER` (0x0305, server → client) — what the transmitter is doing.
///
/// Every number here is computed from the actual modulation, not animated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TxMeter {
    /// Peak envelope power × 10 (so 100.0 W is `1000`).
    pub pep_w_x10: u32,
    /// Average power × 10.
    pub avg_w_x10: u32,
    /// Standing wave ratio × 100.
    pub swr_x100: u32,
    /// ALC activity, 0–100 %.
    pub alc_pct: u32,
}

impl TxMeter {
    pub(crate) fn to_map(self) -> Value {
        let mut w = MapWriter::with_capacity(4);
        w.put_u32(1, self.pep_w_x10);
        w.put_u32(2, self.avg_w_x10);
        w.put_u32(3, self.swr_x100);
        w.put_u32(4, self.alc_pct);
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            pep_w_x10: r.req_u32(1, "pep_w_x10")?,
            avg_w_x10: r.req_u32(2, "avg_w_x10")?,
            swr_x100: r.req_u32(3, "swr_x100")?,
            alc_pct: r.req_u32(4, "alc_pct")?,
        })
    }
}

/// One station audible in the receiver's passband.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contributor {
    /// Station identifier (session-scoped).
    pub station_id: u32,
    /// Callsign.
    pub callsign: String,
    /// Offset from the listener's tuned frequency, in hertz.
    pub offset_hz: i32,
    /// Level in the IF bandwidth, dBm.
    pub level_dbm: i32,
    /// Signal-to-noise ratio × 10.
    pub snr_db_x10: i32,
    /// Emission mode.
    pub mode: Mode,
    /// Great-circle distance from the listener, in kilometres (0 = unknown).
    pub distance_km: u32,
}

/// `RX_MIX_INFO` (0x0304, server → client) — who is inside the passband.
///
/// This is what separates a radio simulation from a voice channel: the client
/// can show *why* it hears what it hears, and the coach can compare the RST an
/// operator reported with the SNR the physics actually delivered.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RxMixInfo {
    /// Contributors, strongest first.
    pub contributors: Vec<Contributor>,
}

impl RxMixInfo {
    pub(crate) fn to_map(&self) -> Value {
        let mut items = Vec::with_capacity(self.contributors.len());
        for c in &self.contributors {
            let mut w = MapWriter::with_capacity(6);
            w.put_u32(1, c.station_id);
            w.put_text(2, &c.callsign);
            w.put_i64(3, i64::from(c.offset_hz));
            w.put_i64(4, i64::from(c.level_dbm));
            w.put_i64(5, i64::from(c.snr_db_x10));
            w.put_u64(6, u64::from(c.mode.as_u8()));
            w.put_u32(7, c.distance_km);
            items.push(w.build());
        }
        let mut w = MapWriter::with_capacity(1);
        w.put_value(1, Value::Array(items));
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        let mut contributors = Vec::new();
        if let Some(items) = r.opt_values(1, "contributors")? {
            for item in items {
                let m = MapReader::new(item)?;
                let mode_raw = m.req_u64(6, "mode")? as u8;
                let mode = Mode::from_u8(mode_raw).ok_or(crate::VarpError::OutOfRange {
                    field: "mode",
                    value: i64::from(mode_raw),
                })?;
                contributors.push(Contributor {
                    station_id: m.req_u32(1, "station_id")?,
                    callsign: m.req_text(2, "callsign")?,
                    offset_hz: m.req_i64(3, "offset_hz")? as i32,
                    level_dbm: m.req_i64(4, "level_dbm")? as i32,
                    snr_db_x10: m.req_i64(5, "snr_db_x10")? as i32,
                    mode,
                    distance_km: m.opt_u32(7, "distance_km")?.unwrap_or(0),
                });
            }
        }
        Ok(Self { contributors })
    }
}

/// `SPECTRUM` (0x0401, server → client) — a slice of the band scope.
///
/// Bins are quantised: one byte per bin covering `base_dbm .. base_dbm + 63.75`
/// in 0.25 dB steps. 512 bins therefore cost 528 bytes per frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spectrum {
    /// Frequency of bin 0.
    pub freq_start_hz: u64,
    /// Width of one bin.
    pub bin_width_hz: u16,
    /// Number of bins.
    pub bin_count: u16,
    /// Power of a zero byte, in dBm.
    pub base_dbm: i32,
    /// Quantised bin powers.
    pub bins: Vec<u8>,
}

impl Spectrum {
    pub(crate) fn to_map(&self) -> Value {
        let mut w = MapWriter::with_capacity(5);
        w.put_u64(1, self.freq_start_hz);
        w.put_u32(2, u32::from(self.bin_width_hz));
        w.put_u32(3, u32::from(self.bin_count));
        w.put_i64(4, i64::from(self.base_dbm));
        w.put_bytes(5, &self.bins);
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            freq_start_hz: r.req_u64(1, "freq_start_hz")?,
            bin_width_hz: r.req_u32(2, "bin_width_hz")? as u16,
            bin_count: r.req_u32(3, "bin_count")? as u16,
            base_dbm: r.req_i64(4, "base_dbm")? as i32,
            bins: r.req_bytes(5, "bins")?,
        })
    }
}
