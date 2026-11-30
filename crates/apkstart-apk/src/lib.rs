use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use apk_info::{ARSC, AXML, Apk};
use apk_info_xml::Element;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};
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
/// adaptive icons (bitmap o vector) cuando foreground y background existen.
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

    // Adaptive icon: resuelve foreground/background (color, bitmap o vector).
    let arsc = load_arsc(&apk)?;
    let axml = parse_axml(&bytes, &arsc)?;
    let foreground = resolve_drawable(&apk, &axml, &arsc, &names, "foreground")?;
    let background = resolve_drawable(&apk, &axml, &arsc, &names, "background")?;

    let Some(foreground) = foreground else {
        return Ok(None);
    };

    let background_bitmap = match &background {
        Some(Drawable::Bitmap(bytes)) if is_png(bytes) => Some(bytes.clone()),
        _ => None,
    };
    let background_color = match &background {
        Some(Drawable::Color(color)) => Some(*color),
        _ => None,
    };
    let has_background = background.is_some();

    match foreground {
        Drawable::Bitmap(png) => {
            if !is_png(&png) {
                // WebP/JPEG: no componemos; devuelve el bitmap tal cual.
                return Ok(Some(png));
            }
            let Some(rgba) = decode_png_rgba(&png) else {
                return Ok(Some(png));
            };
            if !has_background {
                return Ok(Some(png));
            }
            Ok(compose_adaptive_rgba(
                &rgba,
                background_bitmap.as_deref(),
                background_color,
            ))
        }
        Drawable::Vector(rgba) => {
            if !has_background {
                return Ok(encode_png_rgba(rgba.width, rgba.height, &rgba.pixels));
            }
            Ok(compose_adaptive_rgba(
                &rgba,
                background_bitmap.as_deref(),
                background_color,
            ))
        }
        Drawable::Color(_) => Ok(None),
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

/// Foreground/background resuelto de un adaptive icon.
enum Drawable {
    Color([u8; 4]),
    Bitmap(Vec<u8>),
    /// VectorDrawable renderizado a 512×512 RGBA con fondo transparente.
    Vector(RgbaImage),
}

fn load_arsc(apk: &Apk) -> Result<ARSC, Error> {
    let (arsc_bytes, _) = apk
        .read("resources.arsc")
        .map_err(|error| Error::InvalidApk(format!("no se pudo leer resources.arsc: {error}")))?;
    let mut arsc_slice = arsc_bytes.as_slice();
    ARSC::new(&mut arsc_slice)
        .map_err(|error| Error::InvalidApk(format!("resources.arsc inválido: {error:?}")))
}

fn parse_axml(bytes: &[u8], arsc: &ARSC) -> Result<AXML, Error> {
    let mut xml_slice = bytes;
    AXML::new(&mut xml_slice, Some(arsc))
        .map_err(|error| Error::InvalidApk(format!("XML inválido: {error:?}")))
}

fn resolve_drawable(
    apk: &Apk,
    axml: &AXML,
    arsc: &ARSC,
    names: &[String],
    tag: &str,
) -> Result<Option<Drawable>, Error> {
    let Some(resolved) = axml.get_attribute_value(tag, "drawable", Some(arsc)) else {
        return Ok(None);
    };
    if let Some(color) = resolve_color(&resolved, arsc) {
        return Ok(Some(Drawable::Color(color)));
    }
    if resolved.starts_with('@') {
        // Referencia sin resolver (p. ej. recurso de framework): no es dibujable.
        return Ok(None);
    }
    let stem = file_stem(&resolved).to_string();
    let path = best_density_variant(names, &stem)
        .map(str::to_string)
        .unwrap_or(resolved);
    let (bytes, _) = apk
        .read(&path)
        .map_err(|error| Error::InvalidApk(format!("no se pudo leer {path}: {error}")))?;
    if is_image(&bytes) {
        return Ok(Some(Drawable::Bitmap(bytes)));
    }
    if let Some(rgba) = render_vector_drawable(apk, arsc, &bytes) {
        return Ok(Some(Drawable::Vector(rgba)));
    }
    Ok(None)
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
/// El foreground se pasa como PNG RGBA (se decodifica internamente). Solo lo
/// usan los tests; la instalación usa `compose_adaptive_rgba`.
#[cfg(test)]
fn compose_adaptive(
    foreground: &[u8],
    background: Option<&[u8]>,
    background_color: Option<[u8; 4]>,
) -> Option<Vec<u8>> {
    let foreground = decode_png_rgba(foreground)?;
    compose_adaptive_rgba(&foreground, background, background_color)
}

/// Compone un adaptive icon 512×512 a partir de un foreground ya decodificado.
fn compose_adaptive_rgba(
    foreground: &RgbaImage,
    background: Option<&[u8]>,
    background_color: Option<[u8; 4]>,
) -> Option<Vec<u8>> {
    const SIZE: u32 = 512;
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
    overlay_scaled(&mut canvas, SIZE, foreground);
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

// ---------------------------------------------------------------------------
// Renderizado de VectorDrawable (XML) a PNG 512×512 vía SVG + resvg.
// ---------------------------------------------------------------------------

/// Tamaño fijo al que se rasteriza el foreground vectorial y se componen los
/// adaptive icons.
const RENDER_SIZE: u32 = 512;

/// Contexto compartido al construir el SVG de un vector.
struct SvgBuilder<'a> {
    arsc: &'a ARSC,
    apk: &'a Apk,
    viewport: (f32, f32),
    defs: Vec<String>,
    gradient_count: usize,
    clip_count: usize,
}

impl SvgBuilder<'_> {
    fn next_gradient_id(&mut self) -> String {
        let id = format!("grad{}", self.gradient_count);
        self.gradient_count += 1;
        id
    }

    fn next_clip_id(&mut self) -> String {
        let id = format!("clip{}", self.clip_count);
        self.clip_count += 1;
        id
    }
}

/// Convierte un VectorDrawable (XML binario ya parseado) a 512×512 RGBA.
fn render_vector_drawable(apk: &Apk, arsc: &ARSC, bytes: &[u8]) -> Option<RgbaImage> {
    let mut slice = bytes;
    let axml = AXML::new(&mut slice, Some(arsc)).ok()?;
    let root = &axml.root;
    if local_name(root) != "vector" {
        return None;
    }
    let svg = vector_to_svg(root, apk, arsc)?;
    rasterize_svg(&svg)
}

fn vector_to_svg(root: &Element, apk: &Apk, arsc: &ARSC) -> Option<String> {
    let viewport_width = attr_float(root, "viewportWidth").unwrap_or(24.0);
    let viewport_height = attr_float(root, "viewportHeight").unwrap_or(24.0);
    let viewport_width = if viewport_width > 0.0 {
        viewport_width
    } else {
        24.0
    };
    let viewport_height = if viewport_height > 0.0 {
        viewport_height
    } else {
        24.0
    };
    let alpha = attr_float(root, "alpha").unwrap_or(1.0);

    let mut builder = SvgBuilder {
        arsc,
        apk,
        viewport: (viewport_width, viewport_height),
        defs: Vec::new(),
        gradient_count: 0,
        clip_count: 0,
    };

    let mut body = String::new();
    for child in root.childrens() {
        if let Some(part) = element_to_svg(child, &mut builder) {
            body.push_str(&part);
        }
    }

    let mut svg = String::new();
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{RENDER_SIZE}\" height=\"{RENDER_SIZE}\" viewBox=\"0 0 {viewport_width} {viewport_height}\">"
    ));
    if !builder.defs.is_empty() {
        svg.push_str("<defs>");
        for def in &builder.defs {
            svg.push_str(def);
        }
        svg.push_str("</defs>");
    }
    if alpha < 1.0 {
        svg.push_str(&format!("<g opacity=\"{alpha}\">"));
    }
    svg.push_str(&body);
    if alpha < 1.0 {
        svg.push_str("</g>");
    }
    svg.push_str("</svg>");
    Some(svg)
}

