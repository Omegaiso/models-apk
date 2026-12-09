#!/usr/bin/env bash
# Arranca la API falsa y el frontend standalone del e2e en la Mac.
set -euo pipefail

export PATH="/opt/homebrew/bin:/Users/smartautomata/.local/bin:$PATH"
ROOT="$(cd "$(dirname "$0")" && pwd)"
SRC="$ROOT/src"

"$ROOT/stop-e2e.sh" >/dev/null 2>&1 || true

if [ ! -f "$SRC/frontend/.next/standalone/server.js" ]; then
  echo "Falta el build standalone. Ejecuta build-e2e.sh primero." >&2
  exit 1
fi

cd "$SRC/test/e2e"
nohup node api-falsa/servidor.mjs >"$ROOT/api.log" 2>&1 &
echo $! >"$ROOT/api.pid"

nohup env \
  PORT=3190 \
  HOSTNAME=127.0.0.1 \
  BACKEND_URL=http://127.0.0.1:18190 \
  NODE_ENV=production \
  node "$SRC/frontend/.next/standalone/server.js" >"$ROOT/web.log" 2>&1 &
echo $! >"$ROOT/web.pid"

for _ in $(seq 1 30); do
  if curl -fsS --max-time 2 http://127.0.0.1:3190/health >/dev/null 2>&1; then
    echo "web lista en http://127.0.0.1:3190 (API falsa 18190)"
    exit 0
  fi
  sleep 1
done

echo "No respondió /health. Revisa $ROOT/web.log y $ROOT/api.log" >&2
exit 1
