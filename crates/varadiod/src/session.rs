//! One WebSocket connection, and the VARP session state machine.
//!
//! ```text
//!   connect ──▶ AwaitHello ──HELLO──▶ AwaitAuth ──AUTH──▶ Ready
//!                    │                    │                 │
//!                    │                    │                 ├─ RIG_SET / PTT / TX_AUDIO
//!                    └──── ERROR ─────────┴─────────────────┴─ BYE ──▶ close
//! ```
//!
//! In `Ready` the session is also a station on the live band: the engine pushes
//! audio, spectrum and meters into the same outbound channel this file writes
//! control replies to, which is why the socket is owned by a writer task
//! instead of by the read loop.

use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::SinkExt;
use futures_util::stream::{SplitSink, StreamExt};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tracing::{debug, info, warn};
use varp::{
    Auth, AuthResult, BandJoin, BatchWriter, Bye, Caps, Codec, ErrorCode, ErrorMsg, Flags, Frame,
    Hello, Limits, Message, PROTO_MAJOR, PROTO_MINOR, Ptt, RigState, StationDefine, Welcome,
};

use crate::state::{AppState, ConnectionGuard, SERVER_CAPS};

/// Queue depth for outbound frames.
///
/// At 50 audio frames a second this is one tick of headroom: deep enough to
/// absorb a scheduling hiccup, shallow enough that a stalled client fails fast
/// instead of accumulating a minute of stale audio.
const OUT_QUEUE: usize = 48;

/// How far through the handshake a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Nothing received yet; only `HELLO` is legal.
    AwaitHello,
    /// `WELCOME` sent; only `AUTH` is legal.
    AwaitAuth,
    /// Session established; the operational planes are open.
    Ready,
}

impl Phase {
    const fn name(self) -> &'static str {
        match self {
            Phase::AwaitHello => "await-hello",
            Phase::AwaitAuth => "await-auth",
            Phase::Ready => "ready",
        }
    }
}

/// What the frame loop should do after a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// Keep the connection.
    Continue,
    /// Close it.
    Close,
}

/// Drive one connection to completion.
pub async fn handle(socket: WebSocket, app: AppState, session_id: u64) {
    let guard = app.track_connection();
    let idle = app.idle_timeout;
    let (sink, mut stream) = socket.split();
    let (out_tx, out_rx) = mpsc::channel::<WsMessage>(OUT_QUEUE);
    let writer = tokio::spawn(write_loop(sink, out_rx));

    let mut sess = Session {
        app: app.clone(),
        _guard: guard,
        id: session_id,
        phase: Phase::AwaitHello,
        seq: 0,
        out: out_tx,
        station: None,
    };

    info!(session = session_id, "connection opened");

    loop {
        match timeout(idle, stream.next()).await {
            Err(_elapsed) => {
                debug!(session = session_id, "idle timeout");
                sess.send_bye("idle");
                break;
            }
            Ok(None) => {
                debug!(session = session_id, "peer closed the transport");
                break;
            }
            Ok(Some(Err(err))) => {
                warn!(session = session_id, error = %err, "websocket error");
                break;
            }
            Ok(Some(Ok(WsMessage::Close(frame)))) => {
                debug!(session = session_id, ?frame, "close frame");
                break;
            }
            Ok(Some(Ok(WsMessage::Binary(bytes)))) => {
                if sess.on_binary(&bytes).await == Outcome::Close {
                    break;
                }
            }
            Ok(Some(Ok(WsMessage::Text(_)))) => {
                // VARP is binary-only. Say so instead of silently dropping the
                // frame — a first-time implementer will hit exactly this.
                sess.send_error(
                    ErrorCode::BAD_PAYLOAD,
                    "VARP uses binary frames only",
                    true,
                    Some("expected a binary batch: u16 frame_count + frames".to_string()),
                );
            }
            Ok(Some(Ok(WsMessage::Ping(_) | WsMessage::Pong(_)))) => {
                // Transport-level keepalive; VARP has its own PING/PONG.
            }
        }
    }

    sess.leave_band();
    drop(sess.out);
    let _ = writer.await;
    info!(
        session = session_id,
        phase = sess.phase.name(),
        "connection closed"
    );
}

