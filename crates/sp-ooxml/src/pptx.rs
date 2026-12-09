//! PDF → PowerPoint: modelo de diapositiva (una por página) y escritor pptx propio sobre `zip`
//! con plantillas XML mínimas (`pptx_templates/`).
//!
//! Capas de cada diapositiva, de atrás adelante:
//! 1. Cuadros de texto **ocultos**: texto que en el PDF queda tapado (p. ej. por una imagen
//!    pintada encima). Se conserva, editable, pero detrás de todo, como en el original.
//! 2. Rectángulos rellenos como formas (`p:sp`, relleno sólido) e imágenes (`p:pic`, incluidas
//!    las que vienen de patrones de mosaico), intercalados en su orden de pintado.
//! 3. Entre ellos, el fondo: render **transparente** de la página sin texto, sin imágenes y sin
//!    rectángulos rellenos (solo los gráficos vectoriales sobrantes, p. ej. pestañas redondeadas
//!    pintadas sobre una banda), a pantalla completa. Va justo antes de la primera forma que se
//!    pinta encima de uno de esos gráficos (si ninguna, encima de todas). Un rectángulo que por
//!    eso quedaría sobre el fondo teniendo un gráfico encima pasa al propio fondo (ver
//!    [`background_layout`]). Si no queda nada no se incluye.
//! 4. Un cuadro de texto por bloque visible (`wrap="square"`, sin autoajuste, márgenes 0), con un
//!    párrafo por línea. La caja se coloca desde la línea base y el tamaño de letra, no desde las
//!    cajas de los glifos; cada línea lleva su propio paso, su espaciado entre letras y, a la
//!    izquierda, su propia sangría.
//!
//! Modelo de línea (calibrado en PowerPoint, que es el destino, y comprobado en LibreOffice): con
//! interlineado sencillo una línea de tamaño `s` mide 1,2·s; su línea base queda a `a`·s del
//! borde superior (`a` según la fuente, ver [`ascent_em`]) y deja (1,2 − `a`)·s por debajo.
//! `spcBef` suma tal cual a ese paso y un `spcPct` menor que 100 % lo reduce a `pct`·1,2·s.
//!
//! Un bloque es visible si quitar el texto de la página cambia algún píxel dentro de su caja
//! (render a 1 px/pt con y sin texto).

use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use image::ImageEncoder;
use image::codecs::png::PngEncoder;
use sp_core::{ErrorCode, SpError, SpResult};
use sp_pdf::{
    BackgroundRemove, ImageObj, MAX_RENDER_PIXELS, PageContent, PathKind, PathObj, PdfDoc, Rect,
    Rgba,
};
use sp_reflow::{Align, Block, Line, Span, blocks, lines, words};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::units::font_family;

/// EMU por punto.
const EMU_PER_PT: f64 = 12_700.0;
/// Límites de `sldSz` de PowerPoint (EMU): 1 pulgada … 56 pulgadas.
const MIN_SLIDE_EMU: i64 = 914_400;
const MAX_SLIDE_EMU: i64 = 51_206_400;
/// Píxeles por punto del fondo.
const BACKGROUND_SCALE: f32 = 2.0;
/// Un fondo transparente cuyo alfa no pasa de esto en ningún píxel no se incluye.
const BLANK_ALPHA: u8 = 4;
/// Diferencia de canal (0–255) a partir de la cual un píxel cambia al quitar el texto…
const VISIBLE_DIFF: u8 = 24;
/// …y píxeles cambiados que hacen visible un bloque.
const VISIBLE_MIN_PX: usize = 3;
/// Un rectángulo que cubre al menos esta fracción de la página es su fondo.
const FULL_PAGE_SHARE: f32 = 0.9;
/// Rectángulos rellenos por página que se escriben como formas; con más (dibujos, tramas, mapas
/// de calor) van todos en el render del fondo: una forma por cada uno haría la presentación
/// inmanejable y el reparto entre capas, demasiado lento.
const MAX_SHAPE_RECTS: usize = 2_000;
/// Alto de una línea con interlineado sencillo (em).
const SINGLE_LINE_EM: f32 = 1.2;
/// Diferencia (em) por debajo de la cual un paso de línea es el sencillo.
const PITCH_TOL_EM: f32 = 0.02;
/// Un hueco entre palabras que supera en esto (em) al habitual de su línea (p. ej. un espacio
/// doble) se reproduce con espaciado en su espacio.
const MIN_EXTRA_SPACE_EM: f32 = 0.2;
/// Espaciado entre letras mínimo (pt en la diapositiva) que se escribe.
const MIN_TRACKING_PT: f64 = 0.3;
/// Sangría (pt) a partir de la cual una línea alineada a la izquierda lleva su propio `marL`.
const MIN_INDENT_PT: f32 = 0.5;
/// Centros de línea que distan como mucho esto (pt) son el mismo: el bloque está centrado.
const SAME_CENTRE_PT: f32 = 1.0;
/// Topes de `spc` y de `spcBef` en DrawingML (centésimas de punto).
const MAX_SPC: f64 = 400_000.0;
const MAX_SPC_BEF: f64 = 158_400.0;
/// Descendente supuesto (em) bajo la última línea base.
const DESCENT_EM: f32 = 0.25;
/// Holgura de ancho de los cuadros de texto (las fuentes sustitutas pueden ser algo más anchas):
/// esta fracción del ancho, con un mínimo en pt.
const WIDTH_SLACK: f32 = 0.04;
const WIDTH_SLACK_MIN_PT: f32 = 2.0;
/// Tamaños de letra admitidos por DrawingML (centésimas de punto).
const MIN_SZ: i64 = 100;
const MAX_SZ: i64 = 400_000;

/// Una diapositiva: una página del PDF.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SlideModel {
    pub width_pt: f32,
    pub height_pt: f32,
    /// PNG a pantalla completa con los gráficos que no son texto, imagen ni rectángulo; vacío si
    /// la página no tiene nada más.
    pub background_png: Vec<u8>,
    /// El fondo se escribe antes de la primera forma con `z` ≥ este valor; `None`, encima de
    /// todos los rectángulos e imágenes.
    pub background_z: Option<usize>,
    /// Rectángulos rellenos ([`PathKind::FilledRect`]), en orden de pintado.
    pub rects: Vec<PathObj>,
    pub pictures: Vec<ImageObj>,
    /// Bloques de texto visibles (encima de todo).
    pub text_boxes: Vec<Block>,
    /// Bloques de texto tapados en el PDF (detrás de todo).
    pub hidden_text_boxes: Vec<Block>,
}

/// Modelo de la diapositiva `index` a partir de su contenido ya extraído (`page`, de
/// [`PdfDoc::extract_page`]; se consume para no copiar sus imágenes); renderiza el fondo con
/// [`PdfDoc::render_background_transparent`].
///
/// # Errors
/// Los de [`PdfDoc::render_background`]; `EngineFailed` si no se puede codificar el PNG.
pub fn slide_model(doc: &PdfDoc<'_>, index: usize, page: PageContent) -> SpResult<SlideModel> {
    // Con demasiados rectángulos no se quita ninguno del render (ni hay que buscarlos en él).
    let as_shapes = !too_many_rects(&page.paths);
    let remove = BackgroundRemove {
        text: true,
        images: true,
        filled_rects: as_shapes,
    };
    // Rectángulos que tapan un gráfico pintado antes: se quedan en el fondo (con él, en su orden).
    let (in_bg, background_z) = background_layout(&page.paths, &page.images);
    let keep: Vec<Rect> = page
        .paths
        .iter()
        .zip(&in_bg)
        .filter(|(_, bg)| as_shapes && **bg)
        .map(|(p, _)| p.bbox)
        .collect();
    let bg = doc.render_background_transparent(
        index,
        background_width(page.width, page.height),
        remove,
        &keep,
    )?;
    let background_png = if is_blank(&bg) {
        Vec::new()
    } else {
        encode_png(&bg)?
    };
    let all = blocks(lines(words(&page.glyphs)));
    let (text_boxes, hidden_text_boxes) = if needs_visibility_check(&page, &all) {
        split_visible(doc, index, &page, all)?
    } else {
        (all, Vec::new())
    };
    let PageContent {
        width,
        height,
        images,
        paths,
        ..
    } = page;
    let rects = paths
        .into_iter()
        .zip(in_bg)
        .filter(|(p, kept)| !in_background(p, *kept) && p.fill.is_some())
        .map(|(p, _)| p)
        .collect();
    Ok(SlideModel {
        width_pt: width,
        height_pt: height,
        background_png,
        background_z,
        rects,
        pictures: images,
        text_boxes,
        hidden_text_boxes,
    })
}

