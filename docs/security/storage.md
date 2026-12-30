---
title: "Storage"
description: "What data Kioku stores and where."
---

## Storage Systems

Kioku uses four storage backends, all running locally inside (or alongside) the stateful container:

| System | Volume | What's stored |
|---|---|---|
| **PostgreSQL** | `kioku-postgres-data` | Users, companies, meetings, documents, sessions, messages, API keys |
| **pgvector** | `kioku-pgvector-data` | Vector embeddings for all meetings and documents |
| **MinIO** | `kioku-minio-data` | Meeting audio recordings (only if `RECORDING_ENABLED=true`) |
| **Redis** | `kioku-redis-data` | Live transcription streams, bot scheduling (ephemeral) |

## PostgreSQL Schema (Key Tables, schema `hivemind`)

- `workspaces` — tenant records (formerly `companies`)
- `users` — user accounts (email, hashed password); membership + role live in `workspace_members`, allowing one user to belong to multiple workspaces
- `meetings` — meeting metadata and transcript chunks (in `knowledge_chunks`)
- `knowledge_documents` — document metadata (text not stored, only embeddings in pgvector)
- `coding_sessions` — ingested arbitrary content (e.g. coding sessions)
- `sessions` — AI chat sessions
- `messages` — session messages
- `trace_steps` — per-session agent execution traces (tool calls, status, timing)
- `workspace_api_keys` — long-lived API key records

Passwords and API keys are hashed (bcrypt). Despite `HIVEMIND_ENCRYPTION_SECRET` being a
required deployment secret, Hivemind's Rust source has no code path that reads it —
everything else (transcripts, document text, session messages) is stored as plaintext in
PostgreSQL, not application-level-encrypted.

## pgvector Collections

All embeddings are in a single collection named `knowledge`. Each vector stores:
- `workspace_id` — for tenant isolation filtering
- `chunk_type` — `transcript`, `document`, or `session`
- `text` — the original chunk text
- Source metadata (meeting ID + speaker, document ID + chunk index, or session ID)

## Recording Storage

Recordings are off by default (`RECORDING_ENABLED=false`). When enabled:
- Audio is captured by the bot and streamed to MinIO during the meeting
- Stored as a `.webm` or `.wav` master file in the `kioku-recordings` bucket
- Accessible via the Kioku API

## Backup

None of Kioku's storage backends include built-in backup scheduling. On self-hosted deployments:

```bash
# PostgreSQL logical dump
docker exec kioku-stateful pg_dump -U $DB_USER $DB_NAME > meetings-backup.sql

# pgvector snapshot (live, non-destructive) — HTTP port is 6334 in this deployment, not pgvector's stock 6333
curl -X POST http://localhost:6334/collections/knowledge/snapshots

# Volume-level backup (best done while container is stopped)
docker run --rm \
  -v kioku-postgres-data:/data \
  -v $(pwd):/out \
  busybox tar czf /out/postgres.tar.gz /data
```

## Volume Locations

Named Docker volumes are managed by the Docker engine. To find the host path:

```bash
docker volume inspect kioku-postgres-data
# → "Mountpoint": "/var/lib/docker/volumes/kioku-postgres-data/_data"
```

Volumes are not encrypted at rest by default. Use OS-level disk encryption (LUKS on Linux) or encrypted volume mounts to protect data at rest.
