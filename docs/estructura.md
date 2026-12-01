# Estructura del repositorio

## 1. Árbol

```text
models-apk/
├── Cargo.toml                 # workspace, edición 2024, deps y perfil release
├── Cargo.lock
├── LICENSE                    # MIT
├── README.md                  # presentación y guía rápida
├── AGENTS.md                  # contexto operativo para agentes/desarrollo
├── crates/
│   ├── apkstart-core/         # Config, Db, modelos, .desktop, iconos, errores
│   ├── apkstart-apk/          # parser APK (apk-info)
│   ├── apkstart-engine/       # emulador, ADB y sesiones scrcpy
│   ├── apkstart-app/          # install/registro/sync compartido
│   ├── apkstart-daemon/       # apkstartd + Manager + D-Bus
│   ├── apkstart-cli/          # binario apkstart + cliente D-Bus
│   └── apkstart-settings/     # UI GTK4/libadwaita
├── docs/
│   ├── README.md              # índice técnico
│   ├── arquitectura.md
│   ├── estructura.md
│   ├── dependencias.md
│   ├── instalacion.md
│   ├── bugs.md
│   ├── actualizaciones.md
│   ├── desarrollo.md
│   ├── images/                # capturas usadas en el README
│   ├── design/settings-ui/    # laboratorio HTML de las 3 variantes
│   ├── plan-inicial/          # plan técnico original
│   └── bitacora/bitacora.md   # historial append-only
└── packaging/
    ├── install.sh             # instalación local/system-wide + binfmt
    ├── README.md              # reglas para paquetes de distro
    ├── binfmt/                # registro de ./app.apk
    ├── dbus/                  # activación D-Bus de sesión
    ├── desktop/               # .desktop del handler y de ajustes
    └── systemd/               # apkstartd.service (usuario)
```

## 2. Archivos clave por crate

### `apkstart-core`

| Archivo | Contenido |
|---|---|
| `src/config.rs` | `Config`, defaults, TOML, variables `APKSTART_*`, rutas XDG, expansión de `~`, `PATH` de herramientas. |
| `src/db.rs` | Apertura SQLite, WAL, migraciones `user_version`, CRUD de apps/ventanas/settings. |
| `src/model.rs` | `App`, `RuntimeState`, `RuntimeStatus`, `WindowState`, `sync`/`launch` timestamps. |
| `src/desktop.rs` | Generación de `.desktop`, categorías freedesktop, iconos hicolor y fallback PNG. |
| `src/error.rs` | `Error` de core con `thiserror`. |

### `apkstart-apk`

- `src/lib.rs`: `read_apk`, `read_icon`, `read_resource`; clasificación de
  categorías y extracción de metadata con `apk-info`.
- `examples/inspect.rs`, `examples/icon.rs` y `examples/dump.rs`: utilidades de
  inspección manual de metadata, iconos y recursos AXML.

### `apkstart-engine`

| Archivo | Contenido |
|---|---|
| `src/emulator.rs` | `AndroidEmulator`: `checks`, `start`, `stop`, `status`, `ensure_running`, `is_online`; flags de QEMU, quickboot y cold boot. |
| `src/adb.rs` | Cliente ADB con timeout, serial propio, `install`, `shell`, `shell_command`, `push`, `pull`, `mkdirs`, `remove_file` y `shell_quote`. |
| `src/scrcpy.rs` | `ScrcpyOptions`, `ScrcpySession`: spawn, adopción por PID, logs, `wait`, `kill`; argumentos de display y `SDL_APP_ID`. |
| `src/display.rs` | Descubre `DISPLAY`/`WAYLAND_DISPLAY` si el daemon arrancó sin el entorno gráfico. |
| `src/shared.rs` | Carpeta compartida: manifiestos host/guest, firmas tamaño+mtime, push/pull, conflictos y borrados. |
| `src/notifications.rs` | Parser puro de `dumpsys notification --noredact`; lo comparten daemon y CLI. |
| `src/usb.rs` | Lista `/sys/bus/usb/devices` y construye `-usb-passthrough`. |
| `src/window.rs` | Centra y enfoca la ventana scrcpy en el monitor activo: KWin, Hyprland, Sway y X11; GNOME Wayland no-op. |
| `src/error.rs` | Errores del motor. |

### `apkstart-app`

- `src/lib.rs`: `install_apk`, `register_app_from_apk`, `sync_apps`,
  `SyncReport`, locks de install/sync. Es la lógica compartida por CLI y daemon.

### `apkstart-daemon`

