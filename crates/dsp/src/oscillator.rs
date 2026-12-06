//! A numerically controlled complex oscillator.
//!
//! Used to shift a transmitter's complex envelope to where each individual
//! listener is tuned. One oscillator per (transmitter, listener) pair, stepped
//! once per sample.

use std::f32::consts::PI;

use crate::Complex;

/// Renormalise the rotation unit vector this often, so f32 drift over a long
/// transmission cannot slowly change the effective frequency.
const RENORMALISE_EVERY: u32 = 1024;

/// Complex exponential generator.
#[derive(Debug, Clone, Copy)]
pub struct ComplexOsc {
    re: f32,
    im: f32,
    step_re: f32,
    step_im: f32,
    count: u32,
}

impl ComplexOsc {
    /// Create an oscillator at `freq_hz`, starting at phase zero.
    pub fn new(freq_hz: f32, sample_rate: f32) -> Self {
        let mut osc = Self {
            re: 1.0,
            im: 0.0,
            step_re: 1.0,
            step_im: 0.0,
            count: 0,
        };
        osc.set_frequency(freq_hz, sample_rate);
        osc
    }

    /// Retune without disturbing the current phase.
    pub fn set_frequency(&mut self, freq_hz: f32, sample_rate: f32) {
        let omega = 2.0 * PI * freq_hz / sample_rate;
        self.step_re = omega.cos();
        self.step_im = omega.sin();
    }

    /// Return the current phase and advance by one sample.
    pub fn next_sample(&mut self) -> Complex {
        let current = Complex::new(self.re, self.im);

        let re = self.re * self.step_re - self.im * self.step_im;
        let im = self.re * self.step_im + self.im * self.step_re;
        self.re = re;
        self.im = im;

        self.count += 1;
        if self.count >= RENORMALISE_EVERY {
            self.count = 0;
            let magnitude = (self.re * self.re + self.im * self.im).sqrt();
            if magnitude > 1e-6 {
                self.re /= magnitude;
                self.im /= magnitude;
            }
        }
        current
    }

    /// Reset to phase zero.
    pub fn reset(&mut self) {
        self.re = 1.0;
        self.im = 0.0;
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_phase_zero() {
        let mut osc = ComplexOsc::new(1000.0, 16_000.0);
        assert_eq!(osc.next_sample(), Complex::new(1.0, 0.0));
    }

    #[test]
    fn completes_a_cycle_in_the_right_number_of_samples() {
        // 1000 Hz at 16 kHz is exactly 16 samples per cycle.
        let mut osc = ComplexOsc::new(1000.0, 16_000.0);
        let mut solution = Vec::new();
        for _ in 0..16 {
            solution.push(osc.next_sample());
        }
        // Sample 16 is one full turn later: back to phase zero.
        let after = Complex::new(osc.re, osc.im);
        assert!((after.re - 1.0).abs() < 1e-3, "re {}", after.re);
        assert!(after.im.abs() < 1e-3, "im {}", after.im);
        // And the first quarter turn points at +j.
        assert!((solution[4].re).abs() < 1e-3);
        assert!((solution[4].im - 1.0).abs() < 1e-3);
    }

    #[test]
    fn magnitude_stays_one_over_a_long_run() {
        let mut osc = ComplexOsc::new(1234.5, 16_000.0);
        let mut worst = 0.0f32;
        for _ in 0..200_000 {
            let c = osc.next_sample();
            worst = worst.max((c.norm() - 1.0).abs());
        }
        assert!(worst < 1e-4, "drifted by {worst}");
    }

    #[test]
    fn negative_frequency_turns_the_other_way() {
        let mut osc = ComplexOsc::new(-1000.0, 16_000.0);
        let first = osc.next_sample();
        let second = osc.next_sample();
        assert!(first.im.abs() < 1e-6);
        assert!(second.im < 0.0, "negative frequency must rotate clockwise");
    }
}
