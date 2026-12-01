# Paquete Arch Linux

`PKGBUILD` para `models-apk`. Compila desde el tarball de la etiqueta `_tag`
(`v<pkgver>`) y empaqueta los tres binarios y la integración de sistema.

## Requisitos

- `base-devel` (incluye `makepkg`).
- `cargo` y `rust` (están en `makedepends`).
- Dependencias de ejecución: `gtk4`, `libadwaita` y `sqlite`.

## Uso

```bash
cd packaging/arch
makepkg -si
```

`-s` instala las dependencias que falten y `-i` instala el paquete resultante.
Para construir sin instalar:

```bash
makepkg -f
sudo pacman -U models-apk-<version>-1-x86_64.pkg.tar.zst
```

## Actualizar la versión

1. Cambia `pkgver` y deja que `_tag="v${pkgver}"` apunte a la etiqueta publicada.
2. Regenera el checksum (el `SKIP` actual es solo para desarrollo local):

   ```bash
   updpkgsums
   ```

3. Revisa `makepkg --printsrcinfo > .SRCINFO` antes de publicar en AUR.

Si el empaquetado es local y no quieres descargar el tarball, también puedes
construir desde un checkout con `makepkg` sustituyendo `source` por la ruta local,
pero el `PKGBUILD` de release usa la etiqueta del repositorio.

## Contenido

- `/usr/bin/apkstart`, `/usr/bin/apkstartd`, `/usr/bin/apkstart-settings`.
- `/usr/share/applications/` (instalador de APK y Ajustes).
- `/usr/lib/systemd/user/apkstartd.service`.
- `/usr/share/dbus-1/services/org.apkstart.Manager1.service`.
- `/usr/lib/udev/rules.d/99-apkstart-usb.rules` (convención de Arch) y copia en
  `/usr/lib/models-apk/udev/`.
- `/usr/lib/models-apk/binfmt/` con `install.sh`, `uninstall.sh` y
  `models-apk.conf`.
- `/usr/share/licenses/models-apk/LICENSE`.

`post_install` registra `binfmt_misc` y recarga udev; `pre_remove` lo desregistra.
Después de instalar, cada usuario debe ejecutar una vez:

```bash
apkstart setup
```

## Limitaciones

- El paquete no incluye Android SDK, emulador ni scrcpy; se instalan aparte
  (`android-sdk`, `scrcpy` desde AUR/repos según la configuración del usuario).
- `sha256sums=('SKIP')` debe sustituirse por el hash real antes de publicar.
- La firma del paquete depende de la clave GPG del empaquetador
  (`makepkg --sign`); no se configura aquí.
