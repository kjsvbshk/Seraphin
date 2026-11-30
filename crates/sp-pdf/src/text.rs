use crate::PdfDoc;
use sp_core::{ErrorCode, SpError, SpResult};

impl PdfDoc<'_> {
    /// Texto seleccionable de la página `index` (cadena vacía si no tiene).
    pub fn page_text(&self, index: usize) -> SpResult<String> {
        let page = self.page(index)?;
        let text = page
            .text()
            .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, format!("{e:?}")))?;
        Ok(text.all())
    }
}

/// Un carácter del texto de una página y dónde está.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextChar {
    pub ch: char,
    /// `[x0, y0, x1, y1]` en coordenadas de la página **sin girar** (las de su contenido), sin
    /// restar el `CropBox`. `None` en los que PDFium no sabe situar.
    pub bounds: Option<[f32; 4]>,
}

impl PdfDoc<'_> {
    /// Los caracteres de la página `index`, en el orden en que PDFium los lee; incluye los que
    /// quedan fuera de lo que se ve.
    ///
    /// # Errors
    /// `EngineFailed`, `CorruptPdf` o `Unsupported` si la página no existe.
    pub fn page_chars(&self, index: usize) -> SpResult<Vec<TextChar>> {
        let page = self.page(index)?;
        let text = page
            .text()
            .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, format!("{e:?}")))?;
        Ok(text
            .chars()
            .iter()
            .filter_map(|c| {
                let ch = c.unicode_char()?;
                let bounds = c.loose_bounds().ok().map(|b| {
                    [
                        b.left().value,
                        b.bottom().value,
                        b.right().value,
                        b.top().value,
                    ]
                });
                Some(TextChar { ch, bounds })
            })
            .collect())
    }
}