fn element_to_svg(element: &Element, builder: &mut SvgBuilder) -> Option<String> {
    match local_name(element) {
        "path" => path_to_svg(element, builder),
        "group" => group_to_svg(element, builder),
        _ => None,
    }
}

fn path_to_svg(element: &Element, builder: &mut SvgBuilder) -> Option<String> {
    let path_data = attr_value(element, "pathData")?;
    let mut attrs = format!(" d=\"{}\"", escape_xml(&path_data));

    match resolve_fill(element, builder) {
        Fill::Color(color) => {
            attrs.push_str(&svg_paint_attrs(
                "fill",
                color,
                attr_float(element, "fillAlpha"),
            ));
        }
        Fill::Gradient(id) => {
            attrs.push_str(&format!(" fill=\"url(#{id})\""));
            if let Some(fill_alpha) = attr_float(element, "fillAlpha") {
                attrs.push_str(&format!(" fill-opacity=\"{fill_alpha}\""));
            }
        }
        Fill::None => attrs.push_str(" fill=\"none\""),
    }

    if let Some(stroke_color) = attr_color(element, "strokeColor", builder) {
        attrs.push_str(&svg_paint_attrs(
            "stroke",
            stroke_color,
            attr_float(element, "strokeAlpha"),
        ));
        if let Some(width) = attr_float(element, "strokeWidth") {
            attrs.push_str(&format!(" stroke-width=\"{width}\""));
        }
        if let Some(cap) = attr_value(element, "strokeLineCap") {
            let cap = match cap.as_str() {
                "round" => "round",
                "square" => "square",
                _ => "butt",
            };
            attrs.push_str(&format!(" stroke-linecap=\"{cap}\""));
        }
        if let Some(join) = attr_value(element, "strokeLineJoin") {
            let join = match join.as_str() {
                "round" => "round",
                "bevel" => "bevel",
                _ => "miter",
            };
            attrs.push_str(&format!(" stroke-linejoin=\"{join}\""));
        }
        if let Some(miter) = attr_float(element, "strokeMiterLimit") {
            attrs.push_str(&format!(" stroke-miterlimit=\"{miter}\""));
        }
    }

    if let Some(fill_type) = attr_value(element, "fillType") {
        let rule = if fill_type == "evenOdd" {
            "evenodd"
        } else {
            "nonzero"
        };
        attrs.push_str(&format!(" fill-rule=\"{rule}\""));
    }

    Some(format!("<path{attrs}/>"))
}

