# Target de ejemplo: wed-turpial-ventas

Este directorio **no modifica** `wed-turpial-ventas`. Solo lo usa como objetivo de pruebas:
su entorno e2e ya trae una API falsa determinista y el frontend standalone.

Ruta original en el PC:

```text
/home/omegaiso/Documentos/repos/wed-turpial-ventas
```

## 1. Preparar el target temporal (incluye el proyecto en src/)

`macbuild submit` sincroniza el `--src` completo. Si el proyecto no va dentro,
el sync puede borrar el `src/` de la Mac. Por eso se prepara un target temporal
que contiene los scripts **y** el proyecto:

```bash
TMP=/tmp/opencode/wed-turpial-target
rm -rf "$TMP"
mkdir -p "$TMP/src"
rsync -a \
  --exclude .git --exclude node_modules --exclude .next \
  --exclude test-results --exclude playwright-report \
  /home/omegaiso/Documentos/repos/wed-turpial-ventas/ "$TMP/src/"
cp /home/omegaiso/Documentos/repos/apk-wailand-yp/tools/stress-lab/targets/wed-turpial-ventas/*.sh \
   /home/omegaiso/Documentos/repos/apk-wailand-yp/tools/stress-lab/targets/wed-turpial-ventas/README.md \
   "$TMP/"
```

## 2. Construir el e2e en la Mac

El build va por la cola `macbuild` (concurrencia 1):

```bash
cd /home/omegaiso/Documentos/repos/apk-wailand-yp
macbuild submit wed-turpial-build \
  --src "$TMP" \
  --dest "$HOME/stress-lab/targets/wed-turpial-ventas" \
  --timeout 1800 \
  -- sh build-e2e.sh
macbuild wait <id>
```

`build-e2e.sh` hace `npm ci` + `npm run build` del frontend, `npm ci` del e2e y
`preparar.mjs`. La primera vez tarda varios minutos.

## 3. Arrancar el entorno

Es ligero; se arranca fuera de la cola para que quede vivo:

```bash
devlink exec macmini -- sh -lc \
  'cd ~/stress-lab/targets/wed-turpial-ventas && sh start-e2e.sh'
```

Queda en `http://127.0.0.1:3190` con la API falsa en `18190`. Para parar:

```bash
devlink exec macmini -- sh -lc \
  'cd ~/stress-lab/targets/wed-turpial-ventas && sh stop-e2e.sh'
```

## 4. Diseño y responsive (skill pruebas-en-mac)

```bash
mac-probar web http://127.0.0.1:3190 \
  --devices 'iPhone_13,Pixel_7,iPad_(gen_7),Desktop_Chrome' \
  --paths /es,/es/vuelos \
  --theme light
mac-probar esperar
```

El informe se ve en `http://127.0.0.1:8765/` (túnel de la propia skill).
Marca desborde horizontal, errores de consola y peticiones fallidas, con capturas.

## 5. Capacidad con k6

Desde la Mac (o por `macbuild submit` para encolar):

```bash
cd ~/stress-lab
BASE_URL=http://127.0.0.1:3190 K6_INFLUXDB_URL=http://127.0.0.1:8086/k6 \
  PATHS=/es,/es/vuelos,/es/legal \
  bin/run-k6.sh load
```

Para el navegador real por dispositivo:

```bash
BASE_URL=http://127.0.0.1:3190 \
  DEVICES=iPhone_13,Pixel_7,iPad_gen_7,Desktop_Chrome \
  PATHS=/es \
  bin/run-k6.sh browser
```

Los informes quedan en `~/stress-lab/reports/` y se sirven con:

```bash
bin/serve-report.sh
```

Grafana: `http://127.0.0.1:3000/d/k6-load` (túnel SSH).

## Variables útiles

- `VUS`, `RAMP`, `HOLD`, `DOWN`, `SLEEP` para `load`.
- `PATHS` para limitar rutas (`/es`, `/es/vuelos`, `/es/legal`).
- `K6_NO_INFLUX=1` para no enviar a InfluxDB.
- `K6_INFLUXDB_URL` para apuntar a otra base.

## Qué mide

- **Capacidad**: peticiones/s, latencia p95, fallos HTTP, VUs y checks.
- **Diseño**: scroll horizontal por dispositivo, errores de consola, peticiones
  fallidas y capturas de cada ruta/dispositivo.
- **Carga realista**: la API falsa es determinista; para el backend real usa el
  entorno local del proyecto (`test/entorno-local`) y apunta `BASE_URL` allí.
