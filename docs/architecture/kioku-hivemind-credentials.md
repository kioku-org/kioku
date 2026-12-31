# Kioku ↔ Hivemind Credential Linking

Hivemind and Kioku are separate services with separate credential systems —
different schemas, different hashing, no shared users table. There is no
single merged "users" table; the two are linked by reference, not by schema
merge. This documents the resulting shape after the per-user Kioku token
link, with Hivemind's `company` → `workspace` rename applied.

## Schema

```mermaid
erDiagram
    "hivemind.workspaces" ||--o{ "hivemind.users" : "workspace_members"
    "hivemind.workspaces" ||--o{ "hivemind.workspace_api_keys" : owns
    "hivemind.users" ||--o{ "hivemind.workspace_api_keys" : owns
    "hivemind.users" ||--o| "kioku.users" : "linked by email (kioku_user_id)"
    "hivemind.users" ||--o| "kioku.api_tokens" : "linked by email (kioku_token_id)"
    "kioku.users" ||--o{ "kioku.api_tokens" : owns

    "hivemind.workspaces" {
        uuid id PK
        varchar name
        varchar slug UK
        varchar tier "free | pro | teams, default free"
    }

    "hivemind.users" {
        uuid id PK
        varchar email UK
        varchar name
        text password_hash
        integer kioku_user_id "logical FK -> kioku.users.id"
        integer kioku_token_id "logical FK -> kioku.api_tokens.id"
        text kioku_token "plaintext, mirrors kioku.api_tokens.token"
    }

    "hivemind.workspace_api_keys" {
        uuid id PK
        uuid workspace_id FK
        uuid user_id FK
        varchar name
        varchar key_prefix "kioku_ prefix (legacy: cmp_)"
        text key_hash "bcrypt"
    }

    "kioku.users" {
        integer id PK
        varchar email UK
        varchar name
        integer max_concurrent_bots "default 1 (free tier)"
        varchar tier "free | pro | team, default free"
        jsonb data
    }

    "kioku.api_tokens" {
        integer id PK
        varchar token UK "plaintext"
        integer user_id FK
        text_array scopes
        varchar name
    }
```

A single Hivemind `user` can belong to and switch between **multiple workspaces**
(`memberships` in the JWT) — the diagram above shows one user's membership edge into
one workspace, but the relationship is many-to-many via `workspace_members`.

## Why two systems, not one

- **Hivemind** (`services/crates/hivemind`, schema `hivemind`): `kioku_<hex>` keys,
  bcrypt-hashed in `workspace_api_keys`. Owns CLI/MCP-facing auth — the
  credential a user actually holds (`kioku signin --api-key ...`).
- **Kioku** (`services/crates/admin` + `services/crates/meeting`, schema `kioku`):
  plaintext `api_tokens`, validated by `admin-api`'s `POST /internal/validate`.
  Owns bot-management auth (`X-API-Key` on the gateway's `/bots*` routes).

These predate each other and were never designed to share a credential
format (bcrypt hash vs. plaintext lookup can't be reconciled into one
literal string safely). Rather than force one raw secret to double as both,
each Hivemind user gets **their own linked Kioku user + Kioku token**,
provisioned lazily.

## Provisioning flow

1. A Hivemind user calls anything that proxies to Kioku (`POST /kioku/bots`,
   `GET /kioku/bots/status`, `DELETE /kioku/bots/:platform/:native_meeting_id`,
   `GET /kioku/meetings`, or the `GET /kioku/token` exchange endpoint).
2. `resolve_kioku_api_key` (`services/crates/hivemind/src/handlers/kioku.rs`) checks
   `hivemind.users.kioku_token`. If already set, use it — no network call.
3. If unset, find-or-create the Kioku user by email
   (`POST {kioku_admin_api_url}/admin/users`, admin-api's existing
   find-or-create-by-email endpoint) and mint a token for them
   (`POST /admin/users/{id}/tokens`), both authenticated with the shared
   `kioku_admin_token` (an actual Kioku admin secret, not a per-user one).
4. Store the result on `hivemind.users` (`kioku_user_id`, `kioku_token_id`,
   `kioku_token`) so every future call for that user is a local read, not a
   re-provision.
5. If provisioning fails or isn't configured (`kioku_admin_token` empty),
   fall back to the shared `kioku_admin_token` directly — preserves the
   original single-shared-credential behavior rather than breaking outright.

This replaces "every Hivemind user's Kioku calls authenticate as one static
shared service account" with "every Hivemind user has their own Kioku
identity and token," without requiring a database/schema merge or any
downtime-risking migration of either service's existing credential table.

## MCP unification

The single unified MCP server (`services/crates/mcp`, `kioku-mcp`, port 18888) hosts both the
knowledge tools and the meeting/bot tools behind one endpoint. For meeting/bot tools, it
calls `GET /kioku/token` on Hivemind first (`resolve_kioku_key` in `services/crates/mcp/src/auth.rs`) to resolve
whichever Kioku credential it was given (JWT, `kioku_...` key, or a raw Kioku key) into the
caller's per-user Kioku API key, then forwards to the Kioku gateway as `X-API-Key`. For
knowledge tools, it forwards the caller's original bearer token straight to Hivemind, which
validates it itself. So `kioku mcp`'s single printed credential works against every tool —
knowledge and meetings alike. See [MCP overview](/mcp/overview) for the full tool list.
