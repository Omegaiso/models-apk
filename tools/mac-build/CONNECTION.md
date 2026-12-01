# Conectar el agente de un compañero (Windows + WSL Ubuntu) a la Mac mini

Esta guía es para el compañero y para su agente. La Mac mini está en la LAN
cableada en **`192.168.184.58`**, SSH en el puerto **22**, usuario
**`smartautomata`**.

> En WSL2 usa siempre la IP `192.168.184.58`. No uses `macmini.local`: mDNS
> suele no resolver dentro de WSL.

## 1. Qué carpeta tiene que recibir

No hace falta que le pases tu clave ni tu configuración de `devlink`. Pásale la
carpeta completa:

```text
tools/mac-build/
```

Esa carpeta contiene:

```text
tools/mac-build/
├── SKILL.md
├── README.md
├── SHARING.md
├── CONNECTION.md
├── scripts/
│   ├── devlink          ← la CLI que instala
│   ├── macbuild
│   ├── macbuild-remote
│   ├── install.sh
│   ├── install-mac.sh
│   └── mac-btop
└── tests/
```

Desde tu equipo puedes empaquetarla así:

```bash
cd ~/Documentos/repos/apk-wailand-yp
tar -czf /tmp/mac-build-skill.tar.gz -C tools mac-build
sha256sum /tmp/mac-build-skill.tar.gz
```

Envíale `mac-build-skill.tar.gz` por el medio que uséis (Drive, Teams, USB…).
No le envíes `~/.config/devlink/id_ed25519`.

También puede clonar el repo y copiar la carpeta:

```bash
git clone https://github.com/Omegaiso/models-apk.git
mkdir -p ~/.config/opencode/skills
cp -a models-apk/tools/mac-build ~/.config/opencode/skills/mac-build
```

## 2. Requisitos en WSL

Abre Ubuntu en WSL y ejecuta:

```bash
sudo apt update
sudo apt install -y openssh-client rsync python3 ca-certificates
```

Comprueba que el Windows que tiene WSL está en la LAN `192.168.184.0/23` y sin
VPN que bloquee esa subred.

Prueba primero desde PowerShell:

```powershell
Test-NetConnection 192.168.184.58 -Port 22
```

Y desde WSL:

```bash
ping -c2 192.168.184.58
nc -vz 192.168.184.58 22
```

Si WSL no llega pero Windows sí, revisa el modo de red de WSL, el firewall de
Windows y la VPN del host Windows.

## 3. Copiar e instalar la carpeta

Si recibió el `.tar.gz`, desde WSL:

```bash
mkdir -p ~/.config/opencode/skills
tar xzf /mnt/c/Users/TU_USUARIO/Downloads/mac-build-skill.tar.gz \
  -C ~/.config/opencode/skills

ls ~/.config/opencode/skills/mac-build/scripts/devlink
```

Si copió la carpeta desde Windows con el explorador, muévela a ext4; no la
ejecutes desde `/mnt/c`, porque los permisos y los symlinks no se conservan
bien:

```bash
mkdir -p ~/.config/opencode/skills
cp -a /mnt/c/Users/TU_USUARIO/Downloads/mac-build \
  ~/.config/opencode/skills/mac-build
```

Instala las CLIs:

```bash
chmod +x ~/.config/opencode/skills/mac-build/scripts/*.sh
~/.config/opencode/skills/mac-build/scripts/install.sh
```

Añade `~/.local/bin` al `PATH` si no lo está:

```bash
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc
source ~/.bashrc

command -v devlink
command -v macbuild
```

El instalador **no** instala el worker de la Mac: solo deja las herramientas
listas. El worker ya está en la Mac y lo mantiene su responsable.

## 4. Generar la clave y autorizarla en la Mac

Cada compañero tiene su propia identidad. En WSL:

```bash
devlink invite --raw
```

Eso imprime un bloque con una clave pública, por ejemplo:

