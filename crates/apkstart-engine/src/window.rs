//! Recientra la ventana de scrcpy en el monitor activo.
//!
//! Con varios monitores, SDL3 abre la ventana donde está el cursor o en el
//! monitor primario, que puede no ser el que el usuario está mirando. El helper
//! elige el mecanismo según el compositor:
//!
//! - KDE (Wayland y X11): scripting KWin por D-Bus.
//! - Hyprland: `hyprctl` con los clientes/monitores en JSON.
//! - Sway: `swaymsg` con el árbol de contenedores.
//! - X11: `xdotool` + `xrandr`.
//! - GNOME Wayland: sin API externa soportada; no-op.
//!
//! La operación es fire-and-forget: nunca bloquea ni hace fallar el lanzamiento
//! de scrcpy.

use std::path::{Path, PathBuf};
use std::time::Duration;

use apkstart_core::{Config, Db, WindowState};
use serde_json::Value;
use tokio::process::Command;
use tokio::time::{sleep, timeout};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compositor {
    Kde,
    Hyprland,
    Sway,
    X11,
    GnomeWayland,
    Unknown,
}

/// Lanza en segundo plano el recentrado de la ventana de scrcpy en el monitor
/// activo. No falla si faltan herramientas o el compositor no lo soporta.
///
/// Además, en los entornos soportados guarda best-effort el tamaño real de la
/// ventana en `window_state` (Hyprland/Sway/X11 directamente; KWin a través de
/// D-Bus `SetWindowStateJson` en el daemon).
pub fn spawn_place_on_active_screen(config: &Config, package: String, title: String) {
    let app_id = apkstart_core::app_id(&package);
    let db_path = config.db_path();
    let compositor = compositor_from_env();
    tracing::debug!(?compositor, %app_id, "recentrando ventana en el monitor activo");
    match compositor {
        Compositor::Kde => {
            let Some(qdbus) = find_qdbus() else {
                tracing::debug!(
                    "qdbus no encontrado en PATH: se omite el recentrado de la ventana"
                );
                return;
            };
            tokio::spawn(async move {
                run_place(&qdbus, &app_id, &title, &package).await;
            });
        }
        Compositor::Hyprland => {
            if find_in_path("hyprctl").is_none() {
                tracing::debug!("hyprctl no encontrado: se omite el recentrado");
                return;
            }
            tokio::spawn(async move {
                run_hyprland(&app_id, &title, &db_path, &package).await;
            });
        }
        Compositor::Sway => {
            if find_in_path("swaymsg").is_none() {
                tracing::debug!("swaymsg no encontrado: se omite el recentrado");
                return;
            }
            tokio::spawn(async move {
                run_sway(&app_id, &title, &db_path, &package).await;
            });
        }
        Compositor::X11 => {
            if find_in_path("xdotool").is_none() {
                tracing::debug!("xdotool no encontrado: se omite el recentrado");
                return;
            }
            tokio::spawn(async move {
                run_x11(&app_id, &title, &db_path, &package).await;
            });
        }
        Compositor::GnomeWayland => {
            tracing::debug!("GNOME Wayland no permite mover ventanas externas; no-op");
        }
        Compositor::Unknown => {
            tracing::debug!("compositor sin soporte de recentrado; no-op");
        }
    }
}

fn compositor_from_env() -> Compositor {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let session = std::env::var("XDG_SESSION_TYPE").ok();
    let hyprland = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some();
    let sway = std::env::var_os("SWAYSOCK").is_some();
    let wayland =
        std::env::var_os("WAYLAND_DISPLAY").is_some() || session_is_wayland(session.as_deref());
    let display = std::env::var_os("DISPLAY").is_some();
    detect_compositor(
        &desktop,
        session.as_deref(),
        hyprland,
        sway,
        wayland,
        display,
    )
}

