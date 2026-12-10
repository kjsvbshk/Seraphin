//! Contenido de página para reconstruir documentos editables: glifos con posición, fuente y
//! color; imágenes; rectángulos rellenos y líneas.
//!
//! Unidades: puntos PDF en el espacio **visible** de la página (CropBox y `/Rotate` aplicados,
//! como en el render), origen **arriba-izquierda**. La conversión desde el espacio de usuario de
//! PDF (origen abajo-izquierda) se hace aquí, una sola vez. Los tipos devueltos son datos propios
//! (`Send`), sin nada de `pdfium-render`.

use image::codecs::png::PngEncoder;
use image::{DynamicImage, RgbaImage};
use pdfium_render::prelude::{
    PdfBitmap, PdfBitmapFormat, PdfColor, PdfFontWeight, PdfMatrix, PdfPage,
    PdfPageContentRegenerationStrategy, PdfPageObject, PdfPageObjectCommon, PdfPageObjectType,
    PdfPageObjectsCommon, PdfPageRenderRotation, PdfPageTextChar, PdfPathFillMode,
    PdfPathSegmentType, PdfPathSegments, PdfPoints, PdfRect, PdfRenderConfig,
};
use sp_core::{ErrorCode, SpError, SpResult};

use crate::PdfDoc;
use crate::create::engine_err;
use crate::render::{MAX_RENDER_PIXELS, render_pdf_page};

/// Presupuesto de píxeles de imagen decodificada en una página: decodificar cuesta 4 bytes por
/// píxel, y un PDF pequeño puede declarar imágenes enormes. Lo que no cabe se omite. Por defecto,
/// [`MAX_RENDER_PIXELS`] por imagen y el doble en toda la página.
#[derive(Debug, Clone, Copy)]
struct ImageBudget {
    /// Tope de una imagen.
    per_image: u64,
    /// Lo que queda del tope de la página.
    left: u64,
}

impl ImageBudget {
    /// `true` (y lo descuenta) si una imagen de `pixels` cabe.
    fn admit(&mut self, pixels: u64) -> bool {
        let fits = pixels <= self.per_image && pixels <= self.left;
        if fits {
            self.left -= pixels;
        }
        fits
    }
}

impl Default for ImageBudget {
    fn default() -> Self {
        ImageBudget {
            per_image: MAX_RENDER_PIXELS,
            left: 2 * MAX_RENDER_PIXELS,
        }
    }
}

/// Rectángulo en puntos, origen arriba-izquierda (`y` crece hacia abajo); `x0 ≤ x1`, `y0 ≤ y1`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    /// `true` si las áreas se solapan (tocarse por un borde no cuenta).
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1 && self.y0 < other.y1 && other.y0 < self.y1
    }

    /// Fracción (0 a 1) de una página de `width`×`height` que cubre, recortado a ella.
    #[must_use]
    pub fn share_of_page(&self, width: f32, height: f32) -> f32 {
        if !(width > 0.0 && height > 0.0) {
            return 0.0;
        }
        let w = (self.x1.min(width) - self.x0.max(0.0)).max(0.0);
        let h = (self.y1.min(height) - self.y0.max(0.0)).max(0.0);
        w * h / (width * height)
    }

    /// Rectángulo mínimo que contiene a ambos.
    #[must_use]
    pub fn union(&self, other: &Rect) -> Rect {
        Rect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

/// Color RGBA de 8 bits por canal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl From<PdfColor> for Rgba {
    fn from(c: PdfColor) -> Self {
        Rgba(c.red(), c.green(), c.blue(), c.alpha())
    }
}

/// Un carácter del flujo de texto del PDF (los espacios y saltos que PDFium inventa no se
/// incluyen; los espacios reales del documento sí).
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    /// `U+FFFD` si el carácter no se pudo leer (ver [`PageContent::unreadable_ratio`]).
    pub ch: char,
    /// Caja de línea del glifo. En horizontal, la extensión de avance de la caja holgada de
    /// PDFium. En vertical, `baseline − ascendente·size` … `baseline + descendente·size`, con el
    /// ascendente y descendente de la fuente si suman entre 0,5 y 1,3 em; si no (métricas falsas
    /// en el FontDescriptor, p. ej. Carlito con 2,048 em), o si PDFium no da caja holgada, 0,8/0,2
    /// em. Los glifos girados conservan la caja holgada tal cual.
    pub bbox: Rect,
    /// `y` de la línea base (origen arriba-izquierda).
    pub baseline: f32,
    /// Nombre de la fuente sin el prefijo de subconjunto (`BAAAAA+Carlito-Bold` → `Carlito-Bold`).
    pub font: String,
    /// Tamaño efectivo en puntos (con la matriz de texto y la de página aplicadas). Nunca
    /// negativo ni infinito, tampoco con texto girado o espejado.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: Rgba,
    pub rotation_deg: f32,
}

/// Imagen de la página, codificada en PNG.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageObj {
    pub bbox: Rect,
    pub png: Vec<u8>,
    /// `true` si viene de un camino relleno con un patrón (PowerPoint pone así sus imágenes):
    /// entonces `png` es un render de ese objeto solo y `bbox` son exactamente los píxeles
    /// renderizados (la caja del camino, dentro de la página y recortada a píxeles enteros).
    pub from_pattern: bool,
    /// Posición en el orden de pintado de la página (recorrido de los objetos, formularios
    /// incluidos): mayor = pintado después. Compartida por imágenes y caminos de una página.
    pub z: usize,
}

/// Forma de un camino.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// Rectángulo relleno alineado a los ejes (ambos lados ≥ 1,5 pt).
    FilledRect,
    /// Segmento trazado, o rectángulo relleno con un lado < 1,5 pt.
    Line,
    /// Rectángulo alineado a los ejes con las esquinas redondeadas (4 tramos rectos y 4 curvas,
    /// un solo subcamino cerrado): casillas y recuadros de formulario.
    RoundedRect,
    /// Tramos rectos encadenados (un subcamino, ≥ 2 tramos) trazados: recuadros, marcos en L…
    Polyline,
    Other,
}

/// Camino vectorial (sin los rellenos con patrón, que salen como [`ImageObj`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PathObj {
    pub bbox: Rect,
    pub kind: PathKind,
    /// Solo si el camino se rellena.
    pub fill: Option<Rgba>,
    /// Solo si el camino se traza.
    pub stroke: Option<Rgba>,
    pub stroke_width: f32,
    /// Posición en el orden de pintado de la página (recorrido de los objetos, formularios
    /// incluidos): mayor = pintado después. Compartida por imágenes y caminos de una página.
    pub z: usize,
    /// Tramos rectos del camino en la página (`x0, y0, x1, y1`), incluido el que cierra cada
    /// subcamino; vacío si el camino tiene curvas.
    pub segments: Vec<(f32, f32, f32, f32)>,
}

/// Contenido de una página.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageContent {
    pub width: f32,
    pub height: f32,
    /// En el orden del flujo de texto del PDF.
    pub glyphs: Vec<Glyph>,
    /// En orden de pintado.
    pub images: Vec<ImageObj>,
    /// En orden de pintado.
    pub paths: Vec<PathObj>,
    /// Proporción de caracteres no blancos que no se pudieron leer (`U+FFFD`, `U+FFFE`,
    /// `U+FFFF`, `U+0000` o de control): fuentes con subconjunto y sin mapa Unicode. El uso privado (p. ej. viñetas de
    /// Symbol) sí cuenta como legible.
    pub unreadable_ratio: f32,
    /// Imágenes omitidas por no caber en el tope de píxeles (para avisar al usuario).
    pub skipped_images: usize,
}

/// Qué quitar de la copia de la página en [`PdfDoc::render_background`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BackgroundRemove {
    pub text: bool,
    /// Imágenes y caminos rellenos con patrón (los que [`PdfDoc::extract_page`] da como imagen).
    pub images: bool,
    /// Caminos de tipo [`PathKind::FilledRect`].
    pub filled_rects: bool,
}

