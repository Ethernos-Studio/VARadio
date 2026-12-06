//! One WebSocket connection, and the VARP handshake state machine.
//!
//! ```text
//!   connect ──▶ AwaitHello ──HELLO──▶ AwaitAuth ──AUTH──▶ Ready
//!                    │                    │                 │
//!                    │                    │                 ├─ PING / PONG
//!                    └──── ERROR ─────────┴─────────────────┴─ BYE ──▶ close
//! ```
//!
//! Everything is server-authoritative: the client may *ask*, the server decides
//! and always answers with the state it actually applied.

use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::SinkExt;
use futures_util::stream::{SplitSink, StreamExt};
use tokio::time::timeout;
use tracing::{debug, info, warn};
use varp::{
    Auth, AuthResult, BatchWriter, Bye, Caps, ErrorCode, ErrorMsg, Flags, Frame, Hello, Limits,
    Message, PROTO_MAJOR, PROTO_MINOR, Pong, Welcome,
};

use crate::state::{AppState, ConnectionGuard, SERVER_CAPS};

/// The write half of the WebSocket.
type Sink = SplitSink<WebSocket, WsMessage>;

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
    let (mut tx, mut rx) = socket.split();

    let mut sess = Session {
        app: app.clone(),
        _guard: guard,
        id: session_id,
        phase: Phase::AwaitHello,
        out_seq: 0,
        client_name: String::from("-"),
        client_caps: Caps::NONE,
        negotiated: Caps::NONE,
    };

    info!(session = session_id, "connection opened");

    loop {
        match timeout(idle, rx.next()).await {
            Err(_elapsed) => {
                debug!(session = session_id, "idle timeout");
                sess.send_bye(&mut tx, "idle").await;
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
                if sess.on_binary(&mut tx, &bytes).await == Outcome::Close {
                    break;
                }
            }
            Ok(Some(Ok(WsMessage::Text(_)))) => {
                // VARP is binary-only. Say so instead of silently dropping the
                // frame — a first-time implementer will hit exactly this.
                sess.send_error(
                    &mut tx,
                    ErrorCode::BAD_PAYLOAD,
                    "VARP uses binary frames only",
                    true,
                    Some("expected a binary batch: u16 frame_count + frames".to_string()),
                )
                .await;
            }
            Ok(Some(Ok(WsMessage::Ping(_) | WsMessage::Pong(_)))) => {
                // Transport-level keepalive; VARP has its own PING/PONG.
            }
        }
    }

    let _ = tx.send(WsMessage::Close(None)).await;
    info!(
        session = session_id,
        phase = sess.phase.name(),
        "connection closed"
    );
}

/// Per-connection state.
#[derive(Debug)]
struct Session {
    app: AppState,
    /// Keeps the live-connection gauge accurate even on early return.
    _guard: ConnectionGuard,
    id: u64,
    phase: Phase,
    out_seq: u32,
    client_name: String,
    client_caps: Caps,
    negotiated: Caps,
}

impl Session {
    /// Handle one WebSocket binary message, which must be a VARP batch.
    async fn on_binary(&mut self, tx: &mut Sink, bytes: &[u8]) -> Outcome {
        let frames = match varp::decode_batch(bytes) {
            Ok(frames) => frames,
            Err(err) => {
                let fatal = err.is_fatal();
                warn!(session = self.id, error = %err, fatal, "framing error");
                self.send_error(
                    tx,
                    ErrorCode::BAD_PAYLOAD,
                    "framing error",
                    !fatal,
                    Some(err.to_string()),
                )
                .await;
                return if fatal {
                    Outcome::Close
                } else {
                    Outcome::Continue
                };
            }
        };

        for frame in frames {
            if self.on_frame(tx, frame).await == Outcome::Close {
                return Outcome::Close;
            }
        }
        Outcome::Continue
    }

