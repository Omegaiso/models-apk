# Empaquetado de models-apk

## Regla de instalación

**Toda instalación del proyecto debe registrar `binfmt_misc` automáticamente.** No se debe pedir al usuario que ejecute a mano:

```bash
sudo packaging/binfmt/install.sh /ruta/apkstart
```

El instalador local ya lo hace:

```bash
cargo build --release --locked
sudo packaging/install.sh            # /usr/local
PREFIX=/usr sudo packaging/install.sh # /usr
```

## Qué debe hacer un paquete de distro

1. Instalar los binarios `apkstart`, `apkstartd` y `apkstart-settings` (por ejemplo `/usr/bin/`).
2. Instalar `LICENSE`.
3. Instalar `packaging/binfmt/install.sh`, `models-apk.conf` y `uninstall.sh` en `/usr/lib/models-apk/binfmt/`.
4. Instalar `apkstartd.service` en `/usr/lib/systemd/user/`, la activación D-Bus en `/usr/share/dbus-1/services/` y el acceso a ajustes en `/usr/share/applications/io.github.apkstart.Settings.desktop` (el instalador local los genera desde `packaging/`).
5. Instalar `packaging/udev/99-apkstart-usb.rules` en `/etc/udev/rules.d/` y ejecutar `udevadm control --reload-rules && udevadm trigger --subsystem-match=usb`. Sin la regla `uaccess`, `-usb-passthrough` falla con permiso denegado.
6. En `postinst`/`post_install` ejecutar:
   ```bash
   /usr/lib/models-apk/binfmt/install.sh /usr/bin/apkstart
   ```
7. En `prerm`/`pre_remove` ejecutar:
   ```bash
   /usr/lib/models-apk/binfmt/uninstall.sh
   ```

El script de binfmt instala `/etc/binfmt.d/models-apk.conf` y `/usr/local/bin/apkstart-run`, y reinicia `systemd-binfmt.service`. Se ejecuta como root desde el gestor de paquetes.

## Desinstalación

El instalador deja `packaging/uninstall.sh` en `/usr/lib/models-apk/uninstall.sh`
(o `$PREFIX/lib/models-apk/uninstall.sh`) para instalaciones desde fuente.
Los paquetes de distro deben eliminar sus propios archivos desde el gestor y no
ejecutar este script desde `prerm` (podría borrar rutas que dpkg/rpm gestionan).
`--purge` borra los datos del usuario; sin flag se conservan.

## Integración por usuario

El registro MIME por defecto (`xdg-mime`) y el servicio `apkstartd` son por usuario. El paquete puede instalar el `.desktop` del handler en `/usr/share/applications/`, pero cada usuario debe ejecutar una vez:

```bash
apkstart setup
```

Eso registra el handler MIME, instala/activa `apkstartd.service` (D-Bus), retira el timer antiguo y sincroniza las apps ya instaladas. El daemon hace el sync cada 15 s.

## Verificación

```bash
cat /proc/sys/fs/binfmt_misc/models-apk
xdg-mime query default application/vnd.android.package-archive
systemctl --user status apkstartd.service
busctl --user call org.apkstart.Manager1 /org/apkstart/Manager1 org.apkstart.Manager1 GetVersion
```

## Paquetes de distribución

Desde un checkout con `target/release` ya compilado:

```bash
cargo build --release --locked
```

### Debian/Ubuntu (`.deb`)

```bash
bash packaging/debian/build-deb.sh                 # dist/models-apk_<version>_<arch>.deb
bash packaging/debian/build-deb.sh target/release dist
VERSION=0.2.0 DEB_ARCH=amd64 bash packaging/debian/build-deb.sh target/release dist
sudo apt install ./dist/models-apk_0.1.0-beta.3_amd64.deb
```

El script no necesita root y no ejecuta `postinst`/`prerm` al generar el paquete.
La versión se lee de `[workspace.package]` en `Cargo.toml`; `VERSION` y `DEB_ARCH`
permiten sobrescribirla. Detalle en [`debian/README.md`](debian/README.md).

### Arch Linux

```bash
cd packaging/arch
makepkg -si
```

El `PKGBUILD` usa la etiqueta `_tag="v${pkgver}"` del repositorio y `sha256sums`
queda como `SKIP` hasta ejecutar `updpkgsums`. Detalle en
[`arch/README.md`](arch/README.md).

### Release automático

`.github/workflows/release.yml` se dispara con etiquetas `v*`:

1. Instala GTK4/libadwaita y Rust 1.95 en `ubuntu-latest`.
2. Compila con `cargo build --release --locked`.
3. Genera el `.deb` con `bash packaging/debian/build-deb.sh target/release dist`.
4. Crea `dist/models-apk-<version>-x86_64-linux.tar.gz` con `apkstart`,
   `apkstartd`, `apkstart-settings`, `LICENSE` y `README.md`.
5. Sube los artefactos con `actions/upload-artifact` y publica el GitHub Release
   con `softprops/action-gh-release` (`permissions: contents: write`).

CI (`.github/workflows/ci.yml`) solo valida `fmt`, `clippy` y `test` en cada push
y PR; no publica artefactos en cada push.

Ninguno de los flujos firma los paquetes: el `.deb` y el tarball se publican sin
firma GPG. El SDK de Android, el emulador y scrcpy no se empaquetan.
