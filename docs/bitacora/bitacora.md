# Bitácora de progreso — ApkStart Linux

> **Regla:** este documento se actualiza al cerrar cada bloque de trabajo. Es append-only en la sección de registro: no se borran entradas, se corrigen con una nota nueva.
> **Objetivo de la etapa actual:** completar la Fase 1 (MVP) con prioridad en **estabilidad y usabilidad**. Las optimizaciones grandes y el cambio de motor quedan para después de tener el sistema completo.

---

## 1. Decisiones vigentes

| Fecha | Decisión | Motivo |
|---|---|---|
| 2026-11-27 | Motor del MVP: **Android Emulator oficial de Google** (QEMU-based), no QEMU puro | Displays virtuales, imágenes actualizadas, GMS, traducción ARM, GPU y snapshots ya integrados. QEMU puro queda como backend de fase 2. |
| 2026-11-27 | Imagen objetivo: **Android 14 / API 34 x86_64** | `scrcpy --new-display` funciona sin root en API 34. Android 15+ puede exigir `ADD_TRUSTED_DISPLAY` y `adb root`. |
| 2026-11-27 | Imagen de spike: **Google APIs** (sin Play Store) | Tiene GMS y suele permitir `adb root`; evita las restricciones de la imagen Play. |
| 2026-11-27 | Prioridad: **estabilidad y usabilidad** del sistema completo | No se optimiza ni se migra de motor antes de cerrar la Fase 1. |
| 2026-11-27 | SDK de Android en el home del usuario (`~/Android/Sdk`) | No requiere root ni contamina el sistema; el usuario controla licencias e imágenes. |
| 2026-11-27 | Nombre del proyecto/repositorio: **models-apk** (`github.com/Omegaiso/models-apk`) | Nombre elegido por el usuario. Los identificadores internos `apkstart-*` se mantienen hasta un rename controlado. |
| 2026-11-27 | Licencia del código propio: **MIT** (`LICENSE`) | Proyecto enteramente open source; licencia permisiva y simple. |
| 2026-11-27 | La instalación completa registra `binfmt_misc` automáticamente | Requisito del usuario: `./app.apk` debe funcionar sin pedir comandos con sudo al final. |

---

## 2. Entorno de desarrollo (snapshot 2026-11-27)

| Elemento | Estado |
|---|---|
| Distro | CachyOS (Arch-based), kernel 7.3.6 |
| CPU | AMD Ryzen 5 7535HS, 12 hilos |
| RAM | 14 GB totales; ~4 GB disponibles al inicio (hay un `rustc` de otra sesión consumiendo ~2,2 GB) |
| Disco `/home` | 93 GB libres (74 % usado) tras limpieza del usuario |
| GPU | AMD Rembrandt (Mesa 26.3.1); VA-API H.264/HEVC activo |
| Sesión | Wayland (`wayland-1`), Hyprland |
| KVM | Disponible; `/dev/kvm` en modo `666` (no requiere grupo `kvm`) |
| Rust | 1.99.1 |
| Java | OpenJDK 27.0.1 |
| Android SDK / adb / scrcpy / emulator | Instalados el 2026-11-27: cmdline-tools 19.0, platform-tools 37.0.3, emulator 37.3.10, system image API 34 `google_apis` x86_64 |
| scrcpy | 5.0.1 (paquete extraído en `~/.local/opt/scrcpy`; falta instalación limpia del sistema) |
| AVD | `apkstart` (Pixel 7, 3 GB RAM, 4 vCPU, 6 GB datos, GPU host) |
| Repos | `android-tools` 37.0.0, `scrcpy` 5.0.1, `sdl3` ya instalado |

### Restricciones detectadas

- RAM ajustada: el emulador debe arrancar con **3 GB de guest como máximo** para el spike; cerrar aplicaciones pesadas antes de probar apps reales.
- `sudo` requiere contraseña: la instalación de paquetes del sistema se hará cuando el usuario la introduzca; el SDK y scrcpy pueden instalarse en el home para no bloquear el spike.
- El disco es suficiente para imagen + AVD, pero hay que vigilar snapshots y datos del AVD.

---

## 3. Fase 0 — Spike de viabilidad

**Criterio GO:** app real visible y usable en ventana Wayland, sin escritorio Android, resize flexible, input, audio y portapapeles, latencia < 80 ms percibidos, y funcionamiento en al menos 3 compositores.

| # | Tarea | Estado |
|---|---|---|
| 0.1 | Instalar platform-tools, emulator y scrcpy | Hecho |
| 0.2 | Crear AVD API 34 x86_64 Google APIs (3–4 GB RAM, 4 vCPU) | Hecho (`apkstart`, 3 GB, 4 vCPU) |
| 0.3 | Arrancar headless con KVM y `-gpu host` | Hecho |
| 0.4 | Verificar ADB y `sys.boot_completed` | Hecho (arranque frío ≈ 22 s) |
| 0.5 | Crear display virtual con `scrcpy --new-display` | Hecho (display virtual + app real) |
| 0.6 | Validar app real, resize, input, audio y portapapeles | Parcial: app y resize OK; audio con pista Opus; input/clipboard pendientes de prueba manual |
| 0.7 | Medir latencia, CPU, GPU y RAM | Parcial: arranque y consumo observados; latencia input-to-photon pendiente |
| 0.8 | Probar en Hyprland, GNOME y KDE | Parcial: validado en KDE Wayland; falta Hyprland y GNOME |
| 0.9 | Probar app ARM-only y app con `FLAG_SECURE` | Pendiente |
| 0.10 | Documento GO/NO-GO | GO provisional (ver registro) |

---

## 4. Fase 1 — MVP (checklist viva)

### Núcleo

- [x] Workspace Rust (`crates/`, `Cargo.toml`, `rustfmt`, `clippy`)
- [x] `apkstart-core`: tipos, errores, configuración, SQLite + migraciones
- [x] `apkstart-apk`: manifiesto, label, versión, activity, ABIs, permisos e icono (vía `apk-info`, Apache-2.0)
- [x] `apkstart-engine`: `AndroidEmulator`, cliente ADB y sesiones scrcpy (falta extraer el trait `Engine` formal para el backend QEMU futuro)
- [ ] `apkstart-daemon`: `apkstartd`, D-Bus `org.apkstart.Manager1`, systemd --user
- [x] `apkstart-cli`: doctor, runtime start/stop/status, install, launch, list, uninstall, settings, export-log
- [ ] `apkstart-viewer` propio: el MVP usa scrcpy directamente, con `SDL_APP_ID` por app
- [x] `apkstart-settings`: base GTK4 + libadwaita (Inicio, apps, instalar, diagnóstico); faltan red/periféricos/integración
- [ ] `apkstart-integration`: red, audio, notificaciones, carpeta compartida (la entrada `.desktop` y el icono ya funcionan)

### Producto