    /// Handle one decoded frame.
    async fn on_frame(&mut self, tx: &mut Sink, frame: Frame<'_>) -> Outcome {
        let msg_type = frame.header.msg_type;

        // A type we do not know is fine — unless the sender insists.
        if frame.header.flags.contains(Flags::MUST_UNDERSTAND) && !msg_type.is_implemented() {
            warn!(session = self.id, %msg_type, "unknown mandatory message");
            self.send_error(
                tx,
                ErrorCode::PROTO_MISMATCH,
                format!("unsupported mandatory message type {msg_type}"),
                false,
                None,
            )
            .await;
            return Outcome::Close;
        }

        let msg = match Message::decode_payload(msg_type, frame.payload) {
            Ok(msg) => msg,
            Err(err) => {
                warn!(session = self.id, %msg_type, error = %err, "malformed payload");
                self.send_error(
                    tx,
                    ErrorCode::BAD_PAYLOAD,
                    "malformed payload",
                    true,
                    Some(err.to_string()),
                )
                .await;
                return Outcome::Continue;
            }
        };

        self.dispatch(tx, msg).await
    }

    async fn dispatch(&mut self, tx: &mut Sink, msg: Message) -> Outcome {
        let received = msg.msg_type();
        match msg {
            Message::Hello(hello) => self.on_hello(tx, hello).await,
            Message::Auth(auth) => self.on_auth(tx, auth).await,

            Message::Ping(ping) => {
                let pong = Pong {
                    t0_us: ping.t0_us,
                    t1_us: self.app.sim_now_us(),
                };
                self.send(tx, &Message::Pong(pong)).await;
                Outcome::Continue
            }

            Message::Bye(bye) => {
                debug!(session = self.id, reason = %bye.reason, "peer said BYE");
                Outcome::Close
            }

            // Server-only messages arriving from a client are a bug worth naming.
            Message::Welcome(_) | Message::AuthResult(_) | Message::Error(_) | Message::Pong(_) => {
                self.send_error(
                    tx,
                    ErrorCode::BAD_STATE,
                    "message is server-to-client only",
                    true,
                    Some(format!("received {received}")),
                )
                .await;
                Outcome::Continue
            }

            Message::Unknown { msg_type, .. } => {
                debug!(session = self.id, %msg_type, "ignoring unimplemented message");
                Outcome::Continue
            }
        }
    }

