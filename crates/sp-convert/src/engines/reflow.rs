//! Motor propio PDF → Office (`EngineId::Reflow`): extrae el contenido de cada página con
//! PDFium, lo analiza (`sp-reflow`) y lo escribe con los escritores OOXML (`sp-ooxml`).
//!
//! PDF → Excel (una hoja por página), PDF → PowerPoint (una diapositiva por página) y PDF → Word
//! (párrafos que fluyen, a partir del análisis de todo el documento).
//!
//! Con la opción `ocr`, las páginas sin texto útil ([`sp_pdf::PageTextInfo::needs_ocr`]) se leen
//! con un [`Recognizer`] y entran en los mismos análisis como glifos sintéticos; el tiempo límite
//! de la tarea pasa a ser el de cada página. Nunca con PDF cifrados.

use super::image::copy_into;
use super::ocr::{OcrTally, READ_SHARE, open_unprotected, page_options, recognize_page, usable};
use crate::{Availability, ConversionEngine, ConvertRequest, EngineId, Format};
use image::{DynamicImage, ImageFormat, RgbImage, imageops};
use serde::Deserialize;
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace, create_output};
use sp_ocr::{
    RecognizeOptions, Recognized, Recognizer, SCAN_COVERAGE, erase_words, synthetic_page,
};
use sp_ooxml::{
    FontChoice, PageStats, PptxWriter, SlideModel, fonts_used, sheet_model, slide_model,
    write_docx_fixed, write_xlsx,
};
use sp_pdf::{PageContent, PdfDoc, PdfService};
use sp_reflow::{DocumentAnalyzer, blocks, lines, words};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Aviso cuando alguna página tiene demasiados caracteres ilegibles.
const UNREADABLE_NOTICE: &str = "Parte del texto no se pudo leer; prueba con OCR.";
/// Aviso cuando alguna celda superó el tope de Excel (32 767 caracteres) y se recortó.
const TRUNCATED_NOTICE: &str = "Una celda era demasiado larga para Excel y se recortó.";
/// Aviso cuando alguna imagen no cupo en el tope de píxeles y no llegó al documento.
const SKIPPED_IMAGES_NOTICE: &str = "Se omitieron imágenes demasiado grandes.";
/// Aviso cuando alguna fuente del PDF se cambió por otra o no está instalada.
const FONTS_NOTICE: &str =
    "Algunas fuentes del PDF no están en este equipo y se sustituyeron por otras parecidas.";
/// Proporción de caracteres ilegibles de una página por encima de la cual se avisa.
const UNREADABLE_MAX: f32 = 0.05;
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ReflowOptions {
    password: Option<String>,
    /// Leer con OCR las páginas sin texto útil.
    ocr: bool,
    /// Códigos de idioma para el OCR (ver [`parse_langs`]).
    ocr_langs: Option<serde_json::Value>,
}

/// ¿Está instalada esta familia de fuente? (ver `sp_office::installed_fonts`).
pub type FontCheck = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Motor propio PDF → Office sobre su propio [`PdfService`] (como `ImageEngine`): abre el
/// documento dentro de `convert`, en el hilo de la cola de tareas.
pub struct ReflowEngine {
    pdf: Arc<PdfService>,
    ocr: Option<Arc<dyn Recognizer>>,
    /// Sin comprobación, solo se avisa de las fuentes que se sustituyen a propósito.
    font_check: Option<FontCheck>,
}

impl ReflowEngine {
    pub fn new(pdf: Arc<PdfService>) -> Self {
        Self {
            pdf,
            ocr: None,
            font_check: None,
        }
    }

    /// Comprueba con `check` que las fuentes que escribe PDF → Word estén instaladas.
    #[must_use]
    pub fn with_font_check(mut self, check: FontCheck) -> Self {
        self.font_check = Some(check);
        self
    }

    /// Habilita la opción `ocr` con `recognizer`; sin él, pedirla es `EngineUnavailable`.
    #[must_use]
    pub fn with_ocr(mut self, recognizer: Arc<dyn Recognizer>) -> Self {
        self.ocr = Some(recognizer);
        self
    }

