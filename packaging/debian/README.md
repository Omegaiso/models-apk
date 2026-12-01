# Paquete Debian/Ubuntu

Genera un `.deb` a partir de binarios ya compilados. El script no instala nada,
no necesita root y no ejecuta `postinst`/`prerm`: solo construye el paquete.

## Requisitos

- `dpkg-dev` (aporta `dpkg-deb`) y `dpkg` para detectar la arquitectura.
- Binarios compilados en el mismo entorno y arquitectura que el destino:

  ```bash
  cargo build --release --locked
  ```

- GTK4 >= 4.10 y libadwaita >= 1.4 en el sistema destino (el paquete declara esas
  versiones mínimas).

## Uso

```bash
# Salida por defecto: dist/models-apk_<version>_<arch>.deb
bash packaging/debian/build-deb.sh

# Rutas explícitas: [target/release] [salida]
bash packaging/debian/build-deb.sh target/release dist

# Sobrescribir versión y arquitectura detectadas
VERSION=0.2.0 DEB_ARCH=amd64 bash packaging/debian/build-deb.sh target/release dist
```

La versión se lee de `[workspace.package].version` en `Cargo.toml`; `VERSION`
tiene prioridad. La arquitectura sale de `dpkg --print-architecture` (o
`uname -m` si no hay `dpkg`); `DEB_ARCH` tiene prioridad.

## Instalación

```bash
sudo apt install ./dist/models-apk_0.1.0-beta.1_amd64.deb
```

Después, cada usuario ejecuta una vez:

```bash
apkstart setup
```

Eso registra el handler MIME por usuario y activa `apkstartd.service`. El paquete
ya registra `binfmt_misc` y la regla udev a nivel de sistema.

## Contenido del paquete

| Ruta | Contenido |
|---|---|
| `/usr/bin/apkstart` | CLI |
| `/usr/bin/apkstartd` | daemon D-Bus |
| `/usr/bin/apkstart-settings` | UI GTK4/libadwaita |
| `/usr/share/applications/` | instalador de APK y entrada de Ajustes |
| `/usr/lib/systemd/user/apkstartd.service` | servicio de usuario |
| `/usr/share/dbus-1/services/org.apkstart.Manager1.service` | activación D-Bus |
| `/etc/udev/rules.d/99-apkstart-usb.rules` | `uaccess` para USB host |
| `/usr/lib/models-apk/udev/` | copia de la regla udev |
| `/usr/lib/models-apk/binfmt/` | `install.sh`, `uninstall.sh`, `models-apk.conf` |
| `/usr/share/licenses/models-apk/LICENSE` | licencia MIT |

`postinst` recarga systemd de usuario (sin fallar si no hay sesión), registra
`binfmt_misc` con `/usr/lib/models-apk/binfmt/install.sh /usr/bin/apkstart` y
recarga udev. `prerm` desregistra binfmt en `remove`/`purge`.

## Dependencias del paquete

- `Depends`: `libc6`, `libgtk-4-1 (>= 4.10)`, `libadwaita-1-0 (>= 1.4)`.
- `Recommends`: `adb`, `scrcpy`.

El **Android SDK, el emulador y scrcpy no se empaquetan**: se instalan aparte.
El paquete tampoco fija el JDK ni el AVD; `apkstart doctor` comprueba el entorno.

## Limitaciones

- El `.deb` **no está firmado**. Para distribuirlo conviene firmarlo con
  `debsign`/`reprepro` y publicar el repositorio con su clave.
- El binario enlaza dinámicamente contra la glibc y las GTK del entorno donde se
  compiló. Un `.deb` generado en Ubuntu 24.04 no debe asumirse válido para
  Debian estable ni para otra arquitectura.
- El paquete es `amd64` en el flujo de release; para otras arquitecturas hay que
  compilar y ejecutar el script en esa arquitectura (`DEB_ARCH`).