fn group_to_svg(element: &Element, builder: &mut SvgBuilder) -> Option<String> {
    let transform = group_transform(element);

    let mut clip_id = None;
    for child in element.childrens() {
        if local_name(child) == "clip-path"
            && let Some(path_data) = attr_value(child, "pathData")
        {
            let id = builder.next_clip_id();
            builder.defs.push(format!(
                "<clipPath id=\"{id}\"><path d=\"{}\"/></clipPath>",
                escape_xml(&path_data)
            ));
            clip_id = Some(id);
        }
    }

    let mut attrs = String::new();
    if let Some(transform) = transform {
        attrs.push_str(&format!(" transform=\"{transform}\""));
    }
    if let Some(clip_id) = clip_id {
        attrs.push_str(&format!(" clip-path=\"url(#{clip_id})\""));
    }

    let mut body = String::new();
    for child in element.childrens() {
        if local_name(child) == "clip-path" {
            continue;
        }
        if let Some(part) = element_to_svg(child, builder) {
            body.push_str(&part);
        }
    }

    Some(format!("<g{attrs}>{body}</g>"))
}

fn group_transform(element: &Element) -> Option<String> {
    let rotation = attr_float(element, "rotation").unwrap_or(0.0);
    let pivot_x = attr_float(element, "pivotX").unwrap_or(0.0);
    let pivot_y = attr_float(element, "pivotY").unwrap_or(0.0);
    let scale_x = attr_float(element, "scaleX").unwrap_or(1.0);
    let scale_y = attr_float(element, "scaleY").unwrap_or(1.0);
    let translate_x = attr_float(element, "translateX").unwrap_or(0.0);
    let translate_y = attr_float(element, "translateY").unwrap_or(0.0);

    if rotation == 0.0 && scale_x == 1.0 && scale_y == 1.0 {
        if translate_x == 0.0 && translate_y == 0.0 {
            return None;
        }
        return Some(format!("translate({translate_x} {translate_y})"));
    }
    Some(format!(
        "translate({} {}) rotate({rotation}) scale({scale_x} {scale_y}) translate({} {})",
        translate_x + pivot_x,
        translate_y + pivot_y,
        -pivot_x,
        -pivot_y
    ))
}