/// Owns the write half of the socket so audio and control can share one pipe.
async fn write_loop(mut sink: SplitSink<WebSocket, WsMessage>, mut rx: mpsc::Receiver<WsMessage>) {
    while let Some(frame) = rx.recv().await {
        if sink.send(frame).await.is_err() {
            return;
        }
    }
    let _ = sink.send(WsMessage::Close(None)).await;
}

/// Per-connection state.
#[derive(Debug)]
struct Session {
    app: AppState,
    /// Keeps the live-connection gauge accurate even on early return.
    _guard: ConnectionGuard,
    id: u64,
    phase: Phase,
    seq: u32,
    out: mpsc::Sender<WsMessage>,
    /// The station on the band, once authenticated.
    station: Option<u32>,
}

impl Session {
    /// Handle one WebSocket binary message, which must be a VARP batch.
    async fn on_binary(&mut self, bytes: &[u8]) -> Outcome {
        let frames = match varp::decode_batch(bytes) {
            Ok(frames) => frames,
            Err(err) => {
                let fatal = err.is_fatal();
                warn!(session = self.id, error = %err, fatal, "framing error");
                self.send_error(
                    ErrorCode::BAD_PAYLOAD,
                    "framing error",
                    !fatal,
                    Some(err.to_string()),
                );
                return if fatal {
                    Outcome::Close
                } else {
                    Outcome::Continue
                };
            }
        };

        for frame in frames {
            if self.on_frame(frame).await == Outcome::Close {
                return Outcome::Close;
            }
        }
        Outcome::Continue
    }

    /// Handle one decoded frame.
    async fn on_frame(&mut self, frame: Frame<'_>) -> Outcome {
        let msg_type = frame.header.msg_type;

        // A type we do not know is fine — unless the sender insists.
        if frame.header.flags.contains(Flags::MUST_UNDERSTAND) && !msg_type.is_implemented() {
            warn!(session = self.id, %msg_type, "unknown mandatory message");
            self.send_error(
                ErrorCode::PROTO_MISMATCH,
                format!("unsupported mandatory message type {msg_type}"),
                false,
                None,
            );
            return Outcome::Close;
        }

        let msg = match Message::decode_payload(msg_type, frame.payload) {
            Ok(msg) => msg,
            Err(err) => {
                warn!(session = self.id, %msg_type, error = %err, "malformed payload");
                self.send_error(
                    ErrorCode::BAD_PAYLOAD,
                    "malformed payload",
                    true,
                    Some(err.to_string()),
                );
                return Outcome::Continue;
            }
        };

        self.dispatch(msg).await
    }

    async fn dispatch(&mut self, msg: Message) -> Outcome {
        let received = msg.msg_type();
        match msg {
            Message::Hello(hello) => self.on_hello(hello).await,
            Message::Auth(auth) => self.on_auth(auth).await,

            Message::Ping(ping) => {
                self.send(&Message::Pong(varp::Pong {
                    t0_us: ping.t0_us,
                    t1_us: self.app.sim_now_us(),
                }));
                Outcome::Continue
            }

            Message::StationDefine(define) => self.on_station_define(define),
            Message::RigSet(set) => self.on_rig_set(set),
            Message::Ptt(ptt) => self.on_ptt(ptt),
            Message::TxAudio(audio) => self.on_tx_audio(audio),
            Message::BandJoin(join) => self.on_band_join(join),
            Message::BandLeave(leave) => self.on_band_join(BandJoin { band: leave.band }),

            Message::Bye(bye) => {
                debug!(session = self.id, reason = %bye.reason, "peer said BYE");
                Outcome::Close
            }

            // Server-only messages arriving from a client are a bug worth naming.
            Message::Welcome(_)
            | Message::AuthResult(_)
            | Message::Error(_)
            | Message::Pong(_)
            | Message::RigState(_)
            | Message::RxAudio(_)
            | Message::TxMeter(_)
            | Message::RxMixInfo(_)
            | Message::Spectrum(_) => {
                self.send_error(
                    ErrorCode::BAD_STATE,
                    "message is server-to-client only",
                    true,
                    Some(format!("received {received}")),
                );
                Outcome::Continue
            }

            Message::Unknown { msg_type, .. } => {
                debug!(session = self.id, %msg_type, "ignoring unimplemented message");
                Outcome::Continue
            }
        }
    }

