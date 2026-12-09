#!/usr/bin/env bash
# clean-builds — identifica y limpia artefactos de compilación locales.
#
# Por defecto NO borra nada: muestra qué ocupa y cuánto se puede liberar.
# Para borrar: --apply (pide confirmación) o --apply --yes.
#
# No toca código fuente, worktrees, ~/.rustup, ~/.cargo/bin, Android,
# juegos ni archivos personales. Solo artefactos y cachés regenerables.
set -euo pipefail

VERSION="1.0.0"
PROG="$(basename "$0")"
STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/clean-builds"
STAMP="$(date +%Y%m%d-%H%M%S)"
LOG="$STATE_DIR/$STAMP.log"
TURPIAL_CACHE="${TURPIAL_CACHE:-$HOME/.cache/turpial-trabajo}"

APPLY=0
ASSUME_YES=0
FORCE=0
VERBOSE=0
INCLUDE_TMP=0
DOCKER=0
DOCKER_VOLUMES=0
VENVS=0
GO_MODCACHE=0
TURPIAL=1

ROOTS=()
TMP_FILES=()
CAT_NAMES=()
CAT_FILES=()
CAT_KB=()

usage() {
  cat <<EOF
$PROG $VERSION — limpieza de artefactos de compilación locales

Uso:
  $PROG [opciones]

Por defecto solo identifica y muestra tamaños. No borra nada.

Opciones:
  --apply              Borra lo identificado (pide confirmación).
  --yes, -y            No pide confirmación (usar con --apply).
  --all                Incluye /tmp/opencode, venvs de proyecto, Go modcache y Docker.
  --root DIR           Añade una raíz de proyectos (repetible).
  --include-tmp        Incluye artefactos bajo /tmp/opencode.
  --docker             Limpia build cache, contenedores parados, imágenes sin usar y redes.
  --docker-volumes     Además borra volúmenes Docker sin usar (puede perder datos).
  --venvs              Incluye .venv/venv de proyectos (no por defecto).
  --go-modcache        Incluye ~/go/pkg/mod.
  --no-turpial         No toca ~/.cache/turpial-trabajo.
  --force              Continúa aunque haya builds locales activos.
  --verbose, -v        Muestra los paths más grandes por categoría.
  --help, -h           Muestra esta ayuda.

Variables:
  TURPIAL_CACHE        Ruta de la caché de Turpial.
  CLEAN_BUILD_ROOTS    Raíces separadas por ':'.

Ejemplos:
  $PROG                       # informe
  $PROG --verbose             # informe con detalle
  $PROG --apply               # limpieza interactiva
  $PROG --all --apply --yes   # limpieza completa segura
  $PROG --all --docker-volumes --apply --yes  # incluye volúmenes Docker

No toca código fuente, worktrees, toolchains ni archivos personales.
EOF
}

die()  { printf '%s: %s\n' "$PROG" "$*" >&2; exit 1; }
log()  { printf '%s\n' "$*" | tee -a "$LOG"; }
warn() { printf 'AVISO: %s\n' "$*" | tee -a "$LOG" >&2; }
section() { printf '\n== %s ==\n' "$*" | tee -a "$LOG"; }

human_kb() {
  local kb="${1:-0}"
  if command -v numfmt >/dev/null 2>&1; then
    numfmt --to=iec --suffix=B $((kb * 1024))
  else
    printf '%sK' "$kb"
  fi
}

make_tmp() {
  TMP_FILE="$(mktemp)"
  TMP_FILES+=("$TMP_FILE")
}

add_path() {
  printf '%s\0' "$1" >> "$2"
}

list_count() {
  local f="$1"
  [ -s "$f" ] || { printf '0\n'; return; }
  tr -cd '\0' < "$f" | wc -c | tr -d ' '
}

list_size_kb() {
  local f="$1"
  [ -s "$f" ] || { printf '0\n'; return; }
  xargs -0 -r du -sk < "$f" 2>/dev/null | awk '{s+=$1} END {printf "%.0f\n", s+0}'
}

