//! Dump the canonical wire bytes of v0.1 messages.
//!
//! Used to (re)generate the golden vectors baked into
//! `tests/wire_format.rs`, and handy when diffing against another
//! implementation.
//!
//! ```text
//! cargo run -p varp --example wire_dump
//! ```

use varp::{Auth, AuthResult, Bye, Caps, ErrorCode, ErrorMsg, Hello, Message, Ping, Pong, Profile};

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && i % 16 == 0 {
            s.push('\n');
        } else if i > 0 {
            s.push(' ');
        }
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn dump(label: &str, msg: &Message) {
    let bytes = msg.to_bytes(0, 1, 1_700_000_000_000_000).expect("encode");
    println!("--- {label} ({} bytes) ---", bytes.len());
    println!("{}", hex(&bytes));
    println!();
}

fn main() {
    dump(
        "HELLO",
        &Message::Hello(Hello {
            proto_major: 1,
            proto_minor: 0,
            client_name: "varadio-web".into(),
            client_version: "0.1.0".into(),
            capabilities: Caps::OPUS | Caps::SPECTRUM,
            transports: vec!["wss".into()],
            profile: Profile::Standard,
            locale: None,
        }),
    );

    dump(
        "AUTH",
        &Message::Auth(Auth {
            token: "guest".into(),
        }),
    );

    dump(
        "AUTH_RESULT",
        &Message::AuthResult(AuthResult {
            ok: true,
            user_id: "guest-1".into(),
            callsign: "Q1ABC".into(),
            callsign_policy: "virtual-q".into(),
            detail: None,
        }),
    );

    dump(
        "BYE",
        &Message::Bye(Bye {
            reason: "shutdown".into(),
        }),
    );

    dump(
        "ERROR",
        &Message::Error(ErrorMsg::new(ErrorCode::BAD_PAYLOAD, "bad payload", false)),
    );

    dump("PING", &Message::Ping(Ping { t0_us: 1_000_000 }));

    dump(
        "PONG",
        &Message::Pong(Pong {
            t0_us: 1_000_000,
            t1_us: 1_000_042,
        }),
    );
}
