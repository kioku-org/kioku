# Build from the repository root. The dashboard uses services/dashboard/Dockerfile.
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

FROM workspace AS gateway-build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,id=kioku-rust,target=/build/target,sharing=locked \
    cargo build --locked --release -p kioku-api-gateway && \
    mkdir /out && cp target/release/kioku-api-gateway /out/

FROM debian:bookworm-slim AS gateway
RUN apt-get update && apt-get install -y --no-install-recommends libssl3 ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=gateway-build /out/kioku-api-gateway /usr/local/bin/
USER 65532
ENTRYPOINT ["kioku-api-gateway"]

FROM workspace AS host-build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,id=kioku-rust,target=/build/target,sharing=locked \
    cargo build --locked --release -p kioku-transcription -p kioku-mcp -p kioku-hivemind && \
    mkdir /out && cp target/release/kioku-transcription target/release/kioku-mcp target/release/kioku-hivemind /out/

FROM python:3.11-slim-bookworm AS host
RUN apt-get update && apt-get install -y --no-install-recommends libfontconfig1 libssl3 ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY services/libs libs
COPY services/meeting-api meeting-api
COPY services/runtime-api runtime-api
COPY services/admin-api admin-api
RUN --mount=type=cache,target=/root/.cache/pip pip install --timeout 60 'SQLAlchemy<2.1' supervisor python-pptx ./libs/schema-sync ./libs/admin-models ./meeting-api './runtime-api[gce,cron]' -r admin-api/requirements.txt
COPY --from=host-build /out/ /usr/local/bin/
COPY services/hivemind/scripts/extract_pptx.py /app/
COPY deployment/gcp/profiles.yaml deployment/gcp/supervisord.conf /app/
ENV PROFILES_PATH=/app/profiles.yaml PPTX_EXTRACT_SCRIPT=/app/extract_pptx.py
USER 65532
ENTRYPOINT ["supervisord","-c","/app/supervisord.conf"]