/// Escala del render de un objeto con patrón (2 px por punto).
const PATTERN_SCALE: f32 = 2.0;
/// Holgura (px) al recortar un patrón a píxeles enteros: un borde a esta distancia de una
/// frontera de píxel cuenta como alineado con ella.
const PIXEL_EPS: f32 = 0.05;
/// Color que PDFium devuelve como relleno de un objeto pintado con un patrón.
const PATTERN_GREY: (u8, u8, u8) = (0xBF, 0xBF, 0xBF);
/// Lado mínimo de un rectángulo relleno; por debajo es una línea.
const LINE_MAX_SIDE: f32 = 1.5;
/// Tolerancia para considerar un lado alineado a los ejes.
const AXIS_EPS: f32 = 0.05;
/// Un ángulo a menos de esto (grados) de 0 es texto horizontal.
const ANGLE_EPS_DEG: f32 = 0.01;

/// Un candidato a patrón con los dos lados por debajo de esto se da por relleno liso sin renderizar.
const SMALL_CANDIDATE_PT: f32 = 20.0;
/// Máximo de candidatos a patrón que se renderizan por página; el resto se da por relleno liso.
const MAX_CANDIDATES_PER_PAGE: usize = 64;
/// Tolerancia (pt) para reconocer un rectángulo que se conserva en el fondo.
const KEEP_EPS: f32 = 0.05;
/// Margen con el que dos candidatos se consideran vecinos (y se renderizan por separado).
const OVERLAP_MARGIN_PT: f32 = 1.0;

