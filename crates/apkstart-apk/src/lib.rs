use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use apk_info::Apk;
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("APK inválido: {0}")]
    InvalidApk(String),
    #[error("el APK no declara un package válido")]
    MissingPackage,
}

/// Metadatos que ApkStart necesita para instalar y lanzar una app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApkInfo {
    pub path: PathBuf,
    pub package: String,
    pub label: String,
    pub version_name: Option<String>,
    pub version_code: i64,
    pub main_activity: Option<String>,
    pub icon_resource: Option<String>,
    pub min_sdk: Option<i64>,
    pub target_sdk: Option<i64>,
    pub abis: Vec<String>,
    pub permissions: Vec<String>,
    /// Valor crudo de `android:appCategory` del manifiesto, si está declarado.
    pub android_category: Option<String>,
    /// Categorías freedesktop derivadas de la clasificación.
    pub categories: Vec<String>,
}

impl ApkInfo {
    /// Componente `paquete/activity` si el APK declara una activity de launcher.
    pub fn main_component(&self) -> Option<String> {
        self.main_activity.as_ref().map(|activity| {
            if activity.starts_with('.') {
                format!("{}/{}", self.package, activity)
            } else if activity.contains('/') {
                activity.clone()
            } else {
                format!("{}/{}", self.package, activity)
            }
        })
    }
}

/// Extrae un recurso (por ejemplo, el icono resuelto del manifiesto) del APK.
pub fn read_resource(path: &Path, resource: &str) -> Result<Vec<u8>, Error> {
    let apk = Apk::new(path).map_err(|error| Error::InvalidApk(error.to_string()))?;
    let (bytes, _) = apk
        .read(resource)
        .map_err(|error| Error::InvalidApk(format!("no se pudo leer {resource}: {error}")))?;
    Ok(bytes)
}

/// Extrae el icono de lanzador: elige la variante de mayor densidad y compone
/// adaptive icons (PNG) cuando foreground y background son bitmaps.
pub fn read_icon(path: &Path, info: &ApkInfo) -> Result<Option<Vec<u8>>, Error> {
    let Some(resource) = info.icon_resource.as_deref() else {
        return Ok(None);
    };
    let apk = Apk::new(path).map_err(|error| Error::InvalidApk(error.to_string()))?;
    let names = collect_names(&apk);
    let (bytes, _) = apk
        .read(resource)
        .map_err(|error| Error::InvalidApk(format!("no se pudo leer {resource}: {error}")))?;

    if is_image(&bytes) {
        if let Some(best) = best_density_variant(&names, file_stem(resource))
            && let Ok((candidate, _)) = apk.read(best)
        {
            return Ok(Some(candidate));
        }
        return Ok(Some(bytes));
    }

    if !resource.ends_with(".xml") {
        return Ok(None);
    }

    // Adaptive icon: resuelve foreground/background y compone si son bitmaps.
    let (arsc_bytes, _) = apk
        .read("resources.arsc")
        .map_err(|error| Error::InvalidApk(format!("no se pudo leer resources.arsc: {error}")))?;
    let mut arsc_slice = arsc_bytes.as_slice();
    let arsc = apk_info::ARSC::new(&mut arsc_slice)
        .map_err(|error| Error::InvalidApk(format!("resources.arsc inválido: {error:?}")))?;
    let mut xml_slice = bytes.as_slice();
    let axml = apk_info::AXML::new(&mut xml_slice, Some(&arsc))
        .map_err(|error| Error::InvalidApk(format!("adaptive icon inválido: {error:?}")))?;

    let foreground = resolve_drawable(&apk, &axml, &arsc, &names, "foreground")?;
    let background = resolve_drawable(&apk, &axml, &arsc, &names, "background")?;
    let background_color = background_color(&axml, &arsc);
    let has_background = axml
        .get_attribute_value("background", "drawable", Some(&arsc))
        .is_some();

    // Sin foreground bitmap (vector o ausente) no inventamos render vectorial.
    let Some(foreground) = foreground else {
        return Ok(None);
    };
    if !is_png(&foreground) {
        // Solo componemos PNG (crate `png`); devuelve el bitmap tal cual.
        return Ok(Some(foreground));
    }

    match background {
        Some(background) if is_png(&background) => {
            Ok(compose_adaptive(&foreground, Some(&background), None))
        }
        _ if background_color.is_some() => {
            Ok(compose_adaptive(&foreground, None, background_color))
        }
        _ if has_background => {
            // Fondo presente pero no resuelto a bitmap/color: blanco.
            Ok(compose_adaptive(
                &foreground,
                None,
                Some([255, 255, 255, 255]),
            ))
        }
        _ => Ok(Some(foreground)),
    }
}

