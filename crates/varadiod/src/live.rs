//! The live band: one shard, every session attached to it, and the 50 Hz loop
//! that turns simulation ticks into websocket frames.
//!
//! There is exactly one mutex. A tick holds it for a few hundred microseconds
//! (mixing 16 kHz blocks for a handful of stations), and every session handler
//! holds it for microseconds. Nothing holds it across an `await`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::ws::Message as WsMessage;
use tokio::sync::mpsc;
use tracing::warn;
use varp::{
    BatchWriter, Codec, Contributor, Message as Varp, RxAudio, RxMixInfo, Spectrum, TxMeter,
};

use shard::{Shard, SpectrumView, Station, StationId, StationOutput};

/// How often the band scope and the contributor list are emitted, in ticks.
const SIDEBAND_EVERY: u64 = 5;

/// One connected station's outbound channel.
#[derive(Debug)]
struct Link {
    out: mpsc::Sender<WsMessage>,
    seq_audio: u32,
    seq_spectrum: u32,
    seq_sideband: u32,
}

/// Shared, thread-safe handle to the band.
#[derive(Debug)]
pub struct Live {
    inner: Mutex<Inner>,
}

#[derive(Debug)]
struct Inner {
    shard: Shard,
    links: HashMap<StationId, Link>,
    ticks: u64,
    /// The band's resident stations, in band order.
    beacons: Vec<Beacon>,
}

/// A house station that keeps the band from being empty.
///
/// Not a traffic engine — that is M3. It exists so that opening the client for
/// the first time shows a signal on the waterfall and something in the speaker,
/// which is the difference between "the radio works" and "the radio is a black
/// screen with a noise floor".
#[derive(Debug)]
struct Beacon {
    station: StationId,
    phase: f32,
    /// A recording to broadcast instead of a tone.
    audio: Option<Arc<Vec<i16>>>,
    /// Where the loop is, in samples.
    position: usize,
}

/// Silence inserted between passes of a station's recording, in seconds.
const BEACON_GAP_SECONDS: u32 = 3;

/// The stations the band arrives populated with.
///
/// One signal on an empty band is a test fixture, not a band. Three stations at
/// three strengths across forty metres is what an operator actually tunes
/// across: a strong local, a mid-distance, and something weak enough that you
/// have to work at it. They all play the same recording — you can only ever
/// hear one, because they are twelve kilohertz apart and the channel filter is
/// two — but they are at different places, powers and points in the loop.
///
/// callsign, latitude, longitude, frequency, watts, offset into the recording
const HOUSE_STATIONS: [(&str, f32, f32, u64, u32, f64); 3] = [
    ("Q1VAR", 35.68, 139.69, 7_050_000, 100, 0.0),
    ("Q1DXC", 43.06, 141.35, 7_062_000, 25, 8.0),
    ("Q1BPM", 37.57, 126.98, 7_042_000, 5, 15.5),
];

impl Beacon {
    fn new(station: StationId, audio: Option<Arc<Vec<i16>>>, start_s: f64) -> Self {
        let position = audio
            .as_ref()
            .map(|a| ((start_s * f64::from(dsp::SAMPLE_RATE)) as usize) % a.len().max(1))
            .unwrap_or(0);
        Self {
            station,
            phase: 0.0,
            audio,
            position,
        }
    }

    /// Generate one block, either from the loaded recording or from a note.
    ///
    /// A recording is looped with a gap of silence between passes, so it reads
    /// as a station calling CQ and then listening rather than as a tape loop.
    fn block(&mut self) -> [i16; dsp::BLOCK] {
        let mut out = [0i16; dsp::BLOCK];

        if let Some(audio) = &self.audio {
            let gap = dsp::SAMPLE_RATE as usize * BEACON_GAP_SECONDS as usize;
            let period = audio.len() + gap;
            for sample in out.iter_mut() {
                *sample = if self.position < audio.len() {
                    audio[self.position]
                } else {
                    0
                };
                self.position = (self.position + 1) % period;
            }
            return out;
        }

        let step = 2.0 * std::f32::consts::PI * 800.0 / dsp::SAMPLE_RATE as f32;
        for (index, sample) in out.iter_mut().enumerate() {
            let ramp = (index as f32 / 48.0).min(1.0);
            let value = (self.phase.sin() * 0.42) * ramp;
            self.phase += step;
            if self.phase > 2.0 * std::f32::consts::PI {
                self.phase -= 2.0 * std::f32::consts::PI;
            }
            *sample = (value * 32767.0) as i16;
        }
        out
    }
}

impl Live {
    /// Build a band with a deterministic noise seed and a house station that
    /// plays a tone.
    pub fn new(seed: u64) -> Arc<Live> {
        Self::with_beacon_audio(seed, None)
    }

