//! Recientra la ventana de scrcpy en el monitor activo bajo KDE Plasma
//! Wayland.
//!
//! Con varios monitores, SDL3 abre la ventana donde está el cursor o en el
//! monitor primario, que puede no ser el que el usuario está mirando. KWin
//! expone su scripting por D-Bus (`org.kde.KWin /Scripting`), así que se carga
//! un script temporal que localiza la ventana recién creada y la re-centra en
//! el monitor activo sin cambiarle el tamaño. La operación es fire-and-forget:
//! nunca bloquea ni hace fallar el lanzamiento de scrcpy.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::process::Command;
use tokio::time::timeout;

/// Lanza en segundo plano el recentrado de la ventana de scrcpy en el monitor
/// activo. No hace nada (y no falla) fuera de KDE Plasma + Wayland o si no hay
/// `qdbus6`/`qdbus`/`qdbus-qt6` disponible.
pub fn spawn_place_on_active_screen(package: String, title: String) {
    if !is_kde_wayland() {
        tracing::debug!("entorno no KDE Wayland: se omite el recentrado de la ventana");
        return;
    }
    let Some(qdbus) = find_qdbus() else {
        tracing::debug!("qdbus no encontrado en PATH: se omite el recentrado de la ventana");
        return;
    };
    let app_id = apkstart_core::app_id(&package);
    tokio::spawn(async move {
        run_place(&qdbus, &app_id, &title).await;
    });
}

async fn run_place(qdbus: &Path, app_id: &str, title: &str) {
    let script = build_place_script(app_id, title);
    let Some(path) = temp_script_path() else {
        tracing::warn!("no se pudo generar una ruta temporal para el script de KWin");
        return;
    };
    if let Err(error) = tokio::fs::write(&path, script).await {
        tracing::warn!(
            path = %path.display(),
            %error,
            "no se pudo escribir el script temporal de KWin"
        );
        return;
    }
    let Some(id) = load_and_start(qdbus, &path).await else {
        let _ = tokio::fs::remove_file(&path).await;
        return;
    };

    // El script sondea la lista de ventanas hasta ~10 s; mantenlo cargado un
    // poco más para cubrir el arranque de la ventana y luego descárgalo.
    tokio::time::sleep(Duration::from_secs(12)).await;
    unload_script(qdbus, id).await;
    let _ = tokio::fs::remove_file(&path).await;
}

async fn load_and_start(qdbus: &Path, path: &Path) -> Option<i32> {
    let output = timeout(
        Duration::from_secs(5),
        Command::new(qdbus)
            .args(["org.kde.KWin", "/Scripting", "loadScript"])
            .arg(path)
            .output(),
    )
    .await;

    let output = match output {
        Ok(Ok(output)) if output.status.success() => output,
        Ok(Ok(output)) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            tracing::debug!(stderr = stderr.trim(), "KWin loadScript falló");
            return None;
        }
        Ok(Err(error)) => {
            tracing::warn!(%error, "no se pudo invocar qdbus loadScript");
            return None;
        }
        Err(_) => {
            tracing::warn!("qdbus loadScript agotó el timeout de 5 s");
            return None;
        }
    };

    let Some(id) = parse_script_id(&String::from_utf8_lossy(&output.stdout)) else {
        tracing::debug!("KWin loadScript no devolvió un id válido");
        return None;
    };
    tracing::debug!(id, "script de KWin cargado; iniciándolo");

    match timeout(
        Duration::from_secs(5),
        Command::new(qdbus)
            .args(["org.kde.KWin", "/Scripting", "start"])
            .output(),
    )
    .await
    {
        Ok(Ok(_)) => Some(id),
        Ok(Err(error)) => {
            tracing::warn!(%error, "no se pudo iniciar el script de KWin");
            Some(id)
        }
        Err(_) => {
            tracing::warn!("qdbus start agotó el timeout de 5 s");
            Some(id)
        }
    }
}

async fn unload_script(qdbus: &Path, id: i32) {
    let id = id.to_string();
    let result = timeout(
        Duration::from_secs(5),
        Command::new(qdbus)
            .args(["org.kde.KWin", "/Scripting", "unloadScript"])
            .arg(&id)
            .output(),
    )
    .await;
    match result {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => tracing::debug!(%error, "no se pudo descargar el script de KWin"),
        Err(_) => tracing::debug!("qdbus unloadScript agotó el timeout de 5 s"),
    }
}

/// Detecta si el escritorio actual es KDE. `XDG_CURRENT_DESKTOP` usa este
/// formato y la coincidencia debe ignorar mayúsculas/minúsculas.
pub fn desktop_is_kde(value: &str) -> bool {
    value.to_ascii_lowercase().contains("kde")
}

/// Detecta si la sesión es Wayland a partir del valor de `XDG_SESSION_TYPE`.
pub fn session_is_wayland(value: Option<&str>) -> bool {
    value.is_some_and(|session| session.eq_ignore_ascii_case("wayland"))
}