fn collect_names(apk: &Apk) -> Vec<String> {
    apk.namelist().map(|name| name.to_string()).collect()
}

fn file_stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.split('.').next().unwrap_or(file)
}

/// Rank de densidad de un path de recurso; mayor es mejor. Sin calificador = 0.
fn density_rank(path: &str) -> u32 {
    let Some(dir) = path.rsplit_once('/').map(|(dir, _)| dir) else {
        return 0;
    };
    for (qualifier, rank) in [
        ("xxxhdpi", 640),
        ("xxhdpi", 480),
        ("xhdpi", 320),
        ("hdpi", 240),
        ("mdpi", 160),
        ("ldpi", 120),
    ] {
        if dir.split('-').any(|part| part == qualifier) {
            return rank;
        }
    }
    0
}

fn is_image_variant(name: &str, stem: &str) -> bool {
    let Some((dir, file)) = name.rsplit_once('/') else {
        return false;
    };
    let Some(base_dir) = dir.strip_prefix("res/") else {
        return false;
    };
    if base_dir != "mipmap"
        && !base_dir.starts_with("mipmap-")
        && base_dir != "drawable"
        && !base_dir.starts_with("drawable-")
    {
        return false;
    }
    matches!(
        file.strip_prefix(stem),
        Some(rest) if matches!(rest, ".png" | ".webp" | ".jpg" | ".jpeg")
    )
}

fn best_density_variant<'a>(names: &'a [String], stem: &str) -> Option<&'a str> {
    let mut best: Option<(&'a str, u32)> = None;
    for name in names {
        if !is_image_variant(name, stem) {
            continue;
        }
        let rank = density_rank(name);
        if best.is_none_or(|(_, best_rank)| rank > best_rank) {
            best = Some((name, rank));
        }
    }
    best.map(|(name, _)| name)
}

fn resolve_drawable(
    apk: &Apk,
    axml: &apk_info::AXML,
    arsc: &apk_info::ARSC,
    names: &[String],
    tag: &str,
) -> Result<Option<Vec<u8>>, Error> {
    let Some(resolved) = axml.get_attribute_value(tag, "drawable", Some(arsc)) else {
        return Ok(None);
    };
    if resolved.starts_with('#') || resolved.starts_with('@') {
        // Color literal o referencia sin resolver: no es un bitmap.
        return Ok(None);
    }
    let stem = file_stem(&resolved).to_string();
    let path = best_density_variant(names, &stem)
        .map(str::to_string)
        .unwrap_or(resolved);
    match apk.read(&path) {
        Ok((candidate, _)) if is_image(&candidate) => Ok(Some(candidate)),
        Ok(_) => Ok(None),
        Err(error) => Err(Error::InvalidApk(format!(
            "no se pudo leer {path}: {error}"
        ))),
    }
}

fn background_color(axml: &apk_info::AXML, arsc: &apk_info::ARSC) -> Option<[u8; 4]> {
    let value = axml.get_attribute_value("background", "drawable", Some(arsc))?;
    parse_color(&value)
}

/// Parsea `#RGB`, `#ARGB`, `#RRGGBB` o `#AARRGGBB` a RGBA.
fn parse_color(value: &str) -> Option<[u8; 4]> {
    let hex = value.strip_prefix('#')?.trim();
    let components: Vec<u8> = match hex.len() {
        3 | 4 => hex
            .chars()
            .map(|c| c.to_digit(16).map(|d| (d * 17) as u8))
            .collect::<Option<Vec<u8>>>()?,
        6 | 8 => hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                std::str::from_utf8(pair)
                    .ok()
                    .and_then(|s| u8::from_str_radix(s, 16).ok())
            })
            .collect::<Option<Vec<u8>>>()?,
        _ => return None,
    };
    match components.as_slice() {
        [r, g, b] => Some([*r, *g, *b, 255]),
        [a, r, g, b] => Some([*r, *g, *b, *a]),
        _ => None,
    }
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn is_image(bytes: &[u8]) -> bool {
    is_png(bytes)
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(&b"WEBP"[..]))
        || bytes.starts_with(b"\xff\xd8\xff")
}

