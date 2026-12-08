//! End-to-end audio over VARP: two clients, one band, real mixing.
//!
//! This is the M1 acceptance test. Nothing here inspects the engine directly —
//! it drives two websockets the way a browser would and listens to what comes
//! back, so a regression anywhere between the microphone and the speaker fails
//! it.
//!
//! Two independent things are checked, because they can fail separately:
//!
//! * **audio** — a tone that was keyed on one station is audible at the other;
//! * **analysis** — `RX_MIX_INFO` names the station the physics says is in the
//!   passband, and names nobody when it is not.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use varp::{
    Auth, BatchWriter, Codec, GeoPoint, Hello, Message, Mode, Profile, Ptt, PttSource, RigSet,
    StationDefine, TxAudio,
};

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const FRAME: usize = 320;
const SAMPLE_RATE: u32 = 16_000;
const SIM_TIME_US: u64 = 1_700_000_000_000_000;

async fn spawn_server() -> SocketAddr {
    let state = varadiod::AppState::new("varadiod-audio-test", Duration::from_secs(30));
    varadiod::spawn_simulation(state.clone());
    let router = varadiod::http::router(state, None);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    addr
}

async fn connect(addr: SocketAddr) -> Ws {
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("connect");
    ws
}

async fn send(ws: &mut Ws, message: &Message) {
    let bytes = message.to_bytes(0, 1, SIM_TIME_US).expect("encode");
    let mut batch = BatchWriter::new();
    batch.push_encoded(&bytes).expect("batch");
    ws.send(WsMsg::binary(batch.finish())).await.expect("send");
}

/// Next control message, skipping the 50 Hz sample plane but keeping
/// `RX_MIX_INFO` (which lives on the control stream).
async fn recv_control(ws: &mut Ws) -> Message {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("timed out")
            .expect("stream ended")
            .expect("transport");
        if let WsMsg::Binary(data) = frame {
            let frames = varp::decode_batch(&data).expect("batch");
            let message = Message::decode_payload(frames[0].header.msg_type, frames[0].payload)
                .expect("payload");
            match message {
                Message::RxAudio(_) | Message::Spectrum(_) | Message::TxMeter(_) => continue,
                other => return other,
            }
        }
    }
}

async fn handshake(ws: &mut Ws) {
    send(
        ws,
        &Message::Hello(Hello {
            proto_major: 1,
            proto_minor: 0,
            client_name: "varadiod-audio-test".into(),
            client_version: "0.1.0".into(),
            capabilities: varp::Caps(1 << 1),
            transports: vec!["wss".into()],
            profile: Profile::Standard,
            locale: None,
        }),
    )
    .await;
    assert!(matches!(recv_control(ws).await, Message::Welcome(_)));
    send(
        ws,
        &Message::Auth(Auth {
            token: String::new(),
        }),
    )
    .await;
    assert!(matches!(recv_control(ws).await, Message::AuthResult(_)));
}

async fn define(ws: &mut Ws, callsign: &str, lat: f64, lon: f64) {
    send(
        ws,
        &Message::StationDefine(StationDefine {
            callsign: callsign.into(),
            license: "general".into(),
            region: "IARU-R3".into(),
            position: GeoPoint::from_degrees(lat, lon),
            antenna_id: "dipole".into(),
            max_power_w: 100,
            qth: None,
        }),
    )
    .await;
}

async fn tune(ws: &mut Ws, freq_hz: u64, mode: Mode, power_w: u32) {
    send(
        ws,
        &Message::RigSet(RigSet {
            rx_freq_hz: Some(freq_hz),
            mode: Some(mode),
            power_w: Some(power_w),
            filter_bw_hz: Some(2400),
            ..RigSet::default()
        }),
    )
    .await;
    // Wait for one authoritative echo: `STATION_DEFINE` and `RIG_SET` each
    // produce one, and draining both keeps the next step from racing them.
    loop {
        if matches!(recv_control(ws).await, Message::RigState(_)) {
            return;
        }
    }
}

fn tone_block() -> Vec<i16> {
    (0..FRAME)
        .map(|i| {
            let phase = 2.0 * std::f64::consts::PI * 1000.0 * i as f64 / f64::from(SAMPLE_RATE);
            (phase.sin() * 0.5 * 32767.0) as i16
        })
        .collect()
}

async fn send_audio(ws: &mut Ws, samples: &[i16]) {
    let mut data = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        data.extend_from_slice(&sample.to_le_bytes());
    }
    send(
        ws,
        &Message::TxAudio(TxAudio {
            codec: Codec::Pcm16,
            channels: 1,
            sample_rate: SAMPLE_RATE,
            frame_samples: samples.len() as u32,
            data,
        }),
    )
    .await;
}

