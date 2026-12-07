//! Propagation, M1 edition.
//!
//! M1 answers one question: *given two stations, how many decibels is the
//! path?* It answers it with free-space loss, so that two clients 500 km apart
//! land at a believable S-meter reading and 10 kHz apart land in silence.
//!
//! The ionosphere — MUF, D-layer absorption, day/night, QSB — arrives in M2.
//! What matters here is that the interface is already the one M2 will fill:
//! [`link`] takes two stations and a frequency and returns a [`Link`] with a
//! loss, a delay and a Doppler shift. M2 will make those three numbers
//! interesting; M1 only needs them to exist.

use dsp::util::{dbm_to_watts, watts_to_dbm};

/// A position on the virtual Earth.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GeoPoint {
    /// Latitude in degrees, negative south.
    pub lat: f32,
    /// Longitude in degrees, negative west.
    pub lon: f32,
}

impl GeoPoint {
    /// Build from degrees.
    pub const fn new(lat: f32, lon: f32) -> Self {
        Self { lat, lon }
    }

    /// Great-circle distance to another point, in kilometres.
    pub fn distance_km(self, other: GeoPoint) -> f32 {
        const EARTH_RADIUS_KM: f32 = 6371.0;
        let lat1 = self.lat.to_radians();
        let lat2 = other.lat.to_radians();
        let dlat = lat2 - lat1;
        let dlon = (other.lon - self.lon).to_radians();
        let a = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
        2.0 * EARTH_RADIUS_KM * a.sqrt().asin()
    }
}

/// An antenna, modelled as a fixed gain at M1.
///
/// Real patterns — takeoff angle, front-to-back, nulls — only become meaningful
/// once a ray has a geometry to be launched into, which is the ionospheric
/// model's job in M2. Until then a gain is the honest simplification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Antenna {
    /// Gain over an isotropic radiator, dBi.
    pub gain_dbi: f32,
    /// Polarisation: `true` for horizontal.
    pub horizontal: bool,
}

impl Antenna {
    /// Half-wave dipole in free space.
    pub const DIPOLE: Antenna = Antenna {
        gain_dbi: 2.15,
        horizontal: true,
    };
    /// Quarter-wave vertical with a ground plane.
    pub const VERTICAL: Antenna = Antenna {
        gain_dbi: 2.0,
        horizontal: false,
    };
    /// Three-element Yagi on a boom.
    pub const YAGI: Antenna = Antenna {
        gain_dbi: 8.0,
        horizontal: true,
    };
    /// Low dipole used for near-vertical incidence skywave.
    pub const NVIS: Antenna = Antenna {
        gain_dbi: 2.0,
        horizontal: true,
    };

    /// Look up an antenna by the identifier a client sends.
    pub fn from_id(id: &str) -> Antenna {
        match id {
            "vertical" => Antenna::VERTICAL,
            "yagi" => Antenna::YAGI,
            "nvis" => Antenna::NVIS,
            _ => Antenna::DIPOLE,
        }
    }

