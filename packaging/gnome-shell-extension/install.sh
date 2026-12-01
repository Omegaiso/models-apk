#!/usr/bin/env bash
# Instala la extensión de GNOME Shell de ApkStart para el usuario actual.
# No necesita root.
#
# Uso:
#   bash packaging/gnome-shell-extension/install.sh
set -euo pipefail

UUID="apkstart@omegai.github.io"
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
TARGET="$DATA_HOME/gnome-shell/extensions/$UUID"

if [ "$(id -u)" -eq 0 ]; then
    echo "No ejecutes este script con sudo/root: la extensión es por usuario." >&2
    echo "Ejecútalo como el usuario de la sesión gráfica." >&2
    exit 1
fi

for file in metadata.json extension.js; do
    if [ ! -f "$SCRIPT_DIR/$file" ]; then
        echo "Falta $SCRIPT_DIR/$file" >&2
        exit 1
    fi
done

install -Dm644 "$SCRIPT_DIR/metadata.json" "$TARGET/metadata.json"
install -Dm644 "$SCRIPT_DIR/extension.js" "$TARGET/extension.js"

echo "Extensión instalada en:"
echo "  $TARGET"
echo

if command -v gnome-shell >/dev/null 2>&1; then
    echo "GNOME Shell detectado: $(gnome-shell --version 2>/dev/null || echo 'versión desconocida')"
    echo
fi

cat <<EOF
Actívala con:

  gnome-extensions enable $UUID

La primera vez GNOME Shell puede no ver la extensión recién copiada. En ese
caso reinicia el Shell y repite el comando:

  - Wayland: cierra sesión y vuelve a entrar.
  - X11: pulsa Alt+F2, escribe "r" y pulsa Enter.

Comprueba el estado con:

  gnome-extensions info $UUID

Sin el comando gnome-extensions, actívala en la aplicación "Extensiones" de
GNOME.
EOF
