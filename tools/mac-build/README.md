# mac-build

Skill y herramientas para usar la **Mac mini como worker de builds, tests y
despliegues**. La Mac ejecuta el trabajo pesado; este equipo solo sincroniza,
encola y consulta. La cola limita la concurrencia para no saturarla.

## Componentes

```
~/.config/opencode/skills/mac-build/
├── SKILL.md                     # instrucciones para agentes
├── README.md                    # este documento
├── CONNECTION.md                # onboarding de un compañero (incluye WSL)
├── SHARING.md                   # claves y seguridad para compartir la Mac
├── scripts/
│   ├── devlink                  # CLI SSH/identidad del cliente
│   ├── macbuild                 # CLI Linux (submit/status/logs/wait/...)
│   ├── macbuild-remote          # CLI + daemon macOS (cola)
│   ├── install-mac.sh           # instalación launchd en la Mac
│   ├── install.sh               # instala devlink + macbuild en el cliente
│   └── mac-btop                 # monitor btop de la Mac por SSH
├── references/
│   ├── deploy-recipes.md
│   └── troubleshooting.md
└── tests/
    └── queue-smoke.sh           # prueba de serialización
```

## Instalación

```bash
~/.config/opencode/skills/mac-build/scripts/install.sh
```

El script instala `devlink` y `macbuild` en `~/.local/bin` y comprueba si el
worker responde. No instala el worker si aún no tienes la clave autorizada.

Para un compañero nuevo, sigue [`CONNECTION.md`](CONNECTION.md) (incluye WSL).
El responsable de la Mac instala/actualiza el worker con
`macbuild install --concurrency 1`; corre en la sesión de `smartautomata` y la
Mac debe estar despierta con sesión iniciada.

## Uso rápido

```bash
export MACBUILD_INSTANCE=agent1

macbuild submit frontend \
  --src ./frontend \
  --dest /tmp/macbuild/agent1/frontend \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build'

macbuild status
macbuild wait <ID>
macbuild logs <ID> --follow
```

`macbuild submit` sincroniza (si hay `--src`), encola y devuelve un ID. El
trabajo corre en la Mac; la salida queda en
`~/.local/share/macbuild/logs/<ID>.log`.

## Comandos

| Comando | Función |
|---|---|
| `macbuild install` | instala/actualiza el worker en la Mac |
| `macbuild submit` | sincroniza y encola un trabajo |
| `macbuild status [ID]` | cola, ejecutando y últimos |
| `macbuild logs ID [--follow]` | log del trabajo |
| `macbuild wait ID` | espera y devuelve el exit code |
| `macbuild cancel ID` | cancela en cola o en ejecución |
| `macbuild clean --days N` | limpia logs/estados antiguos |
| `macbuild stats` | CPU, RAM, disco y cola |
| `macbuild ping` | comprueba el daemon |
| `macbuild doctor` | devlink + daemon |

## Cola

- Estado en `~/.local/share/macbuild` de la Mac.
- `queue/`, `running/`, `done/`, `logs/`.
- Daemon launchd con `KeepAlive`; sobrevive reinicios.
- `concurrency=1` por defecto.
- Orden por prioridad y FIFO.
- Timeout por trabajo (1800 s por defecto).
- Guarda de RAM libre antes de arrancar.
- `target/`, `.git/`, `node_modules/`, `.venv/` y `__pycache__/` se excluyen al
  sincronizar con `macbuild submit` (configurable con `--no-default-excludes`).

## Varias instancias

Todas comparten la cola de la Mac. Cada instancia debe tener una identidad
`devlink` autorizada (o usar una identidad compartida de confianza) y la CLI
`macbuild`. Usa `MACBUILD_INSTANCE` y una `--dest` única por instancia:

```bash
export MACBUILD_INSTANCE=agent2
macbuild submit frontend-b \
  --src ./frontend-b \
  --dest /tmp/macbuild/agent2/frontend-b \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build'
```

No uses `devlink run` para builds pesados: se saltaría la cola. No subas la
concurrencia a 3 sin confirmarlo.

## Prueba de cola

```bash
~/.config/opencode/skills/mac-build/tests/queue-smoke.sh
```

Envía tres trabajos `sleep 3` y comprueba que no se solapan. Resultado real:

```text
Intervalos:
  20261130-115444-20f175: 1796054221 → 1796054224
  20261130-115444-a29918: 1796054225 → 1796054228
  20261130-115444-c73dcd: 1796054228 → 1796054231
PASS: la cola ejecutó los tres trabajos en serie.
```

También se probó un `cargo test` remoto real y un build de otra instancia
(`agent-viajeros`, 212 s): la cola lo dejó terminar y los siguientes trabajos
esperaron turno.

## Compartir con otras instancias

La skill y la cola son compartibles:

1. Copia `~/.config/opencode/skills/mac-build` a la otra instancia (o clónala
   desde el repo donde la guardes).
2. Ejecuta `scripts/install.sh` allí. Instala `macbuild` y verifica el daemon.
3. Autoriza la identidad `devlink` de esa instancia en la Mac con
   `devlink invite`/`devlink enroll` y `devlink add`.
4. Exporta `MACBUILD_INSTANCE=agentX` y usa una `--dest` única.

No hace falta un daemon por instancia: todas hablan con la misma cola de la Mac.

## Seguridad

- La cola ejecuta comandos como el usuario de la Mac (`smartautomata`), sin
  `sudo`.
- Cualquier instancia con la clave `devlink` puede encolar comandos; trátala
  como una credencial de confianza.
- La clave pública está restringida a rangos privados de LAN (`from=`).
- Los secretos de deploy deben quedarse en la Mac (Keychain/`.env` local), no en
  la cola ni en el repo.
