//! Puente de notificaciones Android -> escritorio.
//!
//! No hay bridge APK en el MVP. El daemon lee las notificaciones activas con
//! `dumpsys notification --noredact` y las publica en
//! `org.freedesktop.Notifications`. Se filtran solo apps registradas en
//! ApkStart para no llenar el escritorio con avisos del sistema Android.
//!
//! Las acciones “Abrir” y “Descartar” se resuelven con D-Bus. Para descartar en
//! Android se usa la transacción 8 de `INotificationManager`
//! (`cancelNotificationWithTag`), que funciona con el UID shell en API 34.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use apkstart_core::{App, Config, Db};
use apkstart_engine::Adb;
use apkstart_engine::notifications::{AndroidNotification, parse_dumpsys};
use futures_util::StreamExt;
use tokio::sync::mpsc;
use zbus::zvariant::Variant;

use crate::manager::Manager;

fn summary(notification: &AndroidNotification, label: &str) -> String {
    if notification.title.trim().is_empty() {
        label.to_string()
    } else {
        notification.title.clone()
    }
}

fn body(notification: &AndroidNotification, label: &str) -> String {
    if notification.text.trim().is_empty() {
        format!("Notificación de {label}")
    } else {
        notification.text.clone()
    }
}

#[derive(Debug)]
enum Event {
    Action { id: u32, action: String },
    Closed { id: u32, reason: u32 },
}

struct Posted {
    host_id: u32,
    fingerprint: u64,
    package: String,
}

struct Mirror {
    manager: Arc<Manager>,
    config: Config,
    adb: Adb,
    seeded: bool,
    known: HashMap<String, u64>,
    suppressed: HashMap<String, u64>,
    posted: HashMap<String, Posted>,
    host_to_key: HashMap<u32, String>,
    notify_unavailable_until: Option<tokio::time::Instant>,
}

impl Mirror {
    fn new(manager: Arc<Manager>) -> Self {
        let config = manager.config().clone();
        let adb = Adb::new(&config);
        Self {
            manager,
            config,
            adb,
            seeded: false,
            known: HashMap::new(),
            suppressed: HashMap::new(),
            posted: HashMap::new(),
            host_to_key: HashMap::new(),
            notify_unavailable_until: None,
        }
    }

