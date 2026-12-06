//! Golden wire-format vectors.
//!
//! These bytes were generated once from the reference implementation and are
//! now **frozen**. If one of these tests fails, the wire format changed — that
//! is a breaking protocol change and requires a major version bump, not a test
//! update.
//!
//! Regenerate with `cargo run -p varp --example wire_dump`.

use varp::{
    Auth, AuthResult, Bye, Caps, ErrorCode, ErrorMsg, Flags, Frame, FrameHeader, HEADER_LEN, Hello,
    MAGIC, MAX_PAYLOAD, Message, MsgType, Ping, Pong, Profile, VERSION, decode_batch,
};

fn hex(s: &str) -> Vec<u8> {
    let cleaned: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    assert_eq!(cleaned.len() % 2, 0, "odd number of hex digits");
    (0..cleaned.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&cleaned[i..i + 2], 16).expect("valid hex"))
        .collect()
}

/// Every golden vector was produced with `stream_id = 0, seq = 1,
/// sim_time_us = 1_700_000_000_000_000`.
const SIM_T: u64 = 1_700_000_000_000_000;

fn canonical_hello() -> Message {
    Message::Hello(Hello {
        proto_major: 1,
        proto_minor: 0,
        client_name: "varadio-web".into(),
        client_version: "0.1.0".into(),
        capabilities: Caps::OPUS | Caps::SPECTRUM,
        transports: vec!["wss".into()],
        profile: Profile::Standard,
        locale: None,
    })
}

const HELLO_HEX: &str = "\
56 01 01 01 40 00 00 00 01 00 00 00 00 40 1e 18
24 0a 06 00 24 00 00 00 a7 01 01 02 00 03 6b 76
61 72 61 64 69 6f 2d 77 65 62 04 65 30 2e 31 2e
30 05 18 21 06 81 63 77 73 73 07 01";

const AUTH_HEX: &str = "\
56 01 03 01 40 00 00 00 01 00 00 00 00 40 1e 18
24 0a 06 00 08 00 00 00 a1 01 65 67 75 65 73 74";

const AUTH_RESULT_HEX: &str = "\
56 01 04 01 40 00 00 00 01 00 00 00 00 40 1e 18
24 0a 06 00 1e 00 00 00 a4 01 f5 02 67 67 75 65
73 74 2d 31 03 65 51 31 41 42 43 04 69 76 69 72
74 75 61 6c 2d 71";

const BYE_HEX: &str = "\
56 01 05 01 40 00 00 00 01 00 00 00 00 40 1e 18
24 0a 06 00 0b 00 00 00 a1 01 68 73 68 75 74 64
6f 77 6e";

const ERROR_HEX: &str = "\
56 01 06 01 40 00 00 00 01 00 00 00 00 40 1e 18
24 0a 06 00 14 00 00 00 a3 01 19 03 ec 02 6b 62
61 64 20 70 61 79 6c 6f 61 64 03 f4";

const PING_HEX: &str = "\
56 01 07 01 40 00 00 00 01 00 00 00 00 40 1e 18
24 0a 06 00 07 00 00 00 a1 01 1a 00 0f 42 40";

const PONG_HEX: &str = "\
56 01 08 01 40 00 00 00 01 00 00 00 00 40 1e 18
24 0a 06 00 0d 00 00 00 a2 01 1a 00 0f 42 40 02
1a 00 0f 42 6a";

#[test]
fn hello_wire_bytes_are_frozen() {
    let bytes = canonical_hello().to_bytes(0, 1, SIM_T).unwrap();
    assert_eq!(bytes, hex(HELLO_HEX));
}

#[test]
fn auth_wire_bytes_are_frozen() {
    let m = Message::Auth(Auth {
        token: "guest".into(),
    });
    assert_eq!(m.to_bytes(0, 1, SIM_T).unwrap(), hex(AUTH_HEX));
}