/// Decide el compositor a partir de valores ya leídos del entorno. Es una
/// función pura para poder probar la matriz sin tocar variables globales.
pub fn detect_compositor(
    desktop: &str,
    session_type: Option<&str>,
    hyprland_signature: bool,
    sway_socket: bool,
    wayland: bool,
    display: bool,
) -> Compositor {
    if desktop_is_kde(desktop) {
        return Compositor::Kde;
    }
    let desktop = desktop.to_ascii_lowercase();
    if hyprland_signature || desktop.contains("hyprland") {
        return Compositor::Hyprland;
    }
    if sway_socket || desktop.contains("sway") {
        return Compositor::Sway;
    }
    if wayland || session_is_wayland(session_type) {
        if desktop.contains("gnome") {
            Compositor::GnomeWayland
        } else {
            Compositor::Unknown
        }
    } else if display || session_type.is_some_and(|value| value.eq_ignore_ascii_case("x11")) {
        Compositor::X11
    } else {
        Compositor::Unknown
    }
}

async fn run_place(qdbus: &Path, app_id: &str, title: &str, package: &str) {
    let script = build_place_script(app_id, title, package);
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

    // El script sondea la lista de ventanas hasta ~10 s; se mantiene cargado
    // 5 minutos para capturar también redimensionados posteriores del usuario.
    tokio::time::sleep(Duration::from_secs(300)).await;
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

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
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
var targetPackage = {PACKAGE};
var screen = workspace.activeScreen.geometry;
var attempts = 0;
var placedClient = null;
var reportTimer = new QTimer();
reportTimer.interval = 500;

function matchWindow(c) {
  var rc = ""; var cap = "";
  try { rc = String(c.resourceClass); } catch (e) { rc = ""; }
  try { cap = String(c.caption); } catch (e) { cap = ""; }
  return rc === targetClass || (targetTitle.length > 0 && cap === targetTitle);
}

function reportState(c) {
  // `clientGeometry` no incluye decoraciones; `--window-height` de scrcpy se
  // refiere al área cliente. Si no existe, cae al frame completo.
  var g = null;
  try { g = c.clientGeometry; } catch (e) { g = null; }
  if (!g) {
    try { g = c.frameGeometry; } catch (e) { g = null; }
  }
  if (!g) { return; }
  var max = false; var full = false;
  try { max = !!c.maximized; } catch (e) {}
  try { full = !!c.fullScreen; } catch (e) {}
  var json = JSON.stringify({
    package: targetPackage,
    width: g.width,
    height: g.height,
    maximized: max,
    fullscreen: full,
    output: null,
    scale: 1.0
  });
  try {
    callDBus("org.apkstart.Manager1", "/org/apkstart/Manager1",
             "org.apkstart.Manager1", "SetWindowStateJson", json);
  } catch (e) {}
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
    if (placedClient !== c) {
      placedClient = c;
      try {
        c.frameGeometryChanged.connect(function () {
          reportTimer.stop();
          reportTimer.start();
        });
      } catch (e) {}
      reportState(c);
    }
    return true;
  }
  return false;
}

