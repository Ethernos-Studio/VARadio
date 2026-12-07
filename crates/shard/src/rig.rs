//! The radio state machine.
//!
//! Kept separate from the audio path so the rules that decide *what a
//! transmission is* (frequency, sideband, power, filter) can be unit tested
//! without running a single sample through a filter.

use dsp::AgcSpeed;
use varp::{AgcMode, Mode, RigSet};

/// AGC setting as the operator sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgcSetting {
    /// Fixed gain.
    Off,
    /// Fast release.
    Fast,
    /// Slow release.
    #[default]
    Slow,
}

impl AgcSetting {
    /// The DSP speed this maps to.
    pub fn speed(self) -> AgcSpeed {
        match self {
            AgcSetting::Fast => AgcSpeed::Fast,
            AgcSetting::Off | AgcSetting::Slow => AgcSpeed::Slow,
        }
    }

    /// Whether the AGC actually runs.
    pub fn enabled(self) -> bool {
        !matches!(self, AgcSetting::Off)
    }
}

impl From<AgcMode> for AgcSetting {
    fn from(value: AgcMode) -> Self {
        match value {
            AgcMode::Off => AgcSetting::Off,
            AgcMode::Fast => AgcSetting::Fast,
            AgcMode::Slow => AgcSetting::Slow,
        }
    }
}

/// Lowest frequency the simulation will accept, in hertz.
pub const MIN_FREQ_HZ: u64 = 1_800_000;
/// Highest frequency the simulation will accept, in hertz.
pub const MAX_FREQ_HZ: u64 = 1_300_000_000;
/// Largest transmitter the server will permit, in watts.
pub const MAX_POWER_W: u32 = 1500;

/// Everything that defines one operator's radio.
#[derive(Debug, Clone, PartialEq)]
pub struct Rig {
    /// Receive frequency, excluding RIT.
    pub rx_freq_hz: u64,
    /// Transmit frequency when split, otherwise unused.
    pub tx_freq_hz: u64,
    /// Emission mode.
    pub mode: Mode,
    /// IF bandwidth in hertz.
    pub filter_bw_hz: u32,
    /// AGC setting.
    pub agc: AgcSetting,
    /// Receiver incremental tuning.
    pub rit_hz: i32,
    /// Transmitter incremental tuning.
    pub xit_hz: i32,
    /// Transmitter power in watts.
    pub power_w: u32,
    /// Whether transmit uses [`Rig::tx_freq_hz`].
    pub split: bool,
    /// Front-end attenuator, dB.
    pub att_db: u32,
    /// Front-end preamplifier.
    pub preamp: bool,
    /// Centre of the band scope in hertz, or zero to follow the VFO.
    pub spectrum_center_hz: u64,
    /// Squelch threshold, 0–100.
    pub squelch_pct: u32,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            rx_freq_hz: 7_030_000,
            tx_freq_hz: 7_030_000,
            mode: Mode::Lsb,
            filter_bw_hz: 2400,
            agc: AgcSetting::Slow,
            rit_hz: 0,
            xit_hz: 0,
            power_w: 100,
            split: false,
            att_db: 0,
            preamp: false,
            spectrum_center_hz: 0,
            squelch_pct: 0,
        }
    }
}

/// What happened when a [`RigSet`] was applied.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Applied {
    /// Anything the rig refused or clamped, in the operator's language.
    pub rejection: Option<String>,
    /// Whether the mode changed (the demodulator must be rebuilt).
    pub mode_changed: bool,
    /// Whether the bandwidth changed.
    pub bandwidth_changed: bool,
}

impl Rig {
    /// The frequency the receiver is actually listening on, RIT included.
    pub fn receive_frequency_hz(&self) -> u64 {
        clamp_freq(self.rx_freq_hz as i64 + i64::from(self.rit_hz))
    }

    /// The frequency the transmitter is actually on, XIT included.
    pub fn transmit_frequency_hz(&self) -> u64 {
        let base = if self.split {
            self.tx_freq_hz
        } else {
            self.rx_freq_hz
        };
        clamp_freq(base as i64 + i64::from(self.xit_hz))
    }

    /// Whether this rig is configured for a mode the simulation can emit.
    pub fn can_transmit(&self) -> bool {
        self.mode.is_implemented()
    }

