# Recetas de despliegue en la Mac

Todas las recetas ejecutan el build y el deploy en la Mac. Este equipo solo
sincroniza, encola y consulta. Mantén las credenciales en la Mac.

## Antes de desplegar

```bash
devlink test macmini
macbuild ping
macbuild stats
```

Si el deploy necesita variables o credenciales, comprueba que existen en la Mac
(Keychain, `.env` local o CLI autenticada) y que no se sincronizan desde aquí.

## Sitio estático (Vite, React, Astro)

```bash
macbuild submit web \
  --src ./web \
  --dest /tmp/macbuild/agent1/web \
  --delete --exclude dist --timeout 3600 \
  -- sh -lc 'npm ci && npm run build'
```

El resultado queda en `/tmp/macbuild/agent1/web/dist` en la Mac. Desde la Mac:

```bash
macbuild submit deploy-web \
  --cwd /tmp/macbuild/agent1/web \
  --timeout 1800 \
  -- sh -lc 'rsync -az --delete dist/ usuario@servidor:/var/www/mi-web/'
```

Si el servidor usa una clave SSH, debe estar en la Mac. No copies la clave al
Linux ni la pases por la cola.

Si necesitas el artefacto aquí:

```bash
devlink sync macmini /tmp/macbuild/agent1/web/dist ./dist --pull
```

## Next.js

Build:

```bash
macbuild submit next \
  --src ./web \
  --dest /tmp/macbuild/agent1/web \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build'
```

Deploy en Vercel desde la Mac:

```bash
macbuild submit deploy-vercel \
  --cwd /tmp/macbuild/agent1/web \
  --timeout 1800 \
  -- sh -lc 'vercel --prod'
```

Requisitos: `vercel` instalado y autenticado en la Mac. Comprueba con
`devlink exec macmini -- sh -lc 'vercel whoami'`.

Netlify:

```bash
macbuild submit deploy-netlify \
  --cwd /tmp/macbuild/agent1/web \
  --timeout 1800 \
  -- sh -lc 'netlify deploy --prod --dir=dist'
```

## Docker

Si Docker Desktop está instalado y corriendo en la Mac:

```bash
macbuild submit docker-web \
  --src ./web \
  --dest /tmp/macbuild/agent1/web \
  --delete --timeout 3600 \
  -- sh -lc 'docker build -t registry.example.com/web:latest . && docker push registry.example.com/web:latest'
```

La Mac es **arm64**. Si el destino es Linux amd64, añade
`--platform linux/amd64` al build; Docker Desktop puede emularlo, pero es más
lento.

## Preview de un dev server

Los dev servers no son trabajos finitos: no los metas en la cola. Arranca uno
en la Mac y tráelo por un túnel SSH.

```bash
devlink exec macmini -- sh -lc '
  cd /tmp/macbuild/agent1/web &&
  nohup npm run dev -- --host 127.0.0.1 --port 5173 \
    > /tmp/macbuild/agent1/web/dev.log 2>&1 &
  echo $! > /tmp/macbuild/agent1/web/dev.pid
'
```

En este equipo:

```bash
ssh -N -L 5173:127.0.0.1:5173 \
  -i ~/.config/devlink/id_ed25519 \
  -o IdentitiesOnly=yes \
  -o UserKnownHostsFile=~/.config/devlink/known_hosts \
  smartautomata@192.168.184.58
```

Abre `http://127.0.0.1:5173`. Para pararlo:

```bash
devlink exec macmini -- sh -lc '
  kill "$(cat /tmp/macbuild/agent1/web/dev.pid)" 2>/dev/null || true
'
```

Si el dev server necesita más de un puerto, repite `-L` en el túnel.

## Deploy con script propio

Si el proyecto ya tiene `npm run deploy`, `make deploy` o `./deploy.sh`, ejecútalo
en la Mac y deja que la cola lo serialice:

```bash
macbuild submit deploy \
  --src . \
  --dest /tmp/macbuild/agent1/proyecto \
  --delete --timeout 3600 \
  -- sh -lc 'npm ci && npm run build && npm run deploy'
```

Para un hotfix, usa prioridad alta:

```bash
macbuild submit hotfix --priority 10 ...
```

## Secretos

- No sincronices `.env` ni claves privadas al worker compartido.
- Usa `--exclude .env` si el proyecto las tiene en el árbol.
- Prefiere Keychain o variables del entorno de la Mac.
- Si necesitas pasar una variable puntual, `--env CLAVE=VALOR` la deja en el
  JSON de la cola (permisos `0600` en la Mac), pero evita secretos duraderos.
- Rota cualquier credencial que haya podido quedar en un log.

## Limpieza

```bash
macbuild clean --days 7
devlink exec macmini -- rm -rf /tmp/macbuild/agent1/proyecto
```

`macbuild clean` borra logs y estados terminados; no borra los directorios de
proyecto.