- [x] `.desktop` + icono por app (icono extraído del APK; fallback con inicial si es vectorial)
- [x] Arranque headless sin escritorio Android
- [x] Una ventana Wayland por app con título y `app_id` único (`SDL_APP_ID`)
- [x] Instalar APK desde el gestor de archivos (MIME) y por doble clic (`apkstart setup`)
- [x] Sincronización automática de apps instaladas dentro de Android (bucle del daemon cada 15 s; timer como respaldo)
- [x] Clasificación de apps Android en categorías freedesktop (Internet, Juegos, Multimedia, etc.)
- [x] Ejecución `./app.apk` vía `binfmt_misc` (script incluido; requiere root)
- [x] Licencia MIT
- [x] Instalador local (`packaging/install.sh`) con registro binfmt automático
- [ ] Paquete de distro (postinst ejecuta el hook binfmt; especificado en `packaging/README.md`)
- [ ] Persistencia de tamaño/estado por app (tabla creada; falta conectar el viewer)
- [ ] Audio, portapapeles y carpeta compartida integrados en la app (audio validado en el spike)
- [ ] Red avanzada (proxy/DNS/port forwarding); el NAT básico lo pone el emulador
- [x] Ajustes GTK base (runtime, apps, instalar, diagnóstico); red/periféricos/integración pendientes
- [x] `apkstart doctor` y exportación de diagnóstico
- [ ] Empaquetado de prueba (AppImage o deb)
- [ ] Documentación de instalación y limitaciones

### Calidad

- [x] Tests unitarios del parser APK y de la DB
- [ ] Test de integración automatizado con emulador headless (probado manualmente)
- [ ] Matriz Hyprland / GNOME / KDE (solo KDE por ahora)
- [ ] Fuzz mínimo del parser y prueba de zip-slip
- [x] Revisión de licencias documentada (no redistribuir Google)

---

## 4.1 Fases de implementación (acordadas 2026-11-27)

| Fase | Alcance | Estado |
|---|---|---|
| 1 | `apkstartd` + D-Bus `org.apkstart.Manager1`, sesiones, systemd --user, CLI cliente, sustituir el timer | Parcial: daemon integra runtime, install, sync, launch, stop y sync loop; faltan sesiones/adopción |
| 2 | UI GTK4/libadwaita: runtime, apps, instalar/desinstalar, ajustes, diagnóstico | Parcial: Inicio, apps, recursos, red, periféricos, integración, diagnóstico y Acerca de; faltan controles reales de red/periféricos |
| 3 | Ventanas: persistencia de tamaño/estado, viewer propio o wrapper, límite multi-app, activity e iconos adaptativos | Parcial |
| 4 | Integración: notificaciones bridge, carpeta compartida, red/proxy/DNS, portapapeles/audio, cámara/micrófono/gamepad/USB | Pendiente |
| 5 | Empaquetado real Arch/deb/rpm, activación D-Bus, units systemd, hooks de instalación/desinstalación | Parcial: `packaging/install.sh` y hook binfmt |
| 6 | Calidad: tests de integración, matriz de compositores, fuzz, recuperación, documentación de límites | Pendiente |

**Nota de migración SQLite:** la clasificación de apps añade `apps.categories` como `user_version = 2`; la Fase 1 del daemon añadirá la tabla `sessions` como `user_version = 3`. No mezclar ambas migraciones en la misma versión.

**Criterio de cierre de la Fase 1:** el daemon es el único dueño del runtime; el CLI no arranca instancias paralelas; `runtime`, `launch`, `install`, `sync` y las sesiones funcionan por D-Bus; el timer se retira; systemd puede arrancar/parar el servicio y hay pruebas de integración con emulador.

**Criterio de clasificación de apps:** cada `.desktop` usa categorías freedesktop (`Network;WebBrowser;`, `Game;`, `AudioVideo;`, etc.) y aparece en la categoría correcta del lanzador KDE/GNOME.

## 5. Registro de trabajo

### 2026-11-27 — Arranque del proyecto

- Se revisó el plan inicial completo (`docs/plan-inicial/`).
- Se confirmó el motor del MVP: Android Emulator oficial; QEMU puro se pospone a fase 2.
- Se inspeccionó el host: KVM disponible, GPU AMD con VA-API, Wayland/Hyprland, 93 GB libres y RAM ajustada.
- Se detectó que `sudo` pide contraseña y que aún no hay SDK, adb ni scrcpy instalados.
- Se creó esta bitácora.
- Siguiente: instalar SDK/emulator, crear AVD API 34 y ejecutar el spike.

### 2026-11-27 — Spike de viabilidad ejecutado

**Instalación**
- SDK en `~/Android/Sdk` sin root: cmdline-tools 19.0, platform-tools 37.0.3, emulator 37.3.10, system image `system-images;android-34;google_apis;x86_64` (4,2 GB).
- AVD `apkstart` creado con perfil Pixel 7; ajustes: 3 GB RAM, 4 vCPU, 6 GB de datos, `hw.gpu.mode=host`, teclado físico.
- scrcpy 5.0.1 probado desde `~/.local/opt/scrcpy` (servidor en `usr/share/scrcpy/scrcpy-server`, requiere `SCRCPY_SERVER_PATH`). La instalación limpia por `pacman` queda pendiente porque `sudo` pide contraseña.

**Resultados**
- Arranque headless con `-no-window -gpu host -accel on`: correcto; `sys.boot_completed=1` en ~22 s.
- ADB detecta `emulator-5556`; Android 14 / API 34 / x86_64.
- `scrcpy --new-display=900x1600/240 --start-app=...`: crea display virtual, arranca F-Droid y Settings y emite vídeo.
- `--flex-display`: al redimensionar la ventana de 552×984 a 720×972, Android recibió el nuevo tamaño y la app refloweó. **Validado.**
- Ventana nativa en KDE Wayland (SDL3) con título propio. Captura de pantalla confirma que no se ve el escritorio Android.
- Audio: scrcpy inició captura y el MP4 de prueba contiene pista Opus 48 kHz estéreo; falta verificar sonido audible de una app real.
- `--display-ime-policy=local`: el teclado Android aparece dentro del display virtual. **Validado.**
- Consumo observado: emulador ≈ 1,8 GB RSS con guest de 3 GB; arranque en frío rápido con KVM.

**Bloqueos del spike**
- La inyección automática de teclado/ratón en el host no es trivial en KDE Wayland: `wtype` no está soportado por KWin, `ydotool` no pudo abrir `/dev/uinput` (módulo no cargado) y `xdotool` solo funciona si scrcpy se fuerza a XWayland. La prueba de input queda para validación manual sobre la ventana de scrcpy.
- El portapapeles bidireccional no se validó aún.
- Solo se probó el compositor KDE; Hyprland y GNOME quedan pendientes.
- `FLAG_SECURE` y apps ARM-only quedan pendientes.
- La ventana de scrcpy usa `app_id`/clase `scrcpy`; la identidad única por app requiere parchear scrcpy o el viewer propio (decisión de fase 2, pero impacta el MVP).

**Decisión:** GO provisional. El riesgo principal (display virtual + app real + ventana Wayland) está despejado. Se continúa con el esqueleto Rust y el motor Android Emulator; las validaciones manuales pendientes se cierran en paralelo.

### 2026-11-27 — Primer slice de Fase 1

**Código creado**
- Workspace Rust (`resolver = 2`, edition 2024) con `apkstart-core`, `apkstart-apk`, `apkstart-engine` y `apkstart-cli`. Repositorio Git inicializado.
- `apkstart-core`: configuración XDG + env `APKSTART_*`; SQLite con WAL y tablas `apps`, `window_state`, `settings`; modelos; integración `.desktop`/iconos.
- `apkstart-apk`: usa `apk-info` (Apache-2.0) para AXML/ARSC; extrae package, label, versión, activity, ABIs, permisos y recurso de icono; `read_resource` para extraer el PNG/WebP.
- `apkstart-engine`: `AndroidEmulator` (checks, arranque headless, parada, estado), cliente ADB con timeouts y sesión scrcpy con `--new-display`, `--flex-display`, `--display-ime-policy=local`.
- `apkstart-cli`: `doctor`, `runtime start|stop|status`, `install`, `launch`, `list`, `uninstall`, `settings`, `export-log`.
- Identidad de ventana resuelta sin fork: `SDL_APP_ID=io.github.apkstart.<package>` hace que SDL3/Wayland use ese `app_id` y X11 esa clase. El `.desktop` usa el mismo nombre y `StartupWMClass`, por lo que el compositor puede asociar icono y ventana.
- Iconos: se extrae el recurso resuelto por `apk-info` y se guarda en `~/.local/share/icons/hicolor/256x256/apps/`. En F-Droid el recurso resuelto es un PNG de 48×48; la selección de la densidad máxima/adaptive icon queda pendiente.

