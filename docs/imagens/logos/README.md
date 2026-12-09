# Logo de models-apk

Fuente original: [`logo.webp`](logo.webp) (2048×2048, fondo oscuro).

## Variantes

| Archivo | Uso |
|---|---|
| `logo.svg` | Vector con fondo oscuro. README y usos generales. |
| `logo-transparent.svg` | Vector sin fondo; para temas claros u oscuros. |
| `logo-mark.svg` | Marca recortada sin fondo; favicon o icono compacto. |
| `logo-512.png` … `logo-32.png` | PNG exactos desde el WebP original, con fondo. App y empaquetado. |
| `logo-transparent-512.png` | PNG sin fondo, recortado del original. |
| `logo-vector-512.png` | Render del SVG con fondo. |
| `logo-transparent-vector-512.png` | Render del SVG sin fondo. |
| `logo-mark-512.png` … `logo-mark-32.png` | Render de la marca recortada. |

`logo.svg`, `logo-transparent.svg` y `logo-mark.svg` son una recreación vectorial limpia.
Los PNG `logo-*.png` conservan la imagen original para no perder detalle en la app y en los iconos del escritorio.

## Dónde se usa

- `README.md`: `<picture>` con la marca sin fondo (`logo-mark.svg` y `logo-mark-512.png` de respaldo).
- `crates/apkstart-settings/assets/logo-mark-256.png`: marca embebida en la UI de Ajustes (cabecera y Acerca de).
- `packaging/icons/hicolor/*/apps/io.github.apkstart.png`: icono del escritorio y de la ventana (con fondo).
- `packaging/desktop/*.desktop.in`: `Icon=io.github.apkstart`.

## Regenerar

El SVG se generó con un script de geometría (engranaje, ventana, Android y circuitos).
Los PNG exactos se exportan del WebP original con ImageMagick; los renders vectoriales, con `rsvg-convert`.