struct RgbaImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

fn decode_png_rgba(bytes: &[u8]) -> Option<RgbaImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let data = &buffer[..info.buffer_size()];
    let width = info.width;
    let height = info.height;
    let pixels = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
            for chunk in data.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            rgba
        }
        png::ColorType::Grayscale => {
            let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
            for &gray in data {
                rgba.extend_from_slice(&[gray, gray, gray, 255]);
            }
            rgba
        }
        png::ColorType::GrayscaleAlpha => {
            let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
            for chunk in data.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            rgba
        }
        _ => return None,
    };
    Some(RgbaImage {
        width,
        height,
        pixels,
    })
}

fn encode_png_rgba(width: u32, height: u32, pixels: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(pixels).ok()?;
    }
    Some(output)
}

/// Compone un adaptive icon 512×512: fondo (bitmap o color) y foreground encima.
fn compose_adaptive(
    foreground: &[u8],
    background: Option<&[u8]>,
    background_color: Option<[u8; 4]>,
) -> Option<Vec<u8>> {
    const SIZE: u32 = 512;
    let foreground = decode_png_rgba(foreground)?;
    let background = match background {
        Some(bytes) => Some(decode_png_rgba(bytes)?),
        None => None,
    };
    let mut canvas = vec![0u8; (SIZE * SIZE * 4) as usize];
    match (background.as_ref(), background_color) {
        (Some(background), _) => blit_scaled(&mut canvas, SIZE, background),
        (None, Some(color)) => fill(&mut canvas, color),
        (None, None) => fill(&mut canvas, [255, 255, 255, 255]),
    }
    overlay_scaled(&mut canvas, SIZE, &foreground);
    encode_png_rgba(SIZE, SIZE, &canvas)
}

fn fill(canvas: &mut [u8], color: [u8; 4]) {
    for pixel in canvas.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&color);
    }
}

/// Escala (nearest) el bitmap al lienzo y sobreescribe (fondo).
fn blit_scaled(canvas: &mut [u8], size: u32, image: &RgbaImage) {
    for y in 0..size {
        let src_y = ((y as u64 * image.height as u64) / size as u64) as usize;
        for x in 0..size {
            let src_x = ((x as u64 * image.width as u64) / size as u64) as usize;
            let src = (src_y * image.width as usize + src_x) * 4;
            let dst = ((y * size + x) * 4) as usize;
            canvas[dst..dst + 4].copy_from_slice(&image.pixels[src..src + 4]);
        }
    }
}

/// Escala (nearest) el bitmap y lo mezcla encima (alpha, source-over).
fn overlay_scaled(canvas: &mut [u8], size: u32, image: &RgbaImage) {
    for y in 0..size {
        let src_y = ((y as u64 * image.height as u64) / size as u64) as usize;
        for x in 0..size {
            let src_x = ((x as u64 * image.width as u64) / size as u64) as usize;
            let src = (src_y * image.width as usize + src_x) * 4;
            let dst = ((y * size + x) * 4) as usize;
            blend_over(&mut canvas[dst..dst + 4], &image.pixels[src..src + 4]);
        }
    }
}

fn blend_over(dst: &mut [u8], src: &[u8]) {
    let src_a = src[3] as u32;
    let dst_a = dst[3] as u32;
    if src_a == 0 {
        return;
    }
    if src_a == 255 || dst_a == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let out_a = src_a + dst_a * (255 - src_a) / 255;
    for channel in 0..3 {
        let sc = src[channel] as u32;
        let dc = dst[channel] as u32;
        let out = (sc * src_a + dc * dst_a * (255 - src_a) / 255) / out_a;
        dst[channel] = out as u8;
    }
    dst[3] = out_a as u8;
}

/// Vista plana de una activity declarada, lista para seleccionar la principal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityView {
    pub name: String,
    pub enabled: bool,
    pub exported: bool,
    pub main_launcher: bool,
}

/// Vista plana de un `<activity-alias>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasView {
    pub name: String,
    pub target_activity: String,
    pub enabled: bool,
    pub exported: bool,
    pub main_launcher: bool,
}

