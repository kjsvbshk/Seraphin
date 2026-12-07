//! Elementos que el usuario coloca sobre las páginas (Editar y Firmar).
//!
//! Todas las medidas son las del visor: la página como la enseña (`CropBox ∩ MediaBox` con
//! `/Rotate` aplicado), origen arriba a la izquierda. Son puntos salvo en las páginas con
//! `/UserUnit`, donde el visor no aplica la escala. Van en el PDF de superposición (véase
//! [`crate::overlay`]), debajo de las anotaciones, y en el orden recibido.
//!
//! Lo que se escribe o se dibuja (texto, firmas) no sale en `Debug` ni en los registros.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use lopdf::Dictionary;
use serde::{Deserialize, Serialize};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult};

use crate::deliver::Expected;
use crate::inspect::Facts;
use crate::job::Job;
use crate::overlay::{Overlay, Reference, StampPage, TAGGED, apply_overlay, visible_boxes};
use crate::picture::{self, Picture};
use crate::winansi::{self, Face, Family};

const MAX_ITEMS: usize = 2000;
/// Puntos de un trazo, y de todos juntos.
const MAX_STROKE_POINTS: usize = 20_000;
const MAX_POINTS: usize = 200_000;
const MAX_TEXT_CHARS: usize = 5000;
const MAX_PARAGRAPH_CHARS: usize = 20_000;
const MAX_IMAGES: usize = 50;
/// Píxeles de todas las imágenes usadas, juntas, y bytes que pueden quedar en memoria hasta
/// escribirlas.
const MAX_TOTAL_PIXELS: u64 = 120_000_000;
const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
/// Ninguna coordenada ni medida se aleja más que esto.
const MAX_COORD: f32 = 20_000.0;
/// Grosor y tamaño de letra máximos.
const MAX_WIDTH: f32 = 1000.0;
const MAX_FONT: f32 = 1000.0;
/// Caracteres que no se pueden escribir que se nombran en el error.
const MAX_SHOWN: usize = 20;
/// Línea base de la primera línea e interlineado, en veces el tamaño de letra.
const BASELINE: f32 = 0.93;
const LEADING: f32 = 1.2;
/// El subrayado: cuánto baja de la línea base y su grosor (normal y en negrita), en veces el
/// tamaño de letra.
const UNDERLINE_DROP: f32 = 0.075;
const UNDERLINE: f32 = 0.05;
const UNDERLINE_BOLD: f32 = 0.075;
/// Puntos de control de un cuarto de elipse hecho con una curva de Bézier.
const KAPPA: f32 = 0.552_284_8;

/// Color RGB. En JSON, `"#rrggbb"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Rgb(pub u8, pub u8, pub u8);

impl TryFrom<String> for Rgb {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let bad = "color no válido: se espera #rrggbb";
        let hex = text
            .strip_prefix('#')
            .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or(bad)?;
        let value = u32::from_str_radix(hex, 16).map_err(|_| bad)?;
        let [_, r, g, b] = value.to_be_bytes();
        Ok(Self(r, g, b))
    }
}

/// Un rectángulo: esquina superior izquierda y tamaño.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Algo que se pinta en una página. En JSON: `{ "type": "rect", "at": {…}, … }`.
#[derive(Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Element {
    /// Texto `WinAnsi` con la letra de `style`; las líneas se separan con `\n` y no se parten
    /// solas. La primera línea base queda a `0,93·size` del borde superior de `at` y las
    /// siguientes cada `1,2·size`; `at` no recorta. La línea más larga empieza en `at.x` y las
    /// demás se alinean con ella.
    Text {
        at: Box2,
        text: String,
        size: f32,
        color: Rgb,
        #[serde(flatten)]
        style: TextStyle,
    },
    /// Un párrafo `WinAnsi`: las líneas se parten solas al ancho de `at` (y en cada `\n`) y se
    /// alinean dentro de él. La primera línea base queda a `baseline` puntos del borde superior
    /// (sin él, `0,93·size`) y las siguientes cada `line_height` (sin él, `1,2·size`). Con
    /// `justify`, todas las líneas menos la última de cada tramo llenan el ancho. `at` no recorta:
    /// el párrafo crece hacia abajo lo que haga falta.
    Paragraph {
        at: Box2,
        text: String,
        size: f32,
        color: Rgb,
        #[serde(flatten)]
        style: TextStyle,
        #[serde(default)]
        line_height: Option<f32>,
        #[serde(default)]
        baseline: Option<f32>,
        #[serde(default)]
        justify: bool,
    },
    /// [`Request::images`](crate::Request::images)`[source]`, estirada hasta llenar `at`.
    Image { at: Box2, source: u32 },
    /// `width` es el grosor del borde, centrado en el contorno.
    Rect {
        at: Box2,
        stroke: Option<Rgb>,
        fill: Option<Rgb>,
        width: f32,
    },
    /// La elipse inscrita en `at`.
    Ellipse {
        at: Box2,
        stroke: Option<Rgb>,
        fill: Option<Rgb>,
        width: f32,
    },
    /// Extremos redondos. Con `arrow`, punta en `to`: un triángulo de `max(4·width, 8)` de largo
    /// (sin pasar de la línea) y otro tanto de ancho.
    Line {
        from: [f32; 2],
        to: [f32; 2],
        color: Rgb,
        width: f32,
        arrow: bool,
    },
    /// Trazo a mano alzada, con extremos y uniones redondos.
    Ink {
        points: Vec<[f32; 2]>,
        color: Rgb,
        width: f32,
    },
}

