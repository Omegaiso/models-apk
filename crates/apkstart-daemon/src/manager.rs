use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use apkstart_app::SyncReport;
use apkstart_core::{App, Config, Db, RuntimeStatus, SessionRecord, now_unix};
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
        let emulator = AndroidEmulator::new(self.config.clone());
        emulator.stop().await.map_err(|error| error.to_string())?;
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
        let title = match Db::open(&config.db_path()) {
            Ok(db) => db
                .get_app(package)
                .ok()
                .flatten()
                .map(|app| app.label)
                .unwrap_or_else(|| package.to_string()),
            Err(error) => {
                tracing::warn!(%error, "no se pudo leer la base de datos");
                package.to_string()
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

        let options = ScrcpyOptions::from_config(&config, package, title);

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
}
