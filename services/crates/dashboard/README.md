# Kioku dashboard

The `kioku-dashboard` package uses one egui application for desktop and WebAssembly. Run the commands below from `services/`.

## Desktop

```sh
KIOKU_API_URL=http://127.0.0.1:8056 cargo run --locked -p kioku-dashboard
```

Point the URL at the Kioku gateway root. Use HTTPS outside local development. An existing workspace login or workspace key gives access to documents and members. A meeting API key opens the meeting tools directly. The admin page requires a separate operator credential.

## Browser

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --locked --version 0.2.126
bash crates/dashboard/build-web.sh
export KIOKU_DASHBOARD_DIR="$PWD/target/dashboard-site"
cargo run --locked -p kioku-server
```

Use the same wasm-bindgen CLI version as the library pinned in Cargo.toml. The build script accepts an optional output directory and requires Bash, sha256sum and gzip. Serve only the generated site. The HTML loader starts the versioned WASM bundle on a WebGL canvas. The gateway serves compressed assets when supported and keeps API responses outside the asset cache policy.

The server must already have its normal PostgreSQL, Redis, gateway and Hivemind settings. Its default HTTP port is 8080. Visit `http://localhost:8080/dashboard/` or the corresponding gateway origin. For a local-only listener set `KIOKU_BIND_ADDR=127.0.0.1`. If port 8081 is occupied, change `KIOKU_MEETING_PORT`, `MEETING_API_URL` and `TRANSCRIPTION_COLLECTOR_URL` together. Both URLs must point at the private meeting listener.

The GCP gateway image and the stateful Docker image build and serve this client automatically. With the default stateful port mapping use `http://localhost:8056/dashboard/`. The dashboard never needs a provider secret baked into the web bundle.

## Migration status

- The client supports personal registration, password or key login, meeting search and pagination, join requests, stop, transcript and chat, notes, document upload and search, member listing, workspace API keys, webhook updates, operator quota edits and MCP configuration.
- Sessions are in memory. Refreshing the page clears local credentials. Signing out calls the existing Hivemind sign-out endpoint for workspace sessions, which revokes the user's sessions in that workspace. The meeting API key itself remains valid.
- Meeting status refreshes every 15 seconds while the list contains active jobs. An active detail view refreshes every five seconds. Joining still requires a working bot provisioner and transcript collector.
- Keep the Next.js dashboard for magic links, OAuth and calendar integrations, recording playback, AI tools and additional administration and documentation pages. Persistent sessions, WebSocket updates and complete feature parity remain open.

## Checks

```sh
cargo test --locked --profile ci -p kioku-dashboard
cargo clippy --locked --profile ci -p kioku-dashboard --all-targets -- -D warnings
```

The headless tests exercise the screens in English and Indonesian, request credential selection, session reset and chat isolation. Use disposable accounts and a local database when testing meeting requests or key changes.
