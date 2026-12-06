//! `varadiod` as a library, so the handshake can be tested end-to-end against
//! a real WebSocket without spawning a process.
//!
//! The binary in `main.rs` is a thin wrapper: parse arguments, build
//! [`http::router`], serve it.

pub mod http;
pub mod live;
pub mod session;
pub mod state;
pub mod tls;

pub use state::AppState;

/// Implementation version reported in `WELCOME` and `/healthz`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// One simulation tick is one 20 ms audio block.
pub const TICK: std::time::Duration = std::time::Duration::from_millis(20);

/// Start the simulation loop.
///
/// A dedicated task, not a `tokio::time::interval` inside the accept path: the
/// tick must keep a steady cadence even while a client is being served, and a
/// missed tick is better skipped than replayed in a burst.
///
/// Exposed from the library so that integration tests run the same loop the
/// daemon does, instead of a stand-in that might behave differently.
pub fn spawn_simulation(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut clock = tokio::time::interval(TICK);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            clock.tick().await;
            state.live.tick();
        }
    })
}
