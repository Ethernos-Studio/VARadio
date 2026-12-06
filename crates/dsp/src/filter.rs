//! Filters: a linear-phase FIR and a cookbook biquad.
//!
//! The receiver's channel filter is an FIR because SSB needs a *linear phase*
//! passband — an IIR with a warped group delay makes voice sound hollow and
//! smears the edge of a CW note. The audio band-shaping after demodulation is a
//! pair of biquads, where phase does not matter and CPU does.

use std::f32::consts::PI;

/// A direct-form FIR with a circular history buffer.
///
/// `taps[0]` multiplies the newest input sample. Build one from a
/// chronologically ordered design with [`Fir::from_chronological`].
#[derive(Debug, Clone)]
pub struct Fir {
    taps: Vec<f32>,
    history: Vec<f32>,
    pos: usize,
}

impl Fir {
    /// Build from taps ordered newest-first.
    pub fn new(taps: Vec<f32>) -> Self {
        let len = taps.len().max(1);
        Self {
            taps,
            history: vec![0.0; len],
            pos: 0,
        }
    }

    /// Build from a design whose first entry is the oldest coefficient.
    pub fn from_chronological(taps: &[f32]) -> Self {
        let mut reversed: Vec<f32> = taps.to_vec();
        reversed.reverse();
        Self::new(reversed)
    }

    /// Number of taps (the filter order plus one).
    pub fn len(&self) -> usize {
        self.taps.len()
    }

    /// Whether the filter has no taps — never true after construction.
    pub fn is_empty(&self) -> bool {
        self.taps.is_empty()
    }

    /// Clear the history.
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.pos = 0;
    }

    /// Push one sample, return one sample.
    pub fn process(&mut self, sample: f32) -> f32 {
        self.history[self.pos] = sample;
        let n = self.history.len();
        let mut acc = 0.0f32;
        let mut idx = self.pos;
        for k in 0..n {
            acc += self.taps[k] * self.history[idx];
            idx = if idx == 0 { n - 1 } else { idx - 1 };
        }
        self.pos = if self.pos + 1 == n { 0 } else { self.pos + 1 };
        acc
    }

    /// Filter a block in place, sample by sample.
    pub fn process_block(&mut self, block: &mut [f32]) {
        for sample in block.iter_mut() {
            *sample = self.process(*sample);
        }
    }
}

/// A fixed integer delay, used to time-align the two arms of an analytic signal.
#[derive(Debug, Clone)]
pub struct Delay {
    buffer: Vec<f32>,
    pos: usize,
}

impl Delay {
    /// Create a delay of `samples`. Zero is allowed and is a pass-through.
    pub fn new(samples: usize) -> Self {
        Self {
            buffer: vec![0.0; samples],
            pos: 0,
        }
    }

    /// Clear the buffer.
    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.pos = 0;
    }

    /// Push one sample, return the one from `samples` ago.
    pub fn process(&mut self, sample: f32) -> f32 {
        if self.buffer.is_empty() {
            return sample;
        }
        let out = self.buffer[self.pos];
        self.buffer[self.pos] = sample;
        self.pos = if self.pos + 1 == self.buffer.len() {
            0
        } else {
            self.pos + 1
        };
        out
    }

    /// Length of the delay in samples.
    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    /// Whether this delay is a pass-through.
    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }
}

