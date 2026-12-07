//! HTTP surface: health probe, WebSocket upgrade, and (optionally) the built
//! web client.

use std::path::PathBuf;

use axum::extract::State;
use axum::extract::ws::WebSocketUpgrade;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

use crate::session;
use crate::state::AppState;

/// Build the router.
///
/// `static_dir` is the output of `apps/web/build`; when absent the daemon is
/// API-only, which is what the Rust tests and `docker compose` use.
pub fn router(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/healthz", get(healthz))
        .route("/ws", get(ws_upgrade))
        .layer(CorsLayer::permissive())
        .with_state(state);

    match static_dir {
        Some(dir) => {
            let index = dir.join("index.html");
            api.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
        }
        None => api.fallback(no_static),
    }
}

/// Liveness and capacity probe.
#[derive(Debug, Serialize)]
struct Health {
    status: &'static str,
    server_id: String,
    version: &'static str,
    proto: &'static str,
    uptime_s: u64,
    connections: u64,
    stations: usize,
    sample_rate: u32,
    /// Simulated 20 ms blocks. Divided by uptime this is the real tick rate;
    /// 50 means the simulation is keeping real time.
    ticks: u64,
    tick_rate: f64,
    /// Hour the ionosphere thinks it is, in UTC.
    utc_hour: f32,
    /// Solar flux index driving the F layer.
    sfi: f32,
}

async fn healthz(State(app): State<AppState>) -> Json<Health> {
    let uptime = app.uptime_s();
    let ticks = app.live.ticks();
    Json(Health {
        status: "ok",
        server_id: app.server_id.to_string(),
        version: app.server_version,
        proto: varp::PROTO_ID,
        uptime_s: uptime,
        connections: app.connections(),
        stations: app.live.count(),
        sample_rate: dsp::SAMPLE_RATE,
        ticks,
        utc_hour: app.live.ionosphere().utc_hour,
        sfi: app.live.ionosphere().sfi,
        tick_rate: if uptime == 0 {
            0.0
        } else {
            ticks as f64 / uptime as f64
        },
    })
}

async fn ws_upgrade(ws: WebSocketUpgrade, State(app): State<AppState>) -> impl IntoResponse {
    let session_id = app.next_session_id();
    ws.on_upgrade(move |socket| session::handle(socket, app, session_id))
}

async fn no_static() -> impl IntoResponse {
    (
        StatusCode::NOT_FOUND,
        "varadiod is running API-only.\n\
         \n\
         Start it with --static-dir apps/web/build to serve the web client,\n\
         or run the Vite dev server and use its /ws proxy.\n",
    )
}
