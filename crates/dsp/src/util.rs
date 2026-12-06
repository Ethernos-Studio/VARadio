//! Decibel and power conversions.

/// Convert a linear power ratio to decibels.
pub fn linear_to_db(ratio: f32) -> f32 {
    if ratio <= 0.0 {
        -300.0
    } else {
        10.0 * ratio.log10()
    }
}

/// Convert decibels to a linear power ratio.
pub fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 10.0)
}

/// Watts to dBm (dB relative to one milliwatt).
pub fn watts_to_dbm(watts: f32) -> f32 {
    if watts <= 0.0 {
        -300.0
    } else {
        10.0 * watts.log10() + 30.0
    }
}

/// dBm to watts.
pub fn dbm_to_watts(dbm: f32) -> f32 {
    10f32.powf((dbm - 30.0) / 10.0)
}

/// Convert a peak voltage amplitude into dBm, through a 50 Ω reference.
///
/// This is the bridge between the normalised `[-1, 1]` samples the modulator
/// produces and the `S9 = −73 dBm` world the receiver lives in.
pub fn amplitude_to_dbm(amplitude: f32, reference_amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        return -300.0;
    }
    20.0 * (amplitude / reference_amplitude).log10()
}

/// Map a dBm level onto the IARU S-meter scale.
///
/// One S unit is 6 dB, and S9 sits at `s9_dbm` (−73 dBm on HF, −93 dBm on
/// VHF/UHF). The result is expressed in "S units", so S9+20 dB is `11.0`.
pub fn dbm_to_s_units(dbm: f32, s9_dbm: f32) -> f32 {
    9.0 + (dbm - s9_dbm) / 6.0
}

/// Render an S-meter reading the way a rig displays it.
pub fn format_s_meter(s_units: f32) -> String {
    if !s_units.is_finite() {
        return "S0".to_string();
    }
    if s_units <= 1.0 {
        return "S1".to_string();
    }
    if s_units < 9.0 {
        return format!("S{}", s_units.floor() as i32);
    }
    let over = (s_units - 9.0) * 6.0;
    if over < 1.0 {
        "S9".to_string()
    } else {
        format!("S9+{over:.0}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watts_and_dbm_roundtrip() {
        for watts in [0.005f32, 1.0, 5.0, 100.0, 1500.0] {
            let dbm = watts_to_dbm(watts);
            assert!((dbm_to_watts(dbm) - watts).abs() < watts * 1e-4);
        }
        assert!((watts_to_dbm(100.0) - 50.0).abs() < 1e-4, "100 W is 50 dBm");
        assert!((watts_to_dbm(1.0) - 30.0).abs() < 1e-4);
    }

    #[test]
    fn s9_is_minus_73_dbm() {
        assert!((dbm_to_s_units(-73.0, -73.0) - 9.0).abs() < 1e-6);
        assert!((dbm_to_s_units(-79.0, -73.0) - 8.0).abs() < 1e-6);
        assert_eq!(format_s_meter(9.0), "S9");
        assert_eq!(format_s_meter(8.99), "S8");
        // S9 + 20 dB is 3.33 S units above S9.
        assert_eq!(format_s_meter(9.0 + 20.0 / 6.0), "S9+20");
    }

    #[test]
    fn zero_power_is_not_a_division_by_zero() {
        assert!(watts_to_dbm(0.0) < -299.0);
        assert!(linear_to_db(0.0) < -299.0);
    }
}