    /// Build a band whose house station broadcasts `audio` (16 kHz mono PCM16)
    /// instead of a tone, looping it with a pause between passes.
    pub fn with_beacon_audio(seed: u64, audio: Option<Arc<Vec<i16>>>) -> Arc<Live> {
        let mut shard = Shard::new(seed);
        let mut beacons = Vec::with_capacity(HOUSE_STATIONS.len());
        for (callsign, lat, lon, freq, power, start_s) in HOUSE_STATIONS {
            let station = shard.add_station(callsign);
            if let Some(house) = shard.station_mut(station) {
                house.position = prop::GeoPoint::new(lat, lon);
                house.rig.apply(&varp::RigSet {
                    rx_freq_hz: Some(freq),
                    mode: Some(varp::Mode::Lsb),
                    power_w: Some(power),
                    filter_bw_hz: Some(2400),
                    ..varp::RigSet::default()
                });
            }
            beacons.push(Beacon::new(station, audio.clone(), start_s));
        }
        Arc::new(Live {
            inner: Mutex::new(Inner {
                shard,
                links: HashMap::new(),
                ticks: 0,
                beacons,
            }),
        })
    }

    /// Admit a new station and wire it to an outbound channel.
    pub fn join(&self, callsign: impl Into<String>, out: mpsc::Sender<WsMessage>) -> StationId {
        let mut inner = self.inner.lock().expect("live lock poisoned");
        let id = inner.shard.add_station(callsign);
        inner.links.insert(
            id,
            Link {
                out,
                seq_audio: 0,
                seq_spectrum: 0,
                seq_sideband: 0,
            },
        );
        id
    }

    /// Remove a station and its link.
    pub fn leave(&self, station: StationId) {
        let mut inner = self.inner.lock().expect("live lock poisoned");
        inner.links.remove(&station);
        inner.shard.remove_station(station);
    }

    /// Run a closure against one station's radio state.
    pub fn with_station<R>(
        &self,
        station: StationId,
        f: impl FnOnce(&mut Station) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock().expect("live lock poisoned");
        inner.shard.station_mut(station).map(f)
    }

    /// The ionosphere in use, for reporting.
    pub fn ionosphere(&self) -> prop::Ionosphere {
        self.inner
            .lock()
            .expect("live lock poisoned")
            .shard
            .ionosphere()
    }

    /// Number of stations on the band.
    pub fn count(&self) -> usize {
        self.inner.lock().expect("live lock poisoned").shard.len()
    }

    /// How many 20 ms blocks have been simulated.
    ///
    /// Compared against uptime this says whether the simulation is keeping
    /// real time. If it is not, listeners hear gaps, and a waterfall that
    /// stutters is the first symptom.
    pub fn ticks(&self) -> u64 {
        self.inner.lock().expect("live lock poisoned").ticks
    }

    /// Advance the simulation and push frames to every attached session.
    pub fn tick(&self) {
        let mut guard = self.inner.lock().expect("live lock poisoned");
        let Inner {
            shard,
            links,
            ticks,
            beacons,
        } = &mut *guard;
        *ticks += 1;
        let tick_index = *ticks;
        let sim_time_us = now_us();

        // The ionosphere runs on real time. Without this the model is frozen at
        // whatever hour it was built with, and every band works the same way at
        // noon and at midnight.
        let utc_hour = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| (d.as_secs() % 86_400) as f32 / 3_600.0)
            .unwrap_or(12.0);
        shard.set_utc_hour(utc_hour);

        // Key the house stations before the shard runs, so they are just other
        // transmitters as far as the mixer is concerned. They stay keyed: each
        // recording carries its own pauses, and a keyed transmitter with a
        // silent envelope radiates nothing.
        for beacon in beacons.iter_mut() {
            let block = beacon.block();
            if let Some(station) = shard.station_mut(beacon.station) {
                if !station.ptt {
                    station.set_ptt(true);
                }
                station.push_mic(&block);
            }
        }

        let outputs = shard.tick();
        let with_sideband = tick_index % SIDEBAND_EVERY == 0;

