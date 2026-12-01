# Arquitectura

Documento técnico del estado real del proyecto. El plan original está en
[`plan-inicial/`](plan-inicial/); esto describe lo implementado y sus límites.

## 1. Objetivo y restricciones

models-apk permite usar aplicaciones Android en un escritorio Linux sin mostrar
el escritorio Android y sin embeber un navegador Electron.

Restricciones de diseño vigentes:

- **Motor fijo del MVP:** Android Emulator oficial + API 34 x86_64
  `google_apis`. QEMU puro, Waydroid y contenedores quedan fuera del MVP.
- **Sin Electron, Node ni Java en el producto host.** Java solo lo usa el SDK
  de Android como herramienta externa.
- **Una ventana Wayland por app**, no una ventana con el escritorio Android.
- **Estabilidad y usabilidad antes que optimización.** Cualquier cambio de motor
  requiere datos y una entrada en la bitácora.
- **La UI no habla con ADB**: delega en el binario `apkstart` y, a través de él,
  en el daemon.

## 2. Vista de componentes

```mermaid
flowchart TB
    subgraph Host["Host Linux"]
        UI["apkstart-settings<br/>GTK4 + libadwaita"]
        CLI["apkstart<br/>clap + tokio"]
        DM["apkstartd<br/>zbus · org.apkstart.Manager1"]
        DB[("SQLite v3<br/>apps · window_state · sessions · settings")]
        FS["XDG data/state<br/>.desktop · iconos · logs"]
    end

    subgraph Engine["apkstart-engine"]
        ADB["Adb<br/>puerto 5038"]
        EMU["AndroidEmulator<br/>headless · KVM"]
        SCR["ScrcpySession<br/>display virtual + SDL3"]
    end

    subgraph Android["Android 14 (API 34)"]
        SYS["system_server<br/>ActivityManager · DisplayManager"]
        APP["App de usuario<br/>p. ej. F-Droid"]
    end

    UI -->|Command| CLI
    CLI -->|D-Bus| DM
    CLI -.->|si no hay daemon| EMU
    DM --> DB
    DM --> FS
    DM --> EMU
    DM --> ADB --> EMU
    DM --> SCR --> ADB
    EMU --> SYS
    SYS --> APP
    SCR -->|H.264/Opus + control| APP
```

### Crates

| Crate | Responsabilidad | Depende de |
|---|---|---|
| `apkstart-core` | `Config`, `Db`, modelos, `.desktop`, iconos, errores y rutas XDG. | `rusqlite` (bundled), `serde`, `toml`, `png`, `dirs` |
| `apkstart-apk` | Lectura del APK: package, label, versión, activity, SDK, ABIs, permisos, icono. Envuelve `apk-info`. | `apk-info` |
| `apkstart-engine` | `AndroidEmulator` (checks, arranque/parada/estado), `Adb`, `ScrcpySession`. | `apkstart-core`, `tokio` |
| `apkstart-app` | Lógica compartida de install/registro/sync entre CLI y daemon. | `core`, `apk`, `engine`, `tokio` |
| `apkstart-daemon` | `Manager` (runtime, sesiones, install/sync), D-Bus y bucles de sync/limpieza. | `app`, `core`, `engine`, `zbus` |
| `apkstart-cli` | Binario `apkstart`; cliente D-Bus con fallback directo. | `core`, `app`, `engine`, `clap`, `zbus` |
| `apkstart-settings` | UI GTK4/libadwaita; ejecuta `apkstart` para las acciones. | `gtk4`, `libadwaita`, `core` |

El detalle de archivos está en [estructura.md](estructura.md).

## 3. Arranque del runtime

1. El CLI o la UI envía `StartRuntime` al daemon (o llama al motor en modo directo).
2. `Manager` toma el mutex `operation` para serializar install/sync/runtime.
3. `AndroidEmulator::start()`:
   - comprueba `/dev/kvm`, `adb`, `emulator`, AVD y `scrcpy-server`;
   - si faltan `DISPLAY`/`WAYLAND_DISPLAY`, `display.rs` los deduce de los sockets de la sesión;
   - arranca `emulator -avd <avd> -no-window -gpu <modo> -accel on`;
   - espera `sys.boot_completed=1` con timeout de 180 s;
   - deja el runtime en estado `running`.
