//! Anotar: crear anotaciones PDF (resaltar, formas, notas…) y quitar las elegidas.
//!
//! Todas las medidas son las del visor (ver `elements.rs`). Cada anotación nueva lleva su
//! apariencia, es imprimible, tiene `/NM` y no tiene autor ni fechas.
//!
//! Comprobado con qpdf 12.4.2 y la PDFium incluida:
//! - `--update-from-json` crea objetos (también flujos, con `datafile`) con números nuevos, y al
//!   escribir solo salen los objetos a los que se llega: no hace falta lopdf;
//! - por eso **quitar** es dejar de señalar: lo quitado (con su nota emergente, sus marcas de
//!   estado ocultas y las referencias de la estructura de accesibilidad) se vacía y se borra toda
//!   referencia, esté donde esté. Si no, una nota emergente o un `/IRT` lo mantendrían vivo con su
//!   texto y su autor;
//! - las respuestas a la vista a un comentario quitado son comentarios de otros: se quedan, sin
//!   apuntar a él;
//! - un visor trata las notas como si no se giraran ni ampliaran: se marcan así
//!   (`NoZoom | NoRotate`) y se anclan por su esquina superior izquierda.
//!
//! Lo que se escribe y lo que dicen los comentarios no sale en `Debug`, errores ni registros.

use std::collections::HashMap;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace};
use sp_organize::{Qpdf, path_text};
use sp_pdf::{PdfService, TextChar};

use crate::crop::{to_page, viewer_size};
use crate::deliver::Expected;
use crate::elements::{self, Box2, Element, Rgb};
use crate::inspect::{self, Facts};
use crate::job::Job;
use crate::objects::{Objects, rewrite, unreviewable};
use crate::overlay::{self, Rect, View};
use crate::redact::RedactArea;

/// Anotaciones nuevas de una vez, y las que se quitan.
const MAX_ADD: usize = 500;
const MAX_REMOVE: usize = 2000;
/// Rectángulos de un resaltado (o subrayado, o tachado), y de todos juntos.
const MAX_RECTS: usize = 2000;
const MAX_TOTAL_RECTS: usize = 10_000;
/// Puntos de todos los trazos juntos (cada uno, como en Editar).
const MAX_POINTS: usize = 200_000;
/// Caracteres de una nota.
const MAX_NOTE: usize = 5000;
/// Anotaciones que se listan y caracteres de cada comentario que se enseñan.
const MAX_LISTED: usize = 5000;
const MAX_SHOWN_TEXT: usize = 200;
/// Caracteres de una página que se miran para saber dónde están sus líneas.
const MAX_CHARS: usize = 200_000;
/// Lado del icono de una nota.
const NOTE_SIDE: f32 = 20.0;
const PRINT: i64 = 4;
const NO_ROTATE: i64 = 16;
/// `Print | NoZoom | NoRotate`.
const NOTE_FLAGS: i64 = 4 | 8 | 16;
const LOCKED: i64 = 128;

const REPLIES: &str = "Las respuestas a lo que has quitado se conservan como comentarios sueltos: quítalas también si no quieres compartirlas.";
const UNTAGGED: &str =
    "El PDF tenía etiquetas de accesibilidad: las anotaciones nuevas no quedan etiquetadas.";
/// Cada cuántos objetos se mira si se ha cancelado.
const CHECK_EVERY: usize = 1024;
const UNAPPLIED: &str = "Las marcas de redacción todavía no eliminan nada: lo que tapan sigue en el archivo (se puede copiar y buscar) hasta que apliques la redacción.";
/// El relleno de una marca de redacción y el color de su contorno.
const REDACT_FILL: Rgb = Rgb(0, 0, 0);
const REDACT_EDGE: Rgb = Rgb(204, 26, 26);
const STALE: &str = "No se encuentra una de las anotaciones que querías quitar: puede que el PDF haya cambiado. Vuelve a abrirlo.";

/// Lo que se crea. En JSON: `{ "type": "highlight", "rects": [...], "color": "#rrggbb" }`.
#[derive(Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Mark {
    /// Un rectángulo por trozo de línea.
    Highlight {
        rects: Vec<Box2>,
        color: Rgb,
    },
    Underline {
        rects: Vec<Box2>,
        color: Rgb,
    },
    Strikeout {
        rects: Vec<Box2>,
        color: Rgb,
    },
    /// Subrayado ondulado.
    Squiggly {
        rects: Vec<Box2>,
        color: Rgb,
    },
    /// Marca de redacción (`/Redact`): tapa cada recuadro en negro, pero no elimina nada hasta
    /// que se aplique ([`DocOp::ApplyRedactions`](crate::DocOp::ApplyRedactions)).
    Redact {
        rects: Vec<Box2>,
    },
    /// El borde va centrado en el contorno de `at`.
    Square {
        at: Box2,
        color: Rgb,
        width: f32,
    },
    Circle {
        at: Box2,
        color: Rgb,
        width: f32,
    },
    Line {
        from: [f32; 2],
        to: [f32; 2],
        color: Rgb,
        width: f32,
    },
    /// Con punta en `to`.
    Arrow {
        from: [f32; 2],
        to: [f32; 2],
        color: Rgb,
        width: f32,
    },
    /// Un trazo a mano alzada.
    Ink {
        points: Vec<[f32; 2]>,
        color: Rgb,
        width: f32,
    },
    /// Un icono con su esquina superior izquierda en `at`; el texto se lee al abrirlo.
    Note {
        at: [f32; 2],
        text: String,
        color: Rgb,
    },
}

/// Una anotación nueva en una página (base 1).
#[derive(Clone, PartialEq, Deserialize)]
pub struct Annotation {
    pub page: u32,
    pub mark: Mark,
}

/// A mano: solo la página, nunca el contenido.
impl fmt::Debug for Annotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Annotation")
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

/// Una anotación que ya está en el PDF: su página (base 1), su puesto en `/Annots` y una huella
/// que deja de valer si cambia.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AnnotationRef {
    pub page: u32,
    pub index: u32,
    pub key: String,
}

/// Una anotación que se puede quitar, tal como la cuenta [`list_annotations`].
#[derive(Clone, PartialEq, Serialize)]
pub struct Existing {
    #[serde(flatten)]
    pub id: AnnotationRef,
    /// `highlight`, `underline`, `strikeout`, `squiggly`, `square`, `circle`, `line`, `ink` o `note`.
    pub kind: &'static str,
    /// Dónde se ve.
    pub at: Box2,
    /// El principio del comentario (nunca el autor).
    pub text: String,
    /// Responde a otra.
    pub reply: bool,
    /// Páginas (base 1) en las que está: más de una si varias la comparten.
    pub pages: Vec<u32>,
}

