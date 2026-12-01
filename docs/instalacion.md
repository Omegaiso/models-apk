# Instalación y diagnóstico

## 1. Instalación desde fuente

```bash
git clone https://github.com/Omegaiso/models-apk.git
cd models-apk
./install.sh                           # compila en release si falta y pide sudo
# o: PREFIX=/usr sudo packaging/install.sh   (si ya compilaste)
```

También se puede instalar en una línea desde cualquier directorio:

```bash
curl -fsSL https://raw.githubusercontent.com/Omegaiso/models-apk/main/install.sh | sh
```

El instalador universal descarga el tarball compilado del último release,
verifica `SHA256SUMS` y ejecuta su installer. Si no hay release utilizable,
clona `main`, compila `target/release` con un solo job y sin LTO para no saturar
equipos con poca RAM. Para forzar el perfil completo desde fuente:

```bash
APKSTART_FULL_RELEASE=1 ./install.sh
```

En Arch también se puede instalar el tarball descargado:

```bash
curl -fsSLO https://github.com/Omegaiso/models-apk/releases/download/v0.1.0-beta.3/models-apk-0.1.0-beta.3-x86_64-linux.tar.gz
tar xzf models-apk-0.1.0-beta.3-x86_64-linux.tar.gz
cd models-apk-0.1.0-beta.3-x86_64-linux
./install.sh
```

`packaging/install.sh`:

1. instala `apkstart`, `apkstartd` y `apkstart-settings` en `$PREFIX/bin`;
2. instala `LICENSE`, las unidades de systemd y la activación D-Bus;
3. instala los `.desktop` del handler APK y de ajustes;
4. instala la regla udev de USB host (`99-apkstart-usb.rules`);
5. registra **automáticamente** `binfmt_misc` para `./app.apk`;
6. recuerda ejecutar `apkstart setup` como usuario.

Después, una vez por usuario:

```bash
apkstart setup
apkstart doctor
```

`setup` registra el handler MIME con `xdg-mime`, instala/activa
`apkstartd.service`, retira el timer antiguo y sincroniza las apps existentes.

## 2. SDK, emulador y AVD

El proyecto **no** descarga ni redistribuye el SDK de Google. Instálalo aparte:

```bash
export ANDROID_SDK_ROOT="$HOME/Android/Sdk"
# cmdline-tools en $ANDROID_SDK_ROOT/cmdline-tools/latest
sdkmanager --install \
  "platform-tools" "emulator" \
  "system-images;android-34;google_apis;x86_64"

avdmanager create avd \
  -n apkstart \
  -k "system-images;android-34;google_apis;x86_64" \
  -d pixel_7
```

### `config.ini` del AVD

Ruta: `~/.android/avd/apkstart.avd/config.ini`.

```ini
hw.ramSize=3072
hw.cpu.ncore=4
hw.gpu.enabled=yes
hw.gpu.mode=host
disk.dataPartition.size=6G
userdata.useQcow2=yes
```

**Crítico:** elimina cualquier línea

```ini
disk.dataPartition.path=<temp>
```

Si existe, la partición de datos es temporal y los APK instalados desaparecen al
reiniciar el emulador. `apkstart doctor` comprueba y avisa.

El primer arranque de un AVD nuevo es en frío. A partir de ahí se usa quickboot
(snapshot) para conservar apps y datos. `APKSTART_COLD_BOOT=1` fuerza un arranque
en frío para recuperación; si el snapshot está corrupto, borra
`~/.android/avd/apkstart.avd/snapshots/`.

## 3. scrcpy

Instala scrcpy 5.x desde la distro. Si usas una copia local:

```bash
export APKSTART_SCRCPY="$HOME/.local/opt/scrcpy/usr/bin/scrcpy"
export APKSTART_SCRCPY_SERVER="$HOME/.local/opt/scrcpy/usr/share/scrcpy/scrcpy-server"
```

Ponlas en `~/.config/apkstart/config.toml` si no quieres exportarlas en cada
sesión:

```toml
scrcpy_path = "/home/tu-usuario/.local/opt/scrcpy/usr/bin/scrcpy"
scrcpy_server_path = "/home/tu-usuario/.local/opt/scrcpy/usr/share/scrcpy/scrcpy-server"
```