**Pruebas**
- `cargo check --workspace` y `cargo test --workspace`: 22 tests, todos verdes.
- `apkstart doctor`: KVM, adb, emulator, AVD, scrcpy, scrcpy-server, Wayland y D-Bus OK.
- Flujo real: `runtime start` → `install /tmp/opencode/F-Droid.apk` → `list` → `launch org.fdroid.fdroid`; la ventana se abre, scrcpy sobrevive a la salida del CLI y no aparece el escritorio Android.
- Se corrigió un bug del cliente ADB: `shell` no añadía el subcomando `shell`, por lo que `sys.boot_completed` nunca se leía.
- Se corrigió el entorno de scrcpy: el CLI pasa el directorio del `adb` del SDK en `PATH`, porque scrcpy invoca `adb` por nombre.

**Limitaciones de este slice**
- No hay daemon ni D-Bus todavía; el CLI habla directamente con el motor. Es una desviación temporal y consciente para validar la UX.
- La UI GTK4, el visor propio y la persistencia de tamaño no están conectados.
- La activity registrada para F-Droid es `org.fdroid.IconActivity` (primera activity de launcher que devuelve `apk-info`), no necesariamente la principal. `scrcpy --start-app` sí resuelve el launcher correcto; hay que mejorar la selección de activity.
- La sesión de escritorio se bloqueó durante las pruebas; no se pudo verificar visualmente el icono en la barra de tareas, pero `kdotool` confirma `resourceClass=io.github.apkstart.org.fdroid.fdroid`.
- Faltan las pruebas manuales de input, portapapeles, audio audible y los compositores Hyprland/GNOME.

### 2026-11-27 — Persistencia de datos y ADB aislado

**Hallazgo crítico:** los APK instalados desaparecían tras reiniciar el emulador. Dos causas combinadas:
1. El AVD creado por `avdmanager` traía `disk.dataPartition.path=<temp>`: la partición de datos era temporal.
2. El CLI arrancaba siempre con `-no-snapshot-load`, que fuerza cold boot y no carga el estado guardado por quickboot.

**Correcciones**
- AVD: se eliminó `disk.dataPartition.path=<temp>`, se dejó `disk.dataPartition.size=6G` y `userdata.useQcow2=yes`.
- Arranque normal sin `-no-snapshot-load`: el primer arranque de un AVD nuevo es en frío; los siguientes cargan el snapshot quickboot y conservan datos. `APKSTART_COLD_BOOT=1` (o `cold_boot = true` en TOML) fuerza cold boot para recuperación.
- ADB dedicado en el puerto **5038** (`APKSTART_ADB_PORT`), aplicado al proceso del emulador, al cliente ADB y a scrcpy. Así no se toca el servidor ADB del usuario ni sus dispositivos físicos.
- `doctor` añade la comprobación `AVD datos` y muestra el puerto de ADB.

**Verificación**
- `install F-Droid` → `runtime stop` → `runtime start` → `pm list packages -3` sigue mostrando `org.fdroid.fdroid`.
- `launch org.fdroid.fdroid` funciona tras el reinicio y mantiene `app_id`/título.
- El arranque con quickboot es notablemente más rápido que el cold boot.

**Riesgo residual:** un snapshot corrupto puede impedir el arranque; la recuperación es `APKSTART_COLD_BOOT=1` y, si hace falta, borrar `~/.android/avd/<avd>/snapshots/`. Se probará en el bloque de recuperación de fallos.

**Checkpoint:** commit `0f62fe7` con el primer slice funcional y la documentación.

**Siguiente bloque recomendado**
1. `apkstartd` + D-Bus `org.apkstart.Manager1` (mover la lógica del CLI al daemon, systemd --user).
2. Persistencia de tamaño/estado de ventana conectada a scrcpy/viewer.
3. UI GTK4/libadwaita mínima (runtime, apps, diagnóstico).
4. Manejador MIME para instalar APK desde el gestor de archivos.
5. Selección correcta de activity e icono de máxima densidad.
6. Pruebas manuales de input, portapapeles, audio audible y Hyprland/GNOME.

### 2026-11-27 — Repositorio y nombre models-apk

- El proyecto se respalda en `https://github.com/Omegaiso/models-apk` (privado).
- Nombre de proyecto/repositorio: **models-apk**.
- Se mantienen los identificadores internos `apkstart-*`, el binario `apkstart` y las rutas `~/.config/apkstart` / `~/.local/share/apkstart` hasta un rename coordinado que migre configuración, base de datos, `.desktop`, iconos y `app_id`.
- Backup del primer slice de Fase 1, AGENTS.md, README y esta bitácora.

### 2026-11-27 — Escritorio, sincronización y APK ejecutable

**Problema detectado por el usuario:** instaló Lantern Sudoku desde F-Droid dentro del emulador y no aparecía fuera de F-Droid. El flujo anterior solo creaba `.desktop` cuando la instalación venía del CLI del host.

**Implementado**
- `apkstart setup`: registra el handler MIME `application/vnd.android.package-archive` con `xdg-mime`, crea `io.github.apkstart.install.desktop` (doble clic = `install --launch %f`) y activa un timer de `systemd --user` cada 15 s.
- `apkstart sync`: lista los paquetes `-3` de Android, extrae el APK base a `~/.local/share/apkstart/cache`, parsea label/icono/activity y crea/actualiza `.desktop`, icono y SQLite. También elimina entradas de apps desinstaladas. `--refresh` re-registra todas; `--if-running --quiet` es el modo del timer.
- `install --launch`: instala y abre la app; lo usa el handler de doble clic y el wrapper binfmt.
- Icono de respaldo: si el APK solo tiene adaptive icon vectorial, se genera un PNG 256×256 con la inicial y un color estable.
- Iconos hicolor por tamaño real (F-Droid 48×48; fallback 256×256) y refresco de `gtk-update-icon-cache`, `update-desktop-database` y `kbuildsycoca6`.
- Licencia **MIT** (`LICENSE`, `Cargo.toml`, README).
- `packaging/binfmt/install.sh` + `models-apk.conf`: registra `./app.apk` mediante `binfmt_misc`; requiere root y `chmod +x`. No se ejecutó en esta sesión.

**Verificación**
- Tras `setup`, Lantern Sudoku y F-Droid aparecen en `~/.local/share/applications` con icono; `xdg-mime query default application/vnd.android.package-archive` devuelve `io.github.apkstart.install.desktop`.
- `apkstart-sync.timer` está activo; las ejecuciones del servicio terminan con status 0.
- `apkstart sync` sin cambios devuelve 0/0; `sync --refresh` regenera entradas.
- `launch io.github.ukpratik.lanternsudoku` abre la ventana con `resourceClass=io.github.apkstart.io.github.ukpratik.lanternsudoku`.
- `desktop-file-validate` pasa en las entradas generadas.

