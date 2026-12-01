use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use apkstart_app::SyncReport;
use apkstart_core::{App, Config, Db, RuntimeStatus, SessionRecord, WindowState, now_unix};
use apkstart_engine::{
    Adb, AndroidEmulator, ScrcpyOptions, ScrcpySession, SharedFolder, SharedStatus,
    SharedSyncReport,
};

/// Estado compartido del daemon.
///
/// Guarda la configuración y las sesiones scrcpy abiertas por package. Las
/// operaciones del emulador (arranque, boot, parada) son largas y se ejecutan
/// sin tomar el lock de sesiones para no bloquear otras llamadas.
///
/// `operation` serializa las operaciones largas del runtime (start/stop/install/
/// sync). `package_locks` serializa el lanzamiento por package para evitar que
/// dos `launch` concurrentes abran dos ventanas de la misma app (TOCTOU).
pub struct Manager {
    config: Config,
    launcher: PathBuf,
    sessions: tokio::sync::Mutex<HashMap<String, ScrcpySession>>,
    operation: tokio::sync::Mutex<()>,
    stopping: AtomicBool,
    shared_lock: tokio::sync::Mutex<()>,
    package_locks: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Manager {
    pub fn new(config: Config) -> Self {
        let launcher = std::env::current_exe()
            .ok()
            .map(|exe| exe.with_file_name("apkstart"))
            .filter(|path| path.is_file())
            .unwrap_or_else(|| PathBuf::from("apkstart"));
        Self {
            config,
            launcher,
            sessions: tokio::sync::Mutex::new(HashMap::new()),
            operation: tokio::sync::Mutex::new(()),
            stopping: AtomicBool::new(false),
            shared_lock: tokio::sync::Mutex::new(()),
            package_locks: std::sync::Mutex::new(HashMap::new()),
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Lock por package. Solo se mantiene el `std::sync::Mutex` durante la
    /// consulta del mapa (sin `await`); el `tokio::sync::Mutex` devuelto es el
    /// que se mantiene a través de los `await` de `launch`.
    fn package_lock(&self, package: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.package_locks.lock().unwrap();
        locks
            .entry(package.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Estado actual del runtime Android.
    pub async fn runtime_status(&self) -> RuntimeStatus {
        if self.stopping.load(Ordering::Relaxed) {
            return RuntimeStatus::stopping(
                Some(self.config.serial()),
                "cerrando QEMU y guardando el snapshot; espera a que termine",
            );
        }
        AndroidEmulator::new(self.config.clone()).status().await
    }

    /// Arranca el emulador y espera el boot completo. Operación larga.
    pub async fn start_runtime(&self) -> Result<RuntimeStatus, String> {
        let _operation = self.operation.lock().await;
        let emulator = AndroidEmulator::new(self.fresh_config());
        emulator.start().await.map_err(|error| error.to_string())?;
        Ok(self.runtime_status().await)
    }

    /// Recarga `config.toml` para que los cambios de periféricos se apliquen
    /// sin reiniciar el daemon.
    fn fresh_config(&self) -> Config {
        Config::load().unwrap_or_else(|error| {
            tracing::warn!(%error, "no se pudo recargar la configuración; se usa la del daemon");
            self.config.clone()
        })
    }

    /// Detiene el emulador; las sesiones scrcpy mueren al perder ADB.
    pub async fn stop_runtime(&self) -> Result<RuntimeStatus, String> {
        let _operation = self.operation.lock().await;
        self.stopping.store(true, Ordering::Relaxed);
        let emulator = AndroidEmulator::new(self.fresh_config());
        let result = emulator.stop().await;
        self.stopping.store(false, Ordering::Relaxed);
        result.map_err(|error| error.to_string())?;
        let mut sessions = self.sessions.lock().await;
        for (_, mut session) in sessions.drain() {
            let _ = session.kill().await;
        }
        drop(sessions);
        if let Ok(db) = Db::open(&self.config.db_path())
            && let Err(error) = db.clear_sessions()
        {
            tracing::warn!(%error, "no se pudieron limpiar las sesiones persistidas");
        }
        Ok(self.runtime_status().await)
    }

    /// Apps registradas en SQLite.
    pub async fn list_apps(&self) -> Result<Vec<App>, String> {
        let db = Db::open(&self.config.db_path()).map_err(|error| error.to_string())?;
        db.list_apps().map_err(|error| error.to_string())
    }

    /// Instala un APK y opcionalmente abre su ventana.
    pub async fn install(&self, path: &str, launch_after: bool) -> Result<String, String> {
        let installed = {
            let _operation = self.operation.lock().await;
            apkstart_app::install_apk(
                &self.config,
                std::path::Path::new(path),
                &self.launcher,
                true,
            )
            .await
            .map_err(|error| format!("{error:#}"))?
        };
        let package = installed.app.package;
        if launch_after {
            // `operation` ya se soltó: `launch` usa su propio lock por package.
            self.launch(&package).await?;
        }
        Ok(package)
    }

    /// Sincroniza apps Android con el escritorio. No falla si el runtime está apagado.
    pub async fn sync(&self, refresh: bool) -> Result<SyncReport, String> {
        let _operation = self.operation.lock().await;
        let emulator = AndroidEmulator::new(self.config.clone());
        if !emulator.is_online().await {
            return Ok(SyncReport::default());
        }
        apkstart_app::sync_apps(&self.config, refresh, true, &self.launcher)
            .await
            .map_err(|error| format!("{error:#}"))
    }

    /// Estado de la carpeta compartida (no requiere el runtime encendido).
    pub async fn shared_status(&self) -> Result<SharedStatus, String> {
        SharedFolder::new(self.fresh_config()).status()
    }

    /// Sincroniza la carpeta compartida una vez. Si el runtime está apagado no
    /// es un error: simplemente no hay nada que hacer.
    pub async fn sync_shared(&self) -> Result<SharedSyncReport, String> {
        let config = self.fresh_config();
        if !config.shared_enabled {
            return Ok(SharedSyncReport::default());
        }
        let _guard = self.shared_lock.lock().await;
        let adb = Adb::new(&config);
        if !adb.is_online().await {
            return Ok(SharedSyncReport::default());
        }
        SharedFolder::new(config).sync(&adb).await
    }

    /// Abre la ventana scrcpy de un package y devuelve el pid de scrcpy.
    ///
    /// Si ya hay una sesión viva devuelve su pid sin abrir otra. Si la sesión
    /// guardada murió (pid reaped por tokio), se reemplaza con una nueva.
    pub async fn launch(&self, package: &str) -> Result<u32, String> {
        // Serializa por package para que dos llamadas concurrentes no lancen dos
        // scrcpy (TOCTOU). Se mantiene durante comprobación + arranque + spawn.
        let package_lock = self.package_lock(package);
        let _guard = package_lock.lock().await;

        let config = self.fresh_config();
        let serial = config.serial();

        // Revalidar la sesión bajo el lock por package; solo se toca el mapa.
        {
            let mut sessions = self.sessions.lock().await;
            if let Some(pid) = sessions.get(package).and_then(ScrcpySession::pid) {
                if scrcpy_alive(pid, &serial, Some(package)) {
                    return Ok(pid);
                }
                tracing::info!(package = %package, pid, "sesión scrcpy muerta; se relanza");
            }
            // Entrada muerta (o ausente): se descarta y se relanza abajo.
            sessions.remove(package);
        }

        // Título de ventana: label registrado; si no hay registro, el package.
        // También se lee el estado de ventana guardado para reabrir con el
        // mismo tamaño (si existe y tiene dimensiones útiles).
        let (title, window_state) = match Db::open(&config.db_path()) {
            Ok(db) => {
                let title = db
                    .get_app(package)
                    .ok()
                    .flatten()
                    .map(|app| app.label)
                    .unwrap_or_else(|| package.to_string());
                let window_state = db.get_window_state(package).unwrap_or(None);
                (title, window_state)
            }
            Err(error) => {
                tracing::warn!(%error, "no se pudo leer la base de datos");
                (package.to_string(), None)
            }
        };

        // Preparar el runtime puede tardar minutos en el primer arranque.
        // `operation` serializa start/stop/install/sync; así dos launches de
        // packages distintos no intentan arrancar el emulador a la vez.
        let adb = {
            let _operation = self.operation.lock().await;
            AndroidEmulator::new(config.clone())
                .ensure_running()
                .await
                .map_err(|error| error.to_string())?
        };
        let adb_serial = adb.serial().to_string();

        let mut options = ScrcpyOptions::from_config(&config, package, title);
        if let Some(state) = window_state
            && state.width > 0
            && state.height > 0
        {
            options.window_width = Some(state.width);
            options.window_height = Some(state.height);
        }

        let mut session = ScrcpySession::spawn(&config, &adb_serial, &options)
            .await
            .map_err(|error| error.to_string())?;

        let Some(pid) = session.pid() else {
            let _ = session.kill().await;
            return Err("scrcpy se lanzó pero no reportó pid".to_string());
        };

        // Persistir la sesión para adoptarla si el daemon se reinicia.
        let record = SessionRecord {
            package: package.to_string(),
            pid,
            serial: adb_serial,
            title: Some(options.title.clone()),
            log_path: Some(session.log_path().to_path_buf()),
            started_at: now_unix(),
        };
        if let Err(error) = self.persist_session(&record) {
            tracing::warn!(%error, package = %package, "no se pudo persistir la sesión (best-effort)");
        }

        let mut sessions = self.sessions.lock().await;
        sessions.insert(package.to_string(), session);
        tracing::info!(package = %package, pid, "sesión scrcpy abierta");
        Ok(pid)
    }

    /// Cierra la sesión scrcpy de un package.
    ///
    /// Devuelve `true` si existía una sesión y `false` si no la había.
    pub async fn stop_app(&self, package: &str) -> Result<bool, String> {
        let serial = self.config.serial();
        let session = {
            let mut sessions = self.sessions.lock().await;
            sessions.remove(package)
        };
        let Some(mut session) = session else {
            // Aunque no haya sesión en memoria, limpia un registro obsoleto.
            self.delete_session_record(package);
            return Ok(false);
        };
        let was_alive = session
            .pid()
            .map(|pid| scrcpy_alive(pid, &serial, Some(package)))
            .unwrap_or(false);
        if was_alive {
            session.kill().await.map_err(|error| error.to_string())?;
            tracing::info!(package = %package, "sesión scrcpy cerrada");
        }
        self.delete_session_record(package);
        Ok(was_alive)
    }

    /// Guarda el estado de ventana reportado por el script KWin (JSON vía
    /// D-Bus). Best-effort: los errores se devuelven como `Err` para que el
    /// D-Bus los mapee, pero no derriban nada.
    pub async fn set_window_state_json(&self, json: &str) -> Result<(), String> {
        let state = parse_window_state_json(json)?;
        let db = Db::open(&self.config.db_path()).map_err(|error| error.to_string())?;
        db.set_window_state(&state)
            .map_err(|error| error.to_string())
    }

    /// Elimina sesiones cuyo proceso scrcpy ya no existe (ventana cerrada a mano).
    pub async fn cleanup_dead_sessions(&self) {
        let serial = self.config.serial();
        let dead = {
            let mut sessions = self.sessions.lock().await;
            let mut dead = Vec::new();
            sessions.retain(|package, session| {
                let alive = session
                    .pid()
                    .map(|pid| scrcpy_alive(pid, &serial, Some(package)))
                    .unwrap_or(false);
                if !alive {
                    dead.push(package.clone());
                    tracing::info!(package = %package, "limpiando sesión scrcpy muerta");
                }
                alive
            });
            dead
        };
        for package in dead {
            self.delete_session_record(&package);
        }
    }

    /// Adopta las sesiones scrcpy persistidas que siguen vivas y borra las que
    /// murieron. Se llama una vez, al arrancar el daemon, antes de servir D-Bus.
    pub async fn recover_sessions(&self) {
        let db = match Db::open(&self.config.db_path()) {
            Ok(db) => db,
            Err(error) => {
                tracing::warn!(%error, "no se pudo abrir la BD para recuperar sesiones");
                return;
            }
        };
        let records = match db.list_sessions() {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(%error, "no se pudieron leer las sesiones persistidas");
                return;
            }
        };
        if records.is_empty() {
            return;
        }
        let serial = self.config.serial();
        let mut to_adopt = Vec::new();
        let mut to_delete = Vec::new();
        for record in records {
            if scrcpy_alive(record.pid, &serial, Some(&record.package)) {
                to_adopt.push(record);
            } else {
                to_delete.push(record.package);
            }
        }
        for package in &to_delete {
            if let Err(error) = db.delete_session(package) {
                tracing::warn!(%error, package = %package, "no se pudo borrar una sesión muerta");
            }
        }
        let mut sessions = self.sessions.lock().await;
        for record in to_adopt {
            if sessions.contains_key(&record.package) {
                continue;
            }
            let log_path = match &record.log_path {
                Some(path) => path.clone(),
                None => self.config.session_log_path(&record.package),
            };
            sessions.insert(
                record.package.clone(),
                ScrcpySession::adopt(record.pid, log_path),
            );
            tracing::info!(package = %record.package, pid = record.pid, "sesión scrcpy adoptada");
        }
    }

    fn persist_session(&self, record: &SessionRecord) -> Result<(), String> {
        let db = Db::open(&self.config.db_path()).map_err(|error| error.to_string())?;
        db.upsert_session(record).map_err(|error| error.to_string())
    }

    fn delete_session_record(&self, package: &str) {
        match Db::open(&self.config.db_path()) {
            Ok(db) => {
                if let Err(error) = db.delete_session(package) {
                    tracing::warn!(%error, package = %package, "no se pudo borrar la sesión persistida");
                }
            }
            Err(error) => tracing::warn!(%error, "no se pudo abrir la BD para borrar la sesión"),
        }
    }
}

struct ScrcpyCmdline {
    serial: Option<String>,
    package: Option<String>,
}

fn scrcpy_alive(pid: u32, serial: &str, package: Option<&str>) -> bool {
    let Ok(bytes) = fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let cmdline = String::from_utf8_lossy(&bytes).replace('\0', " ");
    cmdline_matches(&cmdline, serial, package)
}

fn cmdline_matches(cmdline: &str, serial: &str, package: Option<&str>) -> bool {
    if !cmdline.contains("scrcpy") {
        return false;
    }
    let parsed = parse_scrcpy_cmdline(cmdline);
    if parsed.serial.as_deref() != Some(serial) {
        return false;
    }
    match package {
        Some(expected) => parsed.package.as_deref() == Some(expected),
        None => true,
    }
}

/// Extrae `serial` y `package` de la línea de comandos de scrcpy (tras sustituir
/// los NUL de `/proc/<pid>/cmdline` por espacios).
fn parse_scrcpy_cmdline(cmdline: &str) -> ScrcpyCmdline {
    let tokens = cmdline.split_whitespace().collect::<Vec<_>>();
    let mut serial = None;
    let mut package = None;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            "-s" | "--serial" => {
                serial = tokens.get(i + 1).map(|value| (*value).to_string());
                i += 2;
                continue;
            }
            "--start-app" => {
                package = tokens.get(i + 1).map(|value| (*value).to_string());
                i += 2;
                continue;
            }
            token => {
                if let Some(value) = token.strip_prefix("--serial=") {
                    serial = Some(value.to_string());
                } else if let Some(value) = token.strip_prefix("--start-app=") {
                    package = Some(value.to_string());
                }
            }
        }
        i += 1;
    }
    ScrcpyCmdline { serial, package }
}

/// Convierte el JSON `{package,width,height,maximized,fullscreen,output,scale}`
/// emitido por el script KWin en un `WindowState`. Los campos numéricos y
/// booleanos faltantes caen a valores por defecto; `output` es opcional y
/// `updated_at` se fija al instante actual.
fn parse_window_state_json(json: &str) -> Result<WindowState, String> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|error| format!("JSON de estado de ventana inválido: {error}"))?;
    let package = value
        .get("package")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "falta el campo package".to_string())?
        .to_string();
    let width = value
        .get("width")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;
    let height = value
        .get("height")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;
    if width == 0 && height == 0 {
        return Err("tamaño de ventana vacío".to_string());
    }
    let maximized = value
        .get("maximized")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let fullscreen = value
        .get("fullscreen")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let output = value
        .get("output")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    let scale = value
        .get("scale")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(1.0);

    Ok(WindowState {
        package,
        width,
        height,
        maximized,
        fullscreen,
        output,
        scale,
        updated_at: now_unix(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_serial_and_package_from_cmdline() {
        let cmdline = "scrcpy -s emulator-5556 --start-app=org.foo.bar";
        let parsed = parse_scrcpy_cmdline(cmdline);
        assert_eq!(parsed.serial.as_deref(), Some("emulator-5556"));
        assert_eq!(parsed.package.as_deref(), Some("org.foo.bar"));
    }

    #[test]
    fn parses_long_form_and_separate_args() {
        let parsed = parse_scrcpy_cmdline("scrcpy --serial=emulator-5556 --start-app org.foo");
        assert_eq!(parsed.serial.as_deref(), Some("emulator-5556"));
        assert_eq!(parsed.package.as_deref(), Some("org.foo"));
    }

    #[test]
    fn cmdline_matches_requires_exact_package() {
        let cmdline = "scrcpy -s emulator-5556 --start-app=org.foo.bar";
        assert!(cmdline_matches(
            cmdline,
            "emulator-5556",
            Some("org.foo.bar")
        ));
        // Un package prefijo de otro no debe validar.
        assert!(!cmdline_matches(cmdline, "emulator-5556", Some("org.foo")));
        // Serial distinto no valida.
        assert!(!cmdline_matches(
            cmdline,
            "emulator-5554",
            Some("org.foo.bar")
        ));
    }

    #[test]
    fn cmdline_matches_rejects_non_scrcpy() {
        assert!(!cmdline_matches(
            "other-binary -s emulator-5556 --start-app=org.foo",
            "emulator-5556",
            Some("org.foo")
        ));
    }

    #[test]
    fn cmdline_matches_without_package_ignores_start_app() {
        let cmdline = "scrcpy -s emulator-5556 --start-app=org.foo";
        assert!(cmdline_matches(cmdline, "emulator-5556", None));
    }

    #[test]
    fn parses_window_state_json_full() {
        let json = r#"{"package":"org.foo.bar","width":720,"height":1280,"maximized":true,"fullscreen":false,"output":"DP-1","scale":1.5}"#;
        let state = parse_window_state_json(json).unwrap();
        assert_eq!(state.package, "org.foo.bar");
        assert_eq!(state.width, 720);
        assert_eq!(state.height, 1280);
        assert!(state.maximized);
        assert!(!state.fullscreen);
        assert_eq!(state.output.as_deref(), Some("DP-1"));
        assert_eq!(state.scale, 1.5);
        assert!(state.updated_at > 0);
    }

    #[test]
    fn parses_window_state_json_defaults_missing_fields() {
        let json = r#"{"package":"org.foo.bar","width":552,"height":984,"maximized":false,"fullscreen":false,"output":null,"scale":1.0}"#;
        let state = parse_window_state_json(json).unwrap();
        assert_eq!(state.output, None);
        assert_eq!(state.scale, 1.0);
        assert!(!state.maximized);
        assert!(!state.fullscreen);
    }

    #[test]
    fn rejects_window_state_json_missing_package_or_size() {
        assert!(parse_window_state_json(r#"{"width":720,"height":1280}"#).is_err());
        assert!(parse_window_state_json(r#"{"package":"org.foo"}"#).is_err());
        assert!(parse_window_state_json("basura").is_err());
    }
}
