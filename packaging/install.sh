#!/usr/bin/env bash
# Instalación local/system-wide de models-apk.
# El paso de binfmt se ejecuta automáticamente; no debe pedirse al usuario.
#
# Uso:
#   cargo build --release --locked
#   sudo packaging/install.sh
#   PREFIX=/usr sudo packaging/install.sh
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
PREFIX="${PREFIX:-/usr/local}"
APKSTART_BIN="${APKSTART_BIN:-$REPO_ROOT/target/release/apkstart}"
APKSTARTD_BIN="${APKSTARTD_BIN:-$REPO_ROOT/target/release/apkstartd}"
APKSTART_SETTINGS_BIN="${APKSTART_SETTINGS_BIN:-$REPO_ROOT/target/release/apkstart-settings}"

if [ "$(id -u)" -ne 0 ]; then
    echo "Se necesitan permisos de root para instalar y registrar binfmt_misc." >&2
    exec sudo -- "$0" "$@"
fi

if [ ! -x "$APKSTART_BIN" ] || [ ! -x "$APKSTARTD_BIN" ] || [ ! -x "$APKSTART_SETTINGS_BIN" ]; then
    echo "No se encontraron los binarios:" >&2
    echo "  $APKSTART_BIN" >&2
    echo "  $APKSTARTD_BIN" >&2
    echo "  $APKSTART_SETTINGS_BIN" >&2
    echo "Compila primero: cargo build --release --locked" >&2
    exit 1
fi

install -Dm755 "$APKSTART_BIN" "$PREFIX/bin/apkstart"
install -Dm755 "$APKSTARTD_BIN" "$PREFIX/bin/apkstartd"
install -Dm755 "$APKSTART_SETTINGS_BIN" "$PREFIX/bin/apkstart-settings"
install -Dm644 "$REPO_ROOT/LICENSE" "$PREFIX/share/licenses/models-apk/LICENSE"
install -Dm755 "$SCRIPT_DIR/binfmt/install.sh" "$PREFIX/lib/models-apk/binfmt/install.sh"
install -Dm644 "$SCRIPT_DIR/binfmt/models-apk.conf" "$PREFIX/lib/models-apk/binfmt/models-apk.conf"
install -Dm755 "$SCRIPT_DIR/binfmt/uninstall.sh" "$PREFIX/lib/models-apk/binfmt/uninstall.sh"
install -Dm755 "$SCRIPT_DIR/uninstall.sh" "$PREFIX/lib/models-apk/uninstall.sh"

tmp_desktop="$(mktemp)"
tmp_settings="$(mktemp)"
tmp_service="$(mktemp)"
trap 'rm -f "$tmp_desktop" "$tmp_settings" "$tmp_service"' EXIT
sed "s|@APKSTART_BIN@|$PREFIX/bin/apkstart|g" \
    "$SCRIPT_DIR/desktop/io.github.apkstart.install.desktop.in" > "$tmp_desktop"
install -Dm644 "$tmp_desktop" "$PREFIX/share/applications/io.github.apkstart.install.desktop"

sed "s|@APKSTART_SETTINGS@|$PREFIX/bin/apkstart-settings|g" \
    "$SCRIPT_DIR/desktop/apkstart-settings.desktop.in" > "$tmp_settings"
install -Dm644 "$tmp_settings" "$PREFIX/share/applications/io.github.apkstart.Settings.desktop"

for size in 32 48 64 128 256; do
    install -Dm644 "$SCRIPT_DIR/icons/hicolor/${size}x${size}/apps/io.github.apkstart.png" \
        "$PREFIX/share/icons/hicolor/${size}x${size}/apps/io.github.apkstart.png"
done
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi

sed "s|@APKSTARTD@|$PREFIX/bin/apkstartd|g" \
    "$SCRIPT_DIR/systemd/apkstartd.service.in" > "$tmp_service"
install -Dm644 "$tmp_service" "$PREFIX/lib/systemd/user/apkstartd.service"

install -Dm644 "$SCRIPT_DIR/dbus/org.apkstart.Manager1.service.in" \
    "$PREFIX/share/dbus-1/services/org.apkstart.Manager1.service"

# USB host: uaccess permite al usuario de la sesión reclamar el dispositivo
# para `emulator -usb-passthrough` sin ejecutar el emulador como root.
install -Dm644 "$SCRIPT_DIR/udev/99-apkstart-usb.rules" \
    /etc/udev/rules.d/99-apkstart-usb.rules
if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules >/dev/null 2>&1 || true
    udevadm trigger --subsystem-match=usb >/dev/null 2>&1 || true
fi

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi

# Obligatorio: registra ./app.apk automáticamente en la instalación.
"$PREFIX/lib/models-apk/binfmt/install.sh" "$PREFIX/bin/apkstart"

echo
echo "models-apk instalado en $PREFIX."
echo "Binfmt para ./app.apk registrado automáticamente."
echo "Regla udev de USB host instalada (uaccess)."
echo "Cada usuario puede ejecutar una vez: apkstart setup"
echo "  (handler MIME por usuario, timer de sincronización y cachés)."