    async fn poll(&mut self, proxy: &NotificationsProxy<'_>) {
        if let Ok(fresh) = Config::load() {
            if fresh.adb_path != self.config.adb_path
                || fresh.adb_port != self.config.adb_port
                || fresh.emulator_port != self.config.emulator_port
            {
                self.config = fresh;
                self.adb = Adb::new(&self.config);
            } else {
                self.config = fresh;
            }
        }
        if !self.config.notifications_enabled {
            return;
        }
        if !self.adb.is_online().await {
            return;
        }
        let output = match self
            .adb
            .shell_command("dumpsys notification --noredact")
            .await
        {
            Ok(output) => output,
            Err(error) => {
                tracing::debug!(%error, "no se pudo leer dumpsys notification");
                return;
            }
        };
        let active = self.filter(parse_dumpsys(&output));

        if !self.seeded {
            self.known = active
                .iter()
                .map(|(key, notification)| (key.clone(), notification.fingerprint))
                .collect();
            self.seeded = true;
            tracing::debug!(
                notifications = active.len(),
                "notificaciones iniciales observadas (sin re-publicar)"
            );
            return;
        }

        let removed = self
            .known
            .keys()
            .filter(|key| !active.contains_key(*key))
            .cloned()
            .collect::<Vec<_>>();
        for key in removed {
            if let Some(posted) = self.posted.remove(&key) {
                self.host_to_key.remove(&posted.host_id);
                let _ = proxy.close_notification(posted.host_id).await;
            }
            self.known.remove(&key);
            self.suppressed.remove(&key);
        }

        for (key, notification) in active {
            let fingerprint = notification.fingerprint;
            if self
                .suppressed
                .get(&key)
                .is_some_and(|suppressed| *suppressed == fingerprint)
            {
                self.known.insert(key, fingerprint);
                continue;
            }
            if self
                .posted
                .get(&key)
                .is_some_and(|posted| posted.fingerprint == fingerprint)
            {
                self.known.insert(key, fingerprint);
                continue;
            }
            if !self.posted.contains_key(&key)
                && self
                    .known
                    .get(&key)
                    .is_some_and(|known| *known == fingerprint)
            {
                continue;
            }

            if let Some(now) = self.notify_unavailable_until
                && now > tokio::time::Instant::now()
            {
                continue;
            }

            let (label, icon) = match self.app_for(&notification.package) {
                Some(app) => (
                    app.label,
                    app.icon_path
                        .as_ref()
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "application-x-executable".to_string()),
                ),
                None if std::env::var_os("APKSTART_NOTIFY_ALL").is_some() => (
                    notification.package.clone(),
                    "application-x-executable".to_string(),
                ),
                None => continue,
            };
            let replaces = self.posted.get(&key).map(|posted| posted.host_id);
            match self
                .show(proxy, &notification, &label, &icon, replaces)
                .await
            {
                Ok(host_id) => {
                    if let Some(old) = self.posted.get(&key) {
                        self.host_to_key.remove(&old.host_id);
                    }
                    self.host_to_key.insert(host_id, key.clone());
                    self.posted.insert(
                        key.clone(),
                        Posted {
                            host_id,
                            fingerprint,
                            package: notification.package.clone(),
                        },
                    );
                    self.known.insert(key, fingerprint);
                    self.notify_unavailable_until = None;
                }
                Err(error) => {
                    tracing::debug!(%error, "no se pudo publicar la notificación en el escritorio");
                    self.notify_unavailable_until =
                        Some(tokio::time::Instant::now() + Duration::from_secs(60));
                }
            }
        }
    }

    fn filter(
        &self,
        notifications: Vec<AndroidNotification>,
    ) -> BTreeMap<String, AndroidNotification> {
        let debug_all = std::env::var_os("APKSTART_NOTIFY_ALL").is_some();
        let apps = match Db::open(&self.config.db_path()) {
            Ok(db) => db.list_apps().unwrap_or_default(),
            Err(error) => {
                tracing::debug!(%error, "no se pudo abrir la BD para filtrar notificaciones");
                return BTreeMap::new();
            }
        };
        let allowed = apps
            .iter()
            .map(|app| app.package.as_str())
            .collect::<std::collections::HashSet<_>>();
        notifications
            .into_iter()
            .filter(|notification| {
                notification.tag.as_deref() != Some("ranker_group")
                    && (debug_all || allowed.contains(notification.package.as_str()))
            })
            .map(|notification| (notification.key.clone(), notification))
            .collect()
    }

    fn app_for(&self, package: &str) -> Option<App> {
        Db::open(&self.config.db_path())
            .ok()
            .and_then(|db| db.get_app(package).ok().flatten())
    }

    async fn show(
        &self,
        proxy: &NotificationsProxy<'_>,
        notification: &AndroidNotification,
        label: &str,
        icon: &str,
        replaces_id: Option<u32>,
    ) -> zbus::Result<u32> {
        let actions = ["default", "Abrir", "dismiss", "Descartar"];
        let hints: HashMap<&str, Variant<'_>> = HashMap::new();
        let timeout = if notification.ongoing { 0 } else { -1 };
        proxy
            .notify(
                label,
                replaces_id.unwrap_or(0),
                icon,
                &summary(notification, label),
                &body(notification, label),
                &actions,
                hints,
                timeout,
            )
            .await
    }

    async fn handle_event(&mut self, event: Event, proxy: &NotificationsProxy<'_>) {
        match event {
            Event::Action { id, action } => {
                let Some(key) = self.host_to_key.get(&id).cloned() else {
                    return;
                };
                if action == "default" || action == "open" {
                    if let Some(posted) = self.posted.get(&key) {
                        let package = posted.package.clone();
                        if let Err(error) = self.manager.launch(&package).await {
                            tracing::warn!(%error, package = %package, "no se pudo abrir la app desde la notificación");
                        }
                    }
                } else if action == "dismiss" || action == "close" {
                    self.dismiss(&key, proxy).await;
                }
            }
            Event::Closed { id, reason } => {
                let Some(key) = self.host_to_key.remove(&id) else {
                    return;
                };
                if let Some(posted) = self.posted.remove(&key) {
                    // 2 = dismissNotification: el usuario la cerró en el escritorio.
                    if reason == 2 {
                        self.cancel_android(&key).await;
                        self.suppressed.insert(key, posted.fingerprint);
                    }
                }
            }
        }
    }

    async fn dismiss(&mut self, key: &str, proxy: &NotificationsProxy<'_>) {
        let posted = self.posted.remove(key);
        if let Some(posted) = posted {
            self.host_to_key.remove(&posted.host_id);
            let _ = proxy.close_notification(posted.host_id).await;
            self.cancel_android(key).await;
            self.suppressed.insert(key.to_string(), posted.fingerprint);
        }
    }

    async fn cancel_android(&self, key: &str) {
        let Some((package, id, tag, user)) = parse_notification_key(key) else {
            return;
        };
        let Some(tag) = tag else {
            // `service call` no puede pasar un String null de forma portable;
            // la notificación se queda en Android y solo se cierra en el host.
            return;
        };
        let command = format!(
            "service call notification 8 s16 {} s16 {} s16 {} i32 {} i32 {}",
            apkstart_engine::shell_quote(&package),
            apkstart_engine::shell_quote(&package),
            apkstart_engine::shell_quote(&tag),
            id,
            user
        );
        if let Err(error) = self.adb.shell_command(&command).await {
            tracing::debug!(%error, %key, "no se pudo descartar la notificación en Android");
        }
    }
}

