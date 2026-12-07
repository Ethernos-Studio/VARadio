//! Station and rig messages — the radio half of the control plane.
//!
//! Field numbers are frozen; see `proto/varp.cddl` §0x02xx.

use ciborium::Value;

use crate::Result;
use crate::cbor::{MapReader, MapWriter};
use crate::types::{AgcMode, Mode};

/// Where a station is, in ten-thousandths of a degree (≈11 m).
///
/// Integers rather than floats on purpose: the CBOR codec stays integer-only,
/// the encoding is deterministic, and 11 m is far finer than a virtual antenna
/// pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GeoPoint {
    /// Latitude × 10⁴, negative south.
    pub lat_e4: i32,
    /// Longitude × 10⁴, negative west.
    pub lon_e4: i32,
}

impl GeoPoint {
    /// Build from conventional decimal degrees.
    pub fn from_degrees(lat: f64, lon: f64) -> Self {
        Self {
            lat_e4: (lat * 10_000.0).round() as i32,
            lon_e4: (lon * 10_000.0).round() as i32,
        }
    }

    /// Latitude in degrees.
    pub fn lat(self) -> f64 {
        f64::from(self.lat_e4) / 10_000.0
    }

    /// Longitude in degrees.
    pub fn lon(self) -> f64 {
        f64::from(self.lon_e4) / 10_000.0
    }
}

/// `STATION_DEFINE` (0x0201, client → server) — who this operator is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationDefine {
    /// Callsign, `^[A-Z0-9]{3,10}$`.
    pub callsign: String,
    /// Licence class: `guest`, `novice`, `general`, `extra`, …
    pub license: String,
    /// Regulatory region: `IARU-R1`, `IARU-R2`, `IARU-R3`.
    pub region: String,
    /// Position.
    pub position: GeoPoint,
    /// Antenna identifier from `data/antennas`.
    pub antenna_id: String,
    /// Transmitter ceiling the operator claims, in watts.
    pub max_power_w: u32,
    /// Free-text location description.
    pub qth: Option<String>,
}

impl StationDefine {
    pub(crate) fn to_map(&self) -> Value {
        let mut w = MapWriter::with_capacity(8);
        w.put_text(1, &self.callsign);
        w.put_text(2, &self.license);
        w.put_text(3, &self.region);
        w.put_i64(4, i64::from(self.position.lat_e4));
        w.put_i64(5, i64::from(self.position.lon_e4));
        w.put_text(6, &self.antenna_id);
        w.put_u32(7, self.max_power_w);
        w.put_optional_text(8, self.qth.as_deref());
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            callsign: r.req_text(1, "callsign")?,
            license: r.req_text(2, "license")?,
            region: r.req_text(3, "region")?,
            position: GeoPoint {
                lat_e4: r.req_i64(4, "lat_e4")? as i32,
                lon_e4: r.req_i64(5, "lon_e4")? as i32,
            },
            antenna_id: r.req_text(6, "antenna_id")?,
            max_power_w: r.req_u32(7, "max_power_w")?,
            qth: r.opt_text(8, "qth")?,
        })
    }
}

/// `RIG_SET` (0x0202, client → server) — change anything.
///
/// Every field is optional: present means "set this". `None` means "leave it".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RigSet {
    /// Receive frequency in hertz.
    pub rx_freq_hz: Option<u64>,
    /// Transmit frequency in hertz (equals `rx_freq_hz` unless split).
    pub tx_freq_hz: Option<u64>,
    /// Emission mode.
    pub mode: Option<Mode>,
    /// IF bandwidth in hertz.
    pub filter_bw_hz: Option<u32>,
    /// AGC speed.
    pub agc: Option<AgcMode>,
    /// Receiver incremental tuning, ±Hz.
    pub rit_hz: Option<i32>,
    /// Transmitter incremental tuning, ±Hz.
    pub xit_hz: Option<i32>,
    /// Transmitter power in watts.
    pub power_w: Option<u32>,
    /// Whether transmit uses `tx_freq_hz`.
    pub split: Option<bool>,
    /// Front-end attenuator in dB.
    pub att_db: Option<u32>,
    /// Front-end preamplifier.
    pub preamp: Option<bool>,
    /// Centre of the band scope, in hertz.
    ///
    /// Independent of the tuned frequency: the operator can watch one part of
    /// the band while listening to another, exactly like a panadapter. Zero or
    /// absent means "follow the VFO", which is what a plain radio does.
    pub spectrum_center_hz: Option<u64>,
    /// Noise blanker level, 0–3.
    pub nb_level: Option<u32>,
    /// Noise reduction level, 0–10.
    pub nr_level: Option<u32>,
    /// Manual notch frequencies, Hz relative to the passband centre.
    pub notch_hz: Option<Vec<i64>>,
    /// Squelch threshold, 0–100.
    pub squelch_pct: Option<u32>,
}

