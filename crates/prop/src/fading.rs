//! QSB: why a signal is never the same strength twice.
//!
//! Ionospheric propagation is not one ray but several. Two paths of slightly
//! different length arrive at the receiver together and add — sometimes
//! constructively, sometimes not — and as the layer drifts the difference
//! changes. What an operator hears is a signal that wanders up and down by five
//! to fifteen decibels with a period of a few seconds, and occasionally drops
//! into the noise entirely.
//!
//! Without it a simulated signal is a constant, and a constant is the one thing
//! a real signal never is. An operator who has never had to wait out a fade has
//! not practised.
//!
//! The model is deliberately stateless and deterministic: a sum of slow
//! sinusoids whose phases come from the pair of stations. Every path fades
//! differently, every path fades the same way each time it is evaluated, and
//! nothing has to be remembered between ticks.

use std::f64::consts::TAU;

/// Components of the fade, as periods in seconds.
///
/// Incommensurate on purpose: with a common period the sum would repeat, and a
/// signal that repeats is a signal with a pattern, which is not what multipath
/// does.
const PERIODS_S: [f64; 3] = [7.3, 12.9, 23.1];

/// Amplitude of each component, decibels.
///
/// They add to 9.5 dB, so the deepest fade the model can produce is about
/// nineteen decibels peak to peak — which is a real fade, not a catastrophe.
const AMPS_DB: [f32; 3] = [4.5, 3.0, 2.0];

/// Fading in decibels for one path at one moment.
///
/// `seed` identifies the pair of stations, so two listeners on the same
/// transmitter hear it fade independently, which is exactly what happens.
pub fn qsb_db(seed: u64, seconds: f64) -> f32 {
    let mut total = 0.0f32;
    for (index, (&period, &amp)) in PERIODS_S.iter().zip(AMPS_DB.iter()).enumerate() {
        let phase = phase_of(seed, index);
        total += amp * (TAU * seconds / period + phase).sin() as f32;
    }
    total
}

/// A phase in `0..2π` derived from the seed and a component index.
fn phase_of(seed: u64, index: usize) -> f64 {
    let mut state = seed ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    // SplitMix64: one round is plenty to decorrelate neighbouring seeds.
    state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z as f64 / u64::MAX as f64) * TAU
}

/// Combine two station ids into one seed, so a path fades as a pair.
pub fn pair_seed(a: u64, b: u64) -> u64 {
    // Order independent: A hearing B and B hearing A are the same path.
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    low.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ high.rotate_left(29)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fade_averages_out_over_time() {
        // A fade that did not average to zero would just be a loss.
        let samples: Vec<f32> = (0..6_000).map(|i| qsb_db(7, i as f64 * 0.05)).collect();
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        assert!(mean.abs() < 0.5, "mean fade {mean} dB");
    }

    #[test]
    fn the_fade_is_deep_enough_to_matter() {
        let samples: Vec<f32> = (0..6_000).map(|i| qsb_db(7, i as f64 * 0.05)).collect();
        let peak = samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 7.0, "deepest fade was only {peak} dB");
        assert!(peak < 11.0, "fade of {peak} dB is more than multipath does");
    }

    #[test]
    fn the_fade_is_slow() {
        // Between consecutive 20 ms ticks the level must not jump: a jump is a
        // click, and QSB is a wander. A tenth of a decibel per tick is one part
        // in a hundred of amplitude, which no ear resolves.
        let mut worst = 0.0f32;
        for i in 0..20_000 {
            let a = qsb_db(11, i as f64 * 0.02);
            let b = qsb_db(11, (i + 1) as f64 * 0.02);
            worst = worst.max((b - a).abs());
        }
        assert!(worst < 0.15, "step of {worst} dB between ticks");
    }

    #[test]
    fn two_paths_fade_independently() {
        let a = qsb_db(pair_seed(1, 2), 31.0);
        let b = qsb_db(pair_seed(1, 3), 31.0);
        assert!((a - b).abs() > 0.5, "both paths were at {a} dB");
    }

    #[test]
    fn a_path_fades_the_same_way_from_either_end() {
        assert_eq!(pair_seed(4, 9), pair_seed(9, 4));
    }
}