    /// Lo que hace falta para el OCR de una tarea, si lo pide. Cada página tiene como plazo el
    /// tiempo límite de la tarea.
    fn ocr_run(&self, opts: &ReflowOptions, ctx: &JobCtx) -> SpResult<Option<OcrRun<'_>>> {
        if !opts.ocr {
            return Ok(None);
        }
        Ok(Some(OcrRun {
            recognizer: usable(self.ocr.as_deref())?,
            options: page_options(opts.ocr_langs.as_ref(), false, ctx)?,
            tally: OcrTally::default(),
        }))
    }

    /// Abre el documento. Con OCR, los cifrados se rechazan, se haya dado contraseña o no.
    fn open(&self, path: &Path, opts: &ReflowOptions) -> SpResult<PdfDoc<'_>> {
        if opts.ocr {
            open_unprotected(&self.pdf, path)
        } else {
            self.pdf.open(path, opts.password.as_deref())
        }
    }
}

fn unsupported(detail: &str) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, detail)
}

/// `true` si la página tiene al menos un carácter real que no sea blanco (los espacios que
/// PDFium inventa ya no llegan como glifos).
fn has_text(page: &PageContent) -> bool {
    page.glyphs.iter().any(|g| !g.ch.is_whitespace())
}

/// Aviso de fuentes si alguna se sustituyó o `installed` dice que no está.
fn font_notice(used: &[FontChoice], installed: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    used.iter()
        .any(|f| f.substituted || !installed(&f.family))
        .then_some(FONTS_NOTICE)
}

/// Aviso de OCR si alguna página supera el 5 % de caracteres ilegibles.
fn unreadable_notice(ratios: impl IntoIterator<Item = f32>) -> Option<&'static str> {
    ratios
        .into_iter()
        .any(|r| r > UNREADABLE_MAX)
        .then_some(UNREADABLE_NOTICE)
}

/// Lo que se recoge al leer las páginas.
struct Pages {
    /// Proporción de caracteres ilegibles de cada página.
    ratios: Vec<f32>,
    /// Imágenes omitidas por demasiado grandes en todo el documento.
    skipped_images: usize,
}

impl Pages {
    /// Avisos de las imágenes que faltan en el resultado (formatos que las llevan).
    fn image_notices(&self) -> Vec<&'static str> {
        (self.skipped_images > 0)
            .then_some(SKIPPED_IMAGES_NOTICE)
            .into_iter()
            .collect()
    }
}

/// Resultado de escribir el archivo de trabajo.
struct Written {
    /// Proporción de caracteres ilegibles de cada página.
    ratios: Vec<f32>,
    /// Avisos propios del formato.
    notices: Vec<&'static str>,
}

/// De dónde sale el contenido de una página.
enum Source {
    /// El del propio PDF.
    Native(PageContent),
    /// Reconocido con OCR. `background_png` es la página con las palabras tapadas; vacío si el
    /// formato no lleva fondo.
    Ocr {
        content: PageContent,
        background_png: Vec<u8>,
    },
}

impl Source {
    fn content(&self) -> &PageContent {
        match self {
            Source::Native(content) | Source::Ocr { content, .. } => content,
        }
    }

    fn into_content(self) -> PageContent {
        match self {
            Source::Native(content) | Source::Ocr { content, .. } => content,
        }
    }
}

/// Qué necesita de cada página el formato de salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wants {
    /// Excel: texto y trazos (ni se decodifican imágenes ni se renderizan patrones).
    Text,
    /// Word: también las imágenes.
    Images,
    /// PowerPoint: las imágenes de las páginas digitales y un fondo para las escaneadas.
    Background,
}

/// OCR de una conversión y lo que ha ido pasando.
struct OcrRun<'a> {
    recognizer: &'a dyn Recognizer,
    options: RecognizeOptions,
    tally: OcrTally,
}

/// Lee las páginas de un documento, con OCR las que no tengan texto útil (si se pidió).
struct PageReader<'a> {
    doc: PdfDoc<'a>,
    total: usize,
    ctx: &'a JobCtx,
    ocr: Option<OcrRun<'a>>,
}

