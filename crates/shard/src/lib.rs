//! The band engine: stations, the signal bus, and per-listener mixing.
//!
//! This is where the architecture's central claim is implemented — that a
//! receiver hears the *sum of what is physically there*, not a stream someone
//! routed to it:
//!
//! ```text
//! for each listener:
//!     y(t) = Σ transmitters  g·m(t)·e^{j2πδt}  +  noise
//!     audio(t) = Re{ IF_Filter(y(t)) }
//! ```
//!
//! No routing table, no "channel". Two stations that land in the same passband
//! hear each other because the arithmetic says so, and a station 10 kHz away is
//! silent because a filter says so.

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod rig;

use std::collections::{HashMap, VecDeque};
use std::f64::consts::PI;

use dsp::{Agc, BLOCK, Complex, ComplexOsc, Rng, SAMPLE_RATE, SsbDemodulator, SsbModulator};
use prop::{Antenna, GeoPoint};
use varp::Mode;

pub use rig::{AgcSetting, Applied, Rig};

/// Identifier for a station inside one shard.
pub type StationId = u32;

/// Transmitters further than this from a listener's tuning are not mixed at all.
///
/// It is not a filter: it is the point past which a complex baseband at 16 kHz
/// would alias, and past which no M1 filter has any passband left anyway.
pub const MAX_OFFSET_HZ: f64 = 7500.0;

/// Microphone audio buffered per station before the oldest samples are dropped.
const TX_BUFFER_SAMPLES: usize = BLOCK * 25;

/// Bins in a band-scope frame.
pub const SPECTRUM_BINS: usize = 256;

/// Width of the band scope, in hertz.
pub const SPECTRUM_SPAN_HZ: f64 = 60_000.0;

/// How much a CW receiver's filter attenuates an offset, in decibels.
///
/// A CW receiver has no sideband to reject: the note you hear is the beat
/// between the incoming carrier and your own oscillator, so the filter sits on
/// one side of the dial covering zero up to the bandwidth. Tuning seven hundred
/// hertz away is therefore the *correct* place to be, not an error, and the
/// symmetric model used for SSB would attenuate it by thirty decibels and make
/// CW unusable.
pub fn cw_selectivity_db(offset_hz: f64, bandwidth: u32) -> f32 {
    let edge = f64::from(bandwidth.max(100));
    let ratio = offset_hz.abs() / edge;
    if ratio <= 1.0 {
        0.0
    } else {
        (-20.0 * ratio.log10()).max(-60.0) as f32
    }
}

/// Receiver gain applied between the demodulator and the AGC, as a linear
/// amplitude.
///
/// This is the whole radio's gain budget, and getting it wrong is audible in
/// two opposite ways. Too low and the AGC has to amplify, dragging the noise
/// floor up to the audio level. Too high and a strong signal clips before the
/// AGC can react.
///
/// The chosen value puts the M1 noise floor (−120 dBm in 2.4 kHz) at −56 dBFS,
/// so an empty band is a quiet hiss, while an S9 signal arrives 47 dB above it
/// at −9 dBFS and the AGC attenuates it to the 0.3 target. The AGC therefore
/// only ever attenuates, exactly like a real receiver: the operator raises the
/// volume, not the RF gain.
pub const IF_GAIN: f32 = 100_000.0;

/// One station audible in a receiver's passband.
#[derive(Debug, Clone, PartialEq)]
pub struct ContributorView {
    /// Transmitting station.
    pub station_id: StationId,
    /// Callsign.
    pub callsign: String,
    /// Offset from the listener's tuning, in hertz.
    pub offset_hz: i32,
    /// Level in the IF bandwidth at full modulation, dBm.
    pub level_dbm: f32,
    /// Signal-to-noise ratio in the passband, dB.
    pub snr_db: f32,
    /// Emission mode.
    pub mode: Mode,
    /// Great-circle path length, kilometres.
    pub distance_km: f32,
}

/// Transmitter meter readings, computed from the actual envelope.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TxMeterView {
    /// Peak envelope power, watts.
    pub pep_w: f32,
    /// Average power, watts.
    pub avg_w: f32,
    /// Standing wave ratio.
    pub swr: f32,
    /// ALC activity, percent.
    pub alc_pct: f32,
}

/// What one station should be told after a tick.
#[derive(Debug, Clone)]
pub struct StationOutput {
    /// Which station.
    pub station: StationId,
    /// Demodulated audio, 16 kHz mono.
    pub audio: Vec<i16>,
    /// S-meter reading at the antenna terminals, dBm.
    pub s_meter_dbm: f32,
    /// Signal-to-noise ratio in the passband, dB.
    pub snr_db: f32,
    /// The station that dominates the passband, if any.
    pub tx_origin: Option<StationId>,
    /// Everything audible, strongest first.
    pub contributors: Vec<ContributorView>,
    /// Transmitter meters, present only while transmitting.
    pub meter: Option<TxMeterView>,
}

/// A band-scope frame.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectrumView {
    /// Frequency of bin zero.
    pub freq_start_hz: u64,
    /// Width of one bin.
    pub bin_width_hz: u16,
    /// Power represented by a zero byte.
    pub base_dbm: i32,
    /// Quantised bins, one decibel per step.
    pub bins: Vec<u8>,
}

/// One transmitting station's modulated envelope for this tick.
struct Envelope {
    id: StationId,
    callsign: String,
    samples: Vec<Complex>,
    frequency_hz: f64,
    power_w: f32,
    antenna: Antenna,
    position: GeoPoint,
    mode: Mode,
}

