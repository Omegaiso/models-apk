#!/usr/bin/env bash
# Ejecuta un escenario k6 y deja un informe HTML + summary.json en reports/.
#
# Uso:
#   bin/run-k6.sh smoke|load|browser
#   BASE_URL=http://127.0.0.1:3190 VUS=20 bin/run-k6.sh load
#   K6_NO_INFLUX=1 bin/run-k6.sh smoke
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
K6="${K6_BIN:-/opt/homebrew/bin/k6}"
SCENARIO="${1:-smoke}"
BASE="${BASE_URL:-http://127.0.0.1:3190}"
STAMP="$(date +%Y%m%d-%H%M%S)"
OUT="$ROOT/reports/$STAMP-$SCENARIO"
mkdir -p "$OUT"

case "$SCENARIO" in
  smoke|load|browser) ;;
  *) echo "Escenario no válido: $SCENARIO (smoke|load|browser)" >&2; exit 2 ;;
esac

if [ ! -x "$K6" ]; then
  echo "No encuentro k6 en $K6. Instala con: brew install k6" >&2
  exit 2
fi

# Chromium para k6/browser: reutiliza el de Playwright si existe.
if [ "$SCENARIO" = "browser" ] && [ -z "${K6_BROWSER_EXECUTABLE_PATH:-}" ]; then
  shopt -s nullglob
  for candidate in \
    "$HOME/Library/Caches/ms-playwright"/chromium-*/chrome-mac*/Chromium.app/Contents/MacOS/Chromium \
    "$HOME/Library/Caches/ms-playwright"/chromium-*/chrome-mac*/Google\ Chrome\ for\ Testing.app/Contents/MacOS/Google\ Chrome\ for\ Testing; do
    if [ -x "$candidate" ]; then
      export K6_BROWSER_EXECUTABLE_PATH="$candidate"
      break
    fi
  done
  shopt -u nullglob
fi

ARGS=(run --summary-export="$OUT/summary.json")
if [ "${K6_NO_INFLUX:-0}" != "1" ]; then
  if [ -n "${K6_INFLUXDB_URL:-}" ]; then
    ARGS+=(--out "influxdb=$K6_INFLUXDB_URL")
  elif curl -fsS --max-time 2 http://127.0.0.1:8086/ping >/dev/null 2>&1; then
    ARGS+=(--out "influxdb=http://127.0.0.1:8086/k6")
  fi
fi

export BASE_URL="$BASE"
export REPORT_DIR="$OUT"

set +e
"$K6" "${ARGS[@]}" "$ROOT/k6/$SCENARIO.js" 2>&1 | tee "$OUT/k6.log"
rc=${PIPESTATUS[0]}
set -e

python3 "$ROOT/bin/report.py" "$OUT" "$SCENARIO" "$BASE" || true
echo
echo "Informe: $OUT/index.html"
echo "Grafana: http://127.0.0.1:3000/d/k6-load (túnel SSH: -L 3000:127.0.0.1:3000)"
exit "$rc"