## 4. Verificación

```bash
apkstart doctor
apkstart runtime start
apkstart install --launch /ruta/app.apk
```

Comprobaciones manuales:

```bash
# El servidor ADB del proyecto es el 5038, no el 5037 del usuario
ANDROID_ADB_SERVER_PORT=5038 adb devices

# Daemon y D-Bus
systemctl --user status apkstartd.service
busctl --user call org.apkstart.Manager1 /org/apkstart/Manager1 \
  org.apkstart.Manager1 GetVersion
# KillMode=process: al reiniciar apkstartd, scrcpy sobrevive y se adopta.
# El servicio limita daemon+emulador+scrcpy a 5G para proteger el escritorio.

# Handler MIME de APK
xdg-mime query default application/vnd.android.package-archive

# binfmt de ./app.apk
cat /proc/sys/fs/binfmt_misc/models-apk

# Logs
tail -f ~/.local/state/apkstart/emulator.log
tail -f ~/.local/state/apkstart/sessions/org.fdroid.fdroid.log
journalctl --user -u apkstartd -f
```

## 5. Periféricos

La cámara, el micrófono y el gamepad se configuran desde **Ajustes → Periféricos**
o por CLI:

```bash
apkstart peripherals                     # estado detectado
apkstart peripherals --json              # para la UI
apkstart peripherals --camera-back webcam0
apkstart peripherals --camera-front none
apkstart peripherals --host-audio on
apkstart peripherals --gamepad off
apkstart runtime restart                 # aplica cámara y micrófono
```

Cada tarjeta de **Ajustes → Periféricos** tiene un botón **Probar**, y las mismas
pruebas están en el CLI:

```bash
apkstart peripherals --test audio       # tono en la salida del host
apkstart peripherals --test microphone  # graba 2 s y los reproduce
apkstart peripherals --test camera      # abre la app Camera de Android
apkstart peripherals --test gamepad     # lee eventos del mando del host (6 s)
apkstart peripherals --test clipboard   # copia un texto para pegar en Android
```

Las pruebas de audio y micrófono verifican el **host** (PipeWire/PulseAudio); la
cámara y el gamepad permiten comprobar el camino hacia Android. La prueba de
portapapeles copia un texto en el host para pegarlo con Ctrl+V en la app Android.

- **Cámara**: `emulator -webcam-list` muestra las webcams disponibles
  (`webcam0`, `webcam1`, …). El modo `emulated` usa la escena falsa del emulador.
  Una webcam no puede usarse simultáneamente como trasera y frontal.
- **Micrófono**: el emulador arranca con `-allow-host-audio` y
  `hw.audioInput=yes`. Si el driver `pa` del emulador falla con PipeWire, el
  proyecto define `QEMU_AUDIO_IN_DRV=alsa`; puedes sobreescribirlo en el entorno
  del daemon (`systemctl --user edit apkstartd`).
- **Gamepad**: scrcpy lo reenvía como HID virtual (`--gamepad=uhid`, Android 12+).
  Conecta el mando antes de abrir la app; se aplica a la próxima ventana.
- **Audio/portapapeles**: scrcpy captura el audio de salida y sincroniza el
  portapapeles; no requieren configuración.

La configuración se guarda en `~/.config/apkstart/config.toml`:

```toml
camera_back = "emulated"
camera_front = "none"
host_audio_input = true
gamepad_uhid = true

shared_enabled = true
shared_dir = "~/ApkStartShared"
shared_guest_dir = "/sdcard/ApkStartShared"
shared_max_mb = 256
notifications_enabled = true
# http_proxy = "http://localhost:8080"
# dns_server = "1.1.1.1"

# [[usb_passthrough]]
# vendor_id = "2dc8"
# product_id = "310a"
# bus = "6"
# port = "1.4.1.4"
```

## 5.1. Red, carpeta compartida, notificaciones y USB

**Red básica.** Proxy HTTP y DNS del emulador:

```bash
apkstart network --json
apkstart network --proxy http://localhost:8080 --dns 1.1.1.1
apkstart network --proxy none --dns none
```

Los flags se aplican al arrancar Android (`-http-proxy`, `-dns-server`). La VPN,
puertos y LAN/mDNS avanzados siguen fuera del MVP.