impl PdfDoc<'_> {
    /// Glifos, imágenes y caminos de la página `index`, en el espacio de la página tal como se ve
    /// (CropBox y `/Rotate` aplicados, igual que en [`PdfDoc::render_page`]). Las imágenes que no
    /// caben en el tope de píxeles ([`MAX_RENDER_PIXELS`] cada una, el doble por página) se
    /// omiten.
    ///
    /// # Errors
    /// `Unsupported` si la página no existe; `EngineFailed`/`CorruptPdf` si PDFium falla.
    pub fn extract_page(&self, index: usize) -> SpResult<PageContent> {
        self.extract(index, Some(ImageBudget::default()), None)
    }

    /// Como [`PdfDoc::extract_page`], pero las imágenes que cubren al menos `share` de la página
    /// (p. ej. el propio escaneo, que se va a descartar) no se decodifican: salen con su caja y
    /// `png` vacío, y no cuentan en `skipped_images` ni en el tope de píxeles.
    ///
    /// # Errors
    /// Los mismos que [`PdfDoc::extract_page`].
    pub fn extract_page_skipping_covering(
        &self,
        index: usize,
        share: f32,
    ) -> SpResult<PageContent> {
        self.extract(index, Some(ImageBudget::default()), Some(share))
    }

    /// Como [`PdfDoc::extract_page`] pero sin imágenes: no decodifica ninguna ni renderiza
    /// patrones (para quien solo necesita texto y trazos, p. ej. PDF → Excel). Los rellenos que
    /// podrían ser un patrón (grandes y de color #BFBFBF o sin color) salen como
    /// [`PathKind::Other`] sin relleno; líneas y caminos pequeños, como con
    /// [`PdfDoc::extract_page`].
    ///
    /// # Errors
    /// Los mismos que [`PdfDoc::extract_page`].
    pub fn extract_page_without_images(&self, index: usize) -> SpResult<PageContent> {
        self.extract(index, None, None)
    }

    /// Solo los caracteres de la página `index`, como en [`PageContent::glyphs`]: no recorre
    /// imágenes ni caminos (para quien solo necesita el texto y su sitio).
    ///
    /// # Errors
    /// Los mismos que [`PdfDoc::extract_page`].
    pub fn page_glyphs(&self, index: usize) -> SpResult<Vec<Glyph>> {
        let page = self.page(index)?;
        let geom = PageGeom::of(&page);
        Ok(read_glyphs(&page, &geom)?.0)
    }

    /// `budget`: tope de píxeles de las imágenes que se decodifican; `None`, sin imágenes.
    /// `covering`: ver [`PdfDoc::extract_page_skipping_covering`].
    fn extract(
        &self,
        index: usize,
        mut budget: Option<ImageBudget>,
        covering: Option<f32>,
    ) -> SpResult<PageContent> {
        let with_images = budget.is_some();
        let page = self.page(index)?;
        let geom = PageGeom::of(&page);
        let (width, height) = (page.width().value, page.height().value);
        let (glyphs, unreadable_ratio) = read_glyphs(&page, &geom)?;

        let doc = &self.doc;
        let mut items: Vec<Item> = Vec::new();
        let mut skipped_images = 0;
        let mut candidates: Vec<(Vec<usize>, PathObj)> = Vec::new();
        scan(
            page.objects(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut |at, obj, forms| {
                match obj.object_type() {
                    PdfPageObjectType::XObjectForm => return Ok(true),
                    PdfPageObjectType::Image => {
                        let (Some(budget), Some(img)) = (budget.as_mut(), obj.as_image_object())
                        else {
                            return Ok(false);
                        };
                        let Ok(bbox) = page_bounds(obj, forms, &geom) else {
                            return Ok(false);
                        };
                        if covering.is_some_and(|s| bbox.share_of_page(width, height) >= s) {
                            items.push(Item::Image(ImageObj {
                                z: 0,
                                bbox,
                                png: Vec::new(),
                                from_pattern: false,
                            }));
                            return Ok(false);
                        }
                        // Las medidas salen de los metadatos, antes de decodificar nada.
                        let (Ok(w), Ok(h)) = (img.width(), img.height()) else {
                            return Ok(false);
                        };
                        let pixels = decode_pixels((w, h), &bbox);
                        if !budget.admit(pixels) {
                            skipped_images += 1;
                            tracing::debug!(
                                page = index,
                                pixels,
                                "imagen por encima del tope de píxeles: se omite"
                            );
                            return Ok(false);
                        }
                        // Una imagen que PDFium no sabe decodificar no tumba la página.
                        if let Ok(decoded) = img.get_processed_image(doc) {
                            items.push(Item::Image(ImageObj {
                                z: 0,
                                bbox,
                                png: encode_png(&decoded)?,
                                from_pattern: false,
                            }));
                        }
                    }
                    PdfPageObjectType::Path => {
                        if let Some(shape) = classify_path(obj, forms, &geom) {
                            if shape.maybe_pattern {
                                items.push(Item::Candidate(candidates.len()));
                                candidates.push((at.to_vec(), shape.path));
                            } else {
                                items.push(Item::Path(shape.path));
                            }
                        }
                    }
                    PdfPageObjectType::Shading => {
                        if let Ok(bbox) = page_bounds(obj, forms, &geom) {
                            items.push(Item::Path(PathObj {
                                z: 0,
                                bbox,
                                kind: PathKind::Other,
                                fill: None,
                                stroke: None,
                                stroke_width: 0.0,
                                segments: Vec::new(),
                            }));
                        }
                    }
                    PdfPageObjectType::Text | PdfPageObjectType::Unsupported => {}
                }
                Ok(false)
            },
        )?;
        drop(page);

        let mut resolved = if with_images {
            let resolved = self.resolve_candidates(index, (width, height), &candidates)?;
            self.remember_patterns(index, &candidates, &resolved);
            resolved
        } else {
            // Sin renderizar nada (ni guardar que «no son patrón»). Los que habría que renderizar
            // para saber qué son quedan sin relleno: el gris de PDFium no es su color.
            for (_, path) in &mut candidates {
                if !solid_without_render(path) {
                    path.fill = None;
                    path.kind = PathKind::Other;
                }
            }
            let page_rect = Rect {
                x0: 0.0,
                y0: 0.0,
                x1: width,
                y1: height,
            };
            candidates
                .iter()
                .map(|(_, p)| {
                    if p.bbox.intersects(&page_rect) {
                        Resolved::Solid
                    } else {
                        Resolved::Offpage
                    }
                })
                .collect()
        };
        let mut out = PageContent {
            width,
            height,
            glyphs,
            unreadable_ratio,
            skipped_images,
            ..PageContent::default()
        };
        // `items` está en orden de pintado: su posición es la `z` de cada imagen o camino.
        for (z, item) in items.into_iter().enumerate() {
            match item {
                Item::Image(img) => out.images.push(ImageObj { z, ..img }),
                Item::Path(p) => out.paths.push(PathObj { z, ..p }),
                Item::Candidate(i) => {
                    let path = &candidates[i].1;
                    match std::mem::replace(&mut resolved[i], Resolved::Offpage) {
                        Resolved::Pattern(img, bbox) => out.images.push(ImageObj {
                            z,
                            bbox,
                            png: encode_png(&DynamicImage::ImageRgba8(img))?,
                            from_pattern: true,
                        }),
                        Resolved::Solid => out.paths.push(PathObj { z, ..path.clone() }),
                        Resolved::Offpage => {}
                    }
                }
            }
        }
        Ok(out)
    }

    /// Renderiza una copia en memoria de la página `index` sin los objetos indicados en
    /// `remove` (`width_px` de ancho, alto proporcional). El documento original no se toca.
    ///
    /// Reutiliza los patrones ya confirmados por [`PdfDoc::extract_page`] para esa página.
    ///
    /// # Errors
    /// `Unsupported` si la página no existe o el ancho es 0; `TooLarge` si se supera
    /// [`MAX_RENDER_PIXELS`]; `EngineFailed` si PDFium falla.
    pub fn render_background(
        &self,
        index: usize,
        width_px: u32,
        remove: BackgroundRemove,
    ) -> SpResult<RgbaImage> {
        self.render_background_with(index, width_px, remove, false, &[])
    }

    /// Como [`PdfDoc::render_background`], pero sobre fondo transparente: lo quitado (y lo que la
    /// página no pinta) queda con alfa 0, para superponer el render a otras capas.
    ///
    /// # Errors
    /// Los mismos que [`PdfDoc::render_background`].
    ///
    /// Con `remove.filled_rects`, los rectángulos rellenos cuya caja coincide (±0,05 pt) con una de
    /// `keep_rects` se conservan en el render (quien llama los deja en esta capa para respetar el
    /// orden de pintado con lo que se pinta encima).
    pub fn render_background_transparent(
        &self,
        index: usize,
        width_px: u32,
        remove: BackgroundRemove,
        keep_rects: &[Rect],
    ) -> SpResult<RgbaImage> {
        self.render_background_with(index, width_px, remove, true, keep_rects)
    }

    fn render_background_with(
        &self,
        index: usize,
        width_px: u32,
        remove: BackgroundRemove,
        transparent: bool,
        keep_rects: &[Rect],
    ) -> SpResult<RgbaImage> {
        let kept = |b: &Rect| {
            keep_rects.iter().any(|k| {
                (k.x0 - b.x0).abs() <= KEEP_EPS
                    && (k.y0 - b.y0).abs() <= KEEP_EPS
                    && (k.x1 - b.x1).abs() <= KEEP_EPS
                    && (k.y1 - b.y1).abs() <= KEEP_EPS
            })
        };
        let geom = PageGeom::of(&self.page(index)?);
        // Los patrones hacen falta también con `filled_rects`, para no quitarlos como rectángulos.
        let patterns = if remove.images || remove.filled_rects {
            self.pattern_paths(index)?
        } else {
            Vec::new()
        };
        self.with_copy(
            index,
            &mut |at, obj, forms| {
                let drop_it = match obj.object_type() {
                    PdfPageObjectType::XObjectForm => return Ok(Visit::Descend),
                    PdfPageObjectType::Text => remove.text,
                    PdfPageObjectType::Image => remove.images,
                    PdfPageObjectType::Path if patterns.iter().any(|p| p.as_slice() == at) => {
                        remove.images
                    }
                    PdfPageObjectType::Path => {
                        remove.filled_rects
                            && classify_path(obj, forms, &geom).is_some_and(|s| {
                                s.path.kind == PathKind::FilledRect && !kept(&s.path.bbox)
                            })
                    }
                    PdfPageObjectType::Shading | PdfPageObjectType::Unsupported => false,
                };
                Ok(if drop_it { Visit::Remove } else { Visit::Keep })
            },
            |page| render_pdf_page(page, width_px, transparent),
        )
    }

    /// Copia la página `index` en un documento nuevo, quita lo que diga `visit` y llama a
    /// `then` con la copia. La copia se descarta al terminar.
    fn with_copy<T>(
        &self,
        index: usize,
        visit: &mut Pruner<'_>,
        then: impl FnOnce(&PdfPage<'_>) -> SpResult<T>,
    ) -> SpResult<T> {
        drop(self.page(index)?); // valida el índice con el mismo error que el resto
        let src = i32::try_from(index).map_err(engine_err)?;
        let mut tmp = self.service.pdfium.create_new_pdf().map_err(engine_err)?;
        tmp.pages_mut()
            .copy_page_from_document(&self.doc, src, 0)
            .map_err(engine_err)?;
        let mut page = tmp.pages().get(0).map_err(engine_err)?;
        // Sin regenerar el content stream en cada borrado: PDFium renderiza desde los objetos en
        // memoria, y esta copia se descarta al terminar.
        page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
        prune(page.objects_mut(), &mut Vec::new(), &mut Vec::new(), visit)?;
        then(&page)
    }

    /// Rutas de los caminos de la página `index` rellenos con un patrón de verdad (en caché por
    /// página tras la primera vez).
    fn pattern_paths(&self, index: usize) -> SpResult<Vec<Vec<usize>>> {
        if let Some(found) = self.patterns.borrow().get(&index) {
            return Ok(found.clone());
        }
        let page = self.page(index)?;
        let geom = PageGeom::of(&page);
        let size = (page.width().value, page.height().value);
        let mut candidates = Vec::new();
        scan(
            page.objects(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut |at, obj, forms| {
                Ok(match obj.object_type() {
                    PdfPageObjectType::XObjectForm => true,
                    PdfPageObjectType::Path => {
                        if let Some(s) = classify_path(obj, forms, &geom)
                            && s.maybe_pattern
                        {
                            candidates.push((at.to_vec(), s.path));
                        }
                        false
                    }
                    _ => false,
                })
            },
        )?;
        drop(page);
        let resolved = self.resolve_candidates(index, size, &candidates)?;
        Ok(self.remember_patterns(index, &candidates, &resolved))
    }

    /// Guarda en la caché las rutas de los candidatos que resultaron patrones y las devuelve.
    fn remember_patterns(
        &self,
        index: usize,
        candidates: &[(Vec<usize>, PathObj)],
        resolved: &[Resolved],
    ) -> Vec<Vec<usize>> {
        let found: Vec<Vec<usize>> = candidates
            .iter()
            .zip(resolved)
            .filter(|(_, r)| matches!(r, Resolved::Pattern(..)))
            .map(|((at, _), _)| at.clone())
            .collect();
        self.patterns.borrow_mut().insert(index, found.clone());
        found
    }

    /// Decide si cada candidato (camino con color #BFBFBF o sin color) es un patrón.
    ///
    /// Sin renderizar: fuera de la página → `Offpage`; líneas, candidatos pequeños y los que
    /// pasan del tope por página → `Solid`. El resto se renderiza solo en su región, a 2 px/pt,
    /// sobre una única copia de la página que solo conserva a los candidatos; los que se solapan
    /// con otro candidato se renderizan cada uno en su propia copia.
    fn resolve_candidates(
        &self,
        index: usize,
        (pw, ph): (f32, f32),
        candidates: &[(Vec<usize>, PathObj)],
    ) -> SpResult<Vec<Resolved>> {
        let page_rect = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: pw,
            y1: ph,
        };
        let mut out: Vec<Resolved> = Vec::with_capacity(candidates.len());
        let mut todo: Vec<usize> = Vec::new();
        let mut capped = 0usize;
        for (i, (_, path)) in candidates.iter().enumerate() {
            let b = path.bbox;
            out.push(if !b.intersects(&page_rect) {
                Resolved::Offpage
            } else if solid_without_render(path) {
                Resolved::Solid
            } else if todo.len() >= MAX_CANDIDATES_PER_PAGE {
                capped += 1;
                Resolved::Solid
            } else {
                todo.push(i);
                Resolved::Solid
            });
        }
        if capped > 0 {
            tracing::debug!(
                page = index,
                rendered = todo.len(),
                capped,
                "tope de candidatos a patrón por página: el resto se da por relleno liso"
            );
        }
        if todo.is_empty() {
            return Ok(out);
        }
        // Con 1 pt de margen: el recorte a píxeles enteros de un vecino que solo toca el borde
        // contaminaría la región.
        let overlaps = |i: usize| {
            let me = grow(candidates[i].1.bbox, OVERLAP_MARGIN_PT);
            todo.iter()
                .any(|&j| j != i && grow(candidates[j].1.bbox, OVERLAP_MARGIN_PT).intersects(&me))
        };
        let (alone, crowded): (Vec<usize>, Vec<usize>) = todo.iter().partition(|&&i| !overlaps(i));
        let decide = |region: Option<(RgbaImage, Rect)>, path: &PathObj| match region {
            None => Resolved::Offpage,
            Some((img, _)) if path.fill.is_some_and(|c| is_solid(&img, c)) => Resolved::Solid,
            Some((img, bbox)) => Resolved::Pattern(img, bbox),
        };
        if !alone.is_empty() {
            let keep: Vec<&[usize]> = todo.iter().map(|&i| candidates[i].0.as_slice()).collect();
            let imgs = self.with_copy(index, &mut |at, _, _| Ok(keep_only(&keep, at)), |page| {
                alone
                    .iter()
                    .map(|&i| render_region(page, (pw, ph), candidates[i].1.bbox))
                    .collect::<SpResult<Vec<_>>>()
            })?;
            for (&i, img) in alone.iter().zip(imgs) {
                out[i] = decide(img, &candidates[i].1);
            }
        }
        for &i in &crowded {
            let (at, path) = &candidates[i];
            let keep = [at.as_slice()];
            let img = self.with_copy(index, &mut |at, _, _| Ok(keep_only(&keep, at)), |page| {
                render_region(page, (pw, ph), path.bbox)
            })?;
            out[i] = decide(img, path);
        }
        Ok(out)
    }
}

/// Candidatos a patrón que se dan por relleno liso sin mirarlos: líneas y caminos pequeños.
pub(crate) fn solid_without_render(path: &PathObj) -> bool {
    path.kind == PathKind::Line
        || (path.bbox.width() < SMALL_CANDIDATE_PT && path.bbox.height() < SMALL_CANDIDATE_PT)
}

/// Píxeles que cuesta decodificar una imagen: los del original o, si son más, los de su tamaño
/// colocado (PDFium renderiza primero a la escala de su matriz, ~1 px/pt).
fn decode_pixels((w, h): (i32, i32), placed: &Rect) -> u64 {
    let side = |v: i32| u64::from(v.unsigned_abs());
    let source = side(w).saturating_mul(side(h));
    // `as` satura (y NaN da 0): es la intención.
    let shown = (f64::from(placed.width()) * f64::from(placed.height())) as u64;
    source.max(shown)
}

/// `r` ampliado `by` puntos por cada lado.
fn grow(r: Rect, by: f32) -> Rect {
    Rect {
        x0: r.x0 - by,
        y0: r.y0 - by,
        x1: r.x1 + by,
        y1: r.y1 + by,
    }
}

/// Conserva los objetos de `keep`, entra en los formularios que los contienen y quita el resto.
fn keep_only(keep: &[&[usize]], at: &[usize]) -> Visit {
    if keep.contains(&at) {
        Visit::Keep
    } else if keep.iter().any(|k| k.starts_with(at)) {
        Visit::Descend
    } else {
        Visit::Remove
    }
}

/// Píxeles enteros `[a, b)` de un intervalo en pt dentro de `0..max`, a `s` px/pt: hacia dentro
/// (los píxeles que el intervalo solo cubre en parte saldrían semitransparentes y dejarían un
/// borde lavado); hacia fuera si por dentro no queda ninguno. `None` si cae fuera.
fn pixel_span(lo: f32, hi: f32, s: f32, max: f32) -> Option<(i32, i32)> {
    let clamp = |v: f32| v.clamp(0.0, max) as i32;
    let inner = (
        clamp((lo * s - PIXEL_EPS).ceil()),
        clamp((hi * s + PIXEL_EPS).floor()),
    );
    let outer = (clamp((lo * s).floor()), clamp((hi * s).ceil()));
    [inner, outer].into_iter().find(|(a, b)| b > a)
}

/// Renderiza solo la región `bbox` (pt, espacio visible) de `page` a 2 px/pt (menos si la región
/// supera [`MAX_RENDER_PIXELS`]), con fondo transparente. Devuelve también la caja (pt) de los
/// píxeles renderizados (ver [`pixel_span`]); `None` si queda vacía.
fn render_region(
    page: &PdfPage<'_>,
    (pw, ph): (f32, f32),
    bbox: Rect,
) -> SpResult<Option<(RgbaImage, Rect)>> {
    let area = f64::from(bbox.width().max(1.0)) * f64::from(bbox.height().max(1.0));
    let max_scale = ((MAX_RENDER_PIXELS as f64) / area).sqrt() as f32 * 0.99;
    let scale = PATTERN_SCALE.min(max_scale);
    let full_w = (pw * scale).round().max(1.0);
    let full_h = (ph * scale).round().max(1.0);
    // El render escala por el ancho: los mismos px/pt en vertical.
    let s = full_w / pw.max(1.0);
    let (Some((x0, x1)), Some((y0, y1))) = (
        pixel_span(bbox.x0, bbox.x1, s, full_w),
        pixel_span(bbox.y0, bbox.y1, s, full_h),
    ) else {
        return Ok(None);
    };
    let mut bitmap =
        PdfBitmap::empty(x1 - x0, y1 - y0, PdfBitmapFormat::default()).map_err(engine_err)?;
    let config = PdfRenderConfig::new()
        .set_target_width(full_w as i32)
        .set_clear_color(PdfColor::new(255, 255, 255, 0))
        .set_origin(-x0, -y0);
    page.render_into_bitmap_with_config(&mut bitmap, &config)
        .map_err(engine_err)?;
    let img = bitmap.as_image().map_err(engine_err)?;
    let covered = Rect {
        x0: x0 as f32 / s,
        y0: y0 as f32 / s,
        x1: x1 as f32 / s,
        y1: y1 as f32 / s,
    };
    Ok(Some((img.into_rgba8(), covered)))
}

/// Resultado de un candidato a patrón.
enum Resolved {
    /// Patrón: su render, con fondo transparente, y la caja (pt) de esos píxeles.
    Pattern(RgbaImage, Rect),
    /// Relleno liso del color que dio PDFium.
    Solid,
    /// Fuera de la página: no se ve.
    Offpage,
}

/// `true` si el render (fondo transparente) es un relleno liso de color `c`: los píxeles opacos
/// son de ese color salvo un 2 %; los semitransparentes (bordes antialias) no cuentan. Un patrón
/// cuyo contenido no es ese gris (fotos, logotipos blancos con alfa…) no lo cumple.
///
/// Sin ningún píxel opaco se mira lo translúcido (alfa ≥ 16) con el mismo criterio: una imagen
/// en marca de agua (en el `_ppt`, alfa máx. 25) sigue siendo imagen y no un rectángulo gris.
/// Sin nada visible es liso: no hay imagen que conservar.
fn is_solid(img: &RgbaImage, c: Rgba) -> bool {
    let close = |a: u8, b: u8| a.abs_diff(b) <= 3;
    // [opacos, translúcidos] × [del color, de otro color]
    let mut counts = [[0usize; 2]; 2];
    for p in img.pixels() {
        let [r, g, b, a] = p.0;
        if a < 16 {
            continue;
        }
        let tier = usize::from(a <= 240);
        let other = usize::from(!(close(r, c.0) && close(g, c.1) && close(b, c.2)));
        counts[tier][other] += 1;
    }
    let [fill, other] = if counts[0] != [0, 0] {
        counts[0]
    } else {
        counts[1]
    };
    other * 50 <= fill + other
}

enum Item {
    Image(ImageObj),
    Path(PathObj),
    /// Índice en la lista de candidatos a patrón; se resuelve tras el recorrido.
    Candidate(usize),
}

/// Qué hacer con un objeto de la copia de la página.
enum Visit {
    Keep,
    /// Entrar en el formulario (solo tiene efecto en `XObjectForm`).
    Descend,
    Remove,
}

/// Visitante de solo lectura: (ruta de índices, objeto, matrices de los formularios que lo
/// contienen, de fuera hacia dentro) → `true` para entrar en el formulario.
type Scanner<'v> = dyn FnMut(&[usize], &PdfPageObject<'_>, &[PdfMatrix]) -> SpResult<bool> + 'v;

