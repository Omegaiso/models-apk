<div align="center">

<picture>
  <source srcset="docs/imagens/logos/logo-mark.svg" type="image/svg+xml">
  <img src="docs/imagens/logos/logo-mark-512.png" alt="models-apk" width="180">
</picture>

# models-apk

**Tus aplicaciones Android, como aplicaciones nativas de Linux.**

Android 14 headless sobre KVM · una ventana Wayland por app · icono, menú y doble clic para instalar APK.
Sin Electron, sin Node y sin el escritorio Android.

[![MIT](https://img.shields.io/badge/licencia-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/Rust-1.95%2B-orange.svg)
![GTK4](https://img.shields.io/badge/UI-GTK4%20%2B%20libadwaita-4a86cf.svg)
![Android](https://img.shields.io/badge/Android-14%20(API%2034)-3ddc84.svg)
![Wayland](https://img.shields.io/badge/ventanas-Wayland-ffbc00.svg)

<img src="docs/images/inicio.png" alt="Pantalla de inicio de models-apk" width="860">

</div>

> **Estado:** MVP funcional en desarrollo activo. Sirve para usar apps Android concretas
> (F-Droid, clientes ligeros, utilidades) en el escritorio Linux. No es un emulador para
> juegos 3D ni pretende sustituir a un teléfono.

## Qué hace

- Arranca **Android 14 (API 34) x86_64** en un emulador headless con KVM.
- Abre **cada app en su propia ventana Wayland**, con título, icono y `app_id` propios.
- Instala APK **con doble clic** desde el navegador, con `./app.apk` o desde la terminal.
- Crea la entrada `.desktop`, el icono y la **categoría freedesktop** correcta.
- Sincroniza cada 15 s las apps instaladas dentro de Android (por ejemplo desde F-Droid).
- Ofrece una UI de ajustes con estado del runtime, apps, CPU/RAM/GPU, integración y logs.
- **Periféricos**: audio y portapapeles con scrcpy, cámara del host, micrófono del host y gamepad UHID, configurables y con botón **Probar** en cada tarjeta de Ajustes.
- **Probador de mando**: cinco siluetas (Xbox, Switch Pro, PS3, PS4 y PS5) con sticks, D-pad, gatillos, touchpad y botones en vivo; la silueta se elige desde la propia ventana.
- **Sesiones persistentes**: scrcpy se adopta tras reiniciar el daemon; la ventana se centra y enfoca en el monitor activo en KDE, Hyprland, Sway y X11.
- **Metadatos**: activity principal real, icono de máxima densidad y adaptive icons con foreground bitmap o vectorial (incluye gradientes).
- **Carpeta compartida**: `~/ApkStartShared` ↔ `/sdcard/ApkStartShared` por ADB, con conflictos sin sobrescritura silenciosa.
- **Notificaciones**: las apps registradas se reenvían al escritorio y se pueden abrir o descartar desde la notificación.
- **USB host**: pasa un dispositivo USB concreto al emulador (`-usb-passthrough`); requiere reiniciar Android.
- **Red básica**: proxy HTTP y DNS configurables con `apkstart network`.
- **Ventana persistente**: guarda el tamaño cliente y lo reaplica al reabrir (sin flex-display).
- **GNOME Wayland**: extensión de GNOME Shell para centrar/enfocar las ventanas.
- **Actualizaciones**: comprobación de GitHub Releases, aviso en el escritorio y `apkstart update --check`.

## Capturas

| Aplicaciones | Una app real en su ventana |
|---|---|
| <img src="docs/images/aplicaciones.png" alt="Aplicaciones instaladas"> | <img src="docs/images/app-fdroid.png" alt="F-Droid en una ventana Wayland" width="280"> |

| Recursos | Integración |
|---|---|
| <img src="docs/images/recursos.png" alt="CPU, RAM, GPU y procesos"> | <img src="docs/images/integracion.png" alt="MIME, binfmt, daemon y timer"> |

<img src="docs/images/perifericos.png" alt="Periféricos: cámara, micrófono, gamepad y audio" width="860">

<img src="docs/images/gamepad-skins.png" alt="Probador de mando con siluetas Xbox, Switch Pro, PS3, PS4 y PS5" width="760">

El probador lee `/dev/input/js*` sin bloquear y pinta el estado en vivo. La barra superior permite cambiar entre las cinco siluetas; los números de ejes y botones siguen siendo los crudos del dispositivo.

La página **Acerca de** incluye el estado actual: resuelto, parcial, pendiente y
limitaciones conocidas.

## Requisitos

| Recurso | Mínimo | Recomendado |
|---|---|---|
| Sistema | Linux x86_64 con `/dev/kvm` accesible | Igual, con virtualización activa |
| RAM del host | **8 GB** | **12–16 GB** (guest de 3 GB + emulador + escritorio) |
| CPU | 4 hilos | 6–8 hilos |
| Disco libre | **12 GB** | 20 GB (imagen del sistema + AVD de 6 GB + APKs) |
| GPU | OpenGL 3.3 / iGPU | GPU con VA-API (mejor decodificación) |
| Sesión | Wayland | KDE (probado), Hyprland/Sway/X11; GNOME Wayland vía extensión |
| SDK | Android SDK + imagen API 34 `google_apis` x86_64 | Igual |
| scrcpy | 5.x | 5.0.1 o superior |
| Webcam (opcional) | V4L2 (`/dev/video*`) | Para usar la cámara del host en Android |
| Mando (opcional) | Linux input/evdev | Gamepad reenviado por UHID |
| Compilar | Rust 1.95+, GTK4 y libadwaita | Igual |

Consumo medido en el host de desarrollo: guest de **3 GB**, emulador de **2,3–3,8 GiB RSS**,
scrcpy de **100–150 MiB** y **0,2–1,5 núcleos** según uso. El arranque con quickboot tarda
unos **10–20 s**; el primero en frío, **1–2 min**.

## Instalación

### Beta 0.3

Última release: [v0.1.0-beta.3](https://github.com/Omegaiso/models-apk/releases/tag/v0.1.0-beta.3)
(`.deb` amd64, tarball x86_64 y `SHA256SUMS`).

### Paquetes de distro

La beta publica `.deb` amd64, tarball portable y `SHA256SUMS`. Los paquetes RPM
y de repo Arch todavía no están publicados.

```bash
# Debian / Ubuntu / derivados
sudo apt install ./models-apk_*_amd64.deb

# Arch Linux y otras distros: tarball portable (sin compilar)
curl -fsSLO https://github.com/Omegaiso/models-apk/releases/download/v0.1.0-beta.3/models-apk-0.1.0-beta.3-x86_64-linux.tar.gz
tar xzf models-apk-0.1.0-beta.3-x86_64-linux.tar.gz
cd models-apk-0.1.0-beta.3-x86_64-linux
./install.sh

# Instalador universal: usa el tarball compilado del último release;
# solo compila desde fuente si no hay release utilizable.
curl -fsSL https://raw.githubusercontent.com/Omegaiso/models-apk/main/install.sh | sh
```

> El instalador universal verifica `SHA256SUMS` y ejecuta la instalación del
> sistema (pide sudo). Si el release no está disponible, clona `main` y compila.

### Desde el código (hoy)

```bash
git clone https://github.com/Omegaiso/models-apk.git
cd models-apk

# Dependencias de compilación
# Arch:            sudo pacman -S --needed base-devel rust gtk4 libadwaita
# Debian/Ubuntu:   sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev
# Fedora:          sudo dnf install gcc pkgconf-pkg-config gtk4-devel libadwaita-devel

./install.sh                     # compila si falta y llama a packaging/install.sh
# o, si ya compilaste:
# cargo build --release --locked && sudo packaging/install.sh
apkstart setup                   # integración del usuario actual (MIME + daemon)
apkstart doctor                  # comprueba KVM, SDK, AVD, scrcpy y Wayland
```

`packaging/install.sh` registra **automáticamente** `binfmt_misc` para que `./app.apk`
funcione; no hace falta pedirle al usuario un comando manual.

<details>
<summary><b>Preparar el SDK y el AVD (solo la primera vez)</b></summary>

```bash
export ANDROID_SDK_ROOT="$HOME/Android/Sdk"
# cmdline-tools y sdkmanager deben estar instalados en $ANDROID_SDK_ROOT/cmdline-tools/latest
sdkmanager --install \
  "platform-tools" "emulator" \
  "system-images;android-34;google_apis;x86_64"

avdmanager create avd \
  -n apkstart \
  -k "system-images;android-34;google_apis;x86_64" \
  -d pixel_7
```

Revisa `~/.android/avd/apkstart.avd/config.ini`:

```ini
hw.ramSize=3072
hw.cpu.ncore=4
hw.gpu.enabled=yes
hw.gpu.mode=host
disk.dataPartition.size=6G
userdata.useQcow2=yes
```

**Elimina** `disk.dataPartition.path=<temp>` si aparece: con esa línea los APK desaparecen
al reiniciar el emulador. `apkstart doctor` avisa de este problema.

Instala `scrcpy` 5.x desde tu distro o en `~/.local/opt/scrcpy`; si no está en `PATH`:

```bash
export APKSTART_SCRCPY="$HOME/.local/opt/scrcpy/usr/bin/scrcpy"
export APKSTART_SCRCPY_SERVER="$HOME/.local/opt/scrcpy/usr/share/scrcpy/scrcpy-server"
```

</details>

## Uso rápido

```bash
apkstart runtime start                 # arranca Android headless
apkstart install --launch app.apk      # instala y abre la app
apkstart launch org.fdroid.fdroid      # abre una app ya instalada
apkstart stop org.fdroid.fdroid        # cierra su ventana
apkstart sync                          # trae apps instaladas dentro de Android
apkstart peripherals                    # cámara, micrófono y gamepad
apkstart peripherals --camera-back webcam0
apkstart peripherals --test audio       # también: microphone, camera, gamepad, clipboard
apkstart runtime restart               # aplica cámara/micrófono
apkstart-settings                      # UI de ajustes
apkstart doctor                        # diagnóstico
```

También puedes hacer doble clic en un `.apk` descargado, ejecutar `./app.apk` o abrir la app
desde el menú de aplicaciones como cualquier programa de Linux.

## Cómo funciona

```mermaid
flowchart LR
    subgraph Host["Escritorio Linux"]
        UI["apkstart-settings<br/>GTK4 · libadwaita"]
        CLI["apkstart<br/>CLI"]
        D["apkstartd<br/>D-Bus org.apkstart.Manager1"]
        DB[("SQLite<br/>~/.local/share/apkstart")]
        DESK["Menú · .desktop<br/>iconos · MIME"]
        BINFMT["binfmt_misc<br/>./app.apk"]
    end

    subgraph Engine["Motor Android"]
        ADB["ADB dedicado<br/>:5038"]
        EMU["Android Emulator<br/>API 34 · KVM · headless"]
        SCR["scrcpy<br/>ventana Wayland"]
    end

    UI --> CLI
    CLI -->|D-Bus| D
    CLI -.->|fallback directo| ADB
    D --> DB
    D --> ADB --> EMU
    D --> SCR --> EMU
    SCR -->|SDL_APP_ID por app| DESK
    BINFMT --> CLI
```

- El **CLI** habla con `apkstartd` por D-Bus; si el daemon no está, cae al modo directo.
- El **daemon** es el dueño de las sesiones scrcpy, el runtime y la sincronización cada 15 s.
- **scrcpy** crea un display virtual de **552×984 a 215 dpi (411 dp)** y lo redimensiona con
  la ventana (`--flex-display`). El dpi queda fijo: al agrandar la ventana hay más columnas,
  no zoom.
- `SDL_APP_ID=io.github.apkstart.<package>` da a cada ventana su propia identidad Wayland,
  para que el compositor asocie icono, menú y agrupación.

Más detalle técnico: [arquitectura](docs/arquitectura.md) ·
[estructura](docs/estructura.md) · [dependencias](docs/dependencias.md).

## Problemas frecuentes

| Síntoma | Causa probable | Solución |
|---|---|---|
| `no se puede abrir /dev/kvm` | Usuario sin permiso sobre KVM | `sudo usermod -aG kvm $USER`, cerrar sesión y volver a entrar |
| `falta el AVD apkstart` | SDK/AVD sin preparar | Sigue el bloque “Preparar el SDK y el AVD” |
| `no se encontró scrcpy` | scrcpy fuera de `PATH` | Instálalo o define `APKSTART_SCRCPY` y `APKSTART_SCRCPY_SERVER` |
| Los APK desaparecen al reiniciar | Partición de datos temporal | Quita `disk.dataPartition.path=<temp>` del `config.ini` |
| La ventana de una app aparece **negra** | Carrera del display virtual / app ya en un display destruido (bug abierto) | Cierra la ventana y vuelve a abrirla; ver [bugs](docs/bugs.md#ventana-negra-al-abrir-una-app) |
| `./app.apk` da permiso denegado | `binfmt_misc` sin registrar | Ejecuta `sudo packaging/install.sh` o `apkstart setup` |
| No hay audio | PipeWire/PulseAudio o sesión sin audio | Comprueba `doctor`; prueba con otra app |
| La cámara sale negra | Webcam no seleccionada o en uso | Elige `webcam0` en Periféricos y reinicia Android |
| El gamepad no aparece | UHID no soportado o mando conectado después | Android 12+; conecta el mando y abre la app de nuevo |
| El micrófono no captura | Backend de audio del emulador | El proyecto usa ALSA para entrada; revisa `QEMU_AUDIO_IN_DRV` y PipeWire |
| Snapshot de arranque corrupto | Quickboot inválido | `APKSTART_COLD_BOOT=1 apkstart runtime start` |

Guía ampliada: [instalación y errores](docs/instalacion.md).

## Desinstalación

```bash
# 1. Detén Android y el daemon del usuario
apkstart runtime stop 2>/dev/null || true
systemctl --user disable --now apkstartd.service 2>/dev/null || true

# 2. Quita binarios, systemd/D-Bus, udev y binfmt
sudo packaging/uninstall.sh

# 3. Borra también datos, configuración e iconos del usuario
sudo packaging/uninstall.sh --purge
```

`--purge` no borra `~/ApkStartShared` (son tus archivos). Tampoco desinstala el
SDK de Android, el AVD, el emulador ni scrcpy.

Si instalaste desde un paquete:

```bash
sudo apt remove models-apk        # Debian/Ubuntu
sudo pacman -R models-apk         # Arch
```

El script instalado también queda en `/usr/local/lib/models-apk/uninstall.sh`.
## Documentación

| Documento | Contenido |
|---|---|
| [docs/README.md](docs/README.md) | Índice de la documentación técnica |
| [docs/arquitectura.md](docs/arquitectura.md) | Componentes, flujos, D-Bus, sesiones y decisiones |
| [docs/estructura.md](docs/estructura.md) | Árbol del repo, crates, esquema SQLite, rutas y variables |
| [docs/dependencias.md](docs/dependencias.md) | Dependencias Rust y del sistema, versiones y licencias |
| [docs/instalacion.md](docs/instalacion.md) | Instalación, AVD, binfmt, desinstalación y errores |
| [docs/bugs.md](docs/bugs.md) | Bugs encontrados, limitaciones asumidas y estado |
| [docs/actualizaciones.md](docs/actualizaciones.md) | Paquetes, CI, releases y actualizaciones |
| [docs/desarrollo.md](docs/desarrollo.md) | Compilar, tests, estilo y utilidades de desarrollo |
| [docs/plan-inicial/](docs/plan-inicial/) | Plan técnico original por fases |
| [docs/bitacora/bitacora.md](docs/bitacora/bitacora.md) | Historial de decisiones y progreso real |
| [tools/mac-build](tools/mac-build/) | Skill y cola para compilar en la Mac mini; ver `CONNECTION.md` y `SHARING.md` |

## Licencia

El código de models-apk es **MIT** (ver [LICENSE](LICENSE)). El Android Emulator, las
imágenes de Google y la traducción ARM son propietarios y **no se redistribuyen**: el usuario
instala el SDK y acepta sus licencias. `apk-info` y `scrcpy` son Apache-2.0; QEMU es GPL-2.0.

---

<div align="center">
Hecho para Linux, con Rust, GTK4 y Wayland.<br>
Si el proyecto te resulta útil, una estrella ayuda a que más gente lo encuentre.
</div>