4. `apkstartd` mantiene el emulador vivo entre invocaciones del CLI. `runtime stop`
   cierra el emulador y todas las sesiones scrcpy.

El arranque normal **no** usa `-no-snapshot-load`: el primer arranque de un AVD
nuevo es en frío y los siguientes cargan quickboot para conservar datos y apps.
`APKSTART_COLD_BOOT=1` fuerza el arranque en frío para recuperación.

## 4. Instalación de un APK

`apkstart install <ruta>` o el handler MIME de doble clic:

```mermaid
sequenceDiagram
    participant U as Usuario
    participant C as apkstart
    participant D as apkstartd
    participant A as apk-info
    participant ADB as adb :5038
    participant DB as SQLite
    participant FS as XDG data

    U->>C: install --launch app.apk
    C->>D: Install(path, launch=true)
    D->>D: lock operation
    D->>A: read_apk(path)
    A-->>D: metadata + icono
    D->>ADB: adb install -r app.apk
    D->>FS: .desktop + icono hicolor
    D->>DB: upsert app + categorías
    opt launch
        D->>D: launch(package)
    end
    D-->>C: package
```

- El parser es `apk-info` (Apache-2.0), no un AXML propio.
- El `.desktop` usa `Categories=` freedesktop calculadas desde `android:appCategory`
  más heurísticas de package/label.
- El icono se guarda en la carpeta hicolor según el tamaño del PNG. Se elige la
  variante de máxima densidad y se componen adaptive icons cuando foreground y
  background son bitmaps; si el foreground es vectorial, se usa el PNG de respaldo
  con la inicial.
- La activity principal prefiere una activity declarada con MAIN+LAUNCHER; si el
  launcher es un alias, se resuelve su `targetActivity`.
- `binfmt_misc` permite `./app.apk`; el handler llama a `apkstart install --launch`
  **como el usuario**, nunca como root.

## 5. Lanzamiento de una app y display virtual

1. `Manager::launch(package)` toma un **lock por package** y busca una sesión
   viva en `Mutex<HashMap<String, ScrcpySession>>`.
2. Antes de reutilizarla comprueba `/proc/<pid>/cmdline`: debe contener `scrcpy`,
   el serial `emulator-5556` y `--start-app=<package>`. Si el proceso murió,
   elimina la entrada.
3. Si no hay sesión, serializa el arranque del runtime con `operation` y crea
   `ScrcpyOptions` con:
   - display `552x984/215` (411 dp, ancho de Pixel 6);
   - `--flex-display` si no hay tamaño guardado; si `window_state` tiene
     width/height, en su lugar usa `--window-width/--window-height` y
     `--no-window-aspect-ratio-lock` (scrcpy 5.0.1 rechaza width/height junto a
     flex-display);
   - `--start-app=<package>`, `--display-ime-policy=local`, `--keep-active`,
     `--no-vd-system-decorations`, 60 fps y 8 Mbps;
   - `SDL_APP_ID=io.github.apkstart.<package>`.
4. scrcpy crea un display virtual nuevo, arranca la app en él y abre una ventana
   SDL3/Wayland. `window.rs` mueve la ventana al monitor activo, la enfoca y
   guarda su tamaño cliente en `window_state`: KWin por D-Bus, Hyprland/Sway/X11
   con sus herramientas. En GNOME Wayland hace falta la extensión
   `packaging/gnome-shell-extension`.
5. `Manager` guarda el `Child` de scrcpy, persiste `sessions` (v3) y devuelve su
   PID. Al reiniciar el daemon, `recover_sessions()` adopta los PIDs vivos.

Al detener, `AndroidEmulator::stop` envía `adb emu kill` y espera al **proceso
QEMU** (no a que ADB quede offline, que ocurre antes de guardar el snapshot).
`shutdown_timeout_secs` limita la espera; si se agota, manda SIGTERM y luego
SIGKILL. La UI muestra `Stopping`/“Deteniendo…” mientras QEMU sigue vivo.

### Densidad

Android dibuja en **dp**, no en píxeles. La fórmula usada es:

```
dpi = round(ancho_ventana_px × 160 / ancho_dp)
```

Con `--flex-display` el dpi queda fijo y el display cambia de píxeles con la
ventana: al agrandarla crece el ancho lógico (más columnas), no el zoom. El
default `552×984/215` da 411 dp y texto de ~19 px en la ventana inicial.