/// Visitante que puede borrar (solo sobre copias).
type Pruner<'v> = dyn FnMut(&[usize], &PdfPageObject<'_>, &[PdfMatrix]) -> SpResult<Visit> + 'v;

/// Recorre los objetos en orden de pintado sin modificar nada.
pub(crate) fn scan<'a, C>(
    objects: &C,
    at: &mut Vec<usize>,
    forms: &mut Vec<PdfMatrix>,
    visit: &mut Scanner<'_>,
) -> SpResult<()>
where
    C: PdfPageObjectsCommon<'a>,
{
    for i in 0..objects.len() {
        let obj = objects.get(i).map_err(engine_err)?;
        at.push(i);
        if visit(at, &obj, forms)?
            && let Some(form) = obj.as_x_object_form_object()
        {
            forms.push(form.matrix().map_err(engine_err)?);
            let res = scan(form, at, forms, visit);
            forms.pop();
            res?;
        }
        at.pop();
    }
    Ok(())
}

/// Recorre los objetos de una copia en orden **inverso** (los índices de los anteriores no
/// cambian al borrar), entrando en los formularios cuando el visitante lo pide.
fn prune<'a, C>(
    objects: &mut C,
    at: &mut Vec<usize>,
    forms: &mut Vec<PdfMatrix>,
    visit: &mut Pruner<'_>,
) -> SpResult<()>
where
    C: PdfPageObjectsCommon<'a>,
{
    for i in (0..objects.len()).rev() {
        let mut obj = objects.get(i).map_err(engine_err)?;
        at.push(i);
        match visit(at, &obj, forms)? {
            Visit::Keep => {}
            Visit::Remove => {
                // El objeto devuelto ya no pertenece a la página; al soltarlo se libera.
                drop(objects.remove_object(obj).map_err(engine_err)?);
            }
            Visit::Descend => {
                if let Some(form) = obj.as_x_object_form_object_mut() {
                    forms.push(form.matrix().map_err(engine_err)?);
                    let res = prune(form, at, forms, visit);
                    forms.pop();
                    res?;
                }
            }
        }
        at.pop();
    }
    Ok(())
}

