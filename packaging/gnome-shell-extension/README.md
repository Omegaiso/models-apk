# Extensión de GNOME Shell para ApkStart

Extensión de GNOME Shell 45–48 que centra y enfoca en el monitor activo las
ventanas que abre scrcpy para cada app instalada con ApkStart
(`io.github.apkstart.<paquete>`).

UUID: `apkstart@omegai.github.io`

## Por qué existe

En GNOME Wayland ningún proceso externo puede mover ventanas de otra
aplicación. Por eso `apkstart-engine/src/window.rs` deja GNOME Wayland como
no-op: los helpers de KWin, Hyprland, Sway y X11 no sirven allí. Dentro del
propio Shell sí es posible, así que esta extensión escucha `window-created`,
detecta las ventanas de ApkStart y las coloca en el monitor activo.

## Requisitos

- GNOME Shell 45, 46, 47 o 48.
- Sesión de GNOME. El caso objetivo es **GNOME Wayland**.
- `gnome-extensions` (viene con `gnome-shell`) solo para activarla desde la
  consola; también se puede hacer desde la aplicación «Extensiones».
- No requiere root ni dependencias externas.

## Instalación

```bash
bash packaging/gnome-shell-extension/install.sh
```

Si el archivo tiene permiso de ejecución, también sirve
`packaging/gnome-shell-extension/install.sh`.

El script copia `metadata.json` y `extension.js` a:

```text
${XDG_DATA_HOME:-~/.local/share}/gnome-shell/extensions/apkstart@omegai.github.io/
```

Instalación manual equivalente:

```bash
mkdir -p ~/.local/share/gnome-shell/extensions/apkstart@omegai.github.io
cp packaging/gnome-shell-extension/metadata.json \
   packaging/gnome-shell-extension/extension.js \
   ~/.local/share/gnome-shell/extensions/apkstart@omegai.github.io/
```

## Activación

```bash
gnome-extensions enable apkstart@omegai.github.io
```

La primera vez es normal que GNOME Shell todavía no vea la extensión recién
copiada. Reinicia el Shell y repite el comando:

- **Wayland:** cierra sesión y vuelve a entrar.
- **X11:** pulsa `Alt+F2`, escribe `r` y pulsa Enter.

Verificación:

```bash
gnome-extensions info apkstart@omegai.github.io
```

Los errores de la extensión se ven en el diario de la sesión:

```bash
journalctl --user -b -o cat /usr/bin/gnome-shell | grep -i apkstart
```

## Cómo funciona

1. En `enable()` conecta `global.display` a `window-created` y recorre
   `global.get_window_actors()` para procesar también las ventanas ya abiertas.
2. Solo atiende ventanas cuyo `get_wm_class()` o `get_wm_class_instance()`
   empiece por `io.github.apkstart.`.
3. Espera a que la ventana tenga actor de compositor mapeado
   (`get_compositor_private()` y `actor.mapped`) y `get_frame_rect()` con ancho
   y alto mayores que cero. Si aún no los tiene, reintenta con
   `GLib.timeout_add` cada 250 ms durante unos 10 s.
4. Calcula el centro con el monitor activo de `global.display.get_current_monitor()`
   y `Main.layoutManager.monitors`, y mueve con `win.move_frame(true, x, y)`
   **sin cambiar el tamaño**. Después llama a `win.activate(global.get_current_time())`.
5. Un `Set` de ids evita mover dos veces la misma ventana. `disable()`
   desconecta la señal y cancela todos los timers pendientes.

APIs de GNOME usadas: `global.display` (`window-created`,
`get_current_monitor()`), `global.get_window_actors()`,
`global.get_current_time()`, `Meta.Window.get_id()`, `get_wm_class()`,
`get_wm_class_instance()`, `get_compositor_private()`, `get_frame_rect()`,
`move_frame()` y `activate()`, además de `Main.layoutManager.monitors`,
`Main.layoutManager.primaryMonitor`, `GLib.timeout_add()` y `GLib.source_remove()`.

## Limitaciones

- **Solo GNOME Shell.** En KDE/KWin, Hyprland, Sway y X11 el helper de
  `apkstart-engine` ya centra la ventana; allí esta extensión no es necesaria.
- **No mueve ventanas de otras aplicaciones.** Solo actúa sobre el prefijo
  `io.github.apkstart.`.
- **No cambia el tamaño, no maximiza ni restaura posiciones.** Solo centra en el
  momento de crearse la ventana (o al activar la extensión con ventanas ya
  abiertas). Si mueves la ventana después, o cambias de monitor, no la recoloca.
- Si activas la extensión también en GNOME X11, el helper Rust y la extensión
  pueden centrar la misma ventana al crearse. El resultado es el mismo y ninguno
  cambia el tamaño, pero el movimiento puede repetirse.
- El monitor se decide en el instante del centrado. Si mueves el puntero a otro
  monitor justo después de lanzar la app, la ventana puede quedarse en el
  monitor que estaba activo al mapearse.
- La extensión no empaqueta ni publica nada en extensions.gnome.org; está
  pensada para instalación local.

## Desinstalación

```bash
gnome-extensions disable apkstart@omegai.github.io
rm -rf ~/.local/share/gnome-shell/extensions/apkstart@omegai.github.io
```

Reinicia la sesión de GNOME para que el Shell olvide la extensión.
