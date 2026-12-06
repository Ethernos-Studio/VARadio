# syntax=docker/dockerfile:1
#
# VARadio — single-image build: Rust daemon + prebuilt web client.
# Build from the repository root:
#   docker build -f deploy/Dockerfile -t varadio/varadiod:dev .

# ── Stage 1 · web client ────────────────────────────────────────────────────
FROM node:24-bookworm-slim AS web
WORKDIR /build
RUN corepack enable
COPY apps/web/package.json apps/web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY apps/web/ ./
RUN pnpm run build

# ── Stage 2 · simulation daemon ─────────────────────────────────────────────
FROM rust:1.99-bookworm AS rust
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked -p varadiod

# ── Stage 3 · runtime ───────────────────────────────────────────────────────
FROM debian:bookworm-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/*

COPY --from=rust /build/target/release/varadiod /usr/local/bin/varadiod
COPY --from=web  /build/build                       /srv/web

ENV VARADIO_BIND=0.0.0.0:8080 \
    VARADIO_STATIC_DIR=/srv/web \
    VARADIO_SERVER_ID=varadio-docker \
    VARADIO_IDLE_TIMEOUT_S=90 \
    RUST_LOG=varadiod=info,varp=info

EXPOSE 8080

HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8080/healthz >/dev/null || exit 1

ENTRYPOINT ["varadiod"]
