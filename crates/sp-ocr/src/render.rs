//! Imagen de una página para Tesseract: grises, a [`OCR_DPI`] y con tope de píxeles.

use sp_core::{ErrorCode, SpError, SpResult};
use sp_pdf::PdfDoc;

/// Resolución de trabajo, en puntos por pulgada.
pub const OCR_DPI: u32 = 300;
/// Tope de píxeles: una página mayor se renderiza a menos ppp.
pub const OCR_MAX_PIXELS: u64 = 25_000_000;
/// Lado máximo que admite Tesseract.
const MAX_SIDE: f64 = 32_767.0;

/// Página renderizada en grises.
#[derive(Debug, Clone)]
pub struct PageImage {
    pub gray: image::GrayImage,
    /// Puntos por pulgada a los que se renderizó.
    pub dpi: u32,
}

/// Ancho en píxeles y ppp para una página de `width_pt`×`height_pt` puntos. Los ppp son
/// enteros y el ancho se calcula a partir de ellos: así ambos describen el mismo tamaño de
/// página.
///
/// # Errors
/// `Unsupported` si el tamaño no es finito y positivo, o tan grande que no cabe ni a 1 ppp.
pub fn ocr_size(width_pt: f32, height_pt: f32) -> SpResult<(u32, u32)> {
    let bad = || SpError::with_detail(ErrorCode::Unsupported, "tamaño de página inválido");
    let valid = |v: f32| v.is_finite() && v > 0.0;
    if !valid(width_pt) || !valid(height_pt) {
        return Err(bad());
    }
    let (w, h) = (f64::from(width_pt), f64::from(height_pt));
    (1..=OCR_DPI)
        .rev()
        .find_map(|dpi| {
            let width = (w * f64::from(dpi) / 72.0).round().max(1.0);
            // El alto lo calcula PDFium a partir del ancho: se acota por arriba.
            let height = (width * h / w).ceil();
            let fits =
                width <= MAX_SIDE && height <= MAX_SIDE && width * height <= OCR_MAX_PIXELS as f64;
            // `width` está entre 1 y `MAX_SIDE`: la conversión es exacta.
            fits.then_some((width as u32, dpi))
        })
        .ok_or_else(bad)
}

/// Renderiza la página `index` para el OCR. Solo se conserva la imagen en grises.
///
/// # Errors
/// `Unsupported` si la página no existe o su tamaño es imposible; los del renderizado.
pub fn render_for_ocr(doc: &PdfDoc<'_>, index: usize) -> SpResult<PageImage> {
    let (width_pt, height_pt) = doc.page_size_pt(index);
    let (width_px, dpi) = ocr_size(width_pt, height_pt)?;
    // `into_luma8` consume el RGBA: no sobreviven los dos.
    let gray = image::DynamicImage::ImageRgba8(doc.render_page(index, width_px)?).into_luma8();
    Ok(PageImage { gray, dpi })
}