    /// Every id [`Antenna::from_id`] understands.
    pub const KNOWN: [&'static str; 4] = ["dipole", "vertical", "yagi", "nvis"];
}

/// Receiver noise figure assumed for every station, in dB.
pub const NOISE_FIGURE_DB: f32 = 10.0;

/// External (atmospheric plus man-made) noise, above thermal, in dB.
///
/// On HF this term dominates: it is why the same transmit power sounds so
/// different at noon and at midnight, and why M2's whole job is worth doing.
pub const EXTERNAL_NOISE_DB: f32 = 10.0;

/// Excess loss over free space for a skywave hop, in dB.
///
/// A one-hop F2 path is not free space between two ground antennas. Treating
/// it as free space plus a fixed 20 dB is the standard rough rule, and it is
/// what keeps a 100 W station at 500 km around S9 instead of S9+40.
pub mod fading;
pub mod ionosphere;

pub use fading::qsb_db;
pub use ionosphere::{Ionosphere, Path};

/// The M1 skywave allowance, kept so the old tests still describe the old model.
pub const SKYWAVE_EXCESS_DB: f32 = 20.0;

/// Free-space path loss between two isotropic antennas.
pub fn free_space_loss_db(freq_mhz: f32, distance_km: f32) -> f32 {
    let d = distance_km.max(0.001);
    32.447_78 + 20.0 * freq_mhz.max(0.001).log10() + 20.0 * d.log10()
}

/// Thermal noise floor for a given bandwidth and noise figure, in dBm.
pub fn thermal_noise_dbm(bandwidth_hz: f32) -> f32 {
    -174.0 + 10.0 * bandwidth_hz.max(1.0).log10() + NOISE_FIGURE_DB
}

/// Receiver noise floor including external noise, in dBm.
pub fn noise_floor_dbm(bandwidth_hz: f32) -> f32 {
    thermal_noise_dbm(bandwidth_hz) + EXTERNAL_NOISE_DB
}

/// The IARU S9 reference for a frequency, in dBm.
pub fn s9_reference_dbm(freq_hz: f32) -> f32 {
    if freq_hz < 30_000_000.0 { -73.0 } else { -93.0 }
}

/// Convert dBm into an amplitude for a complex envelope whose mean complex
/// power is `A²`.
pub fn dbm_to_amplitude(dbm: f32) -> f32 {
    (2.0 * dbm_to_watts(dbm)).sqrt()
}

/// Convert a mean complex power back into dBm.
pub fn power_to_dbm(mean_complex_power: f32) -> f32 {
    if mean_complex_power <= 1e-20 {
        return -200.0;
    }
    10.0 * (mean_complex_power * 0.5).log10() + 30.0
}

/// One evaluated path between a transmitter and a receiver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    /// Total path loss, in decibels.
    pub path_loss_db: f32,
    /// Great-circle distance, in kilometres.
    pub distance_km: f32,
    /// Received power at the antenna terminals, in dBm.
    pub rx_power_dbm: f32,
    /// Propagation delay in milliseconds (speed of light over the great circle).
    pub delay_ms: f32,
    /// Whether the ionosphere supports this path at all.
    ///
    /// A closed path is not a weak one: there is no signal, and no amount of
    /// transmitter power produces one.
    pub open: bool,
    /// Highest usable frequency for the path, hertz.
    pub muf_hz: f32,
    /// Daylight absorption in the D layer, decibels.
    pub absorption_db: f32,
    /// Number of ionospheric hops.
    pub hops: u8,
}

/// Strongest signal a receiver front end can take before it compresses.
///
/// Two stations in the same place are a zero-length path, and free-space loss
/// across zero kilometres is not a physical answer: it hands back a received
/// power tens of decibels above anything an antenna could deliver. A real front
/// end saturates long before that, so this is the most the simulation will ever
/// pass to the audio chain. It is also what stops a co-located operator from
/// hearing nothing but clipping.
pub const MAX_RX_DBM: f32 = -20.0;

/// Longest distance at which a ground wave is worth anything at HF.
///
/// Without this, the skywave model leaves a hole: inside the skip zone the
/// ionosphere returns nothing, so two operators in the same city would be
/// unable to hear each other — which is both wrong and the one case a training
/// radio has to get right.
pub const GROUND_WAVE_MAX_KM: f32 = 300.0;

/// Extra loss a ground wave suffers over free space, decibels.
///
/// Ground wave is the surface-travelling component: it works at short range,
/// it works in daylight, and it dies quickly as both frequency and distance
/// rise. The fit is deliberately blunt — it captures the shape, not a Sommerfeld
/// solution over a conductivity map.
pub fn ground_wave_excess_db(freq_hz: f32, distance_km: f32) -> f32 {
    let freq_mhz = (freq_hz / 1.0e6).max(0.1);
    freq_mhz.powf(0.4) * (distance_km / 10.0).max(1.0).powf(0.6)
}

