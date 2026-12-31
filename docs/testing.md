---
title: "Testing"
---
How to run and write tests for Kioku.

## Test Overview

Run `cargo test --locked --workspace --profile ci` from `services/` for the Rust workspace. The live Hivemind and CLI integration tests require a running server.

| Layer | Location | Requires Server | Run With |
|---|---|---|---|
| CLI unit tests | `services/crates/cli/` | No | `cargo test -p kioku-cli` |
| Hivemind unit tests | `services/crates/hivemind/` (inline) | No | `cargo test --bin kioku-hivemind` |
| Hivemind integration tests | `services/crates/hivemind/tests/` | Yes | `cargo test` |
| CLI integration tests | `services/crates/cli/tests/` | Yes | `cargo test -p kioku-cli --features integration` |

## CLI Unit Tests

These test serialization, auth file handling, and API types. No running server needed.

```bash
cd services

# Run all unit tests
cargo test --locked -p kioku-cli

# Run with output
cargo test --locked -p kioku-cli -- --nocapture
```

### Test Coverage

**Authentication** (3 tests, `tests/auth_test.rs`):
- Auth file roundtrip (write to disk, read back)
- Full-field serialization
- Deserialization with an omitted optional field (`active_workspace_id`)

**CLI commands** (inline tests in `src/`)
- Server URL resolution (CLI override, env var, default)
- CLI argument parsing
- Document delete target resolution (exact ID, prefix, ambiguous, unknown)
- Auth key delete target resolution (ID, prefix, unknown)
- MCP config/URL building (both servers present, port replacement, subdomain vs. path fallback)
- Bot-kill target resolution (exact ID, prefix, ambiguous, unknown) + segment-key selection
- Google Calendar date parsing (valid, invalid month, wrong format) + week-range calculation

**HTTP client** (12 tests: 11 in `tests/types_test.rs`, 1 inline in `src/client/mod.rs`):
- Auth session roundtrip, session defaults, workspace config/auth-key fields
- Knowledge search request defaults + result nesting
- Meeting ingest defaults, message roundtrip, content-part text, upload response fields
- API error format
- Document MIME type inference from extension

## Hivemind Unit Tests

Run the inline unit tests (knowledge chunking, PDF parsing):

```bash
cd services/crates/hivemind
SQLX_OFFLINE=true cargo test --bin kioku-hivemind
```

## Hivemind Integration Tests

These test the full API stack. Requires a running Hivemind instance.

```bash
# Start the stack first (scripts/setup.sh and scripts/manage.sh predate the
# current single-container image and don't reflect it — use compose directly)
cd deployment/docker
cp .env.example .env   # fill in secrets
docker compose -f docker-compose.stateful.yml up -d

# Run integration tests
cd ../../services/crates/hivemind/tests
cargo test --locked
```

Tests cover:
- Auth flow (register, signin, signout, /auth/me)
- Company management (config, members, invites, auth keys)
- Session CRUD
- Message send and list
- Meeting ingest and list
- Knowledge search (requires Ollama embeddings)

### Embedding-Dependent Tests

Some knowledge tests require a running Ollama instance. These auto-skip in CI without an embedding service:

```bash
# Tests check for Ollama via EMBEDDING_API_URL env var
# If unavailable, they print "SKIP: embedding service not available"
```

## CLI Integration Tests

Tests the `kioku_cli::client` module against a live server:

```bash
cd services
HIVEMIND_URL=http://localhost:9100 cargo test --locked -p kioku-cli --test integration_test --features integration
```

Tests cover:
- Auth lifecycle (register, signin, whoami)
- Session CRUD
- Message send and list
- Meeting ingest and list
- Auth key CRUD
- Knowledge search

## CI Pipeline

GitHub Actions runs two workflows:

### Service Tests (`.github/workflows/service-tests.yml`)

Pushes and pull requests targeting `main` or `master` trigger this workflow when you change a Rust service, the CLI, dashboard, shared Cargo manifests, lockfile, toolchain or workflow itself.

| Job | What it tests |
|---|---|
| `hivemind-lint` | Workspace formatting and Hivemind Clippy checks |
| `hivemind-build` | Build release binary + unit tests + upload artifact |
| `cli-lint` | Clippy for the CLI package |
| `cli-unit` | Unit tests (excluding integration) |
| `dashboard-unit` | vitest |
| `dashboard-build` | Next.js production build |
| `mcp-unit` | Rust tests for MCP, the gateway and cloud transcription, plus an MCP binary for integration |
| `mcp-lint` | Clippy for the same three packages |
| `integration` | PostgreSQL, pgvector, Hivemind, CLI, MCP and dashboard |

To verify meeting link parsing with an MCP server running locally, run `bash services/crates/mcp/tests/smoke.sh` from the repository root. Set `PORT` if the server uses a port other than 18888. The test initializes a session and calls the parser with a sample link. It never joins a meeting.

### Container builds (`.github/workflows/ci.yml`)

This workflow builds and publishes the stateful and stateless images. Run the service tests separately before publishing a release.

## Writing New Tests

### CLI Unit Tests

Add tests in `services/crates/cli/tests/`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_my_feature() {
        let result = my_function();
        assert_eq!(result, expected);
    }
}
```

### Integration Tests

Add tests in `services/crates/hivemind/tests/`:

```rust
use reqwest::Client;
use serde_json::json;

#[tokio::test]
async fn test_new_endpoint() {
    let c = Client::new();
    let resp = c.get(format!("{}/health", base_url()))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
}
```
