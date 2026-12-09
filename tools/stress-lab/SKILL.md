---
name: stress-lab
description: >
  Centro de pruebas de carga, estrés y diseño con k6, k6 Studio, InfluxDB y
  Grafana en la Mac mini. Usa macbuild/devlink (cola concurrencia 1) y
  mac-probar (Playwright, dispositivos) para webs y apps web. Informes por
  túnel SSH. Úsala para medir capacidad, latencia, errores, responsive y
  variar dispositivos; no lances pruebas pesadas en local.
allowed-tools: Bash(devlink:*), Bash(macbuild:*), Bash(mac-probar:*), Bash(k6:*), Bash(ssh:*), Bash(curl:*), Bash(bin/run-k6.sh:*), Bash(bin/serve-report.sh:*), Bash(bin/setup-grafana.sh:*)
---

# Skill: stress-lab

Centro de pruebas de estrés y diseño. **La Mac hace el trabajo**; este equipo solo
orquesta, encola y mira los informes por túnel SSH.

## Regla obligatoria

1. **Mac primero.** Comprueba `devlink test macmini` y `macbuild ping`.
2. Todo trabajo pesado va por la **cola `macbuild`** (concurrencia 1). No lances k6,
   Playwright ni builds masivos en local; no esquives la cola con `devlink exec`
   salvo para operaciones ligeras (arrancar/parar el e2e, servir un informe, logs).
3. Solo URLs de test. Nunca producción con datos de clientes ni capturas con datos
   reales en documentos o commits.
4. InfluxDB/Grafana escuchan en localhost; se ven por túnel SSH.

## Qué hay en la Mac

- **k6 2.4** (`/opt/homebrew/bin/k6`) y **k6 Studio** (`~/Applications/k6 Studio.app`).
- **InfluxDB 1.x** en `127.0.0.1:8086` y **Grafana** en `127.0.0.1:3000`
  (dashboard `k6-load`; `admin/admin` por defecto).
- **`~/stress-lab`**: `bin/run-k6.sh`, `serve-report.sh`, `setup-grafana.sh`,
  `k6/` (smoke, load, browser, devices), `grafana/` y `targets/`.
- **`mac-probar`** (skill `pruebas-en-mac`) para Playwright, dispositivos,
  capturas, overflow y errores de consola.
- **`mobile-agent-testers`** (MIT): personas/dispositivos adaptados en
  `k6/devices.js` y en la skill `pruebas-en-mac`. Los agentes nativos Android/iOS
  requieren Xcode/Android SDK; para web se usa la matriz de dispositivos.

## Uso

```bash
cd ~/stress-lab

# smoke / carga / navegador por dispositivo
BASE_URL=http://127.0.0.1:3190 bin/run-k6.sh smoke
BASE_URL=http://127.0.0.1:3190 PATHS=/es,/es/vuelos,/es/legal VUS=20 HOLD=2m bin/run-k6.sh load
BASE_URL=http://127.0.0.1:3190 DEVICES=iPhone_13,Pixel_7 PATHS=/es bin/run-k6.sh browser

# diseño responsive con la skill pruebas-en-mac
mac-probar web http://127.0.0.1:3190 \
  --devices 'iPhone_13,Pixel_7,iPad_(gen_7),Desktop_Chrome' \
  --paths /es,/es/vuelos --theme light
mac-probar esperar

# Grafana y visor de informes
bin/setup-grafana.sh
bin/serve-report.sh
```

Informes: `~/stress-lab/reports/<fecha>-<escenario>/index.html`.
Visores: diseño `127.0.0.1:8765`, k6 `127.0.0.1:8766`, Grafana
`127.0.0.1:3000/d/k6-load`.

## Target de ejemplo

`targets/wed-turpial-ventas/` usa el e2e del proyecto (API falsa + standalone)
**sin modificar el repo original**. El build va con un target temporal que
incluye el proyecto en `src/`; los pasos exactos están en su `README.md`.
El servidor e2e se arranca/para con `start-e2e.sh` / `stop-e2e.sh`.

## Variables útiles

- `BASE_URL`, `PATHS`, `VUS`, `RAMP`, `HOLD`, `DOWN`, `SLEEP`.
- `DEVICES` con claves de `k6/devices.js` (`iPhone_13`, `Pixel_7`, `iPad_gen_7`,
  `Desktop_Chrome`, ...).
- `K6_INFLUXDB_URL`; `K6_NO_INFLUX=1` para no enviar métricas.
- `K6_BROWSER_EXECUTABLE_PATH` si k6/browser no encuentra Chromium.

## Seguridad y límites

- No tocar código de los proyectos objetivo; solo sincronizar copias de test.
- Nada de datos de clientes, producción ni capturas sensibles.
- La Mac está en Ethernet `192.168.184.249`; `.80` es respaldo. `macbuild`/
  `mac-probar` usan la misma cola.
- Los agentes nativos mobile-agent-testers no están instalados; para web sí
  se varían dispositivos con Playwright/k6.

## Referencia

`README.md` de este skill (en el repo `tools/stress-lab`) tiene la guía completa,
la instalación de k6/Grafana y la solución de problemas.
