# Build from the repository root with -f services/hivemind/Dockerfile.
FROM rust:1.95.0-bookworm AS workspace
RUN apt-get update && apt-get install -y --no-install-recommends libfontconfig1-dev libssl-dev pkg-config && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY services/Cargo.toml services/Cargo.lock ./
COPY services/cli/crates cli/crates
COPY services/crates crates
COPY services/bins bins
COPY services/api-gateway api-gateway
COPY services/transcription transcription
COPY services/mcp mcp
COPY services/hivemind hivemind
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,id=kioku-rust,target=/build/target,sharing=locked \
    cargo build --locked --release -p kioku-hivemind && \
    mkdir /out && cp target/release/kioku-hivemind /out/

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl libfontconfig1 libssl3 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=workspace /out/kioku-hivemind .
EXPOSE 9100
CMD ["./kioku-hivemind"]