/// `true` si el camino va en el render del fondo y no como forma: los gráficos que no son
/// rectángulos rellenos y los rectángulos marcados (`kept`) para quedarse en él.
fn in_background(p: &PathObj, kept: bool) -> bool {
    kept || p.kind != PathKind::FilledRect
}

/// Reparto entre fondo y formas: qué rectángulos se quedan en el fondo y antes de qué `z` va.
///
/// El fondo es una sola capa con dos cotas: tiene que ir encima de las formas que quedan bajo un
/// gráfico suyo posterior y debajo de las que se pintan sobre uno anterior. Se parte de
/// [`rects_in_background`] y de la segunda cota ([`background_position`]); mientras un rectángulo
/// que iría sobre el fondo tenga un gráfico del fondo encima, pasa al fondo. No pasa si con ello
/// lo escondería una imagen que se queda encima (ni los que se pintan sobre él): ahí, y cuando el
/// conflicto es con una imagen, manda no tapar lo pintado después.
///
/// Con más de [`MAX_SHAPE_RECTS`] rectángulos, todos van al fondo.
fn background_layout(paths: &[PathObj], images: &[ImageObj]) -> (Vec<bool>, Option<usize>) {
    if too_many_rects(paths) {
        let in_bg: Vec<bool> = paths
            .iter()
            .map(|p| p.kind == PathKind::FilledRect)
            .collect();
        let z = background_position(paths, &in_bg, images);
        return (in_bg, z);
    }
    let mut in_bg = rects_in_background(paths);
    loop {
        let Some(upper) = background_position(paths, &in_bg, images) else {
            return (in_bg, None);
        };
        // Rectángulos que se escribirían encima del fondo.
        let above = |i: usize| !in_background(&paths[i], in_bg[i]) && paths[i].z >= upper;
        let mut stuck = vec![false; paths.len()];
        for (i, p) in paths.iter().enumerate() {
            stuck[i] = above(i)
                && (images
                    .iter()
                    .any(|m| m.z >= upper && m.z < p.z && m.bbox.intersects(&p.bbox))
                    || paths[..i]
                        .iter()
                        .zip(&stuck)
                        .any(|(q, &s)| s && q.bbox.intersects(&p.bbox)));
        }
        let conflicting: Vec<usize> = (0..paths.len())
            .filter(|&i| {
                let p = &paths[i];
                above(i)
                    && !stuck[i]
                    && paths.iter().zip(&in_bg).any(|(v, &kept)| {
                        in_background(v, kept) && v.z > p.z && v.bbox.intersects(&p.bbox)
                    })
            })
            .collect();
        if conflicting.is_empty() {
            return (in_bg, Some(upper));
        }
        for i in conflicting {
            in_bg[i] = true;
        }
    }
}

fn too_many_rects(paths: &[PathObj]) -> bool {
    paths
        .iter()
        .filter(|p| p.kind == PathKind::FilledRect)
        .nth(MAX_SHAPE_RECTS)
        .is_some()
}

/// Para cada camino (en orden de pintado), `true` si es un rectángulo relleno que debe quedarse
/// en el fondo: tapa un gráfico vectorial (`Line`/`Other`) pintado antes que él, o tapa otro
/// rectángulo que ya se queda en el fondo. Los rectángulos que se pintan debajo de todo lo que
/// los toca pueden ir como formas, porque el fondo va encima de ellas.
fn rects_in_background(paths: &[PathObj]) -> Vec<bool> {
    let mut out = vec![false; paths.len()];
    for (i, p) in paths.iter().enumerate() {
        if p.kind != PathKind::FilledRect {
            continue;
        }
        out[i] = paths[..i]
            .iter()
            .zip(&out)
            .any(|(q, &kept)| q.bbox.intersects(&p.bbox) && in_background(q, kept));
    }
    out
}

/// `z` antes de la que va el fondo vectorial: la de la primera forma (imagen, o rectángulo que
/// no se queda en el fondo) pintada sobre un gráfico del fondo que toca; así el fondo nunca tapa
/// algo pintado después de él. `None` si ninguna: el fondo va encima de todas las formas.
fn background_position(paths: &[PathObj], in_bg: &[bool], images: &[ImageObj]) -> Option<usize> {
    let tagged = || paths.iter().zip(in_bg.iter().copied());
    let shapes = images.iter().map(|i| (i.z, i.bbox)).chain(
        tagged()
            .filter(|&(p, kept)| !in_background(p, kept))
            .map(|(p, _)| (p.z, p.bbox)),
    );
    shapes
        .filter(|(z, bbox)| {
            tagged().any(|(v, kept)| in_background(v, kept) && v.z < *z && v.bbox.intersects(bbox))
        })
        .map(|(z, _)| z)
        .min()
}

/// Forma de una diapositiva que se ordena por su posición de pintado.
enum Shape<'a> {
    Rect(&'a PathObj),
    Picture(&'a ImageObj),
}

/// `true` si algún bloque puede estar tapado: una imagen o un camino (salvo los rectángulos que
/// cubren casi toda la página, que van debajo del texto) se cruza con su caja.
fn needs_visibility_check(page: &PageContent, blocks: &[Block]) -> bool {
    let page_area = (page.width * page.height).max(1.0);
    let full_page = |p: &PathObj| {
        p.kind == PathKind::FilledRect
            && p.bbox.width() * p.bbox.height() >= FULL_PAGE_SHARE * page_area
    };
    let occluders: Vec<Rect> = page
        .images
        .iter()
        .map(|i| i.bbox)
        .chain(page.paths.iter().filter(|p| !full_page(p)).map(|p| p.bbox))
        .collect();
    blocks
        .iter()
        .any(|b| occluders.iter().any(|o| o.intersects(&b.bbox)))
}

/// Separa los bloques visibles de los tapados comparando la página con y sin texto.
fn split_visible(
    doc: &PdfDoc<'_>,
    index: usize,
    page: &PageContent,
    all: Vec<Block>,
) -> SpResult<(Vec<Block>, Vec<Block>)> {
    let width = background_width(page.width, page.height) / 2;
    let full = doc.render_background(index, width.max(1), BackgroundRemove::default())?;
    let no_text = doc.render_background(
        index,
        width.max(1),
        BackgroundRemove {
            text: true,
            ..BackgroundRemove::default()
        },
    )?;
    let scale = full.width() as f32 / page.width.max(1.0);
    Ok(all
        .into_iter()
        .partition(|b| changed_pixels(&full, &no_text, b.bbox, scale) >= VISIBLE_MIN_PX))
}

/// Píxeles de `rect` (pt) que difieren de forma apreciable entre `a` y `b`.
fn changed_pixels(a: &image::RgbaImage, b: &image::RgbaImage, rect: Rect, scale: f32) -> usize {
    let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
    let px = |v: f32, max: u32| ((v * scale).max(0.0) as u32).min(max);
    let (x0, x1) = (px(rect.x0, w), px(rect.x1.ceil(), w));
    let (y0, y1) = (px(rect.y0, h), px(rect.y1.ceil(), h));
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
            p.iter()
                .zip(q.iter())
                .any(|(u, v)| u.abs_diff(*v) > VISIBLE_DIFF)
        })
        .count()
}

