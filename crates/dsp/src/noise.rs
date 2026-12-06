//! Deterministic pseudo-random numbers and Gaussian noise.
//!
//! Determinism is a feature, not a convenience: the simulation has to be
//! replayable from an event log, so the noise in a session must depend on the
//! session seed and nothing else.

use crate::Complex;

/// SplitMix64 — small, fast, and good enough for noise that a human ear will
/// judge by its spectrum, not by its cryptographic strength.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
    spare: Option<f32>,
}

impl Rng {
    /// Seed the generator.
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9E37_79B9_7F4A_7C15,
            spare: None,
        }
    }

    /// Next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    pub fn uniform(&mut self) -> f32 {
        // 24 bits is exactly the f32 mantissa; more would be rounded away.
        ((self.next_u64() >> 40) as f32) / 16_777_216.0
    }

    /// Uniform in `[-1, 1)`.
    pub fn uniform_signed(&mut self) -> f32 {
        self.uniform() * 2.0 - 1.0
    }

    /// Standard normal, via the polar Box–Muller transform.
    pub fn gaussian(&mut self) -> f32 {
        if let Some(value) = self.spare.take() {
            return value;
        }
        loop {
            let u = self.uniform_signed();
            let v = self.uniform_signed();
            let s = u * u + v * v;
            if s > 0.0 && s < 1.0 {
                let factor = (-2.0 * s.ln() / s).sqrt();
                self.spare = Some(v * factor);
                return u * factor;
            }
        }
    }

    /// Complex Gaussian with unit mean power (each arm has variance ½).
    pub fn complex_gaussian(&mut self) -> Complex {
        Complex::new(
            self.gaussian() * 0.707_106_77,
            self.gaussian() * 0.707_106_77,
        )
    }
}

/// Add white Gaussian noise of the given complex amplitude to a block.
///
/// `amplitude` is the RMS magnitude of the added complex noise, so the noise
/// power is `amplitude²`.
pub fn add_awgn(block: &mut [Complex], amplitude: f32, rng: &mut Rng) {
    if amplitude <= 0.0 {
        return;
    }
    for sample in block.iter_mut() {
        let noise = rng.complex_gaussian();
        sample.re += noise.re * amplitude;
        sample.im += noise.im * amplitude;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_deterministic_for_a_given_seed() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        for _ in 0..1000 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn different_seeds_diverge() {
        let mut a = Rng::new(1);
        let mut b = Rng::new(2);
        assert_ne!(a.next_u64(), b.next_u64());
    }

    #[test]
    fn uniform_covers_the_unit_interval() {
        let mut rng = Rng::new(42);
        let mut min = f32::MAX;
        let mut max = f32::MIN;
        let mut sum = 0.0f64;
        let n = 100_000;
        for _ in 0..n {
            let v = rng.uniform();
            assert!((0.0..1.0).contains(&v));
            min = min.min(v);
            max = max.max(v);
            sum += f64::from(v);
        }
        assert!(min < 0.01 && max > 0.99);
        assert!((sum / n as f64 - 0.5).abs() < 0.01);
    }

    #[test]
    fn gaussian_has_unit_variance() {
        let mut rng = Rng::new(99);
        let n = 200_000;
        let mut sum = 0.0f64;
        let mut sum_sq = 0.0f64;
        for _ in 0..n {
            let v = f64::from(rng.gaussian());
            sum += v;
            sum_sq += v * v;
        }
        let mean = sum / n as f64;
        let variance = sum_sq / n as f64 - mean * mean;
        assert!(mean.abs() < 0.01, "mean {mean}");
        assert!((variance - 1.0).abs() < 0.02, "variance {variance}");
    }

    #[test]
    fn complex_noise_has_unit_mean_power() {
        let mut rng = Rng::new(5);
        let n = 100_000;
        let mut power = 0.0f64;
        for _ in 0..n {
            power += f64::from(rng.complex_gaussian().norm_sqr());
        }
        let mean = power / n as f64;
        assert!((mean - 1.0).abs() < 0.02, "mean power {mean}");
    }

    #[test]
    fn awgn_of_zero_amplitude_is_a_no_op() {
        let mut rng = Rng::new(1);
        let mut block = vec![Complex::new(0.5, -0.25); 16];
        add_awgn(&mut block, 0.0, &mut rng);
        assert!(block.iter().all(|c| c.re == 0.5 && c.im == -0.25));
    }
}