reportTimer.timeout.connect(function () {
  if (placedClient !== null) { reportState(placedClient); }
});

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
/// (`io.github.apkstart.<pkg>`), `title` el título de scrcpy y `package` el
/// package Android (para reportar el estado por D-Bus). El script localiza la
/// ventana por clase o por título, la centra y reporta su tamaño.
pub fn build_place_script(app_id: &str, title: &str, package: &str) -> String {
    PLACE_SCRIPT_TEMPLATE
        .replace("{APP_ID}", &js_string_literal(app_id))
        .replace("{TITLE}", &js_string_literal(title))
        .replace("{PACKAGE}", &js_string_literal(package))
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

impl Rect {
    /// Coordenada superior izquierda para centrar una ventana sin cambiar su
    /// tamaño. Si la ventana es mayor que el monitor, se alinea al origen.
    pub fn center_for(&self, width: i64, height: i64) -> (i64, i64) {
        (
            self.x + (self.width - width).max(0) / 2,
            self.y + (self.height - height).max(0) / 2,
        )
    }

    fn contains(&self, x: i64, y: i64) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

async fn run_output(program: &str, args: &[&str]) -> Option<String> {
    let output = timeout(
        Duration::from_secs(5),
        Command::new(program).args(args).output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

async fn run_status(program: &str, args: &[&str]) -> bool {
    timeout(
        Duration::from_secs(5),
        Command::new(program).args(args).status(),
    )
    .await
    .is_ok_and(|status| status.is_ok_and(|status| status.success()))
}

/// Guarda best-effort el tamaño real de la ventana en `window_state`. Los
/// errores se registran a nivel debug y nunca propagan: la captura de geometría
/// es informativa y no debe interferir con el lanzamiento.
fn save_window_state(db_path: &Path, package: &str, width: i64, height: i64) {
    if width <= 0 || height <= 0 {
        return;
    }
    let Ok(db) = Db::open(db_path) else {
        tracing::debug!("no se pudo abrir la BD para guardar el estado de la ventana");
        return;
    };
    let state = WindowState::new(package, width as u32, height as u32);
    if let Err(error) = db.set_window_state(&state) {
        tracing::debug!(
            %error,
            package = %package,
            "no se pudo guardar el estado de la ventana (best-effort)"
        );
    }
}

async fn run_hyprland(app_id: &str, title: &str, db_path: &Path, package: &str) {
    for _ in 0..40 {
        let monitor = match run_output("hyprctl", &["-j", "monitors"]).await {
            Some(output) => parse_hypr_monitor(&output),
            None => None,
        };
        let client = match run_output("hyprctl", &["-j", "clients"]).await {
            Some(output) => parse_hypr_client(&output, app_id, title),
            None => None,
        };
        if let (Some(monitor), Some(client)) = (monitor, client) {
            let (x, y) = monitor.center_for(client.width, client.height);
            let move_arg = format!("exact {x} {y},address:{}", client.address);
            if run_status("hyprctl", &["dispatch", "movewindowpixel", &move_arg]).await {
                let focus_arg = format!("address:{}", client.address);
                let _ = run_status("hyprctl", &["dispatch", "focuswindow", &focus_arg]).await;
                save_window_state(db_path, package, client.width, client.height);
                return;
            }
        }
        sleep(Duration::from_millis(250)).await;
    }
    tracing::debug!(%app_id, "no se encontró la ventana de Hyprland en 10 s");
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyprClient {
    pub address: String,
    pub width: i64,
    pub height: i64,
}

pub fn parse_hypr_monitor(output: &str) -> Option<Rect> {
    let value: Value = serde_json::from_str(output).ok()?;
    let monitors = value.as_array()?;
    let monitor = monitors
        .iter()
        .find(|monitor| monitor["focused"].as_bool() == Some(true))
        .or_else(|| monitors.first())?;
    Some(Rect {
        x: monitor["x"].as_i64()?,
        y: monitor["y"].as_i64()?,
        width: monitor["width"].as_i64()?,
        height: monitor["height"].as_i64()?,
    })
}

pub fn parse_hypr_client(output: &str, app_id: &str, title: &str) -> Option<HyprClient> {
    let value: Value = serde_json::from_str(output).ok()?;
    let clients = value.as_array()?;
    let mut by_title = None;
    for client in clients {
        let class = client["class"].as_str().unwrap_or_default();
        let initial = client["initialClass"].as_str().unwrap_or_default();
        let cursor = if class == app_id || initial == app_id {
            Some(client)
        } else {
            if by_title.is_none() && !title.is_empty() && client["title"].as_str() == Some(title) {
                by_title = Some(client);
            }
            None
        };
        if let Some(client) = cursor {
            return hypr_client_from_value(client);
        }
    }
    by_title.and_then(hypr_client_from_value)
}

fn hypr_client_from_value(client: &Value) -> Option<HyprClient> {
    let address = client["address"].as_str()?.to_string();
    let size = client["size"].as_array()?;
    let width = size.first()?.as_i64()?;
    let height = size.get(1)?.as_i64()?;
    Some(HyprClient {
        address,
        width,
        height,
    })
}

async fn run_sway(app_id: &str, title: &str, db_path: &Path, package: &str) {
    for _ in 0..40 {
        let monitor = match run_output("swaymsg", &["-t", "get_outputs", "-r"]).await {
            Some(output) => parse_sway_output(&output),
            None => None,
        };
        let node = match run_output("swaymsg", &["-t", "get_tree", "-r"]).await {
            Some(output) => parse_sway_tree(&output, app_id, title),
            None => None,
        };
        if let (Some(monitor), Some(node)) = (monitor, node) {
            let (x, y) = monitor.center_for(node.width, node.height);
            let selector = format!("[con_id={}]", node.id);
            let x = x.to_string();
            let y = y.to_string();
            if run_status("swaymsg", &[&selector, "move", "position", &x, &y]).await {
                let _ = run_status("swaymsg", &[&selector, "focus"]).await;
                save_window_state(db_path, package, node.width, node.height);
                return;
            }
        }
        sleep(Duration::from_millis(250)).await;
    }
    tracing::debug!(%app_id, "no se encontró la ventana de Sway en 10 s");
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwayNode {
    pub id: i64,
    pub width: i64,
    pub height: i64,
}

pub fn parse_sway_output(output: &str) -> Option<Rect> {
    let value: Value = serde_json::from_str(output).ok()?;
    let outputs = value.as_array()?;
    let output = outputs
        .iter()
        .find(|output| output["focused"].as_bool() == Some(true))
        .or_else(|| outputs.first())?;
    rect_from_value(&output["rect"])
}

pub fn parse_sway_tree(output: &str, app_id: &str, title: &str) -> Option<SwayNode> {
    let value: Value = serde_json::from_str(output).ok()?;
    find_sway_node(&value, app_id, title)
}

fn find_sway_node(value: &Value, app_id: &str, title: &str) -> Option<SwayNode> {
    let class = value["window_properties"]["class"]
        .as_str()
        .unwrap_or_default();
    let node_app = value["app_id"].as_str().unwrap_or_default();
    let name = value["name"].as_str().unwrap_or_default();
    let matches = node_app == app_id || class == app_id || (!title.is_empty() && name == title);
    if matches
        && let (Some(id), Some(rect)) = (value["id"].as_i64(), rect_from_value(&value["rect"]))
    {
        return Some(SwayNode {
            id,
            width: rect.width,
            height: rect.height,
        });
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = value[key].as_array() {
            for child in children {
                if let Some(node) = find_sway_node(child, app_id, title) {
                    return Some(node);
                }
            }
        }
    }
    None
}

fn rect_from_value(value: &Value) -> Option<Rect> {
    Some(Rect {
        x: value["x"].as_i64()?,
        y: value["y"].as_i64()?,
        width: value["width"].as_i64()?,
        height: value["height"].as_i64()?,
    })
}

async fn run_x11(app_id: &str, title: &str, db_path: &Path, package: &str) {
    for _ in 0..40 {
        let monitor = match x11_active_monitor().await {
            Some(monitor) => monitor,
            None => {
                sleep(Duration::from_millis(250)).await;
                continue;
            }
        };
        let Some(window) = x11_find_window(app_id, title).await else {
            sleep(Duration::from_millis(250)).await;
            continue;
        };
        let geometry = run_output("xdotool", &["getwindowgeometry", "--shell", &window]).await;
        let Some((width, height)) = geometry.as_deref().and_then(parse_xdotool_geometry) else {
            sleep(Duration::from_millis(250)).await;
            continue;
        };
        let (x, y) = monitor.center_for(width, height);
        let x = x.to_string();
        let y = y.to_string();
        if run_status("xdotool", &["windowmove", &window, &x, &y]).await {
            let _ = run_status("xdotool", &["windowactivate", &window]).await;
            save_window_state(db_path, package, width, height);
            return;
        }
        sleep(Duration::from_millis(250)).await;
    }
    tracing::debug!(%app_id, "no se encontró la ventana de X11 en 10 s");
}

async fn x11_find_window(app_id: &str, title: &str) -> Option<String> {
    let by_class = run_output("xdotool", &["search", "--onlyvisible", "--class", app_id]).await;
    if let Some(window) = by_class.as_deref().and_then(first_nonempty_line) {
        return Some(window);
    }
    if title.is_empty() {
        return None;
    }
    run_output("xdotool", &["search", "--onlyvisible", "--name", title])
        .await
        .as_deref()
        .and_then(first_nonempty_line)
}

fn first_nonempty_line(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

async fn x11_active_monitor() -> Option<Rect> {
    let pointer = run_output("xdotool", &["getmouselocation", "--shell"]).await;
    let point = pointer.as_deref().and_then(parse_xdotool_pointer);
    let monitors = run_output("xrandr", &["--listmonitors"]).await?;
    let monitors = parse_xrandr_monitors(&monitors);
    if let Some((x, y)) = point
        && let Some(monitor) = monitors.iter().find(|monitor| monitor.contains(x, y))
    {
        return Some(*monitor);
    }
    monitors.first().copied()
}

pub fn parse_xdotool_pointer(output: &str) -> Option<(i64, i64)> {
    let mut x = None;
    let mut y = None;
    for line in output.lines() {
        if let Some(value) = line.strip_prefix("X=") {
            x = value.trim().parse().ok();
        } else if let Some(value) = line.strip_prefix("Y=") {
            y = value.trim().parse().ok();
        }
    }
    Some((x?, y?))
}

pub fn parse_xdotool_geometry(output: &str) -> Option<(i64, i64)> {
    let mut width = None;
    let mut height = None;
    for line in output.lines() {
        if let Some(value) = line.strip_prefix("WIDTH=") {
            width = value.trim().parse().ok();
        } else if let Some(value) = line.strip_prefix("HEIGHT=") {
            height = value.trim().parse().ok();
        }
    }
    Some((width?, height?))
}

pub fn parse_xrandr_monitors(output: &str) -> Vec<Rect> {
    let mut monitors = Vec::new();
    for line in output.lines() {
        if !line.contains(':') {
            continue;
        }
        let Some(token) = line
            .split_whitespace()
            .find(|token| token.contains('x') && token.contains('+'))
        else {
            continue;
        };
        let token = token.trim_start_matches(['+', '*']);
        let Some((size, position)) = token.split_once('+') else {
            continue;
        };
        let Some((x, y)) = position.split_once('+') else {
            continue;
        };
        let Some((width, height)) = size.split_once('x') else {
            continue;
        };
        let (Ok(width), Ok(height), Ok(x), Ok(y)) = (
            width.split('/').next().unwrap_or("").parse::<i64>(),
            height.split('/').next().unwrap_or("").parse::<i64>(),
            x.parse::<i64>(),
            y.parse::<i64>(),
        ) else {
            continue;
        };
        monitors.push(Rect {
            x,
            y,
            width,
            height,
        });
    }
    monitors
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
        let script = build_place_script("io.github.apkstart.example", "Mi App", "org.example.app");
        assert!(script.contains("workspace.activeScreen.geometry"));
        assert!(script.contains("frameGeometry = {"));
        assert!(!script.contains("Qt.rect"));
        assert!(script.contains("var targetClass = \"io.github.apkstart.example\";"));
        assert!(script.contains("var targetTitle = \"Mi App\";"));
        assert!(script.contains("var targetPackage = \"org.example.app\";"));
        assert!(script.contains("SetWindowStateJson"));
        assert!(script.contains("frameGeometryChanged.connect"));
        assert!(script.contains("reportTimer.interval = 500"));
    }

    #[test]
    fn place_script_escapes_injected_values() {
        let script = build_place_script(r#"pkg"x"#, "ti\\ttulo", r#"org"example"#);
        assert!(script.contains(r#"var targetClass = "pkg\"x";"#));
        assert!(script.contains(r#"var targetTitle = "ti\\ttulo";"#));
        assert!(script.contains(r#"var targetPackage = "org\"example";"#));
    }

    #[test]
    fn detects_compositor_matrix() {
        assert_eq!(
            detect_compositor("KDE", Some("wayland"), false, false, true, false),
            Compositor::Kde
        );
        assert_eq!(
            detect_compositor("KDE", Some("x11"), false, false, false, true),
            Compositor::Kde
        );
        assert_eq!(
            detect_compositor("Hyprland", Some("wayland"), true, false, true, false),
            Compositor::Hyprland
        );
        assert_eq!(
            detect_compositor("sway", Some("wayland"), false, true, true, false),
            Compositor::Sway
        );
        assert_eq!(
            detect_compositor("GNOME", Some("wayland"), false, false, true, false),
            Compositor::GnomeWayland
        );
        assert_eq!(
            detect_compositor("i3", Some("x11"), false, false, false, true),
            Compositor::X11
        );
        assert_eq!(
            detect_compositor("", None, false, false, false, false),
            Compositor::Unknown
        );
    }

    #[test]
    fn centers_without_changing_size_and_clamps() {
        let monitor = Rect {
            x: 1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        assert_eq!(monitor.center_for(600, 800), (2580, 140));
        assert_eq!(monitor.center_for(3000, 4000), (1920, 0));
    }

    #[test]
    fn parses_hyprland_monitor_and_client() {
        let monitors = r#"[
            {"name":"DP-1","x":0,"y":0,"width":1920,"height":1080,"focused":false},
            {"name":"HDMI-A-1","x":1920,"y":0,"width":1920,"height":1080,"focused":true}
        ]"#;
        assert_eq!(
            parse_hypr_monitor(monitors),
            Some(Rect {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080
            })
        );
        let clients = r#"[
            {"address":"0xabc","class":"firefox","title":"Otra","size":[800,600]},
            {"address":"0xdef","class":"io.github.apkstart.example","title":"Mi App","size":[552,984]}
        ]"#;
        assert_eq!(
            parse_hypr_client(clients, "io.github.apkstart.example", "Mi App"),
            Some(HyprClient {
                address: "0xdef".to_string(),
                width: 552,
                height: 984
            })
        );
    }

    #[test]
    fn parses_sway_output_and_tree() {
        let outputs = r#"[
            {"name":"eDP-1","focused":false,"rect":{"x":0,"y":0,"width":1920,"height":1080}},
            {"name":"HDMI-A-1","focused":true,"rect":{"x":1920,"y":0,"width":1920,"height":1080}}
        ]"#;
        assert_eq!(
            parse_sway_output(outputs),
            Some(Rect {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080
            })
        );
        let tree = r#"{
            "id":1,"name":"root","rect":{"x":0,"y":0,"width":3840,"height":1080},
            "nodes":[{
                "id":2,"name":"Mi App","app_id":"io.github.apkstart.example",
                "rect":{"x":10,"y":10,"width":552,"height":984},"nodes":[],"floating_nodes":[]
            }],"floating_nodes":[]
        }"#;
        assert_eq!(
            parse_sway_tree(tree, "io.github.apkstart.example", "Mi App"),
            Some(SwayNode {
                id: 2,
                width: 552,
                height: 984
            })
        );
    }

    #[test]
    fn parses_xrandr_xdotool_output() {
        let xrandr = "Monitors: 2\n 0: +*eDP-1 1920/344x1080/194+0+0  eDP-1\n 1: +HDMI-A-1 1920/527x1080/296+1920+0  HDMI-A-1\n";
        assert_eq!(
            parse_xrandr_monitors(xrandr),
            vec![
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080
                },
                Rect {
                    x: 1920,
                    y: 0,
                    width: 1920,
                    height: 1080
                }
            ]
        );
        assert_eq!(
            parse_xdotool_pointer("X=2500\nY=300\nSCREEN=1\n"),
            Some((2500, 300))
        );
        assert_eq!(
            parse_xdotool_geometry("WINDOW=1\nX=0\nY=0\nWIDTH=552\nHEIGHT=984\n"),
            Some((552, 984))
        );
    }
}
