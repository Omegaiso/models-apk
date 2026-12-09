#!/usr/bin/env bash
# Para la API falsa y el frontend e2e arrancados por start-e2e.sh.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"

for name in web api; do
  pidfile="$ROOT/$name.pid"
  if [ -f "$pidfile" ]; then
    pid="$(cat "$pidfile")"
    kill "$pid" 2>/dev/null || true
    rm -f "$pidfile"
  fi
done

echo "e2e parado"