enum Fill {
    None,
    Color([u8; 4]),
    Gradient(String),
}

fn resolve_fill(element: &Element, builder: &mut SvgBuilder) -> Fill {
    if let Some(fill) = fill_from_aapt_attr(element, builder) {
        return fill;
    }
    let Some(value) = attr_value(element, "fillColor") else {
        return Fill::None;
    };
    if let Some(color) = resolve_color(&value, builder.arsc) {
        return Fill::Color(color);
    }
    if let Some(path) = resolve_drawable_path(&value, builder.arsc)
        && let Some(id) = load_gradient_svg(&path, builder)
    {
        return Fill::Gradient(id);
    }
    Fill::None
}

/// `<aapt:attr name="android:fillColor">` con un `<gradient>` hijo dentro de un
/// `<path>` (se conserva inline en algunos APK).
fn fill_from_aapt_attr(element: &Element, builder: &mut SvgBuilder) -> Option<Fill> {
    for child in element.childrens() {
        if local_name(child) != "attr" {
            continue;
        }
        let Some(name) = attr_value(child, "name") else {
            continue;
        };
        if name != "fillColor" && name != "android:fillColor" {
            continue;
        }
        for gradient in child.childrens() {
            if local_name(gradient) == "gradient"
                && let Some(id) = gradient_to_svg(gradient, builder)
            {
                return Some(Fill::Gradient(id));
            }
        }
    }
    None
}

enum GradientKind {
    Linear { x1: f32, y1: f32, x2: f32, y2: f32 },
    Radial { cx: f32, cy: f32, r: f32 },
}

struct Gradient {
    kind: GradientKind,
    stops: Vec<(f32, [u8; 4])>,
    tile_mode: String,
}

fn load_gradient_svg(path: &str, builder: &mut SvgBuilder) -> Option<String> {
    let (bytes, _) = builder.apk.read(path).ok()?;
    let axml = AXML::new(&mut bytes.as_slice(), Some(builder.arsc)).ok()?;
    let root = &axml.root;
    if local_name(root) != "gradient" {
        return None;
    }
    gradient_to_svg(root, builder)
}

fn gradient_to_svg(element: &Element, builder: &mut SvgBuilder) -> Option<String> {
    let gradient = gradient_from_element(element, builder)?;
    let id = builder.next_gradient_id();
    builder.defs.push(gradient_svg(&id, &gradient));
    Some(id)
}

fn gradient_from_element(element: &Element, builder: &SvgBuilder) -> Option<Gradient> {
    let gradient_type = attr_value(element, "type").unwrap_or_else(|| "linear".to_string());
    if gradient_type == "sweep" {
        // Gradiente sweep no soportado: degradamos a "sin relleno".
        return None;
    }

    let mut stops = Vec::new();
    let mut has_items = false;
    for child in element.childrens() {
        if local_name(child) != "item" {
            continue;
        }
        let offset = attr_float(child, "offset").unwrap_or(0.0).clamp(0.0, 1.0);
        let color = attr_color(child, "color", builder)?;
        stops.push((offset, color));
        has_items = true;
    }
    if !has_items {
        if let Some(color) = attr_color(element, "startColor", builder) {
            stops.push((0.0, color));
        }
        if let Some(color) = attr_color(element, "centerColor", builder) {
            stops.push((0.5, color));
        }
        if let Some(color) = attr_color(element, "endColor", builder) {
            stops.push((1.0, color));
        }
    }
    if stops.len() < 2 {
        return None;
    }

    let tile_mode = attr_value(element, "tileMode").unwrap_or_else(|| "clamp".to_string());
    let kind = if gradient_type == "radial" {
        GradientKind::Radial {
            cx: attr_float(element, "centerX").unwrap_or(0.5),
            cy: attr_float(element, "centerY").unwrap_or(0.5),
            r: attr_float(element, "gradientRadius").unwrap_or(0.5),
        }
    } else {
        let (x1, y1, x2, y2) = linear_gradient_coords(element, builder.viewport);
        GradientKind::Linear { x1, y1, x2, y2 }
    };

    Some(Gradient {
        kind,
        stops,
        tile_mode,
    })
}