/// Elige la activity principal: prefiere una activity declarada, enabled y
/// exported, con MAIN+LAUNCHER; si solo hay alias usa su `target_activity`
/// cuando está declarada y si no el propio alias.
pub fn select_main_activity(
    package: &str,
    main_names: &[String],
    activities: &[ActivityView],
    aliases: &[AliasView],
) -> Option<String> {
    let main = main_names
        .iter()
        .map(|name| normalize_name(package, name))
        .collect::<BTreeSet<_>>();

    for activity in activities {
        if activity.enabled
            && activity.exported
            && activity.main_launcher
            && main.contains(&normalize_name(package, &activity.name))
        {
            return Some(activity.name.clone());
        }
    }

    for alias in aliases {
        if alias.enabled
            && alias.exported
            && alias.main_launcher
            && main.contains(&normalize_name(package, &alias.name))
        {
            if let Some(name) = declared_activity_name(package, &alias.target_activity, activities)
            {
                return Some(name);
            }
            return Some(alias.name.clone());
        }
    }

    // Fallback: si el manifiesto declara un launcher con datos incompletos,
    // devolvemos el target declarado o el propio nombre.
    for name in main_names {
        let normalized = normalize_name(package, name);
        if let Some(activity) = activities
            .iter()
            .find(|activity| normalize_name(package, &activity.name) == normalized)
        {
            return Some(activity.name.clone());
        }
        if let Some(alias) = aliases
            .iter()
            .find(|alias| normalize_name(package, &alias.name) == normalized)
        {
            if let Some(name) = declared_activity_name(package, &alias.target_activity, activities)
            {
                return Some(name);
            }
            return Some(alias.name.clone());
        }
    }
    None
}

fn declared_activity_name(
    package: &str,
    target: &str,
    activities: &[ActivityView],
) -> Option<String> {
    let target = normalize_name(package, target);
    activities
        .iter()
        .find(|activity| normalize_name(package, &activity.name) == target)
        .map(|activity| activity.name.clone())
}

fn normalize_name(package: &str, name: &str) -> String {
    if let Some(rest) = name.strip_prefix('.') {
        format!("{package}.{rest}")
    } else if name.contains('.') || name.contains('/') {
        name.to_string()
    } else {
        format!("{package}.{name}")
    }
}

fn not_disabled(value: Option<&str>) -> bool {
    value != Some("false")
}

fn is_main_launcher(intent_filters: &[apk_info::models::IntentFilter]) -> bool {
    intent_filters.iter().any(|filter| {
        filter.actions.contains(&"android.intent.action.MAIN")
            && filter.categories.iter().any(|category| {
                *category == "android.intent.category.LAUNCHER"
                    || *category == "android.intent.category.INFO"
            })
    })
}

fn activity_view(activity: &apk_info::models::Activity) -> ActivityView {
    ActivityView {
        name: activity.name.unwrap_or_default().to_string(),
        enabled: not_disabled(activity.enabled),
        exported: not_disabled(activity.exported),
        main_launcher: is_main_launcher(&activity.intent_filters),
    }
}

fn alias_view(alias: &apk_info::models::ActivityAlias) -> AliasView {
    AliasView {
        name: alias.name.unwrap_or_default().to_string(),
        target_activity: alias.target_activity.unwrap_or_default().to_string(),
        enabled: not_disabled(alias.enabled),
        exported: not_disabled(alias.exported),
        main_launcher: is_main_launcher(&alias.intent_filters),
    }
}

pub fn read_apk(path: &Path) -> Result<ApkInfo, Error> {
    let apk = Apk::new(path).map_err(|error| Error::InvalidApk(error.to_string()))?;
    let package = apk.get_package_name().ok_or(Error::MissingPackage)?;
    let label = apk
        .get_application_label()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| package.clone());
    let version_name = apk.get_version_name();
    let version_code = apk
        .get_version_code()
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let main_names = apk
        .get_main_activities()
        .map(str::to_string)
        .collect::<Vec<_>>();
    let activities = apk
        .get_activities()
        .map(|activity| activity_view(&activity))
        .collect::<Vec<_>>();
    let aliases = apk
        .get_activity_aliases()
        .map(|alias| alias_view(&alias))
        .collect::<Vec<_>>();
    let main_activity = select_main_activity(&package, &main_names, &activities, &aliases);
    let icon_resource = apk.get_application_icon();
    let min_sdk = apk
        .get_min_sdk_version()
        .and_then(|value| value.parse::<i64>().ok());
    let target_sdk = Some(i64::from(apk.get_target_sdk_version()));
    let abis = apk
        .get_native_libraries()
        .filter_map(abi_from_library_path)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let permissions: Vec<String> = apk.get_permissions().map(str::to_string).collect();
    let android_category = apk
        .get_application_category()
        .map(|category| category.to_string());
    let categories =
        classify_categories(&package, &label, android_category.as_deref(), &permissions);

    Ok(ApkInfo {
        path: path.to_path_buf(),
        package,
        label,
        version_name,
        version_code,
        main_activity,
        icon_resource,
        min_sdk,
        target_sdk,
        abis,
        permissions,
        android_category,
        categories,
    })
}