/// A mano: solo la clase, nunca el contenido.
impl fmt::Debug for Element {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text { .. } => "Text { … }",
            Self::Paragraph { .. } => "Paragraph { … }",
            Self::Image { .. } => "Image { … }",
            Self::Rect { .. } => "Rect { … }",
            Self::Ellipse { .. } => "Ellipse { … }",
            Self::Line { .. } => "Line { … }",
            Self::Ink { .. } => "Ink { … }",
        })
    }
}

/// Un elemento en una página (base 1).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Placed {
    pub page: u32,
    pub element: Element,
}

// --- Comprobar ---------------------------------------------------------------------------------

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

fn missing_source() -> SpError {
    refuse("Falta una de las imágenes que hay que colocar.")
}

/// Hacia dónde se pegan las líneas de un texto, respecto a la más larga.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// La letra de un texto. Todo es opcional en JSON: sin nada, Helvetica normal a la izquierda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct TextStyle {
    #[serde(default)]
    pub family: Family,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub align: Align,
}

impl TextStyle {
    pub(crate) fn face(self) -> Face {
        Face {
            family: self.family,
            bold: self.bold,
            italic: self.italic,
        }
    }
}

/// Lo que ya está comprobado y listo antes de abrir el PDF.
pub(crate) struct Prepared {
    /// Operadores de cada página, en coordenadas del visor (origen arriba a la izquierda).
    pages: BTreeMap<u32, String>,
    /// Las imágenes que se usan, cada archivo una vez, con los índices que lo nombran.
    pictures: Vec<(Vec<u32>, Picture)>,
    /// Las fuentes que usan los textos.
    faces: BTreeSet<Face>,
}

/// Comprueba los elementos, escribe sus operadores y carga las imágenes que usan. No abre el PDF.
///
/// # Errors
/// `Unsupported` (con un mensaje en español) si algo está fuera de rango, un texto no se puede
/// escribir, falta una imagen o no vale, o al firmar hay algo que no es una imagen; `Io` si no se
/// encuentra una imagen; `Cancelled`.
pub(crate) fn prepare(
    items: &[Placed],
    only_images: bool,
    images: &[&Path],
    ctx: &JobCtx,
) -> SpResult<Prepared> {
    if items.is_empty() {
        return Err(refuse("No hay nada que poner en el documento."));
    }
    if items.len() > MAX_ITEMS {
        return Err(refuse(format!(
            "Hay demasiados elementos: el máximo son {MAX_ITEMS}."
        )));
    }
    if images.len() > MAX_IMAGES {
        return Err(refuse(format!(
            "Hay demasiadas imágenes distintas: el máximo son {MAX_IMAGES}."
        )));
    }

    let mut pages: BTreeMap<u32, String> = BTreeMap::new();
    let mut sources = BTreeMap::new();
    let mut missing = Vec::new();
    let mut points = 0_usize;
    let mut faces = BTreeSet::new();
    for Placed { page, element } in items {
        ctx.check()?;
        if only_images && !matches!(element, Element::Image { .. }) {
            return Err(refuse("Para firmar solo se pueden colocar imágenes."));
        }
        if *page == 0 {
            return Err(refuse("Las páginas se cuentan desde 1."));
        }
        check(element)?;
        match element {
            Element::Text { style, .. } | Element::Paragraph { style, .. } => {
                faces.insert(style.face());
            }
            Element::Image { source, .. } => {
                let path = usize::try_from(*source)
                    .ok()
                    .and_then(|i| images.get(i))
                    .ok_or_else(missing_source)?;
                sources.insert(*source, *path);
            }
            Element::Ink { points: stroke, .. } => {
                points += stroke.len();
                if points > MAX_POINTS {
                    return Err(refuse(format!(
                        "Los trazos tienen demasiados puntos: el máximo son {MAX_POINTS}."
                    )));
                }
            }
            _ => {}
        }
        draw(pages.entry(*page).or_default(), element, &mut missing);
        // Ya hay de sobra para el aviso.
        if missing.len() > MAX_SHOWN {
            break;
        }
    }
    if !missing.is_empty() {
        let more = if missing.len() > MAX_SHOWN {
            " …"
        } else {
            ""
        };
        missing.truncate(MAX_SHOWN);
        return Err(refuse(format!(
            "Hay caracteres que no se pueden escribir: {}{more}. Usa letras latinas, cifras y signos habituales.",
            winansi::describe(&missing)
        )));
    }

    let pictures = load_pictures(sources, ctx)?;
    Ok(Prepared {
        pages,
        pictures,
        faces,
    })
}

/// Lo que ocupan juntas las imágenes.
#[derive(Default)]
struct Budget {
    pixels: u64,
    bytes: u64,
}

impl Budget {
    fn add(&mut self, pixels: u64, bytes: u64) -> SpResult<()> {
        self.pixels = self.pixels.saturating_add(pixels);
        self.bytes = self.bytes.saturating_add(bytes);
        if self.pixels > MAX_TOTAL_PIXELS {
            return Err(refuse(
                "Las imágenes son demasiado grandes entre todas: el máximo son 120 megapíxeles.",
            ));
        }
        if self.bytes > MAX_TOTAL_BYTES {
            return Err(refuse(
                "Las imágenes pesan demasiado entre todas: el máximo son 200 MB.",
            ));
        }
        Ok(())
    }
}