fn parse_notification_key(key: &str) -> Option<(String, i64, Option<String>, i32)> {
    let mut parts = key.split('|');
    let _uid = parts.next()?;
    let package = parts.next()?.to_string();
    let id = parts.next()?.parse::<i64>().ok()?;
    let tag = parts.next()?;
    let user = parts.next()?.parse::<i32>().ok()?;
    let tag = (tag != "null").then(|| tag.to_string());
    Some((package, id, tag, user))
}

/// Publica una notificación del propio models-apk en el escritorio.
/// Se usa para avisar de una actualización disponible sin abrir la UI.
pub async fn send_desktop_notification(summary: &str, body: &str) -> zbus::Result<()> {
    let connection = zbus::Connection::session().await?;
    let proxy = NotificationsProxy::new(&connection).await?;
    let actions = ["default", "Abrir"];
    let hints: HashMap<&str, Variant<'_>> = HashMap::new();
    proxy
        .notify(
            "models-apk",
            0,
            "system-software-update",
            summary,
            body,
            &actions,
            hints,
            -1,
        )
        .await?;
    Ok(())
}

pub async fn run(manager: Arc<Manager>) {
    let config = manager.config().clone();
    if !config.notifications_enabled {
        tracing::info!("puente de notificaciones desactivado");
        return;
    }

    let connection = match zbus::Connection::session().await {
        Ok(connection) => connection,
        Err(error) => {
            tracing::warn!(%error, "no se pudo conectar al bus para notificaciones");
            return;
        }
    };
    let proxy = match NotificationsProxy::new(&connection).await {
        Ok(proxy) => proxy,
        Err(error) => {
            tracing::warn!(%error, "no se pudo crear el proxy de notificaciones");
            return;
        }
    };

    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    let signal_connection = connection.clone();
    let signal_tx = tx.clone();
    tokio::spawn(async move {
        let Ok(proxy) = NotificationsProxy::new(&signal_connection).await else {
            return;
        };
        let Ok(mut actions) = proxy.receive_action_invoked().await else {
            return;
        };
        let Ok(mut closed) = proxy.receive_notification_closed().await else {
            return;
        };
        loop {
            tokio::select! {
                Some(message) = actions.next() => {
                    if let Ok(args) = message.args() {
                        let args: ActionInvokedArgs = args;
                        let _ = signal_tx.send(Event::Action {
                            id: args.id,
                            action: args.action_key,
                        });
                    }
                }
                Some(message) = closed.next() => {
                    if let Ok(args) = message.args() {
                        let args: NotificationClosedArgs = args;
                        let _ = signal_tx.send(Event::Closed {
                            id: args.id,
                            reason: args.reason,
                        });
                    }
                }
                else => break,
            }
        }
    });

    let mut mirror = Mirror::new(manager);
    let mut interval = tokio::time::interval(Duration::from_secs(3));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tracing::info!("puente de notificaciones activo");
    loop {
        tokio::select! {
            _ = interval.tick() => mirror.poll(&proxy).await,
            Some(event) = rx.recv() => mirror.handle_event(event, &proxy).await,
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Variant<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    fn close_notification(&self, id: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    fn action_invoked(&self, id: u32, action_key: String) -> zbus::Result<()>;

    #[zbus(signal)]
    fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_for_dismissal() {
        let parsed = parse_notification_key("0|com.android.shell|2020|apkstart-test|2000");
        assert_eq!(
            parsed,
            Some((
                "com.android.shell".to_string(),
                2020,
                Some("apkstart-test".to_string()),
                2000
            ))
        );
        assert_eq!(
            parse_notification_key("-1|android|19|null|1000").unwrap().2,
            None
        );
    }
}
