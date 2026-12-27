#!/bin/sh
# Minimal MCP stdio server: initialize, tools/list, tools/call echo.
# `no-key` as an argument fails to start; asked to echo "crash", it ends.
set -eu
if [ "${1:-}" = no-key ]; then
  echo 'MOCK_KEY is not set' >&2
  exit 2
fi
while IFS= read -r line; do
  [ -z "$line" ] && continue
  id=$(printf '%s' "$line" | sed -n 's/.*"id":[[:space:]]*\([0-9][0-9]*\).*/\1/p')
  method=$(printf '%s' "$line" | sed -n 's/.*"method":[[:space:]]*"\([^"]*\)".*/\1/p')
  case "$method" in
    initialize)
      printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":${id:-1},\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"mock-mcp\",\"version\":\"0\"}}}"
      ;;
    notifications/initialized)
      ;;
    tools/list)
      printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":${id:-1},\"result\":{\"tools\":[{\"name\":\"echo\",\"description\":\"Echo text\",\"inputSchema\":{\"type\":\"object\",\"properties\":{\"text\":{\"type\":\"string\"}},\"required\":[\"text\"]}}]}}"
      ;;
    tools/call)
      text=$(printf '%s' "$line" | sed -n 's/.*"text":[[:space:]]*"\([^"]*\)".*/\1/p')
      if [ "$text" = crash ]; then
        echo 'out of luck' >&2
        exit 3
      fi
      printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":${id:-1},\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"${text}\"}]}}"
      ;;
    *)
      if [ -n "$id" ]; then
        printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32601,\"message\":\"unknown method\"}}"
      fi
      ;;
  esac
done
