use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Result;

/// Dispositivo USB del host que se pasa al emulador con `-usb-passthrough`.
///
/// `vendor_id` y `product_id` son hexadecimales sin `0x` (por ejemplo
/// `2dc8`/`310a`). `bus`/`port` son opcionales y solo hacen falta cuando el
/// mismo VID:PID aparece varias veces en el host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbPassthrough {
    pub vendor_id: String,
    pub product_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl UsbPassthrough {
    /// Argumento que entiende `emulator -usb-passthrough`.
    pub fn emulator_arg(&self) -> String {
        let mut value = format!(
            "vendorid={},productid={}",
            self.vendor_id.trim().trim_start_matches("0x"),
            self.product_id.trim().trim_start_matches("0x")
        );
        if let Some(bus) = self.bus.as_deref().filter(|bus| !bus.trim().is_empty()) {
            value.push_str(&format!(",hostbus={}", bus.trim()));
        }
        if let Some(port) = self.port.as_deref().filter(|port| !port.trim().is_empty()) {
            value.push_str(&format!(",hostport={}", port.trim()));
        }
        value
    }

    /// Identificador corto `vid:pid` para la UI y la CLI.
    pub fn id(&self) -> String {
        format!("{}:{}", self.vendor_id, self.product_id)
    }
}

/// Configuración de ApkStart.
///
/// Se lee de `~/.config/apkstart/config.toml` y se puede sobreescribir con
/// variables de entorno `APKSTART_*`. Los valores por defecto asumen el SDK en
/// `~/Android/Sdk` y scrcpy instalado en el sistema o en `~/.local/opt/scrcpy`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub sdk_root: PathBuf,
    pub avd_name: String,
    pub adb_path: PathBuf,
    pub emulator_path: PathBuf,
    pub scrcpy_path: PathBuf,
    pub scrcpy_server_path: Option<PathBuf>,
    pub emulator_port: u16,
    pub adb_port: u16,
    pub guest_ram_mb: u32,
    pub guest_cores: u8,
    pub display_width: u32,
    pub display_height: u32,
    pub display_dpi: u32,
    pub gpu_mode: String,
    pub camera_back: String,
    pub camera_front: String,
    pub host_audio_input: bool,
    pub gamepad_uhid: bool,
    /// Carpeta compartida host <-> Android. Se sincroniza por ADB (no 9p).
    pub shared_enabled: bool,
    pub shared_dir: PathBuf,
    /// Ruta de la carpeta dentro de Android, normalmente en /sdcard.
    pub shared_guest_dir: String,
    /// Tamaño máximo por archivo que se sincroniza; 0 = sin límite.
    pub shared_max_mb: u64,
    /// Reenviar notificaciones de apps Android al escritorio.
    pub notifications_enabled: bool,
    /// Consultar GitHub Releases al arrancar/cada 24 h y avisar si hay versión nueva.
    pub update_check_enabled: bool,
    /// Dispositivos USB del host pasados al emulador al arrancar.
    pub usb_passthrough: Vec<UsbPassthrough>,
    /// Proxy HTTP del emulador (`-http-proxy`). `None` = heredar el NAT del host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_proxy: Option<String>,
    /// Servidor DNS del emulador (`-dns-server`). `None` = heredar el del host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_server: Option<String>,
    pub data_dir: PathBuf,
    pub state_dir: PathBuf,
    pub boot_timeout_secs: u64,
    /// Segundos máximos para que QEMU cierre tras `adb emu kill` antes de
    /// forzar SIGTERM/SIGKILL.
    pub shutdown_timeout_secs: u64,
    pub allow_tcg: bool,
    pub cold_boot: bool,
}

impl Default for Config {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let sdk_root = env::var_os("ANDROID_SDK_ROOT")
            .or_else(|| env::var_os("ANDROID_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Android/Sdk"));

        let data_dir = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"))
            .join("apkstart");

        let state_dir = env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state"))
            .join("apkstart");

