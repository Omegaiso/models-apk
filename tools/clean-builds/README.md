# clean-builds

Limpieza local de artefactos de compilación y cachés regenerables.

Por defecto **solo informa**: muestra qué ocupa y cuánto se puede liberar. No borra nada hasta que se usa `--apply`.

## Instalación

```bash
install -m 0755 tools/clean-builds/clean-builds.sh ~/.local/bin/clean-builds
```

## Uso

```bash
clean-builds                    # informe
clean-builds --verbose          # informe con los paths más grandes
clean-builds --apply            # limpieza interactiva
clean-builds --all --apply --yes
clean-builds --all --docker-volumes --apply --yes
```

Opciones principales:

- `--root DIR`: añade una raíz de proyectos (repetible). Por defecto mira `~/Documentos/repos`, `~/repos`, `~/src`, `~/Projects`, `~/dev` y `~/work`.
- `--all`: incluye `/tmp/opencode`, venvs de proyecto, `~/go/pkg/mod` y Docker.
- `--docker`: limpia build cache, contenedores parados, imágenes sin usar y redes. No toca contenedores activos.
- `--docker-volumes`: además borra los volúmenes Docker sin usar. Puede borrar datos de test.
- `--force`: continúa aunque detecte un build local activo.
- `--no-turpial`: no toca `~/.cache/turpial-trabajo`.

## Qué limpia

- **Rust**: `target/` de los proyectos y de los worktrees de Turpial; `~/.cargo/registry` y `~/.cargo/git`.
- **Node**: `node_modules/`, `.next/`, `.turbo/`, `.vite/`, `.parcel-cache/`, `.nuxt/`, `.svelte-kit/`; `~/.npm` y cachés de Playwright/Puppeteer/Electron.
- **Python**: `__pycache__/`, `.pytest_cache/`, `.mypy_cache/`, `.ruff_cache/`, `.tox/`, `.nox/`, `.hypothesis/`; `~/.cache/uv` y `~/.cache/pip`. Los venvs de proyecto solo con `--venvs`.
- **Go**: `~/.cache/go-build`; `~/go/pkg/mod` solo con `--go-modcache`.
- **Turpial**: `target-*`, `gobuild-*`, `herramientas`, `venv-*` y logs de build dentro de `~/.cache/turpial-trabajo`; los worktrees y el código se conservan.
- **Otros**: `~/.cache/yay`, Trivy, Mesa, sccache/ccache, `~/.cache/paac-trabajo`, `~/.cache/target-base`.
- **Docker**: según `--docker` y `--docker-volumes`.

## Qué NO toca

- Código fuente, `.git`, worktrees ni ramas.
- `~/.rustup`, `~/.cargo/bin`, toolchains de Rust.
- Android SDK/AVD, juegos, música, descargas ni archivos personales.
- Cachés de aplicaciones que no son de build (navegador, Orca, etc.).

## Seguridad

- Antes de borrar comprueba que no haya `cargo`, `rustc`, `npm`, `pnpm`, `yarn`, `pytest` o builds de Next/Vite activos. Si los hay, aborta salvo `--force`.
- Solo borra un `target/` si tiene `CACHEDIR.TAG`, `debug/`, `release/` o un target `wasm32-*`.
- Solo borra `node_modules/` si el directorio padre tiene `package.json` o un lockfile.
- Solo borra `.next/` si tiene `BUILD_ID` o el padre tiene `next.config.*`/`next` en `package.json`.
- Los archivos que pertenecen a root no se fuerzan: se reportan para que se borren con `sudo`.
- Cada ejecución deja un manifiesto en `~/.local/state/clean-builds/<fecha>.log` con las rutas y tamaños.

## Ejemplo de salida

```text
== Resumen de artefactos ==
Categoría                                Tamaño    Rutas
Rust target (repos)                        7.0G       12
Node node_modules                          2.4G        8
...
TOTAL archivos                            11.2G
```

## Nota

Este script es para el equipo local. Los builds y tests de los agentes deben ejecutarse en la Mac (`mac-build`/`macbuild`); este script solo recoge lo que haya quedado en local.