fn linear_gradient_coords(element: &Element, viewport: (f32, f32)) -> (f32, f32, f32, f32) {
    if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
        attr_float(element, "startX"),
        attr_float(element, "startY"),
        attr_float(element, "endX"),
        attr_float(element, "endY"),
    ) {
        return (x1, y1, x2, y2);
    }
    let angle = attr_float(element, "angle").unwrap_or(0.0);
    linear_gradient_from_angle(angle, viewport)
}

/// Aproximación del ángulo de un gradiente lineal Android (0° = izquierda→derecha,
/// 90° = abajo→arriba) a las coordenadas del bounding box del vector.
fn linear_gradient_from_angle(angle: f32, (width, height): (f32, f32)) -> (f32, f32, f32, f32) {
    let radians = angle.rem_euclid(360.0).to_radians();
    let (ux, uy) = (radians.cos(), -radians.sin());
    let (cx, cy) = (width / 2.0, height / 2.0);
    let scale = (width / 2.0) * ux.abs() + (height / 2.0) * uy.abs();
    let scale = if scale.abs() < 1e-6 { 1.0 } else { scale };
    (
        cx - ux * scale,
        cy - uy * scale,
        cx + ux * scale,
        cy + uy * scale,
    )
}

fn gradient_svg(id: &str, gradient: &Gradient) -> String {
    let spread = match gradient.tile_mode.as_str() {
        "repeat" => "repeat",
        "mirror" => "reflect",
        _ => "pad",
    };
    let mut svg = String::new();
    match &gradient.kind {
        GradientKind::Linear { x1, y1, x2, y2 } => {
            svg.push_str(&format!(
                "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" spreadMethod=\"{spread}\" x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\">"
            ));
        }
        GradientKind::Radial { cx, cy, r } => {
            svg.push_str(&format!(
                "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" spreadMethod=\"{spread}\" cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\">"
            ));
        }
    }
    for (offset, [r, g, b, a]) in &gradient.stops {
        let opacity = *a as f32 / 255.0;
        svg.push_str(&format!(
            "<stop offset=\"{offset}\" stop-color=\"#{r:02x}{g:02x}{b:02x}\""
        ));
        if opacity < 1.0 {
            svg.push_str(&format!(" stop-opacity=\"{opacity}\""));
        }
        svg.push_str("/>");
    }
    svg.push_str(match &gradient.kind {
        GradientKind::Linear { .. } => "</linearGradient>",
        GradientKind::Radial { .. } => "</radialGradient>",
    });
    svg
}

/// Resuelve un valor de atributo (literal `#...`, `@color/...`, `@android:color/...`,
/// `@null`, etc.) a un color RGBA. Devuelve `None` si no es un color.
fn resolve_color(value: &str, arsc: &ARSC) -> Option<[u8; 4]> {
    resolve_color_inner(value, arsc, 0)
}

fn resolve_color_inner(value: &str, arsc: &ARSC, depth: u32) -> Option<[u8; 4]> {
    if depth > 4 {
        return None;
    }
    if let Some(color) = parse_color(value) {
        return Some(color);
    }
    let name = value.trim_start_matches('@');
    if name.is_empty() || name == "null" || name == "empty" {
        return Some([0, 0, 0, 0]);
    }
    if let Some(color) = android_system_color(name) {
        return Some(color);
    }
    if name.starts_with("android:") {
        return None;
    }
    let resolved = arsc.get_resource_value_by_name(name)?;
    if resolved == value {
        return None;
    }
    resolve_color_inner(&resolved, arsc, depth + 1)
}