/// Carga cada archivo de `sources` (índice y ruta) una sola vez. Los topes se miran primero con
/// las cabeceras, antes de decodificar nada, y luego con lo que de verdad queda en memoria.
fn load_pictures(
    sources: BTreeMap<u32, &Path>,
    ctx: &JobCtx,
) -> SpResult<Vec<(Vec<u32>, Picture)>> {
    let mut files: BTreeMap<PathBuf, (picture::Source, Vec<u32>)> = BTreeMap::new();
    let mut declared = Budget::default();
    for (index, path) in sources {
        ctx.check()?;
        let found = picture::inspect(path, "No se encuentra el archivo de una de las imágenes.")?;
        match files.entry(found.path.clone()) {
            Entry::Occupied(mut same) => same.get_mut().1.push(index),
            Entry::Vacant(new) => {
                declared.add(found.pixels, found.bytes)?;
                new.insert((found, vec![index]));
            }
        }
    }
    let mut kept = Budget::default();
    files
        .into_values()
        .map(|(source, indexes)| {
            let loaded = picture::load(&source, ctx)?;
            let pixels = u64::from(loaded.width) * u64::from(loaded.height);
            kept.add(pixels, loaded.retained())?;
            Ok((indexes, loaded))
        })
        .collect()
}

/// Los números y los tamaños de un elemento.
pub(crate) fn check(element: &Element) -> SpResult<()> {
    // `NaN` no está en ningún intervalo.
    let near = |v: f32| (-MAX_COORD..=MAX_COORD).contains(&v);
    let point = |p: &[f32; 2]| near(p[0]) && near(p[1]);
    let area =
        |b: &Box2| near(b.x) && near(b.y) && near(b.w) && near(b.h) && b.w > 0.0 && b.h > 0.0;
    let pen = |w: f32| w > 0.0 && w <= MAX_WIDTH;
    let bad_place = || refuse("Algún elemento tiene una posición o un tamaño que no es válido.");
    let bad_pen = || refuse("El grosor de las líneas va de más de 0 a 1000 puntos.");
    match element {
        Element::Text { at, text, size, .. } => {
            if !area(at) {
                return Err(bad_place());
            }
            if !(1.0..=MAX_FONT).contains(size) {
                return Err(refuse("El tamaño de la letra va de 1 a 1000 puntos."));
            }
            if text.trim().is_empty() || text.chars().count() > MAX_TEXT_CHARS {
                return Err(refuse(format!(
                    "Cada texto tiene que tener de 1 a {MAX_TEXT_CHARS} caracteres."
                )));
            }
        }
        Element::Paragraph {
            at,
            text,
            size,
            line_height,
            baseline,
            ..
        } => {
            if !area(at) {
                return Err(bad_place());
            }
            if !(1.0..=MAX_FONT).contains(size) {
                return Err(refuse("El tamaño de la letra va de 1 a 1000 puntos."));
            }
            if line_height.is_some_and(|v| !(v > 0.0 && v <= MAX_COORD))
                || baseline.is_some_and(|v| !(0.0..=MAX_COORD).contains(&v))
            {
                return Err(bad_place());
            }
            if text.trim().is_empty() || text.chars().count() > MAX_PARAGRAPH_CHARS {
                return Err(refuse(format!(
                    "Cada párrafo tiene que tener de 1 a {MAX_PARAGRAPH_CHARS} caracteres."
                )));
            }
        }
        Element::Image { at, .. } => {
            if !area(at) {
                return Err(bad_place());
            }
        }
        Element::Rect {
            at,
            stroke,
            fill,
            width,
        }
        | Element::Ellipse {
            at,
            stroke,
            fill,
            width,
        } => {
            if !area(at) {
                return Err(bad_place());
            }
            if !(0.0..=MAX_WIDTH).contains(width) || (stroke.is_some() && !pen(*width)) {
                return Err(bad_pen());
            }
            if stroke.is_none() && fill.is_none() {
                return Err(refuse("Hay una forma sin borde ni relleno: no se vería."));
            }
        }
        Element::Line {
            from, to, width, ..
        } => {
            if !point(from) || !point(to) {
                return Err(bad_place());
            }
            if !pen(*width) {
                return Err(bad_pen());
            }
        }
        Element::Ink { points, width, .. } => {
            if points.is_empty() || points.len() > MAX_STROKE_POINTS {
                return Err(refuse(format!(
                    "Cada trazo tiene que tener de 1 a {MAX_STROKE_POINTS} puntos."
                )));
            }
            if !points.iter().all(point) {
                return Err(bad_place());
            }
            if !pen(*width) {
                return Err(bad_pen());
            }
        }
    }
    Ok(())
}

// --- Dibujar -----------------------------------------------------------------------------------
//
// Escribir en un `String` no falla: de ahí los `let _ = write!`.

/// `r g b` seguido del operador de color.
fn set_color(out: &mut String, Rgb(r, g, b): Rgb, operator: &str) {
    let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
    let _ = write!(out, "{r:.4} {g:.4} {b:.4} {operator} ");
}

/// El color, el grosor y los extremos redondos de una línea o un trazo.
fn round_pen(out: &mut String, ink: Rgb, width: f32) {
    set_color(out, ink, "RG");
    let _ = write!(out, "{width:.4} w 1 J 1 j ");
}