/// A mano: sin el texto.
impl fmt::Debug for Existing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Existing")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

fn missing_page(page: u32, pages: u32) -> SpError {
    refuse(format!("La página {page} no existe: el PDF tiene {pages}."))
}

// --- Comprobar ---------------------------------------------------------------------------------

/// Las formas que se dibujan como en Editar.
fn shape(mark: &Mark) -> Option<Element> {
    Some(match *mark {
        Mark::Square { at, color, width } => Element::Rect {
            at,
            stroke: Some(color),
            fill: None,
            width,
        },
        Mark::Circle { at, color, width } => Element::Ellipse {
            at,
            stroke: Some(color),
            fill: None,
            width,
        },
        Mark::Line {
            from,
            to,
            color,
            width,
        }
        | Mark::Arrow {
            from,
            to,
            color,
            width,
        } => Element::Line {
            from,
            to,
            color,
            width,
            arrow: matches!(mark, Mark::Arrow { .. }),
        },
        Mark::Ink {
            ref points,
            color,
            width,
        } => Element::Ink {
            points: points.clone(),
            color,
            width,
        },
        _ => return None,
    })
}

/// Los rectángulos de un marcado de texto.
fn markup_rects(mark: &Mark) -> Option<(&[Box2], Rgb)> {
    match mark {
        Mark::Highlight { rects, color }
        | Mark::Underline { rects, color }
        | Mark::Strikeout { rects, color }
        | Mark::Squiggly { rects, color } => Some((rects, *color)),
        Mark::Redact { rects } => Some((rects, REDACT_FILL)),
        _ => None,
    }
}

/// Un recuadro de relleno, para comprobar sus medidas con las de Editar.
fn filled(at: Box2, color: Rgb) -> Element {
    Element::Rect {
        at,
        stroke: None,
        fill: Some(color),
        width: 0.0,
    }
}

/// Lo que se puede rechazar sin abrir el PDF.
///
/// # Errors
/// `Unsupported` si no hay nada que hacer o algo está fuera de rango.
pub(crate) fn check(add: &[Annotation], remove: &[AnnotationRef]) -> SpResult<()> {
    if add.is_empty() && remove.is_empty() {
        return Err(refuse("No hay nada que anotar ni que quitar."));
    }
    if add.len() > MAX_ADD || remove.len() > MAX_REMOVE {
        return Err(refuse(format!(
            "Hay demasiadas anotaciones de una vez: el máximo son {MAX_ADD} nuevas y {MAX_REMOVE} que quitar."
        )));
    }
    if add.iter().any(|a| a.page == 0) || remove.iter().any(|r| r.page == 0) {
        return Err(refuse("Las páginas se cuentan desde 1."));
    }
    let (mut rect_count, mut points) = (0_usize, 0_usize);
    for Annotation { mark, .. } in add {
        if let Some((rects, color)) = markup_rects(mark) {
            rect_count += rects.len();
            if rects.is_empty() || rects.len() > MAX_RECTS || rect_count > MAX_TOTAL_RECTS {
                return Err(refuse("Hay un marcado vacío o con demasiadas líneas."));
            }
            for &at in rects {
                elements::check(&filled(at, color))?;
            }
        } else if let Mark::Note { at, text, color } = mark {
            let place = Box2 {
                x: at[0],
                y: at[1],
                w: NOTE_SIDE,
                h: NOTE_SIDE,
            };
            elements::check(&filled(place, *color))?;
            if text.trim().is_empty() || text.chars().count() > MAX_NOTE {
                return Err(refuse(format!(
                    "Cada nota tiene que tener de 1 a {MAX_NOTE} caracteres."
                )));
            }
            if text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            {
                return Err(refuse(
                    "Una nota tiene caracteres que no se pueden escribir.",
                ));
            }
        } else if let Some(element) = shape(mark) {
            elements::check(&element)?;
            if let Element::Ink { points: stroke, .. } = &element {
                points += stroke.len();
                if points > MAX_POINTS {
                    return Err(refuse(format!(
                        "Los trazos tienen demasiados puntos: el máximo son {MAX_POINTS}."
                    )));
                }
            }
        }
    }
    if remove.iter().any(|r| r.key.len() > 32) {
        return Err(refuse(STALE));
    }
    Ok(())
}

// --- Coordenadas -------------------------------------------------------------------------------

/// `[a b c d e f]`: de las coordenadas del visor a las de la página.
pub(crate) fn matrix(view: &View) -> [f64; 6] {
    let [x0, y0, x1, y1] = view.shown;
    match view.turn {
        90 => [0.0, 1.0, 1.0, 0.0, x0, y0],
        180 => [-1.0, 0.0, 0.0, 1.0, x1, y0],
        270 => [0.0, -1.0, -1.0, 0.0, x1, y1],
        _ => [1.0, 0.0, 0.0, -1.0, x0, y1],
    }
}

fn point(view: &View, x: f32, y: f32) -> [f64; 2] {
    let [a, b, c, d, e, f] = matrix(view);
    let (x, y) = (f64::from(x), f64::from(y));
    [a * x + c * y + e, b * x + d * y + f]
}

fn short(v: f64) -> f32 {
    ((v * 100.0).round() / 100.0) as f32
}

/// Un rectángulo de la página como se ve (`x`, `y`, `w`, `h`).
fn seen(view: &View, [a0, b0, a1, b1]: Rect) -> Box2 {
    let [x0, y0, x1, y1] = view.shown;
    let (w, h) = (a1 - a0, b1 - b0);
    let (x, y, w, h) = match view.turn {
        90 => (b0 - y0, a0 - x0, h, w),
        180 => (x1 - a1, b0 - y0, w, h),
        270 => (y1 - b1, x1 - a1, h, w),
        _ => (a0 - x0, y1 - b1, w, h),
    };
    Box2 {
        x: short(x),
        y: short(y),
        w: short(w),
        h: short(h),
    }
}

/// Dónde se ve una anotación: las que no se giran cuelgan de su esquina superior izquierda.
fn seen_annotation(view: &View, rect: Rect, flags: i64) -> Box2 {
    if flags & NO_ROTATE == 0 {
        return seen(view, rect);
    }
    let [a, b, c, d, e, f] = matrix(view);
    // La inversa de una matriz de cuartos de vuelta es su traspuesta.
    let (dx, dy) = (rect[0] - e, rect[3] - f);
    Box2 {
        x: short(a * dx + b * dy),
        y: short(c * dx + d * dy),
        w: short(rect[2] - rect[0]),
        h: short(rect[3] - rect[1]),
    }
}

