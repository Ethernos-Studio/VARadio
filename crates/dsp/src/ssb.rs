//! Single-sideband modulation and demodulation.
//!
//! # The model
//!
//! A transmitter holds a complex envelope `m(t)` — the analytic signal of the
//! microphone audio, conjugated for the lower sideband. A listener tuned
//! `δ = f_tx − f_rx` away sees that envelope shifted:
//!
//! ```text
//! y(t) = Σ  gₜₓ · mₜₓ(t) · e^{j2πδt}  +  n(t)
//! ```
//!
//! Everything else follows. Filter `y` to the IF width, take the real part
//! (what a product detector does), and you have audio. No special cases, no
//! "if the frequencies match" branch — the only thing that decides whether two
//! stations hear each other is whether they land in the same passband.

use crate::filter::{Biquad, Delay, Fir, design_lowpass};
use crate::{Complex, MAX_VOICE_HZ, SAMPLE_RATE};

/// Taps in the Hilbert transformer.
///
/// 201 taps at 16 kHz puts the low-frequency limit of the 90° network near
/// 300 Hz, which is exactly where the voice band starts. Fewer taps and the
/// bottom of the passband is phase-distorted; more and the cost is wasted.
const HILBERT_TAPS: usize = 201;

/// Taps in the receiver's channel filter.
const CHANNEL_TAPS: usize = 129;

/// Turns a real audio signal into its analytic form.
#[derive(Debug, Clone)]
pub struct AnalyticSignal {
    hilbert: Fir,
    delay: Delay,
}

impl AnalyticSignal {
    /// Build the transformer.
    pub fn new() -> Self {
        Self {
            // The kernel is antisymmetric, so it must go in *delay order* —
            // `from_chronological` would reverse it and silently negate the
            // whole transform, turning USB into LSB.
            hilbert: Fir::new(crate::filter::design_hilbert(HILBERT_TAPS)),
            delay: Delay::new(HILBERT_TAPS / 2),
        }
    }

    /// Clear the internal state.
    pub fn reset(&mut self) {
        self.hilbert.reset();
        self.delay.reset();
    }

    /// One sample in, one analytic sample out.
    pub fn process(&mut self, sample: f32) -> Complex {
        let imaginary = self.hilbert.process(sample);
        let real = self.delay.process(sample);
        Complex::new(real, imaginary)
    }
}

impl Default for AnalyticSignal {
    fn default() -> Self {
        Self::new()
    }
}

/// SSB modulator: microphone audio to complex envelope.
///
/// The voice band is shaped **here**, in the transmitter, not in the receiver.
/// That is what a real rig does — the microphone amplifier is where the
/// 300 Hz…3 kHz bandpass lives — and it matters for more than bookkeeping: a
/// biquad high-pass in the receive path has several milliseconds of group delay
/// around its corner, which spreads the voice band in time. A pure tone cannot
/// hear that; speech turns hollow.
#[derive(Debug, Clone)]
pub struct SsbModulator {
    analytic: AnalyticSignal,
    highpass: Biquad,
    lowpass: Biquad,
    upper: bool,
}

impl SsbModulator {
    /// Create for the upper or lower sideband.
    pub fn new(upper: bool) -> Self {
        Self {
            analytic: AnalyticSignal::new(),
            highpass: Biquad::highpass(300.0, 0.707, SAMPLE_RATE as f32),
            lowpass: Biquad::lowpass(2900.0, 0.707, SAMPLE_RATE as f32),
            upper,
        }
    }

    /// Select the sideband.
    pub fn set_upper(&mut self, upper: bool) {
        self.upper = upper;
    }

    /// Whether this modulator is producing the upper sideband.
    pub fn is_upper(&self) -> bool {
        self.upper
    }

    /// Clear the filter state at the start of a transmission.
    pub fn reset(&mut self) {
        self.analytic.reset();
        self.highpass.reset();
        self.lowpass.reset();
    }

    /// Modulate a block.
    ///
    /// `input` and `output` must be the same length. The output is a unit-ish
    /// envelope; the transmitter's power is applied later, where propagation
    /// gain belongs.
    pub fn process(&mut self, input: &[f32], output: &mut [Complex]) {
        for (sample, out) in input.iter().zip(output.iter_mut()) {
            let shaped = self.lowpass.process(self.highpass.process(*sample));
            let analytic = self.analytic.process(shaped);
            *out = if self.upper {
                analytic
            } else {
                analytic.conj()
            };
        }
    }
}

/// SSB demodulator: complex envelope to audio.
///
/// The receiver does exactly one thing to the signal: a linear-phase channel
/// filter, then the real part — which is what a product detector does. No audio
/// band-shaping, because that belongs upstream in the transmitter.
#[derive(Debug, Clone)]
pub struct SsbDemodulator {
    channel_i: Fir,
    channel_q: Fir,
    bandwidth_hz: u32,
    /// AC coupling state.
    ///
    /// No audio amplifier passes DC. Without this a CW carrier tuned exactly on
    /// frequency is heard as a constant offset rather than the silence an
    /// operator expects at zero beat, and any residual offset in the mixer
    /// would ride along with the speech.
    dc_prev: f32,
    dc_state: f32,
}