/// Espacio de usuario de PDF → espacio visible de la página: se resta el origen de la CropBox
/// (recortada a la MediaBox, como hace PDFium), se aplica `/Rotate` y el origen pasa a
/// arriba-izquierda. Es el mismo espacio que el render.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageGeom {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    /// Cuartos de vuelta en sentido horario (0–3).
    quarter_turns: u8,
}

impl PageGeom {
    pub(crate) fn of(page: &PdfPage<'_>) -> Self {
        let edges = |r: PdfRect| {
            (
                r.left().value,
                r.bottom().value,
                r.right().value,
                r.top().value,
            )
        };
        let quarter_turns = match page.rotation() {
            Ok(PdfPageRenderRotation::Degrees90) => 1,
            Ok(PdfPageRenderRotation::Degrees180) => 2,
            Ok(PdfPageRenderRotation::Degrees270) => 3,
            Ok(PdfPageRenderRotation::None) | Err(_) => 0,
        };
        let boundaries = page.boundaries();
        // `FPDF_GetPageBoundingBox`: la caja que usa el render (CropBox ∩ MediaBox, con herencia
        // desde `/Pages`), sin girar. Las otras solo miran el diccionario de la página.
        let (x0, y0, x1, y1) = if let Ok(b) = boundaries.bounding() {
            edges(b.bounds)
        } else {
            let media = boundaries.media().ok().map(|b| edges(b.bounds));
            let crop = boundaries.crop().ok().map(|b| edges(b.bounds));
            match (crop, media) {
                (Some(c), Some(m)) => (c.0.max(m.0), c.1.max(m.1), c.2.min(m.2), c.3.min(m.3)),
                (Some(r), None) | (None, Some(r)) => r,
                (None, None) => {
                    // `width()`/`height()` ya vienen girados: se deshace el giro.
                    let (w, h) = (page.width().value, page.height().value);
                    if quarter_turns % 2 == 1 {
                        (0.0, 0.0, h, w)
                    } else {
                        (0.0, 0.0, w, h)
                    }
                }
            }
        };
        PageGeom {
            x0,
            y0,
            x1,
            y1,
            quarter_turns,
        }
    }

    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        match self.quarter_turns {
            1 => (y - self.y0, x - self.x0),
            2 => (self.x1 - x, y - self.y0),
            3 => (self.y1 - y, self.x1 - x),
            _ => (x - self.x0, self.y1 - y),
        }
    }

    /// Rectángulo de usuario (izquierda, abajo, derecha, arriba) → [`Rect`] visible.
    fn rect(&self, left: f32, bottom: f32, right: f32, top: f32) -> Rect {
        let (ax, ay) = self.point(left, bottom);
        let (bx, by) = self.point(right, top);
        Rect {
            x0: ax.min(bx),
            y0: ay.min(by),
            x1: ax.max(bx),
            y1: ay.max(by),
        }
    }

    /// Ángulo de un carácter en el espacio visible (grados en sentido antihorario, 0–360).
    ///
    /// `user_deg` es el de `FPDFText_GetCharAngle`, en sentido **horario** sobre el espacio de
    /// usuario; `/Rotate` gira la página también en sentido horario: se suman. Lo que queda a
    /// menos de [`ANGLE_EPS_DEG`] de horizontal (ruido de radianes a grados) es 0 exacto.
    fn angle(&self, user_deg: f32) -> f32 {
        let clockwise = user_deg + 90.0 * f32::from(self.quarter_turns);
        let deg = (-clockwise).rem_euclid(360.0);
        if !(ANGLE_EPS_DEG..=360.0 - ANGLE_EPS_DEG).contains(&deg) {
            0.0
        } else {
            deg
        }
    }
}

/// Cuenta de caracteres legibles e ilegibles de una página.
#[derive(Debug, Default)]
pub(crate) struct Legibility {
    counted: u32,
    unreadable: u32,
}

impl Legibility {
    /// Los blancos no cuentan.
    pub(crate) fn add(&mut self, ch: char, unreadable: bool) {
        if !ch.is_whitespace() {
            self.counted += 1;
            self.unreadable += u32::from(unreadable);
        }
    }