**Limitaciones**
- El timer apunta al binario actual (`target/debug/apkstart` en desarrollo). Si se mueve o se ejecuta `cargo clean`, hay que repetir `apkstart setup`.
- El icono real del adaptive icon vectorial no se renderiza; se usa el fallback con inicial.
- `binfmt_misc` no se registró por requerir root; el script está listo y validado con `bash -n`.
- El timer es un puente hasta `apkstartd`; no sustituye al daemon del plan.
- El handler de doble clic usa `Terminal=true` para mostrar progreso; la UI GTK llegará después.

### 2026-11-27 — Instalación automática de binfmt

**Requisito del usuario:** en la versión completa, el registro de `binfmt_misc` para `./app.apk` debe ser automático al instalar; no se debe pedir `sudo packaging/binfmt/install.sh ...` al usuario final.

**Implementado**
- `packaging/install.sh`: instala el binario, licencia, handler `.desktop` y scripts binfmt en el prefijo (`/usr/local` o `/usr`), y llama automáticamente a `packaging/binfmt/install.sh` con el binario instalado.
- `packaging/binfmt/uninstall.sh`: limpia la entrada binfmt y el wrapper para los hooks de desinstalación.
- `packaging/README.md`: regla obligatoria para paquetes de distro (`postinst`/`post_install` debe ejecutar el hook binfmt; `prerm`/`pre_remove` debe desregistrarlo).
- README y AGENTS documentan que la instalación completa registra binfmt sin intervención y que el comando manual es solo para desarrollo.

**Estado**
- Scripts validados con `bash -n`; la plantilla `.desktop` se puede validar con `desktop-file-validate`.
- No se ejecutó `packaging/install.sh` porque requiere root y esta sesión no tiene sudo sin contraseña. El paquete de distro real queda pendiente.
- El instalador local no activa el timer/MIME de cada usuario; eso sigue siendo `apkstart setup` por usuario hasta que exista `apkstartd`/empaquetado completo.

### 2026-11-27 — Clasificación de apps por categorías

- `ApkInfo` incluye `android_category` y `categories`; se leen `android:appCategory` y se aplican heurísticas por package/label, con permisos solo para accesibilidad.
- Mapeo principal: navegador → `Network;WebBrowser;`, juego → `Game;`, audio/vídeo → `AudioVideo;`, imagen → `Graphics;`, social → `Network;InstantMessaging;`, productividad → `Office;`, F-Droid → `System;`, desconocido → `Utility;`.
- `App.categories` y SQLite `user_version = 2` con migración `ALTER TABLE apps ADD COLUMN categories ...` sin perder datos.
- `.desktop` escribe `Categories=` saneado y semicolon-terminated; F-Droid aparece en Sistema y un juego en Juegos.
- Tests añadidos: 9 de clasificación/APK, migración v1→v2 y formato/saneo de categorías; `cargo test --workspace` verde (11+6+19+2), clippy limpio.
- Las entradas existentes no cambian hasta `apkstart sync --refresh` o reinstalar; F-Droid ya se regeneró como `System;`.

### 2026-11-27 — Daemon mínimo y cliente D-Bus

**Implementado**
- Nuevo crate `apkstart-daemon` con librería `Manager` y binario `apkstartd`.
- D-Bus de sesión `org.apkstart.Manager1` en `/org/apkstart/Manager1`: `GetVersion`, `GetRuntimeStatus`, `StartRuntime`, `StopRuntime`, `ListApps`, `Launch`, `StopApp`. Los compuestos viajan como JSON temporal.
- `Manager` mantiene sesiones scrcpy en memoria; `Launch` reutiliza una sesión viva, `StopApp` la cierra. `runtime start/stop` delega en `AndroidEmulator`.
- `apkstart setup` instala `apkstartd.service` y la activación D-Bus de usuario, y lo arranca con `systemctl --user`; el timer de sync se mantiene porque el daemon aún no sincroniza.
- `apkstart launch` usa el daemon si está disponible y no se pasan opciones de tamaño/título; `apkstart stop <pkg>` cierra la sesión del daemon. Si el daemon no está, `launch` cae al modo directo.
- `packaging/install.sh` instala `apkstartd`, una unit de usuario y el service file de D-Bus.

**Verificación**
- `systemctl --user status apkstartd` activo; `GetVersion`/`GetRuntimeStatus`/`ListApps` responden.
- `apkstart launch org.fdroid.fdroid` abre la ventana con `daemon pid=...`; `apkstart stop org.fdroid.fdroid` la cierra.
- `cargo test --workspace` verde (11+6+19+2), `clippy -D warnings` limpio.
- No se añadió todavía la tabla `sessions` ni la adopción de procesos; el daemon nuevo no reclama sesiones abiertas por el CLI.

**Pendiente de Fase 1**
- Mover `install` y `sync` al daemon, con serialización install/sync.
- Tabla `sessions` (migración v3), adopción de scrcpy por `/proc`, watchdog del runtime.
- Bucle de sync dentro del daemon y retirada del timer.
- `launch` con opciones de tamaño/título por D-Bus y `stop` de sesiones abiertas en modo directo.
- Tests D-Bus y de sesiones; empaquetado definitivo.

### 2026-11-27 — El daemon asume install/sync y se retira el timer

**Implementado**
- Nuevo crate `apkstart-app` con la lógica compartida `install_apk`, `register_app_from_apk` y `sync_apps`; CLI y daemon ya no duplican el flujo.
- `apkstartd` incorpora `Install(path, launch)` y `Sync(refresh)` a D-Bus.
- `Manager` serializa install/sync con un lock; el daemon sincroniza cada 15 s y no falla si el runtime está apagado.
- `apkstart setup` instala/activa el daemon y **elimina el timer antiguo**; si el daemon no está disponible, deja el timer como respaldo.
- `apkstart install`, `install --launch`, `sync`, `launch` y `stop` usan el daemon cuando está; si no, install/sync/launch caen al modo directo compartido.
- `packaging/install.sh` instala `apkstartd`, la unit de usuario y el service file D-Bus.
- La activación D-Bus usa `systemctl --user start apkstartd.service`, por lo que el daemon queda bajo systemd (no como proceso huérfano).

**Verificación**
- `apkstart setup` deja `apkstartd.service` activo y `apkstart-sync.timer` inactivo/eliminado.
- `busctl` muestra `Install`, `Sync`, `Launch`, `StopApp`.
- `apkstart sync` responde `Apps añadidas: 0; eliminadas: 0` por D-Bus.
- `apkstart install --launch /tmp/opencode/F-Droid.apk` instala y abre; `apkstart stop org.fdroid.fdroid` cierra la sesión del daemon.
- `cargo test --workspace` verde (11+7+19+2; app/daemon sin tests propios), `clippy -D warnings` limpio.

**Pendiente**
- Tabla `sessions` (v3) y adopción de scrcpy tras reiniciar el daemon.
- `Launch` con tamaño/título por D-Bus; stop de sesiones abiertas en modo directo.
- Tests de integración D-Bus y de sesiones.

### 2026-11-27 — Runtime y parada a través del daemon

- `apkstart runtime status/start/stop` usan `apkstartd` cuando está disponible; si no, mantienen el camino directo.
- `Manager` serializa start/stop/install/sync con un lock de operación para que el bucle de sync no compita con el arranque o la parada.
- `StopRuntime` limpia las sesiones scrcpy del daemon.
- El timeout de parada del emulador sube de 20 s a 60 s: con quickboot, guardar el snapshot puede tardar más. Verificado: parada real en ~15 s.
- Verificación: `runtime status` por D-Bus, `runtime start` (~10 s con quickboot), `runtime stop` (~15 s), `launch`/`stop` de F-Droid; todo por el daemon.
- Pendiente: tabla `sessions` v3, adopción de scrcpy y tests D-Bus.

