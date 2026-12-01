use std::fs::{self, OpenOptions};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use apkstart_core::{Config, RuntimeState, RuntimeStatus};
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use tokio::time::sleep;

use crate::adb::Adb;
use crate::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    pub critical: bool,
}

pub struct AndroidEmulator {
    config: Config,
}

impl AndroidEmulator {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn kvm_available() -> bool {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/kvm")
            .is_ok()
    }

    fn avd_is_persistent(&self) -> bool {
        let Ok(text) = fs::read_to_string(self.config.avd_config_path()) else {
            return false;
        };
        !text.lines().any(|line| {
            let compact: String = line
                .chars()
                .filter(|character| !character.is_whitespace())
                .collect();
            compact == "disk.dataPartition.path=<temp>"
        })
    }

    pub fn checks(&self) -> Vec<Check> {
        let kvm = Self::kvm_available();
        let adb = self.config.adb_path.is_file();
        let emulator = self.config.emulator_path.is_file();
        let avd = self.config.avd_exists();
        let avd_persistent = self.avd_is_persistent();
        let scrcpy = self.config.scrcpy_path.is_file();
        let server = self
            .config
            .scrcpy_server_path
            .as_ref()
            .map(|path| path.is_file())
            .unwrap_or(false);
        let wayland = std::env::var("XDG_SESSION_TYPE")
            .map(|value| value.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false)
            || std::env::var_os("WAYLAND_DISPLAY").is_some();
        let session_bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some();
        let usb_rule = Path::new("/etc/udev/rules.d/99-apkstart-usb.rules").is_file();
        let usb_configured = !self.config.usb_passthrough.is_empty();

        vec![
            Check {
                name: "KVM".to_string(),
                ok: kvm,
                detail: if kvm {
                    "/dev/kvm accesible".to_string()
                } else {
                    "no se puede abrir /dev/kvm; el rendimiento será inaceptable".to_string()
                },
                critical: true,
            },
            Check {
                name: "adb".to_string(),
                ok: adb,
                detail: format!(
                    "{} (puerto de servidor {})",
                    self.config.adb_path.display(),
                    self.config.adb_port
                ),
                critical: true,
            },
            Check {
                name: "emulator".to_string(),
                ok: emulator,
                detail: self.config.emulator_path.display().to_string(),
                critical: true,
            },
            Check {
                name: "AVD".to_string(),
                ok: avd,
                detail: if avd {
                    format!(
                        "{} ({})",
                        self.config.avd_name,
                        self.config.avd_ini_path().display()
                    )
                } else {
                    format!("falta el AVD `{}`", self.config.avd_name)
                },
                critical: true,
            },
            Check {
                name: "AVD datos".to_string(),
                ok: avd_persistent,
                detail: if avd_persistent {
                    format!(
                        "partición persistente ({})",
                        self.config.avd_config_path().display()
                    )
                } else {
                    "config.ini usa datos temporales; los APK se perderán al reiniciar \
                     (elimina `disk.dataPartition.path=<temp>`)"
                        .to_string()
                },
                critical: false,
            },
            Check {
                name: "scrcpy".to_string(),
                ok: scrcpy,
                detail: self.config.scrcpy_path.display().to_string(),
                critical: true,
            },
            Check {
                name: "scrcpy-server".to_string(),
                ok: server,
                detail: self
                    .config
                    .scrcpy_server_path
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "no encontrado".to_string()),
                critical: true,
            },
            Check {
                name: "Wayland".to_string(),
                ok: wayland,
                detail: if wayland {
                    "sesión Wayland detectada".to_string()
                } else {
                    "no hay Wayland; se usará X11/XWayland como best-effort".to_string()
                },
                critical: false,
            },
            Check {
                name: "D-Bus de sesión".to_string(),
                ok: session_bus,
                detail: if session_bus {
                    "disponible".to_string()
                } else {
                    "no disponible; el daemon no podrá activarse por D-Bus".to_string()
                },
                critical: false,
            },
            Check {
                name: "USB host".to_string(),
                ok: !usb_configured || usb_rule,
                detail: if !usb_configured {
                    "sin dispositivos configurados".to_string()
                } else if usb_rule {
                    format!(
                        "{} dispositivo(s); regla udev instalada",
                        self.config.usb_passthrough.len()
                    )
                } else {
                    "dispositivos configurados pero falta /etc/udev/rules.d/99-apkstart-usb.rules"
                        .to_string()
                },
                critical: false,
            },
        ]
    }

    pub async fn status(&self) -> RuntimeStatus {
        let adb = Adb::new(&self.config);
        let process = emulator_process(&self.config);
        if adb.is_online().await {
            let booted = adb
                .shell(&["getprop", "sys.boot_completed"])
                .await
                .map(|value| value.trim() == "1")
                .unwrap_or(false);
            if booted {
                RuntimeStatus::running(self.config.serial())
            } else {
                RuntimeStatus {
                    state: RuntimeState::Starting,
                    serial: Some(self.config.serial()),
                    boot_completed: false,
                    message: Some("emulador online, Android aún arrancando".to_string()),
                }
            }
        } else if let Some(pid) = process {
            // Sin el flag `stopping` del Manager no se puede distinguir un
            // arranque de una parada; se informa como arranque y el daemon
            // responde `stopping` mientras dura `stop_runtime`.
            RuntimeStatus {
                state: RuntimeState::Starting,
                serial: Some(self.config.serial()),
                boot_completed: false,
                message: Some(format!(
                    "QEMU vivo (pid {pid}) pero Android aún no responde"
                )),
            }
        } else {
            RuntimeStatus::stopped(Some(self.config.serial()))
        }
    }

    pub async fn is_online(&self) -> bool {
        Adb::new(&self.config).is_online().await
    }

    pub async fn start(&self) -> Result<()> {
        if self.is_online().await {
            return Ok(());
        }

        require_file(&self.config.emulator_path, "emulator")?;
        require_file(&self.config.adb_path, "adb")?;
        if !self.config.avd_exists() {
            return Err(Error::Config(format!(
                "falta el AVD `{}` en {}",
                self.config.avd_name,
                self.config.avd_ini_path().display()
            )));
        }

        let kvm = Self::kvm_available();
        if !kvm && !self.config.allow_tcg {
            return Err(Error::Kvm(
                "no se puede abrir /dev/kvm; define APKSTART_ALLOW_TCG=1 para forzar TCG"
                    .to_string(),
            ));
        }
        if !kvm {
            tracing::warn!("KVM no disponible; arrancando con TCG (muy lento)");
        }

        fs::create_dir_all(&self.config.state_dir)?;
        let log_path = self.config.emulator_log_path();
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        let stderr = log.try_clone()?;

        tracing::info!(
            avd = %self.config.avd_name,
            port = self.config.emulator_port,
            gpu = %self.config.gpu_mode,
            log = %log_path.display(),
            "arrancando Android Emulator"
        );

        let mut command = Command::new(&self.config.emulator_path);
        crate::display::apply(&mut command);
        command
            .env("ANDROID_ADB_SERVER_PORT", self.config.adb_port.to_string())
            .arg("-avd")
            .arg(&self.config.avd_name)
            .arg("-no-window")
            .arg("-no-boot-anim")
            .arg("-gpu")
            .arg(&self.config.gpu_mode)
            .arg("-no-metrics")
            .arg("-camera-back")
            .arg(if self.config.camera_back.trim().is_empty() {
                "none"
            } else {
                &self.config.camera_back
            })
            .arg("-camera-front")
            .arg(if self.config.camera_front.trim().is_empty() {
                "none"
            } else {
                &self.config.camera_front
            })
            .arg("-accel")
            .arg(if kvm { "on" } else { "off" })
            .arg("-port")
            .arg(self.config.emulator_port.to_string())
            .arg("-netdelay")
            .arg("none")
            .arg("-netspeed")
            .arg("full")
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(stderr))
            .kill_on_drop(false);

        if self.config.host_audio_input {
            command.arg("-allow-host-audio");
            // El backend PulseAudio del emulador falla en algunos hosts con
            // PipeWire; ALSA usa la compatibilidad de PipeWire y permite la
            // entrada de micrófono. Se puede sobreescribir desde el entorno.
            if std::env::var_os("QEMU_AUDIO_IN_DRV").is_none() {
                command.env("QEMU_AUDIO_IN_DRV", "alsa");
            }
        }

        if self.config.cold_boot {
            command.arg("-no-snapshot-load");
        }

        for device in &self.config.usb_passthrough {
            command.arg("-usb-passthrough").arg(device.emulator_arg());
        }

        command.args(network_args(&self.config));

        let mut child = command
            .spawn()
            .map_err(|error| Error::Emulator(format!("no se pudo lanzar el emulador: {error}")))?;
        let pid = child.id();
        tracing::info!(pid = ?pid, "emulador lanzado");

        sleep(Duration::from_secs(3)).await;
        if let Some(status) = child.try_wait()? {
            let tail = log_tail(&log_path, 15);
            return Err(Error::Emulator(format!(
                "el emulador terminó al arrancar ({status}). Últimas líneas:\n{tail}"
            )));
        }

        let adb = Adb::new(&self.config);
        let boot = adb
            .wait_boot(Duration::from_secs(self.config.boot_timeout_secs))
            .await;
        if let Err(error) = boot {
            let _ = child.kill().await;
            let tail = log_tail(&log_path, 15);
            return Err(Error::Emulator(format!(
                "{error}. Últimas líneas del emulador:\n{tail}"
            )));
        }

        tracing::info!(serial = %self.config.serial(), "runtime Android listo");
        Ok(())
    }

    pub async fn ensure_running(&self) -> Result<Adb> {
        let adb = Adb::new(&self.config);
        if adb.is_online().await {
            adb.wait_boot(Duration::from_secs(self.config.boot_timeout_secs))
                .await?;
        } else {
            self.start().await?;
        }
        // Evita que Android se duerma (doze) y apague la pantalla durante las
        // sesiones. No es crítico para el lanzamiento.
        adb.keep_awake().await;
        Ok(adb)
    }

    pub async fn stop(&self) -> Result<()> {
        // Si no hay proceso QEMU, no hay nada que parar (aunque ADB tenga una
        // entrada obsoleta).
        if emulator_process(&self.config).is_none() {
            return Ok(());
        }

        let adb = Adb::new(&self.config);
        if adb.is_online_timeout(Duration::from_secs(3)).await
            && let Err(error) = adb.emu_kill().await
        {
            tracing::warn!(%error, "adb emu kill falló; se esperará al proceso QEMU");
        }

        // `adb emu kill` puede dejar ADB offline antes de que QEMU termine de
        // guardar el snapshot. Se espera al proceso real, no al estado de ADB.
        let deadline =
            Instant::now() + Duration::from_secs(self.config.shutdown_timeout_secs.max(1));
        while emulator_process(&self.config).is_some() {
            if Instant::now() >= deadline {
                let Some(pid) = emulator_process(&self.config) else {
                    return Ok(());
                };
                tracing::warn!(
                    pid,
                    timeout = self.config.shutdown_timeout_secs,
                    "QEMU no cerró a tiempo; forzando SIGTERM"
                );
                terminate_process(pid, libc::SIGTERM);
                for _ in 0..10 {
                    if emulator_process(&self.config).is_none() {
                        return Ok(());
                    }
                    sleep(Duration::from_millis(200)).await;
                }
                if let Some(pid) = emulator_process(&self.config) {
                    tracing::warn!(pid, "QEMU sigue vivo; forzando SIGKILL");
                    terminate_process(pid, libc::SIGKILL);
                }
                return Ok(());
            }
            sleep(Duration::from_millis(200)).await;
        }
        Ok(())
    }
}

