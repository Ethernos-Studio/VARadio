//! Why a band works at one hour and not another.
//!
//! M1 had a single number for the ionosphere: twenty decibels of "skywave
//! excess", applied to every path at every frequency at every hour. That makes
//! the radio a toy — the operator can pick any band and reach anyone, so the
//! one decision amateur radio actually turns on, *which band, now*, does not
//! exist.
//!
//! This is a deliberately small model of the F and D layers. It is not a
//! ray-tracer and does not pretend to be: there is no geomagnetic field, no
//! sporadic E, no spread F, no solar rotation. What it does capture is the set
//! of behaviours an operator is taught:
//!
//! * the F layer's critical frequency rises with the sun and falls at night;
//! * the highest usable frequency rises with path length, because a longer hop
//!   strikes the layer at a shallower angle;
//! * long paths need more than one hop, and each hop costs;
//! * the D layer absorbs low frequencies, hard, and only in daylight —
//!   in proportion to one over frequency squared;
//! * a path whose frequency exceeds the maximum usable frequency is not weak,
//!   it is *absent*.
//!
//! Everything here is a function of UTC and the path's midpoint, so the same
//! two stations hear each other differently at noon and at midnight, and a
//! station in daylight hears a different band than one in the dark.

/// Height of the reflecting layer, kilometres.
pub const LAYER_HEIGHT_KM: f32 = 300.0;

/// Longest single hop the layer supports, kilometres.
///
/// Beyond this the ray would have to leave at an angle below the horizon; real
/// multi-hop paths are limited by this and so is the model.
pub const MAX_HOP_KM: f32 = 3_500.0;

/// Loss per reflection, decibels.
pub const HOP_LOSS_DB: f32 = 3.0;

/// Shortest distance at which the layer can return a signal at all.
///
/// Closer than this the required takeoff angle is steeper than the layer can
/// refract, which is what puts a skip zone around a station.
pub const MIN_SKIP_KM: f32 = 250.0;

/// The state of the ionosphere at one moment.
#[derive(Debug, Clone, Copy)]
pub struct Ionosphere {
    /// Solar flux index: 70 quiet, 150 average, 250 very active.
    pub sfi: f32,
    /// UTC hour, 0–24.
    pub utc_hour: f32,
}

impl Default for Ionosphere {
    fn default() -> Self {
        Self {
            sfi: 150.0,
            utc_hour: 12.0,
        }
    }
}

/// What the layer does to one path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Path {
    /// Number of ionospheric hops.
    pub hops: u8,
    /// Highest frequency the path supports, hertz.
    pub muf_hz: f32,
    /// Absorption in the D layer, decibels.
    pub absorption_db: f32,
    /// Whether the path exists.
    pub open: bool,
}

impl Ionosphere {
    /// Cosine of the solar zenith angle: 1 overhead, 0 at the terminator,
    /// negative in darkness.
    ///
    /// Declination is fixed at zero, so this is an equinox sun. That is one
    /// approximation too many to hide, so it is stated here: the model has
    /// seasons of a sort only through the solar flux.
    pub fn sun_cos(&self, lat_deg: f32, lon_deg: f32) -> f32 {
        let local_hour = (self.utc_hour + lon_deg / 15.0).rem_euclid(24.0);
        let hour_angle = (local_hour - 12.0) * 15.0_f32.to_radians();
        (lat_deg.to_radians().cos() * hour_angle.cos()).clamp(-1.0, 1.0)
    }

    /// Critical frequency of the F2 layer, hertz.
    ///
    /// Roughly 11 MHz at noon under an average sun, a little under half of that
    pub fn fo_f2_hz(&self, lat_deg: f32, lon_deg: f32) -> f32 {
        let noon_mhz = 0.834 * (self.sfi + 20.0).max(0.0).sqrt();
        // Not a tenth: the F layer thins at night but it does not vanish, and
        // forty metres being the classic night band is a consequence of that.
        let night_mhz = 0.45 * noon_mhz;
        let sun = self.sun_cos(lat_deg, lon_deg).max(0.0).sqrt();
        (night_mhz + (noon_mhz - night_mhz) * sun) * 1.0e6
    }

    /// How much the maximum usable frequency exceeds the critical frequency.
    ///
    /// The secant law says a longer hop strikes the layer more obliquely and
    /// can therefore use a higher frequency. Flat-earth geometry gives
    /// `sqrt(1 + (d/2h)^2)`, which overshoots badly beyond a couple of thousand
    /// kilometres because the earth curves away under the ray; this smooth fit
    /// stays within about ten percent of a spherical calculation over the hop
    /// lengths that matter.
    pub fn muf_factor(distance_km: f32) -> f32 {
        let d = distance_km.clamp(0.0, MAX_HOP_KM) / 1_000.0;
        1.0 + 0.75 * d.sqrt()
    }