### Identidad de ventana

`SDL_APP_ID=io.github.apkstart.<package>` hace que SDL3 use ese `app_id` en
Wayland y esa clase en X11. El `.desktop` y `StartupWMClass` usan el mismo valor,
por lo que el compositor asocia icono, menú y agrupación. Sin esta variable todas
las apps compartirían la clase `scrcpy`.

### Periféricos

| Periférico | Implementación | Alcance |
|---|---|---|
| Audio de salida | scrcpy captura el audio del guest (`--audio-source=output`) y lo reproduce en el host. | Funciona; la UI muestra el servidor de audio detectado. |
| Micrófono | Emulador con `-allow-host-audio` + `hw.audioInput=yes`. Se fuerza `QEMU_AUDIO_IN_DRV=alsa` si el usuario no define otro backend, porque el driver `pa` del emulador falla en hosts PipeWire. | Configurable (`host_audio_input`); falta prueba audible formal. |
| Cámara | Emulador `-camera-back/-camera-front` con `emulated`, `none` o `webcamN`; la lista sale de `emulator -webcam-list`. | Verificada con la webcam del host en la app Camera. |
| Gamepad | scrcpy `--gamepad=uhid` (Android 12+); `--gamepad=disabled` si se apaga. | Configurable (`gamepad_uhid`); UHID verificado con 8BitDo dentro de Android. |
| Portapapeles | Sincronización de scrcpy (texto/URL). | Activo. |
| USB | Emulador `-usb-passthrough vendorid=VID,productid=PID,hostbus=BUS,hostport=DEVPATH`; regla udev `uaccess`. | Configurable por lista; requiere reiniciar Android. |

Los ajustes se guardan en `~/.config/apkstart/config.toml` y se consultan/cambian con
`apkstart peripherals [--json]`:

```toml
camera_back = "emulated"     # emulated | none | webcam0 | ...
camera_front = "none"
host_audio_input = true
gamepad_uhid = true
```

El daemon recarga la configuración al arrancar el runtime y al abrir una app
(`Manager::fresh_config`). Cámara y micrófono requieren **reiniciar Android**;
el gamepad se aplica a la **próxima ventana**. La página Periféricos de Ajustes
usa `apkstart peripherals --json` para el estado y escribe los cambios con
`--camera-back`, `--camera-front`, `--host-audio on|off` y `--gamepad on|off`.

Límites: una webcam no se puede usar a la vez como trasera y frontal; UHID
necesita Android 12+ y el mando visible en `/dev/input`; el micrófono depende del
backend de audio del host (PipeWire/PulseAudio).

**Pruebas integradas:** `apkstart peripherals --test audio|microphone|camera|gamepad|clipboard`.
Audio y micrófono prueban el host; camera abre `com.android.camera2` en una
ventana; gamepad abre el probador visual; clipboard copia un texto de prueba. La
UI expone las mismas acciones como botones **Probar** en cada tarjeta.

**Probador de mando:** `apkstart-settings/src/gamepad.rs` lee `/dev/input/js*` en
modo no bloqueante desde el bucle de GTK y dibuja el estado en Cairo. El selector
de la barra superior cambia entre cinco siluetas (Xbox, Switch Pro, PS3, PS4 y
PS5) basadas en el laboratorio visual; el dibujo muestra sticks, D-pad, botones,
bumpers, gatillos, touchpad y LEDs. Los valores de ejes y botones del panel
lateral son siempre los crudos del dispositivo.

### Carpeta compartida

`~/ApkStartShared` (configurable con `shared_dir`) se sincroniza con
`/sdcard/ApkStartShared` mediante `adb push`/`adb pull` cada 5 s. No se usa 9p:
el kernel del emulador no lo expone. La tabla `shared_files` guarda la firma
tamaño+mtime de cada lado; así se distingue “cambió el host” de “cambió Android”
sin leer el contenido en cada pasada.

- Solo host cambió → push. Solo Android cambió → pull.
- Ambos cambiaron → se baja la versión de Android como
  `archivo.conflict-AAAAMMDD-HHMMSS-guest.ext` (UTC) y la del host pasa a ser la
  canónica en ambos lados.
- El host manda en los borrados: si borras en el host, se borra en Android; si
  borras en Android pero el host no cambió, se restaura.