| Archivo | Contenido |
|---|---|
| `src/main.rs` | Arranque tokio, recuperación/adopción de sesiones, conexión D-Bus, sync de apps cada 15 s, carpeta compartida cada 5 s, notificaciones cada 3 s y limpieza de sesiones. |
| `src/manager.rs` | `Manager`: runtime, apps, install, sync, launch/stop con lock por package, mapa de sesiones, persistencia/adopción, carpeta compartida y PID liveness. |
| `src/notifications.rs` | Puente a `org.freedesktop.Notifications`: publica, actualiza, cierra y resuelve acciones. |
| `src/dbus.rs` | Interfaz `org.apkstart.Manager1` y serialización JSON. |

### `apkstart-cli`

| Archivo | Contenido |
|---|---|
| `src/main.rs` | Comandos `clap`: doctor, setup, sync, runtime, install, launch, list, uninstall, stop, shared, notifications, usb, peripherals, settings, export-log. |
| `src/daemon.rs` | Cliente D-Bus con fallback al modo directo si `apkstartd` no está. |

### `apkstart-settings`

| Archivo | Contenido |
|---|---|
| `src/main.rs` | Aplicación Adw, páginas, hilos de datos (`std::sync::mpsc`), acciones que ejecutan `apkstart`. |
| `src/ui.rs` | Sistema visual: CSS, `page`, `header`, `card`, `metric`, `pill`, `flow`, `brand_mark`. |
| `src/gamepad.rs` | Probador visual: lector `js` no bloqueante, 16 ejes/16 botones, parser SVG mínimo y siluetas Xbox, Switch Pro, PS3, PS4 y PS5. |

También hay `scripts/smoke-dbus.sh` (bus privado y D-Bus del daemon),
`scripts/cold-boot.sh` (arranque en frío opcional), `packaging/debian/`,
`packaging/arch/` y `packaging/gnome-shell-extension/`.

La UI es **responsive**: `AdwBreakpointBin` colapsa la sidebar a overlay por
debajo de 800 px, `AdwClamp` limita el contenido a 1120 px y `GtkFlowBox`
reordena las tarjetas de 3 a 2 a 1 columna. Requiere libadwaita con features
`v1_4` y `gtk_v4_10`.

## 3. Superficie del CLI

```text
apkstart doctor          # KVM, SDK, emulador, AVD, scrcpy, Wayland, D-Bus
apkstart setup           # integración de escritorio, MIME, daemon
apkstart sync [--refresh] [--if-running] [--quiet]
apkstart runtime start|stop|restart|status
apkstart peripherals [--json] [--camera-back MODE] [--camera-front MODE]
                    [--host-audio on|off] [--gamepad on|off]
                    [--test audio|microphone|camera|gamepad|clipboard]
apkstart install [--launch] <apk>
apkstart launch [--title] [--size] [--dpi] <package>
apkstart list [--json]
apkstart uninstall <package>
apkstart stop <package>
apkstart shared [--json] [--sync] [--open] [--enable on|off] [--dir RUTA]
apkstart notifications [--json] [--list] [--enable on|off]
apkstart usb [--json] [--attach VID:PID] [--detach VID:PID] [--clear] [--restart]
apkstart network [--json] [--proxy URL|none] [--dns IP|none]
apkstart update [--check] [--json] [--download] [--install --yes] [--auto on|off]
apkstart settings
apkstart export-log
```

El CLI usa el daemon si está disponible. `launch --size/--dpi` es la vía para
probar otros perfiles de display sin tocar la configuración global.

## 4. Esquema SQLite

`PRAGMA user_version = 4`. Motor `rusqlite` con `bundled` y WAL.

### `apps`

| Columna | Tipo | Notas |
|---|---|---|
| `package` | TEXT PK | `org.fdroid.fdroid` |
| `label` | TEXT | nombre visible |
| `version_name` | TEXT | puede ser NULL |
| `version_code` | INTEGER | default 0 |
| `activity` | TEXT | primera activity de launcher |
| `icon_path` | TEXT | PNG en XDG data |
| `apk_path` | TEXT | APK registrado |
| `min_sdk` / `target_sdk` | INTEGER | |
| `abis` | TEXT | JSON array |
| `categories` | TEXT | JSON array freedesktop (v2) |
| `orientation` | TEXT | |
| `installed_at` | INTEGER | epoch |
| `last_launched_at` | INTEGER | epoch o NULL |
| `enabled` | INTEGER | 0/1 |

### `window_state`

`package PK, width, height, maximized, fullscreen, output, scale, updated_at`.
Si hay width/height, el lanzamiento usa `--window-width/--window-height` sin
`--flex-display` y con `--no-window-aspect-ratio-lock`. KWin reporta el tamaño
cliente por D-Bus; Hyprland/Sway/X11 al colocar. La posición absoluta no se
persiste en Wayland.

### `settings`

`key TEXT PK, value TEXT` para preferencias sueltas.

### `sessions` (v3)

`package PK, pid, serial, title, log_path, started_at`. Se escribe al abrir una
ventana y se usa al arrancar `apkstartd` para adoptar un scrcpy vivo. El servicio
lleva `KillMode=process` para que el hijo sobreviva al reinicio del daemon.