/// A station in the shard.
#[derive(Debug)]
pub struct Station {
    /// Identifier.
    pub id: StationId,
    /// Callsign shown to other stations.
    pub callsign: String,
    /// Radio state.
    pub rig: Rig,
    /// Where the antenna is.
    pub position: GeoPoint,
    /// What the antenna is.
    pub antenna: Antenna,
    /// Band the client asked to join.
    pub band: Option<String>,
    /// Whether the transmitter is keyed.
    pub ptt: bool,
    /// Most recent S-meter reading, dBm.
    pub last_s_meter_dbm: f32,
    /// Most recent in-passband SNR, dB.
    pub last_snr_db: f32,

    tx_queue: VecDeque<f32>,
    /// CW keying envelope, 0 for up and 1 for down, shaped at the edges.
    key: f32,
    /// Whether this station keys with audio samples rather than PTT.
    sample_keyed: bool,
    /// Latched, because the fallback has to be decided once: while a message is
    /// in flight the operator holds PTT, so treating a silent block as "no
    /// keying audio, use PTT" would leave the carrier on through every gap.
    modulator: SsbModulator,
    demodulator: SsbDemodulator,
    agc: Agc,
    agc_setting: AgcSetting,
    oscillators: HashMap<StationId, (ComplexOsc, f64)>,
    peak: f32,
    sum_sq: f32,
    meter_samples: u32,
}

impl Station {
    fn new(id: StationId, callsign: impl Into<String>) -> Self {
        let rig = Rig::default();
        let mut demodulator = SsbDemodulator::new(rig.filter_bw_hz);
        demodulator.set_bandwidth(rig.filter_bw_hz);
        let mut agc = Agc::new(rig.agc.speed(), SAMPLE_RATE as f32);
        agc.set_enabled(rig.agc.enabled());
        let modulator = SsbModulator::new(rig.mode == Mode::Usb);
        let agc_setting = rig.agc;
        Self {
            id,
            callsign: callsign.into(),
            position: GeoPoint::new(31.23, 121.47),
            antenna: Antenna::DIPOLE,
            band: None,
            ptt: false,
            last_s_meter_dbm: -120.0,
            last_snr_db: 0.0,
            rig,
            tx_queue: VecDeque::with_capacity(TX_BUFFER_SAMPLES),
            key: 0.0,
            sample_keyed: false,
            modulator,
            demodulator,
            agc,
            agc_setting,
            oscillators: HashMap::new(),
            peak: 0.0,
            sum_sq: 0.0,
            meter_samples: 0,
        }
    }

    /// Push microphone audio, in signed 16-bit samples.
    pub fn push_mic(&mut self, samples: &[i16]) {
        for sample in samples {
            if self.tx_queue.len() >= TX_BUFFER_SAMPLES {
                self.tx_queue.pop_front();
            }
            self.tx_queue.push_back(f32::from(*sample) / 32768.0);
        }
    }

    /// Key or unkey the transmitter.
    ///
    /// Unkeying drops whatever audio was still queued: a real transmitter does
    /// not replay the last half second of your voice on the next press.
    pub fn set_ptt(&mut self, on: bool) {
        if on && !self.ptt {
            self.modulator.reset();
            self.modulator.set_upper(self.rig.mode == Mode::Usb);
        }
        if !on {
            self.tx_queue.clear();
        }
        self.ptt = on;
    }

    /// How many samples of microphone audio are waiting.
    pub fn queued_mic_samples(&self) -> usize {
        self.tx_queue.len()
    }

    fn fill_tx_block(&mut self, block: &mut [f32]) {
        for sample in block.iter_mut() {
            *sample = self.tx_queue.pop_front().unwrap_or(0.0);
        }
    }

    /// Advance the CW keying envelope by one block and return it.
    ///
    /// The key is not a switch. Switching a carrier on and off at full amplitude
    /// puts a step into the spectrum, which is heard as a click on every dot and
    /// is the reason real transmitters shape the edges over a few milliseconds.
    /// Five milliseconds is the usual figure and it is what this uses.
    ///
    /// `want` is the key's state at this sample, which is what lets the client
    /// drive the keying: the envelope is stepped once per sample rather than
    /// once per block, so a dot is as many samples as the operator made it.
    fn key_step(&mut self, want: bool) -> f32 {
        let target = if want { 1.0 } else { 0.0 };
        let step = 1.0 / (0.005 * SAMPLE_RATE as f32);
        if self.key < target {
            self.key = (self.key + step).min(target);
        } else if self.key > target {
            self.key = (self.key - step).max(target);
        }
        self.key
    }

    /// Bring the DSP chain in line with the rig before the next block.
    ///
    /// The session layer only touches [`Station::rig`]; everything downstream
    /// reconciles here, at the top of every tick, so there is exactly one place
    /// where "the operator turned a knob" becomes "a filter coefficient
    /// changed".
    fn sync_radio(&mut self) {
        if self.demodulator.bandwidth_hz() != self.rig.filter_bw_hz {
            self.demodulator.set_bandwidth(self.rig.filter_bw_hz);
        }
        if self.agc_setting != self.rig.agc {
            self.agc = Agc::new(self.rig.agc.speed(), SAMPLE_RATE as f32);
            self.agc_setting = self.rig.agc;
        }
        self.agc.set_enabled(self.rig.agc.enabled());
        self.modulator.set_upper(self.rig.mode == Mode::Usb);
    }
}

/// One band's worth of stations.
#[derive(Debug)]
pub struct Shard {
    stations: HashMap<StationId, Station>,
    next_id: StationId,
    rng: Rng,
    ticks: u64,
    /// Solar flux and the hour: between them, which bands are open.
    ionosphere: prop::Ionosphere,
}

impl Shard {
    /// Create an empty shard with a deterministic noise seed.
    pub fn new(seed: u64) -> Self {
        Self {
            stations: HashMap::new(),
            next_id: 1,
            ionosphere: prop::Ionosphere::default(),
            rng: Rng::new(seed),
            ticks: 0,
        }
    }