impl PageReader<'_> {
    fn read(&mut self, i: usize, wants: Wants) -> SpResult<Source> {
        if self.ocr.is_some()
            && self.doc.page_text_info(i)?.needs_ocr()
            && let Some(source) = self.recognize(i, wants)?
        {
            return Ok(source);
        }
        self.native(i, wants).map(Source::Native)
    }

    fn native(&self, i: usize, wants: Wants) -> SpResult<PageContent> {
        match wants {
            Wants::Text => self.doc.extract_page_without_images(i),
            Wants::Images | Wants::Background => self.doc.extract_page(i),
        }
    }

    /// La página `i` leída con OCR; `None` si no se reconoció ninguna palabra útil, para que se
    /// conserve lo que la página ya tenía (p. ej. una foto sin texto).
    fn recognize(&mut self, i: usize, wants: Wants) -> SpResult<Option<Source>> {
        let Some(run) = self.ocr.as_mut() else {
            return Ok(None);
        };
        let (recognized, width_px) = recognize_page(
            &self.doc,
            i,
            self.total,
            run.recognizer,
            &run.options,
            self.ctx,
        )?;
        if !run.tally.record(&recognized) {
            return Ok(None);
        }
        // Solo Word lleva las imágenes de una página escaneada: en PowerPoint ya van en el fondo.
        let (images, skipped) = match wants {
            Wants::Images => {
                // El escaneo se descarta: ni se decodifica.
                let page = self.doc.extract_page_skipping_covering(i, SCAN_COVERAGE)?;
                (page.images, page.skipped_images)
            }
            Wants::Text | Wants::Background => (Vec::new(), 0),
        };
        let mut content = synthetic_page(&recognized, images);
        content.skipped_images += skipped;
        let background_png = match wants {
            Wants::Background => erased_background(&self.doc, i, width_px, &recognized)?,
            Wants::Text | Wants::Images => Vec::new(),
        };
        Ok(Some(Source::Ocr {
            content,
            background_png,
        }))
    }
}

/// PNG de la página `i` a `width_px` de ancho (el de la imagen reconocida), puesta derecha y con
/// las palabras tapadas.
fn erased_background(
    doc: &PdfDoc<'_>,
    i: usize,
    width_px: u32,
    recognized: &Recognized,
) -> SpResult<Vec<u8>> {
    let page = DynamicImage::ImageRgba8(doc.render_page(i, width_px)?).into_rgb8();
    let mut png = Vec::new();
    erase_words(upright(page, recognized.rotation), recognized)
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, format!("fondo: {e}")))?;
    Ok(png)
}

/// `page` girada `rotation` grados en horario. La toma por valor: el render sin girar se suelta
/// aquí, antes de codificar.
fn upright(page: RgbImage, rotation: u16) -> RgbImage {
    match rotation {
        90 => imageops::rotate90(&page),
        180 => imageops::rotate180(&page),
        270 => imageops::rotate270(&page),
        _ => page,
    }
}