/// Prepara los colores de una forma y devuelve el operador que la pinta.
fn paint(out: &mut String, stroke: Option<Rgb>, fill: Option<Rgb>, width: f32) -> &'static str {
    if let Some(fill) = fill {
        set_color(out, fill, "rg");
    }
    if let Some(stroke) = stroke {
        set_color(out, stroke, "RG");
        let _ = write!(out, "{width:.4} w ");
    }
    match (stroke, fill) {
        (Some(_), Some(_)) => "B",
        (Some(_), None) => "S",
        _ => "f",
    }
}

fn ellipse_path(out: &mut String, b: &Box2) {
    let (rx, ry) = (b.w / 2.0, b.h / 2.0);
    let (cx, cy) = (b.x + rx, b.y + ry);
    let (ox, oy) = (rx * KAPPA, ry * KAPPA);
    let _ = write!(out, "{:.4} {cy:.4} m ", cx + rx);
    // Cada cuarto: dos puntos de control y el final.
    for [x1, y1, x2, y2, x, y] in [
        [cx + rx, cy + oy, cx + ox, cy + ry, cx, cy + ry],
        [cx - ox, cy + ry, cx - rx, cy + oy, cx - rx, cy],
        [cx - rx, cy - oy, cx - ox, cy - ry, cx, cy - ry],
        [cx + ox, cy - ry, cx + rx, cy - oy, cx + rx, cy],
    ] {
        let _ = write!(out, "{x1:.4} {y1:.4} {x2:.4} {y2:.4} {x:.4} {y:.4} c ");
    }
    out.push_str("h ");
}

/// Las líneas de un texto. Los caracteres que no se pueden escribir van a `missing`, que no pasa
/// de [`MAX_SHOWN`] + 1.
fn text_lines(
    out: &mut String,
    at: &Box2,
    text: &str,
    size: f32,
    style: TextStyle,
    missing: &mut Vec<char>,
) {
    let face = style.face();
    // Cada línea codificada con su ancho; `None` si está vacía o no se puede escribir.
    let mut lines: Vec<Option<(Vec<u8>, f32)>> = Vec::new();
    for line in text.split('\n') {
        match winansi::encode(line.strip_suffix('\r').unwrap_or(line)) {
            Ok(encoded) if !encoded.is_empty() => {
                let width = winansi::width_in(face, &encoded, size);
                lines.push(Some((encoded, width)));
            }
            Ok(_) => lines.push(None),
            Err(bad) => {
                lines.push(None);
                for c in bad {
                    if missing.len() <= MAX_SHOWN && !missing.contains(&c) {
                        missing.push(c);
                    }
                }
            }
        }
        if missing.len() > MAX_SHOWN {
            break;
        }
    }
    let widest = lines
        .iter()
        .flatten()
        .map(|(_, width)| *width)
        .fold(0.0, f32::max);
    let start = |width: f32| match style.align {
        Align::Left => at.x,
        Align::Center => at.x + (widest - width) / 2.0,
        Align::Right => at.x + widest - width,
    };

    let _ = write!(out, "BT /F{} {size:.4} Tf ", face.index());
    let mut baseline = at.y + BASELINE * size;
    for (encoded, width) in lines
        .iter()
        .map(|line| line.as_ref())
        .map(|line| match line {
            Some((encoded, width)) => (Some(encoded), *width),
            None => (None, 0.0),
        })
    {
        if let Some(encoded) = encoded {
            // Las letras se vuelven a poner derechas: aquí `y` va hacia abajo.
            let _ = write!(
                out,
                "1 0 0 -1 {:.4} {baseline:.4} Tm {} Tj ",
                start(width),
                winansi::hex_string(encoded)
            );
        }
        baseline += LEADING * size;
    }
    out.push_str("ET");

    if style.underline {
        let thickness = size
            * if style.bold {
                UNDERLINE_BOLD
            } else {
                UNDERLINE
            };
        let mut baseline = at.y + BASELINE * size;
        for line in &lines {
            if let Some((_, width)) = line {
                let _ = write!(
                    out,
                    " {:.4} {:.4} {width:.4} {thickness:.4} re f",
                    start(*width),
                    baseline + UNDERLINE_DROP * size
                );
            }
            baseline += LEADING * size;
        }
    }
}

/// Una línea de un párrafo ya partido: sus bytes, su ancho y cuántos espacios lleva.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WrappedLine {
    pub encoded: Vec<u8>,
    pub width: f32,
    /// Es la última de su tramo (antes de un `\n` o del final): no se justifica.
    pub last: bool,
}

/// Parte `text` en líneas que quepan en `width` a `size` puntos con `face`: por palabras, y en
/// cada `\n`. Una palabra más ancha que la caja va sola en su línea (no se corta). Una línea vacía
/// se conserva (ancho 0). Los caracteres que no se pueden escribir van a `missing`.
pub(crate) fn wrap(
    text: &str,
    face: Face,
    size: f32,
    width: f32,
    missing: &mut Vec<char>,
) -> Vec<WrappedLine> {
    let mut lines = Vec::new();
    let space = winansi::width_in(face, b" ", size);
    for stretch in text.split('\n') {
        let stretch = stretch.strip_suffix('\r').unwrap_or(stretch);
        let mut current: Vec<u8> = Vec::new();
        let mut current_width = 0.0_f32;
        for word in stretch.split([' ', '\t']).filter(|w| !w.is_empty()) {
            let encoded = match winansi::encode(word) {
                Ok(encoded) => encoded,
                Err(bad) => {
                    for c in bad {
                        if missing.len() <= MAX_SHOWN && !missing.contains(&c) {
                            missing.push(c);
                        }
                    }
                    continue;
                }
            };
            let word_width = winansi::width_in(face, &encoded, size);
            if !current.is_empty() && current_width + space + word_width > width {
                lines.push(WrappedLine {
                    encoded: std::mem::take(&mut current),
                    width: current_width,
                    last: false,
                });
                current_width = 0.0;
            }
            if !current.is_empty() {
                current.push(b' ');
                current_width += space;
            }
            current.extend_from_slice(&encoded);
            current_width += word_width;
        }
        lines.push(WrappedLine {
            encoded: current,
            width: current_width,
            last: true,
        });
    }
    lines
}