/// Colores comunes del framework Android que no viven en `resources.arsc`.
fn android_system_color(name: &str) -> Option<[u8; 4]> {
    match name {
        "android:color/white" | "color/white" => Some([255, 255, 255, 255]),
        "android:color/black" | "color/black" => Some([0, 0, 0, 255]),
        "android:color/transparent" | "color/transparent" => Some([0, 0, 0, 0]),
        _ => None,
    }
}

/// Resuelve una referencia `@drawable/...` a la ruta del recurso XML (`res/...xml`).
fn resolve_drawable_path(value: &str, arsc: &ARSC) -> Option<String> {
    if value.ends_with(".xml") {
        return Some(value.to_string());
    }
    let name = value.trim_start_matches('@');
    if name.is_empty() || name.starts_with("android:") {
        return None;
    }
    let resolved = arsc.get_resource_value_by_name(name)?;
    if resolved.ends_with(".xml") {
        return Some(resolved);
    }
    None
}

fn attr_color(element: &Element, name: &str, builder: &SvgBuilder) -> Option<[u8; 4]> {
    let value = attr_value(element, name)?;
    resolve_color(&value, builder.arsc)
}

/// Atributos SVG de pintado: color `#rrggbb` + opacidad (alpha del color × extra).
fn svg_paint_attrs(kind: &str, color: [u8; 4], alpha: Option<f32>) -> String {
    let [r, g, b, a] = color;
    let mut opacity = a as f32 / 255.0;
    if let Some(extra) = alpha {
        opacity *= extra;
    }
    let mut attrs = format!(" {kind}=\"#{r:02x}{g:02x}{b:02x}\"");
    if opacity < 1.0 {
        attrs.push_str(&format!(" {kind}-opacity=\"{opacity}\""));
    }
    attrs
}

/// Nombre local de un elemento (ignora un posible prefijo de namespace `aapt:`).
fn local_name(element: &Element) -> &str {
    element
        .name()
        .rsplit(':')
        .next()
        .unwrap_or_else(|| element.name())
}

/// Lee un atributo probando el nombre desnudo y con prefijo `android:`.
fn attr_value(element: &Element, name: &str) -> Option<String> {
    let value = element
        .attr(name)
        .or_else(|| element.attr(&format!("android:{name}")))?;
    if value.is_empty() {
        return None;
    }
    Some(value.to_string())
}

fn attr_float(element: &Element, name: &str) -> Option<f32> {
    let value = attr_value(element, name)?;
    parse_float(&value)
}