/// Ancho del fondo en píxeles: 2 px por punto, sin pasar del tope de píxeles del render.
fn background_width(w_pt: f32, h_pt: f32) -> u32 {
    let w = f64::from(w_pt.max(1.0)) * f64::from(BACKGROUND_SCALE);
    let h = f64::from(h_pt.max(1.0)) * f64::from(BACKGROUND_SCALE);
    let max = MAX_RENDER_PIXELS as f64;
    let scale = if w * h > max {
        (max / (w * h)).sqrt()
    } else {
        1.0
    };
    (w * scale).floor().max(1.0) as u32
}

/// `true` si el render transparente no tiene ningún píxel visible.
fn is_blank(img: &image::RgbaImage) -> bool {
    img.pixels().all(|p| p.0[3] <= BLANK_ALPHA)
}

fn encode_png(img: &image::RgbaImage) -> SpResult<Vec<u8>> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, format!("png: {e}")))?;
    Ok(out)
}

pub(crate) fn zip_err(e: zip::result::ZipError) -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, format!("pptx: {e}"))
}

fn emu(pt: f32) -> i64 {
    (f64::from(pt) * EMU_PER_PT).round() as i64
}

/// Encaje de una página en la diapositiva: escala uniforme `s` y desplazamiento (EMU) que la
/// centra. Para una página del tamaño de la diapositiva, `s = 1` y sin desplazamiento.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fit {
    s: f64,
    ox: f64,
    oy: f64,
}

impl Fit {
    fn new((cx, cy): (i64, i64), w_pt: f32, h_pt: f32) -> Self {
        let w = f64::from(w_pt.max(1.0)) * EMU_PER_PT;
        let h = f64::from(h_pt.max(1.0)) * EMU_PER_PT;
        let (cx, cy) = (cx as f64, cy as f64);
        let s = (cx / w).min(cy / h);
        Self {
            s,
            ox: (cx - w * s) / 2.0,
            oy: (cy - h * s) / 2.0,
        }
    }

    /// Longitud en pt → EMU escalados.
    fn len(&self, pt: f32) -> i64 {
        (f64::from(pt) * EMU_PER_PT * self.s).round() as i64
    }

    /// Caja en pt → (x, y, cx, cy) en EMU de la diapositiva.
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> (i64, i64, i64, i64) {
        (
            (self.ox + f64::from(x) * EMU_PER_PT * self.s).round() as i64,
            (self.oy + f64::from(y) * EMU_PER_PT * self.s).round() as i64,
            self.len(w),
            self.len(h),
        )
    }

    /// Puntos tipográficos escalados (tamaños de letra, interlineado).
    fn pt(&self, pt: f32) -> f64 {
        f64::from(pt) * self.s
    }
}

/// Escribe la presentación en `out` (ruta de trabajo; quien llama la copia al destino con
/// `create_output`). El tamaño de diapositiva es el de la primera página, en EMU (`pt × 12 700`).
///
/// # Errors
/// `Unsupported` si no hay diapositivas; `Io`/`EngineFailed` si falla la escritura.
pub fn write_pptx(slides: &[SlideModel], out: &Path) -> SpResult<()> {
    let first = slides
        .first()
        .ok_or_else(|| SpError::with_detail(ErrorCode::Unsupported, "sin diapositivas"))?;
    let mut w = PptxWriter::create(out, first.width_pt, first.height_pt)?;
    for s in slides {
        w.add_slide(s)?;
    }
    w.finish()
}

/// Escritor incremental: cada diapositiva se escribe al añadirla (sus imágenes no se guardan en
/// memoria hasta el final).
pub struct PptxWriter {
    zip: ZipWriter<BufWriter<File>>,
    size: (i64, i64),
    slides: usize,
    media: usize,
}

impl PptxWriter {
    /// Crea (o reemplaza) el archivo de trabajo `out` con diapositivas de `width_pt × height_pt`.
    ///
    /// # Errors
    /// `Io` si no se puede crear el archivo.
    pub fn create(out: &Path, width_pt: f32, height_pt: f32) -> SpResult<Self> {
        let file = File::create(out)?;
        let clamp = |v: i64| v.clamp(MIN_SLIDE_EMU, MAX_SLIDE_EMU);
        Ok(Self {
            zip: ZipWriter::new(BufWriter::new(file)),
            size: (clamp(emu(width_pt)), clamp(emu(height_pt))),
            slides: 0,
            media: 0,
        })
    }

    fn put(&mut self, name: &str, data: &[u8], compress: bool) -> SpResult<()> {
        let method = if compress {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        let opts = SimpleFileOptions::default().compression_method(method);
        self.zip.start_file(name, opts).map_err(zip_err)?;
        self.zip.write_all(data)?;
        Ok(())
    }

    fn add_media(&mut self, png: &[u8], rels: &mut Vec<String>) -> SpResult<String> {
        self.media += 1;
        let name = format!("image{}.png", self.media);
        self.put(&format!("ppt/media/{name}"), png, false)?;
        let id = format!("rId{}", rels.len() + 2);
        rels.push(format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/{name}"/>"#
        ));
        Ok(id)
    }

