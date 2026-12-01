mod daemon;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};

use anyhow::{Context, Result, bail};
use apkstart_apk::read_apk;
use apkstart_app::{SyncReport, install_apk, sync_apps};
use apkstart_core::{
    Config, Db, DesktopPaths, UsbPassthrough, check_for_update, download_asset, now_unix,
};
use apkstart_engine::{
    Adb, AndroidEmulator, Check, ScrcpyOptions, ScrcpySession, SharedFolder, list_host_devices,
    parse_dumpsys,
};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "apkstart",
    version,
    about = "Gestor de aplicaciones Android para Linux",
    long_about = "ApkStart arranca Android en un emulador headless y abre cada aplicación en su propia ventana Wayland."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Comprueba KVM, SDK, emulador, scrcpy y la sesión de escritorio.
    Doctor,
    /// Registra la integración con el escritorio y la asociación de APK.
    Setup,
    /// Sincroniza las apps instaladas dentro de Android con el escritorio Linux.
    Sync {
        /// Vuelve a registrar también las apps ya conocidas.
        #[arg(long)]
        refresh: bool,
        /// No imprime el resultado; para el timer de sincronización.
        #[arg(long)]
        quiet: bool,
        /// Sale sin error si el runtime está apagado.
        #[arg(long)]
        if_running: bool,
    },
    /// Gestiona el runtime Android headless.
    Runtime {
        #[command(subcommand)]
        command: RuntimeCommand,
    },
    /// Instala un APK y lo registra en la base de datos.
    Install {
        /// Ruta al archivo .apk.
        apk: PathBuf,
        /// Abre la app en su ventana al terminar la instalación.
        #[arg(long)]
        launch: bool,
    },
    /// Lanza una app instalada en su propia ventana.
    Launch {
        /// Package Android, por ejemplo org.fdroid.fdroid.
        package: String,
        /// Título de ventana; por defecto, el label del APK registrado.
        #[arg(long)]
        title: Option<String>,
        /// Tamaño inicial en píxeles, por ejemplo 900x1600.
        #[arg(long)]
        size: Option<String>,
        /// Densidad del display virtual; por defecto, la de la configuración.
        #[arg(long)]
        dpi: Option<u32>,
    },
    /// Lista las apps registradas o, si no hay registro, las instaladas en Android.
    List {
        #[arg(long)]
        json: bool,
        /// Incluye paquetes del sistema al consultar Android.
        #[arg(long)]
        all: bool,
    },
    /// Desinstala una app de Android y de la base de datos.
    Uninstall {
        package: String,
        #[arg(long)]
        keep_data: bool,
    },
    /// Cierra la ventana de una app (requiere apkstartd).
    Stop {
        /// Package Android.
        package: String,
    },
    /// Lista y configura cámara, micrófono y gamepad.
    Peripherals {
        /// Salida JSON para la UI.
        #[arg(long)]
        json: bool,
        /// Modo de cámara trasera: emulated, none, webcam0, ...
        #[arg(long)]
        camera_back: Option<String>,
        /// Modo de cámara frontal: emulated, none, webcam0, ...
        #[arg(long)]
        camera_front: Option<String>,
        /// Micrófono del host: on/off.
        #[arg(long)]
        host_audio: Option<String>,
        /// Gamepad UHID: on/off.
        #[arg(long)]
        gamepad: Option<String>,
        /// Prueba un periférico: audio, microphone, camera, gamepad o clipboard.
        #[arg(long)]
        test: Option<String>,
    },
    /// Gestiona la carpeta compartida host <-> Android.
    Shared {
        /// Salida JSON.
        #[arg(long)]
        json: bool,
        /// Fuerza una sincronización ahora.
        #[arg(long)]
        sync: bool,
        /// Abre la carpeta del host con xdg-open.
        #[arg(long)]
        open: bool,
        /// Activa o desactiva la sincronización: on/off.
        #[arg(long)]
        enable: Option<String>,
        /// Cambia la carpeta del host.
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Lista o activa el puente de notificaciones Android -> escritorio.
    Notifications {
        /// Salida JSON.
        #[arg(long)]
        json: bool,
        /// Lista las notificaciones activas leídas de Android.
        #[arg(long)]
        list: bool,
        /// Activa o desactiva el puente: on/off.
        #[arg(long)]
        enable: Option<String>,
    },
    /// Lista y configura dispositivos USB pasados al emulador.
    Usb {
        /// Salida JSON.
        #[arg(long)]
        json: bool,
        /// Añade un dispositivo por VID:PID (repetible o separado por comas).
        #[arg(long, value_delimiter = ',')]
        attach: Vec<String>,
        /// Quita un dispositivo por VID:PID (repetible o separado por comas).
        #[arg(long, value_delimiter = ',')]
        detach: Vec<String>,
        /// Quita todos los dispositivos configurados.
        #[arg(long)]
        clear: bool,
        /// Reinicia Android para aplicar los cambios.
        #[arg(long)]
        restart: bool,
    },
    /// Configura el proxy HTTP y el servidor DNS del emulador.
    Network {
        /// Salida JSON.
        #[arg(long)]
        json: bool,
        /// Proxy HTTP, por ejemplo http://localhost:8080 (usa `none` para quitar).
        #[arg(long)]
        proxy: Option<String>,
        /// Servidor DNS, por ejemplo 1.1.1.1 (usa `none` para quitar).
        #[arg(long)]
        dns: Option<String>,
    },
    /// Comprueba y descarga/instala actualizaciones desde GitHub Releases.
    Update {
        /// Solo comprueba; es el comportamiento por defecto.
        #[arg(long)]
        check: bool,
        /// Salida JSON.
        #[arg(long)]
        json: bool,
        /// Descarga el asset compatible sin instalarlo.
        #[arg(long)]
        download: bool,
        /// Instala el .deb descargado (requiere --yes y Debian/Ubuntu).
        #[arg(long)]
        install: bool,
        /// Confirma la instalación sin preguntar.
        #[arg(long)]
        yes: bool,
        /// Activa/desactiva el aviso automático: on/off.
        #[arg(long)]
        auto: Option<String>,
    },
    /// Muestra la ruta de configuración y el estado de la UI de ajustes.
    Settings,
    /// Exporta logs y diagnóstico a un directorio.
    ExportLog,
}

#[derive(Debug, Subcommand)]
enum RuntimeCommand {
    /// Estado actual del emulador.
    Status {
        /// Salida JSON para la UI.
        #[arg(long)]
        json: bool,
    },
    /// Arranca el emulador y espera a que Android termine de bootear.
    Start,
    /// Detiene el emulador.
    Stop,
    /// Reinicia el emulador para aplicar cámara o micrófono.
    Restart,
}

