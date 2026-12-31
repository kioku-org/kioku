---
title: "Kioku"
---
Kioku is the meeting-bot platform carried in the Kioku monorepo, with workspace-schema
isolation and voice/agent extensions.

## Services

| Service | Port | Framework | Purpose |
|---|---|---|---|
| api-gateway | **8056** | Rust (axum) | Public API entry point |
| admin-api | **8001** | Python (FastAPI) | User/token management, internal validation |
| meeting-api | **8080** | Python (FastAPI) | Bot lifecycle, transcription collector, recordings, webhooks |
| agent-api | **8100** | Python (FastAPI) | In-meeting AI agent (chat/workspace files) |
| runtime-api-local | 8091 | Python (FastAPI) | Container orchestration — Docker backend |
| cookie | 8099 | Python (FastAPI) | Stores browser session cookies for authenticated bot mode |
| transcription | 8000 | Rust ([kiku](https://crates.io/crates/kiku)/whisper.cpp) | Local whisper.cpp (GPU, CPU fallback) or cloud STT via OpenRouter; embedded per-pod, optionally a shared instance (see below) |
| mcp | 18888 | Rust (`kioku-mcp`) | The one unified MCP server — see [MCP overview](/mcp/overview) |
| redis | 6379 | — | Transcription streams, bot pool/reaper coordination |
| minio | 9000 | — | Recording storage |
| kioku-bot | — | TypeScript (Playwright) | Browser bot that joins meetings |

<Note>
</Note>

`api-gateway` is the real public entry point and is more than a reverse proxy: it validates
API keys against admin-api (with a 60s cache), enforces per-route-prefix scopes
(`bot`/`browser`/`tx`), forwards `/mcp` to the MCP service, and owns its own application
logic for VNC/CDP browser-remote-control proxying, transcript share links, a multiplexed
WebSocket (`/ws`), and live-meeting-context injection for the agent-chat routes.

## Runtime API backends

The meeting runtime spawns bot containers through the local Docker socket.

Container templates live in `profiles.yaml` (hot-reloaded via SIGHUP), with three profiles
defined today: `meeting` (the Playwright bot, GPU), `whisper` (shared-whisper pool shard —
see [GPU vs CPU Modes](/deployment/gpu-cpu-modes)), and `browser-session` (persistent
authenticated Chrome + VNC). agent-api's container manager requests a fourth profile,
`agent`, for its Claude Code CLI sessions, but `profiles.yaml` has no `agent:` entry —
agent-container spawning via runtime-api is not wired up yet.

## Bot Lifecycle

```
1. SPAWN
   kioku meet <link> (or POST /kioku/bots) → Hivemind → meeting-api → runtime-api → bot pod starts

2. MEETING
   Bot joins Google Meet/Zoom/Teams
   Audio captured → embedded transcription service (kiku/whisper.cpp, or cloud STT) transcribes → Redis stream → meeting-api collector
   Bot sends status callbacks (joining, awaiting_admission, started, status_change, exited)

3. STOP (one of three paths)
   a) User stop: kioku meet --kill <id> / DELETE /bots → runtime-api stops the pod
   b) Bot self-exit: alone-detection timeout or the human leaves
   c) Scheduler timeout: max meeting duration → auto-stop

4. CLEANUP
   runtime-api detects exit → fires callback → meeting-api finalizes the meeting
   Transcript sent to Hivemind → embedded → searchable
```

Supported platforms: **Google Meet, Zoom, Microsoft Teams**.

### Alone-detection

Google Meet and MS Teams both poll participant count and auto-leave after a configurable
timeout once everyone else has left (`everyoneLeftTimeout`, fed by meeting-api's
`BOT_MAX_TIME_LEFT_ALONE`, default 2 minutes) or if no one ever joins
(`startupAloneTimeoutSeconds`). **Zoom has no alone-detection at all** — a Zoom bot left
alone in an empty meeting will not self-leave on a timeout. This is a known open gap, not
yet filed as a GitHub issue.

### Beyond bot-in-meeting capture

meeting-api and agent-api also support features not covered elsewhere in these docs:
an in-tab browser-extension capture mode (`POST /extension/sessions`, no bot required),
and in-meeting voice/avatar/screen-share agent control (`/bots/{platform}/{id}/speak`,
`/chat`, `/screen`, `/avatar`, `/events`). These are real, shipped endpoints — ask in the
project if you need them documented in more depth.