/// Widest IF bandwidth the demodulator can be asked for.
pub const MAX_BANDWIDTH_HZ: u32 = 3400;

impl SsbDemodulator {
    /// Build for an IF bandwidth in hertz.
    pub fn new(bandwidth_hz: u32) -> Self {
        let mut this = Self {
            channel_i: Fir::new(vec![0.0]),
            channel_q: Fir::new(vec![0.0]),
            dc_prev: 0.0,
            dc_state: 0.0,
            bandwidth_hz: 0,
        };
        this.set_bandwidth(bandwidth_hz);
        this
    }

    /// Current IF bandwidth.
    pub fn bandwidth_hz(&self) -> u32 {
        self.bandwidth_hz
    }

    /// Retune the channel filter.
    ///
    /// A linear-phase FIR: constant group delay across the whole voice band, so
    /// the waveform that was transmitted is the waveform that comes out. The
    /// only shaping is the bandwidth, which is the operator's choice and should
    /// be the only thing between them and the signal.
    pub fn set_bandwidth(&mut self, bandwidth_hz: u32) {
        let bandwidth = bandwidth_hz.clamp(500, MAX_BANDWIDTH_HZ);
        if bandwidth == self.bandwidth_hz {
            return;
        }
        self.bandwidth_hz = bandwidth;

        let cutoff = (300.0 + bandwidth as f32).min(MAX_VOICE_HZ + 200.0);
        let taps = design_lowpass(cutoff, SAMPLE_RATE as f32, CHANNEL_TAPS);
        // Symmetric, so delay order equals chronological order.
        self.channel_i = Fir::new(taps.clone());
        self.channel_q = Fir::new(taps);
    }

    /// Clear state.
    pub fn reset(&mut self) {
        self.channel_i.reset();
        self.channel_q.reset();
        self.dc_prev = 0.0;
        self.dc_state = 0.0;
    }

