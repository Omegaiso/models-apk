# Compartir la Mac mini con compañeros

La Mac ejecuta los trabajos como el usuario `smartautomata` y la cola tiene
**concurrencia 1**: los trabajos de todos los compañeros se ponen en fila.

Para un compañero con **Windows + WSL Ubuntu**, sigue la guía paso a paso
[`CONNECTION.md`](CONNECTION.md); incluye la carpeta que hay que pasarle y cómo
usar la IP `192.168.184.58` sin depender de mDNS.

## Requisitos de red

- Mac mini por Ethernet: **`192.168.184.58`** (SSH en el puerto 22).
- Cada compañero debe estar en la misma LAN `192.168.184.0/23`.
- Nada de VPN en el cliente: si la VPN desvía `192.168.184.0/23`, no habrá SSH.
- Firewall de macOS permitiendo SSH desde la LAN.
- No abras SSH a Internet ni hagas port forwarding.

Comprueba desde el cliente:

```bash
ping -c2 192.168.184.58
nc -vz 192.168.184.58 22
```

## Instalar el skill en el cliente

Copia esta carpeta completa a:

```text
~/.config/opencode/skills/mac-build
```

O clónala desde el repositorio y copia `tools/mac-build` a esa ruta. Después:

```bash
~/.config/opencode/skills/mac-build/scripts/install.sh
```

Eso instala `devlink` y `macbuild` en `~/.local/bin`. Asegúrate de que
`~/.local/bin` está en el `PATH`.

Para monitorizar la Mac con `btop` por SSH:

```bash
install -m755 ~/.config/opencode/skills/mac-build/scripts/mac-btop ~/.local/bin/mac-btop
mac-btop
```

## Autorizar la clave de cada compañero

**Cada compañero debe tener su propia identidad.** No compartas
`~/.config/devlink/id_ed25519` ni el archivo `authorized_keys` de otra persona.

En la máquina del compañero:

```bash
devlink invite --raw
```

Eso imprime un bloque `KEY=...` con su clave pública. El compañero se lo envía
al responsable de la Mac. En la Mac, como `smartautomata`, se pega y ejecuta ese
bloque:

```bash
mkdir -p ~/.ssh && chmod 700 ~/.ssh
touch ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys
KEY='from="192.168.0.0/16,..." ssh-ed25519 AAAA... devlink@equipo-companero'
grep -qxF "$KEY" ~/.ssh/authorized_keys 2>/dev/null || printf '%s\n' "$KEY" >> ~/.ssh/authorized_keys
```

Después, en la máquina del compañero:

```bash
devlink add macmini \
  --host 192.168.184.58 \
  --host macmini.local \
  --user smartautomata \
  --port 22 \
  --tags mac,build

devlink test macmini
macbuild ping
```

Si el worker no está activo, el responsable puede instalarlo una vez:

```bash
macbuild install --concurrency 1
```

## Usar la cola

Cada compañero debe usar una instancia y un destino únicos:

```bash
export MACBUILD_INSTANCE=ana

macbuild submit mi-proyecto \
  --src ./mi-proyecto \
  --dest /tmp/macbuild/ana/mi-proyecto \
  --delete --timeout 3600 \
  -- sh -lc 'cargo test'
```

- `macbuild submit` sincroniza y **encola**; no satura la Mac con trabajos
  simultáneos.
- `macbuild status`, `macbuild wait <id>` y `macbuild logs <id>` consultan la
  cola.
- `devlink exec macmini -- comando` ejecuta algo puntual sin cola; úsalo solo
  para comandos cortos, no para builds pesados.
- La cola no necesita un daemon por compañero: todos hablan con el mismo
  `macbuildd` de la Mac.
- No subas la concurrencia sin acordarlo: la Mac es compartida.

## OpenCode

Copia el skill a `~/.config/opencode/skills/mac-build` y reinicia OpenCode. La
skill `mac-build` aparecerá disponible; sus instrucciones usan `devlink` y
`macbuild` ya instalados.

## Seguridad y revocación

- Cada clave es personal. Nunca copies la clave privada de otra persona.
- La clave pública se puede restringir por rango de origen (`from=`), como hace
  `devlink invite` por defecto.
- Para revocar a alguien, elimina su línea de
  `~/.ssh/authorized_keys` en la Mac (busca el comentario
  `devlink@equipo-companero`).
- Los comandos se ejecutan como `smartautomata` **sin sudo**. Aun así, ese
  usuario puede leer y modificar sus proyectos y su configuración: comparte el
  acceso solo con compañeros de confianza.
- Mantén la Mac en la LAN cerrada. Para acceso remoto, usa Tailscale/ZeroTier,
  nunca un puerto SSH/VNC abierto al exterior.
