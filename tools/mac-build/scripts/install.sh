#!/bin/sh
set -eu

DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
BIN="$HOME/.local/bin/macbuild"

mkdir -p "$HOME/.local/bin"
chmod +x "$DIR/devlink" "$DIR/macbuild" "$DIR/macbuild-remote" "$DIR/install-mac.sh"
if ! command -v devlink >/dev/null 2>&1; then
  install -m755 "$DIR/devlink" "$HOME/.local/bin/devlink"
  export PATH="$HOME/.local/bin:$PATH"
  echo "devlink instalado: $HOME/.local/bin/devlink"
fi
ln -sf "$DIR/macbuild" "$BIN"
echo "macbuild instalado: $BIN"

if "$BIN" ping >/dev/null 2>&1; then
  echo "worker de la Mac ya activo"
else
  "$BIN" install --concurrency 1
fi
