use std::fs::{self, OpenOptions};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use apkstart_core::Config;
use serde::{Deserialize, Serialize};
use tokio::process::{Child, Command};
use tokio::time::sleep;

use crate::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrcpyOptions {
    pub package: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    #[serde(default)]
    pub gamepad_uhid: bool,
    /// Tamaño de la ventana del host (no del display virtual). Si ambos son
    /// `Some(> 0)`, scrcpy arranca sin `--flex-display` y con
    /// `--window-width/--window-height`.
    #[serde(default)]
    pub window_width: Option<u32>,
    #[serde(default)]
    pub window_height: Option<u32>,
}

impl ScrcpyOptions {
    pub fn from_config(
        config: &Config,
        package: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self {
            package: package.into(),
            title: title.into(),
            width: config.display_width,
            height: config.display_height,
            dpi: config.display_dpi,
            gamepad_uhid: config.gamepad_uhid,
            window_width: None,
            window_height: None,
        }
    }

    pub fn display_spec(&self) -> String {
        format!("{}x{}/{}", self.width, self.height, self.dpi)
    }
}

/// Argumentos de ventana del host para scrcpy.
///
/// scrcpy 5.0.1 rechaza `--window-width/--window-height` junto a
/// `--flex-display`, así que hay dos modos excluyentes: si hay un tamaño de
/// ventana guardado se aplica sin flex; si no, se conserva el modo flexible.
fn window_args(options: &ScrcpyOptions) -> Vec<String> {
    match (options.window_width, options.window_height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => vec![
            format!("--window-width={width}"),
            format!("--window-height={height}"),
            "--no-window-aspect-ratio-lock".to_string(),
        ],
        _ => vec!["--flex-display".to_string()],
    }
}

/// Sesión scrcpy: proceso hijo vivo o PID adoptado de una ejecución anterior.
///
/// La variante `Adopted` no puede consultar un `ExitStatus` real; la vigilancia
/// se hace sondeando `/proc`/`kill(0)`.
pub enum ScrcpySession {
    Child { child: Child, log_path: PathBuf },
    Adopted { pid: u32, log_path: PathBuf },
}

impl ScrcpySession {
    pub async fn spawn(config: &Config, adb_serial: &str, options: &ScrcpyOptions) -> Result<Self> {
        if !config.scrcpy_path.is_file() {
            return Err(Error::Config(format!(
                "no se encontró scrcpy en {}",
                config.scrcpy_path.display()
            )));
        }

        fs::create_dir_all(config.state_dir.join("sessions"))?;
        let log_path = config.session_log_path(&options.package);
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        let stderr = log.try_clone()?;

        let mut command = Command::new(&config.scrcpy_path);
        crate::display::apply(&mut command);
        command
            .arg("-s")
            .arg(adb_serial)
            .arg(format!("--new-display={}", options.display_spec()))
            .arg(format!("--start-app={}", options.package))
            .args(window_args(options))
            .arg("--display-ime-policy=local")
            .arg("--keep-active")
            .arg("--no-vd-system-decorations")
            .arg(if options.gamepad_uhid {
                "--gamepad=uhid"
            } else {
                "--gamepad=disabled"
            })
            .arg(format!("--window-title={}", options.title))
            .arg("--max-fps=60")
            .arg("--video-bit-rate=8M")
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(stderr))
            .kill_on_drop(false);

        if let Some(server) = &config.scrcpy_server_path
            && server.is_file()
        {
            command.env("SCRCPY_SERVER_PATH", server);
        }

        // SDL3 usa este ID para el app_id de Wayland y la clase de X11.
        command.env("SDL_APP_ID", apkstart_core::app_id(&options.package));
        command.env("SDL_APP_NAME", &options.title);
        command.env("ANDROID_ADB_SERVER_PORT", config.adb_port.to_string());

        // scrcpy invoca `adb` desde PATH; el SDK puede no estar en el PATH del usuario.
        if let Some(adb_dir) = config.adb_path.parent() {
            let mut paths = vec![adb_dir.to_path_buf()];
            if let Some(existing) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(path) = std::env::join_paths(paths) {
                command.env("PATH", path);
            }
        }

        tracing::info!(
            package = %options.package,
            display = %options.display_spec(),
            log = %log_path.display(),
            "lanzando scrcpy"
        );

        let mut child = command
            .spawn()
            .map_err(|error| Error::Scrcpy(format!("no se pudo lanzar scrcpy: {error}")))?;

