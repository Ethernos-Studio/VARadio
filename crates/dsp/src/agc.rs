//! Automatic gain control.
//!
//! Real AGC is why a strong signal *buries* a weak one: the receiver turns its
//! gain down to fit the loud one into the passband, and the weak one goes with
//! it. Simulating that faithfully is most of what makes HF listening feel real.

/// Time constants for the envelope follower.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgcSpeed {
    /// 5 ms attack, 1.5 s release — the usual SSB setting.
    Slow,
    /// 2 ms attack, 120 ms release — CW, or fast QSB.
    Fast,
}

impl AgcSpeed {
    /// Attack and release times in seconds.
    pub const fn times(self) -> (f32, f32) {
        match self {
            AgcSpeed::Slow => (0.005, 1.5),
            AgcSpeed::Fast => (0.002, 0.12),
        }
    }
}

/// A smooth gain controller with attack/release asymmetry.
#[derive(Debug, Clone)]
pub struct Agc {
    attack: f32,
    release: f32,
    envelope: f32,
    gain: f32,
    target: f32,
    max_gain: f32,
    min_gain: f32,
    enabled: bool,
}

impl Agc {
    /// Create an AGC at `sample_rate`.
    pub fn new(speed: AgcSpeed, sample_rate: f32) -> Self {
        let (attack_s, release_s) = speed.times();
        let max_gain = 1.0;
        Self {
            attack: smoothing(attack_s, sample_rate),
            release: smoothing(release_s, sample_rate),
            envelope: 0.0,
            // A receiver's gain lives in the IF strip, not in the AGC: the AGC
            // only ever takes gain *away*. Letting it amplify as well would
            // mean the noise floor on a quiet band gets dragged up to the same
            // level as a signal, which is exactly the hiss nobody wants.
            gain: max_gain,
            target: 0.30,
            max_gain,
            // A station in your own city can be a hundred decibels over the
            // noise floor, so attenuation has to go deep.
            min_gain: 1.0e-5,
            enabled: true,
        }
    }

    /// Turn the AGC off, leaving unity gain.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.gain = 1.0;
        }
    }

    /// Whether the AGC is running.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Current gain in decibels (positive means the AGC is adding gain).
    pub fn gain_db(&self) -> f32 {
        20.0 * self.gain.max(1e-6).log10()
    }

    /// Clear the envelope so a new transmission starts from maximum gain.
    pub fn reset(&mut self) {
        self.envelope = 0.0;
        self.gain = self.max_gain;
    }

    /// Process one sample.
    pub fn process(&mut self, sample: f32) -> f32 {
        if !self.enabled {
            return sample.clamp(-1.0, 1.0);
        }

        let magnitude = sample.abs();
        let env_coeff = if magnitude > self.envelope {
            self.attack
        } else {
            self.release
        };
        self.envelope = env_coeff * self.envelope + (1.0 - env_coeff) * magnitude;

        let wanted = (self.target / self.envelope.max(1e-6)).clamp(self.min_gain, self.max_gain);
        let gain_coeff = if wanted < self.gain {
            // A large overload is corrected immediately. The attack time is
            // there to make gain changes inaudible, but it also means that a
            // signal arriving 40 dB too loud spends the whole attack window
            // hard against the output limit — which is a click, and the one
            // thing an AGC exists to prevent. Anything more than 12 dB down is
            // applied at once instead.
            if wanted < self.gain * 0.25 {
                0.0
            } else {
                self.attack
            }
        } else {
            self.release
        };
        self.gain = gain_coeff * self.gain + (1.0 - gain_coeff) * wanted;

        (sample * self.gain).clamp(-1.0, 1.0)
    }

    /// Process a block in place.
    pub fn process_block(&mut self, block: &mut [f32]) {
        for sample in block.iter_mut() {
            *sample = self.process(*sample);
        }
    }
}

/// One-pole smoothing coefficient for a time constant in seconds.
fn smoothing(seconds: f32, sample_rate: f32) -> f32 {
    if seconds <= 0.0 {
        return 0.0;
    }
    (-1.0f32 / (seconds * sample_rate)).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_signal_is_left_at_unity() {
        // The AGC only ever attenuates: all the gain lives in the IF strip, so
        // a signal below the target passes through untouched. An AGC that also
        // amplified would drag the noise floor up to the target and every quiet
        // band would hiss at full volume.
        let mut agc = Agc::new(AgcSpeed::Fast, 16_000.0);
        let mut peak = 0.0f32;
        let mut phase = 0.0f32;
        for _ in 0..32_000 {
            phase += 2.0 * std::f32::consts::PI * 1000.0 / 16_000.0;
            let y = agc.process(0.01 * phase.sin());
            peak = peak.max(y.abs());
        }
        assert!(
            (peak - 0.01).abs() < 0.002,
            "quiet signal was changed, peak {peak}"
        );
        assert!(agc.gain_db().abs() < 0.5, "gain {} dB", agc.gain_db());
    }

    #[test]
    fn loud_signal_is_turned_down() {
        let mut agc = Agc::new(AgcSpeed::Fast, 16_000.0);
        for _ in 0..32_000 {
            agc.process(0.9);
        }
        assert!(agc.gain_db() < 0.0, "gain {} dB", agc.gain_db());
    }

    #[test]
    fn disabled_agc_does_not_change_level() {
        let mut agc = Agc::new(AgcSpeed::Slow, 16_000.0);
        agc.set_enabled(false);
        for _ in 0..1000 {
            let y = agc.process(0.25);
            assert!((y - 0.25).abs() < 1e-6);
        }
    }

    #[test]
    fn output_is_always_within_full_scale() {
        let mut agc = Agc::new(AgcSpeed::Slow, 16_000.0);
        for i in 0..10_000 {
            let x = if i % 2000 < 1000 { 50.0 } else { 0.0001 };
            let y = agc.process(x);
            assert!(y.abs() <= 1.0);
        }
    }
}
