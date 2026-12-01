#!/usr/bin/env bash
#
# Smoke test reproducible del daemon D-Bus de ApkStart.
#
# Arranca `apkstartd` en un bus de sesión privado (dbus-run-session), con una
# configuración temporal y herramientas externas apuntando a /bin/false. No
# necesita emulador, SDK, red, sesión gráfica ni systemd.
#
# Uso:
#   bash scripts/smoke-dbus.sh
#   APKSTARTD_BIN=/ruta/al/apkstartd bash scripts/smoke-dbus.sh
#
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." && pwd)

APKSTARTD_BIN=${APKSTARTD_BIN:-"$REPO_ROOT/target/debug/apkstartd"}

if ! command -v dbus-run-session >/dev/null 2>&1; then
    echo "error: falta 'dbus-run-session' (paquete dbus)." >&2
    exit 1
fi
if ! command -v busctl >/dev/null 2>&1; then
    echo "error: falta 'busctl' (paquete systemd)." >&2
    exit 1
fi
if [[ ! -x "$APKSTARTD_BIN" ]]; then
    echo "error: no existe el daemon ejecutable: $APKSTARTD_BIN" >&2
    echo "       compílalo con: cargo build -p apkstart-daemon" >&2
    echo "       o define APKSTARTD_BIN=/ruta/al/apkstartd" >&2
    exit 1
fi

SMOKE_DIR=$(mktemp -d "${TMPDIR:-/tmp}/apkstart-dbus-smoke.XXXXXX")
cleanup_outer() {
    local status=$?
    trap - EXIT
    rm -rf -- "$SMOKE_DIR"
    exit "$status"
}
trap cleanup_outer EXIT

mkdir -p "$SMOKE_DIR/data" "$SMOKE_DIR/state/sessions" "$SMOKE_DIR/shared"
APKSTART_CONFIG="$SMOKE_DIR/config.toml"

# Configuración mínima y aislada. /bin/false evita cualquier intento real de
# hablar con ADB, el emulador o scrcpy.
cat >"$APKSTART_CONFIG" <<EOF
data_dir = "$SMOKE_DIR/data"
state_dir = "$SMOKE_DIR/state"
shared_dir = "$SMOKE_DIR/shared"
adb_path = "/bin/false"
emulator_path = "/bin/false"
scrcpy_path = "/bin/false"
notifications_enabled = false
EOF

# Evita que D-Bus active el servicio instalado del usuario en vez del binario
# temporal que arrancamos abajo.
mkdir -p "$SMOKE_DIR/xdg-data/dbus-1/services"
export XDG_DATA_HOME="$SMOKE_DIR/xdg-data"
export XDG_DATA_DIRS="$SMOKE_DIR/xdg-data"
export APKSTART_CONFIG APKSTARTD_BIN SMOKE_DIR

dbus-run-session -- bash -c '
set -euo pipefail

: "${SMOKE_DIR:?}"
: "${APKSTART_CONFIG:?}"
: "${APKSTARTD_BIN:?}"

log="$SMOKE_DIR/apkstartd.log"
DAEMON_PID=""

cleanup() {
    local status=$?
    trap - EXIT
    if [[ -n "$DAEMON_PID" ]] && kill -0 "$DAEMON_PID" 2>/dev/null; then
        kill -TERM "$DAEMON_PID" 2>/dev/null || true
        for _ in $(seq 1 20); do
            kill -0 "$DAEMON_PID" 2>/dev/null || break
            sleep 0.1
        done
        if kill -0 "$DAEMON_PID" 2>/dev/null; then
            kill -KILL "$DAEMON_PID" 2>/dev/null || true
        fi
        wait "$DAEMON_PID" 2>/dev/null || true
    fi
    exit "$status"
}
trap cleanup EXIT

# Ignora cualquier APKSTART_* del usuario que pudiera alterar la config temporal.
unset APKSTART_SCRCPY APKSTART_SCRCPY_SERVER APKSTART_SHARED_DIR APKSTART_SHARED \
    APKSTART_SDK_ROOT APKSTART_AVD APKSTART_PORT APKSTART_ADB_PORT APKSTART_RAM_MB \
    APKSTART_CORES APKSTART_GPU APKSTART_CAMERA_BACK APKSTART_CAMERA_FRONT \
    APKSTART_HOST_AUDIO APKSTART_GAMEPAD APKSTART_NOTIFICATIONS \
    APKSTART_USB_PASSTHROUGH APKSTART_ALLOW_TCG APKSTART_COLD_BOOT

call() {
    busctl --user call \
        org.apkstart.Manager1 \
        /org/apkstart/Manager1 \
        org.apkstart.Manager1 \
        "$@"
}

fail() {
    echo "error: $*" >&2
    if [[ -f "$log" ]]; then
        echo "--- $log ---" >&2
        tail -n 50 "$log" >&2 || true
    fi
    exit 1
}

"$APKSTARTD_BIN" >"$log" 2>&1 &
DAEMON_PID=$!

ready=0
for _ in $(seq 1 100); do
    if ! kill -0 "$DAEMON_PID" 2>/dev/null; then
        fail "apkstartd terminó antes de registrar org.apkstart.Manager1"
    fi
    if call GetVersion >/dev/null 2>&1; then
        ready=1
        break
    fi
    sleep 0.1
done
[[ "$ready" -eq 1 ]] || fail "GetVersion no respondió en 10 s"

version_raw=$(call GetVersion)
version=${version_raw#s }
version=${version#\"}
version=${version%\"}
[[ -n "$version" ]] || fail "GetVersion devolvió una cadena vacía"
printf "smoke-dbus: GetVersion = %s\n" "$version"

runtime=$(call GetRuntimeStatus)
[[ "$runtime" == *"state"* ]] || fail "GetRuntimeStatus no contiene \"state\": $runtime"
[[ "$runtime" == *"boot_completed"* ]] || fail "GetRuntimeStatus no contiene \"boot_completed\": $runtime"
printf "smoke-dbus: GetRuntimeStatus OK\n"

apps=$(call ListApps)
[[ "$apps" == *"["* ]] || fail "ListApps no devolvió un array JSON: $apps"
printf "smoke-dbus: ListApps OK\n"

shared=$(call GetSharedStatus)
[[ "$shared" == *"enabled"* ]] || fail "GetSharedStatus no contiene \"enabled\": $shared"
[[ "$shared" == *"host_dir"* ]] || fail "GetSharedStatus no contiene \"host_dir\": $shared"
printf "smoke-dbus: GetSharedStatus OK\n"

kill -TERM "$DAEMON_PID"
for _ in $(seq 1 50); do
    kill -0 "$DAEMON_PID" 2>/dev/null || break
    sleep 0.1
done
if kill -0 "$DAEMON_PID" 2>/dev/null; then
    kill -KILL "$DAEMON_PID" 2>/dev/null || true
    wait "$DAEMON_PID" 2>/dev/null || true
    DAEMON_PID=""
    fail "apkstartd siguió vivo tras SIGTERM"
fi
wait "$DAEMON_PID" 2>/dev/null || true
DAEMON_PID=""

printf "smoke-dbus: OK\n"
'
