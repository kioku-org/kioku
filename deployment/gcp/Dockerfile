# Build from the repository root. The gateway also serves the egui dashboard.
FROM rust:1.95.0-bookworm AS dashboard-toolchain
RUN rustup target add wasm32-unknown-unknown && cargo install wasm-bindgen-cli --locked --version 0.2.126

FROM dashboard-toolchain AS dashboard-web
WORKDIR /build
COPY services/Cargo.toml services/Cargo.lock ./
COPY services/crates crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=kioku-web,target=/build/target,sharing=locked \
    bash crates/dashboard/build-web.sh /out

FROM rust:1.95.0-bookworm AS workspace
RUN apt-get update && apt-get install -y --no-install-recommends libfontconfig1-dev libssl-dev pkg-config && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY services/Cargo.toml services/Cargo.lock ./
COPY services/crates crates

FROM workspace AS gateway-build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,id=kioku-rust,target=/build/target,sharing=locked \
    cargo build --locked --release -p kioku-server && \
    mkdir /out && cp target/release/kioku-server /out/

FROM debian:bookworm-slim AS gateway
RUN apt-get update && apt-get install -y --no-install-recommends libfontconfig1 libssl3 ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=gateway-build /out/kioku-server /usr/local/bin/
COPY --from=dashboard-web /out/ /opt/kioku/dashboard/
ENV KIOKU_DASHBOARD_DIR=/opt/kioku/dashboard
USER 65532
ENV ADMIN_API_URL=http://127.0.0.1:8001 MEETING_API_URL=http://127.0.0.1:8081 \
    TRANSCRIPTION_COLLECTOR_URL=http://127.0.0.1:8081 MCP_URL=http://127.0.0.1:18888 \
    DB_SCHEMA=hivemind KIOKU_ADMIN_API_URL=http://127.0.0.1:8001
ENTRYPOINT ["kioku-server"]

FROM workspace AS host-build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,id=kioku-rust,target=/build/target,sharing=locked \
    cargo build --locked --release -p kioku-transcription -p kioku-worker -p kioku-mcp -p kioku-hivemind && \
    mkdir /out && cp target/release/kioku-transcription target/release/kioku-worker target/release/kioku-mcp target/release/kioku-hivemind /out/

FROM debian:bookworm-slim AS host
RUN apt-get update && apt-get install -y --no-install-recommends libfontconfig1 libssl3 ca-certificates supervisor && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=host-build /out/ /usr/local/bin/
COPY deployment/gcp/supervisord.conf /app/
USER 65532
ENTRYPOINT ["supervisord","-c","/app/supervisord.conf"]