#[tokio::main]
async fn main() {
    init_tracing();
    let cli = Cli::parse();
    if let Err(error) = run(cli).await {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<()> {
    let config = Config::load().context("cargando configuración")?;
    match cli.command {
        Command::Doctor => doctor(&config).await,
        Command::Setup => setup(&config).await,
        Command::Sync {
            refresh,
            quiet,
            if_running,
        } => sync(&config, refresh, quiet, if_running).await,
        Command::Runtime { command } => runtime(&config, command).await,
        Command::Install { apk, launch } => install(&config, &apk, launch).await,
        Command::Launch {
            package,
            title,
            size,
            dpi,
        } => launch(&config, package, title, size, dpi).await,
        Command::List { json, all } => list(&config, json, all).await,
        Command::Uninstall { package, keep_data } => uninstall(&config, &package, keep_data).await,
        Command::Stop { package } => stop(&package).await,
        Command::Peripherals {
            json,
            camera_back,
            camera_front,
            host_audio,
            gamepad,
            test,
        } => {
            peripherals(
                &config,
                json,
                camera_back,
                camera_front,
                host_audio,
                gamepad,
                test,
            )
            .await
        }
        Command::Shared {
            json,
            sync,
            open,
            enable,
            dir,
        } => shared(&config, json, sync, open, enable, dir).await,
        Command::Notifications { json, list, enable } => {
            notifications(&config, json, list, enable).await
        }
        Command::Usb {
            json,
            attach,
            detach,
            clear,
            restart,
        } => usb(&config, json, attach, detach, clear, restart).await,
        Command::Network { json, proxy, dns } => network(&config, json, proxy, dns).await,
        Command::Update {
            check,
            json,
            download,
            install,
            yes,
            auto,
        } => update(&config, check, json, download, install, yes, auto).await,
        Command::Settings => settings(&config),
        Command::ExportLog => export_log(&config).await,
    }
}

async fn doctor(config: &Config) -> Result<()> {
    let emulator = AndroidEmulator::new(config.clone());
    let checks = emulator.checks();
    println!("ApkStart doctor");
    println!("  configuración: {}", Config::config_path().display());
    println!("  SDK:           {}", config.sdk_root.display());
    println!();
    let mut critical_failure = false;
    for check in &checks {
        print_check(check);
        critical_failure |= check.critical && !check.ok;
    }

    let status = emulator.status().await;
    println!();
    print_runtime_status(&status);
    if critical_failure {
        println!("\nFaltan requisitos críticos. Corrige los [FAIL] antes de continuar.");
        std::process::exit(1);
    }
    Ok(())
}

async fn setup(config: &Config) -> Result<()> {
    let executable = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("apkstart"));
    let paths = DesktopPaths::default();
    let handler = apkstart_core::desktop::install_mime_handler(&executable, &paths)
        .context("creando el handler de APK")?;
    let registered = apkstart_core::desktop::register_mime_default();
    apkstart_core::desktop::refresh_caches(&paths);

    println!("Integración de escritorio instalada");
    println!("  handler: {}", handler.display());
    println!("  MIME:    {}", apkstart_core::desktop::APK_MIME);
    if registered {
        println!("  doble clic en un APK: listo");
    } else {
        println!("  aviso: no se pudo fijar el handler con xdg-mime; revisa xdg-utils");
    }

    match install_settings_entry(&executable) {
        Ok(Some(path)) => println!("  ajustes GTK: {}", path.display()),
        Ok(None) => println!("  aviso: no se encontró apkstart-settings junto al binario"),
        Err(error) => println!("  aviso: no se pudo crear el acceso a ajustes: {error}"),
    }

    match install_daemon_service(&executable) {
        Ok(true) => {
            remove_legacy_sync_timer();
            println!("  apkstartd: servicio de usuario activo (sync cada 15 s)");
        }
        Ok(false) => {
            match install_sync_timer(&executable) {
                Ok(true) => println!("  sincronización automática: timer de 15 s activo"),
                _ => println!(
                    "  aviso: no se pudo activar la sincronización automática de systemd --user"
                ),
            }
            println!("  aviso: no se encontró apkstartd junto al binario");
        }
        Err(error) => {
            match install_sync_timer(&executable) {
                Ok(true) => println!("  sincronización automática: timer de 15 s activo"),
                _ => println!(
                    "  aviso: no se pudo activar la sincronización automática de systemd --user"
                ),
            }
            println!("  aviso: no se pudo instalar apkstartd: {error}");
        }
    }

    let emulator = AndroidEmulator::new(config.clone());
    if emulator.is_online().await {
        match sync_report(config, false, false).await {
            Ok(report) if report.added > 0 || report.removed > 0 => println!(
                "Apps añadidas: {}; eliminadas: {}",
                report.added, report.removed
            ),
            Ok(_) => println!("No hay apps Android nuevas que registrar."),
            Err(error) => eprintln!("aviso: no se pudieron sincronizar las apps: {error:#}"),
        }
    } else {
        println!("Runtime apagado; ejecuta `apkstart sync` con Android encendido.");
    }

    println!();
    println!("Las apps instaladas aparecen en el menú y en el escritorio con su icono.");
    println!("Para ejecutar APKs como binarios (./app.apk), desde el repo:");
    println!(
        "  sudo packaging/binfmt/install.sh {}",
        executable.display()
    );
    println!("  chmod +x app.apk && ./app.apk");
    Ok(())
}

fn install_sync_timer(executable: &Path) -> Result<bool> {
    let Some(config_dir) = dirs::config_dir() else {
        return Ok(false);
    };
    let unit_dir = config_dir.join("systemd/user");
    fs::create_dir_all(&unit_dir)?;
    let exec = systemd_quote(&executable.to_string_lossy());
    let service = format!(
        "[Unit]\n\
         Description=Sincronizar apps Android instaladas (models-apk)\n\
         \n\
         [Service]\n\
         Type=oneshot\n\
         ExecStart={exec} sync --if-running --quiet\n"
    );
    let timer = "[Unit]\n\
                 Description=Sincronizar apps Android instaladas (models-apk)\n\
                 \n\
                 [Timer]\n\
                 OnBootSec=20s\n\
                 OnUnitActiveSec=15s\n\
                 AccuracySec=2s\n\
                 Unit=apkstart-sync.service\n\
                 \n\
                 [Install]\n\
                 WantedBy=timers.target\n";
    fs::write(unit_dir.join("apkstart-sync.service"), service)?;
    fs::write(unit_dir.join("apkstart-sync.timer"), timer)?;

    let reload = ProcessCommand::new("systemctl")
        .args(["--user", "daemon-reload"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !reload {
        return Ok(false);
    }
    let enabled = ProcessCommand::new("systemctl")
        .args(["--user", "enable", "--now", "apkstart-sync.timer"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    Ok(enabled)
}

fn install_settings_entry(executable: &Path) -> Result<Option<PathBuf>> {
    let settings = executable.with_file_name("apkstart-settings");
    if !settings.is_file() {
        return Ok(None);
    }
    let Some(data_dir) = dirs::data_dir() else {
        return Ok(None);
    };
    let applications = data_dir.join("applications");
    fs::create_dir_all(&applications)?;
    let path = applications.join("io.github.apkstart.Settings.desktop");
    let exec = format!("\"{}\"", escape_desktop_exec(&settings.to_string_lossy()));
    let content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=models-apk\n\
         Comment=Administrar aplicaciones Android\n\
         Exec={exec}\n\
         Icon=system-software-install\n\
         Terminal=false\n\
         Categories=Settings;System;\n\
         StartupNotify=true\n\
         StartupWMClass=io.github.apkstart.Settings\n"
    );
    fs::write(&path, content)?;
    apkstart_core::desktop::refresh_caches(&DesktopPaths::default());
    Ok(Some(path))
}

fn escape_desktop_exec(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`")
}

fn remove_legacy_sync_timer() {
    let _ = ProcessCommand::new("systemctl")
        .args(["--user", "disable", "--now", "apkstart-sync.timer"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    if let Some(config_dir) = dirs::config_dir() {
        let unit_dir = config_dir.join("systemd/user");
        let _ = fs::remove_file(unit_dir.join("apkstart-sync.timer"));
        let _ = fs::remove_file(unit_dir.join("apkstart-sync.service"));
        let _ = ProcessCommand::new("systemctl")
            .args(["--user", "daemon-reload"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn install_daemon_service(executable: &Path) -> Result<bool> {
    let daemon = executable.with_file_name("apkstartd");
    if !daemon.is_file() {
        return Ok(false);
    }
    let Some(config_dir) = dirs::config_dir() else {
        return Ok(false);
    };
    let unit_dir = config_dir.join("systemd/user");
    fs::create_dir_all(&unit_dir)?;
    let dbus_dir = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("dbus-1/services");
    fs::create_dir_all(&dbus_dir)?;

    let exec = systemd_quote(&daemon.to_string_lossy());
    let service = format!(
        "[Unit]\n\
         Description=Daemon de models-apk (apkstartd)\n\
         \n\
         [Service]\n\
         Type=dbus\n\
         BusName=org.apkstart.Manager1\n\
         Slice=models-apk.slice\n\
         CPUAccounting=yes\n\
         MemoryAccounting=yes\n\
         IOAccounting=yes\n\
         MemoryHigh=4G\n\
         MemoryMax=5G\n\
         MemorySwapMax=2G\n\
         ExecStart={exec}\n\
         Restart=on-failure\n\
         RestartSec=3\n\
         KillMode=process\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n"
    );
    fs::write(unit_dir.join("apkstartd.service"), service)?;
    let activation = "[D-BUS Service]\n\
                      Name=org.apkstart.Manager1\n\
                      Exec=/usr/bin/systemctl --user start apkstartd.service\n";
    fs::write(dbus_dir.join("org.apkstart.Manager1.service"), activation)?;

    let reload = ProcessCommand::new("systemctl")
        .args(["--user", "daemon-reload"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !reload {
        return Ok(false);
    }
    let enabled = ProcessCommand::new("systemctl")
        .args(["--user", "enable", "apkstartd.service"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !enabled {
        return Ok(false);
    }
    let restarted = ProcessCommand::new("systemctl")
        .args(["--user", "restart", "apkstartd.service"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    Ok(restarted)
}

fn systemd_quote(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
    )
}

fn print_check(check: &Check) {
    let tag = if check.ok {
        "[OK]  "
    } else if check.critical {
        "[FAIL]"
    } else {
        "[WARN]"
    };
    println!("{tag} {:<16} {}", check.name, check.detail);
}

fn print_runtime_status(status: &apkstart_core::RuntimeStatus) {
    println!(
        "Runtime: {}  serial={}  boot_completed={}",
        status.state.as_str(),
        status.serial.as_deref().unwrap_or("-"),
        status.boot_completed
    );
    if let Some(message) = &status.message {
        println!("  {message}");
    }
}

async fn runtime(config: &Config, command: RuntimeCommand) -> Result<()> {
    let emulator = AndroidEmulator::new(config.clone());
    match command {
        RuntimeCommand::Status { json } => {
            let status = match daemon::runtime_status().await {
                daemon::Call::Ok(json) => serde_json::from_str(&json)
                    .context("respuesta de estado inválida del daemon")?,
                daemon::Call::Unavailable => emulator.status().await,
                daemon::Call::Failed(error) => bail!("apkstartd: {error}"),
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&status)?);
                return Ok(());
            }
            print_runtime_status(&status);
            if status.boot_completed {
                let adb = Adb::new(config);
                let packages = adb.list_packages(true).await.unwrap_or_default();
                println!("Apps de terceros instaladas: {}", packages.len());
            }
        }
        RuntimeCommand::Start => start_emulator(config, &emulator).await?,
        RuntimeCommand::Stop => stop_emulator(&emulator).await?,
        RuntimeCommand::Restart => {
            println!("Reiniciando Android headless (aplicando periféricos)...");
            stop_emulator(&emulator).await?;
            start_emulator(config, &emulator).await?;
        }
    }
    Ok(())
}

async fn start_emulator(config: &Config, emulator: &AndroidEmulator) -> Result<()> {
    println!("Arrancando Android headless (esto puede tardar)...");
    let status = match daemon::start_runtime().await {
        daemon::Call::Ok(json) => {
            Some(serde_json::from_str(&json).context("respuesta de arranque inválida del daemon")?)
        }
        daemon::Call::Unavailable => {
            emulator.start().await.context("arrancando el runtime")?;
            None
        }
        daemon::Call::Failed(error) => bail!("apkstartd: {error}"),
    };
    if let Some(status) = status {
        print_runtime_status(&status);
    }
    println!("Runtime listo: {}", config.serial());
    println!("Log del emulador: {}", config.emulator_log_path().display());
    match sync_report(config, false, false).await {
        Ok(report) if report.added > 0 || report.removed > 0 => {
            println!(
                "Apps actualizadas en el escritorio: +{} / -{}",
                report.added, report.removed
            );
        }
        Ok(_) => {}
        Err(error) => eprintln!("aviso: no se pudieron sincronizar las apps: {error:#}"),
    }
    Ok(())
}

async fn stop_emulator(emulator: &AndroidEmulator) -> Result<()> {
    match daemon::stop_runtime().await {
        daemon::Call::Ok(json) => {
            let status: apkstart_core::RuntimeStatus =
                serde_json::from_str(&json).context("respuesta de parada inválida del daemon")?;
            print_runtime_status(&status);
        }
        daemon::Call::Unavailable => {
            emulator.stop().await.context("deteniendo el runtime")?;
        }
        daemon::Call::Failed(error) => bail!("apkstartd: {error}"),
    }
    println!("Runtime detenido");
    Ok(())
}

async fn install(config: &Config, apk: &Path, launch_after: bool) -> Result<()> {
    if !apk.is_file() {
        bail!("no existe el APK: {}", apk.display());
    }
    let info = read_apk(apk).with_context(|| format!("leyendo {}", apk.display()))?;
    println!(
        "APK: {} ({}) {}",
        info.label,
        info.package,
        info.version_name.as_deref().unwrap_or("sin versión")
    );
    if let Some(activity) = &info.main_activity {
        println!("  activity: {activity}");
    }
    if !info.abis.is_empty() {
        println!("  ABIs: {}", info.abis.join(", "));
    }
    if let Some(min_sdk) = info.min_sdk {
        println!("  minSdk: {min_sdk}");
    }

    match daemon::install(apk, launch_after).await {
        daemon::Call::Ok(package) => {
            println!("Instalado: {package}");
            println!("Lánzalo con: apkstart launch {package}");
            return Ok(());
        }
        daemon::Call::Unavailable => {
            tracing::debug!("apkstartd no disponible; instalando en modo directo");
        }
        daemon::Call::Failed(error) => bail!("apkstartd: {error}"),
    }

    let installed = install_apk(config, apk, &launcher_path(), false).await?;
    println!("Instalado: {}", installed.app.package);
    println!("Lánzalo con: apkstart launch {}", installed.app.package);

    if launch_after {
        launch(
            config,
            installed.app.package,
            Some(installed.app.label),
            None,
            None,
        )
        .await?;
    }
    Ok(())
}

fn launcher_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("apkstart"))
}

async fn sync(config: &Config, refresh: bool, quiet: bool, if_running: bool) -> Result<()> {
    let emulator = AndroidEmulator::new(config.clone());
    if !emulator.is_online().await {
        if if_running {
            return Ok(());
        }
        bail!("runtime detenido; arranca con `apkstart runtime start`");
    }
    let report = sync_report(config, refresh, quiet).await?;
    if !quiet {
        println!(
            "Apps añadidas: {}; eliminadas: {}",
            report.added, report.removed
        );
    }
    Ok(())
}

async fn sync_report(config: &Config, refresh: bool, quiet: bool) -> Result<SyncReport> {
    match daemon::sync(refresh).await {
        daemon::Call::Ok((added, removed)) => Ok(SyncReport {
            added: added as usize,
            removed: removed as usize,
        }),
        daemon::Call::Unavailable => sync_apps(config, refresh, quiet, &launcher_path())
            .await
            .context("sincronizando apps"),
        daemon::Call::Failed(error) => bail!("apkstartd: {error}"),
    }
}

async fn launch(
    config: &Config,
    package: String,
    title: Option<String>,
    size: Option<String>,
    dpi: Option<u32>,
) -> Result<()> {
    // El daemon es el dueño de las sesiones cuando está disponible. Las
    // opciones de tamaño/título aún no viajan por D-Bus, así que en ese caso
    // se usa el camino directo.
    if title.is_none() && size.is_none() && dpi.is_none() {
        match daemon::launch(&package).await {
            daemon::Call::Ok(pid) => {
                if let Ok(db) = Db::open(&config.db_path()) {
                    let _ = db.touch_launched(&package, now_unix());
                }
                println!("Ventana lanzada: {package} (daemon pid={pid})");
                return Ok(());
            }
            daemon::Call::Unavailable => {}
            daemon::Call::Failed(error) => bail!("apkstartd: {error}"),
        }
    }

    let db = Db::open(&config.db_path()).ok();
    let app = db
        .as_ref()
        .and_then(|db| db.get_app(&package).ok().flatten());
    let window_title = title
        .or_else(|| app.as_ref().map(|app| app.label.clone()))
        .unwrap_or_else(|| package.clone());

    let (mut width, mut height) = (config.display_width, config.display_height);
    if let Some(size) = size {
        let (w, h) = parse_size(&size)?;
        width = w;
        height = h;
    }

    let emulator = AndroidEmulator::new(config.clone());
    let adb = emulator
        .ensure_running()
        .await
        .context("preparando el runtime Android")?;

    let options = ScrcpyOptions {
        package: package.clone(),
        title: window_title,
        width,
        height,
        dpi: dpi.unwrap_or(config.display_dpi),
        gamepad_uhid: config.gamepad_uhid,
        window_width: None,
        window_height: None,
    };
    let session = ScrcpySession::spawn(config, adb.serial(), &options)
        .await
        .context("lanzando la ventana de la app")?;

    if let Some(db) = &db {
        let _ = db.touch_launched(&package, now_unix());
    }

    println!(
        "Ventana lanzada: {} (pid={}, log={})",
        package,
        session
            .pid()
            .map_or_else(|| "-".to_string(), |pid| pid.to_string()),
        session.log_path().display()
    );
    Ok(())
}

async fn list(config: &Config, json: bool, all: bool) -> Result<()> {
    let apps = Db::open(&config.db_path())
        .ok()
        .and_then(|db| db.list_apps().ok())
        .unwrap_or_default();

    if !apps.is_empty() {
        if json {
            println!("{}", serde_json::to_string_pretty(&apps)?);
        } else {
            println!(
                "{:<40} {:<28} {:<10} ACTIVITY",
                "PACKAGE", "LABEL", "VERSIÓN"
            );
            for app in apps {
                println!(
                    "{:<40} {:<28} {:<10} {}",
                    app.package,
                    app.label,
                    app.version_name.as_deref().unwrap_or("-"),
                    app.activity.as_deref().unwrap_or("-")
                );
            }
        }
        return Ok(());
    }

    let emulator = AndroidEmulator::new(config.clone());
    if !emulator.is_online().await {
        println!("No hay apps registradas y el runtime está detenido.");
        return Ok(());
    }
    let adb = Adb::new(config);
    let packages = adb
        .list_packages(!all)
        .await
        .context("listando paquetes de Android")?;
    if json {
        let values = packages
            .into_iter()
            .map(|package| serde_json::json!({ "package": package }))
            .collect::<Vec<_>>();
        println!("{}", serde_json::to_string_pretty(&values)?);
    } else {
        for package in packages {
            println!("{package}");
        }
    }
    Ok(())
}

async fn uninstall(config: &Config, package: &str, keep_data: bool) -> Result<()> {
    let emulator = AndroidEmulator::new(config.clone());
    if emulator.is_online().await {
        let adb = Adb::new(config);
        adb.uninstall(package, keep_data)
            .await
            .context("desinstalando de Android")?;
    }
    if !keep_data {
        if let Ok(db) = Db::open(&config.db_path()) {
            db.delete_app(package)
                .context("borrando de la base de datos")?;
        }
        let paths = DesktopPaths::default();
        apkstart_core::desktop::remove(package, &paths)
            .context("borrando la entrada de escritorio")?;
        apkstart_core::desktop::refresh_caches(&paths);
    }
    println!("Desinstalado: {package}");
    Ok(())
}

async fn stop(package: &str) -> Result<()> {
    match daemon::stop_app(package).await {
        daemon::Call::Ok(true) => println!("Sesión cerrada: {package}"),
        daemon::Call::Ok(false) => println!("No había una ventana abierta: {package}"),
        daemon::Call::Unavailable => {
            bail!("apkstartd no está disponible; no se pudo cerrar la ventana")
        }
        daemon::Call::Failed(error) => bail!("apkstartd: {error}"),
    }
    Ok(())
}

async fn peripherals(
    config: &Config,
    json: bool,
    camera_back: Option<String>,
    camera_front: Option<String>,
    host_audio: Option<String>,
    gamepad: Option<String>,
    test: Option<String>,
) -> Result<()> {
    let mut config = config.clone();
    let mut changed = false;
    if let Some(value) = camera_back {
        config.camera_back = normalize_camera_mode(&value);
        changed = true;
    }
    if let Some(value) = camera_front {
        config.camera_front = normalize_camera_mode(&value);
        changed = true;
    }
    if let Some(value) = host_audio {
        config.host_audio_input = parse_toggle(&value)?;
        changed = true;
    }
    if let Some(value) = gamepad {
        config.gamepad_uhid = parse_toggle(&value)?;
        changed = true;
    }
    if changed {
        config
            .save_peripheral_settings()
            .context("guardando ajustes de periféricos")?;
    }

    if let Some(target) = test {
        return run_peripheral_test(&config, &target).await;
    }

    let webcams = list_webcams(&config);
    let (audio_server, microphone) = audio_report();
    let gamepads = list_gamepads();
    let runtime_running = AndroidEmulator::new(config.clone()).is_online().await;

    if json {
        let report = serde_json::json!({
            "camera_back": config.camera_back,
            "camera_front": config.camera_front,
            "host_audio_input": config.host_audio_input,
            "gamepad_uhid": config.gamepad_uhid,
            "webcams": webcams,
            "audio_server": audio_server,
            "microphone": microphone,
            "gamepads": gamepads,
            "usb_passthrough": config.usb_passthrough,
            "runtime_running": runtime_running,
            "config_path": Config::config_path().display().to_string(),
        });
        println!("{}", serde_json::to_string(&report)?);
        return Ok(());
    }

    println!("Periféricos");
    println!("  Cámara trasera: {}", config.camera_back);
    println!("  Cámara frontal: {}", config.camera_front);
    println!(
        "  Micrófono host: {}",
        if config.host_audio_input {
            "activado"
        } else {
            "desactivado"
        }
    );
    println!(
        "  Gamepad UHID:   {}",
        if config.gamepad_uhid {
            "activado"
        } else {
            "desactivado"
        }
    );
    println!(
        "  Webcams:        {}",
        if webcams.is_empty() {
            "ninguna detectada".to_string()
        } else {
            webcams.join(", ")
        }
    );
    println!(
        "  Audio:          {}",
        audio_server.as_deref().unwrap_or("sin servidor de audio")
    );
    println!(
        "  Micrófono:      {}",
        microphone.as_deref().unwrap_or("sin fuente por defecto")
    );
    println!(
        "  Gamepads:       {}",
        if gamepads.is_empty() {
            "ninguno detectado".to_string()
        } else {
            gamepads.join(", ")
        }
    );
    println!(
        "  Runtime:        {}",
        if runtime_running {
            "en ejecución"
        } else {
            "detenido"
        }
    );
    println!("  Configuración:  {}", Config::config_path().display());
    if changed {
        println!();
        println!("Ajustes guardados.");
        println!(
            "Cámara y micrófono se aplican al reiniciar Android; el gamepad, a la próxima ventana."
        );
    }
    Ok(())
}

async fn run_peripheral_test(config: &Config, target: &str) -> Result<()> {
    match target.trim().to_ascii_lowercase().as_str() {
        "audio" => test_audio(),
        "microphone" | "mic" | "micro" => test_microphone(),
        "camera" | "camara" | "cámara" => {
            let _ = daemon::stop_app("com.android.camera2").await;
            launch(config, "com.android.camera2".to_string(), None, None, None).await
        }
        "gamepad" | "mando" => test_gamepad(),
        "clipboard" | "portapapeles" => test_clipboard(),
        other => bail!(
            "prueba desconocida: {other} (usa audio, microphone, camera, gamepad o clipboard)"
        ),
    }
}

fn test_audio() -> Result<()> {
    let path = std::env::temp_dir().join("apkstart-test-tone.wav");
    write_test_tone(&path)?;
    let result = play_wav(&path);
    let _ = fs::remove_file(&path);
    result?;
    println!("Tono de prueba reproducido en la salida de audio del host.");
    Ok(())
}

fn write_test_tone(path: &Path) -> Result<()> {
    let sample_rate = 48_000u32;
    let samples = sample_rate * 7 / 10;
    let data_len = samples * 2;
    let mut data = Vec::with_capacity(44 + data_len as usize);
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&(36 + data_len).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&sample_rate.to_le_bytes());
    data.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&16u16.to_le_bytes());
    data.extend_from_slice(b"data");
    data.extend_from_slice(&data_len.to_le_bytes());
    for index in 0..samples {
        let time = index as f32 / sample_rate as f32;
        let fade = (1.0 - index as f32 / samples as f32).min(1.0);
        let sample =
            ((time * 440.0 * 2.0 * std::f32::consts::PI).sin() * 0.25 * fade * i16::MAX as f32)
                as i16;
        data.extend_from_slice(&sample.to_le_bytes());
    }
    fs::write(path, data)?;
    Ok(())
}

fn play_wav(path: &Path) -> Result<()> {
    for player in ["paplay", "pw-play", "aplay"] {
        if let Ok(status) = ProcessCommand::new(player).arg(path).status()
            && status.success()
        {
            return Ok(());
        }
    }
    bail!("no se pudo reproducir el tono (instala paplay, pw-play o aplay)")
}

fn test_microphone() -> Result<()> {
    let path = std::env::temp_dir().join("apkstart-test-mic.wav");
    let recorded = ProcessCommand::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "pulse",
            "-i",
            "default",
            "-t",
            "2",
            "-y",
        ])
        .arg(&path)
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !recorded {
        let status = ProcessCommand::new("timeout")
            .args([
                "3",
                "parecord",
                "--format=s16le",
                "--rate=48000",
                "--channels=1",
                "--file-format=wav",
            ])
            .arg(&path)
            .status();
        if !matches!(status, Ok(status) if status.success() || status.code() == Some(124)) {
            let _ = fs::remove_file(&path);
            bail!("no se pudo grabar del micrófono (instala ffmpeg o parecord)");
        }
    }
    let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
    if size <= 44 {
        let _ = fs::remove_file(&path);
        bail!("la grabación quedó vacía; revisa la fuente por defecto de PipeWire/PulseAudio");
    }
    let result = play_wav(&path);
    let _ = fs::remove_file(&path);
    result?;
    println!("Grabación de prueba del micrófono reproducida.");
    Ok(())
}

fn find_js_device() -> Option<PathBuf> {
    let entries = fs::read_dir("/dev/input").ok()?;
    let mut devices = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.starts_with("js"))
                .unwrap_or(false)
        })
        .collect::<Vec<_>>();
    devices.sort();
    devices.into_iter().next()
}

fn parse_joystick_events(bytes: &[u8]) -> Vec<String> {
    let mut events = Vec::new();
    for chunk in bytes.as_chunks::<8>().0 {
        let value = i16::from_le_bytes([chunk[4], chunk[5]]);
        let kind = chunk[6];
        let number = chunk[7];
        let description = match kind {
            0x01 => format!(
                "Botón {number}: {}",
                if value == 0 { "soltado" } else { "pulsado" }
            ),
            0x02 => format!("Eje {number}: {value}"),
            _ => format!("Evento {kind} #{number}: {value}"),
        };
        events.push(description);
    }
    events
}

fn test_gamepad() -> Result<()> {
    let Some(device) = find_js_device() else {
        bail!("no hay ningún gamepad en /dev/input/js*");
    };
    println!("Mueve el mando durante 6 s ({})...", device.display());
    let output = ProcessCommand::new("timeout")
        .args(["6", "cat"])
        .arg(&device)
        .output()
        .context("leyendo el gamepad")?;
    let events = parse_joystick_events(&output.stdout);
    if events.is_empty() {
        println!("No se recibieron eventos. ¿Está el mando conectado y despierto?");
    } else {
        println!("Eventos detectados: {}", events.len());
        for event in events.iter().take(12) {
            println!("  {event}");
        }
    }
    Ok(())
}

fn test_clipboard() -> Result<()> {
    let text = "models-apk: prueba de portapapeles";
    if let Ok(status) = ProcessCommand::new("qdbus6")
        .args(["org.kde.klipper", "/klipper", "setClipboardContents", text])
        .status()
        && status.success()
    {
        println!("Texto copiado con Klipper. Pégalo en Android con Ctrl+V.");
        return Ok(());
    }
    for (program, args) in [
        ("wl-copy", vec![text]),
        ("xclip", vec!["-selection", "clipboard", text]),
        ("xsel", vec!["--clipboard", "--input", text]),
    ] {
        if let Ok(mut child) = ProcessCommand::new(program).args(&args).spawn() {
            let _ = child.wait();
            println!("Texto copiado con {program}. Pégalo en Android con Ctrl+V.");
            return Ok(());
        }
    }
    bail!("no hay herramienta de portapapeles (Klipper, wl-copy, xclip o xsel)")
}

async fn shared(
    config: &Config,
    json: bool,
    sync: bool,
    open: bool,
    enable: Option<String>,
    dir: Option<PathBuf>,
) -> Result<()> {
    let mut config = config.clone();
    let mut changed = false;
    if let Some(value) = enable {
        config.shared_enabled = parse_toggle(&value)?;
        changed = true;
    }
    if let Some(dir) = dir {
        config.shared_dir = dir;
        changed = true;
    }
    if changed {
        config
            .save_shared_settings()
            .context("guardando ajustes de carpeta compartida")?;
        if config.shared_enabled {
            fs::create_dir_all(&config.shared_dir)?;
        }
    }

    if open {
        fs::create_dir_all(&config.shared_dir)?;
        let status = ProcessCommand::new("xdg-open")
            .arg(&config.shared_dir)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            println!(
                "Abre la carpeta manualmente: {}",
                config.shared_dir.display()
            );
        }
    }

    let mut report = None;
    if sync {
        match daemon::sync_shared().await {
            daemon::Call::Ok(value) => {
                report = Some(
                    serde_json::from_str::<serde_json::Value>(&value)
                        .unwrap_or(serde_json::Value::String(value)),
                );
            }
            daemon::Call::Unavailable => {
                let adb = Adb::new(&config);
                if adb.is_online().await {
                    let result = SharedFolder::new(config.clone())
                        .sync(&adb)
                        .await
                        .map_err(anyhow::Error::msg)?;
                    report = Some(serde_json::to_value(&result)?);
                } else {
                    report = Some(serde_json::json!({
                        "skipped": true,
                        "message": "runtime apagado"
                    }));
                }
            }
            daemon::Call::Failed(error) => bail!("{error}"),
        }
    }

    let status = SharedFolder::new(config.clone())
        .status()
        .map_err(anyhow::Error::msg)?;
    if json {
        let report = match report {
            Some(report) => report,
            None => serde_json::Value::Null,
        };
        println!(
            "{}",
            serde_json::to_string(&serde_json::json!({
                "status": status,
                "report": report,
            }))?
        );
        return Ok(());
    }

    println!("Carpeta compartida");
    println!(
        "  Estado:         {}",
        if status.enabled {
            "activada"
        } else {
            "desactivada"
        }
    );
    println!("  Host:           {}", status.host_dir.display());
    println!("  Android:        {}", status.guest_dir);
    println!("  Archivos host:  {}", status.host_files);
    println!("  Archivos guest: {}", status.guest_files);
    if let Some(last) = status.last_sync {
        println!("  Última sync:    {last}");
    } else {
        println!("  Última sync:    todavía no");
    }
    if let Some(report) = report {
        if report.get("skipped").and_then(|value| value.as_bool()) == Some(true) {
            println!();
            println!("Runtime apagado; no hay nada que sincronizar.");
        } else {
            let pushed = report.get("pushed").and_then(|v| v.as_u64()).unwrap_or(0);
            let pulled = report.get("pulled").and_then(|v| v.as_u64()).unwrap_or(0);
            let conflicts = report
                .get("conflicts")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let skipped = report.get("skipped").and_then(|v| v.as_u64()).unwrap_or(0);
            println!();
            println!(
                "Sincronización: {pushed} subidos, {pulled} bajados, {conflicts} conflictos, {skipped} omitidos"
            );
            if let Some(errors) = report.get("errors").and_then(|v| v.as_array())
                && !errors.is_empty()
            {
                for error in errors.iter().take(10) {
                    println!("  aviso: {}", error.as_str().unwrap_or("error"));
                }
            }
        }
    }
    if changed {
        println!();
        println!("Ajustes guardados.");
    }
    Ok(())
}

async fn notifications(
    config: &Config,
    json: bool,
    list: bool,
    enable: Option<String>,
) -> Result<()> {
    let mut config = config.clone();
    if let Some(value) = enable {
        config.notifications_enabled = parse_toggle(&value)?;
        config
            .save_notification_settings()
            .context("guardando ajustes de notificaciones")?;
    }

    if list {
        let adb = Adb::new(&config);
        if !adb.is_online().await {
            bail!("el runtime Android está apagado");
        }
        let output = adb
            .shell_command("dumpsys notification --noredact")
            .await
            .context("leyendo notificaciones de Android")?;
        let notifications = parse_dumpsys(&output);
        if json {
            println!("{}", serde_json::to_string(&notifications)?);
            return Ok(());
        }
        println!("Notificaciones activas en Android: {}", notifications.len());
        for notification in notifications {
            println!(
                "  {:<32} {} · {}",
                notification.package, notification.title, notification.text
            );
        }
        return Ok(());
    }

    let running = AndroidEmulator::new(config.clone()).is_online().await;
    if json {
        println!(
            "{}",
            serde_json::to_string(&serde_json::json!({
                "enabled": config.notifications_enabled,
                "runtime_running": running,
            }))?
        );
        return Ok(());
    }
    println!("Notificaciones");
    println!(
        "  Puente:  {}",
        if config.notifications_enabled {
            "activado"
        } else {
            "desactivado"
        }
    );
    println!(
        "  Runtime: {}",
        if running { "en ejecución" } else { "detenido" }
    );
    println!(
        "  Se reenvían solo apps registradas; usa `apkstart notifications --list` para ver todo."
    );
    if !config.notifications_enabled {
        println!("  Actívalo con: apkstart notifications --enable on");
    }
    Ok(())
}

async fn usb(
    config: &Config,
    json: bool,
    attach: Vec<String>,
    detach: Vec<String>,
    clear: bool,
    restart: bool,
) -> Result<()> {
    let host = list_host_devices().map_err(anyhow::Error::msg)?;
    let mut config = config.clone();
    let mut changed = false;

    for id in &attach {
        let (vendor, product) = id
            .split_once(':')
            .with_context(|| format!("formato USB inválido: {id} (usa VID:PID)"))?;
        let matches = host
            .iter()
            .filter(|device| {
                device.vendor_id.eq_ignore_ascii_case(vendor.trim())
                    && device.product_id.eq_ignore_ascii_case(product.trim())
            })
            .collect::<Vec<_>>();
        if matches.is_empty() {
            bail!("no se encontró el USB {id} en el host");
        }
        for device in matches {
            let duplicate = config.usb_passthrough.iter().any(|configured| {
                configured.vendor_id.eq_ignore_ascii_case(&device.vendor_id)
                    && configured
                        .product_id
                        .eq_ignore_ascii_case(&device.product_id)
                    && configured.bus.as_deref() == Some(device.bus.as_str())
                    && configured.port.as_deref() == Some(device.port.as_str())
            });
            if !duplicate {
                config.usb_passthrough.push(UsbPassthrough {
                    vendor_id: device.vendor_id.clone(),
                    product_id: device.product_id.clone(),
                    bus: Some(device.bus.clone()),
                    port: Some(device.port.clone()),
                    label: Some(device.label.clone()),
                });
                changed = true;
            }
        }
    }

    for id in &detach {
        let before = config.usb_passthrough.len();
        config
            .usb_passthrough
            .retain(|device| !device.id().eq_ignore_ascii_case(id));
        changed |= config.usb_passthrough.len() != before;
    }

    if clear && !config.usb_passthrough.is_empty() {
        config.usb_passthrough.clear();
        changed = true;
    }

    if changed {
        config
            .save_usb_settings()
            .context("guardando dispositivos USB")?;
    }

    if restart && changed {
        runtime(&config, RuntimeCommand::Restart).await?;
    }

    if json {
        println!(
            "{}",
            serde_json::to_string(&serde_json::json!({
                "host": host,
                "configured": config.usb_passthrough,
                "config_path": Config::config_path().display().to_string(),
            }))?
        );
        return Ok(());
    }

    println!("USB host");
    if host.is_empty() {
        println!("  No se detectaron dispositivos USB.");
    } else {
        for device in &host {
            let configured = config.usb_passthrough.iter().any(|configured| {
                configured.vendor_id.eq_ignore_ascii_case(&device.vendor_id)
                    && configured
                        .product_id
                        .eq_ignore_ascii_case(&device.product_id)
                    && configured.bus.as_deref() == Some(device.bus.as_str())
                    && configured.port.as_deref() == Some(device.port.as_str())
            });
            println!(
                "  {}  {}  bus {} puerto {}  {}{}",
                device.id(),
                device.label,
                device.bus,
                device.port,
                if configured { "[configurado]" } else { "" },
                if let Some(serial) = &device.serial {
                    format!("  ({serial})")
                } else {
                    String::new()
                }
            );
        }
    }
    println!();
    if config.usb_passthrough.is_empty() {
        println!("  Configurados: ninguno");
    } else {
        println!("  Configurados:");
        for device in &config.usb_passthrough {
            println!(
                "    {}  {}",
                device.id(),
                device.label.as_deref().unwrap_or("")
            );
        }
    }
    if changed {
        println!();
        println!("Ajustes guardados. Se aplican al reiniciar Android (--restart).");
    }
    Ok(())
}

async fn network(
    config: &Config,
    json: bool,
    proxy: Option<String>,
    dns: Option<String>,
) -> Result<()> {
    let mut config = config.clone();
    let mut changed = false;
    if let Some(value) = proxy {
        config.http_proxy = normalize_network_cli(&value);
        changed = true;
    }
    if let Some(value) = dns {
        config.dns_server = normalize_network_cli(&value);
        changed = true;
    }
    if changed {
        config
            .save_network_settings()
            .context("guardando ajustes de red")?;
    }

    let running = AndroidEmulator::new(config.clone()).is_online().await;
    let nat_inherited = config.http_proxy.is_none() && config.dns_server.is_none();

    if json {
        println!(
            "{}",
            serde_json::to_string(&serde_json::json!({
                "http_proxy": config.http_proxy,
                "dns_server": config.dns_server,
                "runtime_running": running,
                "nat_inherited": nat_inherited,
                "config_path": Config::config_path().display().to_string(),
            }))?
        );
        return Ok(());
    }

    println!("Red");
    println!(
        "  Proxy HTTP: {}",
        config.http_proxy.as_deref().unwrap_or("heredado del host")
    );
    println!(
        "  DNS:        {}",
        config.dns_server.as_deref().unwrap_or("heredado del host")
    );
    println!(
        "  Runtime:    {}",
        if running { "en ejecución" } else { "detenido" }
    );
    println!(
        "  NAT:        {}",
        if nat_inherited {
            "heredado del host"
        } else {
            "con proxy/DNS configurados"
        }
    );
    if changed {
        println!();
        println!("Ajustes guardados. Se aplican al reiniciar Android.");
    }
    Ok(())
}

fn normalize_network_cli(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(trimmed.to_string())
    }
}

async fn update(
    config: &Config,
    check: bool,
    json: bool,
    download: bool,
    install: bool,
    yes: bool,
    auto: Option<String>,
) -> Result<()> {
    let mut config = config.clone();
    if let Some(value) = auto {
        config.update_check_enabled = parse_toggle(&value)?;
        config
            .save_update_settings()
            .context("guardando ajustes de actualizaciones")?;
        if !check && !download && !install {
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&serde_json::json!({
                        "update_check_enabled": config.update_check_enabled
                    }))?
                );
            } else {
                println!(
                    "Avisos automáticos: {}",
                    if config.update_check_enabled {
                        "activados"
                    } else {
                        "desactivados"
                    }
                );
            }
            return Ok(());
        }
    }
    let current = env!("CARGO_PKG_VERSION").to_string();
    let current_for_check = current.clone();
    let info = tokio::task::spawn_blocking(move || check_for_update(&current_for_check))
        .await
        .context("esperando la comprobación de actualizaciones")?
        .map_err(anyhow::Error::msg)?;

    if json {
        println!("{}", serde_json::to_string(&info)?);
    } else {
        println!("models-apk {current}");
        println!("Última release: {} ({})", info.latest, info.tag);
        if info.available {
            println!(
                "Actualización disponible: {} → {}",
                info.current, info.latest
            );
        } else {
            println!("Estás al día.");
        }
        if let Some(published) = &info.published_at {
            println!("Publicada: {published}");
        }
        if info.prerelease {
            println!("Canal: beta/prerelease");
        }
        if !info.notes.trim().is_empty() {
            println!();
            println!(
                "{}",
                info.notes.lines().take(12).collect::<Vec<_>>().join("\n")
            );
        }
        if !info.assets.is_empty() {
            println!();
            println!("Assets:");
            for asset in &info.assets {
                println!("  {} ({} bytes)", asset.name, asset.size);
            }
        }
        if !info.html_url.is_empty() {
            println!();
            println!("Release: {}", info.html_url);
        }
    }

    if !download && !install {
        return Ok(());
    }
    if !info.available {
        println!("No hay una versión nueva que descargar.");
        return Ok(());
    }
    let asset = if install {
        info.deb_asset()
            .ok_or_else(|| anyhow::anyhow!("esta release no tiene un .deb amd64; usa --download"))?
    } else {
        info.deb_asset()
            .or_else(|| info.tarball_asset())
            .ok_or_else(|| anyhow::anyhow!("la release no tiene un asset compatible"))?
    };
    let dest = config.data_dir.join("updates").join(&asset.name);
    let path = download_asset(asset, &dest).map_err(anyhow::Error::msg)?;
    println!("Descargado: {}", path.display());

    if install {
        if !yes {
            bail!("--install requiere --yes para confirmar");
        }
        if !Path::new("/etc/debian_version").exists() {
            bail!(
                "la instalación automática solo está soportada en Debian/Ubuntu; instala el .deb manualmente"
            );
        }
        let status = ProcessCommand::new("sudo")
            .args(["apt-get", "install", "-y"])
            .arg(&path)
            .status()
            .context("ejecutando sudo apt-get install")?;
        if !status.success() {
            bail!("apt-get install falló con {status}");
        }
        println!("Actualización instalada. Reinicia apkstart-settings y el daemon.");
    }
    Ok(())
}

fn parse_toggle(value: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" | "si" | "sí" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => bail!("valor booleano inválido: {value} (usa on/off)"),
    }
}

fn normalize_camera_mode(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "ninguna" | "ninguno" | "disabled" => "none".to_string(),
        "emulada" | "emulado" | "fake" | "virtualscene" => "emulated".to_string(),
        other => other.to_string(),
    }
}

fn list_webcams(config: &Config) -> Vec<String> {
    if !config.emulator_path.is_file() {
        return Vec::new();
    }
    let Ok(output) = ProcessCommand::new(&config.emulator_path)
        .arg("-webcam-list")
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_webcam_labels(&String::from_utf8_lossy(&output.stdout))
}

fn parse_webcam_labels(text: &str) -> Vec<String> {
    let mut labels = text
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|token| {
            token.len() > 6
                && token.starts_with("webcam")
                && token[6..]
                    .chars()
                    .all(|character| character.is_ascii_digit())
        })
        .map(str::to_string)
        .collect::<Vec<_>>();
    labels.sort();
    labels.dedup();
    labels
}

fn audio_report() -> (Option<String>, Option<String>) {
    let server = ProcessCommand::new("pactl")
        .arg("info")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .find_map(|line| line.strip_prefix("Server Name:").map(str::trim))
                .map(str::to_string)
        });
    let source = ProcessCommand::new("pactl")
        .args(["get-default-source"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|value| !value.is_empty());
    (server, source)
}

fn list_gamepads() -> Vec<String> {
    let mut found = Vec::new();
    for directory in ["/dev/input/by-id", "/dev/input/by-path"] {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_ascii_lowercase();
            if lower.contains("joystick") || lower.contains("gamepad") {
                found.push(format!("{directory}/{name}"));
            }
        }
    }
    if found.is_empty()
        && let Ok(entries) = fs::read_dir("/dev/input")
    {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("js") {
                found.push(format!("/dev/input/{name}"));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

fn settings(config: &Config) -> Result<()> {
    println!("Configuración: {}", Config::config_path().display());
    println!("SDK:           {}", config.sdk_root.display());
    println!("AVD:           {}", config.avd_name);
    println!("Runtime:       {}", config.serial());
    println!("Display:       {}", config.display_spec());
    println!("Datos:         {}", config.db_path().display());
    println!(
        "Logs:          {}",
        config.state_dir.join("sessions").display()
    );
    println!();
    println!("La UI GTK4/libadwaita está pendiente; de momento usa `apkstart doctor` y `runtime`.");
    Ok(())
}

async fn export_log(config: &Config) -> Result<()> {
    let destination = config.state_dir.join(format!("diagnostics-{}", now_unix()));
    fs::create_dir_all(&destination)?;

    let emulator_log = config.emulator_log_path();
    if emulator_log.is_file() {
        fs::copy(&emulator_log, destination.join("emulator.log"))?;
    }

    let sessions = config.state_dir.join("sessions");
    if sessions.is_dir() {
        let target = destination.join("sessions");
        fs::create_dir_all(&target)?;
        for entry in fs::read_dir(sessions)? {
            let entry = entry?;
            if entry.path().is_file() {
                let name = entry.file_name();
                fs::copy(entry.path(), target.join(name))?;
            }
        }
    }

    let emulator = AndroidEmulator::new(config.clone());
    let mut report = String::new();
    report.push_str(&format!("config: {}\n", Config::config_path().display()));
    report.push_str(&format!("sdk: {}\n", config.sdk_root.display()));
    report.push_str(&format!("serial: {}\n", config.serial()));
    report.push_str(&format!("display: {}\n\n", config.display_spec()));
    for check in emulator.checks() {
        report.push_str(&format!(
            "[{}] {}: {}\n",
            if check.ok { "OK" } else { "FAIL" },
            check.name,
            check.detail
        ));
    }
    fs::write(destination.join("doctor.txt"), report)?;

    println!("Diagnóstico exportado en {}", destination.display());
    Ok(())
}

fn parse_size(value: &str) -> Result<(u32, u32)> {
    let (width, height) = value
        .split_once('x')
        .or_else(|| value.split_once('X'))
        .with_context(|| format!("tamaño inválido `{value}`; usa WxH, por ejemplo 900x1600"))?;
    let width = width
        .parse::<u32>()
        .with_context(|| format!("ancho inválido en `{value}`"))?;
    let height = height
        .parse::<u32>()
        .with_context(|| format!("alto inválido en `{value}`"))?;
    if width < 320 || height < 480 {
        bail!("tamaño demasiado pequeño: {width}x{height}");
    }
    Ok((width, height))
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_size() {
        assert_eq!(parse_size("900x1600").unwrap(), (900, 1600));
        assert_eq!(parse_size("720X1280").unwrap(), (720, 1280));
    }

    #[test]
    fn rejects_invalid_size() {
        assert!(parse_size("900").is_err());
        assert!(parse_size("900x").is_err());
        assert!(parse_size("100x100").is_err());
    }

    #[test]
    fn cli_parses_doctor() {
        let cli = Cli::try_parse_from(["apkstart", "doctor"]).unwrap();
        assert!(matches!(cli.command, Command::Doctor));
    }

    #[test]
    fn cli_parses_setup() {
        let cli = Cli::try_parse_from(["apkstart", "setup"]).unwrap();
        assert!(matches!(cli.command, Command::Setup));
    }

    #[test]
    fn cli_parses_install_launch() {
        let cli = Cli::try_parse_from(["apkstart", "install", "--launch", "/tmp/app.apk"]).unwrap();
        match cli.command {
            Command::Install { apk, launch } => {
                assert_eq!(apk, PathBuf::from("/tmp/app.apk"));
                assert!(launch);
            }
            _ => panic!("comando inesperado"),
        }
    }

    #[test]
    fn cli_parses_stop() {
        let cli = Cli::try_parse_from(["apkstart", "stop", "org.fdroid.fdroid"]).unwrap();
        match cli.command {
            Command::Stop { package } => assert_eq!(package, "org.fdroid.fdroid"),
            _ => panic!("comando inesperado"),
        }
    }

    #[test]
    fn cli_parses_launch_with_size() {
        let cli = Cli::try_parse_from([
            "apkstart",
            "launch",
            "org.fdroid.fdroid",
            "--size",
            "900x1600",
            "--dpi",
            "240",
        ])
        .unwrap();
        match cli.command {
            Command::Launch {
                package, size, dpi, ..
            } => {
                assert_eq!(package, "org.fdroid.fdroid");
                assert_eq!(size.as_deref(), Some("900x1600"));
                assert_eq!(dpi, Some(240));
            }
            _ => panic!("comando inesperado"),
        }
    }
    #[test]
    fn parses_webcam_labels() {
        let output = "List of web cameras connected to the computer:\n Camera 'HP Wide Vision HD Camera: HP Wi' can be specified by label as 'webcam0' or by id as '/dev/v4l/by-id/...' and will use pixel format 'MJPG'\n";
        assert_eq!(parse_webcam_labels(output), vec!["webcam0"]);
    }

    #[test]
    fn parses_toggles() {
        assert!(parse_toggle("on").unwrap());
        assert!(parse_toggle(" true ").unwrap());
        assert!(!parse_toggle("off").unwrap());
        assert!(parse_toggle("quizá").is_err());
    }

    #[test]
    fn normalizes_camera_modes() {
        assert_eq!(normalize_camera_mode("Emulada"), "emulated");
        assert_eq!(normalize_camera_mode("ninguna"), "none");
        assert_eq!(normalize_camera_mode("webcam1"), "webcam1");
    }

    #[test]
    fn cli_parses_network() {
        let cli = Cli::try_parse_from([
            "apkstart",
            "network",
            "--json",
            "--proxy",
            "http://localhost:8080",
            "--dns",
            "1.1.1.1",
        ])
        .unwrap();
        match cli.command {
            Command::Network { json, proxy, dns } => {
                assert!(json);
                assert_eq!(proxy.as_deref(), Some("http://localhost:8080"));
                assert_eq!(dns.as_deref(), Some("1.1.1.1"));
            }
            _ => panic!("comando inesperado"),
        }
    }

    #[test]
    fn normalizes_network_cli_values() {
        assert_eq!(normalize_network_cli(""), None);
        assert_eq!(normalize_network_cli("  none  "), None);
        assert_eq!(normalize_network_cli("NONE"), None);
        assert_eq!(
            normalize_network_cli("http://localhost:8080"),
            Some("http://localhost:8080".to_string())
        );
        assert_eq!(
            normalize_network_cli(" 1.1.1.1 "),
            Some("1.1.1.1".to_string())
        );
    }
}