### 2026-11-27 — Fase 2: UI GTK4/libadwaita base

**Implementado**
- Nuevo crate `apkstart-settings` con `adw::Application` y ventana GTK4/libadwaita.
- Navegación lateral: Inicio, Aplicaciones, Diagnóstico, Acerca de.
- Inicio: estado del runtime, arrancar/detener y sincronizar.
- Aplicaciones: lista desde `apkstart list --json`, icono, abrir/cerrar e instalar APK con `FileChooserNative` (`install --launch`).
- Diagnóstico: salida de `apkstart doctor` y exportación de logs.
- La UI delega en el binario `apkstart`; usa daemon/CLI existente sin hablar ADB directamente.
- `apkstart setup` crea `io.github.apkstart.Settings.desktop` en el menú.
- `packaging/install.sh` instala `apkstart-settings` y su acceso al menú.
- `apkstart runtime status --json` para que la UI lea estado sin parsear texto.

**Verificación**
- La UI abre en KDE Wayland y muestra `Runtime: running`, serial y boot.
- `desktop-file-validate` pasa (solo hint de dos categorías principales).
- `cargo test --workspace` verde, `clippy -D warnings` limpio.

**Pendiente de Fase 2**
- Controles reales de Red y Periféricos (proxy/DNS/puertos, audio/micrófono/cámara).
- Persistencia de tamaño de ventana (Fase 3) y viewer propio.
- Sustituir las llamadas al CLI por cliente D-Bus directo cuando la UI crezca.

### 2026-11-27 — Fase 2: páginas de Red, Periféricos e Integración

- Red: NAT del host, proxy/DNS heredados y límites de LAN/mDNS documentados en la UI.
- Periféricos: estado de audio, portapapeles, cámara, micrófono, gamepad y USB.
- Integración: estado de MIME de APK, binfmt `./app.apk`, daemon y timer, con botones para `setup` y `sync`.
- Detalle de app: botón **Detalles** con package, versión, activity, SDK, ABIs, categorías y APK; opción **Desinstalar**.
- La UI sigue delegando en el CLI; los controles avanzados de red/periféricos quedan para Fase 4.

### 2026-11-27 — Reabrir una app tras cerrar su ventana

- Reporte del usuario: al cerrar la ventana de F-Droid y volver a abrirla, la UI decía “ya se abrió” y no creaba una sesión nueva.
- Causa: el mapa de sesiones del daemon conservaba el `Child`/PID de scrcpy aunque el proceso ya hubiera muerto al cerrar la ventana; `Child::id()` seguía devolviendo el PID antiguo.
- Fix: `Manager::launch` valida `/proc/<pid>/cmdline` (debe ser scrcpy y el serial del emulador) antes de reutilizar; si no, elimina la sesión y lanza otra. `StopApp` tampoco intenta matar un PID ya muerto.
- Añadido limpiador cada 5 s (`cleanup_dead_sessions`) y logs de sesión muerta/limpieza.
- Verificado: launch → matar scrcpy → launch inmediato devuelve un PID nuevo y el proceso scrcpy aparece de nuevo.
- Pendiente: foco/posición en multi-monitor; la ventana puede abrirse en el otro monitor y no recibir foco.

### 2026-11-27 — Transparencia de recursos y logs en vivo

- Nueva página **Recursos** en `apkstart-settings`: agrupa CPU media y RAM de `apkstartd`, emulador, scrcpy, ADB del proyecto y la propia UI, con total y refresco cada 2 s.
- `apkstartd.service` entra en `models-apk.slice` con CPU/Memory/IO accounting; `systemd-cgls --user` y `systemd-cgtop -1 -b --depth=5` muestran el agregado aunque btop liste los procesos por nombre.
- La pestaña **Logs en vivo** de Diagnóstico mezcla `journalctl -u apkstartd`, `emulator.log` y la última sesión, actualizando cada 2 s; Doctor sigue siendo una foto bajo demanda.
- Verificado en la UI: `Total models-apk: 9.6% CPU medio · 149.0 MiB RAM · 3 procesos` con runtime parado (daemon + ADB + UI).
- CPU corregida a **instantánea** (deltas de `/proc/stat` y `/proc/<pid>/stat`) y total normalizado a hilos: `283%` = ~2,8 de 12 hilos, no un error.
- GPU añadida como **global** desde sysfs AMD (`gpu_busy_percent`, `mem_info_vram_*`); el kernel no la atribuye por proceso. En este host se ven las dos GPUs (iGPU Rembrandt y RX 6400) con su VRAM.

### 2026-11-27 — Densidad de apps y laboratorio de diseño

- Las apps se veían como un teléfono pequeño: el display virtual era 900×1600/240 y `--flex-display` lo encogía a 552×984, es decir **368 dp**. Android dibuja por dp, así que el layout quedaba apretado y el texto pequeño.
- Nuevo default: **552×984 a 215 dpi = 411 dp** (ancho de un Pixel 6). El dpi queda fijo y el display sigue el tamaño de la ventana; al agrandarla crece el ancho lógico en vez de hacer zoom. Verificado en `dumpsys display`: `552 x 984, density 215`.
- Laboratorio visual en `docs/design/settings-ui/index.html`: 9 páginas (Inicio, Aplicaciones, Recursos, Red, Periféricos, Integración, Diagnóstico, Acerca y Resolución), **3 variantes por página** (A nativo refinado, B centro de control, C consola técnica), tema claro/oscuro, ruta por hash y calculadora de dp/dpi. Sirve para elegir la dirección antes de tocar GTK.
- Recomendación de diseño: A como base, B para Inicio/Recursos/Diagnóstico y C solo como vista avanzada de logs.

### 2026-11-27 — UI de ajustes variante B (centro de control)

- El usuario eligió la variante **B** del laboratorio. `crates/apkstart-settings/src/ui.rs` concentra los componentes: `hero`, `card`, `metric`, `pill`, `header`, `flow` y `brand-mark`; las páginas solo componen datos y acciones.
- Inicio: hero con estado del runtime (detenido/arrancando/en ejecución/degradado/error), métricas CPU/RAM/GPU en vivo y apps recientes, además de las acciones de runtime y sync.
- Aplicaciones: tarjetas con icono, package, versión, categoría y acciones Detalles/Cerrar/Abrir; la instalación usa `GtkFileDialog` (no el `FileChooserNative` deprecado).
- Recursos: métricas, una tarjeta por GPU con barra de uso/VRAM y tabla de procesos. Integración: tarjetas estructuradas con pills para MIME, binfmt, daemon, timer y carpeta compartida. Diagnóstico: Doctor y Logs en dos tarjetas lado a lado. Acerca de: hero + tarjetas de proyecto, licencia, motor y ventanas.
- Responsive verificado a 1120, 653 y 500 px: el `AdwOverlaySplitView` pasa a overlay por debajo de **800 px** (botón de menú en el header), el contenido se limita a **1120 px** con `AdwClamp` y el `GtkFlowBox` homogéneo reordena las tarjetas de 3 a 2 a 1 columna.
- `libadwaita` pasa a features `v1_4` + `gtk_v4_10` para `OverlaySplitView`, `BreakpointBin` y `MessageDialog`.

### 2026-11-27 — Documentación de producto, Acerca de y bug de ventana negra