    /// `HELLO` → validate versions, negotiate capabilities, answer `WELCOME`.
    async fn on_hello(&mut self, hello: Hello) -> Outcome {
        if self.phase != Phase::AwaitHello {
            self.send_error(
                ErrorCode::BAD_STATE,
                "HELLO must be the first message",
                false,
                Some(format!("session is in phase {}", self.phase.name())),
            );
            return Outcome::Close;
        }

        if hello.proto_major != u32::from(PROTO_MAJOR) {
            let detail = format!(
                "server speaks varp {PROTO_MAJOR}.{PROTO_MINOR}, client speaks {}.{}",
                hello.proto_major, hello.proto_minor
            );
            warn!(session = self.id, %detail, "protocol major mismatch");
            self.send_error(
                ErrorCode::PROTO_MISMATCH,
                "unsupported protocol major version",
                false,
                Some(detail),
            );
            return Outcome::Close;
        }

        if hello.capabilities.has_reserved_bits() {
            warn!(
                session = self.id,
                bits = format!("0x{:016x}", hello.capabilities.bits()),
                "client set reserved capability bits; masking them off"
            );
        }

        let client_caps = Caps::from_bits(hello.capabilities.bits() & Caps::ALL_KNOWN.bits());
        let negotiated = SERVER_CAPS & client_caps;
        info!(
            session = self.id,
            client = %hello.client_name,
            client_version = %hello.client_version,
            proto = format!("{}.{}", hello.proto_major, hello.proto_minor),
            transports = ?hello.transports,
            profile = ?hello.profile,
            offered = %client_caps,
            negotiated = %negotiated,
            "HELLO accepted"
        );

        let welcome = Welcome {
            server_id: self.app.server_id.to_string(),
            server_version: self.app.server_version.to_string(),
            proto_major: u32::from(PROTO_MAJOR),
            proto_minor: u32::from(PROTO_MINOR),
            capabilities: SERVER_CAPS,
            sim_epoch_us: self.app.sim_now_us(),
            sim_offset_s: 0,
            session_id: self.id,
            limits: Limits::default(),
        };
        self.send(&Message::Welcome(welcome));
        self.phase = Phase::AwaitAuth;
        Outcome::Continue
    }

    /// `AUTH` → join the band → `AUTH_RESULT`.
    async fn on_auth(&mut self, auth: Auth) -> Outcome {
        if self.phase != Phase::AwaitAuth {
            self.send_error(
                ErrorCode::BAD_STATE,
                "AUTH must follow WELCOME",
                false,
                Some(format!("session is in phase {}", self.phase.name())),
            );
            return Outcome::Close;
        }

        if auth.token.chars().count() > 4096 {
            self.send_error(
                ErrorCode::AUTH_FAILED,
                "token too long",
                false,
                Some(format!(
                    "{} characters, limit 4096",
                    auth.token.chars().count()
                )),
            );
            return Outcome::Close;
        }

        let identity = Identity::for_session(self.id, &auth.token);
        let station = self
            .app
            .live
            .join(identity.callsign.clone(), self.out.clone());
        self.station = Some(station);
        info!(
            session = self.id,
            user = %identity.user_id,
            callsign = %identity.callsign,
            station,
            guests = self.app.live.count(),
            "AUTH accepted, joined the band"
        );

        let result = AuthResult {
            ok: true,
            user_id: identity.user_id,
            callsign: identity.callsign,
            callsign_policy: "virtual-q".to_string(),
            detail: None,
        };
        self.send(&Message::AuthResult(result));
        self.phase = Phase::Ready;

        // Hand the client its radio immediately, so the UI has something to
        // draw before the first audio frame arrives.
        self.push_rig_state(None);
        Outcome::Continue
    }

