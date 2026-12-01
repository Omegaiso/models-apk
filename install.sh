#!/usr/bin/env bash
# Instalador de models-apk.
#
# Uso desde el repo o un tarball portable:
#   ./install.sh
#
# Uso remoto:
#   curl -fsSL https://raw.githubusercontent.com/Omegaiso/models-apk/main/install.sh | sh
#
# Si no está dentro de un repo/tarball, intenta instalar el tarball compilado
# del último release. Si no hay release utilizable, clona y compila desde main.
set -euo pipefail

REPO_URL="${APKSTART_REPO_URL:-https://github.com/Omegaiso/models-apk.git}"
RELEASES_API="${APKSTART_RELEASES_API:-https://api.github.com/repos/Omegaiso/models-apk/releases?per_page=20}"
TMP_DIR=""
RELEASE_ATTEMPTED=0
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

release_urls() {
    python3 -c '
import json, sys
try:
    releases = json.load(sys.stdin)
except Exception:
    sys.exit(1)
for release in releases:
    if release.get("draft"):
        continue
    assets = release.get("assets", [])
    tar = next((a for a in assets if a.get("name", "").startswith("models-apk-") and a["name"].endswith("-x86_64-linux.tar.gz")), None)
    if not tar:
        continue
    sums = next((a for a in assets if a.get("name") == "SHA256SUMS"), None)
    print(tar["browser_download_url"])
    print(tar["name"])
    print(sums["browser_download_url"] if sums else "")
    break
'
}

try_release() {
    command -v curl >/dev/null 2>&1 || return 1
    command -v python3 >/dev/null 2>&1 || return 1
    command -v tar >/dev/null 2>&1 || return 1
    command -v sha256sum >/dev/null 2>&1 || return 1

    local json urls url name sums
    json="$(curl -fsSL --max-time 15 -H 'Accept: application/vnd.github+json' \
        -H "User-Agent: models-apk-installer" "$RELEASES_API")" || return 1
    mapfile -t urls < <(printf '%s' "$json" | release_urls) || return 1
    [ "${#urls[@]}" -ge 2 ] || return 1
    url="${urls[0]}"
    name="${urls[1]}"
    sums="${urls[2]:-}"
    [ -n "$url" ] && [ -n "$name" ] || return 1

    TMP_DIR="$(mktemp -d)"
    curl -fsSL --retry 2 --max-time 120 -o "$TMP_DIR/$name" "$url" || {
        RELEASE_ATTEMPTED=1
        return 1
    }
    if [ -n "$sums" ]; then
        curl -fsSL --retry 2 --max-time 30 -o "$TMP_DIR/SHA256SUMS" "$sums" || return 1
        (cd "$TMP_DIR" && sha256sum -c --ignore-missing SHA256SUMS) || {
            echo "La suma SHA-256 del tarball no coincide." >&2
            RELEASE_ATTEMPTED=1
            return 1
        }
    fi
    tar -C "$TMP_DIR" -xzf "$TMP_DIR/$name" || {
        RELEASE_ATTEMPTED=1
        return 1
    }
    local extracted
    extracted="$(find "$TMP_DIR" -maxdepth 1 -type d -name 'models-apk-*' | head -n1)"
    if [ -z "$extracted" ] || [ ! -x "$extracted/install.sh" ]; then
        return 1
    fi

    echo "Instalando el release compilado $name…"
    RELEASE_ATTEMPTED=1
    (cd "$extracted" && ./install.sh "$@")
}

# `curl | sh` ejecuta con $0=sh y cwd arbitrario. Si el usuario está dentro del
# repo o de un tarball portable se usa directamente.
CANDIDATE="$(pwd)"
if ! REPO="$(repo_root "$CANDIDATE")"; then
    if try_release "$@"; then
        exit 0
    fi
    if [ "$RELEASE_ATTEMPTED" -eq 1 ]; then
        echo "No se pudo instalar el release; revisa el error anterior." >&2
        exit 1
    fi

    if ! command -v git >/dev/null 2>&1; then
        echo "Falta git. Instala git o ejecuta el script desde el repo clonado." >&2
        exit 1
    fi
    TMP_DIR="$(mktemp -d)"
    echo "No hay release utilizable; descargando el código en $TMP_DIR…"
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