/// Recorre las páginas una a una (cancelación y progreso antes de cada una) y llama a `each` con
/// su contenido. Si ninguna tiene texto: `NoTextFound` cuando se intentó con OCR y `NoText`
/// cuando no.
fn for_each_page(
    reader: &mut PageReader<'_>,
    wants: Wants,
    mut each: impl FnMut(&PdfDoc<'_>, usize, Source) -> SpResult<()>,
) -> SpResult<Pages> {
    let (total, ctx) = (reader.total, reader.ctx);
    let mut ratios = Vec::with_capacity(total);
    let mut skipped_images = 0;
    let mut any_text = false;
    for i in 0..total {
        ctx.check()?;
        ctx.progress(i as f32 / total as f32 * READ_SHARE, "leyendo páginas");
        let source = reader.read(i, wants)?;
        let page = source.content();
        any_text |= has_text(page);
        ratios.push(page.unreadable_ratio);
        skipped_images += page.skipped_images;
        each(&reader.doc, i, source)?;
    }
    if !any_text {
        let recognised = reader
            .ocr
            .as_ref()
            .is_some_and(|run| run.tally.attempted() > 0);
        return Err(SpError::new(if recognised {
            ErrorCode::NoTextFound
        } else {
            ErrorCode::NoText
        }));
    }
    ctx.check()?;
    Ok(Pages {
        ratios,
        skipped_images,
    })
}

/// Excel: una hoja por página. Solo se guardan los modelos de hoja, no el contenido extraído
/// (las hojas no llevan imágenes).
fn to_xlsx(reader: &mut PageReader<'_>, work: &Path) -> SpResult<Written> {
    let ctx = reader.ctx;
    let mut sheets = Vec::with_capacity(reader.total);
    let pages = for_each_page(reader, Wants::Text, |_, i, source| {
        sheets.push(sheet_model(&format!("Página {}", i + 1), source.content()));
        Ok(())
    })?;
    ctx.progress(READ_SHARE, "escribiendo Excel");
    let summary = write_xlsx(&sheets, work)?;
    let notices = (summary.truncated_cells > 0)
        .then_some(TRUNCATED_NOTICE)
        .into_iter()
        .collect();
    Ok(Written {
        ratios: pages.ratios,
        notices,
    })
}

/// Diapositiva de una página escaneada: el fondo con las palabras tapadas y el texto encima.
fn scanned_slide(content: &PageContent, background_png: Vec<u8>) -> SlideModel {
    SlideModel {
        width_pt: content.width,
        height_pt: content.height,
        background_png,
        text_boxes: blocks(lines(words(&content.glyphs))),
        ..SlideModel::default()
    }
}

/// PowerPoint: una diapositiva por página, escrita según se lee (el PNG de cada fondo se
/// codifica una vez y no se guarda en memoria). Tamaño de diapositiva = el de la primera página.
fn to_pptx(reader: &mut PageReader<'_>, work: &Path) -> SpResult<Written> {
    let ctx = reader.ctx;
    let mut writer: Option<PptxWriter> = None;
    let pages = for_each_page(reader, Wants::Background, |doc, i, source| {
        let (width, height) = (source.content().width, source.content().height);
        let slide = match source {
            Source::Native(page) => slide_model(doc, i, page)?,
            Source::Ocr {
                content,
                background_png,
            } => scanned_slide(&content, background_png),
        };
        let w = match writer.as_mut() {
            Some(w) => w,
            None => writer.insert(PptxWriter::create(work, width, height)?),
        };
        w.add_slide(&slide)
    })?;
    ctx.progress(READ_SHARE, "escribiendo PowerPoint");
    if let Some(w) = writer {
        w.finish()?;
    }
    Ok(Written {
        notices: pages.image_notices(),
        ratios: pages.ratios,
    })
}

/// Word: cada página pasa al analizador según se lee (solo quedan sus líneas, tablas e
/// imágenes; `for_each_page` lee `unreadable_ratio` antes de soltarla) y al final se escribe el
/// documento con la página y las columnas medidas.
fn to_docx(
    reader: &mut PageReader<'_>,
    work: &Path,
    font_check: Option<&FontCheck>,
) -> SpResult<Written> {
    let ctx = reader.ctx;
    let mut analyzer = DocumentAnalyzer::new();
    let mut stats = PageStats::new();
    let pages = for_each_page(reader, Wants::Images, |_, _, source| {
        let page = source.into_content();
        stats.push(&page);
        analyzer.push_page(page);
        Ok(())
    })?;
    ctx.progress(READ_SHARE, "analizando el documento");
    ctx.check()?;
    let analysis = analyzer.finish_checked(|| ctx.check())?;
    ctx.check()?;
    ctx.progress(READ_SHARE + (1.0 - READ_SHARE) / 2.0, "escribiendo Word");
    let setup = stats.setup(&analysis);
    let fixed = stats.fixed_pages(&analysis);
    write_docx_fixed(&analysis.items, &analysis.item_pages, &setup, &fixed, work)?;
    let used = fonts_used(&analysis.items);
    let installed = |f: &str| font_check.is_none_or(|c| c(f));
    let mut notices = pages.image_notices();
    notices.extend(font_notice(&used, &installed));
    Ok(Written {
        notices,
        ratios: pages.ratios,
    })
}

impl ConversionEngine for ReflowEngine {
    fn id(&self) -> EngineId {
        EngineId::Reflow
    }

    fn supports(&self, from: Format, to: Format) -> bool {
        from == Format::Pdf && matches!(to, Format::Xlsx | Format::Pptx | Format::Docx)
    }

    fn probe(&self) -> Availability {
        Availability::Ready
    }

    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        self.convert_with_notices(req, ctx).map(|(out, _)| out)
    }

    fn convert_with_notices(
        &self,
        req: &ConvertRequest,
        ctx: &JobCtx,
    ) -> SpResult<(Vec<PathBuf>, Vec<String>)> {
        ctx.check()?;
        if !self.supports(req.from, req.to) {
            return Err(unsupported("conversión no soportada por el motor propio"));
        }
        let opts: ReflowOptions = if req.options.is_null() {
            ReflowOptions::default()
        } else {
            ReflowOptions::deserialize(&req.options)
                .map_err(|e| unsupported(&format!("opciones: {e}")))?
        };
        let ocr = self.ocr_run(&opts, ctx)?;
        // Con OCR el tiempo límite es de cada página, no del documento entero.
        let unlimited;
        let ctx = if ocr.is_some() {
            unlimited = ctx.child_with_deadline(None);
            &unlimited
        } else {
            ctx
        };
        let doc = self.open(&req.input, &opts)?;
        let total = doc.page_count();
        if total == 0 {
            return Err(SpError::new(ErrorCode::NoPages));
        }
        // Se escribe en un temporal y solo al final se reserva el nombre de salida (atómico,
        // nunca sobrescribe) y se copia: un fallo no deja un archivo a medias.
        let tmp = TempWorkspace::new("sp-reflow")?;
        let ext = req.to.extension();
        let work = tmp.path().join(format!("salida.{ext}"));
        let mut reader = PageReader {
            doc,
            total,
            ctx,
            ocr,
        };
        let written = match req.to {
            Format::Pptx => to_pptx(&mut reader, &work)?,
            Format::Docx => to_docx(&mut reader, &work, self.font_check.as_ref())?,
            _ => to_xlsx(&mut reader, &work)?,
        };
        let ocr_notices = reader.ocr.as_ref().map(|run| run.tally.notices(total));
        // Cierra el documento antes de copiar la salida.
        drop(reader);
        ctx.check()?;
        let (dst, mut file) = create_output(&req.input, "-convertido", ext, &req.output)?;
        if let Err(e) = copy_into(&work, &mut file) {
            drop(file);
            let _ = std::fs::remove_file(&dst);
            return Err(e);
        }
        let notices = unreadable_notice(written.ratios)
            .into_iter()
            .chain(written.notices)
            .map(str::to_string)
            .chain(ocr_notices.into_iter().flatten())
            .collect();
        Ok((vec![dst], notices))
    }
}