list_show() {
  local f="$1" limit="${2:-5}"
  [ -s "$f" ] || return 0
  xargs -0 -r du -sh < "$f" 2>/dev/null | sort -h | tail -n "$limit" | sed 's/^/    /'
}

add_category() {
  local name="$1" f="$2" kb
  kb="$(list_size_kb "$f")"
  CAT_NAMES+=("$name")
  CAT_FILES+=("$f")
  CAT_KB+=("$kb")
  {
    printf '\n## %s (%s, %s rutas)\n' "$name" "$(human_kb "$kb")" "$(list_count "$f")"
    xargs -0 -r du -sh < "$f" 2>/dev/null | sort -h | tail -n 50
  } >> "$LOG"
}

is_rust_target() {
  local d="$1"
  [ -f "$d/CACHEDIR.TAG" ] && return 0
  [ -d "$d/debug" ] && return 0
  [ -d "$d/release" ] && return 0
  compgen -G "$d/wasm32-*" >/dev/null 2>&1 && return 0
  [ -f "$d/.rustc_info.json" ] && return 0
  return 1
}

is_node_modules() {
  local d="$1" p
  p="$(dirname "$d")"
  [ -f "$p/package.json" ] && return 0
  [ -f "$p/package-lock.json" ] && return 0
  [ -f "$p/pnpm-lock.yaml" ] && return 0
  [ -f "$p/yarn.lock" ] && return 0
  [ -f "$d/.package-lock.json" ] && return 0
  [ -d "$d/.bin" ] && return 0
  return 1
}

is_next_build() {
  local d="$1" p
  p="$(dirname "$d")"
  [ -f "$d/BUILD_ID" ] && return 0
  compgen -G "$p/next.config.*" >/dev/null 2>&1 && return 0
  [ -f "$p/package.json" ] && grep -q '"next"' "$p/package.json" 2>/dev/null && return 0
  return 1
}

is_project_root_for_venv() {
  local p="$1"
  [ -f "$p/pyproject.toml" ] || [ -f "$p/requirements.txt" ] || [ -f "$p/setup.py" ] || [ -f "$p/setup.cfg" ]
}

check_active_builds() {
  local active=() p line
  for p in cargo rustc npm pnpm yarn pytest go; do
    if pgrep -x "$p" >/dev/null 2>&1; then active+=("$p"); fi
  done
  while IFS= read -r line; do
    [ -n "$line" ] && active+=("$line")
  done < <(pgrep -af 'next build|vite build|npm run build|pnpm build|yarn build|tsc --build|pytest|go test' 2>/dev/null | grep -vF "$PROG" || true)

  if [ "${#active[@]}" -gt 0 ]; then
    warn "Hay procesos de build locales activos:"
    printf '  %s\n' "${active[@]}" | tee -a "$LOG" >&2
    if [ "$FORCE" -ne 1 ]; then
      die "espera a que terminen o usa --force"
    fi
    warn "--force: se continúa con builds activos"
  fi
}

collect_rust_repos() {
  make_tmp
  local out="$TMP_FILE" root d
  for root in "${ROOTS[@]}"; do
    while IFS= read -r -d '' d; do
      if is_rust_target "$d"; then
        add_path "$d" "$out"
      else
        warn "omitido (no parece target de Cargo): $d"
      fi
    done < <(find "$root" -xdev \( -name node_modules -o -name .next -o -name .venv -o -name venv \) -prune -o -type d -name target -prune -print0 2>/dev/null || true)
  done
  add_category "Rust target (repos)" "$out"
}

collect_rust_turpial() {
  [ "$TURPIAL" -eq 1 ] || return 0
  [ -d "$TURPIAL_CACHE" ] || return 0
  make_tmp
  local out="$TMP_FILE" d
  while IFS= read -r -d '' d; do
    add_path "$d" "$out"
  done < <(find "$TURPIAL_CACHE" -maxdepth 1 -type d -name 'target-*' -print0 2>/dev/null || true)
  while IFS= read -r -d '' d; do
    if is_rust_target "$d"; then
      add_path "$d" "$out"
    else
      warn "omitido (no parece target de Cargo): $d"
    fi
  done < <(find "$TURPIAL_CACHE" -xdev \( -name node_modules -o -name .next -o -name .venv -o -name venv \) -prune -o -type d -name target -prune -print0 2>/dev/null || true)
  add_category "Rust target (Turpial)" "$out"
}