    /// Añade una diapositiva.
    ///
    /// # Errors
    /// `Io`/`EngineFailed` si falla la escritura.
    pub fn add_slide(&mut self, s: &SlideModel) -> SpResult<()> {
        self.slides += 1;
        let n = self.slides;
        let mut rels: Vec<String> = Vec::new();
        let mut tree = String::new();
        let fit = Fit::new(self.size, s.width_pt, s.height_pt);
        let mut id = 1u32;
        let mut next_id = || {
            id += 1;
            id
        };
        for b in &s.hidden_text_boxes {
            push_text_box(&mut tree, next_id(), "Oculto", b, fit);
        }
        let mut shapes: Vec<(usize, Shape<'_>)> = s
            .rects
            .iter()
            .map(|r| (r.z, Shape::Rect(r)))
            .chain(
                s.pictures
                    .iter()
                    .filter(|p| !p.png.is_empty())
                    .map(|p| (p.z, Shape::Picture(p))),
            )
            .collect();
        shapes.sort_by_key(|(z, _)| *z);
        let background_at = s
            .background_z
            .and_then(|z| shapes.iter().position(|(other, _)| *other >= z))
            .unwrap_or(shapes.len());
        for i in 0..=shapes.len() {
            if i == background_at && !s.background_png.is_empty() {
                let rid = self.add_media(&s.background_png, &mut rels)?;
                let at = fit.rect(0.0, 0.0, s.width_pt, s.height_pt);
                push_pic(&mut tree, next_id(), "Fondo", &rid, at);
            }
            match shapes.get(i) {
                Some((_, Shape::Rect(r))) => push_rect(&mut tree, next_id(), r, fit),
                Some((_, Shape::Picture(p))) => {
                    let rid = self.add_media(&p.png, &mut rels)?;
                    let b = p.bbox;
                    let at = fit.rect(b.x0, b.y0, b.width(), b.height());
                    push_pic(&mut tree, next_id(), "Imagen", &rid, at);
                }
                None => {}
            }
        }
        for b in &s.text_boxes {
            push_text_box(&mut tree, next_id(), "Texto", b, fit);
        }
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#
        );
        self.put(&format!("ppt/slides/slide{n}.xml"), xml.as_bytes(), true)?;
        let rels_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/>{}</Relationships>"#,
            rels.concat()
        );
        self.put(
            &format!("ppt/slides/_rels/slide{n}.xml.rels"),
            rels_xml.as_bytes(),
            true,
        )
    }

    /// Escribe las partes comunes (presentación, patrón, tema, tipos) y cierra el archivo.
    ///
    /// # Errors
    /// `Io`/`EngineFailed` si falla la escritura.
    pub fn finish(mut self) -> SpResult<()> {
        let n = self.slides;
        let mut ids = String::new();
        let mut rels = String::new();
        let mut overrides = String::new();
        for i in 1..=n {
            let _ = write!(ids, r#"<p:sldId id="{}" r:id="rId{}"/>"#, 255 + i, i + 2);
            let _ = write!(
                rels,
                r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide{i}.xml"/>"#,
                i + 2
            );
            let _ = write!(
                overrides,
                r#"<Override PartName="/ppt/slides/slide{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#
            );
        }
        let (cx, cy) = self.size;
        let presentation = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="{cx}" cy="{cy}"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle/></p:presentation>"#
        );
        let pres_rels = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>{rels}</Relationships>"#
        );
        let types = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>{overrides}</Types>"#
        );
        self.put("[Content_Types].xml", types.as_bytes(), true)?;
        self.put("_rels/.rels", TPL_ROOT_RELS.as_bytes(), true)?;
        self.put("docProps/core.xml", TPL_CORE.as_bytes(), true)?;
        self.put("docProps/app.xml", TPL_APP.as_bytes(), true)?;
        self.put("ppt/presentation.xml", presentation.as_bytes(), true)?;
        self.put(
            "ppt/_rels/presentation.xml.rels",
            pres_rels.as_bytes(),
            true,
        )?;
        self.put(
            "ppt/slideMasters/slideMaster1.xml",
            TPL_MASTER.as_bytes(),
            true,
        )?;
        self.put(
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            TPL_MASTER_RELS.as_bytes(),
            true,
        )?;
        self.put(
            "ppt/slideLayouts/slideLayout1.xml",
            TPL_LAYOUT.as_bytes(),
            true,
        )?;
        self.put(
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            TPL_LAYOUT_RELS.as_bytes(),
            true,
        )?;
        self.put("ppt/theme/theme1.xml", TPL_THEME.as_bytes(), true)?;
        let mut inner = self.zip.finish().map_err(zip_err)?;
        inner.flush()?;
        Ok(())
    }
}

const TPL_ROOT_RELS: &str = include_str!("pptx_templates/root.rels");
const TPL_CORE: &str = include_str!("pptx_templates/core.xml");
const TPL_APP: &str = include_str!("pptx_templates/app.xml");
const TPL_MASTER: &str = include_str!("pptx_templates/slideMaster1.xml");
const TPL_MASTER_RELS: &str = include_str!("pptx_templates/slideMaster1.xml.rels");
const TPL_LAYOUT: &str = include_str!("pptx_templates/slideLayout1.xml");
const TPL_LAYOUT_RELS: &str = include_str!("pptx_templates/slideLayout1.xml.rels");
const TPL_THEME: &str = include_str!("pptx_templates/theme1.xml");

/// `true` si `c` puede aparecer en XML 1.0.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