/// Si un párrafo, una vez partido, no cabe en `at`: baja de su borde inferior o tiene una palabra
/// más ancha que la caja.
pub(crate) fn paragraph_overflows(
    at: &Box2,
    text: &str,
    size: f32,
    style: TextStyle,
    (line_height, baseline): (Option<f32>, Option<f32>),
) -> bool {
    /// Holgura, en puntos.
    const SLACK: f32 = 0.5;
    let lines = wrap(text, style.face(), size, at.w, &mut Vec::new());
    let step = line_height.unwrap_or(LEADING * size);
    let last = baseline.unwrap_or(BASELINE * size) + step * lines.len().saturating_sub(1) as f32;
    last > at.h + SLACK || lines.iter().any(|l| l.width > at.w + SLACK)
}

/// Las líneas de un párrafo, partidas al ancho de `at` y alineadas dentro de él.
#[allow(clippy::too_many_arguments)]
fn paragraph_lines(
    out: &mut String,
    at: &Box2,
    text: &str,
    size: f32,
    style: TextStyle,
    (line_height, baseline, justify): (Option<f32>, Option<f32>, bool),
    missing: &mut Vec<char>,
) {
    let face = style.face();
    let lines = wrap(text, face, size, at.w, missing);
    let step = line_height.unwrap_or(LEADING * size);
    let first = at.y + baseline.unwrap_or(BASELINE * size);
    // Lo que se estira cada espacio de una línea justificada.
    let stretch = |line: &WrappedLine| {
        let spaces = line.encoded.iter().filter(|&&b| b == b' ').count();
        if justify && !line.last && spaces > 0 && line.width < at.w {
            (at.w - line.width) / spaces as f32
        } else {
            0.0
        }
    };
    let start = |line: &WrappedLine| {
        if stretch(line) > 0.0 {
            return at.x;
        }
        match style.align {
            Align::Left => at.x,
            Align::Center => at.x + (at.w - line.width) / 2.0,
            Align::Right => at.x + at.w - line.width,
        }
    };

    let _ = write!(out, "BT /F{} {size:.4} Tf ", face.index());
    let mut y = first;
    for line in &lines {
        if !line.encoded.is_empty() {
            // Las letras se vuelven a poner derechas: aquí `y` va hacia abajo.
            let _ = write!(
                out,
                "{:.4} Tw 1 0 0 -1 {:.4} {y:.4} Tm {} Tj ",
                stretch(line),
                start(line),
                winansi::hex_string(&line.encoded)
            );
        }
        y += step;
    }
    out.push_str("ET");

    if style.underline {
        let thickness = size
            * if style.bold {
                UNDERLINE_BOLD
            } else {
                UNDERLINE
            };
        let mut y = first;
        for line in &lines {
            if !line.encoded.is_empty() {
                let spaces = line.encoded.iter().filter(|&&b| b == b' ').count();
                let _ = write!(
                    out,
                    " {:.4} {:.4} {:.4} {thickness:.4} re f",
                    start(line),
                    y + UNDERLINE_DROP * size,
                    line.width + stretch(line) * spaces as f32
                );
            }
            y += step;
        }
    }
}

/// Una línea, con su punta de flecha si la lleva.
fn line_path(
    out: &mut String,
    [x0, y0]: [f32; 2],
    [x1, y1]: [f32; 2],
    ink: Rgb,
    head: Option<f32>,
) {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let length = dx.hypot(dy);
    let Some(head) = head.filter(|_| length > 0.0) else {
        let _ = write!(out, "{x0:.4} {y0:.4} m {x1:.4} {y1:.4} l S");
        return;
    };
    let head = head.min(length);
    let (ux, uy) = (dx / length, dy / length);
    // La línea acaba donde empieza la punta, para que no asome.
    let (bx, by) = (x1 - ux * head, y1 - uy * head);
    let (px, py) = (-uy * head / 2.0, ux * head / 2.0);
    let _ = write!(out, "{x0:.4} {y0:.4} m {bx:.4} {by:.4} l S ");
    set_color(out, ink, "rg");
    let _ = write!(
        out,
        "{x1:.4} {y1:.4} m {:.4} {:.4} l {:.4} {:.4} l f",
        bx + px,
        by + py,
        bx - px,
        by - py
    );
}

/// El recorrido de un trazo, sin los puntos que, escritos, repiten el anterior: PDFium no pinta
/// nada con tres o más iguales seguidos.
fn ink_path(out: &mut String, points: &[[f32; 2]]) {
    let mut previous = String::new();
    let mut written = 0_usize;
    for &[x, y] in points {
        let point = format!("{x:.4} {y:.4}").replace("-0.0000", "0.0000");
        if point == previous {
            continue;
        }
        let operator = if written == 0 { "m" } else { "l" };
        let _ = write!(out, "{point} {operator} ");
        previous = point;
        written += 1;
    }
    // Un solo punto: un segmento sin largo, que con extremos redondos es un punto.
    if written == 1 {
        let _ = write!(out, "{previous} l ");
    }
}