// --- Leer --------------------------------------------------------------------------------------

/// La clase de una anotación que se puede quitar.
fn removable(subtype: &str) -> Option<&'static str> {
    Some(match subtype {
        "/Highlight" => "highlight",
        "/Underline" => "underline",
        "/StrikeOut" => "strikeout",
        "/Squiggly" => "squiggly",
        "/Redact" => "redact",
        "/Square" => "square",
        "/Circle" => "circle",
        "/Line" => "line",
        "/Ink" => "ink",
        "/Text" => "note",
        _ => return None,
    })
}

fn flags(objects: &Objects, map: &Map<String, Value>) -> i64 {
    map.get("/F")
        .and_then(|v| objects.resolve(v).as_i64())
        .unwrap_or(0)
}

/// La entrada de `/Annots`, si es algo que se puede quitar: su clase y su diccionario.
fn candidate<'a>(
    objects: &'a Objects,
    entry: &'a Value,
) -> Option<(&'static str, &'a Map<String, Value>)> {
    let map = objects.resolve(entry).as_object()?;
    let kind = removable(
        map.get("/Subtype")
            .and_then(|v| objects.resolve(v).as_str())?,
    )?;
    (!objects.is_hidden(map) && flags(objects, map) & LOCKED == 0).then_some((kind, map))
}

fn fingerprint(map: &Map<String, Value>) -> String {
    let mut hasher = DefaultHasher::new();
    // `Map` está ordenado: el mismo diccionario da el mismo texto.
    serde_json::to_string(map)
        .unwrap_or_default()
        .hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn annots<'a>(objects: &'a Objects, page: &'a Value) -> &'a [Value] {
    objects
        .get(page, "/Annots")
        .as_array()
        .map_or(&[], Vec::as_slice)
}

/// Lo que hace falta para consultar un documento.
struct Opened<'a> {
    job: Job<'a>,
    source: PathBuf,
    password: Option<String>,
}

fn open<'a>(
    qpdf: &'a Qpdf,
    path: &Path,
    password: Option<&str>,
    ctx: &'a JobCtx,
) -> SpResult<Opened<'a>> {
    let given = crate::secure::given_password(password)?;
    let source = crate::canonical(path)?;
    let facts = inspect::inspect(qpdf, &source, given, ctx)?;
    Ok(Opened {
        job: Job {
            qpdf,
            ctx,
            work: TempWorkspace::new("sp-docops")?,
            warned: facts.warned,
        },
        source,
        password: facts.opening_password(given).map(str::to_owned),
    })
}