    /// Apply a partial update, clamping anything out of range.
    ///
    /// The returned [`Applied`] carries the reason for every clamp, because a
    /// client that silently gets a different frequency than it asked for is a
    /// client that cannot be debugged.
    pub fn apply(&mut self, set: &RigSet) -> Applied {
        let mut applied = Applied::default();
        let mut notes: Vec<String> = Vec::new();

        if let Some(freq) = set.rx_freq_hz {
            let clamped = clamp_freq(freq as i64);
            if clamped != freq {
                notes.push(format!(
                    "rx_freq_hz {freq} outside {}–{} Hz",
                    MIN_FREQ_HZ, MAX_FREQ_HZ
                ));
            }
            self.rx_freq_hz = clamped;
            if !self.split {
                self.tx_freq_hz = clamped;
            }
        }

        if let Some(freq) = set.tx_freq_hz {
            let clamped = clamp_freq(freq as i64);
            if clamped != freq {
                notes.push(format!("tx_freq_hz {freq} out of range"));
            }
            self.tx_freq_hz = clamped;
        }

        if let Some(mode) = set.mode {
            if !mode.is_implemented() {
                notes.push(format!("{mode} is not implemented in M1 (SSB only)"));
            } else if mode != self.mode {
                self.mode = mode;
                applied.mode_changed = true;
            }
        }

        if let Some(bw) = set.filter_bw_hz {
            let clamped = bw.clamp(500, 3400);
            if clamped != bw {
                notes.push(format!("filter_bw_hz {bw} clamped to {clamped}"));
            }
            if clamped != self.filter_bw_hz {
                self.filter_bw_hz = clamped;
                applied.bandwidth_changed = true;
            }
        }

        if let Some(agc) = set.agc {
            self.agc = AgcSetting::from(agc);
        }

        if let Some(rit) = set.rit_hz {
            self.rit_hz = rit.clamp(-2000, 2000);
        }
        if let Some(xit) = set.xit_hz {
            self.xit_hz = xit.clamp(-2000, 2000);
        }
        if let Some(power) = set.power_w {
            let clamped = power.clamp(1, MAX_POWER_W);
            if clamped != power {
                notes.push(format!("power_w {power} clamped to {clamped}"));
            }
            self.power_w = clamped;
        }
        if let Some(split) = set.split {
            self.split = split;
        }
        if let Some(att) = set.att_db {
            self.att_db = att.min(24);
        }
        if let Some(preamp) = set.preamp {
            self.preamp = preamp;
        }
        if let Some(squelch) = set.squelch_pct {
            self.squelch_pct = squelch.min(100);
        }
        if let Some(center) = set.spectrum_center_hz {
            // Zero means "follow the VFO"; anything else is clamped like the
            // VFO itself, because the band scope cannot look outside the band.
            if center == 0 {
                self.spectrum_center_hz = 0;
            } else {
                let clamped = center.clamp(MIN_FREQ_HZ, MAX_FREQ_HZ);
                if clamped != center {
                    notes.push(format!(
                        "spectrum centre {center} Hz is outside {MIN_FREQ_HZ}–{MAX_FREQ_HZ} Hz, clamped to {clamped}"
                    ));
                }
                self.spectrum_center_hz = clamped;
            }
        }

        if !notes.is_empty() {
            applied.rejection = Some(notes.join("; "));
        }
        applied
    }

    /// Snapshot the rig as a [`RigSet`] (every field present).
    pub fn to_set(&self) -> RigSet {
        RigSet {
            rx_freq_hz: Some(self.rx_freq_hz),
            tx_freq_hz: Some(self.tx_freq_hz),
            mode: Some(self.mode),
            filter_bw_hz: Some(self.filter_bw_hz),
            agc: Some(match self.agc {
                AgcSetting::Off => AgcMode::Off,
                AgcSetting::Fast => AgcMode::Fast,
                AgcSetting::Slow => AgcMode::Slow,
            }),
            rit_hz: Some(self.rit_hz),
            xit_hz: Some(self.xit_hz),
            power_w: Some(self.power_w),
            split: Some(self.split),
            att_db: Some(self.att_db),
            preamp: Some(self.preamp),
            spectrum_center_hz: Some(self.spectrum_center_hz),
            nb_level: Some(0),
            nr_level: Some(0),
            notch_hz: Some(Vec::new()),
            squelch_pct: Some(self.squelch_pct),
        }
    }
}