/// Busca el proceso QEMU del AVD/puerto configurado en `/proc`.
fn emulator_process(config: &Config) -> Option<u32> {
    let avd = format!("-avd {}", config.avd_name);
    let port = format!("-port {}", config.emulator_port);
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.is_empty() || !name.chars().all(|character| character.is_ascii_digit()) {
            continue;
        }
        let path = entry.path().join("cmdline");
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        if bytes.is_empty() {
            continue;
        }
        let cmdline = String::from_utf8_lossy(&bytes).replace('\0', " ");
        if cmdline.contains("qemu-system")
            && (cmdline.contains(&avd) || cmdline.contains(&port))
            && let Ok(pid) = name.parse::<u32>()
        {
            return Some(pid);
        }
    }
    None
}

fn terminate_process(pid: u32, signal: libc::c_int) {
    let result = unsafe { libc::kill(pid as libc::pid_t, signal) };
    if result != 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            tracing::warn!(pid, signal, %error, "no se pudo señalizar QEMU");
        }
    }
}

fn require_file(path: &Path, name: &str) -> Result<()> {
    if path.is_file() {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "no se encontró {name} en {}",
            path.display()
        )))
    }
}

fn log_tail(path: &Path, lines: usize) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return "(sin log)".to_string();
    };
    let all = text.lines().collect::<Vec<_>>();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

