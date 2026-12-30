#!/usr/bin/env bash
# Exercise the same streamable HTTP session and parser a client uses.
set -euo pipefail
base="http://127.0.0.1:${PORT:-18888}"
curl -fsS --retry-all-errors --max-time 3 --retry 10 --retry-delay 1 "$base/health" >/dev/null
headers=$(mktemp)
trap 'rm -f "$headers"' EXIT
rpc() {
  curl -fsS --max-time 15 "$base/mcp" \
    -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' \
    -H 'Authorization: Bearer local-smoke-test' "$@" |
    sed -n -e 's/^data: *//p' -e '/^{/p'
}
rpc -D "$headers" -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}}' |
  jq -es 'any(.[]; .result.protocolVersion != null)' >/dev/null
session=$(awk 'tolower($1)=="mcp-session-id:" {print $2}' "$headers" | tr -d '\r')
test -n "$session"
rpc -H "Mcp-Session-Id: $session" -d '{"jsonrpc":"2.0","method":"notifications/initialized"}' >/dev/null
rpc -H "Mcp-Session-Id: $session" -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"parse_meeting_link","arguments":{"meeting_url":"https://meet.google.com/abc-defg-hij"}}}' |
  jq -es 'map(select(.id == 2))[0].result.content[0].text | fromjson | .platform=="google_meet" and .native_meeting_id=="abc-defg-hij"'