    /// How many ticks (20 ms blocks) have been simulated.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Number of stations.
    pub fn len(&self) -> usize {
        self.stations.len()
    }

    /// Whether the shard is empty.
    pub fn is_empty(&self) -> bool {
        self.stations.is_empty()
    }

    /// Set the hour the ionosphere thinks it is, in UTC.
    ///
    /// Without this the model is frozen at the hour it was built with, and
    /// every band behaves identically at noon and at midnight.
    pub fn set_utc_hour(&mut self, hour: f32) {
        self.ionosphere.utc_hour = hour.rem_euclid(24.0);
    }

    /// The ionosphere in use, for reporting what a band is doing.
    pub fn ionosphere(&self) -> prop::Ionosphere {
        self.ionosphere
    }

    /// Add a station and return its id.
    pub fn add_station(&mut self, callsign: impl Into<String>) -> StationId {
        let id = self.next_id;
        self.next_id += 1;
        self.stations.insert(id, Station::new(id, callsign));
        id
    }

    /// Remove a station.
    pub fn remove_station(&mut self, id: StationId) -> Option<Station> {
        self.stations.remove(&id)
    }

    /// Look up a station.
    pub fn station(&self, id: StationId) -> Option<&Station> {
        self.stations.get(&id)
    }

    /// Look up a station for modification.
    pub fn station_mut(&mut self, id: StationId) -> Option<&mut Station> {
        self.stations.get_mut(&id)
    }

    /// Iterate over every station.
    pub fn stations(&self) -> impl Iterator<Item = &Station> {
        self.stations.values()
    }

    /// Advance the simulation by one 20 ms block.
    pub fn tick(&mut self) -> Vec<StationOutput> {
        let Shard {
            stations,
            rng,
            ticks,
            ..
        } = self;
        *ticks += 1;

        // ---- 1. modulate every keyed transmitter --------------------------
        let mut envelopes: Vec<Envelope> = Vec::new();
        for station in stations.values_mut() {
            station.sync_radio();
            if !station.ptt || !station.rig.can_transmit() {
                continue;
            }
            let mut audio = [0.0f32; BLOCK];
            station.fill_tx_block(&mut audio);

            let mut samples = vec![Complex::ZERO; BLOCK];
            if station.rig.mode == Mode::Cw {
                // Continuous wave: a carrier that is switched on and off, with
                // no modulation at all. The receiver hears the *beat* between
                // this carrier and its own local oscillator — which is why CW is
                // heard as a note at an offset and is silent exactly on
                // frequency. That falls out of the mixer; all this has to do is
                // put a carrier on the air.
                // The client may send its keying as audio: one sample per key
                // position, generated at the sample rate, so a dot is as many
                // samples as the operator made it rather than as many as the
                // network happened to deliver. With no such audio the key
                // follows PTT, which is what a straight key does.
                let driven = audio.iter().any(|s| s.abs() > 0.01);
                // Latch it. While a message is in flight the operator holds
                // PTT, so treating a silent block as "no keying audio, use
                // PTT" leaves the carrier on through every gap — the key works
                // for the first element and then never opens again.
                if driven {
                    station.sample_keyed = true;
                }
                let use_samples = driven || station.sample_keyed;
                for (index, sample) in samples.iter_mut().enumerate() {
                    let want = if use_samples {
                        audio[index].abs() > 0.01
                    } else {
                        station.ptt
                    };
                    *sample = Complex::new(station.key_step(want), 0.0);
                }
            } else {
                station.modulator.set_upper(station.rig.mode == Mode::Usb);
                station.modulator.process(&audio, &mut samples);
            }

            for sample in &samples {
                let magnitude = sample.norm();
                station.peak = station.peak.max(magnitude);
                station.sum_sq += magnitude * magnitude;
                station.meter_samples += 1;
            }

            envelopes.push(Envelope {
                id: station.id,
                callsign: station.callsign.clone(),
                samples,
                frequency_hz: station.rig.transmit_frequency_hz() as f64,
                power_w: station.rig.power_w as f32,
                antenna: station.antenna,
                position: station.position,
                mode: station.rig.mode,
            });
        }

        // ---- 2. mix and demodulate for every listener ---------------------
        let mut outputs = Vec::with_capacity(stations.len());
        for station in stations.values_mut() {
            let listen_hz = station.rig.receive_frequency_hz() as f64;
            let bandwidth = station.rig.filter_bw_hz;
            let listen_position = station.position;
            let listen_antenna = station.antenna;
            let front_end =
                -(station.rig.att_db as f32) + if station.rig.preamp { 10.0 } else { 0.0 };
            let noise_dbm = prop::noise_floor_dbm(bandwidth as f32);

            let mut accumulator = vec![Complex::ZERO; BLOCK];
            let mut contributors: Vec<ContributorView> = Vec::new();

            for envelope in &envelopes {
                if envelope.id == station.id {
                    continue;
                }
                let delta = envelope.frequency_hz - listen_hz;
                if delta.abs() > MAX_OFFSET_HZ {
                    continue;
                }

                let link = prop::link(
                    envelope.position,
                    envelope.antenna,
                    envelope.power_w,
                    listen_position,
                    listen_antenna,
                    listen_hz as f32,
                    &self.ionosphere,
                );

                // Front-end and filter selectivity, applied to the estimate.
                let selectivity = if station.rig.mode == Mode::Cw {
                    crate::cw_selectivity_db(delta, bandwidth)
                } else {
                    crate::selectivity_db(delta, bandwidth)
                };
                // QSB: the same path, a moment later, is a different strength.
                // Multipath on a drifting layer, not noise, and different for
                // every pair of stations because the paths are different.
                let fade = prop::qsb_db(
                    prop::fading::pair_seed(u64::from(envelope.id), u64::from(station.id)),
                    self.ticks as f64 * 0.020,
                );
                let level_dbm = link.rx_power_dbm + selectivity + front_end + fade;
                let amplitude = prop::dbm_to_amplitude(level_dbm);

                let entry = station
                    .oscillators
                    .entry(envelope.id)
                    .or_insert_with(|| (ComplexOsc::new(delta as f32, SAMPLE_RATE as f32), delta));
                if (entry.1 - delta).abs() > 0.01 {
                    entry.0.set_frequency(delta as f32, SAMPLE_RATE as f32);
                    entry.1 = delta;
                }
                let oscillator = &mut entry.0;

                for (acc, sample) in accumulator.iter_mut().zip(envelope.samples.iter()) {
                    let phase = oscillator.next_sample();
                    let scaled = sample.scale(amplitude);
                    acc.re += scaled.re * phase.re - scaled.im * phase.im;
                    acc.im += scaled.re * phase.im + scaled.im * phase.re;
                }

                contributors.push(ContributorView {
                    station_id: envelope.id,
                    callsign: envelope.callsign.clone(),
                    offset_hz: delta as i32,
                    level_dbm,
                    snr_db: level_dbm - noise_dbm,
                    mode: envelope.mode,
                    distance_km: link.distance_km,
                });
            }

            contributors.sort_by(|a, b| b.level_dbm.total_cmp(&a.level_dbm));

            let noise_amplitude = prop::dbm_to_amplitude(noise_dbm);
            dsp::noise::add_awgn(&mut accumulator, noise_amplitude, rng);

            let mut audio = vec![0.0f32; BLOCK];
            let in_band_power = station.demodulator.process(&accumulator, &mut audio);
            let s_meter_dbm = prop::power_to_dbm(in_band_power);

            for sample in &mut audio {
                *sample *= IF_GAIN;
            }

            let noise_power = noise_amplitude * noise_amplitude;
            let signal_power: f32 = contributors
                .iter()
                .map(|c| prop::dbm_to_amplitude(c.level_dbm).powi(2))
                .sum();
            let snr_db = if signal_power <= 0.0 {
                0.0
            } else {
                10.0 * (signal_power / noise_power).log10()
            };

            station.agc.process_block(&mut audio);
            station.last_s_meter_dbm = s_meter_dbm;
            station.last_snr_db = snr_db;

            let audio: Vec<i16> = audio
                .iter()
                .map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
                .collect();

            let meter = if station.ptt && station.meter_samples > 0 {
                let samples = station.meter_samples as f32;
                let pep = station.rig.power_w as f32 * station.peak * station.peak;
                let avg = station.rig.power_w as f32 * (station.sum_sq / samples);
                let meter = TxMeterView {
                    pep_w: pep,
                    avg_w: avg,
                    swr: 1.15,
                    alc_pct: (pep / (station.rig.power_w as f32).max(1.0) * 40.0).min(100.0),
                };
                station.peak = 0.0;
                station.sum_sq = 0.0;
                station.meter_samples = 0;
                Some(meter)
            } else {
                None
            };

            outputs.push(StationOutput {
                station: station.id,
                audio,
                s_meter_dbm,
                snr_db,
                tx_origin: contributors.first().map(|c| c.station_id),
                contributors,
                meter,
            });
        }

        // ---- 3. forget oscillators for stations that left ------------------
        let live: Vec<StationId> = stations.keys().copied().collect();
        for station in stations.values_mut() {
            station.oscillators.retain(|id, _| live.contains(id));
        }

        outputs
    }