    fn on_station_define(&mut self, define: StationDefine) -> Outcome {
        let Some(station) = self.station else {
            return self.not_ready();
        };
        let _ = self.app.live.with_station(station, |s| {
            s.callsign = define.callsign.clone();
            s.position =
                prop::GeoPoint::new(define.position.lat() as f32, define.position.lon() as f32);
            s.antenna = prop::Antenna::from_id(&define.antenna_id);
        });
        info!(
            session = self.id,
            callsign = %define.callsign,
            antenna = %define.antenna_id,
            lat = define.position.lat(),
            lon = define.position.lon(),
            "STATION_DEFINE applied"
        );
        self.push_rig_state(None);
        Outcome::Continue
    }

    fn on_rig_set(&mut self, set: varp::RigSet) -> Outcome {
        let Some(station) = self.station else {
            return self.not_ready();
        };
        let rejection = self
            .app
            .live
            .with_station(station, |s| s.rig.apply(&set).rejection)
            .unwrap_or_default();
        if let Some(why) = &rejection {
            info!(session = self.id, reason = %why, "RIG_SET partially refused");
        }
        self.push_rig_state(rejection);
        Outcome::Continue
    }

    fn on_ptt(&mut self, ptt: Ptt) -> Outcome {
        let Some(station) = self.station else {
            return self.not_ready();
        };

        if ptt.on {
            let mode = self
                .app
                .live
                .with_station(station, |s| (s.rig.mode, s.rig.can_transmit()))
                .unwrap_or((varp::Mode::Usb, false));
            if !mode.1 {
                self.send_error(
                    ErrorCode::NO_PRIVILEGE,
                    "this mode cannot be transmitted",
                    true,
                    Some(format!("{} is not implemented in M1 (SSB only)", mode.0)),
                );
                return Outcome::Continue;
            }
        }

        self.app.live.with_station(station, |s| s.set_ptt(ptt.on));
        debug!(session = self.id, on = ptt.on, "PTT");
        Outcome::Continue
    }

    fn on_tx_audio(&mut self, audio: varp::TxAudio) -> Outcome {
        let Some(station) = self.station else {
            return Outcome::Continue; // audio before auth is simply dropped
        };
        if audio.codec != Codec::Pcm16 || audio.sample_rate != dsp::SAMPLE_RATE {
            self.send_error(
                ErrorCode::BAD_PAYLOAD,
                "unsupported audio format",
                true,
                Some(format!(
                    "M1 expects PCM16 at {} Hz, got {:?} at {} Hz",
                    dsp::SAMPLE_RATE,
                    audio.codec,
                    audio.sample_rate
                )),
            );
            return Outcome::Continue;
        }

        let samples: Vec<i16> = audio
            .data
            .chunks_exact(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        self.app
            .live
            .with_station(station, |s| s.push_mic(&samples));
        Outcome::Continue
    }

    fn on_band_join(&mut self, join: BandJoin) -> Outcome {
        let Some(station) = self.station else {
            return self.not_ready();
        };
        self.app
            .live
            .with_station(station, |s| s.band = Some(join.band.clone()));
        debug!(session = self.id, band = %join.band, "joined band");
        Outcome::Continue
    }

    fn not_ready(&mut self) -> Outcome {
        self.send_error(
            ErrorCode::BAD_STATE,
            "session is not ready",
            false,
            Some(format!("session is in phase {}", self.phase.name())),
        );
        Outcome::Close
    }

    fn leave_band(&mut self) {
        if let Some(station) = self.station.take() {
            self.app.live.leave(station);
            info!(session = self.id, station, "left the band");
        }
    }

    fn push_rig_state(&mut self, rejection: Option<String>) {
        let Some(station) = self.station else {
            return;
        };
        let ionosphere = self.app.live.ionosphere();
        let state = self.app.live.with_station(station, |s| {
            let here = s.position;
            let fo_f2 = ionosphere.fo_f2_hz(here.lat, here.lon);
            RigState {
                settings: s.rig.to_set(),
                s_meter_dbm: s.last_s_meter_dbm.round() as i32,
                snr_db_x10: (s.last_snr_db * 10.0).round() as i32,
                rejection: rejection.clone(),
                fo_f2_hz: fo_f2.round() as u32,
                muf_1500_hz: (fo_f2 * prop::Ionosphere::muf_factor(1_500.0)).round() as u32,
            }
        });
        if let Some(state) = state {
            self.send(&Message::RigState(state));
        }
    }

    /// Encode and enqueue one message as a single-frame batch.
    fn send(&mut self, msg: &Message) {
        self.seq = self.seq.wrapping_add(1);
        let bytes = match msg.to_bytes(0, self.seq, self.app.sim_now_us()) {
            Ok(bytes) => bytes,
            Err(err) => {
                warn!(session = self.id, error = %err, "failed to encode {}", msg.msg_type());
                return;
            }
        };
        let mut batch = BatchWriter::new();
        if let Err(err) = batch.push_encoded(&bytes) {
            warn!(session = self.id, error = %err, "failed to batch {}", msg.msg_type());
            return;
        }
        if self
            .out
            .try_send(WsMessage::Binary(batch.finish().into()))
            .is_err()
        {
            debug!(
                session = self.id,
                "outbound queue full; dropped {}",
                msg.msg_type()
            );
        }
    }

    fn send_error(
        &mut self,
        code: ErrorCode,
        message: impl Into<String>,
        recoverable: bool,
        detail: Option<String>,
    ) {
        let mut err = ErrorMsg::new(code, message, recoverable);
        err.detail = detail;
        self.send(&Message::Error(err));
    }

    fn send_bye(&mut self, reason: &str) {
        self.send(&Message::Bye(Bye {
            reason: reason.to_string(),
        }));
    }
}

/// Who this session is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    user_id: String,
    callsign: String,
}

