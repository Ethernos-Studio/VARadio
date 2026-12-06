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

    /// Raw PCM16 mono 16 kHz file for the house station to broadcast, on a
    /// loop. Without it the station keys a test tone. Decode a recording with
    /// `tools/decode-audio.py`, or point this at any `.s16le` you already have.
    #[arg(long, env = "VARADIO_BEACON_AUDIO")]
    beacon_audio: Option<PathBuf>,

    /// Also listen for HTTPS here. A phone browser will not open a microphone
    /// over plain HTTP, so this is what makes transmitting from a phone work.
    #[arg(long, env = "VARADIO_TLS_BIND")]
    tls_bind: Option<SocketAddr>,

    /// PEM certificate to use instead of the generated self-signed one.
    #[arg(long, requires = "tls_key", env = "VARADIO_TLS_CERT")]
    tls_cert: Option<PathBuf>,

    /// PEM private key matching `--tls-cert`.
    #[arg(long, requires = "tls_cert", env = "VARADIO_TLS_KEY")]
    tls_key: Option<PathBuf>,

    /// Where the generated certificate is cached.
    #[arg(long, default_value = "data/tls", env = "VARADIO_TLS_DIR")]
    tls_dir: PathBuf,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    init_tracing();

    let state = match &args.beacon_audio {
        Some(path) => {
            let audio = load_beacon_audio(path)?;
            tracing::info!(
                path = %path.display(),
                seconds = audio.len() as f64 / f64::from(dsp::SAMPLE_RATE),
                "house station will broadcast a recording"
            );
            AppState::with_beacon_audio(
                &args.server_id,
                Duration::from_secs(args.idle_timeout_s),
                std::sync::Arc::new(audio),
            )
        }
        None => AppState::new(&args.server_id, Duration::from_secs(args.idle_timeout_s)),
    };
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
    tracing::info!(
        "urls: http://127.0.0.1:{port} (this machine, microphone works) · \
         http://<lan-ip>:{port} (listen only) · https://<lan-ip>:<tls-port> (microphone works). \
         8080 and 8443 are different schemes — https on the plain port fails with ERR_SSL_PROTOCOL_ERROR.",
        port = local.port()
    );

    if cfg!(debug_assertions) {
        tracing::warn!(
            "this is a DEBUG build: the DSP runs about 12x slower than release \
             (measured 9.6 ms vs 0.78 ms per 20 ms tick with four stations). \
             If the audio stutters, rebuild with `cargo build --release`."
        );
    }

    let tls_server = match args.tls_bind {
        Some(bind) => Some(spawn_tls(bind, router.clone(), &args).await?),
        None => None,
    };

    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    if let Some(handle) = tls_server {
        handle.abort();
    }
    simulation.abort();
    tracing::info!("varadiod stopped");
    Ok(())
}

/// Start the HTTPS listener, generating a certificate if there is none.
///
/// This exists so a phone can transmit: `getUserMedia` needs a secure context,
/// and `http://192.168.x.x` is not one.
async fn spawn_tls(
    bind: SocketAddr,
    router: axum::Router,
    args: &Args,
) -> anyhow::Result<tokio::task::JoinHandle<()>> {
    use axum_server::tls_rustls::RustlsConfig;

    let hosts = varadiod::tls::local_names();
    let material = varadiod::tls::load_or_generate(
        &args.tls_dir,
        &hosts,
        args.tls_cert.as_deref(),
        args.tls_key.as_deref(),
    )?;

    if material.generated {
        tracing::warn!(
            "generated a self-signed certificate at {} for {}",
            material
                .cert_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "-".into()),
            hosts.join(", ")
        );
        tracing::warn!(
            "a phone will show a certificate warning. To remove it, install that \
             file as a profile on the device and enable it under Settings > General \
             > About > Certificate Trust Settings."
        );
    }

    let config = RustlsConfig::from_pem(
        material.cert_pem.into_bytes(),
        material.key_pem.into_bytes(),
    )
    .await
    .context("the certificate and key did not form a valid TLS configuration")?;

    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .with_context(|| format!("failed to bind {bind} for TLS"))?;
    let address = listener
        .local_addr()
        .context("failed to read the TLS address")?;
    tracing::info!(
        %address,
        "https listener up — open https://{}:{}/ on a phone to enable the microphone",
        address.ip(),
        address.port()
    );

    let std_listener = listener
        .into_std()
        .context("failed to hand the TLS listener to axum-server")?;
    let server = axum_server::from_tcp_rustls(std_listener, config)
        .context("failed to build the TLS server")?;

    Ok(tokio::spawn(async move {
        if let Err(err) = server.serve(router.into_make_service()).await {
            tracing::error!(error = %err, "https listener stopped");
        }
    }))
}

/// Read a raw PCM16 little-endian, mono, 16 kHz file.
///
/// Raw rather than WAV on purpose: the decoder already produces exactly this,
/// and a WAV parser would be another thing to get wrong. `tools/decode-audio.py`
/// turns any recording into it.
fn load_beacon_audio(path: &std::path::Path) -> anyhow::Result<Vec<i16>> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read beacon audio {}", path.display()))?;
    if bytes.len() < 2 || bytes.len() % 2 != 0 {
        anyhow::bail!(
            "{} is not raw PCM16 ({} bytes; expected an even count)",
            path.display(),
            bytes.len()
        );
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect())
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