        sleep(Duration::from_secs(1)).await;
        if let Some(status) = child.try_wait()? {
            let tail = log_tail(&log_path, 20);
            return Err(Error::Scrcpy(format!(
                "scrcpy terminó al arrancar ({status}). Últimas líneas:\n{tail}"
            )));
        }

        // Best-effort: en KDE Wayland, recentra y enfoca la ventana en el
        // monitor activo. Fuera de KDE o sin qdbus no hace nada. También intenta
        // guardar el tamaño real de la ventana para reabrirlo la próxima vez.
        crate::window::spawn_place_on_active_screen(
            config,
            options.package.clone(),
            options.title.clone(),
        );

        Ok(Self::Child { child, log_path })
    }

    /// Adopta una sesión scrcpy existente a partir de su PID (por ejemplo, tras
    /// reiniciar el daemon). El proceso ya no es hijo nuestro, así que no hay
    /// `ExitStatus` que esperar.
    pub fn adopt(pid: u32, log_path: PathBuf) -> Self {
        Self::Adopted { pid, log_path }
    }

    pub fn pid(&self) -> Option<u32> {
        match self {
            Self::Child { child, .. } => child.id(),
            Self::Adopted { pid, .. } => Some(*pid),
        }
    }

    pub fn log_path(&self) -> &std::path::Path {
        match self {
            Self::Child { log_path, .. } | Self::Adopted { log_path, .. } => log_path,
        }
    }

    /// Espera a que la sesión termine. Para un hijo espera su salida; para un
    /// adoptado solo espera a que desaparezca el proceso (sin estado de salida).
    pub async fn wait(&mut self) -> Result<()> {
        match self {
            Self::Child { child, .. } => {
                child.wait().await?;
                Ok(())
            }
            Self::Adopted { pid, .. } => {
                let pid = *pid;
                while process_alive(pid) {
                    sleep(Duration::from_millis(250)).await;
                }
                Ok(())
            }
        }
    }

    pub async fn kill(&mut self) -> Result<()> {
        match self {
            Self::Child { child, .. } => {
                child.kill().await?;
                Ok(())
            }
            Self::Adopted { pid, .. } => {
                let pid = *pid as libc::pid_t;
                // SIGTERM pide a scrcpy que cierre la ventana con limpieza.
                let result = unsafe { libc::kill(pid, libc::SIGTERM) };
                if result != 0 {
                    let error = std::io::Error::last_os_error();
                    if error.raw_os_error() != Some(libc::ESRCH) {
                        return Err(Error::Scrcpy(format!(
                            "no se pudo terminar scrcpy (pid {pid}): {error}"
                        )));
                    }
                }
                Ok(())
            }
        }
    }
}

fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let result = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if result == 0 {
        return true;
    }
    // EPERM: el proceso existe pero no es nuestro; ESRCH: ya no existe.
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn log_tail(path: &std::path::Path, lines: usize) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return "(sin log)".to_string();
    };
    let all = text.lines().collect::<Vec<_>>();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adopted_session_reports_pid_and_log_path() {
        let path = PathBuf::from("/tmp/example.log");
        let session = ScrcpySession::adopt(12345, path.clone());
        assert_eq!(session.pid(), Some(12345));
        assert_eq!(session.log_path(), path.as_path());
    }

    #[test]
    fn process_alive_rejects_zero() {
        assert!(!process_alive(0));
    }

    fn options() -> ScrcpyOptions {
        ScrcpyOptions {
            package: "org.example.app".to_string(),
            title: "Mi App".to_string(),
            width: 552,
            height: 984,
            dpi: 215,
            gamepad_uhid: false,
            window_width: None,
            window_height: None,
        }
    }

    #[test]
    fn window_args_uses_flex_display_without_saved_size() {
        let args = window_args(&options());
        assert_eq!(args, vec!["--flex-display".to_string()]);
    }

    #[test]
    fn window_args_applies_saved_size_without_flex_display() {
        let mut opts = options();
        opts.window_width = Some(720);
        opts.window_height = Some(1280);
        let args = window_args(&opts);
        assert_eq!(
            args,
            vec![
                "--window-width=720".to_string(),
                "--window-height=1280".to_string(),
                "--no-window-aspect-ratio-lock".to_string()
            ]
        );
    }

    #[test]
    fn window_args_ignores_zero_or_partial_saved_size() {
        let mut opts = options();
        opts.window_width = Some(0);
        opts.window_height = Some(1280);
        assert_eq!(window_args(&opts), vec!["--flex-display".to_string()]);

        opts.window_width = Some(720);
        opts.window_height = None;
        assert_eq!(window_args(&opts), vec!["--flex-display".to_string()]);
    }
}
