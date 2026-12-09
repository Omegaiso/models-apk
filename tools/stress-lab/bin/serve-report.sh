#!/usr/bin/env bash
# Sirve reports/ desde la Mac en 127.0.0.1:8766 y recuerda el túnel SSH.
# Uso: bin/serve-report.sh [stop]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PORT="${PORT:-8766}"
PIDFILE="$ROOT/reports/http.pid"
HOST="${MAC_HOST:-192.168.184.249}"

if [ "${1:-}" = "stop" ]; then
  [ -f "$PIDFILE" ] && kill "$(cat "$PIDFILE")" 2>/dev/null || true
  rm -f "$PIDFILE"
  echo "visor parado"
  exit 0
fi

mkdir -p "$ROOT/reports"
if [ -f "$PIDFILE" ] && kill -0 "$(cat "$PIDFILE")" 2>/dev/null; then
  echo "ya está sirviendo en :$PORT (pid $(cat "$PIDFILE"))"
else
  cd "$ROOT/reports"
  nohup python3 -m http.server "$PORT" --bind 127.0.0.1 >"$ROOT/reports/http.log" 2>&1 &
  echo $! >"$PIDFILE"
  echo "visor en la Mac :$PORT (pid $(cat "$PIDFILE"))"
fi

echo "Desde el PC:"
echo "  ssh -N -L $PORT:127.0.0.1:$PORT smartautomata@$HOST"
echo "  http://127.0.0.1:$PORT/"