#[test]
fn auth_result_wire_bytes_are_frozen() {
    let m = Message::AuthResult(AuthResult {
        ok: true,
        user_id: "guest-1".into(),
        callsign: "Q1ABC".into(),
        callsign_policy: "virtual-q".into(),
        detail: None,
    });
    assert_eq!(m.to_bytes(0, 1, SIM_T).unwrap(), hex(AUTH_RESULT_HEX));
}

#[test]
fn bye_wire_bytes_are_frozen() {
    let m = Message::Bye(Bye {
        reason: "shutdown".into(),
    });
    assert_eq!(m.to_bytes(0, 1, SIM_T).unwrap(), hex(BYE_HEX));
}

#[test]
fn error_wire_bytes_are_frozen() {
    let m = Message::Error(ErrorMsg::new(ErrorCode::BAD_PAYLOAD, "bad payload", false));
    assert_eq!(m.to_bytes(0, 1, SIM_T).unwrap(), hex(ERROR_HEX));
}

#[test]
fn ping_pong_wire_bytes_are_frozen() {
    let ping = Message::Ping(Ping { t0_us: 1_000_000 });
    assert_eq!(ping.to_bytes(0, 1, SIM_T).unwrap(), hex(PING_HEX));

    let pong = Message::Pong(Pong {
        t0_us: 1_000_000,
        t1_us: 1_000_042,
    });
    assert_eq!(pong.to_bytes(0, 1, SIM_T).unwrap(), hex(PONG_HEX));
}

#[test]
fn header_layout_matches_the_specification() {
    let bytes = hex(HELLO_HEX);
    assert_eq!(bytes[0], MAGIC);
    assert_eq!(bytes[1], VERSION);
    assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0x0101, "HELLO");
    assert_eq!(
        u16::from_le_bytes([bytes[4], bytes[5]]),
        0x0040,
        "MUST_UNDERSTAND"
    );
    assert_eq!(
        u16::from_le_bytes([bytes[6], bytes[7]]),
        0,
        "control stream"
    );
    assert_eq!(
        u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        1,
        "seq"
    );
    assert_eq!(
        u64::from_le_bytes(bytes[12..20].try_into().unwrap()),
        SIM_T,
        "sim_time_us at offset 12"
    );
    assert_eq!(
        u32::from_le_bytes(bytes[20..24].try_into().unwrap()),
        (bytes.len() - HEADER_LEN) as u32,
        "payload_len at offset 20"
    );
}

#[test]
fn canonical_hello_roundtrips() {
    let bytes = canonical_hello().to_bytes(0, 1, SIM_T).unwrap();
    let (msg, header, used) = Message::from_bytes(&bytes).unwrap();
    assert_eq!(used, bytes.len());
    assert_eq!(header.msg_type, MsgType::HELLO);
    assert_eq!(header.flags, Flags::MUST_UNDERSTAND);
    assert_eq!(msg, canonical_hello());
}

/// A decoder fed arbitrary bytes must never panic — it must return an error.
///
/// This is the single most important property of a network-facing parser, so
/// it is checked with a deterministic PRNG rather than a fuzzing dependency.
#[test]
fn arbitrary_bytes_never_panic() {
    // xorshift64* — deterministic, no dependency.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    };

    for len in 0..512usize {
        for _ in 0..64 {
            let mut buf = vec![0u8; len];
            for b in buf.iter_mut() {
                *b = (next() & 0xFF) as u8;
            }
            // Occasionally plant a valid preamble so we exercise deeper paths.
            if len >= 3 && next() % 4 == 0 {
                buf[0] = MAGIC;
                buf[1] = VERSION;
            }
            let _ = Frame::decode(&buf);
            let _ = Message::from_bytes(&buf);
            let _ = Message::from_bytes_strict(&buf);
            let _ = decode_batch(&buf);
        }
    }
}

#[test]
fn a_frame_larger_than_the_ceiling_is_refused() {
    let mut header = [0u8; HEADER_LEN];
    header[0] = MAGIC;
    header[1] = VERSION;
    header[2] = 0x01;
    header[3] = 0x01;
    header[20..24].copy_from_slice(&(MAX_PAYLOAD as u32 + 1).to_le_bytes());
    assert!(FrameHeader::decode(&header).is_err());
}