    pub(crate) fn ratio(&self) -> f32 {
        if self.counted == 0 {
            0.0
        } else {
            self.unreadable as f32 / self.counted as f32
        }
    }
}

/// Carácter del flujo de texto y si es ilegible (entonces es `U+FFFD`). `None` para los
/// espacios y saltos que PDFium deduce del flujo: la separación de palabras se hace luego con la
/// distancia real entre glifos.
pub(crate) fn decode_char(c: &PdfPageTextChar<'_>) -> Option<(char, bool)> {
    if c.is_generated().unwrap_or(false) {
        return None;
    }
    let code = c.unicode_value();
    // PDFium da U+0002 al guion de fin de línea (`is_hyphen`): es un «-» legible.
    if code == 0x02 && c.is_hyphen().unwrap_or(false) {
        return Some(('-', false));
    }
    if is_unreadable(code) {
        return Some(('\u{FFFD}', true));
    }
    Some((c.unicode_char().unwrap_or('\u{FFFD}'), false))
}

/// Lee los caracteres no generados de la página. Devuelve también la proporción ilegible.
fn read_glyphs(page: &PdfPage<'_>, geom: &PageGeom) -> SpResult<(Vec<Glyph>, f32)> {
    let text = page.text().map_err(engine_err)?;
    let chars = text.chars();
    let mut glyphs = Vec::with_capacity(chars.len());
    let mut legibility = Legibility::default();
    for c in chars.iter() {
        let Some((ch, bad)) = decode_char(&c) else {
            continue;
        };
        legibility.add(ch, bad);
        let size = effective_size(
            c.unscaled_font_size().value,
            c.matrix().ok().map(|m| [m.a(), m.b(), m.c(), m.d()]),
        );
        let origin = c.origin().ok().map(|(x, y)| (x.value, y.value));
        // Caja: la holgada; si falla, la ajustada; si no, una caja de alto `size` en el origen.
        // Solo la holgada trae métricas verticales de la fuente.
        let (bounds, has_font_metrics) = match c.loose_bounds() {
            Ok(b) => (Some(b), true),
            Err(_) => (c.tight_bounds().ok(), false),
        };
        let Some((l, b, r, t)) = bounds
            .map(|b| {
                (
                    b.left().value,
                    b.bottom().value,
                    b.right().value,
                    b.top().value,
                )
            })
            .or_else(|| origin.map(|(x, y)| (x, y, x, y + size)))
        else {
            continue;
        };
        let loose = geom.rect(l, b, r, t);
        let baseline = origin.map_or(loose.y1, |(x, y)| geom.point(x, y).1);
        let rotation_deg = geom.angle(c.angle_degrees().unwrap_or(0.0));
        let bbox = line_box(loose, baseline, size, rotation_deg, has_font_metrics);
        let font = strip_subset_prefix(&c.font_name()).to_owned();
        let lower = font.to_ascii_lowercase();
        let bold = ["bold", "black", "heavy"].iter().any(|k| lower.contains(k))
            || c.font_weight().is_some_and(|w| weight_value(w) >= 600)
            || c.font_is_bold_reenforced();
        let italic = c.font_is_italic() || lower.contains("italic") || lower.contains("oblique");
        glyphs.push(Glyph {
            ch,
            bbox,
            baseline,
            font,
            size,
            bold,
            italic,
            color: c.fill_color().map_or(Rgba(0, 0, 0, 255), Rgba::from),
            rotation_deg,
        });
    }
    Ok((glyphs, legibility.ratio()))
}

/// Tamaño de letra efectivo: el nominal por la altura que la matriz `[a, b, c, d]` del carácter
/// da al em **perpendicular a la línea base**, `|a·d − b·c| / hypot(a, b)` (si la línea base
/// degenera, la longitud de `(c, d)`). Así la cizalla de una cursiva sintética no agranda la
/// letra; `matrix.d` solo (como hace `scaled_font_size`) da 0 en texto girado 90° y negativo en
/// texto espejado. Sin matriz, el nominal. Siempre finito y no negativo.
fn effective_size(unscaled: f32, matrix: Option<[f32; 4]>) -> f32 {
    let scale = matrix.map_or(1.0, |[a, b, c, d]| {
        let baseline = a.hypot(b);
        if baseline == 0.0 {
            c.hypot(d)
        } else {
            (a * d - b * c).abs() / baseline
        }
    });
    let size = unscaled.abs() * scale;
    if size.is_finite() { size } else { 0.0 }
}

/// Alto de caja (ascendente + descendente, en em) fuera del cual las métricas de la fuente se
/// consideran falsas (p. ej. Carlito declara 2,048 em en su FontDescriptor).
const PLAUSIBLE_EM: (f32, f32) = (0.5, 1.3);
/// Ascendente y descendente por defecto, en em, cuando las de la fuente no son creíbles.
const DEFAULT_ASCENT: f32 = 0.8;
const DEFAULT_DESCENT: f32 = 0.2;

/// Caja de línea de un glifo horizontal: `x` de la caja holgada y, en vertical, el ascendente y
/// el descendente de la fuente si son creíbles y vienen de la caja holgada (`has_font_metrics`), o
/// 0,8/0,2 em si no. Los glifos girados se quedan con la caja que haya.
fn line_box(
    loose: Rect,
    baseline: f32,
    size: f32,
    rotation_deg: f32,
    has_font_metrics: bool,
) -> Rect {
    let r = rotation_deg.rem_euclid(360.0);
    if size <= 0.0 || (r > 1.0 && r < 359.0) {
        return loose;
    }
    let mut ascent = (baseline - loose.y0) / size;
    let mut descent = (loose.y1 - baseline) / size;
    let em = ascent + descent;
    if !has_font_metrics
        || !(PLAUSIBLE_EM.0..=PLAUSIBLE_EM.1).contains(&em)
        || ascent <= 0.0
        || descent < 0.0
    {
        ascent = DEFAULT_ASCENT;
        descent = DEFAULT_DESCENT;
    }
    Rect {
        x0: loose.x0,
        y0: baseline - ascent * size,
        x1: loose.x1,
        y1: baseline + descent * size,
    }
}

/// U+FFFD, los no-caracteres U+FFFE y U+FFFF (no son XML válido), U+0000 o control < 0x20 salvo
/// tabulador y saltos. El uso privado es legible.
fn is_unreadable(code: u32) -> bool {
    matches!(code, 0xFFFD..=0xFFFF) || (code < 0x20 && !matches!(code, 0x09 | 0x0A | 0x0D))
}

/// Quita el prefijo de subconjunto `ABCDEF+` (seis mayúsculas y `+`).
fn strip_subset_prefix(name: &str) -> &str {
    let b = name.as_bytes();
    if b.len() > 7 && b[6] == b'+' && b[..6].iter().all(u8::is_ascii_uppercase) {
        &name[7..]
    } else {
        name
    }
}

fn weight_value(w: PdfFontWeight) -> u32 {
    match w {
        PdfFontWeight::Weight100 => 100,
        PdfFontWeight::Weight200 => 200,
        PdfFontWeight::Weight300 => 300,
        PdfFontWeight::Weight400Normal => 400,
        PdfFontWeight::Weight500 => 500,
        PdfFontWeight::Weight600 => 600,
        PdfFontWeight::Weight700Bold => 700,
        PdfFontWeight::Weight800 => 800,
        PdfFontWeight::Weight900 => 900,
        PdfFontWeight::Custom(v) => v,
    }
}

/// Bounds del objeto en el espacio visible de la página.
pub(crate) fn page_bounds(
    obj: &PdfPageObject<'_>,
    forms: &[PdfMatrix],
    geom: &PageGeom,
) -> SpResult<Rect> {
    let mut q = obj.bounds().map_err(engine_err)?;
    // Matrices de los formularios, de dentro hacia fuera.
    for m in forms.iter().rev() {
        q = q.transform(*m);
    }
    Ok(geom.rect(
        q.left().value,
        q.bottom().value,
        q.right().value,
        q.top().value,
    ))
}