impl RigSet {
    pub(crate) fn write_into(&self, w: &mut MapWriter) {
        if let Some(v) = self.rx_freq_hz {
            w.put_u64(1, v);
        }
        if let Some(v) = self.tx_freq_hz {
            w.put_u64(2, v);
        }
        if let Some(v) = self.mode {
            w.put_u64(3, u64::from(v.as_u8()));
        }
        if let Some(v) = self.filter_bw_hz {
            w.put_u32(4, v);
        }
        if let Some(v) = self.agc {
            w.put_u64(5, u64::from(v.as_u8()));
        }
        if let Some(v) = self.rit_hz {
            w.put_i64(6, i64::from(v));
        }
        if let Some(v) = self.xit_hz {
            w.put_i64(7, i64::from(v));
        }
        if let Some(v) = self.power_w {
            w.put_u32(8, v);
        }
        if let Some(v) = self.split {
            w.put_bool(9, v);
        }
        if let Some(v) = self.att_db {
            w.put_u32(10, v);
        }
        if let Some(v) = self.preamp {
            w.put_bool(11, v);
        }
        if let Some(v) = self.nb_level {
            w.put_u32(12, v);
        }
        if let Some(v) = self.nr_level {
            w.put_u32(13, v);
        }
        if let Some(v) = &self.notch_hz {
            w.put_i64_array(14, v);
        }
        if let Some(v) = self.squelch_pct {
            w.put_u32(16, v);
        }
        if let Some(v) = self.spectrum_center_hz {
            w.put_u64(15, v);
        }
    }

    pub(crate) fn read(r: &MapReader) -> Result<Self> {
        let mode = match r.opt_u8(3, "mode")? {
            None => None,
            Some(raw) => Some(Mode::from_u8(raw).ok_or(crate::VarpError::OutOfRange {
                field: "mode",
                value: i64::from(raw),
            })?),
        };
        Ok(Self {
            rx_freq_hz: r.opt_u64(1, "rx_freq_hz")?,
            tx_freq_hz: r.opt_u64(2, "tx_freq_hz")?,
            mode,
            filter_bw_hz: r.opt_u32(4, "filter_bw_hz")?,
            agc: r.opt_u8(5, "agc")?.map(AgcMode::from_u8),
            rit_hz: r.opt_i64(6, "rit_hz")?.map(|v| v as i32),
            xit_hz: r.opt_i64(7, "xit_hz")?.map(|v| v as i32),
            power_w: r.opt_u32(8, "power_w")?,
            split: r.opt_bool(9, "split")?,
            att_db: r.opt_u32(10, "att_db")?,
            preamp: r.opt_bool(11, "preamp")?,
            spectrum_center_hz: r.opt_u64(15, "spectrum_center_hz")?,
            nb_level: r.opt_u32(12, "nb_level")?,
            nr_level: r.opt_u32(13, "nr_level")?,
            notch_hz: r.opt_i64_array(14, "notch_hz")?,
            squelch_pct: r.opt_u32(16, "squelch_pct")?,
        })
    }

