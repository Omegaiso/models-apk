---
name: mac-build
description: >
  Usa la Mac mini como worker remoto para compilar, testear y desplegar
  proyectos sin gastar RAM en este equipo. Úsala siempre que el usuario hable de
  compilar, build, frontend, backend, tests pesados, despliegue, deploy, cola de
  builds, Mac mini, worker remoto, compilación remota, o de evitar builds
  locales. También cuando haya que encolar varios frontends o sincronizar
  proyectos con la Mac. La cola vive en la Mac y limita la concurrencia (1 por
  defecto) para no saturarla.
allowed-tools: Bash(devlink:*), Bash(macbuild:*), Bash(ssh:*), Bash(rsync:*)
---

# Mac build worker

La Mac mini es el worker de compilación. Este equipo solo orquesta: sincroniza,
encola, espera y lee logs. La cola y el daemon viven en la Mac.

## Documentos de la skill

- `SKILL.md` (este archivo): política, flujo y reglas de uso.
- `README.md`: instalación, arquitectura y referencia humana.
- `references/deploy-recipes.md`: recetas de deploy.
- `references/troubleshooting.md`: diagnóstico.
- `scripts/`: implementación (`macbuild`, `macbuild-remote`, instaladores).

Los scripts son herramientas; las reglas de trabajo son las de este documento.
No ejecutes un script de build local solo porque existe: el contrato es que los
builds pesados pasan por la cola de la Mac.

## Regla de oro

No ejecutes builds pesados en este equipo. Van a la Mac y pasan por la cola:

- `npm run build`, `next build`, `vite build`, `pnpm build`
- `cargo build`, `cargo test`, `cargo clippy`
- `python -m build`, `pytest` pesado
- `docker build`, `vercel build`, `netlify build`

`devlink run` **no pasa por la cola**. Úsalo solo para sincronizar o para un
comando puntual muy pequeño. Para cualquier build, usa `macbuild submit`.

No lances tres frontends a la vez. La cola tiene **concurrencia 1** por defecto y
los trabajos esperan turno. Si el usuario pide cambiar la concurrencia, no lo
hagas sin confirmarlo: 3 builds de frontend a la vez pueden saturar la Mac.

## Comprobación inicial

```bash
devlink test macmini
macbuild ping
macbuild stats
```

Debe responder `devlink-ok · macmini · Darwin · arm64`, `daemon up` y recursos
sanos. Si `ping` falla, reinstala el worker con `macbuild install`.

## Flujo de build

1. Sincroniza y encola en un solo paso. Usa una carpeta remota única por
   instancia para que dos agentes no se pisen:

```bash
export MACBUILD_INSTANCE=agent1
macbuild submit frontend-a \
  --src ./frontend-a \
  --dest /tmp/macbuild/agent1/frontend-a \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build'
```

2. Consulta el estado:

```bash
macbuild status
macbuild status <ID>
```

3. Espera y lee el log:

```bash
macbuild wait <ID>
macbuild logs <ID> --follow
```

4. Si algo se cuelga:

```bash
macbuild cancel <ID>
```

`macbuild submit` devuelve el ID. Con `--json` devuelve un JSON limpio para
scripts. `macbuild wait` termina con el mismo exit code del build.

## Ejemplos

### Frontend Node (Vite, Next, React)

```bash
macbuild submit web \
  --src ./web \
  --dest /tmp/macbuild/agent1/web \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build'
```

- `node_modules/` se excluye por defecto; por eso `npm ci` se ejecuta en la Mac.
- Si el proyecto usa `pnpm` o `yarn`, cambia el comando:
  `pnpm install --frozen-lockfile && pnpm build`.
- Si el fuente ya trae `dist/`, añade `--exclude dist` para no sincronizarlo.
- Para variables de entorno, usa las credenciales/`.env` de la Mac o
  `--env CLAVE=VALOR`; no subas secretos al repo.

### Rust

```bash
macbuild submit api \
  --src ./api \
  --dest /tmp/macbuild/agent1/api \
  --delete --timeout 3600 \
  -- cargo test
```

`target/` se excluye y se conserva en la Mac, así los builds incrementales son
rápidos. Para release:

```bash
macbuild submit api-release \
  --src ./api \
  --dest /tmp/macbuild/agent1/api \
  --delete --timeout 3600 \
  -- cargo build --release
```

