#!/usr/bin/env bash
# Configura InfluxDB + Grafana para k6 (idempotente).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
INFLUX_URL="${INFLUX_URL:-http://127.0.0.1:8086}"
GRAFANA_URL="${GRAFANA_URL:-http://127.0.0.1:3000}"
GRAFANA_USER="${GRAFANA_USER:-admin}"
GRAFANA_PASSWORD="${GRAFANA_PASSWORD:-admin}"
DATASOURCE_UID="k6-influx"

echo "== InfluxDB: base k6 =="
curl -sS --max-time 5 -XPOST "$INFLUX_URL/query" \
  --data-urlencode "q=CREATE DATABASE k6" >/dev/null || true
echo "ok"

echo "== Grafana: datasource $DATASOURCE_UID =="
datasource=$(cat <<JSON
{"name":"k6 InfluxDB","uid":"$DATASOURCE_UID","type":"influxdb","url":"$INFLUX_URL","access":"proxy","database":"k6","isDefault":true}
JSON
)
if curl -fsS --max-time 5 -u "$GRAFANA_USER:$GRAFANA_PASSWORD" \
  "$GRAFANA_URL/api/datasources/uid/$DATASOURCE_UID" >/dev/null 2>&1; then
  curl -sS --max-time 5 -u "$GRAFANA_USER:$GRAFANA_PASSWORD" \
    -XPUT "$GRAFANA_URL/api/datasources/uid/$DATASOURCE_UID" \
    -H 'Content-Type: application/json' -d "$datasource" >/dev/null
else
  curl -sS --max-time 5 -u "$GRAFANA_USER:$GRAFANA_PASSWORD" \
    -XPOST "$GRAFANA_URL/api/datasources" \
    -H 'Content-Type: application/json' -d "$datasource" >/dev/null
fi
echo "ok"

echo "== Grafana: dashboard k6 =="
payload="$(mktemp)"
trap 'rm -f "$payload"' EXIT
python3 - "$ROOT/grafana/k6-dashboard.json" >"$payload" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as fh:
    dashboard = json.load(fh)

print(json.dumps({"dashboard": dashboard, "overwrite": True, "folderId": 0}))
PY
curl -sS --max-time 10 -u "$GRAFANA_USER:$GRAFANA_PASSWORD" \
  -XPOST "$GRAFANA_URL/api/dashboards/db" \
  -H 'Content-Type: application/json' -d @"$payload" >/dev/null
echo "ok"

echo
echo "Grafana: $GRAFANA_URL/d/k6-load"
echo "Usuario: $GRAFANA_USER"
echo "Si tu contraseña no es la de por defecto:"
echo "  GRAFANA_PASSWORD=tu_clave bin/setup-grafana.sh"
