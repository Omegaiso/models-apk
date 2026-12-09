#!/usr/bin/env bash
# Desinstala la integración de sistema de models-apk.
#
# Uso:
#   sudo packaging/uninstall.sh            # binarios, systemd/D-Bus, udev y binfmt
#   sudo packaging/uninstall.sh --purge    # además datos/config del usuario
#
# No borra ~/ApkStartShared: son archivos del usuario. Tampoco desinstala el
# SDK de Android, el AVD, el emulador ni scrcpy.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-/usr/local}"
PURGE=0
case "${1:-}" in
    --purge) PURGE=1 ;;
    "") ;;
    *)
        echo "uso: $0 [--purge]" >&2
        exit 2
        ;;
esac

if [ "$(id -u)" -ne 0 ]; then
    echo "Se necesitan permisos de root para desinstalar archivos del sistema." >&2
    exec sudo -- "$0" "$@"
fi

USER_NAME="${SUDO_USER:-}"
if [ "$USER_NAME" = "root" ]; then
    USER_NAME=""
fi

user_run() {
    [ -n "$USER_NAME" ] || return 0
    local uid
    uid="$(id -u "$USER_NAME" 2>/dev/null)" || return 0
    if command -v runuser >/dev/null 2>&1; then
        runuser -u "$USER_NAME" -- env \
            XDG_RUNTIME_DIR="/run/user/$uid" \
            DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus" \
            "$@"
    fi
}

user_systemctl() {
    user_run systemctl --user "$@" >/dev/null 2>&1 || true
}

# Detén el runtime y el daemon del usuario antes de quitar binarios.
if [ -n "$USER_NAME" ] && [ -x "$PREFIX/bin/apkstart" ]; then
    user_run "$PREFIX/bin/apkstart" runtime stop >/dev/null 2>&1 || true
fi
user_systemctl disable --now apkstartd.service

# binfmt_misc: usa el desinstalador instalado o limpia las rutas conocidas.
if [ -x "$PREFIX/lib/models-apk/binfmt/uninstall.sh" ]; then
    "$PREFIX/lib/models-apk/binfmt/uninstall.sh" >/dev/null 2>&1 || true
else
    rm -f /etc/binfmt.d/models-apk.conf /usr/local/bin/apkstart-run
    if command -v systemctl >/dev/null 2>&1; then
        systemctl restart systemd-binfmt.service >/dev/null 2>&1 || true
    fi
fi

rm -f "$PREFIX/bin/apkstart" \
      "$PREFIX/bin/apkstartd" \
      "$PREFIX/bin/apkstart-settings"
rm -rf "$PREFIX/share/licenses/models-apk" \
       "$PREFIX/lib/models-apk"
rm -f "$PREFIX/share/applications/io.github.apkstart.install.desktop" \
      "$PREFIX/share/applications/io.github.apkstart.Settings.desktop" \
      "$PREFIX/lib/systemd/user/apkstartd.service" \
      "$PREFIX/share/dbus-1/services/org.apkstart.Manager1.service"
find "$PREFIX/share/icons/hicolor" -type f -path '*/apps/io.github.apkstart.png' -delete 2>/dev/null || true

rm -f /etc/udev/rules.d/99-apkstart-usb.rules
if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi

# Integración por usuario creada por `apkstart setup`.
if [ -n "$USER_NAME" ]; then
    HOME_DIR="$(getent passwd "$USER_NAME" | cut -d: -f6)"
    if [ -n "$HOME_DIR" ] && [ -d "$HOME_DIR" ]; then
        rm -f "$HOME_DIR/.config/systemd/user/apkstartd.service" \
              "$HOME_DIR/.local/share/dbus-1/services/org.apkstart.Manager1.service"
        find "$HOME_DIR/.local/share/applications" -maxdepth 1 -type f \
            -name 'io.github.apkstart.*.desktop' -delete 2>/dev/null || true
        find "$HOME_DIR/.local/share/icons/hicolor" -type f \
            \( -path '*/apps/io.github.apkstart.png' -o -path '*/apps/io.github.apkstart.*.png' \) \
            -delete 2>/dev/null || true
        user_run xdg-mime default '' application/vnd.android.package-archive >/dev/null 2>&1 || true
        user_systemctl daemon-reload
        if [ "$PURGE" -eq 1 ]; then
            rm -rf "$HOME_DIR/.local/share/apkstart" \
                   "$HOME_DIR/.local/state/apkstart" \
                   "$HOME_DIR/.config/apkstart"
        fi
    fi
fi

echo "models-apk desinstalado de $PREFIX."
if [ "$PURGE" -eq 0 ] && [ -n "$USER_NAME" ]; then
    echo "Los datos y la configuración del usuario se conservan."
    echo "Para borrarlos: sudo packaging/uninstall.sh --purge"
fi
echo "La carpeta ~/ApkStartShared y el SDK/AVD/emulador/scrcpy no se han tocado."