collect_node_modules() {
  make_tmp
  local out="$TMP_FILE" root d
  for root in "${ROOTS[@]}"; do
    while IFS= read -r -d '' d; do
      case "$d" in */.next/*) continue ;; esac
      if is_node_modules "$d"; then
        add_path "$d" "$out"
      else
        warn "omitido (no parece node_modules de un proyecto): $d"
      fi
    done < <(find "$root" -xdev \( -name target -o -name .next -o -name .venv -o -name venv \) -prune -o -type d -name node_modules -prune -print0 2>/dev/null || true)
  done
  if [ "$TURPIAL" -eq 1 ] && [ -d "$TURPIAL_CACHE" ]; then
    while IFS= read -r -d '' d; do
      case "$d" in */.next/*) continue ;; esac
      if is_node_modules "$d"; then
        add_path "$d" "$out"
      else
        warn "omitido (no parece node_modules de un proyecto): $d"
      fi
    done < <(find "$TURPIAL_CACHE" -xdev \( -name target -o -name .next -o -name .venv -o -name venv \) -prune -o -type d -name node_modules -prune -print0 2>/dev/null || true)
  fi
  add_category "Node node_modules" "$out"
}

collect_node_builds() {
  make_tmp
  local out="$TMP_FILE" root d p
  for root in "${ROOTS[@]}"; do
    while IFS= read -r -d '' d; do
      if is_next_build "$d"; then
        add_path "$d" "$out"
      else
        warn "omitido (no parece .next de Next.js): $d"
      fi
    done < <(find "$root" -xdev \( -name target -o -name node_modules -o -name .venv -o -name venv \) -prune -o -type d -name .next -prune -print0 2>/dev/null || true)
    while IFS= read -r -d '' d; do
      p="$(dirname "$d")"
      [ -f "$p/package.json" ] && add_path "$d" "$out"
    done < <(find "$root" -xdev \( -name target -o -name node_modules -o -name .next -o -name .venv -o -name venv \) -prune -o -type d \( -name .turbo -o -name .vite -o -name .parcel-cache -o -name .nuxt -o -name .svelte-kit \) -prune -print0 2>/dev/null || true)
  done
  if [ "$TURPIAL" -eq 1 ] && [ -d "$TURPIAL_CACHE" ]; then
    while IFS= read -r -d '' d; do
      if is_next_build "$d"; then
        add_path "$d" "$out"
      else
        warn "omitido (no parece .next de Next.js): $d"
      fi
    done < <(find "$TURPIAL_CACHE" -xdev \( -name target -o -name node_modules -o -name .venv -o -name venv \) -prune -o -type d -name .next -prune -print0 2>/dev/null || true)
    while IFS= read -r -d '' d; do
      p="$(dirname "$d")"
      [ -f "$p/package.json" ] && add_path "$d" "$out"
    done < <(find "$TURPIAL_CACHE" -xdev \( -name target -o -name node_modules -o -name .next -o -name .venv -o -name venv \) -prune -o -type d \( -name .turbo -o -name .vite -o -name .parcel-cache -o -name .nuxt -o -name .svelte-kit \) -prune -print0 2>/dev/null || true)
  fi
  add_category "Node builds (.next, .turbo, ...)" "$out"
}

collect_python_caches() {
  make_tmp
  local out="$TMP_FILE" root d
  for root in "${ROOTS[@]}"; do
    while IFS= read -r -d '' d; do
      case "$d" in */venv-*) continue ;; esac
      add_path "$d" "$out"
    done < <(find "$root" -xdev \( -name target -o -name node_modules -o -name .next -o -name .venv -o -name venv \) -prune -o -type d \( -name __pycache__ -o -name .pytest_cache -o -name .mypy_cache -o -name .ruff_cache -o -name .tox -o -name .nox -o -name .hypothesis \) -prune -print0 2>/dev/null || true)
  done
  if [ "$TURPIAL" -eq 1 ] && [ -d "$TURPIAL_CACHE" ]; then
    while IFS= read -r -d '' d; do
      case "$d" in */venv-*) continue ;; esac
      add_path "$d" "$out"
    done < <(find "$TURPIAL_CACHE" -xdev \( -name target -o -name node_modules -o -name .next -o -name .venv -o -name venv \) -prune -o -type d \( -name __pycache__ -o -name .pytest_cache -o -name .mypy_cache -o -name .ruff_cache -o -name .tox -o -name .nox -o -name .hypothesis \) -prune -print0 2>/dev/null || true)
  fi
  add_category "Python caches" "$out"
}