/// Texto escapado para XML (contenido o atributo), sin los caracteres que XML no admite.
pub(crate) fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|c| xml_char(*c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn hex(c: Rgba) -> String {
    format!("{:02X}{:02X}{:02X}", c.0, c.1, c.2)
}

/// `<a:srgbClr>` con su opacidad si no es opaco.
fn srgb(c: Rgba) -> String {
    if c.3 == 255 {
        format!(r#"<a:srgbClr val="{}"/>"#, hex(c))
    } else {
        let alpha = u32::from(c.3) * 100_000 / 255;
        format!(
            r#"<a:srgbClr val="{}"><a:alpha val="{alpha}"/></a:srgbClr>"#,
            hex(c)
        )
    }
}

fn xfrm((x, y, cx, cy): (i64, i64, i64, i64)) -> String {
    format!(
        r#"<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{}" cy="{}"/></a:xfrm>"#,
        cx.max(1),
        cy.max(1)
    )
}

fn push_pic(tree: &mut String, id: u32, name: &str, rid: &str, at: (i64, i64, i64, i64)) {
    let _ = write!(
        tree,
        r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="{name} {id}"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#,
        xfrm(at)
    );
}

fn push_rect(tree: &mut String, id: u32, r: &PathObj, fit: Fit) {
    let b = r.bbox;
    let fill = r.fill.map_or_else(
        || "<a:noFill/>".to_string(),
        |c| format!("<a:solidFill>{}</a:solidFill>", srgb(c)),
    );
    let line = match r.stroke {
        Some(c) if r.stroke_width > 0.0 => format!(
            r#"<a:ln w="{}"><a:solidFill>{}</a:solidFill></a:ln>"#,
            fit.len(r.stroke_width),
            srgb(c)
        ),
        _ => "<a:ln><a:noFill/></a:ln>".to_string(),
    };
    let _ = write!(
        tree,
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Rectángulo {id}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{fill}{line}</p:spPr></p:sp>"#,
        xfrm(fit.rect(b.x0, b.y0, b.width(), b.height()))
    );
}

/// Estilo de un trozo de texto (lo que va en `a:rPr`).
#[derive(Debug, Clone, PartialEq)]
struct RunStyle {
    font: String,
    sz: i64,
    bold: bool,
    italic: bool,
    color: Rgba,
    /// Espaciado entre letras (centésimas de punto); 0 = el normal.
    spc: i64,
}

impl RunStyle {
    fn of(s: &Span, spc: i64, fit: Fit) -> Self {
        Self {
            font: font_family(&s.font),
            sz: (fit.pt(s.size) * 100.0)
                .round()
                .clamp(MIN_SZ as f64, MAX_SZ as f64) as i64,
            bold: s.bold,
            italic: s.italic,
            color: s.color,
            spc,
        }
    }

    fn rpr(&self, tag: &str) -> String {
        let face = xml_escape(&self.font);
        let spc = match self.spc {
            0 => String::new(),
            v => format!(r#" spc="{v}""#),
        };
        format!(
            r#"<a:{tag} sz="{}" b="{}" i="{}"{spc} dirty="0"><a:solidFill>{}</a:solidFill><a:latin typeface="{face}"/><a:cs typeface="{face}"/></a:{tag}>"#,
            self.sz,
            u8::from(self.bold),
            u8::from(self.italic),
            srgb(Rgba(self.color.0, self.color.1, self.color.2, 255)),
        )
    }
}

/// Para cada hueco entre palabras, lo que supera (pt de la página) al hueco habitual de la línea
/// (la mediana baja de hueco/tamaño); 0 si no llega a [`MIN_EXTRA_SPACE_EM`].
fn extra_spaces(l: &Line) -> Vec<f32> {
    let gaps: Vec<(f32, f32)> = l
        .words
        .windows(2)
        .map(|w| {
            let size = w[1].spans.first().map_or(0.0, |s| s.size);
            (w[1].bbox.x0 - w[0].bbox.x1, size.max(1.0))
        })
        .collect();
    let mut relative: Vec<f32> = gaps.iter().map(|(gap, size)| gap / size).collect();
    relative.sort_by(f32::total_cmp);
    let usual = relative
        .get(relative.len().saturating_sub(1) / 2)
        .copied()
        .unwrap_or(0.0);
    gaps.iter()
        .map(|(gap, size)| {
            let extra = gap - usual * size;
            if extra >= MIN_EXTRA_SPACE_EM * size {
                extra
            } else {
                0.0
            }
        })
        .collect()
}

/// Trozos de la línea con su estilo: los tramos de cada palabra y un espacio entre palabras,
/// uniendo los contiguos del mismo estilo.
/// Con `keep_gaps`, los huecos más anchos que los demás se conservan con espaciado en su espacio.
fn line_runs(l: &Line, fit: Fit, keep_gaps: bool) -> Vec<(RunStyle, String)> {
    let extra = if keep_gaps {
        extra_spaces(l)
    } else {
        Vec::new()
    };
    let tracking = fit.pt(l.tracking());
    let spc = if tracking.abs() >= MIN_TRACKING_PT {
        (tracking * 100.0).round().clamp(-MAX_SPC, MAX_SPC) as i64
    } else {
        0
    };
    let mut runs: Vec<(RunStyle, String)> = Vec::new();
    let mut push = |style: RunStyle, text: &str| match runs.last_mut() {
        Some((s, t)) if *s == style => t.push_str(text),
        _ => runs.push((style, text.to_string())),
    };
    for (i, w) in l.words.iter().enumerate() {
        for (j, span) in w.spans.iter().enumerate() {
            let style = RunStyle::of(span, spc, fit);
            if i > 0 && j == 0 {
                let wider = extra.get(i - 1).map_or(0.0, |&e| fit.pt(e));
                let mut space = style.clone();
                space.spc += (wider * 100.0).round().clamp(-MAX_SPC, MAX_SPC) as i64;
                push(space, " ");
            }
            push(style, &span.text);
        }
    }
    runs
}

/// Distancia (em) del borde superior de una línea sencilla a su línea base en PowerPoint, según
/// la familia. LibreOffice usa 1,0 em para todas.
fn ascent_em(family: &str) -> f32 {
    match family {
        "Calibri" | "Carlito" => 0.94,
        "Times New Roman" | "Times" | "Liberation Serif" | "Tinos" => 0.967,
        "Courier New" | "Courier" | "Liberation Mono" | "Cousine" => 0.884,
        "Consolas" => 0.945,
        _ => 0.975,
    }
}

/// Lo que fija la altura de una línea: su línea base, su letra más grande y el ascendente de esa
/// fuente (pt de la página).
#[derive(Debug, Clone, Copy)]
struct LineMetrics {
    baseline: f32,
    size: f32,
    ascent_em: f32,
}

impl LineMetrics {
    fn of(l: &Line) -> Self {
        let biggest = l
            .words
            .iter()
            .flat_map(|w| &w.spans)
            .max_by(|a, b| a.size.total_cmp(&b.size));
        Self {
            baseline: l.baseline,
            size: biggest.map_or(0.0, |s| s.size),
            ascent_em: ascent_em(&font_family(biggest.map_or("", |s| &s.font))),
        }
    }

    /// Del borde superior de la línea sencilla a la línea base.
    fn above(&self) -> f32 {
        self.ascent_em * self.size
    }

    /// De la línea base al borde inferior de la línea sencilla.
    fn below(&self) -> f32 {
        (SINGLE_LINE_EM - self.ascent_em) * self.size
    }

    /// (`spcPct` en milésimas de %, `spcBef` en pt de la página, línea base resultante) para que
    /// la línea base de `self` quede donde estaba en el PDF. `drawn` es la línea base en la que
    /// queda `prev`: así lo que una línea no ajusta (dentro de la tolerancia) se corrige en las
    /// siguientes en vez de acumularse.
    fn spacing_after(&self, prev: &LineMetrics, drawn: f32) -> (i64, f32, f32) {
        let pitch = self.baseline - drawn;
        let single = prev.below() + self.above();
        let full = SINGLE_LINE_EM * self.size;
        let tol = PITCH_TOL_EM * self.size;
        if pitch >= single - tol || full <= 0.0 {
            let before = pitch - single;
            let before = if before > tol { before } else { 0.0 };
            (100_000, before, drawn + single + before)
        } else {
            // Más apretado que el sencillo: `spcBef` no puede ser negativo, se reduce la línea.
            let pct = (pitch - prev.below() + self.below()) / full;
            let pct = (pct.clamp(0.1, 1.0) * 100_000.0).round();
            let drawn = drawn + prev.below() + full * pct / 100_000.0 - self.below();
            (pct as i64, 0.0, drawn)
        }
    }
}

/// Alineación con la que se escribe el bloque. Un bloque tomado como izquierdo cuyas líneas no
/// empiezan a la vez pero comparten centro (dos líneas casi del mismo ancho caben en la
/// tolerancia de borde del análisis) está centrado.
fn written_align(b: &Block) -> Align {
    if b.align != Align::Left {
        return b.align;
    }
    let indented = b
        .lines
        .iter()
        .any(|l| l.bbox.x0 - b.bbox.x0 > MIN_INDENT_PT);
    let centre = (b.bbox.x0 + b.bbox.x1) / 2.0;
    let centred = b
        .lines
        .iter()
        .all(|l| ((l.bbox.x0 + l.bbox.x1) / 2.0 - centre).abs() <= SAME_CENTRE_PT);
    if indented && centred {
        Align::Center
    } else {
        Align::Left
    }
}

fn push_text_box(tree: &mut String, id: u32, name: &str, b: &Block, fit: Fit) {
    let (Some(first), Some(last)) = (b.lines.first(), b.lines.last()) else {
        return;
    };
    let (head, tail) = (LineMetrics::of(first), LineMetrics::of(last));
    let top = head.baseline - head.above();
    let bottom = tail.baseline + DESCENT_EM * tail.size;
    let width = b.bbox.width();
    // El espaciado entre letras también se añade tras la última de cada línea.
    let tracking = b.lines.iter().map(Line::tracking).fold(0.0, f32::max);
    let pad = (width * WIDTH_SLACK).max(WIDTH_SLACK_MIN_PT) + tracking;
    let align = written_align(b);
    let x = match align {
        Align::Left | Align::Justify => b.bbox.x0,
        Align::Center => b.bbox.x0 - pad / 2.0,
        Align::Right => b.bbox.x0 - pad,
    };
    let algn = match align {
        Align::Left => "l",
        Align::Center => "ctr",
        Align::Right => "r",
        Align::Justify => "just",
    };
    let mut paras = String::new();
    // Línea anterior y la línea base en la que queda.
    let mut prev: Option<(LineMetrics, f32)> = None;
    for l in &b.lines {
        // Justificado, los huecos los reparte el programa.
        let runs = line_runs(l, fit, align != Align::Justify);
        let metrics = LineMetrics::of(l);
        let (pct, before, drawn) = prev.map_or((100_000, 0.0, metrics.baseline), |(p, drawn)| {
            metrics.spacing_after(&p, drawn)
        });
        prev = Some((metrics, drawn));
        let before = (fit.pt(before) * 100.0).round().clamp(0.0, MAX_SPC_BEF) as i64;
        // A la izquierda, cada línea empieza donde empezaba en el PDF.
        let indent = l.bbox.x0 - b.bbox.x0;
        let mar_l = if align == Align::Left && indent > MIN_INDENT_PT {
            format!(r#"marL="{}" "#, fit.len(indent))
        } else {
            String::new()
        };
        let _ = write!(
            paras,
            r#"<a:p><a:pPr {mar_l}algn="{algn}"><a:lnSpc><a:spcPct val="{pct}"/></a:lnSpc><a:spcBef><a:spcPts val="{before}"/></a:spcBef><a:spcAft><a:spcPts val="0"/></a:spcAft></a:pPr>"#
        );
        for (style, text) in &runs {
            let _ = write!(
                paras,
                "<a:r>{}<a:t>{}</a:t></a:r>",
                style.rpr("rPr"),
                xml_escape(text)
            );
        }
        if let Some((style, _)) = runs.last() {
            paras.push_str(&style.rpr("endParaRPr"));
        }
        paras.push_str("</a:p>");
    }
    let at = fit.rect(x, top, width + pad, bottom - top);
    let _ = write!(
        tree,
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name} {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap="square" lIns="0" tIns="0" rIns="0" bIns="0" rtlCol="0" anchor="t"><a:noAutofit/></a:bodyPr><a:lstStyle/>{paras}</p:txBody></p:sp>"#,
        xfrm(at)
    );
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{
        Fit, PptxWriter, SlideModel, background_layout, background_position, background_width, emu,
        needs_visibility_check, push_text_box, rects_in_background, xml_escape,
    };
    use sp_pdf::{Glyph, ImageObj, PageContent, PathKind, PathObj, Rect, Rgba};
    use sp_reflow::{blocks, lines, words};

    fn path(kind: PathKind, x0: f32, y0: f32, x1: f32, y1: f32) -> PathObj {
        PathObj {
            z: 0,
            bbox: Rect { x0, y0, x1, y1 },
            kind,
            fill: Some(Rgba(200, 0, 0, 255)),
            stroke: None,
            stroke_width: 0.0,
            segments: Vec::new(),
        }
    }

    #[test]
    fn beyond_the_shape_cap_every_rect_goes_to_the_background_render() {
        let many = |n: usize| -> Vec<PathObj> {
            (0..n)
                .map(|i| PathObj {
                    z: i,
                    ..path(
                        PathKind::FilledRect,
                        3.0 * i as f32,
                        0.0,
                        3.0 * i as f32 + 2.0,
                        2.0,
                    )
                })
                .collect()
        };
        let (in_bg, z) = background_layout(&many(2_000), &[]);
        assert_eq!((in_bg.iter().filter(|b| **b).count(), z), (0, None));
        let (in_bg, z) = background_layout(&many(2_001), &[]);
        assert!(in_bg.iter().all(|b| *b));
        assert_eq!(z, None);
        // Una imagen pintada encima de ellos sigue encima del fondo.
        let image = ImageObj {
            bbox: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 10.0,
                y1: 10.0,
            },
            png: Vec::new(),
            from_pattern: false,
            z: 5_000,
        };
        assert_eq!(background_layout(&many(2_001), &[image]).1, Some(5_000));
    }

    #[test]
    fn a_rect_covering_an_earlier_vector_stays_in_the_background() {
        use PathKind::{FilledRect, Line, Other};
        // 0: línea; 1: rect que la tapa → fondo; 2: rect sobre el 1 → fondo (si no, el fondo
        // lo taparía); 3: rect aparte → forma; 4: pestaña pintada sobre el 3 → no cambia el 3.
        let paths = [
            path(Line, 10.0, 0.0, 11.0, 100.0),
            path(FilledRect, 0.0, 0.0, 50.0, 50.0),
            path(FilledRect, 20.0, 20.0, 60.0, 60.0),
            path(FilledRect, 200.0, 200.0, 300.0, 300.0),
            path(Other, 210.0, 190.0, 250.0, 220.0),
        ];
        assert_eq!(
            rects_in_background(&paths),
            vec![false, true, true, false, false]
        );
    }

    fn page_with(paths: Vec<PathObj>, images: Vec<ImageObj>) -> PageContent {
        PageContent {
            width: 600.0,
            height: 800.0,
            paths,
            images,
            ..PageContent::default()
        }
    }

    fn a_block() -> Vec<sp_reflow::Block> {
        let gs: Vec<Glyph> = "Hola"
            .chars()
            .enumerate()
            .map(|(i, ch)| Glyph {
                ch,
                bbox: Rect {
                    x0: 100.0 + i as f32 * 6.0,
                    y0: 92.0,
                    x1: 106.0 + i as f32 * 6.0,
                    y1: 102.0,
                },
                baseline: 100.0,
                font: "Arial".into(),
                size: 10.0,
                bold: false,
                italic: false,
                color: Rgba(0, 0, 0, 255),
                rotation_deg: 0.0,
            })
            .collect();
        blocks(lines(words(&gs)))
    }

    #[test]
    fn visibility_renders_are_skipped_when_nothing_can_cover_the_text() {
        let b = a_block();
        // Solo un fondo de página entera: no hace falta comparar renders.
        let full = path(PathKind::FilledRect, 0.0, 0.0, 600.0, 800.0);
        assert!(!needs_visibility_check(
            &page_with(vec![full.clone()], vec![]),
            &b
        ));
        // Una imagen sobre el texto: sí.
        let img = ImageObj {
            z: 0,
            bbox: Rect {
                x0: 90.0,
                y0: 80.0,
                x1: 200.0,
                y1: 120.0,
            },
            png: Vec::new(),
            from_pattern: true,
        };
        assert!(needs_visibility_check(
            &page_with(vec![full], vec![img]),
            &b
        ));
        // Una banda de color bajo el texto: también (podría estar encima).
        let band = path(PathKind::FilledRect, 0.0, 90.0, 600.0, 110.0);
        assert!(needs_visibility_check(&page_with(vec![band], vec![]), &b));
    }

    #[test]
    fn fit_scales_and_centres_a_page_of_another_shape() {
        // Página vertical 595×842 en una diapositiva apaisada 842×595 (pt).
        let fit = Fit::new((emu(842.0), emu(595.0)), 595.0, 842.0);
        let s = 595.0 / 842.0;
        assert!((fit.s - s).abs() < 1e-6);
        let (x, y, cx, cy) = fit.rect(0.0, 0.0, 595.0, 842.0);
        assert_eq!(y, 0);
        assert_eq!(cy, emu(595.0));
        assert!((x * 2 + cx - emu(842.0)).abs() <= 2, "centrada: {x} + {cx}");
        let same = Fit::new((emu(960.0), emu(540.0)), 960.0, 540.0);
        assert_eq!(
            same.rect(10.0, 20.0, 30.0, 40.0),
            (emu(10.0), emu(20.0), emu(30.0), emu(40.0))
        );
    }

    #[test]
    fn text_is_escaped_and_invalid_xml_chars_dropped() {
        assert_eq!(
            xml_escape("a<b & \"c\" 'd'>\u{1}\u{FFFE}e\u{B}"),
            "a&lt;b &amp; &quot;c&quot; &apos;d&apos;&gt;e"
        );
        assert_eq!(xml_escape("tab\tok ñ 😀"), "tab\tok ñ 😀");
    }

    #[test]
    fn points_to_emu() {
        assert_eq!(emu(960.0), 12_192_000);
        assert_eq!(emu(540.0), 6_858_000);
    }

    #[test]
    fn background_is_twice_the_page_but_capped() {
        assert_eq!(background_width(960.0, 540.0), 1920);
        let w = background_width(20_000.0, 20_000.0);
        assert!(u64::from(w) * u64::from(w) <= sp_pdf::MAX_RENDER_PIXELS);
    }

    /// Glifos de `text` en `baseline`, con avance de 0,5 em y `track` pt extra tras cada letra.
    fn glyphs(text: &str, baseline: f32, size: f32, font: &str, track: f32) -> Vec<Glyph> {
        text.chars()
            .enumerate()
            .map(|(i, ch)| {
                let x0 = 100.0 + i as f32 * (0.5 * size + track);
                Glyph {
                    ch,
                    bbox: Rect {
                        x0,
                        y0: baseline - 0.8 * size,
                        x1: x0 + 0.5 * size,
                        y1: baseline + 0.2 * size,
                    },
                    baseline,
                    font: font.into(),
                    size,
                    bold: false,
                    italic: false,
                    color: Rgba(0, 0, 0, 255),
                    rotation_deg: 0.0,
                }
            })
            .collect()
    }

    /// XML del cuadro de texto de un bloque formado por las filas de glifos dadas.
    fn box_xml(rows: Vec<Vec<Glyph>>, fit: Fit) -> String {
        let all: Vec<_> = rows.into_iter().flat_map(|g| lines(words(&g))).collect();
        let block = sp_reflow::Block {
            bbox: all
                .iter()
                .skip(1)
                .fold(all[0].bbox, |r, l| r.union(&l.bbox)),
            lines: all,
            align: sp_reflow::Align::Left,
        };
        let mut out = String::new();
        push_text_box(&mut out, 2, "Texto", &block, fit);
        out
    }

    fn one_to_one() -> Fit {
        Fit::new((emu(960.0), emu(540.0)), 960.0, 540.0)
    }

    /// Primer valor del atributo `attr` que aparece después de `after`.
    fn attr_after(xml: &str, after: &str, attr: &str) -> i64 {
        let tail = xml.split(after).nth(1).unwrap();
        let from = tail.split(&format!("{attr}=\"")).nth(1).unwrap();
        from.split('"').next().unwrap().parse().unwrap()
    }

    fn top_pt(xml: &str) -> f64 {
        attr_after(xml, "<a:off ", "y") as f64 / 12_700.0
    }

    /// (interlineado `spcPct`, `spcBef` en centésimas de punto) de cada párrafo.
    fn spacing(xml: &str) -> Vec<(i64, i64)> {
        xml.split("<a:p>")
            .skip(1)
            .map(|p| {
                (
                    attr_after(p, "<a:lnSpc><a:spcPct ", "val"),
                    attr_after(p, "<a:spcBef><a:spcPts ", "val"),
                )
            })
            .collect()
    }

    #[test]
    fn first_baseline_follows_the_renderer_ascent_of_the_font() {
        for (font, ascent) in [
            ("Arial", 0.975),
            ("Carlito", 0.94),
            ("TimesNewRomanPSMT", 0.967),
        ] {
            let rows = vec![glyphs("Hola", 300.0, 66.0, font, 0.0)];
            let top = top_pt(&box_xml(rows, one_to_one()));
            assert!(
                (top - (300.0 - ascent * 66.0)).abs() < 0.01,
                "{font}: {top}"
            );
        }
    }

    #[test]
    fn each_line_gets_its_own_pitch() {
        // 16 pt: paso 19,2 (sencillo) y luego 24,11 (4,91 pt más).
        let rows = [279.10, 298.30, 322.41]
            .map(|b| glyphs("Hola", b, 16.0, "Arial", 0.0))
            .to_vec();
        let xml = box_xml(rows, one_to_one());
        assert_eq!(spacing(&xml), [(100_000, 0), (100_000, 0), (100_000, 491)]);
        assert!(!xml.contains("<a:lnSpc><a:spcPts"), "{xml}");
    }

    #[test]
    fn a_pitch_tighter_than_single_spacing_uses_a_percentage() {
        // 20 pt: sencillo = 24 pt; paso 21 → 87,5 %.
        let rows = [100.0, 121.0]
            .map(|b| glyphs("Hola", b, 20.0, "Arial", 0.0))
            .to_vec();
        assert_eq!(
            spacing(&box_xml(rows, one_to_one())),
            [(100_000, 0), (87_500, 0)]
        );
    }

    #[test]
    fn the_pitch_between_sizes_accounts_for_both_lines() {
        // Sencillo entre 36 y 16 pt: 0,225×36 + 0,975×16 = 23,7 pt; paso 30 → 6,3 pt antes.
        let rows = vec![
            glyphs("Hola", 100.0, 36.0, "Arial", 0.0),
            glyphs("Hola", 130.0, 16.0, "Arial", 0.0),
        ];
        assert_eq!(
            spacing(&box_xml(rows, one_to_one())),
            [(100_000, 0), (100_000, 630)]
        );
    }

    #[test]
    fn tracking_is_written_as_character_spacing_and_scaled() {
        let row = || vec![glyphs("Hola", 100.0, 36.0, "Arial", 1.03)];
        let xml = box_xml(row(), one_to_one());
        assert!(
            xml.contains(r#"<a:rPr sz="3600" b="0" i="0" spc="103""#),
            "{xml}"
        );
        assert!(xml.contains(r#"<a:endParaRPr sz="3600" b="0" i="0" spc="103""#));
        // Media página: tamaño y espaciado entre letras a la mitad.
        let half = Fit::new((emu(480.0), emu(270.0)), 960.0, 540.0);
        let xml = box_xml(row(), half);
        assert!(
            xml.contains(r#"sz="1800" b="0" i="0" spc="52""#)
                || xml.contains(r#"sz="1800" b="0" i="0" spc="51""#),
            "{xml}"
        );
        // Por debajo de 0,3 pt no se escribe.
        let rows = vec![glyphs("Hola", 100.0, 36.0, "Arial", 0.2)];
        let tiny = box_xml(rows, one_to_one());
        assert!(!tiny.contains("spc="), "{tiny}");
    }

    /// Como [`glyphs`] (Arial), empezando en `x0`.
    fn glyphs_at(text: &str, x0: f32, baseline: f32, size: f32) -> Vec<Glyph> {
        let mut out = glyphs(text, baseline, size, "Arial", 0.0);
        for g in &mut out {
            g.bbox.x0 += x0 - 100.0;
            g.bbox.x1 += x0 - 100.0;
        }
        out
    }

    #[test]
    fn centred_lines_taken_as_left_are_written_centred() {
        // Los bordes izquierdos difieren 9 pt (dentro de la tolerancia de bloque a 36 pt), pero
        // los centros coinciden.
        let rows = vec![
            glyphs_at("Modelo", 100.0, 100.0, 36.0),
            glyphs_at("Mode", 118.0, 143.2, 36.0),
        ];
        let xml = box_xml(rows, one_to_one());
        assert_eq!(xml.matches(r#"algn="ctr""#).count(), 2, "{xml}");
        assert!(!xml.contains("marL"), "{xml}");
    }

    #[test]
    fn an_indented_left_line_keeps_its_own_start() {
        let rows = vec![
            glyphs_at("Stacking", 100.0, 100.0, 8.0),
            glyphs_at("Temporal y mas", 117.0, 109.6, 8.0),
        ];
        let xml = box_xml(rows, one_to_one());
        assert!(xml.contains(r#"<a:pPr algn="l">"#), "{xml}");
        assert!(xml.contains(r#"<a:pPr marL="215900" algn="l">"#), "{xml}");
    }

    fn rect_at(z: usize, y0: f32, y1: f32) -> PathObj {
        PathObj {
            z,
            ..path(PathKind::FilledRect, 0.0, y0, 100.0, y1)
        }
    }

    fn picture_at(z: usize, y0: f32, y1: f32) -> ImageObj {
        ImageObj {
            z,
            bbox: Rect {
                x0: 0.0,
                y0,
                x1: 100.0,
                y1,
            },
            png: vec![0],
            from_pattern: true,
        }
    }

    /// Nombres de las formas de la diapositiva, en orden.
    fn shape_names(slide: &SlideModel) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("o.pptx");
        let mut w = PptxWriter::create(&out, 960.0, 540.0).unwrap();
        w.add_slide(slide).unwrap();
        w.finish().unwrap();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("ppt/slides/slide1.xml").unwrap(), &mut xml)
            .unwrap();
        xml.split("<p:cNvPr id=\"")
            .skip(2)
            .map(|t| {
                let name = t.split("name=\"").nth(1).unwrap();
                name.split(' ').next().unwrap().to_string()
            })
            .collect()
    }

    #[test]
    fn rects_and_pictures_are_written_in_paint_order() {
        let mut slide = SlideModel {
            width_pt: 960.0,
            height_pt: 540.0,
            rects: vec![rect_at(0, 0.0, 540.0), rect_at(2, 137.0, 143.0)],
            pictures: vec![picture_at(1, 0.0, 142.0), picture_at(3, 300.0, 400.0)],
            ..SlideModel::default()
        };
        assert_eq!(
            shape_names(&slide),
            ["Rectángulo", "Imagen", "Rectángulo", "Imagen"]
        );
        // El fondo vectorial va justo antes de lo primero que se pinta encima de él…
        slide.background_png = vec![0];
        slide.background_z = Some(2);
        assert_eq!(
            shape_names(&slide),
            ["Rectángulo", "Imagen", "Fondo", "Rectángulo", "Imagen"]
        );
        // …y encima de todas las formas si nada se pinta sobre él.
        slide.background_z = None;
        assert_eq!(
            shape_names(&slide),
            ["Rectángulo", "Imagen", "Rectángulo", "Imagen", "Fondo"]
        );
    }

    #[test]
    fn the_background_goes_below_whatever_is_painted_over_a_vector() {
        use PathKind::{FilledRect, Line, Other};
        let at = |kind, z, y0: f32, y1: f32| PathObj {
            z,
            ..path(kind, 0.0, y0, 100.0, y1)
        };
        // Vector (1) y una imagen (3) que lo tapa: el fondo va antes de la imagen.
        let paths = [at(FilledRect, 0, 0.0, 50.0), at(Other, 1, 10.0, 40.0)];
        let images = [picture_at(2, 200.0, 300.0), picture_at(3, 20.0, 30.0)];
        let in_bg = rects_in_background(&paths);
        assert_eq!(background_position(&paths, &in_bg, &images), Some(3));
        // Un rectángulo que se queda en el fondo también cuenta como gráfico del fondo.
        let paths = [at(Line, 0, 10.0, 11.0), at(FilledRect, 1, 0.0, 50.0)];
        let images = [picture_at(2, 40.0, 60.0)];
        let in_bg = rects_in_background(&paths);
        assert_eq!(background_position(&paths, &in_bg, &images), Some(2));
        // Nada pintado después sobre un vector: el fondo encima de todo.
        let paths = [at(Other, 1, 10.0, 40.0)];
        let images = [picture_at(0, 0.0, 50.0)];
        assert_eq!(background_position(&paths, &[false], &images), None);
    }

    #[test]
    fn a_wider_word_gap_is_kept_with_spacing_on_its_space() {
        // 16 pt: dos huecos de un espacio (4,45 pt) y uno doble (8,9 pt).
        let size = 16.0;
        let mut row = Vec::new();
        let mut x = 100.0;
        for (word, gap) in [("uno", 4.45), ("dos", 4.45), ("tres", 8.9), ("fin", 0.0)] {
            let gs = glyphs_at(word, x, 100.0, size);
            x = gs[gs.len() - 1].bbox.x1 + gap;
            row.extend(gs);
        }
        let xml = box_xml(vec![row], one_to_one());
        assert_eq!(xml.matches("spc=").count(), 1, "{xml}");
        assert!(
            xml.contains(r#"spc="445" dirty="0">"#) && xml.contains("<a:t> </a:t>"),
            "{xml}"
        );
        assert!(xml.contains("<a:t>uno dos tres</a:t>"), "{xml}");
    }

    #[test]
    fn a_rect_under_a_later_vector_joins_the_background_when_the_bounds_conflict() {
        use PathKind::{FilledRect, Other};
        let at = |kind, z, y0: f32, y1: f32| PathObj {
            z,
            ..path(kind, 0.0, y0, 100.0, y1)
        };
        // Vector (1), imagen sobre él (2), banda (3) y pestaña sobre la banda (4): el fondo tiene
        // que ir bajo la imagen y a la vez sobre la banda, así que la banda pasa al fondo.
        let paths = [
            at(Other, 1, 10.0, 40.0),
            at(FilledRect, 3, 200.0, 260.0),
            at(Other, 4, 190.0, 210.0),
        ];
        let images = [picture_at(2, 20.0, 30.0)];
        assert_eq!(
            background_layout(&paths, &images),
            (vec![false, true, false], Some(2))
        );
        // Sin imagen sobre el primer vector no hay conflicto: la banda sigue como forma.
        let images = [picture_at(2, 100.0, 150.0)];
        assert_eq!(
            background_layout(&paths, &images),
            (vec![false, false, false], None)
        );
        // Arrastra a los rectángulos que tiene debajo.
        let paths = [
            at(Other, 0, 10.0, 40.0),
            at(FilledRect, 2, 200.0, 300.0),
            at(FilledRect, 3, 250.0, 320.0),
            at(Other, 4, 310.0, 330.0),
        ];
        let images = [picture_at(1, 20.0, 30.0)];
        assert_eq!(
            background_layout(&paths, &images),
            (vec![false, true, true, false], Some(1))
        );
        // Si la banda tapa la imagen, meterla en el fondo la escondería: se queda como forma.
        let paths = [
            at(Other, 1, 10.0, 40.0),
            at(FilledRect, 3, 200.0, 260.0),
            at(Other, 4, 190.0, 210.0),
        ];
        let images = [picture_at(2, 20.0, 230.0)];
        assert_eq!(
            background_layout(&paths, &images),
            (vec![false, false, false], Some(2))
        );
    }

    #[test]
    fn monospaced_and_times_fonts_have_their_own_ascent() {
        for (font, ascent) in [
            ("CourierNewPSMT", 0.884),
            ("Courier", 0.884),
            ("Consolas", 0.945),
            ("Times-Roman", 0.967),
        ] {
            let rows = vec![glyphs("Hola", 300.0, 66.0, font, 0.0)];
            let top = top_pt(&box_xml(rows, one_to_one()));
            assert!(
                (top - (300.0 - ascent * 66.0)).abs() < 0.01,
                "{font}: {top}"
            );
        }
    }

    #[test]
    fn pitch_errors_do_not_accumulate_down_the_box() {
        // Pasos algo menores y algo mayores que el sencillo (24 pt a 20 pt), dentro de la
        // tolerancia de una línea suelta: la deriva no puede pasar de esa tolerancia.
        for pitch in [23.8, 24.3] {
            let rows: Vec<_> = (0u8..12)
                .map(|i| glyphs("Hola", 100.0 + f32::from(i) * pitch, 20.0, "Arial", 0.0))
                .collect();
            let mut rendered = 100.0f64;
            for (i, (pct, before)) in spacing(&box_xml(rows, one_to_one()))
                .into_iter()
                .enumerate()
                .skip(1)
            {
                rendered += 24.0 * pct as f64 / 100_000.0 + before as f64 / 100.0;
                let target = 100.0 + i as f64 * f64::from(pitch);
                assert!(
                    (rendered - target).abs() <= 0.41,
                    "paso {pitch}, línea {i}: {rendered} frente a {target}"
                );
            }
        }
    }
}
