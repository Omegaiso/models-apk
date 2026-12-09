# stress-lab

Centro de pruebas de estrés y diseño para las webs y apps web del equipo.
Todo corre en la **Mac mini**; este equipo solo orquesta y mira los informes por túnel SSH.

## Piezas

| Pieza | Para qué |
|---|---|
| **k6** | Carga HTTP: peticiones/s, latencia p95, fallos, VUs y checks. |
| **k6 Studio** | App de escritorio de la Mac para grabar/generar scripts k6. |
| **InfluxDB 1.x + Grafana** | Métricas de k6 en vivo y dashboard `k6 · carga y estrés`. |
| **skill `pruebas-en-mac`** | Playwright en la Mac con dispositivos, capturas y errores de consola/overflow. |
| **mobile-agent-testers** | Personas y matriz de dispositivos (MIT); se reutilizan perfiles, no se ejecuta el sistema de agentes nativo. |

## Instalación en la Mac

Ya está instalado, pero para reproducirlo:

```bash
export PATH=/opt/homebrew/bin:$PATH
brew install k6 influxdb@1 grafana
brew install --cask --appdir="$HOME/Applications" k6-studio
brew services start influxdb@1 grafana
```

- k6 Studio queda en `~/Applications/k6 Studio.app`.
- InfluxDB escucha en `127.0.0.1:8086` y Grafana en `127.0.0.1:3000`.
- El servicio de Grafana usa `admin/admin` por defecto; cámbialo si el equipo lo va a usar.

Configura la base y el dashboard:

```bash
cd ~/stress-lab
bin/setup-grafana.sh
```

Dashboard: `http://127.0.0.1:3000/d/k6-load`.

## Uso rápido

```bash
cd ~/stress-lab

# 1) smoke contra una URL
BASE_URL=http://127.0.0.1:3190 bin/run-k6.sh smoke

# 2) carga con rampa y meseta
BASE_URL=http://127.0.0.1:3190 VUS=20 RAMP=30s HOLD=2m \
  PATHS=/es,/es/vuelos,/es/legal \
  bin/run-k6.sh load

# 3) navegador real por dispositivo (capturas)
BASE_URL=http://127.0.0.1:3190 \
  DEVICES=iPhone_13,Pixel_7,iPad_gen_7,Desktop_Chrome \
  PATHS=/es \
  bin/run-k6.sh browser

# 4) ver informes
bin/serve-report.sh
```

`run-k6.sh` manda métricas a InfluxDB por defecto si está levantado. Para no enviarlas:

```bash
K6_NO_INFLUX=1 bin/run-k6.sh smoke
```

Informes: `reports/<fecha>-<escenario>/index.html`, con `summary.json`, log y capturas.
El visor escucha solo en `127.0.0.1:8766` de la Mac; desde el PC:

```bash
ssh -N -L 8766:127.0.0.1:8766 -L 3000:127.0.0.1:3000 smartautomata@192.168.184.249
```

- Informe k6: `http://127.0.0.1:8766/`
- Grafana: `http://127.0.0.1:3000/d/k6-load`
- Diseño (mac-probar): `http://127.0.0.1:8765/`

## Diseño y responsive

La skill `pruebas-en-mac` es la vía obligatoria para capturas y dispositivos:

```bash
mac-probar check
mac-probar web http://127.0.0.1:3190 \
  --devices 'iPhone_13,Pixel_7,iPad_(gen_7),Desktop_Chrome' \
  --paths /es,/es/vuelos --theme light
mac-probar esperar
```

Dispositivos = nombres de `playwright.devices` con `_` por espacio.
El informe marca desborde horizontal, errores de consola y peticiones fallidas.

## Matriz de dispositivos

`k6/devices.js` trae perfiles equivalentes a Playwright para k6/browser:
iPhone 13, iPhone SE, Pixel 7 (dark), Pixel 5, Galaxy S9+, Pixel Tablet,
iPad (gen 7), iPad Pro 11 y Desktop Chrome. Los tamaños/user agents siguen
`playwright.devices`; la idea de personas viene de
[mobile-agent-testers](https://github.com/pierridotite/mobile-agent-testers) (MIT).

Para tests nativos Android/iOS con agentes por persona hace falta Xcode/Android SDK
en la Mac; hoy no están. La referencia adaptada está en la skill `pruebas-en-mac`
(`references/mobile-agent-testers.md`). Para web, la combinación es:
**Playwright/mac-probar para diseño + k6 para capacidad**.

## Ejemplo: wed-turpial-ventas

No se modifica el proyecto. Se usa su entorno e2e (API falsa + frontend standalone):

```bash
# 1) preparar el target temporal con el proyecto dentro de src/
#    (pasos exactos en targets/wed-turpial-ventas/README.md)
TMP=/tmp/opencode/wed-turpial-target
rm -rf "$TMP" && mkdir -p "$TMP/src"
rsync -a --exclude .git --exclude node_modules --exclude .next \
  --exclude test-results --exclude playwright-report \
  /home/omegaiso/Documentos/repos/wed-turpial-ventas/ "$TMP/src/"
cp tools/stress-lab/targets/wed-turpial-ventas/*.sh "$TMP/"

# 2) build por la cola macbuild
macbuild submit wed-turpial-build \
  --src "$TMP" --dest "$HOME/stress-lab/targets/wed-turpial-ventas" \
  --timeout 1800 -- sh build-e2e.sh

# 3) arrancar el e2e (ligero, fuera de la cola)
devlink exec macmini -- sh -lc \
  'cd ~/stress-lab/targets/wed-turpial-ventas && sh start-e2e.sh'

# 4) diseño + capacidad
mac-probar web http://127.0.0.1:3190 --devices 'iPhone_13,Pixel_7,iPad_(gen_7),Desktop_Chrome' --paths /es,/es/vuelos --theme light
mac-probar esperar
BASE_URL=http://127.0.0.1:3190 PATHS=/es,/es/vuelos,/es/legal VUS=20 HOLD=2m bin/run-k6.sh load
```

Detalle completo: `targets/wed-turpial-ventas/README.md`.

## Cola y límites

- Todo trabajo pesado va por `macbuild` (concurrencia 1). No ejecutes k6/Playwright
  masivo en local ni esquives la cola con `devlink exec`.
- `devlink exec` solo para operaciones ligeras: arrancar/parar el e2e, consultar logs,
  servir un informe.
- k6 Studio es una app de escritorio: ábrela en la Mac desde `~/Applications`.
- URLs de test, nunca producción con datos de clientes. Nada de capturas con datos reales
  en documentos o commits.
- InfluxDB/Grafana escuchan en localhost; se ven por túnel SSH.

## Solución de problemas

```bash
brew services list | grep -E 'influxdb|grafana'
curl -sS http://127.0.0.1:8086/ping
curl -sS http://127.0.0.1:3000/api/health
```

- Si Grafana no tiene datos: ejecuta `bin/setup-grafana.sh` y revisa que k6 haya usado
  `--out influxdb` (lo hace por defecto si InfluxDB responde).
- Si k6/browser no encuentra Chromium: `run-k6.sh` reutiliza el de Playwright;
  también puedes exportar `K6_BROWSER_EXECUTABLE_PATH`.
- Si `mac-probar` dice que la Mac no responde: no pases a local; revisa `devlink test macmini`
  y `macbuild ping`, y avisa al responsable.