collect_python_venvs() {
  [ "$VENVS" -eq 1 ] || return 0
  make_tmp
  local out="$TMP_FILE" root d p
  for root in "${ROOTS[@]}"; do
    while IFS= read -r -d '' d; do
      p="$(dirname "$d")"
      if is_project_root_for_venv "$p"; then
        add_path "$d" "$out"
      else
        warn "omitido (venv sin pyproject/requirements): $d"
      fi
    done < <(find "$root" -xdev \( -name target -o -name node_modules -o -name .next \) -prune -o -type d \( -name .venv -o -name venv \) -prune -print0 2>/dev/null || true)
  done
  add_category "Python venvs (proyectos)" "$out"
}

collect_cargo_caches() {
  make_tmp
  local out="$TMP_FILE" d
  for d in "$HOME/.cargo/registry" "$HOME/.cargo/git"; do
    [ -d "$d" ] && add_path "$d" "$out"
  done
  add_category "Cargo caches" "$out"
}

collect_node_caches() {
  make_tmp
  local out="$TMP_FILE" d
  for d in "$HOME/.npm" "$HOME/.cache/ms-playwright" "$HOME/.cache/puppeteer" "$HOME/.cache/electron" "$HOME/.cache/node-gyp" "$HOME/.cache/typescript" "$HOME/.cache/eslint"; do
    [ -d "$d" ] && add_path "$d" "$out"
  done
  add_category "Node/npm caches" "$out"
}

collect_python_global_caches() {
  make_tmp
  local out="$TMP_FILE" d
  for d in "$HOME/.cache/uv" "$HOME/.cache/pip"; do
    [ -d "$d" ] && add_path "$d" "$out"
  done
  add_category "Python/uv/pip caches" "$out"
}

collect_go_caches() {
  make_tmp
  local out="$TMP_FILE" d
  for d in "$HOME/.cache/go-build"; do
    [ -d "$d" ] && add_path "$d" "$out"
  done
  if [ "$GO_MODCACHE" -eq 1 ] && [ -d "$HOME/go/pkg/mod" ]; then
    add_path "$HOME/go/pkg/mod" "$out"
  fi
  add_category "Go caches" "$out"
}

collect_other_caches() {
  make_tmp
  local out="$TMP_FILE" d
  for d in "$HOME/.cache/yay" "$HOME/.cache/trivy" "$HOME/.cache/mesa_shader_cache" "$HOME/.cache/sccache" "$HOME/.cache/ccache" "$HOME/.cache/zig" "$HOME/.cache/paac-trabajo" "$HOME/.cache/target-base"; do
    [ -d "$d" ] && add_path "$d" "$out"
  done
  add_category "Otras cachés de build" "$out"
}

collect_turpial_misc() {
  [ "$TURPIAL" -eq 1 ] || return 0
  [ -d "$TURPIAL_CACHE" ] || return 0
  make_tmp
  local out="$TMP_FILE" d
  while IFS= read -r -d '' d; do add_path "$d" "$out"; done < <(find "$TURPIAL_CACHE" -maxdepth 1 -type d \( -name 'gobuild-*' -o -name 'venv-*' -o -name 'herramientas' \) -print0 2>/dev/null || true)
  while IFS= read -r -d '' d; do add_path "$d" "$out"; done < <(find "$TURPIAL_CACHE" -maxdepth 1 -type f -name 'build_*.log' -print0 2>/dev/null || true)
  add_category "Turpial varios (Go, venvs, tools, logs)" "$out"
}