/// Rectángulo de esquinas redondeadas: 4 curvas de Bézier (3 puntos cada una) y 4 tramos rectos
/// no nulos, 2 horizontales y 2 verticales (tolerancia 0,5 pt).
fn is_rounded_rect(straight: &[(f32, f32, f32, f32)], curve_points: u32) -> bool {
    const TOL: f32 = 0.5;
    let sides: Vec<_> = straight
        .iter()
        .filter(|(x0, y0, x1, y1)| (x1 - x0).abs() > TOL || (y1 - y0).abs() > TOL)
        .collect();
    let horizontal = sides
        .iter()
        .filter(|(_, y0, _, y1)| (y1 - y0).abs() <= TOL)
        .count();
    let vertical = sides
        .iter()
        .filter(|(x0, _, x1, _)| (x1 - x0).abs() <= TOL)
        .count();
    curve_points == 12 && sides.len() == 4 && horizontal == 2 && vertical == 2
}

pub(crate) struct Shape {
    pub(crate) path: PathObj,
    /// El relleno puede ser un patrón: PDFium no da su color o da el gris `#BFBFBF` que pone a
    /// los rellenos con patrón. Hay que confirmarlo renderizando el objeto.
    pub(crate) maybe_pattern: bool,
}

/// Clasifica un camino. `None` si no es un camino o PDFium no da sus datos.
pub(crate) fn classify_path(
    obj: &PdfPageObject<'_>,
    forms: &[PdfMatrix],
    geom: &PageGeom,
) -> Option<Shape> {
    let path = obj.as_path_object()?;
    let bbox = page_bounds(obj, forms, geom).ok()?;
    let filled = path.fill_mode().ok()? != PdfPathFillMode::None;
    let stroked = path.is_stroked().unwrap_or(false);
    let fill = if filled {
        obj.fill_color().ok().map(Rgba::from)
    } else {
        None
    };
    let maybe_pattern = filled && fill.is_none_or(|c| (c.0, c.1, c.2) == PATTERN_GREY);
    let stroke = if stroked {
        obj.stroke_color().ok().map(Rgba::from)
    } else {
        None
    };

    let matrix = obj.matrix().ok()?;
    let segments = path.segments();
    let mut points: Vec<(f32, f32)> = Vec::with_capacity(segments.len() as usize);
    let mut straight: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut moves = 0u32;
    let mut curve_points = 0u32;
    let mut unknown = false;
    let mut closed = false;
    let (mut cur, mut start) = ((0.0_f32, 0.0_f32), (0.0_f32, 0.0_f32));
    for seg in segments.iter() {
        let (x, y) = seg.point();
        let (mut x, mut y) = matrix.apply_to_points(x, y);
        for m in forms.iter().rev() {
            (x, y) = m.apply_to_points(x, y);
        }
        // Los giros de `/Rotate` son de 90°: conservan la alineación con los ejes.
        let pt = geom.point(x.value, y.value);
        match seg.segment_type() {
            PdfPathSegmentType::MoveTo => {
                moves += 1;
                start = pt;
            }
            PdfPathSegmentType::LineTo => straight.push((cur.0, cur.1, pt.0, pt.1)),
            PdfPathSegmentType::BezierTo => curve_points += 1,
            PdfPathSegmentType::Unknown => unknown = true,
        }
        cur = pt;
        if seg.is_close() {
            closed = true;
            if (cur.0 - start.0).abs() > f32::EPSILON || (cur.1 - start.1).abs() > f32::EPSILON {
                straight.push((cur.0, cur.1, start.0, start.1));
            }
            cur = start;
        }
        points.push(pt);
    }
    let curved = curve_points > 0 || unknown;
    let simple = !curved && moves == 1;
    let kind = if filled && simple && is_axis_rect(&points) {
        if bbox.width().min(bbox.height()) < LINE_MAX_SIDE {
            PathKind::Line
        } else {
            PathKind::FilledRect
        }
    } else if stroked && simple && points.len() == 2 {
        PathKind::Line
    } else if !unknown && moves == 1 && closed && is_rounded_rect(&straight, curve_points) {
        PathKind::RoundedRect
    } else if stroked && simple && straight.len() >= 2 {
        PathKind::Polyline
    } else {
        PathKind::Other
    };
    if curved {
        straight.clear();
    }
    let stroke_width = if stroked {
        obj.stroke_width().map_or(0.0, |w: PdfPoints| w.value)
    } else {
        0.0
    };
    Some(Shape {
        path: PathObj {
            z: 0,
            bbox,
            kind,
            fill,
            stroke,
            stroke_width,
            segments: straight,
        },
        maybe_pattern,
    })
}

/// 4 vértices (o 5 con el cierre repetido) y todos los lados horizontales o verticales.
fn is_axis_rect(points: &[(f32, f32)]) -> bool {
    let near =
        |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < AXIS_EPS && (a.1 - b.1).abs() < AXIS_EPS;
    let pts = match points.len() {
        4 => points,
        5 if near(points[0], points[4]) => &points[..4],
        _ => return false,
    };
    (0..pts.len()).all(|i| {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        (a.0 - b.0).abs() < AXIS_EPS || (a.1 - b.1).abs() < AXIS_EPS
    })
}