fn clamp_freq(value: i64) -> u64 {
    value.clamp(MIN_FREQ_HZ as i64, MAX_FREQ_HZ as i64) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_rig_is_on_forty_metres_lsb() {
        let rig = Rig::default();
        assert_eq!(rig.receive_frequency_hz(), 7_030_000);
        assert_eq!(rig.mode, Mode::Lsb);
        assert!(rig.can_transmit());
    }

    #[test]
    fn applying_a_partial_update_leaves_the_rest_alone() {
        let mut rig = Rig::default();
        let applied = rig.apply(&RigSet {
            rx_freq_hz: Some(14_250_000),
            ..RigSet::default()
        });
        assert!(applied.rejection.is_none());
        assert_eq!(rig.rx_freq_hz, 14_250_000);
        assert_eq!(rig.mode, Mode::Lsb, "mode must not change");
        assert_eq!(rig.power_w, 100, "power must not change");
    }

    #[test]
    fn rit_moves_the_receiver_but_not_the_transmitter() {
        let mut rig = Rig::default();
        rig.apply(&RigSet {
            rit_hz: Some(-300),
            ..RigSet::default()
        });
        assert_eq!(rig.receive_frequency_hz(), 7_029_700);
        assert_eq!(rig.transmit_frequency_hz(), 7_030_000);
    }

    #[test]
    fn split_moves_the_transmitter_but_not_the_receiver() {
        let mut rig = Rig::default();
        rig.apply(&RigSet {
            split: Some(true),
            tx_freq_hz: Some(7_040_000),
            ..RigSet::default()
        });
        assert_eq!(rig.receive_frequency_hz(), 7_030_000);
        assert_eq!(rig.transmit_frequency_hz(), 7_040_000);
    }

    #[test]
    fn out_of_range_requests_are_clamped_with_a_reason() {
        let mut rig = Rig::default();
        let applied = rig.apply(&RigSet {
            rx_freq_hz: Some(1),
            power_w: Some(99_999),
            filter_bw_hz: Some(20),
            ..RigSet::default()
        });
        assert_eq!(rig.rx_freq_hz, MIN_FREQ_HZ);
        assert_eq!(rig.power_w, MAX_POWER_W);
        assert_eq!(rig.filter_bw_hz, 500);
        let why = applied.rejection.expect("a clamp must be explained");
        assert!(why.contains("rx_freq_hz"), "{why}");
        assert!(why.contains("power_w"), "{why}");
        assert!(why.contains("filter_bw_hz"), "{why}");
    }

    #[test]
    fn an_unimplemented_mode_is_refused_rather_than_faked() {
        let mut rig = Rig::default();
        let applied = rig.apply(&RigSet {
            mode: Some(Mode::Fm),
            ..RigSet::default()
        });
        assert_eq!(rig.mode, Mode::Lsb, "must stay on the working mode");
        assert!(applied.rejection.unwrap().contains("FM"));
    }

    #[test]
    fn switching_sideband_is_reported_so_the_modulator_can_be_rebuilt() {
        let mut rig = Rig::default();
        assert_eq!(rig.mode, Mode::Lsb);
        let applied = rig.apply(&RigSet {
            mode: Some(Mode::Usb),
            ..RigSet::default()
        });
        assert!(applied.mode_changed);
        assert_eq!(rig.mode, Mode::Usb);

        // Asking for the mode it already has is not a change.
        let again = rig.apply(&RigSet {
            mode: Some(Mode::Usb),
            ..RigSet::default()
        });
        assert!(!again.mode_changed);
    }

    #[test]
    fn round_trip_through_the_wire_type() {
        let mut rig = Rig::default();
        rig.apply(&RigSet {
            rx_freq_hz: Some(21_300_000),
            mode: Some(Mode::Usb),
            filter_bw_hz: Some(1800),
            power_w: Some(50),
            ..RigSet::default()
        });
        let set = rig.to_set();
        assert_eq!(set.rx_freq_hz, Some(21_300_000));
        assert_eq!(set.mode, Some(Mode::Usb));
        assert_eq!(set.power_w, Some(50));
    }
}