- `shared_max_mb` omite archivos grandes; los errores se devuelven en el reporte
  y no bloquean el resto.
- `adb push` conserva el mtime; `adb pull` no, por eso se vuelve a firmar el
  archivo local tras cada descarga.

### Notificaciones

No hay bridge APK en el MVP. `apkstartd` ejecuta cada 3 s
`dumpsys notification --noredact`, parsea los bloques `notification=` y publica
las apps registradas en `org.freedesktop.Notifications` con acciones
**Abrir** y **Descartar**.

- El primer poll solo siembra el estado: al reiniciar el daemon no se repiten
  notificaciones antiguas.
- `Abrir` llama a `Manager::launch(package)`; `Descartar` cierra la notificación
  del host y usa `service call notification 8` (transacción 8 de
  `INotificationManager.cancelNotificationWithTag`) con el UID shell.
- Si el usuario cierra la notificación del escritorio, se intenta descartar
  también en Android y se suprime hasta que el contenido cambie.
- Las notificaciones sin tag no se descartan en Android con este método, solo en
  el host.

### USB host

El emulador oficial acepta `-usb-passthrough`; `apkstart usb` lista
`/sys/bus/usb/devices`, guarda `usb_passthrough` en TOML y añade el argumento al
arrancar. Requiere:

1. Regla udev `99-apkstart-usb.rules` con `TAG+="uaccess"` para que el usuario
   de la sesión pueda reclamar `/dev/bus/usb/*`.
2. Reiniciar Android (`apkstart usb --attach VID:PID --restart`).

El host pierde el dispositivo mientras está pasado al guest. No se puede pasar
el mismo dispositivo a dos emuladores.

### Multimonitor

`apkstart-engine/src/window.rs` elige el compositor en tiempo de ejecución:

| Entorno | Mecanismo |
|---|---|
| KDE Wayland/X11 | Script KWin efímero por D-Bus: `workspace.activeScreen.geometry`, `frameGeometry` y `workspace.activeWindow`. |
| Hyprland | `hyprctl -j monitors/clients` + `movewindowpixel exact` + `focuswindow`. |
| Sway | `swaymsg -t get_outputs/get_tree` + `move position` + `focus`. |
| X11 | `xdotool` para mover/activar y `xrandr` para elegir el monitor del puntero. |
| GNOME Wayland | Sin API externa soportada; no-op. |

Ningún camino redimensiona la ventana: solo la centra en el monitor activo y le
da foco. Si la ventana aún no existe, se sondea durante ~10 s.

## 6. Sincronización con el escritorio

- `apkstartd` ejecuta un bucle cada **15 s**:
  - si el runtime está online, lista packages `-3` con ADB;
  - extrae el APK base a `~/.local/share/apkstart/cache`;
  - registra apps nuevas, actualiza cambios y elimina entradas de apps
    desinstaladas;
  - `apkstart sync --refresh` fuerza el re-registro de todas.
- Si el daemon no está, `apkstart setup` deja el timer de systemd como respaldo
  y el CLI sincroniza en modo directo (`--if-running --quiet`).
- Un limpiador cada **5 s** retira sesiones scrcpy cuyo PID ya no existe (por
  ejemplo, al cerrar la ventana a mano).
- Otro bucle cada **5 s** sincroniza la carpeta compartida si el runtime está
  online, y el puente de notificaciones sondea Android cada **3 s**.

## 7. D-Bus

Servicio de sesión `org.apkstart.Manager1`, objeto `/org/apkstart/Manager1`.

| Método | Entrada | Salida |
|---|---|---|
| `GetVersion` | — | versión del daemon |
| `GetRuntimeStatus` | — | `RuntimeStatus` en JSON |
| `StartRuntime` / `StopRuntime` | — | `RuntimeStatus` en JSON |
| `ListApps` | — | array de `App` en JSON |
| `Install` | `path: String`, `launch: bool` | package instalado |
| `Sync` | `refresh: bool` | `(added, removed)` |
| `Launch` | `package: String` | PID de scrcpy |
| `StopApp` | `package: String` | `bool` (existía) |
| `GetSharedStatus` | — | `SharedStatus` en JSON |
| `SyncShared` | — | `SharedSyncReport` en JSON |