    /// Build a band-scope frame centred on a station's tuning.
    pub fn spectrum(&self, id: StationId) -> Option<SpectrumView> {
        let listener = self.stations.get(&id)?;
        let centre = {
            // The band scope has its own centre so that tuning does not drag
            // the display around underneath the operator's cursor. Zero means
            // the operator never moved it, so it follows the VFO.
            let fixed = listener.rig.spectrum_center_hz;
            if fixed == 0 {
                listener.rig.receive_frequency_hz() as f64
            } else {
                fixed as f64
            }
        };
        let start = centre - SPECTRUM_SPAN_HZ / 2.0;
        let bin_width = SPECTRUM_SPAN_HZ / SPECTRUM_BINS as f64;
        let base_dbm: i32 = -140;

        let mut bins = vec![0u8; SPECTRUM_BINS];
        for (index, bin) in bins.iter_mut().enumerate() {
            let bin_centre = start + (index as f64 + 0.5) * bin_width;
            let noise = prop::noise_floor_dbm(bin_width as f32);
            let mut best = noise;

            for transmitter in self.stations.values() {
                if !transmitter.ptt || transmitter.id == id || !transmitter.rig.can_transmit() {
                    continue;
                }
                let offset = transmitter.rig.transmit_frequency_hz() as f64 - bin_centre;
                if offset.abs() > 20_000.0 {
                    continue;
                }
                let link = prop::link(
                    transmitter.position,
                    transmitter.antenna,
                    transmitter.rig.power_w as f32,
                    listener.position,
                    listener.antenna,
                    centre as f32,
                    &self.ionosphere,
                );
                let selectivity = crate::selectivity_db(offset, transmitter.rig.filter_bw_hz);
                let level = link.rx_power_dbm + selectivity;
                if level > best {
                    best = level;
                }
            }

            let quantised = ((best - base_dbm as f32).clamp(0.0, 255.0)) as u8;
            *bin = quantised;
        }

        Some(SpectrumView {
            freq_start_hz: start.max(0.0) as u64,
            bin_width_hz: bin_width.round() as u16,
            base_dbm,
            bins,
        })
    }
}