        let scrcpy_path = env::var_os("APKSTART_SCRCPY")
            .map(PathBuf::from)
            .or_else(|| find_in_path("scrcpy"))
            .or_else(|| {
                let local = home.join(".local/opt/scrcpy/usr/bin/scrcpy");
                local.is_file().then_some(local)
            })
            .unwrap_or_else(|| PathBuf::from("scrcpy"));

        let scrcpy_server_path = env::var_os("APKSTART_SCRCPY_SERVER")
            .map(PathBuf::from)
            .or_else(|| {
                let local = home.join(".local/opt/scrcpy/usr/share/scrcpy/scrcpy-server");
                if local.is_file() {
                    Some(local)
                } else {
                    let system = PathBuf::from("/usr/share/scrcpy/scrcpy-server");
                    system.is_file().then_some(system)
                }
            });

        Self {
            adb_path: sdk_root.join("platform-tools/adb"),
            emulator_path: sdk_root.join("emulator/emulator"),
            sdk_root,
            avd_name: "apkstart".to_string(),
            scrcpy_path,
            scrcpy_server_path,
            emulator_port: 5556,
            adb_port: 5038,
            guest_ram_mb: 3072,
            guest_cores: 4,
            // 552 px a 215 dpi = 411 dp de ancho lógico (Pixel 6).
            // Con --flex-display el display sigue el tamaño de la ventana:
            // el dpi queda fijo y el ancho lógico crece al agrandarla.
            display_width: 552,
            display_height: 984,
            display_dpi: 215,
            gpu_mode: "host".to_string(),
            // Modos del emulador: "emulated", "none", "webcam0", ...
            camera_back: "emulated".to_string(),
            camera_front: "none".to_string(),
            host_audio_input: true,
            gamepad_uhid: true,
            shared_enabled: true,
            shared_dir: home.join("ApkStartShared"),
            shared_guest_dir: "/sdcard/ApkStartShared".to_string(),
            shared_max_mb: 256,
            notifications_enabled: true,
            update_check_enabled: true,
            usb_passthrough: Vec::new(),
            http_proxy: None,
            dns_server: None,
            data_dir,
            state_dir,
            boot_timeout_secs: 180,
            shutdown_timeout_secs: 20,
            allow_tcg: false,
            cold_boot: false,
        }
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        let path = Self::config_path();
        let mut config = if path.is_file() {
            let text = fs::read_to_string(&path)?;
            toml::from_str::<Self>(&text)?
        } else {
            Self::default()
        };

