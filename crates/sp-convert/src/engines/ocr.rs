//! PDF escaneado -> PDF buscable (`EngineId::Tesseract`): reconoce las páginas sin texto útil y
//! les superpone la capa de texto invisible de Tesseract ([`add_text_layers`]); las demás y las
//! imágenes originales quedan como estaban. El tiempo límite de la tarea es el de cada página.
//! Nunca con PDF cifrados.
//!
//! La copia se reescribe con lopdf (ver [`LayeredPdf`] y lo que no conserva tal cual) y solo se
//! guarda si cada página se ve exactamente igual que en el original.
//!
//! Aquí está además lo que este motor comparte con `ReflowEngine` cuando usa OCR.

use super::image::copy_into;
use crate::{Availability, ConversionEngine, ConvertRequest, EngineId, Format};
use serde::Deserialize;
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace, create_output};
use sp_ocr::{RecognizeOptions, Recognized, Recognizer, parse_langs, render_for_ocr};
use sp_pdf::{
    LayeredPdf, OCR_PROTECTED, PageTextInfo, PdfDoc, PdfService, TextLayer, check_layer_input_size,
};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Aviso cuando alguna página leída con OCR no llega a [`MIN_CONFIDENCE`].
const LOW_CONFIDENCE_NOTICE: &str = "El OCR leyó con poca seguridad; revisa el resultado.";
/// Confianza media (0 a 100) de una página por debajo de la cual se avisa.
const MIN_CONFIDENCE: f32 = 60.0;
/// Plazo de cada página de OCR si la tarea no tiene tiempo límite.
const OCR_PAGE_TIMEOUT: Duration = Duration::from_secs(180);
const OCR_UNAVAILABLE: &str = "El OCR no está disponible en esta instalación.";
const ALREADY_TEXT: &str = "Este PDF ya tiene texto: no necesita OCR.";
const SIGNED_NOTICE: &str = "El PDF estaba firmado: la firma no es válida en la copia con OCR. \
                             Conserva el original.";
/// Lado mayor, en píxeles, de los renders con los que se compara la copia con el original.
const COMPARE_SIDE: f32 = 400.0;
/// Fracción del progreso dedicada a leer páginas (el resto, a escribir).
pub(super) const READ_SHARE: f32 = 0.9;

/// El reconocedor, si está y funciona.
pub(super) fn usable(recognizer: Option<&dyn Recognizer>) -> SpResult<&dyn Recognizer> {
    recognizer
        .filter(|r| r.available())
        .ok_or_else(|| SpError::with_user_detail(ErrorCode::EngineUnavailable, OCR_UNAVAILABLE))
}

/// Opciones de reconocimiento de una página: los idiomas pedidos y, como plazo, el tiempo límite
/// de la tarea.
pub(super) fn page_options(
    langs: Option<&serde_json::Value>,
    text_pdf: bool,
    ctx: &JobCtx,
) -> SpResult<RecognizeOptions> {
    Ok(RecognizeOptions {
        langs: parse_langs(langs)?,
        text_pdf,
        timeout: ctx.timeout().unwrap_or(OCR_PAGE_TIMEOUT),
    })
}

/// Abre un PDF para hacerle OCR. Los cifrados se rechazan, también los que se abren sin
/// contraseña (solo de propietario).
pub(super) fn open_unprotected<'a>(pdf: &'a PdfService, path: &Path) -> SpResult<PdfDoc<'a>> {
    // No es `Password`: pedirla no serviría de nada.
    let protected = || SpError::with_user_detail(ErrorCode::Unsupported, OCR_PROTECTED);
    let doc = pdf.open(path, None).map_err(|e| match e.code {
        ErrorCode::Password => protected(),
        _ => e,
    })?;
    if doc.is_encrypted() {
        return Err(protected());
    }
    Ok(doc)
}

/// Renderiza y reconoce la página `i` de `total`. Devuelve también el ancho en píxeles de la
/// imagen renderizada (sin enderezar).
pub(super) fn recognize_page(
    doc: &PdfDoc<'_>,
    i: usize,
    total: usize,
    recognizer: &dyn Recognizer,
    options: &RecognizeOptions,
    ctx: &JobCtx,
) -> SpResult<(Recognized, u32)> {
    ctx.progress(
        i as f32 / total as f32 * READ_SHARE,
        &format!("OCR página {} de {total}", i + 1),
    );
    let image = render_for_ocr(doc, i)?;
    ctx.check()?;
    let recognized = recognizer.recognize(&image, options, ctx)?;
    ctx.check()?;
    Ok((recognized, image.gray.width()))
}

/// Cuenta de lo que ha ido pasando con el OCR de un documento.
#[derive(Debug, Default)]
pub(super) struct OcrTally {
    /// Páginas que se han intentado reconocer…
    attempted: usize,
    /// …y aquellas cuyo texto se usa.
    read: usize,
    /// Alguna de las usadas no llegó a [`MIN_CONFIDENCE`] de media.
    low_confidence: bool,
}

