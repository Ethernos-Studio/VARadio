//! Process-wide server state shared by every connection.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use varp::Caps;

use crate::live::Live;

/// Capabilities this server advertises.
///
/// M1 renders audio and a band scope on the server and ships PCM16, so those
/// two capabilities are honest. Everything else stays off until its milestone
/// implements it: a protocol should not negotiate a lie.
pub const SERVER_CAPS: Caps = Caps(1 << 1); // PCM16

/// Shared, cheaply clonable state.
#[derive(Debug, Clone)]
pub struct AppState {
    /// Stable identity of this server instance, e.g. `varadio-dev`.
    pub server_id: Arc<str>,
    /// Crate version, reported in `WELCOME`.
    pub server_version: &'static str,
    /// Monotonic start time, for uptime reporting.
    pub started: Instant,
    /// How long a connection may stay silent before `BYE idle`.
    pub idle_timeout: Duration,
    /// The band every session attaches to.
    pub live: Arc<Live>,
    connections: Arc<AtomicU64>,
    sessions: Arc<AtomicU64>,
}

impl AppState {
    /// Build the state for a freshly started daemon.
    pub fn new(server_id: impl Into<String>, idle_timeout: Duration) -> Self {
        Self::build(server_id, idle_timeout, None)
    }

    /// Build the state with a house station that broadcasts `audio`
    /// (16 kHz mono PCM16) instead of a test tone.
    pub fn with_beacon_audio(
        server_id: impl Into<String>,
        idle_timeout: Duration,
        audio: Arc<Vec<i16>>,
    ) -> Self {
        Self::build(server_id, idle_timeout, Some(audio))
    }

    fn build(
        server_id: impl Into<String>,
        idle_timeout: Duration,
        beacon: Option<Arc<Vec<i16>>>,
    ) -> Self {
        Self {
            server_id: Arc::from(server_id.into()),
            server_version: env!("CARGO_PKG_VERSION"),
            started: Instant::now(),
            idle_timeout,
            live: Live::with_beacon_audio(0x5EED_1234_ABCD_0001, beacon),
            connections: Arc::new(AtomicU64::new(0)),
            sessions: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Simulation clock, in UTC microseconds.
    ///
    /// M1 runs the simulation on wall-clock time with zero offset: real
    /// propagation only becomes convincing when the station's local time is
    /// the real local time. Teaching scenarios will add an offset later, which
    /// is why the offset is already part of `WELCOME`.
    pub fn sim_now_us(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_micros() as u64)
            .unwrap_or(0)
    }

    /// Allocate a monotonic session identifier.
    pub fn next_session_id(&self) -> u64 {
        self.sessions.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Seconds since the daemon started.
    pub fn uptime_s(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    /// Number of live WebSocket connections.
    pub fn connections(&self) -> u64 {
        self.connections.load(Ordering::Relaxed)
    }

    /// Register a connection; the returned guard decrements on drop.
    pub fn track_connection(&self) -> ConnectionGuard {
        self.connections.fetch_add(1, Ordering::Relaxed);
        ConnectionGuard {
            connections: Arc::clone(&self.connections),
        }
    }
}

/// Decrements the live-connection gauge when the session ends.
#[derive(Debug)]
pub struct ConnectionGuard {
    connections: Arc<AtomicU64>,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.connections.fetch_sub(1, Ordering::Relaxed);
    }
}