        config.apply_env();
        config.expand_tilde();
        config.normalize_tools();
        config.ensure_dirs()?;
        Ok(config)
    }

    pub fn config_path() -> PathBuf {
        env::var_os("APKSTART_CONFIG")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dirs::config_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("apkstart/config.toml")
            })
    }

    pub fn serial(&self) -> String {
        format!("emulator-{}", self.emulator_port)
    }

    pub fn display_spec(&self) -> String {
        format!(
            "{}x{}/{}",
            self.display_width, self.display_height, self.display_dpi
        )
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("apkstart.db")
    }

    pub fn emulator_log_path(&self) -> PathBuf {
        self.state_dir.join("emulator.log")
    }

    pub fn session_log_path(&self, package: &str) -> PathBuf {
        let safe: String = package
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.state_dir.join("sessions").join(format!("{safe}.log"))
    }

    pub fn avd_ini_path(&self) -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".android/avd")
            .join(format!("{}.ini", self.avd_name))
    }

    pub fn avd_dir(&self) -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".android/avd")
            .join(format!("{}.avd", self.avd_name))
    }

    pub fn avd_config_path(&self) -> PathBuf {
        self.avd_dir().join("config.ini")
    }

    pub fn avd_exists(&self) -> bool {
        self.avd_ini_path().is_file()
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        fs::create_dir_all(self.state_dir.join("sessions"))?;
        if self.shared_enabled {
            fs::create_dir_all(&self.shared_dir)?;
        }
        Ok(())
    }

    /// Guarda solo los ajustes de periféricos en `config.toml`, conservando el
    /// resto de claves que el usuario tenga escritas a mano.
    pub fn save_peripheral_settings(&self) -> Result<()> {
        let path = Self::config_path();
        let mut root = if path.is_file() {
            let text = fs::read_to_string(&path)?;
            toml::from_str::<toml::Value>(&text).unwrap_or(toml::Value::Table(Default::default()))
        } else {
            toml::Value::Table(Default::default())
        };
        let table = root.as_table_mut().ok_or_else(|| {
            crate::Error::Config("la configuración raíz debe ser una tabla".into())
        })?;
        table.insert(
            "camera_back".into(),
            toml::Value::String(self.camera_back.clone()),
        );
        table.insert(
            "camera_front".into(),
            toml::Value::String(self.camera_front.clone()),
        );
        table.insert(
            "host_audio_input".into(),
            toml::Value::Boolean(self.host_audio_input),
        );
        table.insert(
            "gamepad_uhid".into(),
            toml::Value::Boolean(self.gamepad_uhid),
        );
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(&root)
            .map_err(|error| crate::Error::Config(error.to_string()))?;
        fs::write(path, text)?;
        Ok(())
    }

    /// Guarda la configuración de la carpeta compartida sin perder otras claves.
    pub fn save_shared_settings(&self) -> Result<()> {
        self.save_values(&[
            ("shared_enabled", toml::Value::Boolean(self.shared_enabled)),
            (
                "shared_dir",
                toml::Value::String(self.shared_dir.to_string_lossy().into_owned()),
            ),
            (
                "shared_guest_dir",
                toml::Value::String(self.shared_guest_dir.clone()),
            ),
            (
                "shared_max_mb",
                toml::Value::Integer(self.shared_max_mb as i64),
            ),
        ])
    }

    /// Guarda el interruptor de notificaciones sin perder otras claves.
    pub fn save_notification_settings(&self) -> Result<()> {
        self.save_values(&[(
            "notifications_enabled",
            toml::Value::Boolean(self.notifications_enabled),
        )])
    }

    /// Guarda el interruptor de comprobación automática de actualizaciones.
    pub fn save_update_settings(&self) -> Result<()> {
        self.save_values(&[(
            "update_check_enabled",
            toml::Value::Boolean(self.update_check_enabled),
        )])
    }

    /// Guarda la lista de dispositivos USB pasados al emulador.
    pub fn save_usb_settings(&self) -> Result<()> {
        let devices = toml::Value::try_from(&self.usb_passthrough)
            .unwrap_or_else(|_| toml::Value::Array(Vec::new()));
        self.save_values(&[("usb_passthrough", devices)])
    }

    /// Guarda el proxy HTTP y el DNS del emulador sin perder otras claves.
    ///
    /// Una cadena vacía o `"none"` se trata como `None`: la clave se elimina
    /// del TOML para volver a heredar el NAT/DNS del host.
    pub fn save_network_settings(&self) -> Result<()> {
        let http_proxy = self.http_proxy.as_deref().and_then(normalize_network_value);
        let dns_server = self.dns_server.as_deref().and_then(normalize_network_value);

        let mut values: Vec<(&str, toml::Value)> = Vec::new();
        let mut removals: Vec<&str> = Vec::new();
        match &http_proxy {
            Some(value) => values.push(("http_proxy", toml::Value::String(value.clone()))),
            None => removals.push("http_proxy"),
        }
        match &dns_server {
            Some(value) => values.push(("dns_server", toml::Value::String(value.clone()))),
            None => removals.push("dns_server"),
        }
        self.write_values(&values, &removals)
    }

    fn save_values(&self, values: &[(&str, toml::Value)]) -> Result<()> {
        self.write_values(values, &[])
    }

    fn write_values(&self, values: &[(&str, toml::Value)], removals: &[&str]) -> Result<()> {
        let path = Self::config_path();
        let mut root = if path.is_file() {
            let text = fs::read_to_string(&path)?;
            toml::from_str::<toml::Value>(&text).unwrap_or(toml::Value::Table(Default::default()))
        } else {
            toml::Value::Table(Default::default())
        };
        let table = root.as_table_mut().ok_or_else(|| {
            crate::Error::Config("la configuración raíz debe ser una tabla".into())
        })?;
        for key in removals {
            table.remove(*key);
        }
        for (key, value) in values {
            table.insert((*key).to_string(), value.clone());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(&root)
            .map_err(|error| crate::Error::Config(error.to_string()))?;
        fs::write(path, text)?;
        Ok(())
    }

    fn apply_env(&mut self) {
        if let Some(value) = env::var_os("APKSTART_SDK_ROOT") {
            self.sdk_root = PathBuf::from(value);
        }
        if let Some(value) = env::var_os("APKSTART_AVD") {
            self.avd_name = value.to_string_lossy().into_owned();
        }
        if let Some(value) =
            env::var_os("APKSTART_PORT").and_then(|v| v.to_str().and_then(|s| s.parse().ok()))
        {
            self.emulator_port = value;
        }
        if let Some(value) =
            env::var_os("APKSTART_ADB_PORT").and_then(|v| v.to_str().and_then(|s| s.parse().ok()))
        {
            self.adb_port = value;
        }
        if let Some(value) =
            env::var_os("APKSTART_RAM_MB").and_then(|v| v.to_str().and_then(|s| s.parse().ok()))
        {
            self.guest_ram_mb = value;
        }
        if let Some(value) =
            env::var_os("APKSTART_CORES").and_then(|v| v.to_str().and_then(|s| s.parse().ok()))
        {
            self.guest_cores = value;
        }
        if let Some(value) = env::var_os("APKSTART_GPU") {
            self.gpu_mode = value.to_string_lossy().into_owned();
        }
        if let Some(value) = env::var_os("APKSTART_CAMERA_BACK") {
            self.camera_back = value.to_string_lossy().into_owned();
        }
        if let Some(value) = env::var_os("APKSTART_CAMERA_FRONT") {
            self.camera_front = value.to_string_lossy().into_owned();
        }
        if let Ok(value) = env::var("APKSTART_HOST_AUDIO") {
            self.host_audio_input = truthy(&value);
        }
        if let Ok(value) = env::var("APKSTART_GAMEPAD") {
            self.gamepad_uhid = truthy(&value);
        }
        if let Ok(value) = env::var("APKSTART_SHARED") {
            self.shared_enabled = truthy(&value);
        }
        if let Some(value) = env::var_os("APKSTART_SHARED_DIR") {
            self.shared_dir = PathBuf::from(value);
        }
        if let Ok(value) = env::var("APKSTART_SHARED_GUEST_DIR") {
            self.shared_guest_dir = value;
        }
        if let Some(value) = env::var_os("APKSTART_SHARED_MAX_MB")
            .and_then(|v| v.to_str().and_then(|s| s.parse().ok()))
        {
            self.shared_max_mb = value;
        }
        if let Ok(value) = env::var("APKSTART_NOTIFICATIONS") {
            self.notifications_enabled = truthy(&value);
        }
        if let Ok(value) = env::var("APKSTART_UPDATE_CHECK") {
            self.update_check_enabled = truthy(&value);
        }
        if let Ok(value) = env::var("APKSTART_USB_PASSTHROUGH") {
            self.usb_passthrough = parse_usb_list(&value);
        }
        if let Some(value) = env::var_os("APKSTART_SCRCPY") {
            self.scrcpy_path = PathBuf::from(value);
        }
        if let Some(value) = env::var_os("APKSTART_SCRCPY_SERVER") {
            self.scrcpy_server_path = Some(PathBuf::from(value));
        }
        if let Ok(value) = env::var("APKSTART_ALLOW_TCG") {
            self.allow_tcg = matches!(value.as_str(), "1" | "true" | "yes");
        }
        if let Ok(value) = env::var("APKSTART_COLD_BOOT") {
            self.cold_boot = matches!(value.as_str(), "1" | "true" | "yes");
        }
        if let Some(value) = env::var_os("APKSTART_SHUTDOWN_TIMEOUT")
            .and_then(|v| v.to_str().and_then(|s| s.parse().ok()))
        {
            self.shutdown_timeout_secs = value;
        }
        if let Some(value) = env::var_os("APKSTART_HTTP_PROXY") {
            self.http_proxy = normalize_network_value(&value.to_string_lossy());
        }
        if let Some(value) = env::var_os("APKSTART_DNS_SERVER") {
            self.dns_server = normalize_network_value(&value.to_string_lossy());
        }
    }

    fn expand_tilde(&mut self) {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        self.sdk_root = expand_path(&self.sdk_root, &home);
        self.adb_path = expand_path(&self.adb_path, &home);
        self.emulator_path = expand_path(&self.emulator_path, &home);
        self.scrcpy_path = expand_path(&self.scrcpy_path, &home);
        self.shared_dir = expand_path(&self.shared_dir, &home);
        self.data_dir = expand_path(&self.data_dir, &home);
        self.state_dir = expand_path(&self.state_dir, &home);
        if let Some(server) = &self.scrcpy_server_path {
            self.scrcpy_server_path = Some(expand_path(server, &home));
        }
    }

    fn normalize_tools(&mut self) {
        let sdk_adb = self.sdk_root.join("platform-tools/adb");
        let sdk_emulator = self.sdk_root.join("emulator/emulator");
        if !self.adb_path.is_file() && sdk_adb.is_file() {
            self.adb_path = sdk_adb;
        }
        if !self.emulator_path.is_file() && sdk_emulator.is_file() {
            self.emulator_path = sdk_emulator;
        }
        if !self.scrcpy_path.is_file()
            && let Some(found) = find_in_path("scrcpy")
        {
            self.scrcpy_path = found;
        }
        let server_missing = self
            .scrcpy_server_path
            .as_ref()
            .map(|path| !path.is_file())
            .unwrap_or(true);
        if server_missing {
            self.scrcpy_server_path = find_scrcpy_server();
        }
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn find_scrcpy_server() -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    [
        home.join(".local/opt/scrcpy/usr/share/scrcpy/scrcpy-server"),
        PathBuf::from("/usr/share/scrcpy/scrcpy-server"),
        PathBuf::from("/usr/local/share/scrcpy/scrcpy-server"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

/// Parsea `APKSTART_USB_PASSTHROUGH=2dc8:310a,045e:028e` en dispositivos.
fn parse_usb_list(value: &str) -> Vec<UsbPassthrough> {
    value
        .split(',')
        .filter_map(|item| {
            let (vendor_id, product_id) = item.trim().split_once(':')?;
            let vendor_id = vendor_id.trim().trim_start_matches("0x");
            let product_id = product_id.trim().trim_start_matches("0x");
            if vendor_id.is_empty() || product_id.is_empty() {
                return None;
            }
            Some(UsbPassthrough {
                vendor_id: vendor_id.to_ascii_lowercase(),
                product_id: product_id.to_ascii_lowercase(),
                bus: None,
                port: None,
                label: None,
            })
        })
        .collect()
}

fn truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Normaliza un valor de red (proxy o DNS): cadena vacía o `"none"` (sin
/// distinguir mayúsculas) se tratan como `None`.
fn normalize_network_value(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn expand_path(path: &Path, home: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if text == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return home.join(rest);
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_and_display_defaults() {
        let config = Config::default();
        assert_eq!(
            config.serial(),
            format!("emulator-{}", config.emulator_port)
        );
        assert_eq!(
            config.display_spec(),
            format!(
                "{}x{}/{}",
                config.display_width, config.display_height, config.display_dpi
            )
        );
    }

    #[test]
    fn expands_tilde() {
        let home = Path::new("/home/tester");
        assert_eq!(
            expand_path(Path::new("~/Android/Sdk"), home),
            home.join("Android/Sdk")
        );
        assert_eq!(
            expand_path(Path::new("/opt/sdk"), home),
            PathBuf::from("/opt/sdk")
        );
    }

    #[test]
    fn toml_uses_defaults_for_missing_fields() {
        let config: Config = toml::from_str(r#"avd_name = "prueba""#).unwrap();
        assert_eq!(config.avd_name, "prueba");
        assert_eq!(config.emulator_port, 5556);
        assert_eq!(config.adb_port, 5038);
        assert_eq!(config.display_dpi, 215);
        assert_eq!(config.camera_back, "emulated");
        assert_eq!(config.camera_front, "none");
        assert!(config.host_audio_input);
        assert!(config.gamepad_uhid);
        assert!(config.shared_enabled);
        assert_eq!(config.shared_guest_dir, "/sdcard/ApkStartShared");
        assert!(config.notifications_enabled);
        assert!(config.update_check_enabled);
        assert!(config.usb_passthrough.is_empty());
        assert!(config.http_proxy.is_none());
        assert!(config.dns_server.is_none());
        assert_eq!(config.shutdown_timeout_secs, 20);
    }

    #[test]
    fn parses_usb_passthrough_entries() {
        let config: Config = toml::from_str(
            r#"
            [[usb_passthrough]]
            vendor_id = "2dc8"
            product_id = "310a"
            label = "8BitDo"

            [[usb_passthrough]]
            vendor_id = "045e"
            product_id = "028e"
            bus = "1"
            port = "4.1"
            "#,
        )
        .unwrap();
        assert_eq!(config.usb_passthrough.len(), 2);
        assert_eq!(
            config.usb_passthrough[0].emulator_arg(),
            "vendorid=2dc8,productid=310a"
        );
        assert_eq!(
            config.usb_passthrough[1].emulator_arg(),
            "vendorid=045e,productid=028e,hostbus=1,hostport=4.1"
        );
    }

    #[test]
    fn parses_usb_list_from_env_format() {
        let devices = parse_usb_list("0x2dc8:0x310a, 045e:028e, malformed");
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id(), "2dc8:310a");
        assert_eq!(devices[1].id(), "045e:028e");
    }

    #[test]
    fn parses_peripheral_settings() {
        let config: Config = toml::from_str(
            r#"
            camera_back = "webcam0"
            camera_front = "none"
            host_audio_input = false
            gamepad_uhid = false
            "#,
        )
        .unwrap();
        assert_eq!(config.camera_back, "webcam0");
        assert!(!config.host_audio_input);
        assert!(!config.gamepad_uhid);
    }

    #[test]
    fn parses_network_settings_from_toml() {
        let config: Config = toml::from_str(
            r#"
            avd_name = "prueba"
            http_proxy = "http://localhost:8080"
            dns_server = "1.1.1.1"
            "#,
        )
        .unwrap();
        assert_eq!(config.http_proxy.as_deref(), Some("http://localhost:8080"));
        assert_eq!(config.dns_server.as_deref(), Some("1.1.1.1"));
    }

    #[test]
    fn network_settings_default_to_none_without_keys() {
        let config: Config = toml::from_str(r#"avd_name = "prueba""#).unwrap();
        assert_eq!(config.http_proxy, None);
        assert_eq!(config.dns_server, None);
    }

    #[test]
    fn normalizes_network_values() {
        assert_eq!(normalize_network_value(""), None);
        assert_eq!(normalize_network_value("   "), None);
        assert_eq!(normalize_network_value("none"), None);
        assert_eq!(normalize_network_value("  NONE  "), None);
        assert_eq!(
            normalize_network_value("http://localhost:8080"),
            Some("http://localhost:8080".to_string())
        );
        assert_eq!(
            normalize_network_value(" 1.1.1.1 "),
            Some("1.1.1.1".to_string())
        );
    }
}
