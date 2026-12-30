# Build from the repository root. The dashboard uses services/dashboard/Dockerfile.
FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends libfontconfig1-dev libssl-dev pkg-config && rm -rf /var/lib/apt/lists/*
WORKDIR /build
ENV CARGO_TARGET_DIR=/build/target
COPY services/api-gateway api-gateway
RUN cargo build --locked --release --manifest-path api-gateway/Cargo.toml

FROM debian:bookworm-slim AS gateway
RUN apt-get update && apt-get install -y --no-install-recommends libssl3 ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /build/target/release/kioku-api-gateway /usr/local/bin/
USER 65532
ENTRYPOINT ["kioku-api-gateway"]

FROM build AS host-build
COPY services/transcription transcription
COPY services/mcp mcp
COPY services/hivemind hivemind
RUN for crate in transcription mcp hivemind; do cargo build --locked --release --manifest-path "$crate/Cargo.toml" || exit 1; done

FROM python:3.11-slim-bookworm AS host
RUN apt-get update && apt-get install -y --no-install-recommends libfontconfig1 libssl3 ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY services/libs libs
COPY services/meeting-api meeting-api
COPY services/runtime-api runtime-api
COPY services/admin-api admin-api
RUN --mount=type=cache,target=/root/.cache/pip pip install --timeout 60 'SQLAlchemy<2.1' supervisor python-pptx ./libs/schema-sync ./libs/admin-models ./meeting-api './runtime-api[gce,cron]' -r admin-api/requirements.txt
COPY --from=host-build /build/target/release/kioku-transcription /build/target/release/kioku-hivemind /build/target/release/kioku-mcp /usr/local/bin/
COPY services/hivemind/scripts/extract_pptx.py /app/
COPY deployment/gcp/profiles.yaml deployment/gcp/supervisord.conf /app/
ENV PROFILES_PATH=/app/profiles.yaml PPTX_EXTRACT_SCRIPT=/app/extract_pptx.py
USER 65532
ENTRYPOINT ["supervisord","-c","/app/supervisord.conf"]
