//! End-to-end handshake tests against a real WebSocket server.
//!
//! These are the tests that make M0 "done": a client that is not this codebase
//! (well — a client that only knows the wire format) drives the server through
//! every legal and illegal transition.

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use varp::{
    Auth, BatchWriter, Caps, ErrorCode, Flags, Frame, Hello, Message, MsgType, Ping, Profile,
};

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const SERVER_ID: &str = "varadiod-test";

async fn spawn_server() -> SocketAddr {
    let state = varadiod::AppState::new(SERVER_ID, Duration::from_secs(10));
    let router = varadiod::http::router(state, None);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("read bound address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    addr
}

async fn connect(addr: SocketAddr) -> Ws {
    let (ws, _response) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("websocket connect");
    ws
}

fn canonical_hello() -> Message {
    Message::Hello(Hello {
        proto_major: 1,
        proto_minor: 0,
        client_name: "varadiod-test-client".into(),
        client_version: "0.1.0".into(),
        capabilities: Caps::OPUS | Caps::SPECTRUM,
        transports: vec!["wss".into()],
        profile: Profile::Thin,
        locale: Some("zh-CN".into()),
    })
}

fn batch_of(encoded_frame: &[u8]) -> Vec<u8> {
    let mut writer = BatchWriter::new();
    writer
        .push_encoded(encoded_frame)
        .expect("frame is well formed");
    writer.finish()
}

async fn send(ws: &mut Ws, msg: &Message) {
    let bytes = msg.to_bytes(0, 1, 1_700_000_000_000_000).expect("encode");
    ws.send(WsMsg::binary(batch_of(&bytes)))
        .await
        .expect("send");
}

async fn send_raw(ws: &mut Ws, payload: Vec<u8>) {
    ws.send(WsMsg::binary(payload)).await.expect("send raw");
}

/// Receive the next *control* message.
///
/// Once a session is `Ready` the engine is pushing audio, spectrum and meter
/// frames at 50 Hz, so a test that waits for `PONG` must skip over them.
async fn recv(ws: &mut Ws) -> Message {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("timed out waiting for a server frame")
            .expect("stream ended while waiting for a frame")
            .expect("transport error");
        match frame {
            WsMsg::Binary(data) => {
                let frames = varp::decode_batch(&data).expect("server frame is a valid batch");
                assert_eq!(frames.len(), 1, "the server sends one message per batch");
                let message = Message::decode_payload(frames[0].header.msg_type, frames[0].payload)
                    .expect("server payload decodes");
                match message {
                    Message::RxAudio(_)
                    | Message::Spectrum(_)
                    | Message::RxMixInfo(_)
                    | Message::TxMeter(_)
                    | Message::RigState(_) => continue,
                    other => return other,
                }
            }
            WsMsg::Close(_) => panic!("server closed the connection unexpectedly"),
            _ => continue,
        }
    }
}

async fn expect_closed(ws: &mut Ws) {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
            Ok(None) | Ok(Some(Ok(WsMsg::Close(_)))) | Ok(Some(Err(_))) => return,
            Ok(Some(Ok(WsMsg::Binary(data)))) => {
                // Audio in flight while the error is delivered is expected.
                if let Ok(frames) = varp::decode_batch(&data) {
                    if frames.iter().all(|f| {
                        matches!(
                            f.header.msg_type,
                            varp::MsgType::RX_AUDIO
                                | varp::MsgType::SPECTRUM
                                | varp::MsgType::RX_MIX_INFO
                                | varp::MsgType::TX_METER
                        )
                    }) {
                        continue;
                    }
                }
                panic!("expected the server to close");
            }
            Ok(Some(Ok(_other))) => continue,
            Err(_) => panic!("server kept the connection open"),
        }
    }
}

async fn handshake(ws: &mut Ws) -> (Message, Message) {
    send(ws, &canonical_hello()).await;
    let welcome = recv(ws).await;
    send(
        ws,
        &Message::Auth(Auth {
            token: String::new(),
        }),
    )
    .await;
    let auth = recv(ws).await;
    (welcome, auth)
}