        for output in outputs {
            let Some(link) = links.get_mut(&output.station) else {
                continue;
            };

            if let Some(frame) = audio_frame(&output, &mut link.seq_audio, sim_time_us) {
                send(link, frame);
            }

            if let Some(meter) = output.meter {
                let message = Varp::TxMeter(TxMeter {
                    pep_w_x10: (meter.pep_w * 10.0).round() as u32,
                    avg_w_x10: (meter.avg_w * 10.0).round() as u32,
                    swr_x100: (meter.swr * 100.0).round() as u32,
                    alc_pct: meter.alc_pct.round() as u32,
                });
                link.seq_sideband = link.seq_sideband.wrapping_add(1);
                if let Some(frame) = encode(&message, 0, link.seq_sideband, sim_time_us) {
                    send(link, frame);
                }
            }

            let ionosphere = shard.ionosphere();

            if with_sideband {
                // A periodic authoritative snapshot: it carries the live
                // S-meter, and it quietly corrects any optimistic change the
                // client made in the UI.
                if let Some(station) = shard.station(output.station) {
                    // What the ionosphere is doing over this operator's own
                    // position, so the UI can say which bands are open instead
                    // of leaving them to infer it from the clock.
                    let here = station.position;
                    let fo_f2 = ionosphere.fo_f2_hz(here.lat, here.lon);
                    let muf_1500 = fo_f2 * prop::Ionosphere::muf_factor(1_500.0);
                    let state = Varp::RigState(varp::RigState {
                        settings: station.rig.to_set(),
                        s_meter_dbm: station.last_s_meter_dbm.round() as i32,
                        snr_db_x10: (station.last_snr_db * 10.0).round() as i32,
                        rejection: None,
                        fo_f2_hz: fo_f2.round() as u32,
                        muf_1500_hz: muf_1500.round() as u32,
                    });
                    link.seq_sideband = link.seq_sideband.wrapping_add(1);
                    if let Some(frame) = encode(&state, 0, link.seq_sideband, sim_time_us) {
                        send(link, frame);
                    }
                }

                let mix = Varp::RxMixInfo(RxMixInfo {
                    contributors: output
                        .contributors
                        .iter()
                        .map(|c| Contributor {
                            station_id: c.station_id,
                            callsign: c.callsign.clone(),
                            offset_hz: c.offset_hz,
                            level_dbm: c.level_dbm.round() as i32,
                            snr_db_x10: (c.snr_db * 10.0).round() as i32,
                            mode: c.mode,
                            distance_km: c.distance_km.round() as u32,
                        })
                        .collect(),
                });
                link.seq_sideband = link.seq_sideband.wrapping_add(1);
                if let Some(frame) = encode(&mix, 0, link.seq_sideband, sim_time_us) {
                    send(link, frame);
                }

                if let Some(view) = shard.spectrum(output.station) {
                    link.seq_spectrum = link.seq_spectrum.wrapping_add(1);
                    let message = Varp::Spectrum(spectrum_message(view));
                    if let Some(frame) = encode(&message, 32, link.seq_spectrum, sim_time_us) {
                        send(link, frame);
                    }
                }
            }
        }
    }
}

fn spectrum_message(view: SpectrumView) -> Spectrum {
    Spectrum {
        freq_start_hz: view.freq_start_hz,
        bin_width_hz: view.bin_width_hz,
        bin_count: view.bins.len() as u16,
        base_dbm: view.base_dbm,
        bins: view.bins,
    }
}

fn audio_frame(output: &StationOutput, seq: &mut u32, sim_time_us: u64) -> Option<WsMessage> {
    let mut data = Vec::with_capacity(output.audio.len() * 2);
    for sample in &output.audio {
        data.extend_from_slice(&sample.to_le_bytes());
    }
    *seq = seq.wrapping_add(1);
    let message = Varp::RxAudio(RxAudio {
        codec: Codec::Pcm16,
        channels: 1,
        sample_rate: dsp::SAMPLE_RATE,
        frame_samples: output.audio.len() as u32,
        tx_origin: output.tx_origin.unwrap_or(0),
        data,
    });
    encode(&message, 1, *seq, sim_time_us)
}

fn encode(message: &Varp, stream: u16, seq: u32, sim_time_us: u64) -> Option<WsMessage> {
    let bytes = match message.to_bytes(stream, seq, sim_time_us) {
        Ok(bytes) => bytes,
        Err(err) => {
            warn!(error = %err, "failed to encode {}", message.msg_type());
            return None;
        }
    };
    let mut batch = BatchWriter::new();
    if let Err(err) = batch.push_encoded(&bytes) {
        warn!(error = %err, "failed to batch {}", message.msg_type());
        return None;
    }
    Some(WsMessage::Binary(batch.finish().into()))
}

fn send(link: &Link, frame: WsMessage) {
    // Full channel means the reader is behind. Dropping the frame is the right
    // answer for real-time audio: a stale sample is worse than a missing one.
    if link.out.try_send(frame).is_err() {
        // Nothing to log: at 50 frames a second this would flood the log.
    }
}

/// Wall-clock microseconds. The simulation clock, for now, is the real one.
pub fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}