- **README reescrito como carta de presentación**: hero con captura real, badges, qué hace, capturas (Inicio, Aplicaciones, F-Droid, Recursos, Integración), requisitos estimados de recursos, instalación por paquetes (marcada como Fase 2), instalación desde fuente, preparación del SDK/AVD, uso rápido, diagrama Mermaid de arquitectura, problemas frecuentes y enlaces a `docs/`.
- **Documentación técnica nueva**: `docs/README.md` (índice), `arquitectura.md`, `estructura.md`, `dependencias.md`, `instalacion.md`, `bugs.md`, `actualizaciones.md` y `desarrollo.md`. La bitácora, el plan inicial y el laboratorio de diseño se mantienen como documentos históricos.
- **Acerca de**: nueva sección **Pendiente y parcial** con 12 tarjetas (`pendiente`, `parcial`, `limitación`) que cubren actualizaciones, paquetes, sesiones, multi-monitor, archivos, notificaciones, red, periféricos, iconos, Play Store, ARM/DRM y visor propio. También se corrigió el plural “1 app” y el ancho natural de las tarjetas (`max_width_chars`) para que el flujo reflowe con textos largos.
- **Bug abierto — ventana negra**: el usuario reportó que, durante las pruebas de captura, abrir F-Droid podía dejar la ventana negra hasta cerrarla por completo y reabrirla. No se reprodujo de forma determinista en la última prueba (cerrar/abrir renderizó bien). Hipótesis registradas: carrera TOCTOU en `Manager::launch` (dos scrcpy para el mismo package), display virtual en Doze/pantalla apagada (scrcpy #6787/#6974) y app reanudada en un display destruido. Queda documentado en `docs/bugs.md` con plan de corrección; **no se toca código hoy**.
- **Fase 2 pendiente**: GitHub Actions para `.deb`, `.rpm`, Arch y `install.sh`; sistema de detección/actualización desde GitHub Releases. El diseño está en `docs/actualizaciones.md`; no hay nada publicado todavía.
- Se añadieron capturas reales en `docs/images/` (1120×780/900 y la ventana de F-Droid a 552×1012). No se hicieron más pruebas de UI después del reporte del bug.


### 2026-11-28 — Periféricos: cámara, micrófono y gamepad

- **Cámara del host**: el emulador acepta `-camera-back/-camera-front` con `emulated`, `none` o `webcamN`; `emulator -webcam-list` lista las webcams. Verificado con `webcam0` y la app Camera del sistema: la ventana muestra el vídeo en directo de la webcam del host.
- **Micrófono**: se pasa `-allow-host-audio` cuando está activo y se fuerza `QEMU_AUDIO_IN_DRV=alsa` si el usuario no define otro backend. El driver `pa` del emulador falla con PipeWire en este host (`Could not init pa audio driver`), pero el proceso qemu recibe el backend ALSA. Falta una prueba audible formal.
- **Gamepad**: scrcpy recibe `--gamepad=uhid` o `--gamepad=disabled`; verificado en los argumentos del proceso. No hay mando físico en el host para probar el reenvío.
- **CLI**: nuevo `apkstart peripherals` (texto y `--json`) con `--camera-back`, `--camera-front`, `--host-audio on|off` y `--gamepad on|off`; `runtime restart` reinicia para aplicar cámara/micrófono. Los ajustes se guardan en `config.toml` conservando el resto de claves.
- **Daemon**: recarga la configuración en `start_runtime` y `launch` (`fresh_config`), así los cambios se aplican sin reiniciar `apkstartd`.
- **UI**: la página Periféricos pasa de tarjetas estáticas a controles reales. Arriba, `AdwComboRow` para cámara trasera/frontal y `AdwSwitchRow` para micrófono/gamepad; debajo, estado detectado (servidor de audio, fuente por defecto, webcams, mandos) y botón **Reiniciar Android** con confirmación. El gamepad se aplica a la próxima ventana; cámara y micrófono, al reiniciar.
- **Robustez de sesión gráfica**: si `apkstartd` arranca antes de que el escritorio exporte `DISPLAY`/`WAYLAND_DISPLAY`, `apkstart-engine/src/display.rs` los descubre desde `/tmp/.X11-unix/X*` y `$XDG_RUNTIME_DIR/wayland-*` y los pasa al emulador y a scrcpy. Verificado con `env -u DISPLAY -u WAYLAND_DISPLAY apkstart runtime start`.
- **Pruebas integradas**: cada tarjeta tiene botón **Probar** y el CLI añade `--test audio|microphone|camera|gamepad|clipboard`. Audio reproduce un tono; micrófono graba 2 s y los reproduce; camera abre `com.android.camera2`; gamepad lee eventos de `/dev/input/js*` en un diálogo; clipboard copia un texto de prueba con Klipper/wl-copy/xclip. Audio, micrófono y portapapeles verificados en el host; cámara verificada con la webcam; gamepad sin hardware.
- **Pendiente**: prueba audible del micrófono con una app de grabación, prueba con un mando físico y USB (fuera del MVP). La cámara frontal y trasera no pueden compartir la misma webcam.

### 2026-11-30 — Probador de mando con cinco siluetas

- **Siluetas**: el probador incluye Xbox, Switch Pro, PS3, PS4 y PS5, portadas desde el laboratorio `ejemplo.html` y refinadas para Cairo: cuerpo, hombros, gatillos, sticks, D-pad, botones, touchpad, LEDs y detalles.
- **Interacción**: selector de silueta en la barra superior; los sticks se mueven con los ejes, el D-pad y los botones se iluminan en azul, los gatillos rellenan su recorrido y los botones de stick muestran el anillo activo.
- **Parser**: `src/gamepad.rs` incluye un parser mínimo de paths SVG (`M`, `L`, `H`, `V`, `C`, `Q`, `Z`) para reutilizar las formas sin dependencias nuevas.
- **Mapeo**: la silueta es visual; el panel lateral mantiene los números crudos. Xbox usa A/B/X/Y; Switch cambia la posición de A/B/X/Y; PS dibuja triángulo/cuadrado/círculo/cruz.
- **Verificación**: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace`; cinco tests del probador, incluido el render de todas las siluetas. Sin mando conectado en la captura final.

### 2026-11-30 — Estabilidad del MVP: sesiones, ventana negra, KWin y metadatos

- **Sesiones v3**: tabla `sessions` (package, pid, serial, title, log_path, started_at), migración 2→3 y métodos de persistencia/limpieza. El daemon adopta PIDs vivos al arrancar validando `/proc/<pid>/cmdline`; `apkstartd.service` usa `KillMode=process` para que scrcpy sobreviva al reinicio. Verificado con F-Droid abierto: el reinicio adoptó el mismo PID y `launch` no duplicó la ventana.
- **Ventana negra**: lock por package durante comprobación + `ensure_running` + spawn, y `operation` serializa el arranque del runtime. Se añadió wake/`stayon`/`screen_off_timeout` por ADB. Cinco `launch` concurrentes devolvieron el mismo PID y dejaron un solo scrcpy/sesión. Estado: mitigado; queda soak largo y evaluar force-stop/primer frame.
- **KDE Wayland**: `apkstart-engine/src/window.rs` carga un script KWin efímero que busca la ventana por `SDL_APP_ID`/título, la centra en `workspace.activeScreen.geometry` sin redimensionar y asigna `workspace.activeWindow`. Verificado con F-Droid en el monitor activo (1920,0), centrado y con foco. GNOME/Hyprland pendientes.
- **Metadatos**: activity principal por activity declarada + alias `targetActivity`; F-Droid pasa de `IconActivity` a `MainActivity`. Iconos: variante de máxima densidad y composición de adaptive icons bitmap; foreground vectorial sigue usando el fallback con inicial.
- **Gamepad UHID**: con el 8BitDo conectado y `gamepad_uhid=true`, Android enumera dos dispositivos UHID (`/sys/devices/virtual/misc/uhid/0006:045E:028E.*`) con clases KEYBOARD/GAMEPAD/JOYSTICK y ejes X/Y/Z/RZ/HAT + gatillos. Falta probar en un juego y la prueba audible del micrófono.
- **Límite encontrado**: `scrcpy 5.0.1` rechaza `--window-width/--window-height` junto a `--flex-display`; se retiraron esos flags. La persistencia real de tamaño/posición queda para el visor propio (Fase 3); en KDE solo se recentra y enfoca.
- **Verificación**: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace` (79 tests); prueba funcional con emulador, F-Droid, 5 launches concurrentes, adopción tras reinicio, KWin multi-monitor e icono/activity reales.

### 2026-11-30 — MVP ampliado: carpeta compartida, notificaciones, icons vectoriales, multimonitor y USB

- **Carpeta compartida**: `~/ApkStartShared` ↔ `/sdcard/ApkStartShared` por ADB (el kernel del emulador no expone 9p). Nueva tabla `shared_files` (SQLite v4) con firmas tamaño+mtime; push/pull cada 5 s, conflictos preservados como `*.conflict-AAAAMMDD-HHMMSS-guest.ext`, borrados mandados por el host y límite `shared_max_mb`. CLI `apkstart shared` y tarjeta en Integración.
- **Notificaciones**: `apkstartd` lee `dumpsys notification --noredact` cada 3 s, filtra apps registradas y publica en `org.freedesktop.Notifications` con Abrir/Descartar. Sin bridge APK; descarte con la transacción 8 de `INotificationManager`. Parser compartido en `apkstart-engine/src/notifications.rs`; primer poll solo siembra para no repetir avisos.
- **Adaptive icons vectoriales**: `apkstart-apk` convierte VectorDrawable a SVG y lo rasteriza con `resvg`. Soporta grupos, clip-paths, colores ARGB/referencias, gradientes lineales/radiales y `<aapt:attr>`. Probado con `io.github.ukpratik.lanternsudoku` (foreground vectorial + gradiente radial): PNG 512×512 con fondo `#1e2a47` y varias formas.
- **Multimonitor**: `window.rs` elige compositor. KWin (KDE Wayland/X11) mantiene el script; Hyprland usa `hyprctl -j monitors/clients`; Sway usa `swaymsg`; X11 usa `xdotool` + `xrandr`; GNOME Wayland queda como no-op documentado.
- **USB host**: listado por `/sys/bus/usb/devices` y `-usb-passthrough vendorid=…,productid=…,hostbus=…,hostport=…`. CLI `apkstart usb`, tarjeta en Periféricos y regla udev `packaging/udev/99-apkstart-usb.rules` (uaccess). Requiere reiniciar Android; pendiente de prueba física por permisos udev en este host.
- **UI**: Integración muestra carpeta compartida (abrir/sincronizar) y un interruptor de notificaciones; Periféricos muestra los USB configurados y un diálogo para conectarlos/desconectarlos con reinicio.
- **Base de datos**: migración 3→4 con `shared_files`; backup v3 en `/tmp/opencode/apkstart-v3.db` y pruebas de migración v1/v2→v4.
- **Verificación**: `cargo fmt --check`, clippy `-D warnings` (workspace, incluida la UI) y 111 tests verdes. Pruebas funcionales: push/pull/conflicto/borrado de la carpeta compartida con ADB; `Notify` real capturado con `dbus-monitor` al publicar una notificación; icono adaptive vectorial instalado como PNG 512×512 con 345 colores; F-Droid centrado y activo en el monitor `(1920,0)` con KWin. USB queda pendiente de prueba física: falta la regla udev en este host (sin sudo no se puede reclamar `/dev/bus/usb/*`), aunque el listado y el guardado de configuración están verificados.

### 2026-12-01 — Cierre MVP: ventana persistente, red, paquetes, GNOME y pruebas

- **Tamaño de ventana**: `window_state` se aplica al reabrir con `--window-width/--window-height` y sin `--flex-display` (scrcpy 5.0.1 los rechaza juntos). Se añadió `--no-window-aspect-ratio-lock` para que el tamaño no se deforme. KWin reporta el tamaño cliente por D-Bus `SetWindowStateJson` durante 5 min; Hyprland/Sway/X11 lo guardan al colocar. Verificado con F-Droid: 800×700 guardado, reabre con 800×700 y sin flex.
- **Red básica**: `http_proxy`/`dns_server` en `config.toml`, env `APKSTART_HTTP_PROXY`/`APKSTART_DNS_SERVER`, flags `-http-proxy`/`-dns-server`, CLI `apkstart network` y controles en la página Red. Vacío/`none` elimina la clave y hereda el host.
- **XAUTHORITY**: el daemon systemd no heredaba `XAUTHORITY`; el emulador fallaba con “Authorization required” al reiniciar el servicio. `display.rs` ahora busca el `xauth_*` más reciente en `XDG_RUNTIME_DIR` y lo pasa al emulador/scrcpy. Verificado con cold boot.
- **GNOME Wayland**: extensión ESM en `packaging/gnome-shell-extension` (`apkstart@omegai.github.io`) que escucha `window-created`, filtra `io.github.apkstart.*`, centra en el monitor activo, enfoca y reintenta ~10 s. Instalación por usuario con `bash install.sh`.
- **Paquetes y CI**: `packaging/debian/build-deb.sh` (staging + control/postinst/prerm, binarios, desktop, systemd/D-Bus, udev y binfmt), `packaging/arch/PKGBUILD`, `.github/workflows/ci.yml` (fmt/clippy/tests en Ubuntu con GTK) y `release.yml` (tag `v*` → release, `.deb` y tarball).
- **Detención de Android**: `stop` ya no espera a que ADB quede offline (podía tardar 60 s y dejar QEMU guardando el snapshot en segundo plano). Ahora busca el proceso QEMU por `/proc`, espera su salida real, limita la espera con `shutdown_timeout_secs` (20 s por defecto, `APKSTART_SHUTDOWN_TIMEOUT`) y fuerza SIGTERM/SIGKILL si se agota. Se añadió `RuntimeState::Stopping`; la UI muestra “Deteniendo…” inmediatamente y refresca el estado cada 2 s. Medido: 1–10 s según quickboot.
- **Pruebas**: `scripts/smoke-dbus.sh` arranca el daemon en un bus privado, con `XDG_DATA_HOME` aislado para que D-Bus no active el servicio instalado. `scripts/cold-boot.sh` valida KVM/arranque en frío y para el runtime con trap.
- **Verificación**: `cargo fmt --check`, clippy `-D warnings`, 131 tests verdes; cold boot real OK; smoke D-Bus OK; UI de Red arranca sin errores; YAML/shell/JS validados; ventana 800×700 reabierta correctamente; `-http-proxy`/`-dns-server` visibles en `/proc/<qemu>/cmdline`. El worker Mac ejecutó tests/clippy nativos sin GTK (168 s la primera vez, 26–30 s incrementales) y terminó OK; la UI GTK queda para CI Linux porque la Mac no tiene libadwaita. Release Linux reconstruido en 1m02s con 1 job y sin LTO.
- **Pendiente**: prueba física de USB (el 8BitDo no estaba presente y falta la regla udev), validar la extensión en GNOME real, probar `.deb` en un host con `dpkg-deb` y ejecutar el workflow de release con un tag. El `.deb` aún no está firmado.

### 2026-12-01 — Actualizaciones automáticas y release beta 0.1

- **Detección**: nuevo módulo `apkstart-core/src/update.rs` que consulta GitHub Releases con `curl`, compara semver (estable vs beta) y expone assets. `apkstart update --check [--json]` muestra versión actual, última, notas y assets.
- **Descarga/instalación**: `--download` baja el `.deb` o tarball a `~/.local/share/apkstart/updates`; `--install --yes` ejecuta `sudo apt-get install` solo en Debian/Ubuntu. En Arch/otras distros se indica usar el paquete o el instalador.
- **Aviso automático**: `apkstartd` comprueba a los 5 min del arranque y luego cada 24 h (`update_check_enabled`, default true). Si hay versión nueva, publica una notificación de escritorio y guarda `last_update_notified` para no repetirla.
- **Desinstalación**: nuevo `packaging/uninstall.sh` (instalado en `$PREFIX/lib/models-apk/uninstall.sh`) que para runtime/daemon, retira binarios, binfmt, udev, systemd/D-Bus y entradas de usuario; `--purge` borra datos/config. No toca `~/ApkStartShared`, SDK, AVD, emulador ni scrcpy. README y guía de instalación actualizados.
- **UI**: Acerca de pasa a “Estado actual” con tarjetas de actualizaciones, instalación, sesiones, ventana persistente, multimonitor, carpeta compartida, notificaciones, USB, red, periféricos, iconos, visor y compatibilidad. Incluye versión dinámica, botón “Buscar actualizaciones” y switch de aviso automático.
- **Release**: beta 0.1 (`v0.1.0-beta.1`), beta 0.2 (`v0.1.0-beta.2`) y beta 0.3 (`v0.1.0-beta.3`) publicadas. La 0.1 tardó 4m31s; la 0.2 falló una vez por un 503 del mirror de Ubuntu y el reintento terminó en 3m37s; la 0.3 terminó en 4m42s. El tarball de 0.3 incluye `install.sh`, `packaging/`, uninstaller y binarios en `target/release`, así que se instala en Arch/otros sin compilar. La beta 0.1 detectó la 0.2, descargó el `.deb` y la suma coincidió; la 0.2 detecta la 0.3. El aviso de escritorio del daemon se validará al reinstalar.

### 2026-12-01 — Compartir la Mac mini y el worker con compañeros

- **LAN:** la Mac quedó en Ethernet `192.168.184.58`; `devlink` se actualizó de `169.254.190.2` a esa IP y `macbuild ping/stats` vuelve a funcionar. El host tiene `eno1` en `192.168.184.65/23` con gateway `192.168.184.1`.
- **Skill compartible:** `tools/mac-build/` incluye `SKILL.md`, scripts, `devlink`, `mac-btop` y `SHARING.md`. Cada compañero copia la carpeta a `~/.config/opencode/skills/mac-build`, ejecuta `scripts/install.sh` y autoriza su propia clave `devlink` en la Mac.
- **Aislamiento:** cada compañero usa su identidad SSH y `MACBUILD_INSTANCE`/`--dest` únicos; la cola mantiene concurrencia 1. Los comandos se ejecutan como `smartautomata` sin sudo, así que el acceso debe limitarse a compañeros de confianza.
- **`mac-btop`:** actualizado a `192.168.184.58` (con `MAC_HOST` configurable); verificado por pseudo-terminal.

---

## 6. Bloqueos y riesgos activos

| Riesgo | Estado | Mitigación |
|---|---|---|
| RAM disponible (~4 GB) insuficiente para guest de 4 GB | Activo | Guest de 3 GB; cerrar aplicaciones; vigilar swap |
| AVD con partición de datos temporal | Resuelto | `doctor` detecta `disk.dataPartition.path=<temp>`; AVD de desarrollo corregido y persistente |
| Snapshot quickboot corrupto | Conocido | `APKSTART_COLD_BOOT=1` para arranque en frío; borrar snapshots si persiste |
| ADB compartido con el usuario | Resuelto | Servidor ADB propio en 5038 (`APKSTART_ADB_PORT`) |
| `sudo` con contraseña | Activo | Instalación local en `~/Android/Sdk`; paquetes del sistema cuando el usuario autorice |
| Input sintético en KDE Wayland | Activo | Validar manualmente; para automatizar, usar XWayland o cargar `uinput` con permiso |
| Identidad de ventana (`app_id`) única por app | Resuelto | `SDL_APP_ID=io.github.apkstart.<pkg>` + `.desktop` con el mismo nombre y `StartupWMClass` |
| Icono de alta resolución / adaptive icons | Resuelto | Densidad máxima, adaptive bitmap y VectorDrawable rasterizado con resvg (grupos, clip-paths y gradientes) |
| Timer de sincronización atado al binario | Resuelto en gran parte | El daemon hace el sync; el timer solo queda como respaldo si `apkstartd` no está. Repetir `setup` si se mueve el binario. |
| `./app.apk` requiere root y binfmt | Conocido | Script `packaging/binfmt/install.sh`; no se registró en esta sesión |
| Activity principal | Resuelto | Se prefiere MAIN+LAUNCHER y se resuelve el alias con `targetActivity`; F-Droid usa `MainActivity` |
| Daemon y D-Bus | Parcial | `sessions` v4 y adopción resueltas; smoke D-Bus automatizado; falta soak largo |
| Android 15+ endurece displays virtuales | Conocido | Fijar API 34; imagen Google APIs para permitir `adb root` |
| Imagen Play no redistribuible | Conocido | No empaquetar; descarga y aceptación por el usuario |
| `FLAG_SECURE` / DRM / anticheat | Conocido | Documentar; no prometer compatibilidad |
| GPU AMD con `-gpu host` | Por validar | Fallback `swiftshader_indirect`; medir |
| Ventana negra al abrir una app | Mitigado | Lock por package, runtime serializado y wake/stay-on; 5 launches concurrentes con un solo scrcpy. Queda soak largo |
| Instaladores y actualizaciones | Parcial | Beta 0.1/0.2 publicadas con `.deb`/tarball/checksums y `apkstart update --check`; faltan RPM, firma y rollback |
| Micrófono del host | Parcial | `-allow-host-audio` + `QEMU_AUDIO_IN_DRV=alsa`; falta prueba audible |
| Gamepad UHID | Parcial | Detector visual y UHID dentro de Android verificados con 8BitDo; falta prueba en un juego |
| Carpeta compartida | Nuevo | Sync ADB con baseline tamaño+mtime y conflictos; no detecta cambios con misma firma |
| Notificaciones | Nuevo | dumpsys + D-Bus; sin respuestas remotas ni cancelación de notificaciones sin tag |
| USB host | Parcial | `-usb-passthrough` + udev uaccess; falta prueba física con un dispositivo presente |
| Multimonitor | Resuelto con extensión GNOME | KWin, Hyprland, Sway y X11 nativos; GNOME Wayland usa la extensión de GNOME Shell |
| Actualizaciones | Resuelto (beta) | GitHub Releases + semver, aviso diario, descarga `.deb`/tarball y botón en Acerca de |
| Tamaño de ventana | Parcial | `window_state` sin flex-display; captura KWin 5 min y posición no persistida en Wayland |