collect_tmp() {
  [ "$INCLUDE_TMP" -eq 1 ] || return 0
  [ -d /tmp/opencode ] || return 0
  make_tmp
  local out="$TMP_FILE" d
  while IFS= read -r -d '' d; do add_path "$d" "$out"; done < <(find /tmp/opencode -xdev -type d \( -name node_modules -o -name .next -o -name target -o -name .venv -o -name 'venv*' -o -name __pycache__ -o -name .pytest_cache \) -prune -print0 2>/dev/null || true)
  add_category "Temporales /tmp/opencode" "$out"
}

print_report() {
  section "Resumen de artefactos"
  local total=0 i kb count
  printf '%-38s %10s %8s\n' "Categoría" "Tamaño" "Rutas" | tee -a "$LOG"
  for i in "${!CAT_NAMES[@]}"; do
    kb="${CAT_KB[$i]}"
    count="$(list_count "${CAT_FILES[$i]}")"
    printf '%-38s %10s %8s\n' "${CAT_NAMES[$i]}" "$(human_kb "$kb")" "$count" | tee -a "$LOG"
    total=$((total + kb))
    if [ "$VERBOSE" -eq 1 ] && [ "$kb" -gt 0 ]; then
      list_show "${CAT_FILES[$i]}" 5 | tee -a "$LOG"
    fi
  done
  printf '%-38s %10s\n' "TOTAL archivos" "$(human_kb "$total")" | tee -a "$LOG"

  if [ "$DOCKER" -eq 1 ] || [ "$DOCKER_VOLUMES" -eq 1 ]; then
    section "Docker"
    if docker info >/dev/null 2>&1; then
      docker system df | tee -a "$LOG"
      docker ps --format '  activo: {{.Names}} ({{.Image}})' | tee -a "$LOG"
      if [ "$DOCKER_VOLUMES" -eq 1 ]; then
        warn "--docker-volumes borrará todos los volúmenes no usados, incluidos datos de test."
      fi
    else
      warn "Docker no está disponible"
    fi
  fi
}

apply_categories() {
  local i name f kb failed_total=0 failed p
  for i in "${!CAT_NAMES[@]}"; do
    name="${CAT_NAMES[$i]}"
    f="${CAT_FILES[$i]}"
    kb="${CAT_KB[$i]}"
    [ "$kb" -gt 0 ] || continue
    section "Borrando $name"
    if [ "$name" = "Go caches" ] && [ "$GO_MODCACHE" -eq 1 ] && command -v go >/dev/null 2>&1 && [ -d "$HOME/go/pkg/mod" ]; then
      go clean -modcache >/dev/null 2>&1 || true
    fi
    if ! xargs -0 -r rm -rf < "$f" 2>/dev/null; then :; fi
    failed=0
    while IFS= read -r -d '' p; do
      if [ -e "$p" ]; then
        failed=$((failed + 1))
        printf '  no se pudo borrar: %s\n' "$p" | tee -a "$LOG" >&2
      fi
    done < "$f"
    if [ "$failed" -gt 0 ]; then
      printf '  %s: %d rutas no borradas (permisos).\n' "$name" "$failed" | tee -a "$LOG" >&2
      failed_total=$((failed_total + failed))
    else
      printf '  %s: %s liberados (aprox.)\n' "$name" "$(human_kb "$kb")" | tee -a "$LOG"
    fi
  done
  if [ "$failed_total" -gt 0 ]; then
    warn "Quedaron $failed_total rutas sin borrar; probablemente requieren sudo. Revisa $LOG"
  fi
}

apply_docker() {
  [ "$DOCKER" -eq 1 ] || return 0
  section "Docker: limpieza"
  if ! docker info >/dev/null 2>&1; then
    warn "Docker no está disponible"
    return 0
  fi
  docker container prune -f
  docker image prune -a -f
  docker builder prune -af
  docker network prune -f
  if [ "$DOCKER_VOLUMES" -eq 1 ]; then
    docker volume ls -q | xargs -r docker volume rm
  fi
  docker system df
}

