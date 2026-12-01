//! `apkstartd`: daemon D-Bus de ApkStart.
//!
//! Expone `org.apkstart.Manager1` en el bus de sesión con el estado del
//! runtime Android y el control de las ventanas scrcpy. Fase mínima: se lanza
//! a mano y todavía no instala unidades de systemd.

use std::sync::Arc;
use std::time::Duration;

use apkstart_core::{Config, Db, check_for_update};
use apkstart_daemon::dbus::Daemon;
use apkstart_daemon::manager::Manager;
use apkstart_daemon::notifications;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    init_tracing();
    if let Err(error) = run().await {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let config = Config::load()?;
    let manager = Arc::new(Manager::new(config));

    // Adopta las sesiones scrcpy que sobrevivieron a una ejecución anterior.
    manager.recover_sessions().await;

    let daemon = Daemon::new(Arc::clone(&manager));

    let sync_manager = Arc::clone(&manager);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        interval.tick().await;
        loop {
            interval.tick().await;
            if let Err(error) = sync_manager.sync(false).await {
                tracing::warn!(%error, "sync automático falló");
            }
        }
    });

    let cleanup_manager = Arc::clone(&manager);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        interval.tick().await;
        loop {
            interval.tick().await;
            cleanup_manager.cleanup_dead_sessions().await;
        }
    });

    let shared_manager = Arc::clone(&manager);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        interval.tick().await;
        loop {
            interval.tick().await;
            match shared_manager.sync_shared().await {
                Ok(report) if !report.is_clean() => {
                    tracing::warn!(
                        pushed = report.pushed,
                        pulled = report.pulled,
                        conflicts = report.conflicts,
                        skipped = report.skipped,
                        errors = report.errors.len(),
                        "sync de carpeta compartida con incidencias"
                    );
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "sync de carpeta compartida falló"),
            }
        }
    });

    let notify_manager = Arc::clone(&manager);
    tokio::spawn(async move {
        notifications::run(notify_manager).await;
    });

    let update_manager = Arc::clone(&manager);
    tokio::spawn(async move {
        update_loop(update_manager).await;
    });

    // Sin esta referencia la conexión (y el nombre) se liberan al salir de aquí.
    let _connection = zbus::connection::Builder::session()
        .name("org.apkstart.Manager1")
        .serve_at("/org/apkstart/Manager1", daemon)
        .build()
        .await?;

    tracing::info!("apkstartd escuchando en org.apkstart.Manager1 (bus de sesión)");

    tokio::signal::ctrl_c().await?;
    tracing::info!("terminando");
    Ok(())
}

/// Comprueba GitHub Releases al arrancar (5 min) y luego cada 24 h. No instala
/// nada: si hay versión nueva, publica una notificación de escritorio.
async fn update_loop(manager: Arc<Manager>) {
    let mut delay = Duration::from_secs(300);
    loop {
        tokio::time::sleep(delay).await;
        delay = Duration::from_secs(24 * 60 * 60);
        let config = Config::load().unwrap_or_else(|_| manager.config().clone());
        if !config.update_check_enabled {
            continue;
        }
        let current = env!("CARGO_PKG_VERSION").to_string();
        let result = tokio::task::spawn_blocking(move || check_for_update(&current)).await;
        let info = match result {
            Ok(Ok(info)) => info,
            Ok(Err(error)) => {
                tracing::debug!(%error, "no se pudo comprobar actualizaciones");
                continue;
            }
            Err(error) => {
                tracing::debug!(%error, "la comprobación de actualizaciones se canceló");
                continue;
            }
        };
        if !info.available {
            continue;
        }
        let db = match Db::open(&config.db_path()) {
            Ok(db) => db,
            Err(error) => {
                tracing::warn!(%error, "no se pudo abrir la BD para actualizaciones");
                continue;
            }
        };
        if db
            .get_setting("last_update_notified")
            .ok()
            .flatten()
            .as_deref()
            == Some(info.latest.as_str())
        {
            continue;
        }
        let summary = format!("models-apk {} disponible", info.latest);
        let body = format!(
            "Tienes {} y hay una versión nueva. Abre Ajustes → Acerca de o ejecuta `apkstart update --check`.
{}",
            info.current, info.html_url
        );
        if let Err(error) = notifications::send_desktop_notification(&summary, &body).await {
            tracing::debug!(%error, "no se pudo avisar de la actualización");
            continue;
        }
        if let Err(error) = db.set_setting("last_update_notified", &info.latest) {
            tracing::warn!(%error, "no se pudo guardar la versión notificada");
        }
        tracing::info!(latest = %info.latest, "actualización disponible notificada");
    }
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}