#[cfg(test)]
mod tests {
    use super::{FONTS_NOTICE, UNREADABLE_NOTICE, font_notice, unreadable_notice};
    use sp_ooxml::FontChoice;

    fn font(family: &str, substituted: bool) -> FontChoice {
        FontChoice {
            family: family.into(),
            bold: false,
            italic: false,
            substituted,
        }
    }

    #[test]
    fn font_notice_when_a_font_was_substituted_or_is_missing() {
        let all = |_: &str| true;
        let no_lm = |f: &str| f != "LMRoman10";
        assert_eq!(font_notice(&[font("Calibri", false)], &all), None);
        assert_eq!(
            font_notice(&[font("Cambria", true)], &all),
            Some(FONTS_NOTICE)
        );
        assert_eq!(
            font_notice(&[font("Calibri", false), font("LMRoman10", false)], &no_lm),
            Some(FONTS_NOTICE)
        );
    }

    #[test]
    fn ocr_notice_only_when_some_page_exceeds_five_percent() {
        assert_eq!(unreadable_notice([0.0, 0.05, 0.01]), None);
        assert_eq!(unreadable_notice([0.0, 0.051]), Some(UNREADABLE_NOTICE));
        assert_eq!(unreadable_notice(std::iter::empty()), None);
    }
}