fn rms(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

#[derive(Debug, Default)]
struct Snapshot {
    /// Loudest audio block seen in the window.
    peak_rms: f32,
    /// Every callsign that appeared in `RX_MIX_INFO` at least once.
    heard: HashSet<String>,
    /// Callsigns whose reported offset put them inside the passband.
    ///
    /// The mix info annotates the whole panadapter, not the passband, so being
    /// listed is not the same as being audible — and since the band now carries
    /// resident stations, "no contributors at all" stopped meaning "silence".
    in_passband: HashSet<String>,
    /// Every (callsign, offset) seen, for diagnosing a failure.
    offsets: Vec<(String, i32)>,
    /// Most recent predicted level for the first contributor.
    level_dbm: Option<i32>,
    /// Everything received, so a test can measure a note rather than a level.
    samples: Vec<i16>,
    /// Most recent predicted offset for the first contributor.
    offset_hz: Option<i32>,
}

/// Listen for `window` and summarise the sample plane.
async fn observe(ws: &mut Ws, window: Duration) -> Snapshot {
    let deadline = Instant::now() + window;
    let mut snapshot = Snapshot::default();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return snapshot;
        }
        let frame = match tokio::time::timeout(remaining, ws.next()).await {
            Ok(Some(Ok(WsMsg::Binary(data)))) => data,
            Ok(Some(Ok(_))) => continue,
            _ => return snapshot,
        };
        let Ok(frames) = varp::decode_batch(&frame) else {
            continue;
        };
        for frame in frames {
            match Message::decode_payload(frame.header.msg_type, frame.payload) {
                Ok(Message::RxAudio(audio)) => {
                    let samples: Vec<i16> = audio
                        .data
                        .chunks_exact(2)
                        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                        .collect();
                    snapshot.peak_rms = snapshot.peak_rms.max(rms(&samples));
                    snapshot.samples.extend_from_slice(&samples);
                }
                Ok(Message::RxMixInfo(info)) => {
                    // A passband is a *now* question, so it describes the latest
                    // frame only. Accumulating it would let a frame that arrived
                    // before a retune fail a test about the frequency after it.
                    snapshot.in_passband.clear();
                    snapshot.offsets.clear();
                    for contributor in info.contributors {
                        snapshot.heard.insert(contributor.callsign.clone());
                        snapshot
                            .offsets
                            .push((contributor.callsign.clone(), contributor.offset_hz));
                        if contributor.offset_hz.abs() <= 1_200 {
                            snapshot.in_passband.insert(contributor.callsign.clone());
                        }
                        snapshot.level_dbm.get_or_insert(contributor.level_dbm);
                        snapshot.offset_hz.get_or_insert(contributor.offset_hz);
                    }
                }
                _ => {}
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_clients_talk_over_ssb_and_ten_kilohertz_is_silence() {
    let addr = spawn_server().await;
    let mut a = connect(addr).await;
    let mut b = connect(addr).await;

    handshake(&mut a).await;
    handshake(&mut b).await;
    define(&mut a, "Q1AAA", 31.23, 121.47).await;
    define(&mut b, "Q1BBB", 32.06, 118.80).await;
    tune(&mut a, 7_030_000, Mode::Lsb, 100).await;
    tune(&mut b, 7_030_000, Mode::Lsb, 100).await;

    // Key a 1 kHz tone on A for four seconds, in the background.
    let transmitter = tokio::spawn(async move {
        send(
            &mut a,
            &Message::Ptt(Ptt {
                on: true,
                source: PttSource::Mic,
            }),
        )
        .await;
        let block = tone_block();
        for _ in 0..200 {
            send_audio(&mut a, &block).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        send(
            &mut a,
            &Message::Ptt(Ptt {
                on: false,
                source: PttSource::Mic,
            }),
        )
        .await;
    });

    // Let the modulator and the channel filters warm up.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let on_frequency = observe(&mut b, Duration::from_millis(1000)).await;
    assert!(
        on_frequency.peak_rms > 500.0,
        "B never heard A on 7.030: peak RMS {}",
        on_frequency.peak_rms
    );
    assert!(
        on_frequency.heard.contains("Q1AAA"),
        "mix info did not name the transmitter: {:?}",
        on_frequency.heard
    );
    assert_eq!(
        on_frequency.offset_hz,
        Some(0),
        "both stations are on the same frequency"
    );

    // Retune B ten kilohertz away. Same transmitter, same power, same antenna —
    // only the frequency changed, and it must fall outside the passband.
    // Ten kilohertz *down*, into a gap the resident stations do not occupy:
    // 7.042 would put the band's own Q1BPM inside the passband, which is not
    // a bug in the radio but a bug in the test's assumption that the band is
    // empty.
    tune(&mut b, 7_020_000, Mode::Lsb, 100).await;
    // Flush, don't sleep. The writer's queue holds up to a second of audio; a
    // sleep leaves it queued and the next observation then measures the
    // previous tuning. Reading and discarding is what actually drains it.
    let _stale = observe(&mut b, Duration::from_millis(1_800)).await;

    let off_frequency = observe(&mut b, Duration::from_millis(900)).await;
    assert!(
        off_frequency.in_passband.is_empty(),
        "10 kHz away still had in-passband contributors: {:?}",
        off_frequency.in_passband
    );
    assert!(
        off_frequency.peak_rms < 500.0,
        "10 kHz away still produced audio: RMS {}",
        off_frequency.peak_rms
    );

    transmitter.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_strong_signal_reports_a_believable_level() {
    let addr = spawn_server().await;
    let mut a = connect(addr).await;
    let mut b = connect(addr).await;

    handshake(&mut a).await;
    handshake(&mut b).await;
    define(&mut a, "Q1AAA", 31.23, 121.47).await;
    define(&mut b, "Q1BBB", 32.06, 118.80).await;
    tune(&mut a, 14_200_000, Mode::Usb, 100).await;
    tune(&mut b, 14_200_000, Mode::Usb, 100).await;

    let transmitter = tokio::spawn(async move {
        send(
            &mut a,
            &Message::Ptt(Ptt {
                on: true,
                source: PttSource::Mic,
            }),
        )
        .await;
        let block = tone_block();
        for _ in 0..150 {
            send_audio(&mut a, &block).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });

    tokio::time::sleep(Duration::from_millis(500)).await;
    let snapshot = observe(&mut b, Duration::from_millis(900)).await;

    let level = snapshot
        .level_dbm
        .expect("no contributor level was reported");
    // 100 W into dipoles over ~270 km on 20 m: free space plus the M1 skywave
    // allowance lands near −73 dBm, which is S9. Allow the whole S-meter span.
    assert!(
        (-110..=-40).contains(&level),
        "predicted level {level} dBm is not believable"
    );
    assert!(
        snapshot.peak_rms > 500.0,
        "audio was silent, RMS {}",
        snapshot.peak_rms
    );

    transmitter.abort();
}

/// Power at one frequency, the way a decoder measures it.
fn tone_power(samples: &[i16], hz: f64) -> f64 {
    let omega = 2.0 * std::f64::consts::PI * hz / 16_000.0;
    let coeff = 2.0 * omega.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for sample in samples {
        let s0 = f64::from(*sample) + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    s1 * s1 + s2 * s2 - coeff * s1 * s2
}

/// CW from one client to another, over the real socket.
///
/// The decoder tests prove the algorithm and the shard tests prove the keying;
/// this proves the two are connected — that a key pushed into one websocket
/// arrives at another as a note, and stops when the key does.
#[tokio::test]
async fn cw_arrives_at_the_other_station_as_a_note() {
    let addr = spawn_server().await;
    let mut a = connect(addr).await;
    let mut b = connect(addr).await;
    handshake(&mut a).await;
    handshake(&mut b).await;

    // A transmits on 7.050, B listens seven hundred hertz up: that difference
    // is the note, which is what CW is.
    tune(&mut a, 7_050_000, Mode::Cw, 100).await;
    tune(&mut b, 7_050_700, Mode::Cw, 100).await;
    send(
        &mut a,
        &Message::Ptt(Ptt {
            on: true,
            source: PttSource::Mic,
        }),
    )
    .await;
    let _settle = observe(&mut b, Duration::from_millis(900)).await;

    // Key down: a loud block is the key closed, and the shard follows it.
    for _ in 0..25 {
        send_audio(&mut a, &[20_000i16; 320]).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let during = observe(&mut b, Duration::from_millis(600)).await;

    // Key up.
    for _ in 0..25 {
        send_audio(&mut a, &[0i16; 320]).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let after = observe(&mut b, Duration::from_millis(600)).await;

    let sounding = tone_power(&during.samples, 700.0);
    let silent = tone_power(&after.samples, 700.0);
    eprintln!("during {sounding:.0}, after {silent:.0}");
    assert!(sounding > 1.0e6, "no note arrived: {sounding:.0}");
    assert!(
        silent < sounding * 0.05,
        "the note continued after the key opened: {silent:.0} against {sounding:.0}"
    );
}
