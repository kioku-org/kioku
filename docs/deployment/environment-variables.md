---
title: "Environment Variables"
---
Full reference for all configuration options. See `deployment/docker/.env.example` for the
authoritative, up-to-date list.

## Database

| Variable | Default | Description |
|---|---|---|
| `DB_USER` | `kioku` | Postgres user |
| `DB_PASSWORD` | `kioku` | Postgres password |
| `DB_NAME` | `kioku` | Postgres database name |

## Hivemind

| Variable | Default | Description |
|---|---|---|
| `HIVEMIND_JWT_SECRET` | — | JWT signing secret (64-char hex, required) |
| `HIVEMIND_ENCRYPTION_SECRET` | — | Field-level encryption secret (64-char hex, required) |
| `HIVEMIND_PORT` | `9100` | Hivemind API port |

## Kioku

| Variable | Default | Description |
|---|---|---|
| `KIOKU_ADMIN_API_TOKEN` | — | Kioku admin API token (required) |
| `KIOKU_PUBLIC_URL` | `http://localhost:8056` | Public URL for the Kioku API gateway |
| `KIOKU_PUBLIC_API_URL` | — (compose falls back to `https://meetings.kioku.chat` if unset — see warning below) | Public URL the dashboard's browser-side code uses for its WebSocket connection |
| `KIOKU_BOT_IMAGE` | `ghcr.io/kioku-org/kioku-stateless:latest` | Docker image for bot pods |
| `INTERNAL_API_SECRET` | — | Secret for internal API callbacks |

<Warning>
  `docker-compose.stateful.yml` still defaults `KIOKU_PUBLIC_API_URL` to
  `https://meetings.kioku.chat` at the compose level if you leave it unset. Always set it
  explicitly for self-hosted deployments, or the dashboard's browser-side WebSocket will
  silently point at Kioku's production domain instead of your server.
</Warning>

## Redis

| Variable | Default | Description |
|---|---|---|
| `REDIS_PASSWORD` | `kioku-redis` | Redis AUTH password — change from the default if Redis is exposed publicly |

## Storage

| Variable | Default | Description |
|---|---|---|
| `STORAGE_BACKEND` | `minio` | Storage backend |
| `MINIO_ACCESS_KEY` | `kioku-access-key` | MinIO access key |
| `MINIO_SECRET_KEY` | `kioku-secret-key` | MinIO secret key |
| `MINIO_BUCKET` | `kioku-recordings` | MinIO bucket name |
| `RECORDING_ENABLED` | `false` | Enable audio/video recording capture |

## Vector DB

| Variable | Default | Description |
|---|---|---|
| `VECTOR_API_KEY` | — | pgvector API key (optional) |

Note: this deployment remaps pgvector's default ports — HTTP/REST is `6334` and gRPC is
`6335` (not pgvector's stock `6333`/`6334`). Hivemind connects on the **gRPC** port (`6335`).

## AI Integrations (Optional)

| Variable | Description |
|---|---|
| `OPENROUTER_API_KEY` | OpenRouter API key for STT and LLM features |
| `OPENROUTER_STT_MODEL` | OpenRouter speech-to-text model (required when `STT_BACKEND=openrouter`) |
| `OPENROUTER_LLM_MODEL` | OpenRouter chat model for dashboard AI features |
| `KIOKU_TRANSCRIBER_API_KEY` | Transcription service API key |
| `ZOOM_CLIENT_ID` | Zoom OAuth client ID |
| `ZOOM_CLIENT_SECRET` | Zoom OAuth client secret |

## Transcription

Passed to each `kioku-stateless` bot pod and, if the `shared-whisper` compose profile is
enabled, the shared `kioku-whisper` service — both run the same Rust
([kiku](https://crates.io/crates/kiku)/whisper.cpp) transcription binary. See
[GPU vs CPU Modes](/deployment/gpu-cpu-modes).

| Variable | Default | Description |
|---|---|---|
| `STT_BACKEND` | `local` | `local` (local whisper.cpp, GPU with CPU fallback) or `openrouter` (cloud STT via OpenRouter) |
| `OPENROUTER_API_KEY` | — | Required when `STT_BACKEND=openrouter` |
| `OPENROUTER_STT_MODEL` | — | Required when `STT_BACKEND=openrouter` |
| `BOT_WHISPER_MODEL` | `large-v3-turbo` | ggml model name for the local backend (maps to the service's `MODEL_SIZE`) |
| `BOT_TRANSCRIPTION_SERVICE_URL` | — | Set to `http://kioku-whisper:8000` to point local bots at the shared `kioku-whisper` instance instead of each spawning its own in-pod model. |

## Dashboard / OAuth

| Variable | Default | Description |
|---|---|---|
| `NEXTAUTH_SECRET` | — | Dashboard session secret (required) |
| `NEXTAUTH_URL` | — | Dashboard's own public URL (required for OAuth redirects) |
| `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` | — | Google sign-in (also used for the CLI's Calendar-consent round trip) |
| `GITHUB_CLIENT_ID` / `GITHUB_CLIENT_SECRET` | — | GitHub sign-in |
| `AZURE_AD_CLIENT_ID` / `AZURE_AD_CLIENT_SECRET` / `AZURE_AD_TENANT_ID` | — | Microsoft Entra ID sign-in |
| `KIOKU_ALLOW_DIRECT_LOGIN` | — | Allow email/password login with no OAuth configured |
| `INTERNAL_API_SECRET` | — | Shared secret for the dashboard's `/internal/provision` call into Hivemind |

## General

| Variable | Default | Description |
|---|---|---|
| `LOG_LEVEL` | `INFO` | Logging level |
| `CORS_ORIGINS` | `*` | CORS allowed origins |
| `KIOKU_ENV` | `production` | Environment flag |

## Cloudflare Tunnel

| Variable | Default | Description |
|---|---|---|
| `CLOUDFLARED_CREDENTIALS_DIR` | `~/.cloudflared` | Path to Cloudflare tunnel credentials |

## Runtime API

| Variable | Default | Description |
|---|---|---|
| `LOCAL_BOT_THRESHOLD` | `3` | Max local bots before refusing additional bot requests |

## Build Paths

| Variable | Default | Description |
|---|---|---|
| `KIOKU_KIOKU_PATH` | `../../services` | Root of the services directory (for Docker build contexts) |
| `HIVEMIND_PATH` | `../../services/crates/hivemind` | Path to hivemind source (for Docker builds) |