/// Añade a `out` los operadores de un elemento ya comprobado, en coordenadas del visor (`y` hacia
/// abajo).
pub(crate) fn draw(out: &mut String, element: &Element, missing: &mut Vec<char>) {
    out.push_str("q ");
    match element {
        Element::Text {
            at,
            text,
            size,
            color,
            style,
        } => {
            set_color(out, *color, "rg");
            text_lines(out, at, text, *size, *style, missing);
        }
        Element::Paragraph {
            at,
            text,
            size,
            color,
            style,
            line_height,
            baseline,
            justify,
        } => {
            set_color(out, *color, "rg");
            paragraph_lines(
                out,
                at,
                text,
                *size,
                *style,
                (*line_height, *baseline, *justify),
                missing,
            );
        }
        Element::Image { at, source } => {
            let _ = write!(
                out,
                "{:.4} 0 0 {:.4} {:.4} {:.4} cm /Im{source} Do",
                at.w,
                -at.h,
                at.x,
                at.y + at.h
            );
        }
        Element::Rect {
            at,
            stroke,
            fill,
            width,
        } => {
            let operator = paint(out, *stroke, *fill, *width);
            let Box2 { x, y, w, h } = at;
            let _ = write!(out, "{x:.4} {y:.4} {w:.4} {h:.4} re {operator}");
        }
        Element::Ellipse {
            at,
            stroke,
            fill,
            width,
        } => {
            let operator = paint(out, *stroke, *fill, *width);
            ellipse_path(out, at);
            out.push_str(operator);
        }
        Element::Line {
            from,
            to,
            color,
            width,
            arrow,
        } => {
            round_pen(out, *color, *width);
            let head = arrow.then(|| (4.0 * width).max(8.0));
            line_path(out, *from, *to, *color, head);
        }
        Element::Ink {
            points,
            color,
            width,
        } => {
            round_pen(out, *color, *width);
            ink_path(out, points);
            out.push('S');
        }
    }
    out.push_str(" Q\n");
}

// --- Poner -------------------------------------------------------------------------------------

