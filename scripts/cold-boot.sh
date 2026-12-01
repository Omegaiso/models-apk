#!/usr/bin/env bash
#
# Smoke test manual del arranque en frío del runtime Android.
#
# No es una prueba de CI: arranca el emulador real, tarda minutos y consume
# varios GB de RAM. Requiere KVM, SDK/AVD y scrcpy instalados.
#
# Uso:
#   bash scripts/cold-boot.sh
#   COLD_BOOT_TIMEOUT=600 bash scripts/cold-boot.sh
#   APKSTART_BIN=/ruta/al/apkstart bash scripts/cold-boot.sh
#
# El trap detiene el runtime incluso si el arranque o la comprobación fallan.
#
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." && pwd)

APKSTART_BIN=${APKSTART_BIN:-"$REPO_ROOT/target/debug/apkstart"}
COLD_BOOT_TIMEOUT=${COLD_BOOT_TIMEOUT:-300}
COLD_BOOT_STOP_TIMEOUT=${COLD_BOOT_STOP_TIMEOUT:-60}
STATUS_TIMEOUT=${COLD_BOOT_STATUS_TIMEOUT:-30}
RUNTIME_STARTED=0

# En CI se omite por defecto: el cold boot necesita KVM y arranca un guest real.
if [[ -n "${CI:-}" && "${APKSTART_ALLOW_COLD_BOOT_IN_CI:-0}" != "1" ]]; then
    echo "cold-boot: omitido en CI (define APKSTART_ALLOW_COLD_BOOT_IN_CI=1 para forzarlo)." >&2
    exit 0
fi

if ! [[ "$COLD_BOOT_TIMEOUT" =~ ^[1-9][0-9]*$ ]]; then
    echo "error: COLD_BOOT_TIMEOUT debe ser un entero positivo (segundos)." >&2
    exit 1
fi
if ! [[ "$COLD_BOOT_STOP_TIMEOUT" =~ ^[1-9][0-9]*$ ]]; then
    echo "error: COLD_BOOT_STOP_TIMEOUT debe ser un entero positivo (segundos)." >&2
    exit 1
fi
if ! [[ "$STATUS_TIMEOUT" =~ ^[1-9][0-9]*$ ]]; then
    echo "error: COLD_BOOT_STATUS_TIMEOUT debe ser un entero positivo (segundos)." >&2
    exit 1
fi
if ! command -v timeout >/dev/null 2>&1; then
    echo "error: falta 'timeout' (coreutils)." >&2
    exit 1
fi
if [[ ! -x "$APKSTART_BIN" ]]; then
    echo "error: no existe el binario ejecutable: $APKSTART_BIN" >&2
    echo "       compílalo con: cargo build -p apkstart-cli" >&2
    echo "       o define APKSTART_BIN=/ruta/al/apkstart" >&2
    exit 1
fi
if [[ ! -e /dev/kvm ]]; then
    echo "error: no existe /dev/kvm; el emulador no puede usar KVM." >&2
    echo "       habilita la virtualización en la BIOS y carga kvm_intel/kvm_amd." >&2
    exit 1
fi
if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
    echo "error: /dev/kvm no es legible y escribible por $(id -un)." >&2
    echo "       añade el usuario al grupo kvm y vuelve a iniciar sesión." >&2
    exit 1
fi

cleanup() {
    local status=$?
    trap - EXIT INT TERM
    if [[ "$RUNTIME_STARTED" -eq 1 ]]; then
        echo "cold-boot: deteniendo el runtime..." >&2
        if ! timeout "$COLD_BOOT_STOP_TIMEOUT" "$APKSTART_BIN" runtime stop >/dev/null 2>&1; then
            echo "aviso: no se pudo detener el runtime; revisa 'apkstart runtime status'." >&2
        fi
    fi
    exit "$status"
}
trap 'exit 130' INT TERM
trap cleanup EXIT

echo "cold-boot: /dev/kvm disponible; arrancando Android en frío (timeout ${COLD_BOOT_TIMEOUT}s)..."
RUNTIME_STARTED=1
APKSTART_COLD_BOOT=1 timeout "$COLD_BOOT_TIMEOUT" "$APKSTART_BIN" runtime start

echo "cold-boot: comprobando el estado del runtime..."
if ! status_output=$(timeout "$STATUS_TIMEOUT" "$APKSTART_BIN" runtime status 2>&1); then
    printf '%s\n' "$status_output" >&2
    echo "error: 'apkstart runtime status' falló." >&2
    exit 1
fi
printf '%s\n' "$status_output"

if ! grep -q 'boot_completed=true' <<<"$status_output"; then
    echo "error: el runtime no informa boot_completed=true tras el cold boot." >&2
    exit 1
fi

echo "cold-boot: OK"