    /// Evaluate the layer for one path.
    ///
    /// `distance_km` is the great-circle path, `frequency_hz` the carrier, and
    /// the coordinates are the path midpoint — the ionosphere that matters is
    /// the one halfway along, not the one over either station.
    pub fn evaluate(
        &self,
        distance_km: f32,
        frequency_hz: f32,
        mid_lat: f32,
        mid_lon: f32,
    ) -> Path {
        let hops = (distance_km / MAX_HOP_KM).ceil().max(1.0) as u8;
        let hop_km = distance_km / f32::from(hops);
        let sun = self.sun_cos(mid_lat, mid_lon);

        let fo_f2 = self.fo_f2_hz(mid_lat, mid_lon);
        let muf = fo_f2 * Self::muf_factor(hop_km);

        // Absorption belongs to the D layer, which is sunlight, not a layer
        // that survives the night. It goes as the inverse square of frequency,
        // which is why eighty metres disappears at noon while twenty does not.
        let absorption_db = if sun > 0.02 && distance_km > MIN_SKIP_KM {
            let freq_mhz = (frequency_hz / 1.0e6).max(0.5);
            let noon_vertical_db = 380.0 / (freq_mhz * freq_mhz);
            let obliquity = sun.powf(0.7);
            let path = (distance_km / 1_000.0).sqrt().max(0.25);
            noon_vertical_db * obliquity * path
        } else {
            0.0
        };

        // Too short for the layer to bend, or too high a frequency for it to
        // bend at all. Either way there is no skywave, and no amount of power
        // will produce one.
        let open = distance_km >= MIN_SKIP_KM && frequency_hz <= muf;

        Path {
            hops,
            muf_hz: muf,
            absorption_db,
            open,
        }
    }

    /// Total loss the layer adds to a path, decibels.
    ///
    /// A closed path is not "lossy", it is absent: reporting a huge number
    /// keeps the arithmetic honest while making the outcome unmistakable.
    pub fn skywave_loss_db(&self, distance_km: f32, frequency_hz: f32, lat: f32, lon: f32) -> f32 {
        let path = self.evaluate(distance_km, frequency_hz, lat, lon);
        if !path.open {
            return 200.0;
        }
        f32::from(path.hops) * HOP_LOSS_DB + path.absorption_db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn midday() -> Ionosphere {
        Ionosphere {
            sfi: 150.0,
            utc_hour: 12.0,
        }
    }

    fn midnight() -> Ionosphere {
        Ionosphere {
            sfi: 150.0,
            utc_hour: 0.0,
        }
    }

    #[test]
    fn the_critical_frequency_falls_at_night() {
        let day = midday().fo_f2_hz(0.0, 0.0);
        let night = midnight().fo_f2_hz(0.0, 0.0);
        assert!(day > 9.0e6, "noon foF2 was {day}");
        assert!(
            night < 0.55 * day,
            "night foF2 was {night} against {day} at noon"
        );
    }

    #[test]
    fn the_highest_usable_frequency_rises_with_distance() {
        // This is the whole reason a low band is a short-range band.
        let near = Ionosphere::muf_factor(500.0);
        let far = Ionosphere::muf_factor(3_000.0);
        assert!(far > near * 1.4, "{near} then {far}");
    }

    #[test]
    fn eighty_metres_is_absorbed_at_noon_and_not_at_night() {
        let day = midday().skywave_loss_db(800.0, 3.5e6, 45.0, 0.0);
        let night = midnight().skywave_loss_db(800.0, 3.5e6, 45.0, 0.0);
        assert!(
            day > night + 15.0,
            "noon {day} dB against midnight {night} dB"
        );
    }

    #[test]
    fn twenty_metres_survives_noon() {
        let day = midday().skywave_loss_db(2_000.0, 14.0e6, 45.0, 0.0);
        assert!(day < 20.0, "20 m at noon cost {day} dB");
    }

    #[test]
    fn twenty_metres_closes_at_night_over_a_thousand_kilometres() {
        // foF2 falls, the MUF falls with it, and the band simply stops working.
        let path = midnight().evaluate(1_500.0, 14.0e6, 45.0, 0.0);
        assert!(!path.open, "MUF was {} Hz", path.muf_hz);
        assert_eq!(
            midnight().skywave_loss_db(1_500.0, 14.0e6, 45.0, 0.0),
            200.0
        );
    }

    #[test]
    fn forty_metres_works_on_both_sides_of_the_clock() {
        for when in [midday(), midnight()] {
            let path = when.evaluate(1_200.0, 7.0e6, 45.0, 0.0);
            assert!(path.open, "40 m closed, MUF {} Hz", path.muf_hz);
        }
    }

    #[test]
    fn there_is_a_skip_zone() {
        let path = midday().evaluate(100.0, 7.0e6, 45.0, 0.0);
        assert!(!path.open, "a path inside the skip zone was reported open");
    }

    #[test]
    fn a_long_path_costs_more_than_one_hop() {
        let path = midday().evaluate(6_000.0, 14.0e6, 45.0, 0.0);
        assert_eq!(path.hops, 2);
    }

    #[test]
    fn the_sun_is_overhead_at_local_noon_and_below_the_horizon_at_midnight() {
        assert!((midday().sun_cos(0.0, 0.0) - 1.0).abs() < 0.01);
        assert!(midnight().sun_cos(0.0, 0.0) < -0.9);
    }
}
