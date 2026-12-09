#!/usr/bin/env bash
# Construye un paquete .deb de models-apk a partir de binarios ya compilados.
#
# Uso:
#   packaging/debian/build-deb.sh [ruta-target-release] [salida]
#
# Ejemplos:
#   cargo build --release --locked
#   packaging/debian/build-deb.sh
#   packaging/debian/build-deb.sh target/release dist
#   VERSION=0.2.0 packaging/debian/build-deb.sh target/release dist
#
# No requiere root: dpkg-deb se encarga de fijar root:root en el paquete.
# No ejecuta postinst/prerm, solo los empaqueta.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd)"

TARGET_DIR="${1:-$REPO_ROOT/target/release}"
OUTPUT_DIR="${2:-$REPO_ROOT/dist}"

die() {
    echo "error: $*" >&2
    exit 1
}

detect_version() {
    # Lee version de [workspace.package] sin invocar cargo metadata.
    awk '
        /^\[workspace\.package\][[:space:]]*$/ { in_section = 1; next }
        /^\[/ { in_section = 0 }
        in_section && /^[[:space:]]*version[[:space:]]*=/ {
            line = $0
            sub(/^[^=]*=[[:space:]]*"/, "", line)
            sub(/".*$/, "", line)
            print line
            exit
        }
    ' "$REPO_ROOT/Cargo.toml"
}

detect_arch() {
    if command -v dpkg >/dev/null 2>&1; then
        dpkg --print-architecture
        return
    fi
    case "$(uname -m)" in
        x86_64) echo amd64 ;;
        aarch64|arm64) echo arm64 ;;
        armv7l) echo armhf ;;
        *) uname -m ;;
    esac
}

VERSION="${VERSION:-$(detect_version)}"
[ -n "$VERSION" ] || die "no se pudo detectar la version en $REPO_ROOT/Cargo.toml (usa VERSION=...)"

DEB_ARCH="${DEB_ARCH:-$(detect_arch)}"
[ -n "$DEB_ARCH" ] || die "no se pudo detectar la arquitectura (usa DEB_ARCH=amd64)"

command -v dpkg-deb >/dev/null 2>&1 || die "dpkg-deb no esta instalado (paquete dpkg-dev)"

[ -d "$TARGET_DIR" ] || die "no existe el directorio de binarios: $TARGET_DIR"
for bin in apkstart apkstartd apkstart-settings; do
    [ -x "$TARGET_DIR/$bin" ] || die "falta el binario ejecutable $TARGET_DIR/$bin (compila con cargo build --release --locked)"
done
[ -f "$REPO_ROOT/LICENSE" ] || die "falta $REPO_ROOT/LICENSE"

mkdir -p "$OUTPUT_DIR"
OUTPUT_DIR="$(cd -- "$OUTPUT_DIR" && pwd)"

STAGING="$(mktemp -d "${TMPDIR:-/tmp}/models-apk-deb.XXXXXX")"
trap 'rm -rf "$STAGING"' EXIT

PKG_ROOT="$STAGING/models-apk_${VERSION}_${DEB_ARCH}"
mkdir -p "$PKG_ROOT/DEBIAN"

# Binarios y licencia.
install -Dm755 "$TARGET_DIR/apkstart" "$PKG_ROOT/usr/bin/apkstart"
install -Dm755 "$TARGET_DIR/apkstartd" "$PKG_ROOT/usr/bin/apkstartd"
install -Dm755 "$TARGET_DIR/apkstart-settings" "$PKG_ROOT/usr/bin/apkstart-settings"
install -Dm644 "$REPO_ROOT/LICENSE" "$PKG_ROOT/usr/share/licenses/models-apk/LICENSE"
install -Dm644 "$REPO_ROOT/LICENSE" "$PKG_ROOT/usr/share/doc/models-apk/copyright"

# Integracion de escritorio (rutas absolutas a /usr/bin).
sed 's|@APKSTART_BIN@|/usr/bin/apkstart|g' \
    "$REPO_ROOT/packaging/desktop/io.github.apkstart.install.desktop.in" \
    > "$STAGING/io.github.apkstart.install.desktop"
install -Dm644 "$STAGING/io.github.apkstart.install.desktop" \
    "$PKG_ROOT/usr/share/applications/io.github.apkstart.install.desktop"

sed 's|@APKSTART_SETTINGS@|/usr/bin/apkstart-settings|g' \
    "$REPO_ROOT/packaging/desktop/apkstart-settings.desktop.in" \
    > "$STAGING/io.github.apkstart.Settings.desktop"
install -Dm644 "$STAGING/io.github.apkstart.Settings.desktop" \
    "$PKG_ROOT/usr/share/applications/io.github.apkstart.Settings.desktop"

for size in 32 48 64 128 256; do
    install -Dm644 "$REPO_ROOT/packaging/icons/hicolor/${size}x${size}/apps/io.github.apkstart.png" \
        "$PKG_ROOT/usr/share/icons/hicolor/${size}x${size}/apps/io.github.apkstart.png"
