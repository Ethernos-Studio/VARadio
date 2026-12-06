//! Push a recorded voice through the real signal chain, offline.
//!
//! This is the same `Shard` the server runs — same modulator, same propagation,
//! same filter, same AGC — driven by a file instead of a websocket. It exists so
//! that "does it sound right?" can be answered with numbers and a WAV file
//! rather than by opening two browser tabs and guessing.
//!
//! ```text
//! cargo run --release -p shard --example relay -- \
//!     in.s16le out.s16le 1800 100
//! ```
//!
//! Arguments: input raw PCM16 mono 16 kHz, output path, path length in km,
//! transmitter power in watts.

use std::env;
use std::fs;

use prop::GeoPoint;
use shard::Shard;

const SAMPLE_RATE: f64 = 16_000.0;
const BLOCK: usize = 320;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: relay <in.s16le> <out.s16le> [distance_km] [power_w]");
        std::process::exit(2);
    }
    let distance_km: f64 = args
        .get(3)
        .map(|s| s.parse())
        .transpose()?
        .unwrap_or(1800.0);
    let power_w: u32 = args.get(4).map(|s| s.parse()).transpose()?.unwrap_or(100);

    let raw = fs::read(&args[1])?;
    let input: Vec<i16> = raw
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    if input.is_empty() {
        return Err("input is empty".into());
    }

    // Place the two stations on a meridian so the path length is exactly what
    // was asked for: one degree of latitude is 111.19 km.
    let latitude = (distance_km / 111.19) as f32;

    let mut shard = Shard::new(0xA5A5_1234);
    let tx = shard.add_station("Q1ASA");
    let rx = shard.add_station("Q1RX");
    {
        let station = shard.station_mut(tx).unwrap();
        station.position = GeoPoint::new(0.0, 0.0);
        station.rig.power_w = power_w;
        station.set_ptt(true);
    }
    shard.station_mut(rx).unwrap().position = GeoPoint::new(latitude, 0.0);
    if args.get(5).map(String::as_str) == Some("off") {
        // AGC is a time-varying gain: it is supposed to change the waveform.
        // Turning it off gives a clean measurement of everything else.
        shard.station_mut(rx).unwrap().rig.agc = shard::AgcSetting::Off;
    }

    let blocks = input.len().div_ceil(BLOCK) + 20; // a little tail for the filters
    let mut output: Vec<i16> = Vec::with_capacity(blocks * BLOCK);
    let mut source = input.iter().copied().chain(std::iter::repeat(0));

    let mut power_sum = 0.0f64;
    let mut power_count = 0usize;

    for _ in 0..blocks {
        let block: Vec<i16> = (0..BLOCK).map(|_| source.next().unwrap_or(0)).collect();
        shard.station_mut(tx).unwrap().push_mic(&block);
        let outputs = shard.tick();
        let heard = outputs
            .iter()
            .find(|o| o.station == rx)
            .expect("the listener always produces output");
        for sample in &heard.audio {
            output.push(*sample);
            let value = f64::from(*sample);
            power_sum += value * value;
            power_count += 1;
        }
        if power_count == BLOCK * 10 {
            eprintln!(
                "received level after 200 ms: {:.1} dBFS, S-meter {:.1} dBm",
                10.0 * (power_sum / power_count as f64).sqrt().log10() / 1.0
                    - 20.0 * 32768.0f64.log10(),
                f64::from(heard.s_meter_dbm)
            );
            power_count += 1; // only print once
        }
    }

    let bytes: Vec<u8> = output.iter().flat_map(|s| s.to_le_bytes()).collect();
    fs::write(&args[2], bytes)?;

    let peak = output.iter().map(|s| s.abs()).max().unwrap_or(0);
    let clipped = output.iter().filter(|s| s.abs() >= 32_700).count();
    let rms = (output
        .iter()
        .map(|s| {
            let v = f64::from(*s);
            v * v
        })
        .sum::<f64>()
        / output.len() as f64)
        .sqrt();
    eprintln!(
        "{:.2} s in, {:.2} s out, peak {peak}, rms {rms:.0}, clipped {clipped}, rate {SAMPLE_RATE}",
        input.len() as f64 / SAMPLE_RATE,
        output.len() as f64 / SAMPLE_RATE
    );
    if clipped > 0 {
        eprintln!("WARNING: {clipped} samples clipped");
    }
    Ok(())
}