fn parse_float(value: &str) -> Option<f32> {
    let value = value.trim();
    let value = value
        .strip_suffix("dp")
        .or_else(|| value.strip_suffix("dip"))
        .or_else(|| value.strip_suffix("px"))
        .or_else(|| value.strip_suffix("sp"))
        .unwrap_or(value);
    value.parse::<f32>().ok()
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn rasterize_svg(svg: &str) -> Option<RgbaImage> {
    let tree = Tree::from_str(svg, &Options::default()).ok()?;
    let mut pixmap = Pixmap::new(RENDER_SIZE, RENDER_SIZE)?;
    resvg::render(&tree, Transform::default(), &mut pixmap.as_mut());
    let mut pixels = pixmap.data().to_vec();
    unpremultiply(&mut pixels);
    Some(RgbaImage {
        width: RENDER_SIZE,
        height: RENDER_SIZE,
        pixels,
    })
}

/// Convierte RGBA premultiplicado (tiny-skia) a alfa directo.
fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = pixel[3] as u32;
        if alpha == 0 {
            pixel[0] = 0;
            pixel[1] = 0;
            pixel[2] = 0;
            continue;
        }
        if alpha == 255 {
            continue;
        }
        for channel in pixel.iter_mut().take(3) {
            let premultiplied = *channel as u32;
            *channel = ((premultiplied * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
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

    #[test]
    fn converts_android_argb_to_rgba() {
        // `parse_color` convierte #AARRGGBB (Android) a RGBA directo.
        assert_eq!(parse_color("#ff1e2a47"), Some([0x1e, 0x2a, 0x47, 0xff]));
        assert_eq!(parse_color("#801e2a47"), Some([0x1e, 0x2a, 0x47, 0x80]));
        assert_eq!(parse_color("#1e2a47"), Some([0x1e, 0x2a, 0x47, 0xff]));
        assert_eq!(parse_color("#8f00"), Some([0xff, 0x00, 0x00, 0x88]));
        assert_eq!(parse_color("#f00"), Some([0xff, 0x00, 0x00, 0xff]));
    }

    #[test]
    fn svg_paint_separates_alpha() {
        assert_eq!(
            svg_paint_attrs("fill", [0x1e, 0x2a, 0x47, 0xff], None),
            " fill=\"#1e2a47\""
        );
        assert_eq!(
            svg_paint_attrs("stroke", [0x1e, 0x2a, 0x47, 0xff], Some(0.5)),
            " stroke=\"#1e2a47\" stroke-opacity=\"0.5\""
        );
    }

    #[test]
    fn converts_linear_gradient_to_svg() {
        let gradient = Gradient {
            kind: GradientKind::Linear {
                x1: 0.0,
                y1: 0.0,
                x2: 108.0,
                y2: 108.0,
            },
            stops: vec![(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])],
            tile_mode: "clamp".to_string(),
        };
        let svg = gradient_svg("g0", &gradient);
        assert!(svg.contains("<linearGradient id=\"g0\""), "{svg}");
        assert!(svg.contains("x1=\"0\""), "{svg}");
        assert!(svg.contains("x2=\"108\""), "{svg}");
        assert!(svg.contains("stop-color=\"#ff0000\""), "{svg}");
        assert!(svg.contains("stop-color=\"#0000ff\""), "{svg}");
    }

    #[test]
    fn converts_radial_gradient_to_svg() {
        let gradient = Gradient {
            kind: GradientKind::Radial {
                cx: 54.0,
                cy: 54.0,
                r: 54.0,
            },
            stops: vec![
                (0.0, [255, 255, 255, 255]),
                (0.5, [0, 128, 255, 255]),
                (1.0, [0, 0, 0, 255]),
            ],
            tile_mode: "clamp".to_string(),
        };
        let svg = gradient_svg("g1", &gradient);
        assert!(svg.contains("<radialGradient id=\"g1\""), "{svg}");
        assert!(svg.contains("cx=\"54\""), "{svg}");
        assert!(svg.contains("cy=\"54\""), "{svg}");
        assert!(svg.contains("r=\"54\""), "{svg}");
        assert_eq!(svg.matches("<stop").count(), 3, "{svg}");
    }

    #[test]
    fn renders_adaptive_icon_with_vector_foreground() {
        let Some(path) = std::env::var_os("APKSTART_TEST_ADAPTIVE_APK").map(PathBuf::from) else {
            return;
        };
        if !path.is_file() {
            return;
        }
        let info = read_apk(&path).expect("el APK debería parsearse");
        let icon = read_icon(&path, &info)
            .expect("el icono debería extraerse")
            .expect("debería renderizar un icono vectorial");
        let image = decode_png_rgba(&icon).expect("PNG RGBA decodificable");
        assert_eq!((image.width, image.height), (512, 512));

        let mut colors = BTreeSet::new();
        for pixel in image.pixels.as_chunks::<4>().0 {
            colors.insert((pixel[0], pixel[1], pixel[2], pixel[3]));
            if colors.len() > 1 {
                break;
            }
        }
        assert!(colors.len() > 1, "el icono no debe ser un lienzo uniforme");

        // Fondo del APK de prueba: #ff1e2a47 (RGB ~ 0x1e, 0x2a, 0x47).
        let background = [0x1e, 0x2a, 0x47];
        let has_background_pixel = image.pixels.as_chunks::<4>().0.iter().any(|pixel| {
            pixel[0].abs_diff(background[0]) <= 16
                && pixel[1].abs_diff(background[1]) <= 16
                && pixel[2].abs_diff(background[2]) <= 16
        });
        assert!(
            has_background_pixel,
            "debería haber píxeles del color de fondo aproximado"
        );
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
