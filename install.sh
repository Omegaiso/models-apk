#!/usr/bin/env bash
# Instalador de una línea para models-apk.
#
# Uso desde el repo:
#   ./install.sh
#
# Uso remoto:
#   curl -fsSL https://raw.githubusercontent.com/Omegaiso/models-apk/main/install.sh | sh
#
# Compila en release si faltan los binarios y delega en packaging/install.sh,
# que pide sudo y registra binfmt, systemd/D-Bus, .desktop y la regla udev.
set -euo pipefail

REPO_URL="${APKSTART_REPO_URL:-https://github.com/Omegaiso/models-apk.git}"
TMP_DIR=""
cleanup() {
    if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
        rm -rf "$TMP_DIR"
    fi
}
trap cleanup EXIT

repo_root() {
    local dir="$1"
    if [ -f "$dir/Cargo.toml" ] && [ -d "$dir/crates/apkstart-cli" ]; then
        printf '%s\n' "$dir"
        return 0
    fi
    # Tarball portable del release: binarios ya compilados + packaging/.
    if [ -x "$dir/target/release/apkstart" ] && [ -d "$dir/packaging" ]; then
        printf '%s\n' "$dir"
        return 0
    fi
    return 1
}

# `curl | sh` ejecuta con $0=sh y cwd arbitrario. Si el usuario está dentro del
# repo se usa; si no, se clona una copia temporal.
CANDIDATE="$(pwd)"
if ! REPO="$(repo_root "$CANDIDATE")"; then
    if ! command -v git >/dev/null 2>&1; then
        echo "Falta git. Instala git o ejecuta el script desde el repo clonado." >&2
        exit 1
    fi
    TMP_DIR="$(mktemp -d)"
    echo "Descargando models-apk en $TMP_DIR…"
    git clone --depth 1 "$REPO_URL" "$TMP_DIR/models-apk"
    REPO="$(repo_root "$TMP_DIR/models-apk")"
fi

cd "$REPO"

if [ ! -x target/release/apkstart ] \
    || [ ! -x target/release/apkstartd ] \
    || [ ! -x target/release/apkstart-settings ]; then
    if ! command -v cargo >/dev/null 2>&1; then
        echo "Falta cargo/Rust. Instala Rust estable y vuelve a ejecutar." >&2
        exit 1
    fi
    echo "Compilando binarios release (sin LTO para no saturar RAM)…"
    # El perfil documentado usa thin LTO, pero en equipos con poca RAM el link
    # puede dispararse. Para la instalación local no hace falta LTO. Se puede
    # forzar el perfil completo con APKSTART_FULL_RELEASE=1.
    if [ "${APKSTART_FULL_RELEASE:-0}" = "1" ]; then
        CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-1}" cargo build --release --locked
    else
        CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-1}" \
            CARGO_PROFILE_RELEASE_LTO=false \
            CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
            cargo build --release --locked
    fi
fi

echo "Binarios listos. Lanzando el instalador del sistema…"
"$REPO/packaging/install.sh" "$@"
