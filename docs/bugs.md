# Bugs, limitaciones y riesgos

Última actualización: **2026-11-30**.

Estados:

- **Resuelto**: causa identificada y corrección verificada.
- **Abierto**: reproducido o reportado; pendiente de corrección.
- **Parcial**: funciona con límites conocidos.
- **Asumido**: limitación de diseño del MVP; no se corrige por ahora.

---

## 1. Bugs abiertos

### Ventana negra al abrir una app

**Síntoma.** Al abrir una app (observado con F-Droid) la ventana de scrcpy puede
quedarse completamente negra. Cerrar la ventana por completo y volver a abrirla
suele resolverlo. El proceso scrcpy puede seguir vivo mientras la ventana está
negra, por lo que el daemon la considera una sesión válida y no la relanza.

**Estado.** **Parcial (mitigado).** Se serializó `launch` por package, se añadió
wake/stay-on al arrancar el runtime y se verificaron **5 lanzamientos concurrentes
de F-Droid**: un solo scrcpy, un solo PID y una sola sesión. La ventana renderizó
y recibió foco. Queda un soak largo y evaluar `force-stop`/primer frame para
cerrar el caso de display reutilizado.

**Causas plausibles.**

1. **Carrera de lanzamiento en `Manager::launch`.** El método comprueba el mapa
   de sesiones, suelta el lock y luego lanza scrcpy. Dos llamadas concurrentes al
   mismo package (doble clic, reintento del CLI o de la UI) pueden crear dos
   procesos scrcpy; uno queda huérfano y puede mostrar una ventana negra. La
   comprobación de PID vivo no detecta que la ventana sea inutilizable.