async fn http_get(addr: SocketAddr, path: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .expect("write request");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read response");
    String::from_utf8_lossy(&buf).into_owned()
}

#[tokio::test]
async fn full_handshake_succeeds() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;

    send(&mut ws, &canonical_hello()).await;

    let welcome = match recv(&mut ws).await {
        Message::Welcome(w) => w,
        other => panic!("expected WELCOME, got {other:?}"),
    };
    assert_eq!(welcome.server_id, SERVER_ID);
    assert_eq!(welcome.proto_major, 1);
    assert_eq!(welcome.proto_minor, 0);
    assert_eq!(welcome.sim_offset_s, 0);
    assert!(welcome.session_id >= 1);
    assert!(
        welcome.sim_epoch_us > 1_700_000_000_000_000,
        "sim clock tracks wall time"
    );
    assert_eq!(welcome.limits.ptt_min_interval_ms, 300);

    send(
        &mut ws,
        &Message::Auth(Auth {
            token: String::new(),
        }),
    )
    .await;

    let auth = match recv(&mut ws).await {
        Message::AuthResult(a) => a,
        other => panic!("expected AUTH_RESULT, got {other:?}"),
    };
    assert!(auth.ok);
    assert_eq!(auth.callsign_policy, "virtual-q");
    assert_eq!(
        auth.callsign.len(),
        5,
        "Q + digit + three letters: {}",
        auth.callsign
    );
    assert!(
        auth.callsign.starts_with('Q'),
        "never collides with a real callsign"
    );
}

#[tokio::test]
async fn ping_round_trip_is_echoed_verbatim() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;
    handshake(&mut ws).await;

    send(&mut ws, &Message::Ping(Ping { t0_us: 987_654 })).await;

    match recv(&mut ws).await {
        Message::Pong(pong) => {
            assert_eq!(pong.t0_us, 987_654, "t0 must be echoed unchanged");
            assert!(pong.t1_us > 0, "server reports its simulation clock");
        }
        other => panic!("expected PONG, got {other:?}"),
    }
}

#[tokio::test]
async fn auth_before_hello_is_a_fatal_state_error() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;

    send(
        &mut ws,
        &Message::Auth(Auth {
            token: "abc".into(),
        }),
    )
    .await;

    match recv(&mut ws).await {
        Message::Error(err) => {
            assert_eq!(err.code, ErrorCode::BAD_STATE);
            assert!(!err.recoverable);
            assert!(
                err.detail
                    .as_deref()
                    .unwrap_or_default()
                    .contains("await-hello")
            );
        }
        other => panic!("expected ERROR, got {other:?}"),
    }
    expect_closed(&mut ws).await;
}

#[tokio::test]
async fn wrong_protocol_major_is_refused() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;

    let hello = match canonical_hello() {
        Message::Hello(mut h) => {
            h.proto_major = 2;
            Message::Hello(h)
        }
        _ => unreachable!(),
    };
    send(&mut ws, &hello).await;

    match recv(&mut ws).await {
        Message::Error(err) => {
            assert_eq!(err.code, ErrorCode::PROTO_MISMATCH);
            assert!(!err.recoverable);
            let detail = err.detail.unwrap_or_default();
            assert!(
                detail.contains("2.0"),
                "detail should name the client version: {detail}"
            );
        }
        other => panic!("expected ERROR, got {other:?}"),
    }
    expect_closed(&mut ws).await;
}

#[tokio::test]
async fn a_malformed_payload_is_recoverable() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;
    handshake(&mut ws).await;

    // A PING whose payload is not valid CBOR.
    let frame = Frame::with_payload(
        MsgType::PING,
        Flags::MUST_UNDERSTAND,
        0,
        2,
        0,
        &[0xff, 0xff, 0xff],
    )
    .expect("payload fits");
    send_raw(&mut ws, batch_of(&frame.to_bytes().expect("encode"))).await;

    match recv(&mut ws).await {
        Message::Error(err) => {
            assert_eq!(err.code, ErrorCode::BAD_PAYLOAD);
            assert!(err.recoverable, "a bad payload must not kill the session");
        }
        other => panic!("expected ERROR, got {other:?}"),
    }

    // The session still works.
    send(&mut ws, &Message::Ping(Ping { t0_us: 1 })).await;
    assert!(
        matches!(recv(&mut ws).await, Message::Pong(_)),
        "session must survive"
    );
}