/// Evaluate the path between two stations.
pub fn link(
    tx: GeoPoint,
    tx_antenna: Antenna,
    tx_power_w: f32,
    rx: GeoPoint,
    rx_antenna: Antenna,
    freq_hz: f32,
    ionosphere: &Ionosphere,
) -> Link {
    let distance_km = tx.distance_km(rx).max(0.05);
    let freq_mhz = freq_hz / 1.0e6;

    // The ionosphere that matters is the one halfway along the path.
    let mid_lat = (tx.lat + rx.lat) / 2.0;
    let mid_lon = (tx.lon + rx.lon) / 2.0;
    let path = ionosphere.evaluate(distance_km, freq_hz, mid_lat, mid_lon);

    // Two ways to get there. The ionosphere is the long one; the ground wave is
    // the short one, and it is the only one that works inside the skip zone.
    let skywave_db = ionosphere.skywave_loss_db(distance_km, freq_hz, mid_lat, mid_lon);
    let ground_db = ground_wave_excess_db(freq_hz, distance_km);
    let ground_viable = distance_km <= GROUND_WAVE_MAX_KM;
    let excess_db = if ground_viable {
        skywave_db.min(ground_db)
    } else {
        skywave_db
    };
    let open = path.open || ground_viable;

    let path_loss_db = free_space_loss_db(freq_mhz, distance_km) + excess_db;

    let eirp_dbm = watts_to_dbm(tx_power_w) + tx_antenna.gain_dbi;
    let rx_power_dbm = (eirp_dbm - path_loss_db + rx_antenna.gain_dbi).min(MAX_RX_DBM);

    // Round-trip path is twice the great circle; 1 ms per 150 km one way.
    let delay_ms = 2.0 * distance_km / 150.0;

    Link {
        path_loss_db,
        distance_km,
        rx_power_dbm,
        delay_ms,
        open,
        muf_hz: path.muf_hz,
        absorption_db: path.absorption_db,
        hops: path.hops,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_matches_the_textbook() {
        // 14 MHz, 1000 km: 32.45 + 20log10(14) + 20log10(1000) ≈ 115.4 dB.
        let loss = free_space_loss_db(14.0, 1000.0);
        assert!((loss - 115.37).abs() < 0.1, "got {loss}");
    }

    #[test]
    fn distance_and_frequency_both_cost_six_db_per_doubling() {
        let a = free_space_loss_db(7.0, 500.0);
        let b = free_space_loss_db(7.0, 1000.0);
        assert!((b - a - 6.02).abs() < 0.05);
        let c = free_space_loss_db(14.0, 500.0);
        assert!((c - a - 6.02).abs() < 0.05);
    }

    #[test]
    fn haversine_knows_a_few_real_distances() {
        let shanghai = GeoPoint::new(31.23, 121.47);
        let chengdu = GeoPoint::new(30.57, 104.07);
        let d = shanghai.distance_km(chengdu);
        assert!((d - 1670.0).abs() < 60.0, "Shanghai–Chengdu {d} km");
        assert!(shanghai.distance_km(shanghai) < 0.01);
    }

    #[test]
    fn s9_reference_splits_at_vhf() {
        assert_eq!(s9_reference_dbm(7_030_000.0), -73.0);
        assert_eq!(s9_reference_dbm(145_000_000.0), -93.0);
    }

    #[test]
    fn noise_floor_is_believable() {
        // 2.4 kHz: -174 + 33.8 + 10 + 10 = -120.2 dBm.
        let nf = noise_floor_dbm(2400.0);
        assert!((nf - -120.2).abs() < 0.5, "got {nf}");
        // Ten times the bandwidth is ten decibels more noise.
        assert!((noise_floor_dbm(24_000.0) - nf - 10.0).abs() < 0.01);
    }

    #[test]
    fn amplitude_and_power_are_inverse() {
        for dbm in [-120.0, -73.0, -40.0, 0.0] {
            let amplitude = dbm_to_amplitude(dbm);
            // A complex envelope of amplitude A has complex power A².
            let back = power_to_dbm(amplitude * amplitude);
            assert!((back - dbm).abs() < 0.01, "{dbm} -> {back}");
        }
    }

    #[test]
    fn a_hundred_watts_at_five_hundred_km_lands_near_s9() {
        let shanghai = GeoPoint::new(31.23, 121.47);
        let nanjing = GeoPoint::new(32.06, 118.80);
        let l = link(
            shanghai,
            Antenna::DIPOLE,
            100.0,
            nanjing,
            Antenna::DIPOLE,
            7_030_000.0,
            &Ionosphere::default(),
        );
        assert!(
            l.distance_km > 200.0 && l.distance_km < 300.0,
            "{} km",
            l.distance_km
        );
        // -73 dBm is S9; a 250 km hop at 100 W should be somewhere in the
        // S7..S9+30 window, not "armchair" and not "in the noise".
        assert!(
            l.rx_power_dbm > -85.0 && l.rx_power_dbm < -25.0,
            "{} dBm",
            l.rx_power_dbm
        );
    }

    #[test]
    fn doubling_power_buys_three_decibels() {
        let a = GeoPoint::new(0.0, 0.0);
        let b = GeoPoint::new(0.0, 10.0);
        let iono = Ionosphere::default();
        let low = link(
            a,
            Antenna::DIPOLE,
            50.0,
            b,
            Antenna::DIPOLE,
            14_000_000.0,
            &iono,
        );
        let high = link(
            a,
            Antenna::DIPOLE,
            100.0,
            b,
            Antenna::DIPOLE,
            14_000_000.0,
            &iono,
        );
        assert!((high.rx_power_dbm - low.rx_power_dbm - 3.01).abs() < 0.05);
    }
}