**Carpeta compartida.** El daemon sincroniza `~/ApkStartShared` con
`/sdcard/ApkStartShared` cada 5 s usando ADB:

```bash
apkstart shared --open          # abre la carpeta del host
apkstart shared --sync          # fuerza una pasada
apkstart shared --json          # estado + reporte
apkstart shared --dir ~/Compartido --enable on
```

Los conflictos se conservan como `archivo.conflict-AAAAMMDD-HHMMSS-guest.ext` (UTC).
El host manda en los borrados. `shared_max_mb` (256 por defecto) omite archivos
grandes. La configuración se guarda en `config.toml` (`shared_enabled`,
`shared_dir`, `shared_guest_dir`, `shared_max_mb`).

**Notificaciones.** Las apps registradas se publican en el escritorio con acciones
Abrir/Descartar:

```bash
apkstart notifications --enable on|off
apkstart notifications --list          # todas las activas, para depurar
apkstart notifications --json
```

El daemon sondea Android cada 3 s. No hay bridge APK; se usa `dumpsys
notification --noredact`. Las notificaciones de paquetes no registrados se
ignoran para no llenar el escritorio con avisos del sistema.

**USB host.** Lista y pasa un dispositivo concreto:

```bash
apkstart usb --json
apkstart usb --attach 2dc8:310a --restart
apkstart usb --detach 2dc8:310a --restart
apkstart usb --clear
```

`packaging/install.sh` instala `99-apkstart-usb.rules` (uaccess). Si instalaste
con anterioridad, ejecuta `sudo packaging/install.sh` o copia la regla y
`sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=usb`.
El host pierde el dispositivo mientras está pasado a Android y hace falta
reiniciar el runtime para aplicar cambios.

**GNOME Wayland.** GNOME no permite mover ventanas externas. Instala la extensión
una vez por usuario:

```bash
bash packaging/gnome-shell-extension/install.sh
gnome-extensions enable apkstart@omegai.github.io
```

En Wayland hay que cerrar sesión y volver a entrar para que GNOME Shell cargue la
extensión. En KDE, Hyprland, Sway y X11 no hace falta.

**Actualizaciones.** El daemon comprueba GitHub Releases al arrancar (5 min) y
cada 24 h; si hay una versión nueva, publica una notificación de escritorio. La
comprobación manual:

```bash
apkstart update --check
apkstart update --check --json
apkstart update --download       # baja .deb o tarball
apkstart update --install --yes  # solo Debian/Ubuntu
```

El aviso automático se desactiva con `update_check_enabled = false` o
`APKSTART_UPDATE_CHECK=off`. La instalación automática solo está soportada para
`.deb`; en Arch usa el PKGBUILD y en el resto, el tarball/instalador.

## 5.2. Paquetes de distribución

El release de GitHub genera un `.deb` y un tarball portable. Para construirlos
localmente:

```bash
cargo build --release --locked
bash packaging/debian/build-deb.sh
# Arch:
cd packaging/arch && makepkg -si
```

El `.deb` instala binarios, `.desktop`, systemd/D-Bus, la regla udev y binfmt;
el `postinst` registra binfmt y recarga udev. Los paquetes no están firmados
todavía.

## 6. `./app.apk` y doble clic

- El `.desktop` del handler usa `Exec=apkstart install --launch %f` y
  `Terminal=true` para mostrar el progreso.
- `binfmt_misc` registra el APK como ejecutable con el wrapper
  `/usr/local/bin/apkstart-run`, que llama al CLI **como el usuario**.
- En una instalación completa el registro es automático. Para desarrollo:

```bash
sudo packaging/binfmt/install.sh /ruta/a/target/debug/apkstart
chmod +x app.apk
./app.apk
```

Si el APK no tiene permiso de ejecución, `chmod +x` es necesario. No ejecutes el
instalador como root para lanzar apps: el wrapper baja privilegios.

## 7. Desinstalación

```bash
# 1. Integración de usuario: runtime y daemon
apkstart runtime stop 2>/dev/null || true
systemctl --user disable --now apkstartd.service 2>/dev/null || true

# 2. Integración de sistema (binarios, binfmt, udev, systemd/D-Bus)
sudo packaging/uninstall.sh

# 3. Opcional: datos, configuración, iconos y entradas de usuario
sudo packaging/uninstall.sh --purge
```