```bash
KEY='from="192.168.0.0/16,..." ssh-ed25519 AAAA... devlink@equipo-companero'
```

Envíale **ese bloque completo** al responsable de la Mac. No envíes
`~/.config/devlink/id_ed25519`.

El responsable entra en la Mac y lo ejecuta como `smartautomata`:

```bash
ssh smartautomata@192.168.184.58
# pegar aquí el bloque KEY=... del compañero
mkdir -p ~/.ssh && chmod 700 ~/.ssh
touch ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys
grep -qxF "$KEY" ~/.ssh/authorized_keys 2>/dev/null || printf '%s\n' "$KEY" >> ~/.ssh/authorized_keys
```

Alternativa si el SSH de la Mac permite contraseña: el compañero puede usar
`devlink enroll --host 192.168.184.58 --user smartautomata`, pero lo normal es
autorizar la clave pública.

## 5. Registrar la Mac y probar

En WSL:

```bash
devlink add macmini \
  --host 192.168.184.58 \
  --user smartautomata \
  --port 22 \
  --tags mac,build

devlink test macmini
macbuild ping
```

Si `macbuild ping` falla pero `devlink test` funciona, el worker de la Mac no
está levantado; el responsable ejecuta en la Mac:

```bash
macbuild install --concurrency 1
```

## 6. Compilar y ejecutar

Cada compañero debe usar una instancia y un destino únicos:

```bash
export MACBUILD_INSTANCE=nombre-companero

macbuild submit mi-proyecto \
  --src ./mi-proyecto \
  --dest /tmp/macbuild/nombre-companero/mi-proyecto \
  --delete --timeout 3600 \
  -- sh -lc 'cargo test'
```

La cola tiene **concurrencia 1**: los trabajos se ejecutan en serie. Consulta:

```bash
macbuild status
macbuild wait <id>
macbuild logs <id>
```

Para un comando corto, sin cola:

```bash
devlink exec macmini -- uname -a
```

Para builds pesados usa siempre `macbuild submit`, no `devlink exec`.

## 7. OpenCode

El agente debe ejecutarse dentro de WSL y ver el skill en:

```text
~/.config/opencode/skills/mac-build
```

Reinicia OpenCode después de copiarlo. El skill `mac-build` ya contiene las
instrucciones de uso y la cola.

## 8. Problemas típicos

| Síntoma | Causa / solución |
|---|---|
| `Permission denied (publickey)` | La clave no está en `~/.ssh/authorized_keys` de la Mac o el `from=` no incluye la IP del Windows/WSL. |
| `Could not resolve hostname macmini.local` | Usa `192.168.184.58`, no mDNS. |
| `ping` falla desde WSL | Windows no está en la LAN, hay VPN, firewall o WSL está en otra red. Prueba `Test-NetConnection` en PowerShell. |
| `macbuild ping` falla tras `devlink test` OK | Worker caído; el responsable ejecuta `macbuild install --concurrency 1`. |
| `rsync: command not found` | `sudo apt install rsync`. |
| `devlink: command not found` | `export PATH="$HOME/.local/bin:$PATH"`. |
| El agente ve el skill pero no `devlink` | Copia el skill a ext4, ejecuta `scripts/install.sh` y reinicia OpenCode. |

## 9. Seguridad

- Cada compañero usa su propia clave; nunca se comparte la privada.
- Los comandos se ejecutan como `smartautomata` **sin sudo**, pero ese usuario
  puede leer y modificar sus proyectos y configuración. Comparte el acceso solo
  con compañeros de confianza.
- Para revocar, elimina la línea del compañero en
  `~/.ssh/authorized_keys` de la Mac (busca su comentario `devlink@...`).
- Mantén SSH solo en la LAN. Para acceso remoto usa Tailscale/ZeroTier, nunca
  abras el puerto 22 a Internet.
- No subas la concurrencia de la cola sin acordarlo.