#[tokio::test]
async fn a_truncated_batch_is_fatal() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;
    handshake(&mut ws).await;

    let frame = Message::Ping(Ping { t0_us: 1 })
        .to_bytes(0, 2, 0)
        .expect("encode");
    let mut batch = vec![2u8, 0]; // claim two frames…
    batch.extend_from_slice(&frame); // …ship one
    send_raw(&mut ws, batch).await;

    match recv(&mut ws).await {
        Message::Error(err) => {
            assert_eq!(err.code, ErrorCode::BAD_PAYLOAD);
            assert!(!err.recoverable, "framing damage is fatal");
        }
        other => panic!("expected ERROR, got {other:?}"),
    }
    expect_closed(&mut ws).await;
}

#[tokio::test]
async fn an_unknown_mandatory_type_closes_the_session() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;
    handshake(&mut ws).await;

    // 0x0901 is not registered anywhere; with MUST_UNDERSTAND it is fatal.
    let frame = Frame::with_payload(MsgType(0x0901), Flags::MUST_UNDERSTAND, 0, 2, 0, &[0xa0])
        .expect("payload fits");
    send_raw(&mut ws, batch_of(&frame.to_bytes().expect("encode"))).await;

    match recv(&mut ws).await {
        Message::Error(err) => {
            assert_eq!(err.code, ErrorCode::PROTO_MISMATCH);
            assert!(!err.recoverable);
        }
        other => panic!("expected ERROR, got {other:?}"),
    }
    expect_closed(&mut ws).await;
}

#[tokio::test]
async fn an_unknown_optional_type_is_ignored() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;
    handshake(&mut ws).await;

    let frame =
        Frame::with_payload(MsgType(0x0901), Flags::NONE, 0, 2, 0, &[0xa0]).expect("payload fits");
    send_raw(&mut ws, batch_of(&frame.to_bytes().expect("encode"))).await;

    // No reply at all — but the session must still be alive.
    send(&mut ws, &Message::Ping(Ping { t0_us: 7 })).await;
    match recv(&mut ws).await {
        Message::Pong(pong) => assert_eq!(pong.t0_us, 7),
        other => panic!("expected PONG, got {other:?}"),
    }
}

#[tokio::test]
async fn text_frames_get_an_explanation_not_a_silent_drop() {
    let addr = spawn_server().await;
    let mut ws = connect(addr).await;

    ws.send(WsMsg::text("{\"hello\":1}"))
        .await
        .expect("send text");

    match recv(&mut ws).await {
        Message::Error(err) => {
            assert_eq!(err.code, ErrorCode::BAD_PAYLOAD);
            assert!(err.recoverable);
            assert!(err.detail.unwrap_or_default().contains("frame_count"));
        }
        other => panic!("expected ERROR, got {other:?}"),
    }
}

#[tokio::test]
async fn healthz_reports_the_live_connection_count() {
    let addr = spawn_server().await;

    let body = http_get(addr, "/healthz").await;
    assert!(
        body.starts_with("HTTP/1.1 200"),
        "unexpected status: {body}"
    );
    assert!(body.contains("\"status\":\"ok\""));
    assert!(body.contains(SERVER_ID));
    assert!(body.contains("\"proto\":\"varp/1.0\""));

    let mut ws = connect(addr).await;
    handshake(&mut ws).await;

    let body = http_get(addr, "/healthz").await;
    assert!(
        body.contains("\"connections\":1"),
        "a live session must be counted: {body}"
    );
}

#[tokio::test]
async fn api_only_mode_advertises_how_to_get_the_client() {
    let addr = spawn_server().await;
    let body = http_get(addr, "/").await;
    assert!(
        body.starts_with("HTTP/1.1 404"),
        "unexpected status: {body}"
    );
    assert!(body.contains("--static-dir"));
}
