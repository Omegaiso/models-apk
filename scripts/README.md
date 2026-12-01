# Scripts de prueba

Scripts de apoyo para validar el daemon D-Bus y el arranque en frío sin
sustituir las pruebas manuales del proyecto.

## Requisitos

- `bash`, `coreutils` (`mktemp`, `seq`, `timeout`, `tail`) y `grep`.
- Para `smoke-dbus.sh`: `dbus-run-session` (paquete `dbus`) y `busctl`
  (paquete `systemd`). No necesita red, emulador, SDK, sesión gráfica ni
  systemd en ejecución.
- Para `cold-boot.sh`: `/dev/kvm` accesible por el usuario, SDK de Android,
  AVD `apkstart` y scrcpy instalados. Consume varios GB de RAM y tarda minutos.
- Binarios compilados en `target/debug/` o rutas indicadas por variables de
  entorno.

```bash
cargo build -p apkstart-daemon -p apkstart-cli
```

## `smoke-dbus.sh`

Arranca `apkstartd` en un bus de sesión privado creado con
`dbus-run-session`, usando un directorio temporal como `data_dir`,
`state_dir` y `shared_dir`. Las rutas de ADB, emulador y scrcpy apuntan a
`/bin/false`, así que ninguna llamada puede arrancar procesos reales.

Comprueba:

- que el nombre `org.apkstart.Manager1` aparece y `GetVersion` no está vacío;
- que `GetRuntimeStatus` devuelve el JSON esperado;
- que `ListApps` devuelve un array JSON;
- que `GetSharedStatus` devuelve el estado de la carpeta compartida;
- que el daemon termina tras `SIGTERM` (si no, falla y lo mata).

El directorio temporal y el daemon se limpian siempre con un `trap`, incluso
si la prueba falla.

```bash
bash scripts/smoke-dbus.sh
APKSTARTD_BIN=/ruta/al/apkstartd bash scripts/smoke-dbus.sh
```

Los ejemplos usan `bash`; si prefieres ejecutarlos directamente con
`./scripts/smoke-dbus.sh`, dales permiso antes con `chmod +x scripts/*.sh`.

| Variable | Por defecto | Uso |
|---|---|---|
| `APKSTARTD_BIN` | `target/debug/apkstartd` | Binario del daemon. |
| `TMPDIR` | `/tmp` | Directorio base del temporal. |

## `cold-boot.sh`

Prueba manual del arranque en frío. Comprueba que `/dev/kvm` existe y es
accesible, ejecuta `apkstart runtime start` con `APKSTART_COLD_BOOT=1` y un
timeout configurable, verifica que `apkstart runtime status` informa
`boot_completed=true` y detiene el runtime con un `trap` aunque el arranque o
la comprobación fallen.

```bash
bash scripts/cold-boot.sh
COLD_BOOT_TIMEOUT=600 bash scripts/cold-boot.sh
APKSTART_BIN=/ruta/al/apkstart bash scripts/cold-boot.sh
```

| Variable | Por defecto | Uso |
|---|---|---|
| `APKSTART_BIN` | `target/debug/apkstart` | Binario de la CLI. |
| `COLD_BOOT_TIMEOUT` | `300` | Segundos máximos para el arranque. |
| `COLD_BOOT_STOP_TIMEOUT` | `60` | Segundos máximos para parar el runtime. |
| `COLD_BOOT_STATUS_TIMEOUT` | `30` | Segundos máximos para `runtime status`. |
| `APKSTART_ALLOW_COLD_BOOT_IN_CI` | sin definir | `1` fuerza la ejecución con `CI` definido. |

El script se omite si `CI` está definido, salvo que se ponga
`APKSTART_ALLOW_COLD_BOOT_IN_CI=1`. No lo añadas a la CI: necesita KVM y un
guest real.

Aviso: si ya había un runtime en marcha, el `trap` lo detendrá al terminar.
Este script no está pensado para ejecutarse mientras se usa otra app.

## Qué no cubren

- No abren ventanas scrcpy ni validan foco, posición o multimonitor.
- No prueban notificaciones de escritorio ni el bridge de `dumpsys`.
- No prueban la sincronización real de la carpeta compartida (solo su estado
  local en el smoke).
- No instalan APK ni comprueban `.desktop`, iconos o `binfmt_misc`.
- No validan la integración con systemd (`apkstartd.service`, timer) ni la UI
  GTK de ajustes.
- No sustituyen las pruebas manuales de `doctor`, `install`, `launch`,
  periféricos o cierre de ventanas descritas en `AGENTS.md`.