/// A second-order IIR section, RBJ cookbook coefficients, transposed direct
/// form II.
#[derive(Debug, Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    /// A pass-through section.
    pub fn identity() -> Self {
        Self {
            b0: 1.0,
            ..Self::default()
        }
    }

    /// Second-order lowpass.
    pub fn lowpass(cutoff_hz: f32, q: f32, sample_rate: f32) -> Self {
        let (w0, cos_w0, alpha) = prewarp(cutoff_hz, q, sample_rate);
        let _ = w0;
        let a0 = 1.0 + alpha;
        let b1 = 1.0 - cos_w0;
        let b0 = b1 * 0.5;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b0 / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Second-order highpass.
    pub fn highpass(cutoff_hz: f32, q: f32, sample_rate: f32) -> Self {
        let (_, cos_w0, alpha) = prewarp(cutoff_hz, q, sample_rate);
        let a0 = 1.0 + alpha;
        let b0 = (1.0 + cos_w0) * 0.5;
        Self {
            b0: b0 / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: b0 / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Constant skirt-gain bandpass.
    pub fn bandpass(center_hz: f32, q: f32, sample_rate: f32) -> Self {
        let (_, cos_w0, alpha) = prewarp(center_hz, q, sample_rate);
        let a0 = 1.0 + alpha;
        Self {
            b0: alpha / a0,
            b1: 0.0,
            b2: -alpha / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Clear the state.
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// Push one sample, return one sample.
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

fn prewarp(cutoff_hz: f32, q: f32, sample_rate: f32) -> (f32, f32, f32) {
    let w0 = 2.0 * PI * (cutoff_hz / sample_rate).clamp(1e-6, 0.499);
    let cos_w0 = w0.cos();
    let alpha = w0.sin() / (2.0 * q.max(0.05));
    (w0, cos_w0, alpha)
}

/// Blackman window of `n` points.
pub fn blackman(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let x = 2.0 * PI * i as f32 / (n.max(2) - 1) as f32;
            0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()
        })
        .collect()
}

/// Windowed-sinc lowpass, returned in chronological order and normalised to
/// unity gain at DC.
pub fn design_lowpass(cutoff_hz: f32, sample_rate: f32, taps: usize) -> Vec<f32> {
    let n = taps.max(3);
    let m = (n - 1) as f32;
    let fc = (cutoff_hz / sample_rate).clamp(1e-4, 0.49);
    let window = blackman(n);
    let mut h = vec![0.0f32; n];
    for (i, item) in h.iter_mut().enumerate() {
        let k = i as f32 - m / 2.0;
        let sinc = if k.abs() < 1e-9 {
            2.0 * fc
        } else {
            (2.0 * PI * fc * k).sin() / (PI * k)
        };
        *item = sinc * window[i];
    }
    let sum: f32 = h.iter().sum();
    if sum.abs() > 1e-12 {
        for v in &mut h {
            *v /= sum;
        }
    }
    h
}

/// Odd-length Hilbert transformer, returned in chronological order.
///
/// The response is `−j` for positive frequencies, so `x + j·H(x)` is the
/// analytic signal of `x`: a complex signal containing only the positive
/// half of the spectrum. That is exactly what an SSB modulator needs.
pub fn design_hilbert(taps: usize) -> Vec<f32> {
    let n = if taps % 2 == 0 { taps + 1 } else { taps };
    let n = n.max(5);
    let centre = (n - 1) / 2;
    let window = blackman(n);
    let mut h = vec![0.0f32; n];
    for (i, item) in h.iter_mut().enumerate() {
        let k = i as i32 - centre as i32;
        if k == 0 || k % 2 == 0 {
            continue;
        }
        *item = (2.0 / (PI * k as f32)) * window[i];
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowpass_has_unity_dc_gain_and_is_symmetric() {
        let h = design_lowpass(2700.0, 16_000.0, 129);
        let sum: f32 = h.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4, "DC gain {sum}");
        for i in 0..h.len() / 2 {
            let a = h[i];
            let b = h[h.len() - 1 - i];
            assert!((a - b).abs() < 1e-6, "linear phase requires symmetry");
        }
    }

    #[test]
    fn lowpass_passes_inside_and_stops_outside() {
        let mut f = Fir::from_chronological(&design_lowpass(2700.0, 16_000.0, 129));

        let inside = tone_power(&mut f, 1000.0);
        let outside = tone_power(&mut f, 6500.0);
        assert!(inside > 0.4, "1 kHz must pass, got {inside}");
        assert!(outside < 0.01, "6.5 kHz must be stopped, got {outside}");
    }

    #[test]
    fn delay_holds_samples_for_the_requested_time() {
        let mut d = Delay::new(3);
        let out: Vec<f32> = [1.0, 2.0, 3.0, 4.0, 5.0]
            .iter()
            .map(|x| d.process(*x))
            .collect();
        assert_eq!(out, vec![0.0, 0.0, 0.0, 1.0, 2.0]);
    }

    #[test]
    fn biquad_lowpass_rolls_off() {
        // `biquad_tone` returns 0.5·|H|² for a unit sine, so unity gain reads
        // as 0.5.
        let mut lp = Biquad::lowpass(1000.0, 0.707, 16_000.0);
        let inside = biquad_tone(&mut lp, 200.0);
        let mut lp = Biquad::lowpass(1000.0, 0.707, 16_000.0);
        let outside = biquad_tone(&mut lp, 4000.0);
        assert!((inside - 0.5).abs() < 0.05, "passband gain {inside}");
        assert!(outside < 0.05, "stopband gain {outside}");
    }

    fn tone_power(filter: &mut Fir, hz: f32) -> f32 {
        let mut phase = 0.0f32;
        let step = 2.0 * PI * hz / 16_000.0;
        let mut sum = 0.0f64;
        let n = 8000;
        for i in 0..n {
            let y = filter.process(phase.sin());
            phase += step;
            if phase > 2.0 * PI {
                phase -= 2.0 * PI;
            }
            if i > 1000 {
                sum += f64::from(y * y);
            }
        }
        (sum / (n - 1000) as f64) as f32
    }

    fn biquad_tone(filter: &mut Biquad, hz: f32) -> f32 {
        let mut phase = 0.0f32;
        let step = 2.0 * PI * hz / 16_000.0;
        let mut sum = 0.0f64;
        let n = 8000;
        for i in 0..n {
            let y = filter.process(phase.sin());
            phase += step;
            if phase > 2.0 * PI {
                phase -= 2.0 * PI;
            }
            if i > 1000 {
                sum += f64::from(y * y);
            }
        }
        // A unit-amplitude sine has mean square 0.5, so this reads as
        // `0.5 · |H(f)|²`.
        (sum / (n - 1000) as f64) as f32
    }
}