fn is_kde_wayland() -> bool {
    let kde = std::env::var("XDG_CURRENT_DESKTOP")
        .map(|value| desktop_is_kde(&value))
        .unwrap_or(false);
    if !kde {
        return false;
    }
    let session = std::env::var("XDG_SESSION_TYPE").ok();
    session_is_wayland(session.as_deref()) || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn find_qdbus() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for name in ["qdbus6", "qdbus", "qdbus-qt6"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn temp_script_path() -> Option<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let name = format!("apkstart-place-{}-{nanos}.js", std::process::id());
    Some(std::env::temp_dir().join(name))
}

const PLACE_SCRIPT_TEMPLATE: &str = r#"var targetClass = {APP_ID};
var targetTitle = {TITLE};
var screen = workspace.activeScreen.geometry;
var attempts = 0;
function matchWindow(c) {
  var rc = ""; var cap = "";
  try { rc = String(c.resourceClass); } catch (e) { rc = ""; }
  try { cap = String(c.caption); } catch (e) { cap = ""; }
  return rc === targetClass || (targetTitle.length > 0 && cap === targetTitle);
}
function placeOnce() {
  var list = workspace.windowList();
  for (var i = 0; i < list.length; i++) {
    var c = list[i];
    if (!matchWindow(c)) continue;
    var fg = c.frameGeometry;
    var nx = screen.x + Math.max(0, Math.floor((screen.width - fg.width) / 2));
    var ny = screen.y + Math.max(0, Math.floor((screen.height - fg.height) / 2));
    c.frameGeometry = { x: nx, y: ny, width: fg.width, height: fg.height };
    workspace.activeWindow = c;
    return true;
  }
  return false;
}
var timer = new QTimer();
timer.interval = 250;
timer.timeout.connect(function () {
  attempts += 1;
  if (placeOnce() || attempts > 40) { timer.stop(); }
});
timer.start();
placeOnce();
"#;

/// Genera el script JS de KWin. `app_id` es el `SDL_APP_ID` de la ventana
/// (`io.github.apkstart.<pkg>`) y `title` el título de scrcpy; el script
/// localiza la ventana por clase o por título.
pub fn build_place_script(app_id: &str, title: &str) -> String {
    PLACE_SCRIPT_TEMPLATE
        .replace("{APP_ID}", &js_string_literal(app_id))
        .replace("{TITLE}", &js_string_literal(title))
}

/// Escapa una cadena como literal JS entre comillas dobles.
pub fn js_string_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Extrae el id entero que devuelve `loadScript` (un número >= 0).
pub fn parse_script_id(stdout: &str) -> Option<i32> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<i32>().ok().filter(|id| *id >= 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_gate_is_case_insensitive() {
        assert!(desktop_is_kde("KDE"));
        assert!(desktop_is_kde("kde"));
        assert!(desktop_is_kde("KDE Plasma"));
        assert!(desktop_is_kde("ubuntu:KDE"));
        assert!(!desktop_is_kde("GNOME"));
        assert!(!desktop_is_kde(""));
    }

    #[test]
    fn session_gate_recognizes_wayland() {
        assert!(session_is_wayland(Some("wayland")));
        assert!(session_is_wayland(Some("Wayland")));
        assert!(!session_is_wayland(Some("x11")));
        assert!(!session_is_wayland(None));
    }

    #[test]
    fn parses_script_id() {
        assert_eq!(parse_script_id("42\n"), Some(42));
        assert_eq!(parse_script_id(" 7 "), Some(7));
        assert_eq!(parse_script_id("0"), Some(0));
        assert_eq!(parse_script_id("-1"), None);
        assert_eq!(parse_script_id("basura"), None);
        assert_eq!(parse_script_id(""), None);
    }

    #[test]
    fn escapes_js_string_literals() {
        assert_eq!(js_string_literal("simple"), "\"simple\"");
        assert_eq!(js_string_literal(r#"a\b"#), r#""a\\b""#);
        assert_eq!(js_string_literal(r#"say "hi""#), "\"say \\\"hi\\\"\"");
        assert_eq!(js_string_literal("línea\nsalto"), r#""línea\nsalto""#);
        assert_eq!(js_string_literal("retorno\rcarro"), r#""retorno\rcarro""#);
        assert_eq!(js_string_literal("📱"), "\"📱\"");
        assert_eq!(js_string_literal("\u{2028}"), "\"\\u2028\"");
        assert_eq!(js_string_literal("\u{2029}"), "\"\\u2029\"");
    }

    #[test]
    fn place_script_is_golden() {
        let script = build_place_script("io.github.apkstart.example", "Mi App");
        assert!(script.contains("workspace.activeScreen.geometry"));
        assert!(script.contains("frameGeometry = {"));
        assert!(!script.contains("Qt.rect"));
        assert!(script.contains("var targetClass = \"io.github.apkstart.example\";"));
        assert!(script.contains("var targetTitle = \"Mi App\";"));
    }

    #[test]
    fn place_script_escapes_injected_values() {
        let script = build_place_script(r#"pkg"x"#, "ti\\ttulo");
        assert!(script.contains(r#"var targetClass = "pkg\"x";"#));
        assert!(script.contains(r#"var targetTitle = "ti\\ttulo";"#));
    }
}