/// Las zonas de las marcas de redacción (`/Redact`) que `path` ya trae y están a la vista: un
/// recuadro por cada trozo de sus `/QuadPoints` (o su `/Rect`), como lo enseña el visor.
///
/// # Errors
/// Los de [`list_annotations`].
pub(crate) fn redact_zones(
    qpdf: &Qpdf,
    path: &Path,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<Vec<RedactArea>> {
    let mut opened = open(qpdf, path, password, ctx)?;
    let source = path_text(&opened.source)?.to_owned();
    let (objects, refs) = overlay::read(&mut opened.job, &source, opened.password.as_deref())?;
    let mut zones = Vec::new();
    for page_number in 1..=u32::try_from(refs.len()).unwrap_or(u32::MAX) {
        ctx.check()?;
        let (_, page) = overlay::page(&objects, &refs, page_number)?;
        let Ok(view) = overlay::view(&objects, page_number, page) else {
            continue;
        };
        for entry in annots(&objects, page) {
            let Some(map) = objects.resolve(entry).as_object() else {
                continue;
            };
            let subtype = map
                .get("/Subtype")
                .and_then(|v| objects.resolve(v).as_str());
            if subtype != Some("/Redact") || objects.is_hidden(map) {
                continue;
            }
            let quads: Vec<f64> = map
                .get("/QuadPoints")
                .and_then(|v| objects.resolve(v).as_array())
                .and_then(|list| {
                    list.iter()
                        .map(|v| objects.resolve(v).as_f64())
                        .collect::<Option<_>>()
                })
                .unwrap_or_default();
            let outer = map
                .get("/Rect")
                .and_then(|r| overlay::rectangle(&objects, r));
            for rect in zone_rects(&quads, outer) {
                let at = seen(&view, rect);
                // Una marca sin tamaño no tapa nada, pero no deja de ser una zona.
                zones.push(RedactArea {
                    page: page_number,
                    at: Box2 {
                        w: at.w.max(1.0),
                        h: at.h.max(1.0),
                        ..at
                    },
                });
            }
        }
    }
    Ok(zones)
}

/// Holgura (puntos) con la que un cuadrilátero cuenta como dentro del `/Rect` de su marca.
const QUAD_SLACK: f64 = 1.0;

/// Las zonas de una marca de redacción: sus cuadriláteros (`/QuadPoints`, ocho números cada uno)
/// y, si no los hay, sobran números o alguno se sale del `/Rect` (la norma manda entonces no
/// hacerles caso), también el `/Rect`: ante la duda se tacha de más, nunca de menos.
fn zone_rects(quads: &[f64], outer: Option<Rect>) -> Vec<Rect> {
    let (whole, rest) = quads.as_chunks::<8>();
    let mut rects: Vec<Rect> = whole
        .iter()
        .map(|q| {
            let xs = [q[0], q[2], q[4], q[6]];
            let ys = [q[1], q[3], q[5], q[7]];
            [
                xs.iter().copied().fold(f64::INFINITY, f64::min),
                ys.iter().copied().fold(f64::INFINITY, f64::min),
                xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ]
        })
        .collect();
    let Some(outer) = outer else {
        return rects;
    };
    let (x0, x1) = (outer[0].min(outer[2]), outer[0].max(outer[2]));
    let (y0, y1) = (outer[1].min(outer[3]), outer[1].max(outer[3]));
    let inside = |r: &Rect| {
        r[0] >= x0 - QUAD_SLACK
            && r[1] >= y0 - QUAD_SLACK
            && r[2] <= x1 + QUAD_SLACK
            && r[3] <= y1 + QUAD_SLACK
    };
    if rects.is_empty() || !rest.is_empty() || !rects.iter().all(inside) {
        rects.push(outer);
    }
    rects
}

/// Las anotaciones de `path` que [`DocOp::Annotate`](crate::DocOp::Annotate) puede quitar: las de
/// las clases que crea, a la vista y sin bloquear.
///
/// # Errors
/// `Password` si falta la contraseña o no vale; `TooLarge`; `InvalidOutput` si no se puede leer su
/// estructura; los de [`Qpdf::run`]. Ningún error lleva comentarios ni rutas.
pub fn list_annotations(
    qpdf: &Qpdf,
    path: &Path,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<Vec<Existing>> {
    let mut opened = open(qpdf, path, password, ctx)?;
    let source = path_text(&opened.source)?.to_owned();
    let (objects, refs) = overlay::read(&mut opened.job, &source, opened.password.as_deref())?;
    let mut found: Vec<Existing> = Vec::new();
    // Objeto → su puesto en `found`.
    let mut listed: HashMap<&str, usize> = HashMap::new();
    for page_number in 1..=u32::try_from(refs.len()).unwrap_or(u32::MAX) {
        ctx.check()?;
        let (_, page) = overlay::page(&objects, &refs, page_number)?;
        // En una página que no se sabe cómo se ve no se puede señalar nada.
        let Ok(view) = overlay::view(&objects, page_number, page) else {
            continue;
        };
        for (index, entry) in (0_u32..).zip(annots(&objects, page)) {
            let Some((kind, map)) = candidate(&objects, entry) else {
                continue;
            };
            // La misma, en otra página: quitarla la quita de todas.
            if let Some(&at) = entry.as_str().and_then(|r| listed.get(r)) {
                if found[at].pages.last() != Some(&page_number) {
                    found[at].pages.push(page_number);
                }
                continue;
            }
            if let Some(reference) = entry.as_str() {
                listed.insert(reference, found.len());
            }
            let Some(rect) = map
                .get("/Rect")
                .and_then(|r| overlay::rectangle(&objects, r))
            else {
                continue;
            };
            if found.len() == MAX_LISTED {
                return Err(SpError::with_user_detail(
                    ErrorCode::TooLarge,
                    "El PDF tiene demasiadas anotaciones.",
                ));
            }
            let text = map
                .get("/Contents")
                .and_then(|v| crate::forms::text(objects.resolve(v)))
                .map(|t| t.replace('\r', "\n").chars().take(MAX_SHOWN_TEXT).collect())
                .unwrap_or_default();
            found.push(Existing {
                id: AnnotationRef {
                    page: page_number,
                    index,
                    key: fingerprint(map),
                },
                kind,
                at: seen_annotation(&view, rect, flags(&objects, map)),
                text,
                reply: map.contains_key("/IRT"),
                pages: vec![page_number],
            });
        }
    }
    Ok(found)
}

fn union(a: Box2, b: Box2) -> Box2 {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Box2 {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// Agrupa los caracteres en líneas, y cada línea en palabras, como se ven. Sin el texto.
fn group(view: &View, chars: &[TextChar]) -> Vec<Vec<Box2>> {
    let (width, height) = viewer_size(view);
    let mut lines: Vec<Vec<Box2>> = Vec::new();
    // El último carácter puesto, y si después ha habido un espacio.
    let mut last: Option<Box2> = None;
    let mut spaced = false;
    for c in chars.iter().take(MAX_CHARS) {
        if c.ch.is_whitespace() || c.ch.is_control() {
            spaced = true;
            continue;
        }
        let Some(bounds) = c.bounds else {
            continue;
        };
        let at = seen(view, bounds.map(f64::from));
        let (cx, cy) = (at.x + at.w / 2.0, at.y + at.h / 2.0);
        let inside = cx >= 0.0 && cy >= 0.0 && f64::from(cx) <= width && f64::from(cy) <= height;
        if !inside || at.w <= 0.0 || at.h <= 0.0 {
            continue;
        }
        let same_line = last.is_some_and(|p| {
            let size = p.h.max(at.h);
            (cy - (p.y + p.h / 2.0)).abs() <= size / 2.0 && at.x >= p.x + p.w - size
        });
        let same_word =
            same_line && !spaced && last.is_some_and(|p| at.x - (p.x + p.w) < p.h.max(at.h) / 4.0);
        if !same_line {
            lines.push(Vec::new());
        }
        if let Some(line) = lines.last_mut() {
            match line.last_mut().filter(|_| same_word) {
                Some(word) => *word = union(*word, at),
                None => line.push(at),
            }
        }
        last = Some(at);
        spaced = false;
    }
    lines
}

/// Cómo se ve cada página de un documento: lo que hace falta para situar su texto. Solo geometría
/// (nada del contenido): se puede guardar y reutilizar mientras el archivo no cambie.
#[derive(Clone)]
pub struct PageViews {
    views: Vec<Result<View, SpError>>,
}

impl PageViews {
    /// Páginas del documento.
    #[must_use]
    pub fn pages(&self) -> u32 {
        u32::try_from(self.views.len()).unwrap_or(u32::MAX)
    }
}

/// Lee una vez cómo se ve cada página de `path`.
///
/// # Errors
/// `Password` si falta la contraseña o no vale; `InvalidOutput` si no se puede leer la
/// estructura; los de [`Qpdf::run`].
pub fn page_views(
    qpdf: &Qpdf,
    path: &Path,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<PageViews> {
    let mut opened = open(qpdf, path, password, ctx)?;
    let source = path_text(&opened.source)?.to_owned();
    let (objects, refs) = overlay::read(&mut opened.job, &source, opened.password.as_deref())?;
    let mut views = Vec::with_capacity(refs.len());
    for (number, _) in (1_u32..).zip(&refs) {
        ctx.check()?;
        let (_, dict) = overlay::page(&objects, &refs, number)?;
        views.push(overlay::view(&objects, number, dict));
    }
    Ok(PageViews { views })
}

/// Dónde está el texto de la página `page` (base 1) de `path`, cuyas vistas son `views` (de
/// [`page_views`]): sus líneas y, en cada una, el recuadro de cada palabra, como las enseña el
/// visor. No devuelve el texto.
///
/// # Errors
/// `Unsupported` si la página no existe o no se sabe cómo se ve; `Password`; los de PDFium.
pub fn page_text_lines(
    pdfium: &PdfService,
    path: &Path,
    password: Option<&str>,
    views: &PageViews,
    page: u32,
    ctx: &JobCtx,
) -> SpResult<Vec<Vec<Box2>>> {
    let given = crate::secure::given_password(password)?;
    let index = usize::try_from(page).ok().and_then(|p| p.checked_sub(1));
    let view = index
        .and_then(|i| views.views.get(i))
        .ok_or_else(|| missing_page(page, views.pages()))?
        .clone()?;
    let source = crate::canonical(path)?;
    ctx.check()?;
    let doc = pdfium.open(&source, given)?;
    Ok(group(&view, &doc.page_chars(index.unwrap_or(0))?))
}

// --- Quitar ------------------------------------------------------------------------------------

/// Lo que se va: objetos, por referencia, y entradas directas de una lista, por puesto.
#[derive(Default)]
struct Removal {
    refs: BTreeSet<String>,
    /// Objeto que tiene la lista (la propia lista o la página) → puestos.
    direct: BTreeMap<String, BTreeSet<usize>>,
}

impl Removal {
    fn gone(&self, value: Option<&Value>) -> bool {
        value
            .and_then(Value::as_str)
            .is_some_and(|r| self.refs.contains(r))
    }

    /// Un diccionario que no puede quedarse aunque no sea un objeto aparte: la nota emergente o la
    /// marca de estado de lo quitado, o la referencia a ello desde la estructura.
    fn doomed(&self, objects: &Objects, map: &Map<String, Value>) -> bool {
        let subtype = map
            .get("/Subtype")
            .and_then(|v| objects.resolve(v).as_str());
        let is_type = |name: &str| map.get("/Type").and_then(Value::as_str) == Some(name);
        (subtype == Some("/Popup") && self.gone(map.get("/Parent")))
            || (subtype.is_some()
                && self.gone(map.get("/IRT"))
                && (objects.is_hidden(map) || map.contains_key("/State")))
            || (is_type("/OBJR") && self.gone(map.get("/Obj")))
    }

    fn popup(&mut self, objects: &Objects, map: &Map<String, Value>) {
        let Some(reference) = map.get("/Popup").and_then(Value::as_str) else {
            return;
        };
        let popup = objects.resolve_ref(reference);
        if popup.get("/Subtype").and_then(Value::as_str) == Some("/Popup") {
            self.refs.insert(reference.to_owned());
        }
    }

    /// Añade lo que cuelga de lo elegido (y lo que cuelga de eso): notas emergentes, marcas de
    /// estado y referencias de la estructura. Un índice de una sola pasada dice qué depende de qué.
    fn close(&mut self, objects: &Objects, ctx: &JobCtx) -> SpResult<()> {
        let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
        for (n, (reference, value)) in objects.all.iter().enumerate() {
            if n % CHECK_EVERY == 0 {
                ctx.check()?;
            }
            let Some(map) = value.as_ref().and_then(Value::as_object) else {
                continue;
            };
            let subtype = map
                .get("/Subtype")
                .and_then(|v| objects.resolve(v).as_str());
            let on = |key: &str| map.get(key).and_then(Value::as_str);
            let parent = match () {
                () if subtype == Some("/Popup") => on("/Parent"),
                () if subtype.is_some()
                    && (objects.is_hidden(map) || map.contains_key("/State")) =>
                {
                    on("/IRT")
                }
                () if map.get("/Type").and_then(Value::as_str) == Some("/OBJR") => on("/Obj"),
                () => None,
            };
            if let Some(parent) = parent {
                dependents.entry(parent).or_default().push(reference);
            }
        }
        let mut pending: Vec<String> = self.refs.iter().cloned().collect();
        while let Some(reference) = pending.pop() {
            if let Some(map) = objects.resolve_ref(&reference).as_object() {
                let before = self.refs.len();
                self.popup(objects, map);
                if self.refs.len() > before
                    && let Some(popup) = map.get("/Popup").and_then(Value::as_str)
                {
                    pending.push(popup.to_owned());
                }
            }
            for &dependent in dependents.get(reference.as_str()).into_iter().flatten() {
                if self.refs.insert(dependent.to_owned()) {
                    pending.push(dependent.to_owned());
                }
            }
        }
        Ok(())
    }

    /// Quita de `value` toda referencia a lo que se va; `true` si cambió algo.
    fn sweep(&self, objects: &Objects, value: &mut Value) -> bool {
        let dead = |item: &Value| {
            self.gone(Some(item))
                || item
                    .as_object()
                    .is_some_and(|map| self.doomed(objects, map))
        };
        let mut changed = false;
        match value {
            Value::Array(items) => {
                let before = items.len();
                items.retain(|item| !dead(item));
                changed |= items.len() != before;
                for item in items {
                    changed |= self.sweep(objects, item);
                }
            }
            Value::Object(map) => {
                let keys: Vec<String> = map
                    .iter()
                    .filter(|(_, v)| dead(v))
                    .map(|(k, _)| k.clone())
                    .collect();
                for key in &keys {
                    map.remove(key);
                    if key == "/IRT" {
                        map.remove("/RT");
                    }
                    changed = true;
                }
                let mut kids_changed = keys.iter().any(|k| k == "/K");
                for (key, item) in map.iter_mut() {
                    let inner = self.sweep(objects, item);
                    changed |= inner;
                    kids_changed |= inner && key == "/K";
                }
                // Un elemento de la estructura que solo describía lo quitado: sin su texto.
                let empty = map
                    .get("/K")
                    .is_none_or(|k| k.as_array().is_some_and(Vec::is_empty));
                if kids_changed && empty && map.contains_key("/S") {
                    for key in ["/Alt", "/ActualText", "/E", "/T"] {
                        map.remove(key);
                    }
                }
            }
            _ => {}
        }
        changed
    }

    /// Los objetos que cambian, con su valor nuevo.
    fn apply(&self, objects: &Objects, ctx: &JobCtx) -> SpResult<BTreeMap<String, Value>> {
        let mut changed = BTreeMap::new();
        if self.refs.is_empty() && self.direct.is_empty() {
            return Ok(changed);
        }
        for (n, (reference, value)) in objects.all.iter().enumerate() {
            if n % CHECK_EVERY == 0 {
                ctx.check()?;
            }
            if self.refs.contains(reference) {
                // Vacío aunque algo se nos escapara señalándolo. Un flujo se queda sin quien lo
                // señale y no se escribe.
                changed.insert(reference.clone(), Value::Null);
                continue;
            }
            let Some(value) = value else { continue };
            let mut new = value.clone();
            let mut differs = false;
            // Primero por puesto: barrer cambia los puestos.
            if let Some(indices) = self.direct.get(reference) {
                let list = match &mut new {
                    Value::Array(list) => Some(list),
                    other => other.get_mut("/Annots").and_then(Value::as_array_mut),
                };
                if let Some(list) = list {
                    let mut at = 0;
                    list.retain(|_| {
                        at += 1;
                        !indices.contains(&(at - 1))
                    });
                    differs = true;
                }
            }
            differs |= self.sweep(objects, &mut new);
            if differs {
                changed.insert(reference.clone(), new);
            }
        }
        Ok(changed)
    }
}

/// Qué hay que quitar.
///
/// # Errors
/// `Unsupported` si alguna referencia ya no corresponde.
fn removal(
    objects: &Objects,
    pages: &[String],
    chosen: &[AnnotationRef],
    ctx: &JobCtx,
) -> SpResult<Removal> {
    let mut out = Removal::default();
    if chosen.is_empty() {
        return Ok(out);
    }
    for wanted in chosen {
        let (object, page) = overlay::page(objects, pages, wanted.page)?;
        let index = usize::try_from(wanted.index).unwrap_or(usize::MAX);
        let entry = annots(objects, page)
            .get(index)
            .ok_or_else(|| refuse(STALE))?;
        let (_, map) = candidate(objects, entry)
            .filter(|(_, map)| fingerprint(map) == wanted.key)
            .ok_or_else(|| refuse(STALE))?;
        match entry.as_str() {
            Some(reference) => {
                out.refs.insert(reference.to_owned());
            }
            None => {
                let raw = objects.resolve_ref(&object).get("/Annots");
                let holder = raw.and_then(Value::as_str).map_or(object, str::to_owned);
                out.direct.entry(holder).or_default().insert(index);
                out.popup(objects, map);
            }
        }
    }
    out.close(objects, ctx)?;
    Ok(out)
}

/// Quedan respuestas a la vista a algo de lo quitado.
fn has_replies(objects: &Objects, removal: &Removal) -> bool {
    !removal.refs.is_empty()
        && objects.all.iter().any(|(reference, value)| {
            !removal.refs.contains(reference)
                && value.as_ref().is_some_and(|v| removal.gone(v.get("/IRT")))
        })
}

// --- Crear -------------------------------------------------------------------------------------

/// Un número de PDF con cuatro decimales como mucho.
fn number(n: f64) -> Value {
    json!((n * 10_000.0).round() / 10_000.0)
}

fn numbers(list: impl IntoIterator<Item = f64>) -> Value {
    Value::Array(list.into_iter().map(number).collect())
}

fn components(Rgb(r, g, b): Rgb) -> [f64; 3] {
    [r, g, b].map(|v| f64::from(v) / 255.0)
}

/// Una anotación lista para escribir: su diccionario (sin `/AP`) y su apariencia.
struct Built {
    dict: Map<String, Value>,
    bbox: Rect,
    content: String,
    resources: Value,
}

fn grown(b: Box2, by: f32) -> Box2 {
    Box2 {
        x: b.x - by,
        y: b.y - by,
        w: b.w + 2.0 * by,
        h: b.h + 2.0 * by,
    }
}

fn around(points: &[[f32; 2]]) -> Box2 {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for &[x, y] in points {
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    Box2 {
        x: b[0],
        y: b[1],
        w: b[2] - b[0],
        h: b[3] - b[1],
    }
}

fn rect_of(view: &View, b: Box2) -> Rect {
    to_page(view, [b.x, b.y, b.w, b.h].map(f64::from))
}

// Escribir en un `String` no falla: de ahí los `let _ = write!`.

/// El icono de una nota, con su esquina inferior izquierda en `(x, y)`.
fn note_icon(color: Rgb, x: f64, y: f64) -> String {
    let [r, g, b] = components(color);
    let mut out = format!(
        "q 1 0 0 1 {x:.4} {y:.4} cm {r:.4} {g:.4} {b:.4} rg 0 0 0 RG 1 w 0.5 0.5 19 19 re B "
    );
    for line in [6, 10, 14] {
        let _ = write!(out, "4 {line} m 16 {line} l ");
    }
    out.push_str("S Q");
    out
}

/// Un marcado de texto: los rectángulos pintados, sus `/QuadPoints` y lo que ocupan.
fn markup(view: &View, mark: &Mark, rects: &[Box2], color: Rgb, out: &mut Built) -> &'static str {
    let [r, g, b] = components(color);
    if matches!(mark, Mark::Highlight { .. }) {
        // Multiplicado: lo de debajo se sigue leyendo.
        out.resources =
            json!({ "/ExtGState": { "/GS0": { "/Type": "/ExtGState", "/BM": "/Multiply" } } });
        out.content.push_str("/GS0 gs ");
    }
    let _ = write!(out.content, "{r:.4} {g:.4} {b:.4} rg ");
    let mut quads = Vec::new();
    let mut all: Option<Box2> = None;
    for &at in rects {
        let Box2 { x, y, w, h } = at;
        let thick = (h * 0.08).max(0.5).min(h);
        if matches!(mark, Mark::Squiggly { .. }) {
            squiggle(&mut out.content, at, [r, g, b]);
        } else {
            let (top, tall) = match mark {
                Mark::Underline { .. } => (y + h - thick, thick),
                Mark::Strikeout { .. } => (y + (h - thick) / 2.0, thick),
                _ => (y, h),
            };
            let _ = write!(out.content, "{x:.4} {top:.4} {w:.4} {tall:.4} re f ");
        }
        // Arriba izquierda, arriba derecha, abajo izquierda, abajo derecha, como se ve.
        for (px, py) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
            quads.extend(point(view, px, py));
        }
        all = Some(all.map_or(at, |a| union(a, at)));
    }
    out.dict.insert("/QuadPoints".to_owned(), numbers(quads));
    if let Some(all) = all {
        out.bbox = rect_of(view, all);
    }
    match mark {
        Mark::Underline { .. } => "/Underline",
        Mark::Strikeout { .. } => "/StrikeOut",
        Mark::Squiggly { .. } => "/Squiggly",
        Mark::Redact { .. } => "/Redact",
        _ => "/Highlight",
    }
}

/// Tramos de una onda, como mucho.
const MAX_WAVES: usize = 2000;

/// Una línea en zigzag al pie de `at`, por dentro, en coordenadas del visor (`y` hacia abajo).
fn squiggle(content: &mut String, at: Box2, [r, g, b]: [f64; 3]) {
    let Box2 { x, y, w, h } = at;
    // Grosor del trazo y alto de la onda: los dos caben en el recuadro.
    let pen = (h * 0.05).max(0.4).min(h);
    let wave = (h * 0.12).max(1.0).min(h - pen).max(0.0);
    // Un tramo por cada alto de onda, sin pasar del tope: si no caben, se ensanchan.
    let wanted = if wave > 0.0 { (w / wave).ceil() } else { 1.0 };
    // El `as` satura: un cociente enorme o no finito queda en el tope.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = (wanted as usize).clamp(1, MAX_WAVES);
    #[allow(clippy::cast_precision_loss)]
    let step = w / count as f32;
    let low = y + h - pen / 2.0;
    let _ = write!(
        content,
        "{r:.4} {g:.4} {b:.4} RG {pen:.4} w 0 J 1 j {x:.4} {low:.4} m "
    );
    for i in 1..=count {
        #[allow(clippy::cast_precision_loss)]
        let at_x = if i == count {
            x + w
        } else {
            x + step * i as f32
        };
        let level = if i % 2 == 1 { low - wave } else { low };
        let _ = write!(content, "{at_x:.4} {level:.4} l ");
    }
    content.push_str("S ");
}

fn build(view: &View, mark: &Mark) -> Built {
    let [a, b, c, d, e, f] = matrix(view);
    let mut out = Built {
        dict: Map::new(),
        bbox: [0.0; 4],
        // Se dibuja en coordenadas del visor.
        content: format!("{a} {b} {c} {d} {e:.4} {f:.4} cm\n"),
        resources: json!({}),
    };
    let mut flag = PRINT;
    let pen = |width: f32| json!({ "/W": number(f64::from(width)) });
    let (subtype, color) = match mark {
        Mark::Highlight { rects, color }
        | Mark::Underline { rects, color }
        | Mark::Strikeout { rects, color }
        | Mark::Squiggly { rects, color } => (markup(view, mark, rects, *color, &mut out), *color),
        Mark::Redact { rects } => {
            // Con qué se rellena al aplicarla.
            out.dict
                .insert("/IC".to_owned(), numbers(components(REDACT_FILL)));
            (
                markup(view, mark, rects, REDACT_FILL, &mut out),
                REDACT_EDGE,
            )
        }
        Mark::Note { at, text, color } => {
            let [x, y] = point(view, at[0], at[1]);
            let side = f64::from(NOTE_SIDE);
            out.bbox = [x, y - side, x + side, y];
            // Las notas no giran: el icono va derecho sobre la página.
            out.content = note_icon(*color, x, y - side);
            flag = NOTE_FLAGS;
            let written = text.replace("\r\n", "\n").replace('\n', "\r");
            out.dict
                .insert("/Contents".to_owned(), json!(format!("u:{written}")));
            out.dict.insert("/Name".to_owned(), json!("/Note"));
            ("/Text", *color)
        }
        Mark::Square { at, color, width } | Mark::Circle { at, color, width } => {
            let half = width / 2.0;
            out.dict.insert("/BS".to_owned(), pen(*width));
            out.dict
                .insert("/RD".to_owned(), numbers([f64::from(half); 4]));
            out.bbox = rect_of(view, grown(*at, half));
            let subtype = if matches!(mark, Mark::Square { .. }) {
                "/Square"
            } else {
                "/Circle"
            };
            (subtype, *color)
        }
        Mark::Line {
            from,
            to,
            color,
            width,
        }
        | Mark::Arrow {
            from,
            to,
            color,
            width,
        } => {
            let mut ends = point(view, from[0], from[1]).to_vec();
            ends.extend(point(view, to[0], to[1]));
            out.dict.insert("/L".to_owned(), numbers(ends));
            out.dict.insert("/BS".to_owned(), pen(*width));
            let mut pad = width / 2.0;
            if matches!(mark, Mark::Arrow { .. }) {
                out.dict
                    .insert("/LE".to_owned(), json!(["/None", "/ClosedArrow"]));
                out.dict
                    .insert("/IC".to_owned(), numbers(components(*color)));
                // Media anchura de la punta, como la dibuja Editar.
                pad = pad.max((4.0 * width).max(8.0) / 2.0);
            }
            out.bbox = rect_of(view, grown(around(&[*from, *to]), pad));
            ("/Line", *color)
        }
        Mark::Ink {
            points,
            color,
            width,
        } => {
            let stroke = points.iter().flat_map(|p| point(view, p[0], p[1]));
            out.dict
                .insert("/InkList".to_owned(), Value::Array(vec![numbers(stroke)]));
            out.dict.insert("/BS".to_owned(), pen(*width));
            out.bbox = rect_of(view, grown(around(points), width / 2.0));
            ("/Ink", *color)
        }
    };
    if let Some(element) = shape(mark) {
        // Solo un texto deja caracteres sin escribir.
        elements::draw(&mut out.content, &element, &mut Vec::new());
    }
    for (key, value) in [
        ("/Type", json!("/Annot")),
        ("/Subtype", json!(subtype)),
        ("/Rect", numbers(out.bbox)),
        ("/C", numbers(components(color))),
        ("/F", json!(flag)),
    ] {
        out.dict.insert(key.to_owned(), value);
    }
    out
}

/// Un `/NM` que no se repite: 128 bits al azar (las claves de `RandomState` salen del sistema).
/// Sin la fecha ni nada del documento.
fn unique_name() -> String {
    let [a, b] = [0_u8, 1].map(|n| RandomState::new().hash_one(n));
    format!("seraphin-{a:016x}{b:016x}")
}

// --- Aplicar -----------------------------------------------------------------------------------

/// La página y su lista de anotaciones tal como quedarán tras quitar.
fn current_list(
    objects: &Objects,
    changed: &BTreeMap<String, Value>,
    object: &str,
) -> (Value, Vec<Value>) {
    let page = changed
        .get(object)
        .unwrap_or_else(|| objects.resolve_ref(object))
        .clone();
    let list = match page.get("/Annots") {
        Some(Value::String(r)) => changed
            .get(r)
            .unwrap_or_else(|| objects.resolve_ref(r))
            .as_array()
            .cloned(),
        Some(other) => other.as_array().cloned(),
        None => None,
    };
    (page, list.unwrap_or_default())
}

/// Añade las anotaciones nuevas a `changed` (y sus apariencias a `streams`, con sus datos en
/// archivos del temporal, que devuelve).
fn create(
    job: &Job<'_>,
    (objects, refs): (&Objects, &[String]),
    add: &[Annotation],
    changed: &mut BTreeMap<String, Value>,
    streams: &mut Map<String, Value>,
) -> SpResult<Vec<PathBuf>> {
    let mut by_page: BTreeMap<u32, Vec<&Mark>> = BTreeMap::new();
    for annotation in add {
        by_page
            .entry(annotation.page)
            .or_default()
            .push(&annotation.mark);
    }
    let mut next = objects.next_id();
    let mut files = Vec::new();
    for (number_of, marks) in by_page {
        job.ctx.check()?;
        let (object, dict) = overlay::page(objects, refs, number_of)?;
        let view = overlay::view(objects, number_of, dict)?;
        let (mut page, mut list) = current_list(objects, changed, &object);
        for mark in marks {
            let built = build(&view, mark);
            let (appearance, annotation) = (next, next + 1);
            next += 2;
            let file = job.work.path().join(format!("apariencia-{appearance}.bin"));
            fs::write(&file, &built.content)?;
            streams.insert(
                format!("obj:{appearance} 0 R"),
                json!({ "stream": {
                    "dict": {
                        "/Type": "/XObject",
                        "/Subtype": "/Form",
                        "/BBox": numbers(built.bbox),
                        "/Resources": built.resources,
                    },
                    "datafile": path_text(&file)?,
                } }),
            );
            files.push(file);
            let mut dict = built.dict;
            dict.insert(
                "/AP".to_owned(),
                json!({ "/N": format!("{appearance} 0 R") }),
            );
            dict.insert("/P".to_owned(), json!(object));
            dict.insert("/NM".to_owned(), json!(format!("u:{}", unique_name())));
            changed.insert(format!("{annotation} 0 R"), Value::Object(dict));
            list.push(json!(format!("{annotation} 0 R")));
        }
        // Directa en la página: una lista aparte podría ser también la de otra.
        page.as_object_mut()
            .ok_or_else(unreviewable)?
            .insert("/Annots".to_owned(), Value::Array(list));
        changed.insert(object, page);
    }
    Ok(files)
}

pub(crate) fn annotate(
    job: &mut Job<'_>,
    input: &str,
    facts: &Facts,
    given: Option<&str>,
    (add, remove): (&[Annotation], &[AnnotationRef]),
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    let asked = add
        .iter()
        .map(|a| a.page)
        .chain(remove.iter().map(|r| r.page));
    if let Some(page) = asked.max().filter(|&p| p > facts.pages) {
        return Err(missing_page(page, facts.pages));
    }
    let (objects, refs) = overlay::read(job, input, password)?;
    let removed = removal(&objects, &refs, remove, job.ctx)?;
    let replies = has_replies(&objects, &removed);
    let mut changed = removed.apply(&objects, job.ctx)?;
    let catalog = objects.get(&objects.trailer, "/Root");
    let tagged = !add.is_empty() && !objects.get(catalog, "/StructTreeRoot").is_null();
    let mut streams = Map::new();
    let files = create(job, (&objects, &refs), add, &mut changed, &mut streams)?;

    // Lo que tiene que quedar en cada página.
    let expected: Vec<usize> = refs
        .iter()
        .map(|object| current_list(&objects, &changed, object).1.len())
        .collect();
    let mut changes: Map<String, Value> = changed
        .into_iter()
        .map(|(reference, value)| (format!("obj:{reference}"), json!({ "value": value })))
        .collect();
    changes.append(&mut streams);
    job.ctx.check()?;
    let result = rewrite(job, input, password, objects.update(changes), &[], out);
    for file in files {
        // Si no se puede borrar, se va con el temporal.
        let _ = fs::remove_file(file);
    }
    result?;

    let (written, pages) = overlay::read(job, path_text(out)?, password)?;
    let found: Vec<usize> = pages
        .iter()
        .map(|object| annots(&written, written.resolve_ref(object)).len())
        .collect();
    if found != expected {
        return Err(SpError::with_detail(
            ErrorCode::InvalidOutput,
            "las anotaciones de la copia no son las esperadas",
        ));
    }

    if add.iter().any(|a| matches!(a.mark, Mark::Redact { .. })) {
        notices.push(UNAPPLIED.to_owned());
    }
    if replies {
        notices.push(REPLIES.to_owned());
    }
    if tagged {
        notices.push(UNTAGGED.to_owned());
    }
    Ok(Expected {
        password: password.map(str::to_owned),
        encrypted: facts.encrypted,
        needs_password: !facts.opens_without_password,
        same_as: Some(facts.protection.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_quads_never_leave_part_of_the_mark_out() {
        let rect = [10.0, 10.0, 200.0, 40.0];
        let quad = [10.0, 10.0, 100.0, 10.0, 10.0, 25.0, 100.0, 25.0];
        // Bien formados y dentro del /Rect: solo ellos.
        assert_eq!(
            zone_rects(&quad, Some(rect)),
            vec![[10.0, 10.0, 100.0, 25.0]]
        );
        // Sobran números: lo que falta lo cubre el /Rect.
        let mut odd = quad.to_vec();
        odd.extend([1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            zone_rects(&odd, Some(rect)),
            vec![[10.0, 10.0, 100.0, 25.0], rect]
        );
        // Un cuadrilátero fuera del /Rect no es lo que se ve: también el /Rect.
        let away = [500.0, 500.0, 600.0, 500.0, 500.0, 520.0, 600.0, 520.0];
        assert_eq!(zone_rects(&away, Some(rect)).last(), Some(&rect));
        // Sin cuadriláteros, el /Rect.
        assert_eq!(zone_rects(&[], Some(rect)), vec![rect]);
        assert!(zone_rects(&[], None).is_empty());
    }

    #[test]
    fn a_squiggle_has_a_bounded_number_of_waves_and_stays_inside_its_box() {
        // Un recuadro casi sin alto y muy ancho: ni cuelga ni escribe medio millón de tramos.
        for h in [1e-6_f32, 0.001, 12.0] {
            let mut content = String::new();
            let at = Box2 {
                x: 600.0,
                y: 100.0,
                w: 600.0,
                h,
            };
            squiggle(&mut content, at, [0.0; 3]);
            let segments = content.matches(" l ").count();
            assert!((1..=MAX_WAVES).contains(&segments), "{h}: {segments}");
            // Termina en el borde derecho y el trazo no baja del pie del recuadro.
            assert!(content.contains("1200.0000"), "{content}");
            let lowest = content
                .split(" l ")
                .filter_map(|part| part.split_whitespace().last()?.parse::<f32>().ok())
                .fold(f32::MIN, f32::max);
            assert!(lowest <= at.y + h, "{h}: {lowest}");
        }
    }
}
