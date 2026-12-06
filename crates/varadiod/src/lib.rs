//! `varadiod` as a library, so the handshake can be tested end-to-end against
//! a real WebSocket without spawning a process.
//!
//! The binary in `main.rs` is a thin wrapper: parse arguments, build
//! [`http::router`], serve it.

pub mod http;
pub mod session;
pub mod state;

pub use state::AppState;

/// Implementation version reported in `WELCOME` and `/healthz`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