fn abi_from_library_path(path: &str) -> Option<String> {
    let mut parts = path.split('/');
    if parts.next()? != "lib" {
        return None;
    }
    let abi = parts.next()?;
    matches!(
        abi,
        "armeabi" | "armeabi-v7a" | "arm64-v8a" | "x86" | "x86_64" | "riscv64" | "mips" | "mips64"
    )
    .then(|| abi.to_string())
}

/// Clasifica una app Android en categorías freedesktop para que KDE/GNOME la
/// coloquen en el menú como una app nativa (Internet, Juegos, Multimedia...).
///
/// Prioridad: `android:appCategory` del manifiesto y, si no ayuda, heurísticas
/// por nombre de paquete y etiqueta. Los permisos solo se usan como último
/// recurso (servicio de accesibilidad). El resultado nunca es vacío, no tiene
/// duplicados y siempre incluye una categoría principal (`Network`, `Game`,
/// `AudioVideo`, `Graphics`, `Office`, `Development`, `System` o `Utility`).
pub fn classify_categories(
    package: &str,
    label: &str,
    android_category: Option<&str>,
    permissions: &[String],
) -> Vec<String> {
    if let Some(categories) = categories_from_android(android_category) {
        return categories;
    }
    if let Some(categories) = categories_from_heuristics(package, label) {
        return categories;
    }
    if permissions
        .iter()
        .any(|permission| permission.ends_with("BIND_ACCESSIBILITY_SERVICE"))
    {
        return vec!["Utility".to_string(), "Accessibility".to_string()];
    }
    vec!["Utility".to_string()]
}

/// Traduce los valores oficiales de `android:appCategory`; cualquier otro valor
/// se ignora y deja paso a las heurísticas.
fn categories_from_android(category: Option<&str>) -> Option<Vec<String>> {
    let categories: Vec<&str> = match category?.trim().to_ascii_lowercase().as_str() {
        "game" => vec!["Game"],
        "audio" => vec!["AudioVideo", "Audio"],
        "video" => vec!["AudioVideo", "Video"],
        "image" => vec!["Graphics", "Photography"],
        "social" => vec!["Network", "InstantMessaging"],
        "news" => vec!["Network", "News"],
        "productivity" => vec!["Office"],
        "maps" => vec!["Utility", "Maps"],
        "accessibility" => vec!["Utility", "Accessibility"],
        _ => return None,
    };
    Some(categories.into_iter().map(str::to_string).collect())
}

/// Heurísticas por paquete y etiqueta: `(keywords, categorías)`. El primer
/// grupo con una keyword que encaje decide la clasificación.
const HEURISTICS: &[(&[&str], &[&str])] = &[
    // Navegadores.
    (
        &[
            "firefox", "chrome", "chromium", "brave", "opera", "vivaldi", "browser",
        ],
        &["Network", "WebBrowser"],
    ),
    // Correo.
    (
        &["mail", "email", "thunderbird", "protonmail"],
        &["Network", "Email"],
    ),
    // Chat y mensajería.
    (
        &[
            "chat",
            "message",
            "messenger",
            "telegram",
            "signal",
            "whatsapp",
            "discord",
            "slack",
            "mastodon",
            "tusky",
            "element",
        ],
        &["Network", "InstantMessaging"],
    ),
    // Juegos.
    (
        &[
            "game",
            "sudoku",
            "chess",
            "puzzle",
            "minecraft",
            "emulator",
            "retro",
            "arcade",
        ],
        &["Game"],
    ),
    // Multimedia.
    (
        &[
            "player", "music", "audio", "video", "podcast", "spotify", "vlc", "mpv", "newpipe",
            "youtube", "netflix", "radio",
        ],
        &["AudioVideo"],
    ),
    // Gráficos y fotos.
    (
        &[
            "photo", "gallery", "camera", "image", "paint", "draw", "scan",
        ],
        &["Graphics"],
    ),
    // Oficina.
    (
        &[
            "office", "docs", "document", "pdf", "word", "excel", "sheet", "slide", "notes",
            "notion", "obsidian",
        ],
        &["Office"],
    ),
    // Desarrollo.
    (
        &[
            "code",
            "git",
            "terminal",
            "termux",
            "developer",
            "adb",
            "shell",
            "ide",
        ],
        &["Development"],
    ),
    // Sistema y tiendas de apps.
    (
        &[
            "settings",
            "files",
            "filemanager",
            "launcher",
            "keyboard",
            "vpn",
            "firewall",
            "magisk",
            "f-droid",
            "fdroid",
            "updater",
        ],
        &["System"],
    ),
];