main() {
  while (($#)); do
    case "$1" in
      --apply) APPLY=1 ;;
      --yes|-y) ASSUME_YES=1 ;;
      --all) INCLUDE_TMP=1; DOCKER=1; VENVS=1; GO_MODCACHE=1 ;;
      --include-tmp) INCLUDE_TMP=1 ;;
      --docker) DOCKER=1 ;;
      --docker-volumes) DOCKER=1; DOCKER_VOLUMES=1 ;;
      --venvs) VENVS=1 ;;
      --go-modcache) GO_MODCACHE=1 ;;
      --no-turpial) TURPIAL=0 ;;
      --force) FORCE=1 ;;
      --verbose|-v) VERBOSE=1 ;;
      --root)
        [ $# -ge 2 ] || die "--root necesita un directorio"
        ROOTS+=("$2")
        shift
        ;;
      --root=*) ROOTS+=("${1#*=}") ;;
      --help|-h) usage; exit 0 ;;
      *) die "opción desconocida: $1 (usa --help)" ;;
    esac
    shift
  done

  mkdir -p "$STATE_DIR"
  : > "$LOG"
  trap 'for f in "${TMP_FILES[@]:-}"; do [ -n "$f" ] && rm -f "$f"; done' EXIT

  # Raíces por defecto.
  local d
  for d in "$HOME/Documentos/repos" "$HOME/repos" "$HOME/src" "$HOME/Projects" "$HOME/dev" "$HOME/work"; do
    [ -d "$d" ] && ROOTS+=("$d")
  done
  if [ -n "${CLEAN_BUILD_ROOTS:-}" ]; then
    local -a extra_roots=()
    IFS=':' read -r -a extra_roots <<< "$CLEAN_BUILD_ROOTS"
    ROOTS+=("${extra_roots[@]}")
  fi

  # Deduplicar y conservar solo directorios existentes.
  local -A seen=()
  local normalized=() r
  for r in "${ROOTS[@]}"; do
    [ -n "$r" ] || continue
    [ -d "$r" ] || continue
    r="${r%/}"
    [ -n "${seen[$r]:-}" ] && continue
    seen[$r]=1
    normalized+=("$r")
  done
  ROOTS=("${normalized[@]}")

  check_active_builds

  section "Raíces de proyectos"
  if [ "${#ROOTS[@]}" -eq 0 ]; then
    warn "No hay raíces de proyectos; solo se limpiarán cachés globales."
  else
    printf '  %s\n' "${ROOTS[@]}" | tee -a "$LOG"
  fi
  log "Manifiesto: $LOG"

  collect_rust_repos
  collect_rust_turpial
  collect_node_modules
  collect_node_builds
  collect_python_caches
  collect_python_venvs
  collect_cargo_caches
  collect_node_caches
  collect_python_global_caches
  collect_go_caches
  collect_other_caches
  collect_turpial_misc
  collect_tmp

  print_report

  if [ "$APPLY" -eq 0 ]; then
    printf '\nModo informe: no se ha borrado nada.\n'
    printf 'Para borrar: %s --apply [--yes]\n' "$PROG"
    printf 'Para una limpieza completa segura: %s --all --apply --yes\n' "$PROG"
    printf 'Para incluir volúmenes Docker: %s --all --docker-volumes --apply --yes\n' "$PROG"
    printf 'Manifiesto: %s\n' "$LOG"
    return 0
  fi

  if [ "$ASSUME_YES" -ne 1 ]; then
    printf '\n¿Borrar los artefactos listados? [s/N] '
    read -r answer
    case "$answer" in
      s|S|y|Y|si|SI|sí|SÍ) ;;
      *) log "Cancelado."; return 0 ;;
    esac
  fi

  apply_categories
  apply_docker

  section "Hecho"
  df -h "$HOME" | tail -n 2
  log "Manifiesto: $LOG"
}

main "$@"
