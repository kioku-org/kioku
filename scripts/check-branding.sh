#!/usr/bin/env bash
# Fail CI when legacy product branding appears in first-party code or paths.
set -euo pipefail
cd "$(dirname "$0")/.."
pattern='vexa'
allowlist=(
  '^services/hivemind/migrations/'
  '^services/crates/storage/src/schema\.sql$'
  '^services/hivemind/src/services/vector/tests\.rs$'
  '^ACKNOWLEDGMENTS\.md$'
  '^SESSION\.md$'
  '^PLAN\.md$'
)
filter_allowlist() {
  local file
  while IFS= read -r file; do
    local allowed=0
    for re in "${allowlist[@]}"; do
      if [[ "$file" =~ $re ]]; then allowed=1; break; fi
    done
    (( allowed == 0 )) && printf '%s\n' "$file"
  done
}
# Paths (case-insensitive)
path_hits=$(git ls-files | grep -i "$pattern" | filter_allowlist || true)
# Contents (case-insensitive, skip binary)
content_hits=$(git grep -inI "$pattern" -- . ':!ACKNOWLEDGMENTS.md' ':!services/hivemind/migrations' ':!services/crates/storage/src/schema.sql' ':!services/hivemind/src/services/vector/tests.rs' ':!SESSION.md' ':!PLAN.md' || true)
if [[ -n "$path_hits$content_hits" ]]; then
  echo "Legacy branding found:" >&2
  [[ -n "$path_hits" ]] && echo "$path_hits" >&2
  [[ -n "$content_hits" ]] && echo "$content_hits" >&2
  exit 1
fi
echo "Branding check passed"