done

# Servicio de usuario y activacion D-Bus.
sed 's|@APKSTARTD@|/usr/bin/apkstartd|g' \
    "$REPO_ROOT/packaging/systemd/apkstartd.service.in" \
    > "$STAGING/apkstartd.service"
install -Dm644 "$STAGING/apkstartd.service" \
    "$PKG_ROOT/usr/lib/systemd/user/apkstartd.service"

install -Dm644 "$REPO_ROOT/packaging/dbus/org.apkstart.Manager1.service.in" \
    "$PKG_ROOT/usr/share/dbus-1/services/org.apkstart.Manager1.service"

# USB host: la copia activa va en /etc y el original queda en /usr/lib.
install -Dm644 "$REPO_ROOT/packaging/udev/99-apkstart-usb.rules" \
    "$PKG_ROOT/etc/udev/rules.d/99-apkstart-usb.rules"
install -Dm644 "$REPO_ROOT/packaging/udev/99-apkstart-usb.rules" \
    "$PKG_ROOT/usr/lib/models-apk/udev/99-apkstart-usb.rules"

# Binfmt: ejecutar .apk como binarios. postinst lo registra.
install -Dm755 "$REPO_ROOT/packaging/binfmt/install.sh" \
    "$PKG_ROOT/usr/lib/models-apk/binfmt/install.sh"
install -Dm644 "$REPO_ROOT/packaging/binfmt/models-apk.conf" \
    "$PKG_ROOT/usr/lib/models-apk/binfmt/models-apk.conf"
install -Dm755 "$REPO_ROOT/packaging/binfmt/uninstall.sh" \
    "$PKG_ROOT/usr/lib/models-apk/binfmt/uninstall.sh"

installed_size="$(du -sk "$PKG_ROOT" | cut -f1)"

cat > "$PKG_ROOT/DEBIAN/control" <<EOF
Package: models-apk
Version: $VERSION
Section: utils
Priority: optional
Architecture: $DEB_ARCH
Maintainer: Omegaiso <Omegaiso@users.noreply.github.com>
Installed-Size: $installed_size
Depends: libc6, libgtk-4-1 (>= 4.10), libadwaita-1-0 (>= 1.4)
Recommends: adb, scrcpy
Homepage: https://github.com/Omegaiso/models-apk
Description: aplicaciones Android como aplicaciones nativas de Linux
 models-apk ejecuta Android 14 (API 34) en un emulador headless con KVM
 y abre cada app en su propia ventana Wayland. Tambien registra las apps
 instaladas en el menu del escritorio, instala APK con doble clic y
 sincroniza las apps cada 15 s.
 .
 Instala los binarios apkstart, apkstartd y apkstart-settings, el servicio
 de usuario apkstartd, la activacion D-Bus, la regla udev de USB host y el
 handler binfmt para ejecutar archivos .apk.
 .
 El Android SDK, el emulador y scrcpy no se incluyen: se instalan aparte.
EOF

cat > "$PKG_ROOT/DEBIAN/conffiles" <<'EOF'
/etc/udev/rules.d/99-apkstart-usb.rules
EOF

cat > "$PKG_ROOT/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e

# dpkg puede ejecutarse sin sesion de usuario: daemon-reload no debe fallar.
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload >/dev/null 2>&1 || true
fi

# Registro obligatorio del handler ./app.apk. Un fallo aqui no debe dejar
# el paquete a medio configurar; se avisa para que el usuario lo revise.
if [ -x /usr/lib/models-apk/binfmt/install.sh ]; then
    if ! /usr/lib/models-apk/binfmt/install.sh /usr/bin/apkstart >/dev/null 2>&1; then
        echo "models-apk: aviso: no se pudo registrar binfmt_misc; revisa systemd-binfmt.service" >&2
    fi
fi

if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules >/dev/null 2>&1 || true
    udevadm trigger --subsystem-match=usb >/dev/null 2>&1 || true
fi

exit 0
EOF

cat > "$PKG_ROOT/DEBIAN/prerm" <<'EOF'
#!/bin/sh
set -e

case "${1:-}" in
    remove|purge)
        if [ -x /usr/lib/models-apk/binfmt/uninstall.sh ]; then
            /usr/lib/models-apk/binfmt/uninstall.sh >/dev/null 2>&1 || true
        fi
        ;;
esac

if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload >/dev/null 2>&1 || true
fi

exit 0
EOF

chmod 0755 "$PKG_ROOT/DEBIAN/postinst" "$PKG_ROOT/DEBIAN/prerm"
chmod 0644 "$PKG_ROOT/DEBIAN/control" "$PKG_ROOT/DEBIAN/conffiles"

DEB_FILE="$OUTPUT_DIR/models-apk_${VERSION}_${DEB_ARCH}.deb"
rm -f "$DEB_FILE"
dpkg-deb --build --root-owner-group "$PKG_ROOT" "$DEB_FILE"

echo "Paquete generado: $DEB_FILE"