    /// Demodulate a block.
    ///
    /// Returns the mean power in the IF passband, in linear units relative to
    /// full scale. The receiver turns that into dBm for the S-meter; it is the
    /// same number the operator sees and the same number the coach compares
    /// against a reported RST.
    pub fn process(&mut self, input: &[Complex], output: &mut [f32]) -> f32 {
        let mut power = 0.0f32;
        for (sample, out) in input.iter().zip(output.iter_mut()) {
            let i = self.channel_i.process(sample.re);
            let q = self.channel_q.process(sample.im);
            power += i * i + q * q;
            // A product detector: the real part of the filtered envelope.
            // A product detector, then the audio stage's coupling capacitor.
            let r = 0.992_14_f32;
            self.dc_state = i - self.dc_prev + r * self.dc_state;
            self.dc_prev = i;
            *out = self.dc_state;
        }
        if input.is_empty() {
            0.0
        } else {
            power / input.len() as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oscillator::ComplexOsc;
    use std::f32::consts::PI;

    fn tone(hz: f32, n: usize, amplitude: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amplitude * (2.0 * PI * hz * i as f32 / SAMPLE_RATE as f32).sin())
            .collect()
    }

    fn estimate_hz(samples: &[f32]) -> f32 {
        let mut crossings = 0;
        let mut previous = samples[0];
        for &sample in &samples[1..] {
            if (previous < 0.0 && sample >= 0.0) || (previous >= 0.0 && sample < 0.0) {
                crossings += 1;
            }
            previous = sample;
        }
        let seconds = samples.len() as f32 / SAMPLE_RATE as f32;
        crossings as f32 / (2.0 * seconds)
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn analytic_signal_keeps_only_positive_frequencies() {
        let mut analytic = AnalyticSignal::new();
        let input = tone(1000.0, 4000, 1.0);
        let mut output = vec![Complex::ZERO; input.len()];
        for (n, sample) in input.iter().enumerate() {
            output[n] = analytic.process(*sample);
        }

        // Past the filter warm-up the magnitude of a pure tone must be constant…
        let tail = &output[1000..];
        let mean = tail.iter().map(|c| c.norm()).sum::<f32>() / tail.len() as f32;
        let worst = tail
            .iter()
            .map(|c| (c.norm() - mean).abs())
            .fold(0.0f32, f32::max);
        assert!(mean > 0.9 && mean < 1.1, "analytic magnitude {mean}");
        assert!(worst < 0.08, "analytic magnitude ripple {worst}");

        // …and the phase must rotate anticlockwise (positive frequency).
        let mut previous = tail[0];
        let mut positive_turns = 0;
        for sample in &tail[1..] {
            let cross = previous.re * sample.im - previous.im * sample.re;
            if cross > 0.0 {
                positive_turns += 1;
            }
            previous = *sample;
        }
        assert!(
            positive_turns > tail.len() * 9 / 10,
            "phase turned the wrong way: {positive_turns}/{}",
            tail.len()
        );
    }

    #[test]
    fn ssb_loopback_preserves_the_tone() {
        let audio = tone(1000.0, 8000, 0.5);
        let mut modulator = SsbModulator::new(true);
        let mut envelope = vec![Complex::ZERO; audio.len()];
        modulator.process(&audio, &mut envelope);

        let mut demodulator = SsbDemodulator::new(2400);
        let mut received = vec![0.0f32; audio.len()];
        demodulator.process(&envelope, &mut received);

        let tail = &received[1500..];
        let measured = estimate_hz(tail);
        assert!(
            (measured - 1000.0).abs() < 40.0,
            "expected 1 kHz, measured {measured}"
        );

        let input_rms = rms(&audio[1500..]);
        let output_rms = rms(tail);
        let ratio_db = 20.0 * (output_rms / input_rms).log10();
        assert!(ratio_db.abs() < 3.0, "loopback gain {ratio_db:.1} dB");
    }

    #[test]
    fn both_sidebands_round_trip_identically() {
        let audio = tone(700.0, 6000, 0.4);
        for upper in [true, false] {
            let mut modulator = SsbModulator::new(upper);
            let mut envelope = vec![Complex::ZERO; audio.len()];
            modulator.process(&audio, &mut envelope);

            let mut demodulator = SsbDemodulator::new(2400);
            let mut received = vec![0.0f32; audio.len()];
            demodulator.process(&envelope, &mut received);

            let measured = estimate_hz(&received[1500..]);
            assert!(
                (measured - 700.0).abs() < 40.0,
                "sideband upper={upper} measured {measured}"
            );
        }
    }

    #[test]
    fn an_off_frequency_receiver_hears_a_shifted_tone() {
        // A station 1 kHz away is not silent — that is the point. It sounds
        // 1 kHz high, which is exactly what an off-tune SSB signal does.
        let audio = tone(1000.0, 8000, 0.5);
        let mut modulator = SsbModulator::new(true);
        let mut envelope = vec![Complex::ZERO; audio.len()];
        modulator.process(&audio, &mut envelope);

        let mut osc = ComplexOsc::new(1000.0, SAMPLE_RATE as f32);
        for sample in envelope.iter_mut() {
            *sample = *sample * osc.next_sample();
        }

        let mut demodulator = SsbDemodulator::new(2400);
        let mut received = vec![0.0f32; audio.len()];
        demodulator.process(&envelope, &mut received);

        let measured = estimate_hz(&received[1500..]);
        assert!(
            (measured - 2000.0).abs() < 60.0,
            "expected 2 kHz, measured {measured}"
        );
    }

    #[test]
    fn a_far_off_frequency_station_is_rejected() {
        let audio = tone(1000.0, 8000, 0.5);
        let mut modulator = SsbModulator::new(true);
        let mut envelope = vec![Complex::ZERO; audio.len()];
        modulator.process(&audio, &mut envelope);

        // 6.5 kHz away: outside the 2.7 kHz channel filter.
        let mut osc = ComplexOsc::new(6500.0, SAMPLE_RATE as f32);
        for sample in envelope.iter_mut() {
            *sample = *sample * osc.next_sample();
        }

        let mut demodulator = SsbDemodulator::new(2400);
        let mut received = vec![0.0f32; audio.len()];
        demodulator.process(&envelope, &mut received);

        let rms_out = rms(&received[1500..]);
        assert!(rms_out < 0.02, "a 6.5 kHz offset leaked through: {rms_out}");
    }

    #[test]
    fn channel_bandwidth_changes_the_passband() {
        let mut demodulator = SsbDemodulator::new(2400);
        assert_eq!(demodulator.bandwidth_hz(), 2400);
        demodulator.set_bandwidth(500);
        assert_eq!(demodulator.bandwidth_hz(), 500);
        // Below the floor it clamps rather than building a degenerate filter.
        demodulator.set_bandwidth(10);
        assert_eq!(demodulator.bandwidth_hz(), 500);
        demodulator.set_bandwidth(99_999);
        assert_eq!(demodulator.bandwidth_hz(), MAX_BANDWIDTH_HZ);
    }

    #[test]
    fn in_band_power_tracks_the_signal() {
        let mut modulator = SsbModulator::new(true);
        let audio = tone(1000.0, 4000, 0.5);
        let mut envelope = vec![Complex::ZERO; audio.len()];
        modulator.process(&audio, &mut envelope);

        let mut demodulator = SsbDemodulator::new(2400);
        let mut out = vec![0.0f32; audio.len()];
        let power = demodulator.process(&envelope, &mut out);

        // A 0.5-amplitude sine is 0.125 W of real signal power, but an
        // analytic signal carries the *same* waveform in both arms, so the
        // complex power is twice the real power: ≈0.25.
        assert!(
            power > 0.18 && power < 0.32,
            "in-band complex power {power}"
        );
    }
}