### `shared_files` (v4)

`path PK, host_size, host_mtime, guest_size, guest_mtime, updated_at`. Guarda la
última firma sincronizada de cada archivo para decidir push, pull, conflicto o
borrado sin leer todo el contenido en cada pasada.

## 5. Rutas y variables

| Variable | Default | Efecto |
|---|---|---|
| `ANDROID_SDK_ROOT` / `ANDROID_HOME` | `~/Android/Sdk` | raíz del SDK |
| `APKSTART_SDK_ROOT` | — | sobreescribe el SDK |
| `APKSTART_AVD` | `apkstart` | nombre del AVD |
| `APKSTART_PORT` | `5556` | puerto del emulador |
| `APKSTART_ADB_PORT` | `5038` | servidor ADB propio |
| `APKSTART_RAM_MB` | `3072` | RAM del guest |
| `APKSTART_CORES` | `4` | vCPU del guest |
| `APKSTART_GPU` | `host` | modo GPU (`host`, `swiftshader_indirect`, …) |
| `APKSTART_CAMERA_BACK` | `emulated` | cámara trasera (`emulated`, `none`, `webcam0`, …) |
| `APKSTART_CAMERA_FRONT` | `none` | cámara frontal |
| `APKSTART_HOST_AUDIO` | `true` | micrófono del host → Android (`-allow-host-audio`) |
| `APKSTART_GAMEPAD` | `true` | gamepad UHID de scrcpy |
| `APKSTART_SHARED` | `true` | activa la carpeta compartida |
| `APKSTART_SHARED_DIR` | `~/ApkStartShared` | carpeta del host |
| `APKSTART_SHARED_GUEST_DIR` | `/sdcard/ApkStartShared` | carpeta en Android |
| `APKSTART_SHARED_MAX_MB` | `256` | límite por archivo (0 = sin límite) |
| `APKSTART_NOTIFICATIONS` | `true` | puente de notificaciones |
| `APKSTART_HTTP_PROXY` | — | proxy HTTP del emulador (`-http-proxy`) |
| `APKSTART_DNS_SERVER` | — | DNS del emulador (`-dns-server`) |
| `APKSTART_SHUTDOWN_TIMEOUT` | `20` | segundos máximos de espera a QEMU al detener; luego SIGTERM/SIGKILL |
| `APKSTART_UPDATE_CHECK` | `true` | comprobación automática de GitHub Releases al arrancar/cada 24 h |
| `APKSTART_USB_PASSTHROUGH` | — | lista `VID:PID,VID:PID` para el emulador |
| `QEMU_AUDIO_IN_DRV` | `alsa` (si el micrófono está activo) | backend de entrada del emulador; `pa` falla en algunos hosts PipeWire |
| `APKSTART_SCRCPY` | autodetectado | binario scrcpy |
| `APKSTART_SCRCPY_SERVER` | autodetectado | `scrcpy-server` |
| `APKSTART_CONFIG` | `~/.config/apkstart/config.toml` | archivo TOML alternativo |
| `APKSTART_ALLOW_TCG` | `false` | permite arrancar sin KVM (muy lento) |
| `APKSTART_COLD_BOOT` | `false` | fuerza arranque en frío |
| `APKSTART_PAGE` | `home` | **solo QA**: página inicial de la UI (`home`, `apps`, `resources`, `network`, `peripherals`, `integration`, `diagnostics`, `about`) |

Los ajustes de periféricos también viven en `config.toml` (`camera_back`,
`camera_front`, `host_audio_input`, `gamepad_uhid`) y se guardan con
`Config::save_peripheral_settings`, que conserva el resto de claves del archivo.
La carpeta compartida, las notificaciones y el USB tienen sus propios
`save_*_settings` en `Config`, todos conservando el resto del TOML.

Rutas:

```text
~/.config/apkstart/config.toml
~/.local/share/apkstart/apkstart.db
~/.local/share/apkstart/cache/
~/.local/share/applications/
~/.local/share/icons/hicolor/
~/.local/state/apkstart/emulator.log
~/.local/state/apkstart/sessions/<package>.log
```

## 6. Empaquetado

`packaging/install.sh` instala los tres binarios en `$PREFIX/bin`, la licencia,
las unidades de systemd/D-Bus, los `.desktop`, la regla udev
`99-apkstart-usb.rules` y ejecuta el hook de `binfmt_misc`.
Está pensado para que los paquetes de distro repliquen exactamente los mismos
pasos; ver [`packaging/README.md`](../packaging/README.md).

`.deb`, PKGBUILD, `install.sh`, `packaging/uninstall.sh` y los workflows de
CI/release ya existen; RPM, firma y actualización automática completa siguen en
[actualizaciones.md](actualizaciones.md).