/// Valor de red limpio para pasar al emulador: vacío o `"none"` = sin flag.
fn network_value(value: Option<&str>) -> Option<&str> {
    let value = value?.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(value)
    }
}

/// Flags `-http-proxy` / `-dns-server` según la configuración.
fn network_args(config: &Config) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(proxy) = network_value(config.http_proxy.as_deref()) {
        args.push("-http-proxy".to_string());
        args.push(proxy.to_string());
    }
    if let Some(dns) = network_value(config.dns_server.as_deref()) {
        args.push("-dns-server".to_string());
        args.push(dns.to_string());
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_args_are_empty_when_unset() {
        let config = Config::default();
        assert!(network_args(&config).is_empty());
    }

    #[test]
    fn network_args_build_proxy_and_dns_flags() {
        let config = Config {
            http_proxy: Some("http://localhost:8080".to_string()),
            dns_server: Some("1.1.1.1".to_string()),
            ..Config::default()
        };
        assert_eq!(
            network_args(&config),
            vec![
                "-http-proxy".to_string(),
                "http://localhost:8080".to_string(),
                "-dns-server".to_string(),
                "1.1.1.1".to_string(),
            ]
        );
    }

    #[test]
    fn network_args_skip_blank_and_none() {
        let mut config = Config {
            http_proxy: Some("   ".to_string()),
            dns_server: Some("none".to_string()),
            ..Config::default()
        };
        assert!(network_args(&config).is_empty());

        config.http_proxy = Some("http://localhost:8080".to_string());
        config.dns_server = Some("NONE".to_string());
        assert_eq!(
            network_args(&config),
            vec![
                "-http-proxy".to_string(),
                "http://localhost:8080".to_string(),
            ]
        );
    }
}
