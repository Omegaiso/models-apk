#!/usr/bin/env bash
# Prepara el entorno e2e de wed-turpial-ventas en la Mac (sin tocar el repo original).
# El proyecto se sincroniza en ./src desde el PC.
set -euo pipefail

export PATH="/opt/homebrew/bin:/Users/smartautomata/.local/bin:$PATH"
export NEXT_TELEMETRY_DISABLED=1

ROOT="$(cd "$(dirname "$0")" && pwd)"
SRC="$ROOT/src"

if [ ! -d "$SRC/frontend" ]; then
  echo "Falta $SRC/frontend." >&2
  echo "Sincroniza primero el proyecto desde el PC (ver README de este target)." >&2
  exit 1
fi

echo "== frontend: dependencias y build =="
cd "$SRC/frontend"
if [ -f package-lock.json ]; then
  npm ci --no-audit --no-fund
else
  npm install --no-audit --no-fund
fi
npm run build

echo "== e2e: dependencias y preparación =="
cd "$SRC/test/e2e"
if [ -f package-lock.json ]; then
  npm ci --no-audit --no-fund
else
  npm install --no-audit --no-fund
fi
node preparar.mjs

echo "Build e2e listo en $SRC"