impl OcrTally {
    /// Apunta una página reconocida; `true` si tiene alguna palabra útil y su texto se usa.
    pub(super) fn record(&mut self, recognized: &Recognized) -> bool {
        self.attempted += 1;
        if !recognized.words().any(|w| w.is_usable()) {
            return false;
        }
        self.read += 1;
        self.low_confidence |= recognized
            .mean_confidence()
            .is_some_and(|c| c < MIN_CONFIDENCE);
        true
    }

    pub(super) fn attempted(&self) -> usize {
        self.attempted
    }

    /// Avisos para un documento de `total` páginas.
    pub(super) fn notices(&self, total: usize) -> Vec<String> {
        let low = self
            .low_confidence
            .then(|| LOW_CONFIDENCE_NOTICE.to_owned());
        let read =
            (self.read > 0).then(|| format!("Se leyó con OCR {} de {total} páginas.", self.read));
        let nothing = match self.attempted - self.read {
            0 => None,
            1 => Some("En 1 página no se encontró texto legible.".to_owned()),
            n => Some(format!("En {n} páginas no se encontró texto legible.")),
        };
        low.into_iter().chain(read).chain(nothing).collect()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct OcrOptions {
    /// Códigos de idioma (ver [`parse_langs`]).
    ocr_langs: Option<serde_json::Value>,
}

/// Lo que se sabe de una página del original, para comprobar la salida.
struct Original {
    size: (f32, f32),
    info: PageTextInfo,
}

/// Motor PDF -> PDF buscable.
pub struct OcrEngine {
    pdf: Arc<PdfService>,
    recognizer: Arc<dyn Recognizer>,
}

impl OcrEngine {
    pub fn new(pdf: Arc<PdfService>, recognizer: Arc<dyn Recognizer>) -> Self {
        Self { pdf, recognizer }
    }

    /// Antes de guardar: PDFium abre la copia, con las mismas páginas y medidas, sin que ninguna
    /// haya perdido texto, con texto nuevo en las de `layered` (en orden) y viéndose igual.
    fn verify(
        &self,
        original: &PdfDoc<'_>,
        output: &Path,
        pages: &[Original],
        layered: &[usize],
        ctx: &JobCtx,
    ) -> SpResult<()> {
        let doc = self
            .pdf
            .open(output, None)
            .map_err(|_| invalid("la copia no se puede abrir"))?;
        if doc.page_count() != pages.len() {
            return Err(invalid("cambia el número de páginas"));
        }
        let mut layered = layered.iter().copied().peekable();
        for (page, before) in pages.iter().enumerate() {
            ctx.check()?;
            let (width, height) = doc.page_size_pt(page);
            if (width - before.size.0).abs() > 0.01 || (height - before.size.1).abs() > 0.01 {
                return Err(invalid("cambia el tamaño de una página"));
            }
            let chars = doc.page_text_info(page)?.chars;
            if chars < before.info.chars {
                return Err(invalid("una página pierde texto"));
            }
            if layered.next_if_eq(&page).is_some() && chars == before.info.chars {
                return Err(invalid("la capa no añade texto"));
            }
        }
        drop(doc);
        self.same_look(original, output, ctx)
    }

    /// Cada página de `output` se renderiza exactamente igual que la de `original`, de una en
    /// una y a poca resolución. Sin tolerancia: PDFium es determinista, la capa es invisible y
    /// los flujos se copian byte a byte, así que cualquier diferencia es algo perdido o cambiado.
    fn same_look(&self, original: &PdfDoc<'_>, output: &Path, ctx: &JobCtx) -> SpResult<()> {
        let copy = self
            .pdf
            .open(output, None)
            .map_err(|_| invalid("la copia no se puede abrir"))?;
        for page in 0..original.page_count() {
            ctx.check()?;
            let (width, height) = original.page_size_pt(page);
            let longest = width.max(height).max(1.0);
            // Entre 1 y `COMPARE_SIDE`: la conversión es exacta.
            let side = (COMPARE_SIDE * width / longest).round().max(1.0) as u32;
            if original.render_page(page, side)? != copy.render_page(page, side)? {
                return Err(invalid("una página no se ve igual"));
            }
        }
        Ok(())
    }
}

fn invalid(why: &str) -> SpError {
    SpError::with_detail(ErrorCode::InvalidOutput, why)
}

impl ConversionEngine for OcrEngine {
    fn id(&self) -> EngineId {
        EngineId::Tesseract
    }

    fn supports(&self, from: Format, to: Format) -> bool {
        from == Format::Pdf && to == Format::Pdf
    }

    fn probe(&self) -> Availability {
        if self.recognizer.available() {
            Availability::Ready
        } else {
            Availability::Missing("tesseract".to_owned())
        }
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
        let unsupported = |why: String| SpError::with_detail(ErrorCode::Unsupported, why);
        if !self.supports(req.from, req.to) {
            return Err(unsupported("conversión no soportada por el OCR".to_owned()));
        }
        let opts: OcrOptions = if req.options.is_null() {
            OcrOptions::default()
        } else {
            OcrOptions::deserialize(&req.options)
                .map_err(|e| unsupported(format!("opciones: {e}")))?
        };
        usable(Some(&*self.recognizer))?;
        let options = page_options(opts.ocr_langs.as_ref(), true, ctx)?;
        // Antes de gastar minutos reconociendo un archivo que luego no se podría reescribir.
        check_layer_input_size(std::fs::metadata(&req.input)?.len())?;
        // El tiempo límite es de cada página, no del documento entero.
        let ctx = ctx.child_with_deadline(None);

        let doc = open_unprotected(&self.pdf, &req.input)?;
        let total = doc.page_count();
        if total == 0 {
            return Err(SpError::new(ErrorCode::NoPages));
        }
        let mut originals = Vec::with_capacity(total);
        for page in 0..total {
            ctx.check()?;
            ctx.progress(0.0, "analizando el documento");
            originals.push(Original {
                size: doc.page_size_pt(page),
                info: doc.page_text_info(page)?,
            });
        }
        if !originals.iter().any(|o| o.info.needs_ocr()) {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                ALREADY_TEXT,
            ));
        }
        // También antes del OCR: si no se puede reescribir, mejor saberlo ya.
        ctx.check()?;
        let mut copy = LayeredPdf::load(&req.input, Some(total))?;
        let signed = copy.is_signed();

        let mut tally = OcrTally::default();
        let mut layered = Vec::new();
        for (page, original) in originals.iter().enumerate() {
            if !original.info.needs_ocr() {
                continue;
            }
            ctx.check()?;
            let (recognized, _) =
                recognize_page(&doc, page, total, &*self.recognizer, &options, &ctx)?;
            if !tally.record(&recognized) {
                continue;
            }
            let rotation = recognized.rotation;
            let pdf = recognized.text_pdf.ok_or_else(|| {
                SpError::with_detail(ErrorCode::EngineFailed, "falta la capa de texto")
            })?;
            copy.add_layer(&TextLayer {
                page,
                pdf,
                rotation,
            })?;
            layered.push(page);
        }
        if layered.is_empty() {
            return Err(SpError::new(ErrorCode::NoTextFound));
        }

        // Se escribe y comprueba en un temporal; solo al final se reserva el nombre de salida
        // (atómico, nunca sobrescribe) y se copia.
        ctx.check()?;
        ctx.progress(READ_SHARE, "añadiendo la capa de texto");
        let tmp = TempWorkspace::new("sp-ocr-pdf")?;
        let work = tmp.path().join("salida.pdf");
        let mut file = BufWriter::new(File::create(&work)?);
        copy.save(&mut file)?;
        drop(file);
        ctx.check()?;
        ctx.progress((1.0 + READ_SHARE) / 2.0, "comprobando la copia");
        self.verify(&doc, &work, &originals, &layered, &ctx)?;
        // Cierra el original antes de escribir la salida.
        drop(doc);
        ctx.check()?;

        let (dst, mut file) = create_output(&req.input, "-ocr", "pdf", &req.output)?;
        if let Err(e) = copy_into(&work, &mut file) {
            drop(file);
            let _ = std::fs::remove_file(&dst);
            return Err(e);
        }
        let mut notices = tally.notices(total);
        if signed {
            notices.push(SIGNED_NOTICE.to_owned());
        }
        Ok((vec![dst], notices))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use sp_core::CancelToken;
    use sp_ocr::PageImage;

    struct Never;

    impl Recognizer for Never {
        fn available(&self) -> bool {
            false
        }

        fn recognize(
            &self,
            _: &PageImage,
            _: &RecognizeOptions,
            _: &JobCtx,
        ) -> SpResult<Recognized> {
            Err(SpError::new(ErrorCode::EngineFailed))
        }
    }

    /// PDF de una página con `content` (sin tabla xref: PDFium la reconstruye).
    fn write(path: &Path, content: &str) {
        let pdf = format!(
            "%PDF-1.5\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>\n\
             endobj\n4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
             trailer\n<< /Root 1 0 R /Size 5 >>\n%%EOF\n",
            content.len()
        );
        std::fs::write(path, pdf).unwrap();
    }

    #[test]
    fn a_copy_that_lost_a_drawing_is_caught_by_the_render() {
        let dir = tempfile::tempdir().unwrap();
        let (input, copy) = (dir.path().join("a.pdf"), dir.path().join("b.pdf"));
        write(&input, "0 g 100 100 200 200 re f 20 20 5 5 re f");
        // Mismas páginas, medidas y texto; falta un cuadrito.
        write(&copy, "0 g 100 100 200 200 re f");
        let engine = OcrEngine::new(Arc::new(sp_pdf::test_service()), Arc::new(Never));
        let ctx = JobCtx::for_test(CancelToken::new());
        let original = engine.pdf.open(&input, None).unwrap();

        assert_eq!(engine.same_look(&original, &input, &ctx), Ok(()));
        let err = engine.same_look(&original, &copy, &ctx).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidOutput);
    }
}