fn encode_png(img: &DynamicImage) -> SpResult<Vec<u8>> {
    let mut buf = Vec::new();
    img.write_with_encoder(PngEncoder::new(&mut buf))
        .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, format!("{e:?}")))?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn line_box_forces_default_metrics_without_loose_bounds() {
        // Caja ajustada de una «x»: 0,5 em sobre la base, creíble pero no es la caja de línea.
        let tight = Rect {
            x0: 10.0,
            y0: 95.0,
            x1: 15.0,
            y1: 100.0,
        };
        let b = line_box(tight, 100.0, 10.0, 0.0, false);
        assert_eq!((b.x0, b.y0, b.x1, b.y1), (10.0, 92.0, 15.0, 102.0));
        // Con caja holgada y métricas creíbles (0,9 + 0,2 em) se respetan.
        let loose = Rect {
            x0: 10.0,
            y0: 91.0,
            x1: 15.0,
            y1: 102.0,
        };
        assert_eq!(line_box(loose, 100.0, 10.0, 0.0, true), loose);
    }

    #[test]
    fn subset_prefix_is_stripped_only_when_well_formed() {
        assert_eq!(strip_subset_prefix("BAAAAA+Carlito-Bold"), "Carlito-Bold");
        assert_eq!(strip_subset_prefix("Carlito"), "Carlito");
        assert_eq!(strip_subset_prefix("ABCDE+Arial"), "ABCDE+Arial");
        assert_eq!(strip_subset_prefix("abcdef+Arial"), "abcdef+Arial");
        assert_eq!(strip_subset_prefix("ABCDEF+"), "ABCDEF+");
    }

    #[test]
    fn unreadable_codes() {
        assert!(is_unreadable(0xFFFD));
        assert!(is_unreadable(0));
        assert!(is_unreadable(0x02));
        assert!(!is_unreadable(0x09) && !is_unreadable(0x0A) && !is_unreadable(0x0D));
        assert!(!is_unreadable(u32::from('a')));
        // Uso privado (viñeta de Symbol): legible.
        assert!(!is_unreadable(0xF0B7));
    }

    /// PDF de una página de 100 × 100 pt con dos imágenes grises de 4 × 4 px, un rectángulo
    /// #BFBFBF grande (candidato a patrón) y texto.
    fn two_images_pdf() -> (tempfile::TempDir, std::path::PathBuf) {
        use lopdf::{Dictionary, Document, Object, Stream, dictionary};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let image = |doc: &mut Document| {
            doc.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Image", "Width" => 4, "Height" => 4,
                    "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
                },
                vec![0u8; 16],
            ))
        };
        let (a, b) = (image(&mut doc), image(&mut doc));
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        });
        let content = doc.add_object(Stream::new(
            Dictionary::new(),
            b"q 4 0 0 4 10 10 cm /A Do Q q 4 0 0 4 20 20 cm /B Do Q               0.749 0.749 0.749 rg 30 30 50 40 re f 0 g BT /F1 10 Tf 10 90 Td (x) Tj ET"
                .to_vec(),
        ));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
            "Resources" => dictionary! {
                "Font" => dictionary! { "F1" => font },
                "XObject" => dictionary! { "A" => a, "B" => b },
            },
        });
        let pages = dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 };
        doc.objects.insert(pages_id, Object::Dictionary(pages));
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.pdf");
        doc.save(&path).unwrap();
        (dir, path)
    }

    #[test]
    fn images_beyond_the_pixel_budget_are_not_decoded() {
        let (_dir, path) = two_images_pdf();
        let svc = crate::test_service();
        let doc = svc.open(&path, None).unwrap();
        let count = |per_image, left| {
            let budget = ImageBudget { per_image, left };
            doc.extract(0, Some(budget), None).unwrap().images.len()
        };
        assert_eq!(count(16, 32), 2);
        assert_eq!(count(15, 1_000), 0, "cada imagen supera su tope");
        let skipped = |per_image, left| {
            let budget = ImageBudget { per_image, left };
            doc.extract(0, Some(budget), None).unwrap().skipped_images
        };
        assert_eq!(
            (skipped(16, 32), skipped(16, 31), skipped(15, 1_000)),
            (0, 1, 2)
        );
        assert_eq!(
            count(16, 31),
            1,
            "la segunda no cabe en el tope de la página"
        );
        assert_eq!(doc.extract_page(0).unwrap().images.len(), 2);
    }

    #[test]
    fn image_budget_counts_the_larger_of_source_and_placed_pixels() {
        let mut b = ImageBudget {
            per_image: 100,
            left: 150,
        };
        assert!(!b.admit(101), "por encima del tope por imagen");
        assert!(b.admit(100));
        assert!(!b.admit(51), "supera lo que queda de la página");
        assert!(b.admit(50));
        assert!(!b.admit(1));
    }

    #[test]
    fn extraction_without_images_keeps_text_and_paths() {
        let (_dir, path) = two_images_pdf();
        let svc = crate::test_service();
        let doc = svc.open(&path, None).unwrap();
        let p = doc.extract_page_without_images(0).unwrap();
        assert!(p.images.is_empty(), "{}", p.images.len());
        assert_eq!(p.glyphs.len(), 1);
        assert_eq!(
            p.skipped_images, 0,
            "no pedirlas no es omitirlas por grandes"
        );
        assert_eq!(p.paths.len(), 1, "{:?}", p.paths);
        // Sin renderizar no se sabe si el relleno #BFBFBF es un patrón: no se le da ese gris.
        assert_eq!((p.paths[0].kind, p.paths[0].fill), (PathKind::Other, None));
        assert!(doc.patterns.borrow().is_empty(), "sin renders de patrón");
        let rendered = doc.extract_page(0).unwrap();
        assert_eq!(rendered.paths[0].kind, PathKind::FilledRect);
    }

    #[test]
    fn noncharacters_are_unreadable() {
        assert!(is_unreadable(0xFFFE));
        assert!(is_unreadable(0xFFFF));
        assert!(!is_unreadable(0xFFFC) && !is_unreadable(0x1_0000));
    }

    #[test]
    fn effective_size_is_the_em_height_across_the_baseline() {
        let size = |unscaled, m| effective_size(unscaled, Some(m));
        assert_eq!(size(20.0, [1.0, 0.0, 0.0, 1.0]), 20.0);
        // Girado 90°, espejado y con tamaño negativo.
        assert_eq!(size(20.0, [0.0, 1.0, -1.0, 0.0]), 20.0);
        assert_eq!(size(20.0, [1.0, 0.0, 0.0, -1.0]), 20.0);
        assert_eq!(size(-20.0, [2.0, 0.0, 0.0, 2.0]), 40.0);
        // Cursiva sintética: la cizalla no cuenta.
        assert_eq!(size(11.0, [1.0, 0.0, 0.333, 1.0]), 11.0);
        // Línea base degenerada: longitud de (c, d).
        assert_eq!(size(10.0, [0.0, 0.0, 3.0, 4.0]), 50.0);
        assert_eq!(effective_size(12.0, None), 12.0);
        assert_eq!(size(12.0, [f32::NAN, 0.0, 0.0, 1.0]), 0.0);
        assert_eq!(size(f32::INFINITY, [1.0, 0.0, 0.0, 1.0]), 0.0);
    }

    #[test]
    fn unreadable_ratio_counts_non_blank_characters() {
        let mut l = Legibility::default();
        assert_eq!(l.ratio(), 0.0);
        for ch in "abcdefghi".chars() {
            l.add(ch, false);
        }
        l.add(' ', false);
        l.add('\u{FFFD}', true);
        assert!((l.ratio() - 0.1).abs() < 1e-6, "{}", l.ratio());
        // Más del 5 %: es lo que dispara el aviso de OCR.
        l.add('\u{FFFD}', true);
        assert!(l.ratio() > 0.05);
    }

    #[test]
    fn page_geometry_applies_crop_origin_and_rotation() {
        let g = |quarter_turns| PageGeom {
            x0: 100.0,
            y0: 50.0,
            x1: 400.0,
            y1: 250.0,
            quarter_turns,
        };
        // Esquina superior izquierda del recorte, en cada giro.
        assert_eq!(g(0).point(100.0, 250.0), (0.0, 0.0));
        assert_eq!(g(1).point(100.0, 50.0), (0.0, 0.0));
        assert_eq!(g(2).point(400.0, 50.0), (0.0, 0.0));
        assert_eq!(g(3).point(400.0, 250.0), (0.0, 0.0));
        assert_eq!(g(1).point(100.0, 250.0), (200.0, 0.0));
        assert_eq!(g(0).angle(0.0), 0.0);
        assert_eq!(g(1).angle(0.0), 270.0);
        // PDFium mide en sentido horario: 270 es «girado 90° en sentido antihorario».
        assert_eq!(g(0).angle(270.0), 90.0);
        assert_eq!(g(1).angle(270.0), 0.0);
        assert_eq!(g(1).angle(270.000_03), 0.0);
    }

    #[test]
    fn solid_unless_opaque_pixels_of_another_colour() {
        let grey = Rgba(191, 191, 191, 255);
        let img = |px: [u8; 4]| RgbaImage::from_pixel(4, 4, image::Rgba(px));
        // Nada visible (patrón transparente o vacío): no hay imagen que conservar.
        assert!(is_solid(&img([0, 0, 0, 0]), grey));
        // Solo translúcido y de otro color (marca de agua): es imagen.
        assert!(!is_solid(&img([30, 60, 90, 25]), grey));
        // Solo translúcido y del color del relleno: liso.
        assert!(is_solid(&img([191, 191, 191, 128]), grey));
        assert!(is_solid(&img([191, 191, 191, 255]), grey));
        assert!(!is_solid(&img([255, 255, 255, 255]), grey));
    }

    #[test]
    fn axis_rect_detection() {
        let r = [(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (0.0, 5.0)];
        assert!(is_axis_rect(&r));
        let closed = [(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (0.0, 5.0), (0.0, 0.0)];
        assert!(is_axis_rect(&closed));
        let rhombus = [(5.0, 0.0), (10.0, 5.0), (5.0, 10.0), (0.0, 5.0)];
        assert!(!is_axis_rect(&rhombus));
        assert!(!is_axis_rect(&r[..3]));
    }
}