`packaging/uninstall.sh` también queda instalado como
`/usr/local/lib/models-apk/uninstall.sh`. No borra `~/ApkStartShared` ni el
SDK/AVD/emulador/scrcpy.

Si instalaste desde un paquete:

```bash
sudo apt remove models-apk        # Debian/Ubuntu
sudo pacman -R models-apk         # Arch
```

Los paquetes de distro deben ejecutar el hook de binfmt en `postinst` y
`prerm`; ver [`packaging/README.md`](../packaging/README.md).

## 8. Errores y resolución

| Error / síntoma | Causa | Solución |
|---|---|---|
| `no se puede abrir /dev/kvm` | Permisos o virtualización desactivada | `ls -l /dev/kvm`; `sudo usermod -aG kvm $USER`; reiniciar sesión; comprobar VT-x/AMD-V en la BIOS. |
| `falta el AVD apkstart` | AVD no creado | Sección 2; `avdmanager list avd`. |
| `no se encontró scrcpy` | Ruta incorrecta | `APKSTART_SCRCPY`/`APKSTART_SCRCPY_SERVER` o instalarlo en `PATH`. |
| `scrcpy terminó al arrancar` | scrcpy-server incompatible, ADB o codec | Revisar el log de la sesión; usar scrcpy 5.x y su server. |
| Apps desaparecen al reiniciar | `disk.dataPartition.path=<temp>` | Quitarlo del `config.ini`; `doctor`. |
| Arranque eterno / snapshot corrupto | Quickboot inválido | `APKSTART_COLD_BOOT=1 apkstart runtime start`; borrar snapshots. |
| `adb devices` no ve el emulador | Puerto ADB equivocado | Usar `ANDROID_ADB_SERVER_PORT=5038`. |
| Ventana negra al abrir una app | Bug abierto (display virtual / carrera de sesión) | Cerrar la ventana y reabrir; ver [bugs.md](bugs.md#ventana-negra-al-abrir-una-app). |
| `./app.apk: permiso denegado` | binfmt sin registrar o sin `chmod +x` | `sudo packaging/install.sh`; `chmod +x`. |
| Sin audio | PipeWire/PulseAudio o sesión muda | Probar `apkstart doctor`; revisar el log de scrcpy; comprobar el mezclador. |
| La ventana se abre en otro monitor | Composición/ventana aún sin mapear | En KDE, Hyprland, Sway y X11 el helper la recentra; en GNOME Wayland instala la extensión de `packaging/gnome-shell-extension`. |
| La cámara sale negra | Webcam no seleccionada o en uso | `apkstart peripherals --camera-back webcam0` y `runtime restart`. |
| El micrófono no captura | Backend de audio del emulador | Revisar `QEMU_AUDIO_IN_DRV=alsa`; probar otra fuente en PipeWire. |
| El gamepad no aparece | UHID o mando no visible | Android 12+; conectar antes de abrir la app; usa **Probar mando**. |
| Android tarda en detenerse | QEMU guarda el snapshot de quickboot | Es normal unos segundos; la UI muestra “Deteniendo…”. Si supera `APKSTART_SHUTDOWN_TIMEOUT` (20 s), se fuerza el cierre. |
| USB host falla con permiso denegado | Falta la regla udev uaccess | `sudo packaging/install.sh` o instalar `99-apkstart-usb.rules`; reconectar el dispositivo. |
| La notificación no aparece en el escritorio | App no registrada, puente apagado o sin daemon | `apkstart notifications --list`; `apkstart notifications --enable on`; `systemctl --user status apkstartd`. |
| Conflicto de carpeta compartida | Cambiaron host y Android a la vez | Buscar `*.conflict-*-guest.*`; el original conserva la versión del host. |
| UI de ajustes no abre | Falta GTK/libadwaita o el binario | `cargo build -p apkstart-settings`; ejecutar desde terminal para ver el error. |

Para un informe de bug, adjunta:

```bash
apkstart doctor > doctor.txt
apkstart export-log
journalctl --user -u apkstartd -n 200 --no-pager
```