/// Pone los elementos en sus páginas. Conserva la protección de la entrada.
///
/// # Errors
/// `Unsupported` si alguno va a una página que no existe o que no tiene zona visible, o cuyo giro
/// o escala no valen; `InvalidOutput` si no se puede leer la estructura; los de [`apply_overlay`].
pub(crate) fn apply(
    job: &mut Job<'_>,
    input: &str,
    facts: &Facts,
    given: Option<&str>,
    prepared: Prepared,
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    // Las claves van en orden creciente, como las quiere la superposición.
    let targets: Vec<u32> = prepared.pages.keys().copied().collect();
    if let Some(page) = targets.iter().find(|&&page| page > facts.pages) {
        return Err(refuse(format!(
            "La página {page} no existe: el PDF tiene {}.",
            facts.pages
        )));
    }
    let boxes = visible_boxes(job, input, password, &targets, Reference::Viewer)?;

    let mut overlay = Overlay::new();
    if !prepared.faces.is_empty() {
        let mut fonts = Dictionary::new();
        for face in &prepared.faces {
            let font = overlay.doc.add_object(winansi::font_of(*face));
            fonts.set(format!("F{}", face.index()), font);
        }
        overlay.resources.set("Font", fonts);
    }
    let mut xobjects = Dictionary::new();
    for (indexes, loaded) in prepared.pictures {
        job.ctx.check()?;
        let image = picture::add(&mut overlay, loaded);
        for index in indexes {
            xobjects.set(format!("Im{index}"), image.clone());
        }
    }
    if !xobjects.is_empty() {
        overlay.resources.set("XObject", xobjects);
    }
    let stamps: Vec<StampPage> = boxes
        .pages
        .iter()
        .zip(prepared.pages.into_values())
        .map(|(page, drawing)| {
            // De coordenadas del visor a las de la superposición: puntos y `y` hacia arriba.
            let unit = page.unit;
            let mut content =
                format!("{unit} 0 0 {} 0 {:.4} cm\n", -unit, page.height).into_bytes();
            content.extend_from_slice(drawing.as_bytes());
            StampPage {
                target: page.page,
                content,
            }
        })
        .collect();
    job.ctx.check()?;
    apply_overlay(job, input, password, &boxes, overlay, &stamps, out)?;

    if boxes.tagged {
        notices.push(TAGGED.to_owned());
    }
    Ok(Expected {
        password: password.map(str::to_owned),
        encrypted: facts.encrypted,
        needs_password: !facts.opens_without_password,
        same_as: Some(facts.protection.clone()),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn paragraph(text: &str, w: f32, align: Align, justify: bool) -> String {
        let element = Element::Paragraph {
            at: Box2 {
                x: 50.0,
                y: 100.0,
                w,
                h: 10.0,
            },
            text: text.to_owned(),
            size: 10.0,
            color: Rgb(0, 0, 0),
            style: TextStyle {
                align,
                ..TextStyle::default()
            },
            line_height: Some(14.0),
            baseline: Some(8.0),
            justify,
        };
        check(&element).unwrap();
        let mut out = String::new();
        let mut missing = Vec::new();
        draw(&mut out, &element, &mut missing);
        assert!(missing.is_empty());
        out
    }

    #[test]
    fn a_paragraph_breaks_its_lines_at_the_width_of_the_box() {
        let face = Face::default();
        let mut missing = Vec::new();
        // «uno dos» mide 35,58 pt en Helvetica de 10; «uno dos tres», 55,03.
        let lines = wrap("uno dos tres cuatro\ncinco", face, 10.0, 40.0, &mut missing);
        let texts: Vec<(&[u8], bool)> = lines
            .iter()
            .map(|l| (l.encoded.as_slice(), l.last))
            .collect();
        assert_eq!(
            texts,
            [
                (&b"uno dos"[..], false),
                (&b"tres"[..], false),
                (&b"cuatro"[..], true),
                (&b"cinco"[..], true)
            ]
        );
        assert!((lines[0].width - 35.58).abs() < 0.01, "{}", lines[0].width);

        // Cada línea, en su línea base: la primera donde se pide y las demás al paso pedido.
        let out = paragraph("uno dos tres cuatro", 40.0, Align::Left, false);
        assert_eq!(out.matches(" Tj").count(), 3);
        assert!(out.contains("1 0 0 -1 50.0000 108.0000 Tm"), "{out}");
        assert!(out.contains("1 0 0 -1 50.0000 122.0000 Tm"), "{out}");
        assert!(out.contains("1 0 0 -1 50.0000 136.0000 Tm"), "{out}");
    }

    #[test]
    fn a_paragraph_aligns_and_justifies_inside_its_box() {
        // A la derecha: «tres» (16,67 pt) acaba en el borde de la caja.
        let right = paragraph("uno dos tres", 40.0, Align::Right, false);
        assert!(right.contains("1 0 0 -1 54.4200 108.0000 Tm"), "{right}");
        assert!(right.contains("1 0 0 -1 73.3300 122.0000 Tm"), "{right}");
        // Justificado: el espacio de la primera línea se estira hasta llenar; la última, no.
        let full = paragraph("uno dos tres", 40.0, Align::Left, true);
        assert!(
            full.contains("4.4200 Tw 1 0 0 -1 50.0000 108.0000 Tm"),
            "{full}"
        );
        assert!(
            full.contains("0.0000 Tw 1 0 0 -1 50.0000 122.0000 Tm"),
            "{full}"
        );
    }

    #[test]
    fn a_word_wider_than_the_box_goes_alone_and_what_cannot_be_written_is_named() {
        let mut missing = Vec::new();
        let lines = wrap(
            "a larguisimamente b",
            Face::default(),
            10.0,
            20.0,
            &mut missing,
        );
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].encoded, b"larguisimamente");
        assert!(missing.is_empty());
        wrap("hola 😀 mundo", Face::default(), 10.0, 200.0, &mut missing);
        assert_eq!(missing, ['😀']);
    }

    /// La forma en que llegan desde la interfaz.
    #[test]
    fn deserializes_every_element() {
        let json = r##"[
            {"page":1,"element":{"type":"text","at":{"x":1,"y":2,"w":3,"h":4},"text":"a\nb","size":12,"color":"#722f38"}},
            {"page":2,"element":{"type":"image","at":{"x":1,"y":2,"w":3,"h":4},"source":0}},
            {"page":1,"element":{"type":"rect","at":{"x":1,"y":2,"w":3,"h":4},"stroke":"#000000","width":1}},
            {"page":1,"element":{"type":"ellipse","at":{"x":1,"y":2,"w":3,"h":4},"stroke":null,"fill":"#FFFFFF","width":0}},
            {"page":1,"element":{"type":"line","from":[0,0],"to":[1,1.5],"color":"#000000","width":2,"arrow":true}},
            {"page":1,"element":{"type":"ink","points":[[0,0],[1,1]],"color":"#000000","width":2}}
        ]"##;

        let items: Vec<Placed> = serde_json::from_str(json).unwrap();

        assert_eq!(items.len(), 6);
        assert!(matches!(
            &items[0].element,
            Element::Text { text, color: Rgb(0x72, 0x2f, 0x38), .. } if text == "a\nb"
        ));
        assert!(matches!(
            items[2].element,
            Element::Rect {
                fill: None,
                stroke: Some(Rgb(0, 0, 0)),
                ..
            }
        ));
        assert!(matches!(
            items[3].element,
            Element::Ellipse {
                fill: Some(Rgb(255, 255, 255)),
                stroke: None,
                ..
            }
        ));
    }

    fn styled(extra: &str) -> Element {
        let json = format!(
            r##"{{"type":"text","at":{{"x":10,"y":20,"w":100,"h":50}},"text":"ab\nabcd","size":10,"color":"#000000"{extra}}}"##
        );
        serde_json::from_str(&json).unwrap()
    }

    fn drawn(element: &Element) -> String {
        let mut out = String::new();
        let mut missing = Vec::new();
        draw(&mut out, element, &mut missing);
        assert!(missing.is_empty());
        out
    }

    #[test]
    fn text_style_is_optional_and_complete() {
        let Element::Text { style, .. } = styled("") else {
            panic!("no es un texto");
        };
        assert_eq!(style, TextStyle::default());
        let Element::Text { style, .. } = styled(
            r#","family":"serif","bold":true,"italic":true,"underline":true,"align":"center""#,
        ) else {
            panic!("no es un texto");
        };
        assert_eq!(
            style,
            TextStyle {
                family: Family::Serif,
                bold: true,
                italic: true,
                underline: true,
                align: Align::Center,
            }
        );
        assert!(serde_json::from_str::<Element>(
            r##"{"type":"text","at":{"x":1,"y":1,"w":1,"h":1},"text":"a","size":10,"color":"#000000","family":"comic"}"##
        )
        .is_err());
    }

    #[test]
    fn plain_text_is_written_as_before() {
        let out = drawn(&styled(""));
        assert!(out.contains("BT /F0 10.0000 Tf "), "{out}");
        assert!(
            out.contains("1 0 0 -1 10.0000 29.3000 Tm <6162> Tj"),
            "{out}"
        );
        assert!(
            out.contains("1 0 0 -1 10.0000 41.3000 Tm <61626364> Tj"),
            "{out}"
        );
        assert!(!out.contains(" re "), "{out}");
    }

    #[test]
    fn styled_text_uses_its_face_and_aligns_to_the_widest_line() {
        let face = Face {
            family: Family::Serif,
            bold: true,
            italic: false,
        };
        let short = winansi::width_in(face, b"ab", 10.0);
        let long = winansi::width_in(face, b"abcd", 10.0);
        assert!(long > short && short > 0.0);

        let right = drawn(&styled(r#","family":"serif","bold":true,"align":"right""#));
        assert!(
            right.contains(&format!("BT /F{} 10.0000 Tf ", face.index())),
            "{right}"
        );
        assert!(
            right.contains(&format!(
                "1 0 0 -1 {:.4} 29.3000 Tm <6162> Tj",
                10.0 + long - short
            )),
            "{right}"
        );
        assert!(
            right.contains("1 0 0 -1 10.0000 41.3000 Tm <61626364> Tj"),
            "{right}"
        );

        let center = drawn(&styled(r#","family":"serif","bold":true,"align":"center""#));
        assert!(
            center.contains(&format!(
                "1 0 0 -1 {:.4} 29.3000 Tm <6162> Tj",
                10.0 + (long - short) / 2.0
            )),
            "{center}"
        );
    }

    #[test]
    fn mono_is_fixed_width_and_faces_do_not_collide() {
        let mono = Face {
            family: Family::Mono,
            bold: false,
            italic: true,
        };
        assert!((winansi::width_in(mono, b"il W", 10.0) - 24.0).abs() < 0.001);
        let mut seen = std::collections::BTreeSet::new();
        for family in [Family::Sans, Family::Serif, Family::Mono] {
            for bold in [false, true] {
                for italic in [false, true] {
                    assert!(
                        seen.insert(
                            Face {
                                family,
                                bold,
                                italic
                            }
                            .index()
                        )
                    );
                }
            }
        }
        assert_eq!(Face::default().index(), 0);
    }

    #[test]
    fn underline_draws_a_rule_under_each_line() {
        let out = drawn(&styled(r#","underline":true"#));
        assert_eq!(out.matches(" re f").count(), 2, "{out}");
        let width = winansi::width_in(Face::default(), b"ab", 10.0);
        // Bajo la línea base (29,3), con el grosor de la letra.
        assert!(
            out.contains(&format!("10.0000 30.0500 {width:.4} 0.5000 re f")),
            "{out}"
        );
    }

    #[test]
    fn prepare_declares_only_the_faces_used() {
        let ctx = JobCtx::for_test(sp_core::CancelToken::new());
        let items = vec![
            Placed {
                page: 1,
                element: styled(""),
            },
            Placed {
                page: 2,
                element: styled(r#","family":"mono","bold":true"#),
            },
            Placed {
                page: 2,
                element: styled(""),
            },
        ];
        let prepared = prepare(&items, false, &[], &ctx).unwrap();
        let faces: Vec<u8> = prepared.faces.iter().map(|f| f.index()).collect();
        assert_eq!(
            faces,
            [
                0,
                Face {
                    family: Family::Mono,
                    bold: true,
                    italic: false
                }
                .index()
            ]
        );
    }

    #[test]
    fn rejects_bad_colors() {
        for bad in [
            "", "#", "#12345", "#1234567", "123456", "#12345g", "#+12345", "red",
        ] {
            assert!(Rgb::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }

    #[test]
    fn stops_collecting_unwritable_characters() {
        let many: String = (0x4E00..0x4E00 + 500).filter_map(char::from_u32).collect();
        let element = Element::Text {
            at: Box2 {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            text: format!("{many}\n{many}"),
            size: 12.0,
            style: TextStyle::default(),
            color: Rgb(0, 0, 0),
        };
        let mut missing = Vec::new();

        draw(&mut String::new(), &element, &mut missing);

        assert_eq!(missing.len(), MAX_SHOWN + 1);
    }

    #[test]
    fn limits_all_images_together() {
        let mut budget = Budget::default();
        budget.add(MAX_TOTAL_PIXELS, MAX_TOTAL_BYTES).unwrap();

        for (pixels, bytes) in [(1, 0), (0, 1), (u64::MAX, u64::MAX)] {
            let mut budget = Budget::default();
            budget.add(MAX_TOTAL_PIXELS, MAX_TOTAL_BYTES).unwrap();
            assert!(budget.add(pixels, bytes).is_err(), "{pixels} {bytes}");
        }
    }
}