    /// Apply the present fields of `other` on top of `self`.
    pub fn merge_from(&mut self, other: &RigSet) {
        macro_rules! set {
            ($($field:ident),* $(,)?) => {
                $(if let Some(v) = other.$field { self.$field = Some(v); })*
            };
        }
        set!(
            rx_freq_hz,
            tx_freq_hz,
            mode,
            filter_bw_hz,
            agc,
            rit_hz,
            xit_hz,
            power_w,
            split,
            att_db,
            preamp,
            nb_level,
            nr_level,
            squelch_pct
        );
        if let Some(v) = &other.notch_hz {
            self.notch_hz = Some(v.clone());
        }
    }
}

/// `RIG_STATE` (0x0203, server → client) — the authoritative snapshot.
///
/// The server always answers with what it *actually applied*, which may differ
/// from what was asked for. That difference is the whole point: the client
/// never has to guess whether a band-plan rule or a power ceiling clamped it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigState {
    /// What the radio is actually set to.
    pub settings: RigSet,
    /// S-meter reading in dBm at the antenna terminals.
    pub s_meter_dbm: i32,
    /// Signal-to-noise ratio ×10 in the current passband.
    pub snr_db_x10: i32,
    /// Why part of the request was refused or clamped, if it was.
    pub rejection: Option<String>,
    /// F2 layer critical frequency over the operator, hertz.
    pub fo_f2_hz: u32,
    /// Highest usable frequency for a 1500 km path, hertz.
    pub muf_1500_hz: u32,
}

impl RigState {
    pub(crate) fn to_map(&self) -> Value {
        let mut w = MapWriter::with_capacity(18);
        self.settings.write_into(&mut w);
        w.put_i64(100, i64::from(self.s_meter_dbm));
        w.put_i64(101, i64::from(self.snr_db_x10));
        w.put_optional_text(102, self.rejection.as_deref());
        w.put_u32(103, self.fo_f2_hz);
        w.put_u32(104, self.muf_1500_hz);
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            settings: RigSet::read(r)?,
            s_meter_dbm: r.req_i64(100, "s_meter_dbm")? as i32,
            snr_db_x10: r.req_i64(101, "snr_db_x10")? as i32,
            rejection: r.opt_text(102, "rejection")?,
            fo_f2_hz: r.opt_u32(103, "fo_f2_hz")?.unwrap_or(0),
            muf_1500_hz: r.opt_u32(104, "muf_1500_hz")?.unwrap_or(0),
        })
    }
}

/// Where a PTT press came from. Reported so the server can apply the right
/// timing rules (a data-mode burst is not the same as a held microphone).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum PttSource {
    /// Voice.
    #[default]
    Mic = 0,
    /// Morse key.
    Cw = 1,
    /// Data mode (FT8, RTTY, APRS).
    Data = 2,
    /// Antenna tuner carrier.
    Tune = 3,
}

impl PttSource {
    pub const fn from_u8(value: u8) -> PttSource {
        match value {
            1 => PttSource::Cw,
            2 => PttSource::Data,
            3 => PttSource::Tune,
            _ => PttSource::Mic,
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// `PTT` (0x0204, client → server).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ptt {
    /// `true` on key-down.
    pub on: bool,
    /// What pressed it.
    pub source: PttSource,
}

impl Ptt {
    pub(crate) fn to_map(self) -> Value {
        let mut w = MapWriter::with_capacity(2);
        w.put_bool(1, self.on);
        w.put_u64(2, u64::from(self.source.as_u8()));
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            on: r.req_bool(1, "on")?,
            source: PttSource::from_u8(r.req_u64(2, "source")? as u8),
        })
    }
}

/// `BAND_JOIN` (0x0206) and `BAND_LEAVE` (0x0207).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandJoin {
    /// Band identifier: `40m`, `20m`, `2m`, …
    pub band: String,
}

impl BandJoin {
    pub(crate) fn to_map(&self) -> Value {
        let mut w = MapWriter::with_capacity(1);
        w.put_text(1, &self.band);
        w.build()
    }

    pub(crate) fn from_map(r: &MapReader) -> Result<Self> {
        Ok(Self {
            band: r.req_text(1, "band")?,
        })
    }
}

/// `BAND_LEAVE` (0x0207) — same payload as [`BandJoin`].
pub type BandLeave = BandJoin;
