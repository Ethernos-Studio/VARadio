//! DSP primitives for the VARadio simulation.
//!
//! Everything runs at **16 kHz**, which is the one number that makes M1
//! tractable:
//!
//! * SSB voice occupies 300–2700 Hz, so 16 kHz is 5× oversampled for the audio
//!   that actually matters.
//! * A complex baseband at 16 kHz represents ±8 kHz, far more than the widest
//!   M1 filter needs, so a station 10 kHz away is simply outside the window —
//!   which is the physically correct answer anyway.
//! * The client's `AudioContext` can be created at 16 kHz, so there is no
//!   resampling anywhere in the M1 path.
//!
//! Wideband FM will need 48 kHz; that lands with M3.
//!
//! No external dependencies, no allocation in the audio path (buffers are sized
//! at construction), and every stage is a plain `&[T] -> &mut [T]` loop so the
//! borrow checker — not a comment — proves the real-time constraint.

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod agc;
pub mod filter;
pub mod noise;
pub mod oscillator;
pub mod ssb;
pub mod util;

pub use agc::{Agc, AgcSpeed};
pub use filter::{Biquad, Delay, Fir};
pub use noise::Rng;
pub use oscillator::ComplexOsc;
pub use ssb::{AnalyticSignal, SsbDemodulator, SsbModulator};

/// Sample rate used by every M1 audio path.
pub const SAMPLE_RATE: u32 = 16_000;

/// Samples in one 20 ms frame.
pub const BLOCK: usize = 320;

/// The widest voice passband the simulation produces, in hertz.
pub const MAX_VOICE_HZ: f32 = 3000.0;

/// A complex sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Complex {
    /// In-phase component.
    pub re: f32,
    /// Quadrature component.
    pub im: f32,
}

impl Complex {
    /// The origin.
    pub const ZERO: Complex = Complex { re: 0.0, im: 0.0 };

    /// Build from parts.
    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    /// Squared magnitude (avoids a square root).
    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    /// Magnitude.
    pub fn norm(self) -> f32 {
        self.norm_sqr().sqrt()
    }

    /// Scale by a real gain.
    pub fn scale(self, gain: f32) -> Complex {
        Complex {
            re: self.re * gain,
            im: self.im * gain,
        }
    }

    /// Complex conjugate.
    pub fn conj(self) -> Complex {
        Complex {
            re: self.re,
            im: -self.im,
        }
    }

    /// Power in dB relative to full scale, flooring at `floor_db`.
    pub fn power_db(self, floor_db: f32) -> f32 {
        let p = self.norm_sqr();
        if p <= 0.0 {
            floor_db
        } else {
            (10.0 * p.log10()).max(floor_db)
        }
    }
}

impl std::ops::Mul for Complex {
    type Output = Complex;
    fn mul(self, rhs: Complex) -> Complex {
        Complex {
            re: self.re * rhs.re - self.im * rhs.im,
            im: self.re * rhs.im + self.im * rhs.re,
        }
    }
}

impl std::ops::AddAssign for Complex {
    fn add_assign(&mut self, rhs: Complex) {
        self.re += rhs.re;
        self.im += rhs.im;
    }
}

impl std::ops::Add for Complex {
    type Output = Complex;
    fn add(self, rhs: Complex) -> Complex {
        Complex {
            re: self.re + rhs.re,
            im: self.im + rhs.im,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complex_arithmetic() {
        let a = Complex::new(3.0, 4.0);
        let b = Complex::new(1.0, -2.0);
        let p = a * b;
        assert_eq!(
            p,
            Complex::new(3.0 * 1.0 - 4.0 * -2.0, 3.0 * -2.0 + 4.0 * 1.0)
        );
        assert!((a.norm() - 5.0).abs() < 1e-6);
        assert_eq!(a.conj(), Complex::new(3.0, -4.0));
    }

    #[test]
    fn block_matches_the_declared_frame() {
        assert_eq!(BLOCK, (SAMPLE_RATE as usize) / 50, "20 ms at 16 kHz");
    }
}
