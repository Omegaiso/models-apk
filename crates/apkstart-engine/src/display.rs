//! Descubrimiento del entorno gráfico de la sesión.
//!
//! El daemon puede arrancar antes de que el escritorio exporte `DISPLAY` y
//! `WAYLAND_DISPLAY` al gestor de systemd del usuario. En ese caso el emulador
//! falla al inicializar EGL y scrcpy no puede abrir la ventana. Si las variables
//! no están en el entorno, se deducen de los sockets de la sesión.

use std::fs;
use std::path::PathBuf;

use tokio::process::Command;

pub(crate) fn apply(command: &mut Command) {
    if missing("DISPLAY")
        && let Some(display) = x11_display()
    {
        command.env("DISPLAY", display);
    }
    if missing("WAYLAND_DISPLAY")
        && let Some(display) = wayland_display()
    {
        command.env("WAYLAND_DISPLAY", display);
    }
    if missing("XAUTHORITY")
        && let Some(path) = xauthority()
    {
        command.env("XAUTHORITY", path);
    }
}

/// Busca el `xauth_*` que KWin/XWayland deja en el runtime del usuario.
/// Sin `XAUTHORITY`, el emulador arranca `DISPLAY=:0` pero EGL falla con
/// “Authorization required”.
fn xauthority() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let uid = unsafe { libc::getuid() };
            Some(PathBuf::from(format!("/run/user/{uid}")))
        })?;
    xauthority_in(&runtime)
}

fn xauthority_in(runtime: &std::path::Path) -> Option<PathBuf> {
    let mut candidates = fs::read_dir(runtime)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("xauth_") {
                let path = entry.path();
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|metadata| metadata.modified().ok());
                Some((modified, path))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    candidates.sort_by_key(|(modified, _)| *modified);
    candidates.pop().map(|(_, path)| path)
}

fn missing(name: &str) -> bool {
    std::env::var_os(name)
        .map(|value| value.is_empty())
        .unwrap_or(true)
}

fn x11_number(name: &str) -> Option<u32> {
    let number = name.strip_prefix('X')?;
    if number.is_empty() || !number.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    number.parse::<u32>().ok()
}

fn x11_display() -> Option<String> {
    let mut displays = fs::read_dir("/tmp/.X11-unix")
        .ok()?
        .flatten()
        .filter_map(|entry| x11_number(&entry.file_name().to_string_lossy()))
        .collect::<Vec<_>>();
    displays.sort_unstable();
    displays.first().map(|number| format!(":{number}"))
}

fn wayland_display() -> Option<String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let mut displays = fs::read_dir(runtime)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("wayland-") && !name.ends_with(".lock") {
                Some(name)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    displays.sort();
    displays.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_x11_socket_names() {
        assert_eq!(x11_number("X0"), Some(0));
        assert_eq!(x11_number("X12"), Some(12));
        assert_eq!(x11_number("X0-lock"), None);
        assert_eq!(x11_number("wayland-1"), None);
    }

    #[test]
    fn finds_xauthority_in_runtime_dir() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("xauth_old"), b"old").unwrap();
        fs::write(dir.path().join("xauth_new"), b"new").unwrap();
        fs::write(dir.path().join("wayland-1"), b"").unwrap();
        let path = xauthority_in(dir.path()).unwrap();
        assert!(
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("xauth_")
        );
    }

    #[test]
    fn missing_xauthority_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(xauthority_in(dir.path()).is_none());
    }
}
