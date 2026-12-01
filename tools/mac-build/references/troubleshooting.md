# Troubleshooting de mac-build

## La Mac no responde

```bash
devlink test macmini
ping -c2 192.168.184.58
ip -br -4 addr show eno1
devlink discover
```

- La Mac debe estar en `192.168.184.58` y el cliente en `192.168.184.0/23`.
- En WSL usa la IP, no `macmini.local` (mDNS suele fallar).
- Si no hay IP: `nmcli connection up "Conexión cableada 1"`.
- Si la Mac cambió de IP: `devlink discover` y actualiza con `devlink add`.
- Si `devlink test` dice `Permission denied (publickey)`: revisa la línea de
  `~/.ssh/authorized_keys` en la Mac, el espacio entre `ssh-ed25519` y `AAA...`,
  permisos `700/600` y el grupo `com.apple.access_ssh`.

## El daemon no está activo

```bash
macbuild ping
macbuild install --concurrency 1
```

En la Mac:

```bash
devlink exec macmini -- sh -lc 'launchctl print gui/$(id -u)/com.smartautomata.macbuildd | head -30'
devlink exec macmini -- tail -50 ~/Library/Logs/macbuildd.log
devlink exec macmini -- ~/.local/bin/macbuild-remote ping
```

Si `launchctl` no carga el agente, revisa el plist:

```bash
devlink exec macmini -- cat ~/Library/LaunchAgents/com.smartautomata.macbuildd.plist
```

Y vuelve a instalar. El worker usa `/usr/bin/python3` (3.9 en la Mac) y no
necesita dependencias externas.

## Un trabajo está colgado

```bash
macbuild status <ID>
macbuild logs <ID> --tail 100
macbuild cancel <ID>
macbuild wait <ID>
```

Si el daemon murió durante el trabajo, al reiniciarlo marca el trabajo como
`failed` con nota `daemon reiniciado`. Los trabajos en cola se conservan.

## La cola no avanza

- `macbuild stats`: mira `running`, `queue`, RAM y disco.
- Si la RAM libre está por debajo del mínimo, el daemon espera; libera memoria o
  cancela un trabajo.
- Si el disco está lleno: `macbuild clean --days 7` y borra directorios viejos de
  `/tmp/macbuild`.
- Si hay un `running` con PID muerto, `macbuild install` reinicia el daemon y lo
  recupera.

## El build falla por timeout

```bash
macbuild submit proyecto --timeout 7200 ...
```

El timeout por defecto es 1800 s. Un frontend grande o una instalación de
dependencias puede necesitar más.

## El build falla por PATH

El daemon usa este PATH:

```text
~/.cargo/bin:~/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
```

Si una herramienta no está ahí, usa la ruta absoluta en el comando o añádela al
plist y reinstala. Comprueba con:

```bash
devlink exec macmini -- sh -lc 'command -v cargo; command -v npm; command -v pnpm'
```

## La Mac está en la pantalla de login

El worker es un **LaunchAgent** de `smartautomata`: arranca cuando ese usuario
inicia sesión. Si la Mac está reiniciada y nadie ha entrado, la cola no avanza.
Inicia sesión en la Mac (o configura inicio automático) y comprueba con
`macbuild ping`.

## La Mac se durmió

Los builds largos pueden verse interrumpidos por el sueño. Usa `caffeinate` en el
comando:

```bash
macbuild submit build --cwd /tmp/macbuild/agent1/proyecto -- \
  caffeinate -i cargo build --release
```

O ajusta Ahorro de energía en la Mac.

## Dos instancias se pisan

Cada instancia debe usar una `--dest` distinta:

```text
/tmp/macbuild/agent1/frontend
/tmp/macbuild/agent2/frontend
```

La cola serializa los builds, pero los `rsync` de sincronización pueden correr a
la vez. No compartas la misma carpeta remota entre instancias.

## Ver la cola desde la Mac

```bash
devlink exec macmini -- ~/.local/bin/macbuild-remote status
devlink exec macmini -- ~/.local/bin/macbuild-remote stats
```

## Reinstalar limpio

```bash
macbuild install --concurrency 1
```

No borres `~/.local/share/macbuild` si hay trabajos que quieras conservar. Para
limpiar todo:

```bash
devlink exec macmini -- sh -lc '
  launchctl bootout gui/$(id -u)/com.smartautomata.macbuildd 2>/dev/null || true
  rm -rf ~/.local/share/macbuild
'
```

Después vuelve a ejecutar `macbuild install`.