2. **Display virtual en Doze / pantalla apagada.** scrcpy documenta que los
   displays virtuales pueden quedar negros cuando el dispositivo entra en Doze
   ([scrcpy#6787](https://github.com/Genymobile/scrcpy/issues/6787)); `--keep-active`
   mantiene despierto un dispositivo ya despierto, pero no despierta uno dormido
   en todas las versiones de Android. En Android 14 el emulador suele despertar
   al crear el display, pero no está garantizado.
3. **App reanudada en un display destruido.** Al cerrar scrcpy se destruye el
   display virtual, pero el proceso de la app puede sobrevivir (F-Droid lo hace).
   Un `--start-app` posterior puede reutilizar una task/actividad ligada al
   display antiguo y producir un primer frame negro.

**Workaround actual.** Cerrar la ventana con `apkstart stop <package>` (o el
botón Cerrar de la UI) y volver a abrir. El limpiador de sesiones cada 5 s retira
el PID muerto y el siguiente `launch` crea un display nuevo.

**Plan de corrección (próxima sesión).**

- Serializar `launch` por package durante todo el spawn (lock por package o
  placeholder en el mapa) para eliminar la carrera TOCTOU.
- Antes de crear el display, ejecutar `adb shell input keyevent KEYCODE_WAKEUP`
  y, en el emulador, fijar `svc power stayon true` +
  `settings put system screen_off_timeout 2147483647` al arrancar el runtime.
- Evaluar `am force-stop <package>` antes de `--start-app` para garantizar un
  arranque limpio (coste: se pierde el estado de navegación de la app).
- Añadir una comprobación de “primer frame” o un timeout de sesión y relanzar
  automáticamente si no llega vídeo.

**Referencias.** `crates/apkstart-daemon/src/manager.rs` (`launch`),
`crates/apkstart-engine/src/scrcpy.rs`, scrcpy
[#6787](https://github.com/Genymobile/scrcpy/issues/6787),
[#6974](https://github.com/Genymobile/scrcpy/issues/6974),
[#7019](https://github.com/Genymobile/scrcpy/pull/7019).

---

## 2. Bugs resueltos

### “Ya se abrió” y la ventana no se redespliega

- **Causa:** el mapa de sesiones conservaba el `Child`/PID de scrcpy aunque el
  proceso hubiera muerto al cerrar la ventana; `Child::id()` seguía devolviendo
  el PID antiguo.
- **Fix:** `launch` valida `/proc/<pid>/cmdline` (scrcpy + serial) antes de
  reutilizar; `stop_app` no mata PIDs muertos; limpiador cada 5 s.
- **Commit:** `71b2560`. Verificado con launch → cerrar → launch.

### Los APK desaparecen al reiniciar el emulador

- **Causa doble:** `disk.dataPartition.path=<temp>` en el AVD y arranque con
  `-no-snapshot-load`, que forzaba cold boot.
- **Fix:** AVD persistente (`disk.dataPartition.size=6G`,
  `userdata.useQcow2=yes`), arranque normal con quickboot y
  `APKSTART_COLD_BOOT=1` solo para recuperación. `doctor` avisa del AVD temporal.

### ADB no leía `sys.boot_completed`

- **Causa:** el cliente ADB ejecutaba el comando sin el subcomando `shell`.
- **Fix:** corregido en `apkstart-engine/src/adb.rs`.

### scrcpy no encontraba `adb`

- **Causa:** scrcpy invoca `adb` por nombre y el SDK no estaba en el `PATH`.
- **Fix:** el motor antepone el directorio de `platform-tools` al `PATH` del
  proceso scrcpy.

### La ventana se abría sin identidad propia

- **Causa:** SDL3 usaba la clase `scrcpy` para todas las apps.
- **Fix:** `SDL_APP_ID=io.github.apkstart.<package>`; el `.desktop` y
  `StartupWMClass` usan el mismo id.

### UI de ajustes: marca del sidebar con un hueco enorme

- **Causa:** el `GtkImage` interno tenía `hexpand/vexpand`, y GTK propagaba el
  expand al `GtkBox` de la marca; el sidebar le daba todo el espacio sobrante.
- **Fix:** `brand_mark` usa `GtkCenterBox` con un icono de tamaño fijo.
- **Commit:** `9f08b0b`.

### UI de ajustes: tarjetas que no reflotaban

- **Causa:** los labels largos de las tarjetas aumentaban su ancho natural y el
  `GtkFlowBox` solo podía colocar una por línea.
- **Fix:** `set_max_width_chars` en los labels de `info_card`/`check_card`.
- **Commit:** incluido en `9f08b0b`.

### `FileChooserNative` deprecado

- **Causa:** al activar `gtk_v4_10`, GTK marca la API antigua como deprecada.
- **Fix:** la UI usa `GtkFileDialog` con `gio::ListStore` de filtros.

### Sesiones scrcpy perdidas al reiniciar el daemon

- **Causa:** el mapa de sesiones era solo memoria; systemd mataba el cgroup completo al reiniciar.
- **Fix:** tabla `sessions` v3, persistencia al lanzar, `KillMode=process` en `apkstartd.service` y `Manager::recover_sessions()` que adopta PIDs vivos validando package/serial.
- **Verificado:** reinicio de `apkstartd` con F-Droid abierto; el nuevo daemon adoptó el PID y `launch` siguió devolviendo el mismo scrcpy.

### Carrera de lanzamiento y ventana negra

- **Causa:** dos `launch` del mismo package podían comprobar el mapa, soltar el lock y lanzar dos scrcpy.
- **Fix:** lock por package durante comprobación + `ensure_running` + spawn + inserción; `operation` serializa el arranque del runtime; wake/stay-on por ADB.
- **Verificado:** cinco `launch` concurrentes de F-Droid devolvieron el mismo PID y dejaron un solo proceso/sesión.

### Activity `IconActivity` en F-Droid

- **Causa:** `apk-info::get_main_activity()` devuelve el primer launcher/alias, no la activity declarada.
- **Fix:** selección con `get_main_activities()` + activities/aliases; si el launcher es un alias, se usa `targetActivity`.
- **Verificado:** F-Droid 2.0.3 pasa de `org.fdroid.IconActivity` a `org.fdroid.MainActivity`.

### Foco y posición en KDE Wayland

- **Causa:** SDL/KWin deciden la posición; no hay activation token.
- **Fix:** `apkstart-engine/src/window.rs` carga un script KWin efímero que busca la ventana por `SDL_APP_ID`/título, la centra en `workspace.activeScreen.geometry` sin redimensionar y asigna `workspace.activeWindow`.
- **Verificado:** F-Droid se movió al monitor activo (1920,0), quedó centrado y con foco. KDE, Hyprland, Sway y X11 están cubiertos; GNOME Wayland usa la extensión de `packaging/gnome-shell-extension`.

---

## 3. Limitaciones parciales

| Área | Estado | Detalle |
|---|---|---|
| Foco/posición multi-monitor | **Resuelto; GNOME vía extensión** | KWin, Hyprland, Sway y X11 centran y enfocan sin redimensionar. GNOME Wayland usa la extensión `packaging/gnome-shell-extension`. |
| Iconos adaptativos | **Resuelto (bitmap y vector)** | Densidad máxima, composición adaptive y render de foreground VectorDrawable con grupos, clip-paths y gradientes lineales/radiales. Un vector no soportado cae al PNG con inicial. |
| Red | **Parcial** | NAT de slirp; proxy HTTP y DNS básicos ya configurables. LAN/mDNS/Chromecast, VPN y puertos avanzados siguen pendientes. |
| Periféricos | **Parcial** | Audio/portapapeles funcionan. Cámara verificada. Gamepad visual y UHID dentro de Android verificados con 8BitDo; falta prueba audible formal del micrófono y prueba en un juego. |
| Persistencia de ventana | **Parcial** | Se guarda el tamaño cliente y se aplica al reabrir sin flex-display; la captura KWin dura 5 min por ventana y la posición absoluta no se guarda en Wayland. |
| Activity principal | **Resuelto** | Se prefiere activity declarada con MAIN+LAUNCHER y, si solo hay alias, su `targetActivity`. F-Droid pasa de `IconActivity` a `MainActivity`. |
| Sesiones tras reiniciar el daemon | **Resuelto** | Tabla `sessions` v3, `KillMode=process` y adopción por `/proc/<pid>/cmdline` (scrcpy + serial + package). Verificado reiniciando el daemon con scrcpy vivo. |
| Micrófono del host | **Parcial** | El flag `-allow-host-audio` y `QEMU_AUDIO_IN_DRV=alsa` están puestos; el backend `pa` del emulador falla con PipeWire y falta una prueba audible formal. |
| Carpeta compartida | **Nueva, con límites** | Sync ADB cada 5 s con firmas tamaño+mtime, conflictos preservados y borrados mandados por el host. No detecta cambios de contenido con misma firma. |
| Notificaciones | **Nueva, con límites** | `dumpsys` + `org.freedesktop.Notifications`; sin bridge APK. No hay respuestas remotas y las notificaciones sin tag solo se cierran en el host. |
| USB host | **Nueva, requiere udev** | `-usb-passthrough` con regla `uaccess`; el host pierde el dispositivo mientras está pasado y hace falta reiniciar Android. Falta la prueba física porque este host no tiene la regla instalada (sin sudo no se puede reclamar `/dev/bus/usb/*`). |

---

## 4. Limitaciones asumidas del MVP

| Limitación | Motivo | Consecuencia |
|---|---|---|
| Motor Android Emulator | Estabilidad y madurez; QEMU puro/Waydroid son experimentales | Requiere KVM, SDK e imagen de Google. |
| Imagen `google_apis` (no Play) | La imagen Play no es redistribuible | Sin Play Store; F-Droid y APK laterales sí. |
| Solo x86_64 | La imagen oficial x86_64 es la vía estable | Apps con binarios ARM-only no arrancan; traducción ARM pendiente. |
| `FLAG_SECURE` / DRM / anticheat | Límite del emulador y de scrcpy | Apps de banca, Netflix o juegos con anticheat pueden fallar. |
| GPU global, no por proceso | El kernel no atribuye uso de GPU a un PID | La UI muestra el agregado de sysfs. |
| NAT de slirp | Evita privilegios y configuración de red | Sin bridge, LAN/mDNS/Chromecast limitados. |
| Un solo AVD/emulador | Simplicidad del MVP | No hay aislamiento por app ni multi-instancia. |
| scrcpy como visor | Reutiliza una base madura | Posición/tamaño dependen del compositor; visor propio en Fase 3. |
| USB host y udev | El emulador necesita reclamar `/dev/bus/usb/*` | Regla uaccess; sin ella falla con permiso denegado. |
| Sin Electron/Node/Java en el host | Requisito de producto | Más trabajo de integración nativa. |

---

## 5. Riesgos técnicos vigilados

| Riesgo | Impacto | Mitigación actual |
|---|---|---|
| RAM insuficiente en el host | El emulador mata el guest o usa swap | Guest de 3 GB; `doctor`; cerrar apps; 12 GB recomendados. |
| Snapshot quickboot corrupto | El runtime no arranca | `APKSTART_COLD_BOOT=1`; borrar snapshots. |
| `sudo` con contraseña | La instalación automation falla | Instalación local en `~/Android/Sdk`; paquetes cuando el usuario autorice. |
| ADB compartido con el usuario | Conflictos con dispositivos físicos | Servidor propio en `:5038`. |
| Android 15+ endurece displays virtuales | Puede romper `--new-display` | Fijar API 34; seguir upstream de scrcpy. |
| Input sintético en KDE Wayland | Automatización limitada | Validación manual; XWayland/uinput como alternativas. |

---

## 6. Cómo reportar

Incluye siempre:

```bash
apkstart doctor > doctor.txt
apkstart export-log
journalctl --user -u apkstartd -n 200 --no-pager
```

y describe: distro, sesión (Wayland/X11), GPU, versión de scrcpy, package de la
app y si la ventana estaba negra, vacía o mostraba un error. Los logs de sesión
están en `~/.local/state/apkstart/sessions/<package>.log`.