/// How much of a signal centred `offset_hz` away survives the IF filter.
///
/// A raised cosine on the offset is a crude stand-in for the filter's shape
/// factor, but it produces the right *feel*: stations just outside the passband
/// are attenuated rather than switched off, which is exactly the experience
/// that makes an operator reach for the narrow filter.
pub fn selectivity_db(offset_hz: f64, bandwidth_hz: u32) -> f32 {
    let half = f64::from(bandwidth_hz) / 2.0;
    // Deliberately wider than the nominal bandwidth: real filters have skirts.
    let shoulder = half * 1.35;
    let distance = offset_hz.abs();

    if distance <= half * 0.55 {
        return 0.0;
    }
    if distance >= shoulder * 2.2 {
        return -90.0;
    }

    let t = ((distance - half * 0.55) / (shoulder * 2.2 - half * 0.55)).clamp(0.0, 1.0);
    // 0 dB at the centre, falling to −90 dB by the far skirt.
    (-90.0 * (0.5 - 0.5 * (PI * t).cos())) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use varp::RigSet;

    fn tone(samples: usize, hz: f32, amplitude: f32) -> Vec<i16> {
        (0..samples)
            .map(|i| {
                let phase =
                    2.0 * std::f64::consts::PI * f64::from(hz) * i as f64 / f64::from(SAMPLE_RATE);
                ((phase.sin() * f64::from(amplitude)) * 32767.0) as i16
            })
            .collect()
    }

    fn rms(samples: &[i16]) -> f32 {
        let sum: f64 = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
        (sum / samples.len() as f64).sqrt() as f32
    }

    /// Feed `blocks` blocks of a tone and return the outputs of the *last* tick.
    ///
    /// Pushing and ticking in lockstep matters: a tick with an empty microphone
    /// queue transmits silence, so measuring the block after the audio runs out
    /// measures the noise floor, not the signal.
    fn feed(shard: &mut Shard, id: StationId, blocks: usize, hz: f32) -> Vec<StationOutput> {
        let mut last = Vec::new();
        for _ in 0..blocks {
            shard
                .station_mut(id)
                .unwrap()
                .push_mic(&tone(BLOCK, hz, 0.5));
            last = shard.tick();
        }
        last
    }

    #[test]
    fn a_station_cannot_hear_itself() {
        let mut shard = Shard::new(1);
        let a = shard.add_station("Q1A");
        shard.station_mut(a).unwrap().set_ptt(true);
        let outputs = feed(&mut shard, a, 10, 1000.0);
        let own = outputs.iter().find(|o| o.station == a).unwrap();
        assert!(own.contributors.is_empty(), "self appeared in the passband");
        assert!(own.tx_origin.is_none());
    }

    #[test]
    fn two_stations_on_the_same_frequency_hear_each_other() {
        let mut shard = Shard::new(2);
        let a = shard.add_station("Q1A");
        let b = shard.add_station("Q1B");
        // Put B a few hundred kilometres away so the path loss is realistic.
        shard.station_mut(b).unwrap().position = GeoPoint::new(32.06, 118.80);
        shard.station_mut(a).unwrap().set_ptt(true);
        shard.station_mut(a).unwrap().rig.mode = Mode::Lsb;

        let outputs = feed(&mut shard, a, 40, 1000.0);
        let received = outputs.iter().find(|o| o.station == b).unwrap();

        assert_eq!(received.tx_origin, Some(a));
        assert_eq!(received.contributors.len(), 1);
        assert_eq!(received.contributors[0].callsign, "Q1A");

        // The audio must actually carry a signal, not just noise.
        let level = rms(&received.audio);
        assert!(level > 400.0, "B heard nothing, RMS {level}");
        assert!(
            received.s_meter_dbm > -110.0,
            "S-meter {}",
            received.s_meter_dbm
        );
    }

    #[test]
    fn ten_kilohertz_away_is_silence() {
        let mut shard = Shard::new(3);
        let a = shard.add_station("Q1A");
        let b = shard.add_station("Q1B");
        shard.station_mut(b).unwrap().position = GeoPoint::new(32.06, 118.80);
        shard.station_mut(b).unwrap().rig.apply(&RigSet {
            rx_freq_hz: Some(7_040_000),
            ..RigSet::default()
        });
        shard.station_mut(a).unwrap().set_ptt(true);

        let outputs = feed(&mut shard, a, 40, 1000.0);
        let received = outputs.iter().find(|o| o.station == b).unwrap();

        assert!(
            received.contributors.is_empty(),
            "10 kHz away should be outside the passband"
        );
        assert!(received.tx_origin.is_none());
        // What is left is the noise floor — a real receiver is never silent.
        assert!(
            received.s_meter_dbm < -105.0,
            "10 kHz away leaked a signal, S-meter {}",
            received.s_meter_dbm
        );
    }

    #[test]
    fn a_hundred_watts_beats_five_watts_on_the_s_meter() {
        let mut shard = Shard::new(4);
        let strong = shard.add_station("Q1STRONG");
        let weak = shard.add_station("Q1WEAK");
        let listener = shard.add_station("Q1RX");
        shard.station_mut(listener).unwrap().position = GeoPoint::new(32.06, 118.80);

        shard.station_mut(strong).unwrap().rig.power_w = 100;
        shard.station_mut(weak).unwrap().rig.power_w = 5;
        // Put the two transmitters on different frequencies so each can be
        // measured on its own.
        shard.station_mut(weak).unwrap().rig.apply(&RigSet {
            rx_freq_hz: Some(7_031_000),
            ..RigSet::default()
        });

        shard.station_mut(strong).unwrap().set_ptt(true);
        let strong_level = feed(&mut shard, strong, 40, 1000.0)
            .into_iter()
            .find(|o| o.station == listener)
            .unwrap()
            .s_meter_dbm;

        shard.station_mut(strong).unwrap().set_ptt(false);
        shard.station_mut(weak).unwrap().set_ptt(true);
        let weak_level = feed(&mut shard, weak, 40, 1000.0)
            .into_iter()
            .find(|o| o.station == listener)
            .unwrap()
            .s_meter_dbm;

        let difference = strong_level - weak_level;
        assert!(
            difference > 8.0,
            "100 W vs 5 W only differed by {difference:.1} dB"
        );
        assert!(
            difference < 20.0,
            "100 W vs 5 W differed by {difference:.1} dB (expect ~13)"
        );
    }

    #[test]
    fn unkeying_does_not_replay_stale_audio() {
        let mut shard = Shard::new(5);
        let a = shard.add_station("Q1A");
        shard
            .station_mut(a)
            .unwrap()
            .push_mic(&tone(64, 1000.0, 0.5));
        assert_eq!(shard.station_mut(a).unwrap().queued_mic_samples(), 64);
        shard.station_mut(a).unwrap().set_ptt(true);
        shard.station_mut(a).unwrap().set_ptt(false);
        assert_eq!(shard.station_mut(a).unwrap().queued_mic_samples(), 0);
    }

    #[test]
    fn spectrum_shows_the_transmitter_as_a_peak() {
        let mut shard = Shard::new(6);
        let a = shard.add_station("Q1A");
        let b = shard.add_station("Q1B");
        shard.station_mut(b).unwrap().position = GeoPoint::new(32.06, 118.80);
        shard.station_mut(a).unwrap().set_ptt(true);
        shard
            .station_mut(a)
            .unwrap()
            .push_mic(&tone(BLOCK, 1000.0, 0.5));

        let view = shard.spectrum(b).unwrap();
        assert_eq!(view.bins.len(), SPECTRUM_BINS);
        let loudest = *view.bins.iter().max().unwrap();
        let quietest = *view.bins.iter().min().unwrap();
        assert!(
            loudest > quietest + 40,
            "no peak visible: {quietest}..{loudest}"
        );
        // The peak should sit near the middle where A is tuned.
        let peak_index = view.bins.iter().position(|b| *b == loudest).unwrap();
        assert!(peak_index.abs_diff(SPECTRUM_BINS / 2) < 12);
    }

    #[test]
    fn selectivity_falls_off_outside_the_passband() {
        assert_eq!(selectivity_db(0.0, 2400), 0.0);
        assert_eq!(selectivity_db(100.0, 2400), 0.0);
        let edge = selectivity_db(1500.0, 2400);
        assert!(edge < -3.0 && edge > -90.0, "{edge}");
        assert!(selectivity_db(7000.0, 2400) <= -89.0);
    }

    #[test]
    fn removing_a_station_stops_it_being_heard() {
        let mut shard = Shard::new(7);
        let a = shard.add_station("Q1A");
        let b = shard.add_station("Q1B");
        shard.station_mut(a).unwrap().set_ptt(true);
        feed(&mut shard, a, 30, 1000.0);
        assert!(
            !shard
                .tick()
                .iter()
                .find(|o| o.station == b)
                .unwrap()
                .contributors
                .is_empty()
        );

        shard.remove_station(a);
        let outputs = shard.tick();
        assert_eq!(outputs.len(), 1);
        assert!(outputs[0].contributors.is_empty());
    }

    /// Goertzel magnitude² at one frequency — a cheap single-bin spectrum.
    fn goertzel_power(samples: &[i16], hz: f32) -> f32 {
        let n = samples.len() as f32;
        let k = f64::from(hz / SAMPLE_RATE as f32) * f64::from(n);
        let omega = 2.0 * std::f64::consts::PI * k / f64::from(n);
        let coeff = 2.0 * omega.cos();
        let mut s1 = 0.0f64;
        let mut s2 = 0.0f64;
        for &sample in samples {
            let s0 = f64::from(sample) + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        ((s1 * s1 + s2 * s2 - coeff * s1 * s2) / f64::from(n * n)) as f32
    }

    /// Not a correctness test: a stopwatch. Run it in both profiles before
    /// sizing a deployment.
    ///
    /// ```text
    /// cargo test -p shard tick_cost -- --ignored --nocapture
    /// cargo test --release -p shard tick_cost -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "stopwatch, not an assertion"]
    fn tick_cost() {
        let mut shard = Shard::new(12);
        let tx = shard.add_station("Q1A");
        shard.station_mut(tx).unwrap().set_ptt(true);
        for index in 0..3 {
            let rx = shard.add_station(format!("Q1R{index}"));
            shard.station_mut(rx).unwrap().position = GeoPoint::new(35.68, 139.69);
        }

        let ticks = 500;
        let start = std::time::Instant::now();
        for _ in 0..ticks {
            shard
                .station_mut(tx)
                .unwrap()
                .push_mic(&tone(BLOCK, 800.0, 0.42));
            shard.tick();
        }
        let per_tick = start.elapsed() / ticks;
        eprintln!(
            "{} stations: {per_tick:?} per 20 ms tick ({:.0}% of real time)",
            4,
            per_tick.as_secs_f64() / 0.020 * 100.0
        );
    }

    /// The client can drive the key with samples instead of PTT messages.
    ///
    /// This is the whole point of sending the keying as audio: the timing of
    /// every dot and dash is decided at the sample rate, so the transmitter
    /// follows the operator rather than the network. The test is simply that a
    /// loud block closes the key and a silent one opens it.
    #[test]
    #[test]
    fn the_client_can_drive_the_key_with_samples() {
        let mut shard = Shard::new(55);
        let tx = shard.add_station("Q1CW");
        let rx = shard.add_station("Q1RX");
        for id in [tx, rx] {
            shard.station_mut(id).unwrap().position = GeoPoint::new(35.68, 139.69);
        }
        {
            let station = shard.station_mut(tx).unwrap();
            station.set_ptt(true);
            station.rig.apply(&varp::RigSet {
                rx_freq_hz: Some(7_050_000),
                mode: Some(Mode::Cw),
                power_w: Some(100),
                filter_bw_hz: Some(500),
                ..varp::RigSet::default()
            });
        }
        {
            let station = shard.station_mut(rx).unwrap();
            station.rig.apply(&varp::RigSet {
                rx_freq_hz: Some(7_050_700),
                mode: Some(Mode::Cw),
                filter_bw_hz: Some(500),
                ..varp::RigSet::default()
            });
        }

        let run = |shard: &mut Shard, keyed: bool, ticks: usize| -> Vec<i16> {
            let mut collected: Vec<i16> = Vec::new();
            for _ in 0..ticks {
                let block = [if keyed { 20_000i16 } else { 0 }; BLOCK];
                shard.station_mut(tx).unwrap().push_mic(&block);
                let outputs = shard.tick();
                if let Some(out) = outputs.iter().find(|o| o.station == rx) {
                    collected.extend_from_slice(&out.audio);
                }
            }
            collected
        };

        // Settle, then key down, then key up.
        run(&mut shard, false, 10);
        let keyed_audio = run(&mut shard, true, 20);
        let released_audio = run(&mut shard, false, 20);

        // Tonality, not level. The AGC exists to hold the output at a constant
        // RMS, so a level comparison cannot tell a carrier from the noise floor
        // it is holding at the same level — which is why this test read
        // "7238 against 7224" and looked like the keying was broken. What
        // actually differs is whether there is a steady note at the beat.
        let keyed_tone = goertzel_power(&keyed_audio, 700.0);
        let released_tone = goertzel_power(&released_audio, 700.0);
        eprintln!("keyed tone {keyed_tone:.0}, released {released_tone:.0}");
        assert!(
            keyed_tone > 1.0e6,
            "no note while the key was down: {keyed_tone:.0}"
        );
        assert!(
            released_tone < keyed_tone * 0.05,
            "the note did not stop when the key opened: {released_tone:.0} against {keyed_tone:.0}"
        );
    }
    /// CW is heard as the beat between the carrier and the receiver's own
    /// oscillator, so it sounds like a note at an offset and like nothing at
    /// all when the dial is exactly on the carrier.
    #[test]
    fn cw_is_a_beat_note_off_frequency_and_silent_on_it() {
        let mut shard = Shard::new(41);
        let tx = shard.add_station("Q1CW");
        let on = shard.add_station("Q1ON");
        let off = shard.add_station("Q1OFF");
        for id in [tx, on, off] {
            shard.station_mut(id).unwrap().position = GeoPoint::new(35.68, 139.69);
        }
        {
            let station = shard.station_mut(tx).unwrap();
            station.set_ptt(true);
            station.rig.apply(&varp::RigSet {
                rx_freq_hz: Some(7_050_000),
                mode: Some(Mode::Cw),
                power_w: Some(100),
                filter_bw_hz: Some(500),
                ..varp::RigSet::default()
            });
        }
        {
            let station = shard.station_mut(on).unwrap();
            station.rig.apply(&varp::RigSet {
                rx_freq_hz: Some(7_050_000),
                mode: Some(Mode::Cw),
                filter_bw_hz: Some(500),
                ..varp::RigSet::default()
            });
        }
        {
            let station = shard.station_mut(off).unwrap();
            station.rig.apply(&varp::RigSet {
                rx_freq_hz: Some(7_050_700),
                mode: Some(Mode::Cw),
                filter_bw_hz: Some(500),
                ..varp::RigSet::default()
            });
        }

        let mut on_audio = Vec::new();
        let mut off_audio = Vec::new();
        for tick in 0..160 {
            let outputs = shard.tick();
            // Skip the first fifth of a second: the receiver''s coupling
            // capacitor is still settling and the key envelope is still ramping.
            if tick < 10 {
                continue;
            }
            for out in &outputs {
                if out.station == on {
                    on_audio.extend_from_slice(&out.audio);
                }
                if out.station == off {
                    off_audio.extend_from_slice(&out.audio);
                }
            }
        }

        let rms = |samples: &[i16]| {
            let sum: f64 = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
            (sum / samples.len() as f64).sqrt()
        };
        let on_level = rms(&on_audio);
        let off_level = rms(&off_audio);
        let off_tone = goertzel_power(&off_audio, 700.0);

        assert!(
            off_level > on_level * 4.0,
            "the beat note was not louder than zero beat: {off_level:.0} against {on_level:.0}"
        );
        assert!(off_tone > 1.0e6, "no note at 700 Hz, power {off_tone:.0}");
        // At zero beat all that is left is the receiver's own noise.`r`n        assert!(on_level < 1200.0, "zero beat was not quiet: {on_level:.0}");
    }
    /// A carrier that holds a constant level is a signal from nowhere.
    ///
    /// This drives the real chain — modulator, mixer, channel filter, demod —
    /// with an unchanging tone and watches the level wander, which is the only
    /// way to know the fade reached the audio rather than dying in the budget.
    #[test]
    fn a_steady_transmitter_fades_in_and_out() {
        let mut shard = Shard::new(21);
        let tx = shard.add_station("Q1A");
        let rx = shard.add_station("Q1B");
        shard.station_mut(tx).unwrap().position = GeoPoint::new(35.68, 139.69);
        shard.station_mut(rx).unwrap().position = GeoPoint::new(31.23, 121.47);
        shard.station_mut(tx).unwrap().rig.power_w = 100;
        shard.station_mut(tx).unwrap().set_ptt(true);

        // One second per bucket, fifteen seconds of simulation.
        let mut buckets: Vec<f64> = Vec::new();
        let mut sum = 0.0f64;
        let mut count = 0usize;
        for tick in 0..750 {
            shard
                .station_mut(tx)
                .unwrap()
                .push_mic(&tone(BLOCK, 800.0, 0.42));
            let outputs = shard.tick();
            if let Some(out) = outputs.iter().find(|o| o.station == rx) {
                for sample in &out.audio {
                    let value = f64::from(*sample);
                    sum += value * value;
                    count += 1;
                }
            }
            if tick % 50 == 49 {
                buckets.push((sum / count as f64).sqrt());
                sum = 0.0;
                count = 0;
            }
        }

        // Skip the first second: the AGC has not settled yet.
        let settled = &buckets[1..];
        let loudest = settled.iter().cloned().fold(0.0f64, f64::max);
        let quietest = settled.iter().cloned().fold(f64::MAX, f64::min);
        let spread_db = 20.0 * (loudest / quietest.max(1.0)).log10();
        eprintln!("qsb spread over 14 s: {spread_db:.1} dB");
        assert!(
            spread_db > 2.0,
            "the level never moved: {spread_db:.1} dB over fourteen seconds"
        );
    }

    /// What a listener actually receives: level, clipping, and how much of the
    /// energy is the tone rather than noise or distortion.
    #[test]
    fn received_audio_is_a_clean_tone() {
        let mut shard = Shard::new(11);
        let tx = shard.add_station("Q1A");
        let rx = shard.add_station("Q1B");
        shard.station_mut(tx).unwrap().position = GeoPoint::new(31.23, 121.47);
        shard.station_mut(rx).unwrap().position = GeoPoint::new(35.68, 139.69);
        shard.station_mut(tx).unwrap().set_ptt(true);

        let mut audio = Vec::new();
        for _ in 0..240 {
            shard
                .station_mut(tx)
                .unwrap()
                .push_mic(&tone(BLOCK, 800.0, 0.42));
            let outputs = shard.tick();
            let out = outputs.into_iter().find(|o| o.station == rx).unwrap();
            audio.extend_from_slice(&out.audio);
        }

        // Skip the AGC settling time.
        let tail = &audio[audio.len() / 2..];
        let level = rms(tail);
        let peak = tail.iter().map(|s| s.abs()).max().unwrap_or(0);
        let clipped = tail.iter().filter(|s| s.abs() >= 32_700).count();
        let tone_power = goertzel_power(tail, 800.0);
        let total_power = tail
            .iter()
            .map(|s| {
                let v = f64::from(*s);
                v * v
            })
            .sum::<f64>()
            / tail.len() as f64;

        // For a real sinusoid of amplitude A, the Goertzel magnitude² is A²/4,
        // and the mean square is A²/2, so tone/total is 1.0 for a pure tone.
        let tone_fraction = (f64::from(tone_power) * 2.0 / total_power) as f32;

        eprintln!(
            "received: rms {level:.0}, peak {peak}, clipped {clipped}/{}, tone fraction {tone_fraction:.3}",
            tail.len()
        );

        assert!(
            clipped == 0,
            "{clipped} samples clipped — the AGC or the gain stage is overdriving"
        );
        assert!(
            (0.05..=0.9).contains(&(level / 32768.0)),
            "level {:.3} of full scale is not a comfortable listening level",
            level / 32768.0
        );
        assert!(
            tone_fraction > 0.85,
            "only {tone_fraction:.2} of the energy is the tone — the rest is noise or distortion"
        );
    }

    /// At 5 300 km a 25 W beacon is around −96 dBm against a −120 dBm noise
    /// floor. That is a readable but noisy signal, and it should stay a *tone*
    /// with hiss on it, not a distorted mess.
    #[test]
    fn a_far_weak_signal_is_noisy_but_not_distorted() {
        let mut shard = Shard::new(13);
        let tx = shard.add_station("Q1A");
        let rx = shard.add_station("Q1B");
        shard.station_mut(tx).unwrap().position = GeoPoint::new(35.68, 139.69);
        shard.station_mut(rx).unwrap().position = GeoPoint::new(1.35, 103.82);
        shard.station_mut(tx).unwrap().rig.power_w = 25;
        shard.station_mut(tx).unwrap().set_ptt(true);

        let mut audio = Vec::new();
        for _ in 0..240 {
            shard
                .station_mut(tx)
                .unwrap()
                .push_mic(&tone(BLOCK, 800.0, 0.42));
            let outputs = shard.tick();
            let out = outputs.into_iter().find(|o| o.station == rx).unwrap();
            audio.extend_from_slice(&out.audio);
        }
        let tail = &audio[audio.len() / 2..];
        let total: f64 = tail
            .iter()
            .map(|s| {
                let v = f64::from(*s);
                v * v
            })
            .sum::<f64>()
            / tail.len() as f64;
        let tone_fraction = (f64::from(goertzel_power(tail, 800.0)) * 2.0 / total) as f32;
        let rms = total.sqrt() as f32;
        eprintln!(
            "far signal: rms {rms:.0}, tone fraction {tone_fraction:.3} ({:.1} dB SNR)",
            10.0 * (f64::from(tone_fraction) / (1.0 - f64::from(tone_fraction))).log10()
        );

        // A weak signal is *quiet*, by design: all the gain is in the IF strip
        // and the AGC only attenuates, so the operator turns the volume up
        // rather than the receiver dragging the noise floor up with it.
        assert!(
            rms > 300.0,
            "a readable signal should still be audible, rms {rms}"
        );
        assert!(
            tone_fraction > 0.75,
            "the tone was lost in noise: fraction {tone_fraction:.2}"
        );
    }
}