La activación D-Bus está en `packaging/dbus/org.apkstart.Manager1.service.in`.
El servicio de systemd es de usuario (`apkstartd.service`) y entra en
`models-apk.slice` para agrupar CPU/RAM/IO.

## 8. Persistencia y rutas

| Ruta | Contenido |
|---|---|
| `~/.config/apkstart/config.toml` | Configuración opcional (TOML). |
| `~/.local/share/apkstart/apkstart.db` | SQLite con apps, ventanas y settings. |
| `~/.local/share/apkstart/cache/` | APK base extraídos para iconos/metadata. |
| `~/.local/share/applications/` | Entradas `.desktop` de apps y del handler APK. |
| `~/.local/share/icons/hicolor/<tamaño>/apps/` | Iconos por app. |
| `~/.local/state/apkstart/emulator.log` | Log del emulador. |
| `~/.local/state/apkstart/sessions/<package>.log` | Log de scrcpy por app. |

Esquema SQLite actual: `PRAGMA user_version = 4` con tablas `apps`,
`window_state`, `sessions`, `shared_files` y `settings`. `sessions` guarda
package, PID, serial, título, log y timestamp para adoptar scrcpy tras reiniciar
el daemon. `shared_files` guarda la última firma tamaño+mtime de host y Android
por ruta.

## 9. Concurrencia

- `Manager.operation: tokio::sync::Mutex<()>` serializa `StartRuntime`,
  `StopRuntime`, `Install`, `Sync` y el arranque del runtime desde `launch`.
- `Manager.package_locks` mantiene un `tokio::sync::Mutex` por package durante
  comprobación + spawn + inserción; elimina la carrera que abría dos scrcpy.
- `Manager.sessions` protege el mapa de sesiones; `sessions` en SQLite permite
  adoptar PIDs tras reiniciar el daemon. El servicio usa `KillMode=process` para
  que scrcpy sobreviva al reinicio de `apkstartd`.
- `apkstart-app` usa locks de install/sync propios para que CLI y daemon no
  dupliquen trabajo.

## 10. Límites conocidos de la arquitectura

- **scrcpy es el visor del MVP.** Un visor propio (`apkstart-viewer`) queda para
  Fase 3; permitiría persistir tamaño/posición y controlar el foco.
- **Un solo emulador y un solo AVD.** No hay aislamiento por app ni multi-tenant.
- **Adopción de sesiones:** funciona en el mismo host y serial; si el daemon se
  reinicia con `KillMode=process`, scrcpy sobrevive y se adopta. Si se apaga el
  emulador o cambia el puerto ADB, las sesiones se descartan.
- **Persistencia de tamaño/posición:** se guarda el tamaño cliente y se aplica
  al reabrir sin `--flex-display`; scrcpy 5.0.1 no acepta width/height con flex.
  La captura KWin se mantiene 5 minutos por ventana; un redimensionado posterior
  no se guarda hasta el siguiente lanzamiento. La posición absoluta no se
  persiste en Wayland; el visor propio de Fase 3 podrá hacerlo.
- **Carpeta compartida:** usa firmas tamaño+mtime, no SHA-256; un cambio de
  contenido con el mismo tamaño y mtime no se detecta hasta que cambie la firma.
  Los archivos grandes se omiten y los borrados de Android se restauran desde el
  host (el host es la fuente de verdad).
- **Notificaciones:** dependen de `dumpsys` y del UID shell; no hay acciones
  remotas de respuesta y las notificaciones sin tag no se cancelan en Android.
- **USB:** depende de udev/uaccess y de que el emulador pueda reclamar el
  dispositivo; el host lo pierde mientras está pasado.
- **Multimonitor:** GNOME Wayland no permite mover ventanas externas; el helper
  no hace nada y se ofrece una extensión de GNOME Shell. El resto de entornos
  funciona con KWin/Hyprland/Sway/X11.
- **GPU global, no por proceso.** El kernel no atribuye uso de GPU a un PID; la
  UI muestra el agregado de sysfs.
- **NAT de slirp.** Proxy HTTP y DNS básicos son configurables (`-http-proxy`,
  `-dns-server`); LAN, mDNS, VPN y puertos avanzados siguen en Fase 4.
- **Emulador x86_64.** Apps con binarios ARM-only no arrancan; DRM/Play Integrity
  y anticheat pueden fallar.