fn categories_from_heuristics(package: &str, label: &str) -> Option<Vec<String>> {
    let haystack = format!("{package} {label}").to_ascii_lowercase();
    let tokens = tokenize(&haystack);
    for (keywords, categories) in HEURISTICS {
        if keywords
            .iter()
            .any(|keyword| matches_keyword(&haystack, &tokens, keyword))
        {
            return Some(
                categories
                    .iter()
                    .map(|category| (*category).to_string())
                    .collect(),
            );
        }
    }
    None
}

/// Keywords que solo encajan como palabra o segmento completo: `git` no debería
/// encajar dentro de `digital`, ni `ide` dentro de `identity`, ni `word` dentro
/// de `password`.
const TOKEN_ONLY_KEYWORDS: &[&str] = &["git", "ide", "word"];

fn matches_keyword(haystack: &str, tokens: &[String], keyword: &str) -> bool {
    if TOKEN_ONLY_KEYWORDS.contains(&keyword) {
        tokens.iter().any(|token| token == keyword)
    } else {
        haystack.contains(keyword)
    }
}

/// Palabras o segmentos alfanuméricos: `org.fdroid.fdroid F-Droid` ->
/// `org`, `fdroid`, `fdroid`, `f`, `droid`.
fn tokenize(value: &str) -> Vec<String> {
    value
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activity(name: &str, enabled: bool, exported: bool, main_launcher: bool) -> ActivityView {
        ActivityView {
            name: name.to_string(),
            enabled,
            exported,
            main_launcher,
        }
    }

    fn alias(
        name: &str,
        target: &str,
        enabled: bool,
        exported: bool,
        main_launcher: bool,
    ) -> AliasView {
        AliasView {
            name: name.to_string(),
            target_activity: target.to_string(),
            enabled,
            exported,
            main_launcher,
        }
    }

    fn solid_png(rgba: [u8; 4]) -> Vec<u8> {
        // PNG RGBA de 2×2 con un único color.
        let pixels = rgba.repeat(4);
        encode_png_rgba(2, 2, &pixels).unwrap()
    }

    #[test]
    fn ranks_density_qualifiers() {
        assert_eq!(density_rank("res/mipmap-xxxhdpi/ic_launcher.png"), 640);
        assert_eq!(density_rank("res/mipmap-xxhdpi-v4/ic_launcher.png"), 480);
        assert_eq!(density_rank("res/drawable-hdpi/foo.png"), 240);
        assert_eq!(density_rank("res/drawable/foo.png"), 0);
        assert_eq!(density_rank("res/mipmap-nodpi/foo.png"), 0);
        assert_eq!(density_rank("assets/foo.png"), 0);
    }

    #[test]
    fn picks_highest_density_variant() {
        let names = vec![
            "res/mipmap-mdpi/ic_launcher.png".to_string(),
            "res/mipmap-xxxhdpi/ic_launcher.png".to_string(),
            "res/mipmap-hdpi/ic_launcher.png".to_string(),
            "res/mipmap-xxhdpi/ic_launcher_round.png".to_string(), // otro stem
            "AndroidManifest.xml".to_string(),
        ];
        assert_eq!(
            best_density_variant(&names, "ic_launcher"),
            Some("res/mipmap-xxxhdpi/ic_launcher.png")
        );
        assert_eq!(
            best_density_variant(&names, "ic_launcher_round"),
            Some("res/mipmap-xxhdpi/ic_launcher_round.png")
        );
        assert_eq!(best_density_variant(&names, "no_existe"), None);
    }

    #[test]
    fn parses_colors() {
        assert_eq!(parse_color("#ff0000"), Some([255, 0, 0, 255]));
        assert_eq!(parse_color("#f00"), Some([255, 0, 0, 255]));
        assert_eq!(parse_color("#aabbccdd"), Some([0xbb, 0xcc, 0xdd, 0xaa]));
        assert_eq!(parse_color("#abcd"), Some([0xbb, 0xcc, 0xdd, 0xaa]));
        assert_eq!(parse_color("blanco"), None);
        assert_eq!(parse_color("#12"), None);
    }

    #[test]
    fn composes_foreground_over_background() {
        let composed = compose_adaptive(
            &solid_png([0, 0, 255, 255]),
            Some(&solid_png([255, 0, 0, 255])),
            None,
        )
        .unwrap();
        let decoded = decode_png_rgba(&composed).unwrap();
        assert_eq!((decoded.width, decoded.height), (512, 512));
        // foreground opaco cubre el fondo.
        assert_eq!(&decoded.pixels[0..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn transparent_foreground_shows_background() {
        let composed = compose_adaptive(
            &solid_png([0, 0, 0, 0]),
            Some(&solid_png([255, 0, 0, 255])),
            None,
        )
        .unwrap();
        let decoded = decode_png_rgba(&composed).unwrap();
        assert_eq!(&decoded.pixels[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn background_color_fills_canvas() {
        let composed =
            compose_adaptive(&solid_png([0, 0, 0, 0]), None, Some([0, 255, 0, 255])).unwrap();
        let decoded = decode_png_rgba(&composed).unwrap();
        assert_eq!(&decoded.pixels[0..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn blends_alpha_source_over() {
        let mut dst = [255u8, 0, 0, 255];
        blend_over(&mut dst, &[0, 0, 255, 128]);
        assert_eq!(dst, [127, 0, 128, 255]);
    }

    #[test]
    fn prefers_direct_activity_over_alias() {
        let main = vec!["com.foo.MainActivity".to_string()];
        let activities = vec![activity("com.foo.MainActivity", true, true, true)];
        let aliases = vec![alias(
            "com.foo.IconActivity",
            "com.foo.MainActivity",
            true,
            true,
            true,
        )];
        assert_eq!(
            select_main_activity("com.foo", &main, &activities, &aliases),
            Some("com.foo.MainActivity".to_string())
        );
    }

    #[test]
    fn alias_resolves_to_declared_target() {
        let main = vec!["com.foo.IconActivity".to_string()];
        let activities = vec![activity("com.foo.MainActivity", true, true, true)];
        let aliases = vec![alias(
            "com.foo.IconActivity",
            "com.foo.MainActivity",
            true,
            true,
            true,
        )];
        assert_eq!(
            select_main_activity("com.foo", &main, &activities, &aliases),
            Some("com.foo.MainActivity".to_string())
        );
    }

    #[test]
    fn alias_without_declared_target_returns_alias() {
        let main = vec!["com.foo.IconActivity".to_string()];
        let activities: Vec<ActivityView> = vec![];
        let aliases = vec![alias("com.foo.IconActivity", ".Missing", true, true, true)];
        assert_eq!(
            select_main_activity("com.foo", &main, &activities, &aliases),
            Some("com.foo.IconActivity".to_string())
        );
    }

    #[test]
    fn disabled_activity_is_skipped() {
        let main = vec![
            "com.foo.Disabled".to_string(),
            "com.foo.MainActivity".to_string(),
        ];
        let activities = vec![
            activity("com.foo.Disabled", false, true, true),
            activity("com.foo.MainActivity", true, true, true),
        ];
        assert_eq!(
            select_main_activity("com.foo", &main, &activities, &[]),
            Some("com.foo.MainActivity".to_string())
        );
    }

    #[test]
    fn no_main_activity_returns_none() {
        let main: Vec<String> = vec![];
        let activities = vec![activity("com.foo.NotLauncher", true, true, false)];
        assert_eq!(
            select_main_activity("com.foo", &main, &activities, &[]),
            None
        );
    }

    #[test]
    fn normalizes_relative_component_names() {
        assert_eq!(normalize_name("com.foo", ".Main"), "com.foo.Main");
        assert_eq!(normalize_name("com.foo", "Main"), "com.foo.Main");
        assert_eq!(normalize_name("com.foo", "com.foo.Main"), "com.foo.Main");
        assert_eq!(
            normalize_name("com.foo", "com.other.Main"),
            "com.other.Main"
        );
    }

    #[test]
    fn extracts_abi_from_native_library_path() {
        assert_eq!(
            abi_from_library_path("lib/x86_64/libfoo.so").as_deref(),
            Some("x86_64")
        );
        assert_eq!(
            abi_from_library_path("lib/arm64-v8a/libbar.so").as_deref(),
            Some("arm64-v8a")
        );
        assert_eq!(abi_from_library_path("classes.dex"), None);
        assert_eq!(abi_from_library_path("lib/desconocida/libfoo.so"), None);
    }

    #[test]
    fn rejects_non_apk_file() {
        let path = std::env::temp_dir().join(format!(
            "apkstart-no-apk-{}-{}.apk",
            std::process::id(),
            super::tests_helpers::unique_suffix()
        ));
        std::fs::write(&path, b"esto no es un zip").unwrap();
        let result = read_apk(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.is_err());
    }

    #[test]
    fn classifies_firefox_as_webbrowser() {
        let categories = classify_categories("org.mozilla.firefox", "Firefox", None, &[]);
        assert_eq!(
            categories,
            vec!["Network".to_string(), "WebBrowser".to_string()]
        );
    }

    #[test]
    fn classifies_sudoku_game() {
        let categories = classify_categories("com.lantern.sudoku", "Lantern Sudoku", None, &[]);
        assert_eq!(categories, vec!["Game".to_string()]);
    }

    #[test]
    fn android_audio_category_maps_to_audiovideo() {
        let categories = classify_categories("com.example.app", "Example", Some("audio"), &[]);
        assert_eq!(categories.first().map(String::as_str), Some("AudioVideo"));
    }

    #[test]
    fn classifies_fdroid_as_system() {
        let categories = classify_categories("org.fdroid.fdroid", "F-Droid", None, &[]);
        assert_eq!(categories, vec!["System".to_string()]);
    }

    #[test]
    fn unknown_app_falls_back_to_utility() {
        let categories = classify_categories("com.example.app", "Example", None, &[]);
        assert_eq!(categories, vec!["Utility".to_string()]);
    }

    #[test]
    fn unknown_android_category_uses_heuristics() {
        let categories = classify_categories(
            "com.example.browser",
            "Example Browser",
            Some("desconocida"),
            &[],
        );
        assert_eq!(categories.first().map(String::as_str), Some("Network"));
    }

    #[test]
    fn accessibility_service_permission_maps_to_utility_accessibility() {
        let permissions = vec!["android.permission.BIND_ACCESSIBILITY_SERVICE".to_string()];
        let categories =
            classify_categories("com.example.a11y", "Example A11y", None, &permissions);
        assert_eq!(
            categories,
            vec!["Utility".to_string(), "Accessibility".to_string()]
        );
    }

    #[test]
    fn token_only_keywords_do_not_match_inside_other_words() {
        // `git` no debe encajar dentro de `digital`.
        let categories = classify_categories("com.example.digital", "Digital Wellbeing", None, &[]);
        assert_eq!(categories, vec!["Utility".to_string()]);
    }

    #[test]
    fn parses_real_apk_when_available() {
        let path = std::env::var_os("APKSTART_TEST_APK")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/opencode/F-Droid.apk"));
        if !path.is_file() {
            return;
        }
        let info = read_apk(&path).expect("F-Droid debería parsearse");
        assert_eq!(info.package, "org.fdroid.fdroid");
        assert_eq!(info.label, "F-Droid");
        assert_eq!(
            info.main_activity.as_deref(),
            Some("org.fdroid.MainActivity"),
            "debe preferir la activity principal, no el alias IconActivity"
        );
        assert!(info.main_component().is_some());
        assert!(info.version_code > 0);
        assert_eq!(info.categories, vec!["System".to_string()]);
        println!(
            "main_activity={:?} icon_resource={:?}",
            info.main_activity, info.icon_resource
        );
        let icon = read_icon(&path, &info).expect("el icono de F-Droid debería extraerse");
        assert!(icon.is_some(), "F-Droid debería tener icono");
        println!("icon_bytes={}", icon.map(|bytes| bytes.len()).unwrap_or(0));
    }
}

#[cfg(test)]
mod tests_helpers {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    pub fn unique_suffix() -> u64 {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        time ^ COUNTER.fetch_add(1, Ordering::Relaxed)
    }
}
