use pdfium_render::prelude::{PdfColor, PdfPage, PdfRenderConfig};
use sp_core::{ErrorCode, SpError, SpResult};

use crate::PdfDoc;

/// Tope de píxeles de una página renderizada (100 megapíxeles, ~400 MB en RGBA): evita que un
/// `dpi` alto o una página enorme agote la memoria.
pub const MAX_RENDER_PIXELS: u64 = 100_000_000;

impl PdfDoc<'_> {
    /// Renderiza la página `index` con `width_px` de ancho (el alto conserva la proporción).
    pub fn render_page(&self, index: usize, width_px: u32) -> SpResult<image::RgbaImage> {
        let page = self.page(index)?;
        render_pdf_page(&page, width_px, false)
    }
}

/// Renderiza `page` con `width_px` de ancho, con el tope [`MAX_RENDER_PIXELS`]. Con
/// `transparent`, el fondo queda transparente en vez de blanco.
pub(crate) fn render_pdf_page(
    page: &PdfPage<'_>,
    width_px: u32,
    transparent: bool,
) -> SpResult<image::RgbaImage> {
    let width = i32::try_from(width_px)
        .ok()
        .filter(|w| *w > 0)
        .ok_or_else(|| SpError::with_detail(ErrorCode::Unsupported, "ancho inválido"))?;
    let (pw, ph) = (page.width().value, page.height().value);
    if pw > 0.0 && ph > 0.0 {
        let height = f64::from(width_px) * f64::from(ph) / f64::from(pw);
        if f64::from(width_px) * height > MAX_RENDER_PIXELS as f64 {
            return Err(SpError::with_detail(
                ErrorCode::TooLarge,
                format!("{width_px} px de ancho superan el tope de píxeles"),
            ));
        }
    }
    let mut config = PdfRenderConfig::new().set_target_width(width);
    if transparent {
        config = config.set_clear_color(PdfColor::new(255, 255, 255, 0));
    }
    let bitmap = page
        .render_with_config(&config)
        .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, format!("{e:?}")))?;
    let img = bitmap
        .as_image()
        .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, format!("{e:?}")))?;
    Ok(img.into_rgba8())
}
