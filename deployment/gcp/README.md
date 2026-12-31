# Kioku cloud images

The gateway image serves the egui/eframe client at `/dashboard/` using
`KIOKU_DASHBOARD_DIR=/opt/kioku/dashboard`. The browser fetches API requests
from the same origin. Route this path to the gateway, including all nested
assets. The separate Next.js image remains available for the flows listed in
[the migration notes](../../services/crates/dashboard/README.md).

The gateway needs PostgreSQL, Redis and Hivemind configuration. Supply
`KIOKU_ADMIN_API_TOKEN` and `KIOKU_ADMIN_TOKEN` from the same secret for the
internal account link. Keep the in-process meeting, admin and MCP URLs on
loopback as configured in the Dockerfile. A deployment that still overrides
these URLs with the retired services must update those overrides before rollout.

Run `bash deployment/gcp/build.sh PROJECT_NUMBER REGION REGISTRY RELEASE` from the Kioku root. Add `--push` only when publishing a new immutable release. The dashboard embeds the gateway URL at build time. Build separate images for each project and region.

The sibling Terraform repository (`../arch/README.md` relative to the Kioku root) covers provisioning, secret seeding, rollout, verification and rollback. Its host script supplies the environment for `supervisord.conf`. Keep runtime controls on loopback and leave proxy header handling disabled. The cloud bot uses the CPU-only `cloud-bot` target in the stateless Dockerfile.