    /// `HELLO` → validate versions, negotiate capabilities, answer `WELCOME`.
    async fn on_hello(&mut self, tx: &mut Sink, hello: Hello) -> Outcome {
        if self.phase != Phase::AwaitHello {
            self.send_error(
                tx,
                ErrorCode::BAD_STATE,
                "HELLO must be the first message",
                false,
                Some(format!("session is in phase {}", self.phase.name())),
            )
            .await;
            return Outcome::Close;
        }

        if hello.proto_major != u32::from(PROTO_MAJOR) {
            let detail = format!(
                "server speaks varp {PROTO_MAJOR}.{PROTO_MINOR}, client speaks {}.{}",
                hello.proto_major, hello.proto_minor
            );
            warn!(session = self.id, %detail, "protocol major mismatch");
            self.send_error(
                tx,
                ErrorCode::PROTO_MISMATCH,
                "unsupported protocol major version",
                false,
                Some(detail),
            )
            .await;
            return Outcome::Close;
        }

        if hello.capabilities.has_reserved_bits() {
            warn!(
                session = self.id,
                bits = format!("0x{:016x}", hello.capabilities.bits()),
                "client set reserved capability bits; masking them off"
            );
        }

        // Reserved bits are a client bug, not a negotiation input.
        self.client_caps = Caps::from_bits(hello.capabilities.bits() & Caps::ALL_KNOWN.bits());
        self.negotiated = SERVER_CAPS & self.client_caps;
        self.client_name = hello.client_name.clone();

        info!(
            session = self.id,
            client = %hello.client_name,
            client_version = %hello.client_version,
            proto = format!("{}.{}", hello.proto_major, hello.proto_minor),
            locale = hello.locale.as_deref().unwrap_or("-"),
            transports = ?hello.transports,
            profile = ?hello.profile,
            offered = %self.client_caps,
            negotiated = %self.negotiated,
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
        self.send(tx, &Message::Welcome(welcome)).await;
        self.phase = Phase::AwaitAuth;
        Outcome::Continue
    }

    /// `AUTH` → `AUTH_RESULT`.
    ///
    /// M0 accepts every token: identity, licences and privileges arrive with
    /// the station and regulatory milestones. What M0 *does* fix is the shape
    /// of the answer, so clients can be written against it now.
    async fn on_auth(&mut self, tx: &mut Sink, auth: Auth) -> Outcome {
        if self.phase != Phase::AwaitAuth {
            self.send_error(
                tx,
                ErrorCode::BAD_STATE,
                "AUTH must follow WELCOME",
                false,
                Some(format!("session is in phase {}", self.phase.name())),
            )
            .await;
            return Outcome::Close;
        }

        if auth.token.chars().count() > 4096 {
            self.send_error(
                tx,
                ErrorCode::AUTH_FAILED,
                "token too long",
                false,
                Some(format!(
                    "{} characters, limit 4096",
                    auth.token.chars().count()
                )),
            )
            .await;
            return Outcome::Close;
        }

        let identity = Identity::for_session(self.id, &auth.token);
        info!(
            session = self.id,
            user = %identity.user_id,
            callsign = %identity.callsign,
            guest = identity.guest,
            "AUTH accepted"
        );

        let result = AuthResult {
            ok: true,
            user_id: identity.user_id,
            callsign: identity.callsign,
            callsign_policy: "virtual-q".to_string(),
            detail: identity
                .guest
                .then(|| "guest session: receive-only until M2".to_string()),
        };
        self.send(tx, &Message::AuthResult(result)).await;
        self.phase = Phase::Ready;
        Outcome::Continue
    }

    /// Encode and send one message as a single-frame batch.
    async fn send(&mut self, tx: &mut Sink, msg: &Message) -> bool {
        self.out_seq = self.out_seq.wrapping_add(1);
        let bytes = match msg.to_bytes(0, self.out_seq, self.app.sim_now_us()) {
            Ok(bytes) => bytes,
            Err(err) => {
                warn!(session = self.id, error = %err, "failed to encode {}", msg.msg_type());
                return false;
            }
        };

        let mut batch = BatchWriter::new();
        if let Err(err) = batch.push_encoded(&bytes) {
            warn!(session = self.id, error = %err, "failed to batch {}", msg.msg_type());
            return false;
        }

        if tx
            .send(WsMessage::Binary(batch.finish().into()))
            .await
            .is_err()
        {
            debug!(session = self.id, "send failed; peer is gone");
            return false;
        }
        true
    }

    async fn send_error(
        &mut self,
        tx: &mut Sink,
        code: ErrorCode,
        message: impl Into<String>,
        recoverable: bool,
        detail: Option<String>,
    ) {
        let mut err = ErrorMsg::new(code, message, recoverable);
        err.detail = detail;
        self.send(tx, &Message::Error(err)).await;
    }

    async fn send_bye(&mut self, tx: &mut Sink, reason: &str) {
        self.send(
            tx,
            &Message::Bye(Bye {
                reason: reason.to_string(),
            }),
        )
        .await;
    }
}

/// Who this session is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    user_id: String,
    callsign: String,
    guest: bool,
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
                guest: true,
            };
        }
        let hash = fnv1a64(token.as_bytes());
        Self {
            user_id: format!("user-{hash:016x}"),
            callsign: virtual_callsign(hash),
            guest: false,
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
            assert!(ident.guest);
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
        assert!(!a.guest);
        assert_eq!(
            a.callsign, b.callsign,
            "same token must map to the same operator"
        );
        assert_ne!(a.user_id, Identity::for_session(1, "").user_id);
    }

    #[test]
    fn different_sessions_get_different_callsigns() {
        let a = virtual_callsign(1);
        let b = virtual_callsign(2);
        assert_ne!(a, b);
    }

    #[test]
    fn fnv_is_deterministic() {
        assert_eq!(fnv1a64(b"varadio"), fnv1a64(b"varadio"));
        assert_ne!(fnv1a64(b"varadio"), fnv1a64(b"varadio "));
    }
}
