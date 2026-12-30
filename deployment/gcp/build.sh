#!/bin/bash
# Usage: bash deployment/gcp/build.sh PROJECT_NUMBER REGION REGISTRY TAG [--push]
set -euo pipefail
cd "$(dirname "$0")/../.."
number=${1:?Google Cloud project number}
region=${2:?Region}
registry=${3:?Terraform registry output}
release=${4:?Immutable release tag}
gateway="https://kioku-gateway-$number.$region.run.app"
build() {
  name=$1
  shift
  docker buildx build --platform linux/amd64 --load -t "$registry/$name:$release" "$@"
}
build gateway -f deployment/gcp/Dockerfile --target gateway .
build host -f deployment/gcp/Dockerfile --target host .
build dashboard --build-arg KIOKU_API_URL="$gateway" services/dashboard
build bot -f deployment/docker/Dockerfile.stateless --target cloud-bot .
if [[ ${5:-} = --push ]]; then
  for name in gateway host dashboard bot; do
    docker push "$registry/$name:$release"
  done
fi