impl Identity {
    /// Derive an identity from the token.
    ///
    /// Guest sessions get a callsign derived from the session id; token sessions
    /// get one derived from a hash of the token, so that reconnecting yields the
    /// same callsign. Both use the `Q` prefix — a block the ITU assigns to no
    /// country, so a virtual operator can never be mistaken for a real one.
    fn for_session(session_id: u64, token: &str) -> Self {
        if token.is_empty() || token == "guest" {
            return Self {
                user_id: format!("guest-{session_id}"),
                callsign: virtual_callsign(session_id),
            };
        }
        let hash = fnv1a64(token.as_bytes());
        Self {
            user_id: format!("user-{hash:016x}"),
            callsign: virtual_callsign(hash),
        }
    }
}

/// `Q` + digit + three letters, derived deterministically from `seed`.
fn virtual_callsign(seed: u64) -> String {
    let digit = 1 + (seed % 9);
    let l1 = char::from(b'A' + ((seed / 9) % 26) as u8);
    let l2 = char::from(b'A' + ((seed / 234) % 26) as u8);
    let l3 = char::from(b'A' + ((seed / 6084) % 26) as u8);
    format!("Q{digit}{l1}{l2}{l3}")
}

/// FNV-1a, 64-bit. Not a cryptographic hash — only used to derive a stable
/// display callsign from a token.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_callsigns_are_q_prefixed_and_well_formed() {
        for id in [1u64, 2, 9, 10, 1_000, u64::MAX] {
            let ident = Identity::for_session(id, "");
            assert_eq!(
                ident.callsign.len(),
                5,
                "Q + digit + 3 letters: {}",
                ident.callsign
            );
            let chars: Vec<char> = ident.callsign.chars().collect();
            assert_eq!(chars[0], 'Q');
            assert!(chars[1].is_ascii_digit());
            assert!((1..=9).contains(&chars[1].to_digit(10).unwrap()));
            assert!(chars[2..].iter().all(|c| c.is_ascii_uppercase()));
        }
    }

    #[test]
    fn token_callsign_is_stable_across_sessions() {
        let a = Identity::for_session(1, "bearer-abc");
        let b = Identity::for_session(999, "bearer-abc");
        assert_eq!(
            a.callsign, b.callsign,
            "same token must map to the same operator"
        );
        assert_ne!(a.user_id, Identity::for_session(1, "").user_id);
    }

    #[test]
    fn different_sessions_get_different_callsigns() {
        assert_ne!(virtual_callsign(1), virtual_callsign(2));
    }

    #[test]
    fn fnv_is_deterministic() {
        assert_eq!(fnv1a64(b"varadio"), fnv1a64(b"varadio"));
        assert_ne!(fnv1a64(b"varadio"), fnv1a64(b"varadio "));
    }
}
