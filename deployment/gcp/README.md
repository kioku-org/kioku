# Kioku cloud images

Run `bash deployment/gcp/build.sh PROJECT_NUMBER REGION REGISTRY RELEASE` from the Kioku root. Add `--push` only when publishing a new immutable release. The dashboard embeds the gateway URL at build time. Build separate images for each project and region.

The sibling Terraform repository (`../arch/README.md` relative to the Kioku root) covers provisioning, secret seeding, rollout, verification and rollback. Its host script supplies the environment for `supervisord.conf`. Keep runtime controls on loopback and leave proxy header handling disabled. The cloud bot uses the CPU-only `cloud-bot` target in the stateless Dockerfile.
