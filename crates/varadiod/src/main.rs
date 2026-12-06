//! `varadiod` — the VARadio simulation daemon.
//!
//! M1 scope: two stations, one band, SSB, and a band scope. The daemon ticks
//! the shard at 50 Hz and pushes demodulated audio to every attached session.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use tracing_subscriber::EnvFilter;
use varadiod::AppState;

/// One simulation tick is one 20 ms audio block.
#[derive(Debug, Parser)]
#[command(name = "varadiod", version, about = "VARadio simulation daemon")]
struct Args {
    /// Address to listen on.
    #[arg(long, short, default_value = "127.0.0.1:8080", env = "VARADIO_BIND")]
    bind: SocketAddr,

    /// Stable identity reported in `WELCOME`.
    #[arg(long, default_value = "varadio-dev", env = "VARADIO_SERVER_ID")]
    server_id: String,

    /// Serve the built web client from this directory (e.g. `apps/web/build`).
    #[arg(long, env = "VARADIO_STATIC_DIR")]
    static_dir: Option<PathBuf>,

    /// Close connections that stay silent for this many seconds.
    #[arg(long, default_value_t = 90, env = "VARADIO_IDLE_TIMEOUT_S")]
    idle_timeout_s: u64,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    init_tracing();

    let state = AppState::new(&args.server_id, Duration::from_secs(args.idle_timeout_s));
    let simulation = varadiod::spawn_simulation(state.clone());
    let router = varadiod::http::router(state, args.static_dir.clone());

    let listener = tokio::net::TcpListener::bind(args.bind)
        .await
        .with_context(|| format!("failed to bind {}", args.bind))?;
    let local = listener
        .local_addr()
        .context("failed to read the bound address")?;

    tracing::info!(
        server_id = %args.server_id,
        version = varadiod::VERSION,
        proto = varp::PROTO_ID,
        %local,
        sample_rate = dsp::SAMPLE_RATE,
        tick_ms = varadiod::TICK.as_millis() as u64,
        static_dir = args.static_dir.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "-".into()),
        idle_timeout_s = args.idle_timeout_s,
        "varadiod listening"
    );
    tracing::info!("handshake endpoint: ws://{local}/ws   health: http://{local}/healthz");

    if cfg!(debug_assertions) {
        tracing::warn!(
            "this is a DEBUG build: the DSP runs about 12x slower than release \
             (measured 9.6 ms vs 0.78 ms per 20 ms tick with four stations). \
             If the audio stutters, rebuild with `cargo build --release`."
        );
    }

    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    simulation.abort();
    tracing::info!("varadiod stopped");
    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("varadiod=info,varp=info,shard=warn,tower_http=warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}

/// Resolve on Ctrl-C so the listener drains instead of being torn down.
async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        tracing::error!(error = %err, "failed to install the Ctrl-C handler");
    }
    tracing::info!("shutdown signal received");
}