### Python

```bash
macbuild submit py \
  --src ./servicio \
  --dest /tmp/macbuild/agent1/servicio \
  --delete --timeout 3600 \
  -- sh -lc 'python3 -m venv .venv && . .venv/bin/activate && pip install -r requirements.txt && pytest'
```

`.venv/` se excluye; la Mac crea el suyo.

### Deploy

El deploy también se ejecuta en la Mac, no aquí. Ejemplos:

```bash
# Build + deploy con el script del proyecto
macbuild submit deploy-web \
  --src ./web \
  --dest /tmp/macbuild/agent1/web \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build && npm run deploy'

# Vercel/Netlify con credenciales ya configuradas en la Mac
macbuild submit deploy-vercel \
  --src ./web \
  --dest /tmp/macbuild/agent1/web \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build && vercel --prod'

# Artefactos: traerlos solo si los necesitas en este equipo
devlink sync macmini /tmp/macbuild/agent1/web/dist ./dist --pull
```

Mantén las credenciales de deploy en la Mac (Keychain, `.env` local o CLI
autenticada). No las sincronices al worker ni las pases por la cola salvo que
sea imprescindible. Más recetas en `references/deploy-recipes.md`.

## Cola y concurrencia

- La cola vive en `~/.local/share/macbuild` de la Mac.
- El daemon `com.smartautomata.macbuildd` corre con launchd y sobrevive
  reinicios.
- `concurrency=1` por defecto: un build a la vez. Los demás esperan.
- Orden: prioridad descendente y luego FIFO. `--priority 10` adelanta un trabajo.
- `--timeout` evita builds colgados; por defecto 1800 s.
- La RAM libre se comprueba antes de arrancar; si baja del mínimo, espera.
- Varias instancias comparten la misma cola: no hay coordinación local.

## Varias instancias

Cada instancia necesita su propia identidad `devlink` autorizada en la Mac (o
usar una identidad compartida de confianza) y la CLI `macbuild` instalada. La
cola es la misma para todas.

```bash
export MACBUILD_INSTANCE=agent2
macbuild submit frontend-b \
  --src ./frontend-b \
  --dest /tmp/macbuild/agent2/frontend-b \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build'
```

Reglas:

- Usa una `--dest` única por instancia y proyecto.
- No ejecutes `devlink run` para builds pesados: se saltaría la cola.
- No cambies la concurrencia a 3 sin permiso explícito.
- Etiqueta los trabajos con `--instance` (o `MACBUILD_INSTANCE`) para saber
  quién los envió.

## Consultas y diagnóstico

```bash
macbuild ping                 # daemon vivo
macbuild stats                # CPU, RAM, disco, cola
macbuild status               # cola, ejecutando, últimos
macbuild logs <ID> --tail 50
macbuild wait <ID>
macbuild doctor               # devlink + daemon
devlink discover              # servicios SSH en la LAN
devlink exec macmini -- sw_vers
```

## Instalación

La skill ya está instalada en este equipo. Para reinstalar la CLI o el worker:

```bash
~/.config/opencode/skills/mac-build/scripts/install.sh
# o solo el worker:
macbuild install --concurrency 1
```

El worker se instala en la Mac con `launchd`; no hay que arrancarlo a mano en
cada encendido.

## Troubleshooting

- `macbuild ping` → `daemon down`: `macbuild install`; revisa
  `~/Library/Logs/macbuildd.log` en la Mac.
- `devlink test` falla: revisa la clave en `~/.ssh/authorized_keys` (espacio
  entre `ssh-ed25519` y `AAA...`), permisos `700/600` y el grupo
  `com.apple.access_ssh`.
- Trabajo colgado: `macbuild status <ID>`, `macbuild logs <ID>`,
  `macbuild cancel <ID>`.
- Disco lleno: `macbuild clean --days 7`.
- RAM baja: `macbuild stats`; espera o cancela trabajos.
- La Mac se durmió: despiértala o usa `caffeinate` en el comando.
- Más detalle: `references/troubleshooting.md`.

## Referencias

- `README.md` — instalación, arquitectura y uso humano.
- `references/deploy-recipes.md` — deploy estático, Vercel/Netlify, Docker,
  preview por túnel y extracción de artefactos.
- `references/troubleshooting.md` — diagnóstico paso a paso.
