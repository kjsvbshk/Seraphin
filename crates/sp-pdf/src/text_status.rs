//! ¿Tiene texto útil cada página? Lo que decide a qué páginas se les hace OCR, sin decodificar
//! ni renderizar imágenes.

use pdfium_render::prelude::PdfPageObjectType;
use sp_core::SpResult;

use crate::content::{
    Legibility, PageGeom, classify_path, decode_char, page_bounds, scan, solid_without_render,
};
use crate::create::engine_err;
use crate::{PdfDoc, Rect};

/// Con menos caracteres que estos, una página cubierta de imágenes se toma por escaneada…
const FEW_CHARS: usize = 20;
/// …y «cubierta» es al menos esta fracción de su área.
const MOSTLY_IMAGES: f32 = 0.5;
/// Proporción de caracteres ilegibles por encima de la cual el texto no sirve.
const UNREADABLE_MAX: f32 = 0.05;
/// Celdas por lado de la rejilla con la que se mide [`union_coverage`].
const GRID: usize = 256;

/// Lo que se sabe del texto de una página.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageTextInfo {
    /// Caracteres que no son blancos (los espacios que PDFium inventa no cuentan).
    pub chars: usize,
    /// Como [`PageContent::unreadable_ratio`](crate::PageContent::unreadable_ratio).
    pub unreadable_ratio: f32,
    /// Fracción de la página cubierta por imágenes y rellenos con patrón, de 0 a 1.
    pub image_coverage: f32,
}

impl PageTextInfo {
    /// `true` si la página no tiene texto útil: ningún carácter, muy pocos sobre una página
    /// cubierta de imágenes, o demasiados ilegibles.
    #[must_use]
    pub fn needs_ocr(&self) -> bool {
        self.chars == 0
            || (self.chars < FEW_CHARS && self.image_coverage >= MOSTLY_IMAGES)
            || self.unreadable_ratio > UNREADABLE_MAX
    }
}

/// Fracción (0 a 1) de una página de `width`×`height` cubierta por la **unión** de `rects`,
/// medida en el centro de cada celda de una rejilla: los solapes cuentan una vez y las tiras
/// que embaldosan la página la cubren entera.
#[must_use]
pub fn union_coverage(rects: impl IntoIterator<Item = Rect>, width: f32, height: f32) -> f32 {
    if !(width > 0.0 && height > 0.0) {
        return 0.0;
    }
    // Primera celda cuyo centro está en `v` o más allá; `as` satura (y NaN da 0).
    let cell = |v: f32, side: f32| ((v / side * GRID as f32 - 0.5).ceil() as usize).min(GRID);
    let mut covered = vec![false; GRID * GRID];
    for r in rects {
        let (x0, x1) = (cell(r.x0, width), cell(r.x1, width));
        for y in cell(r.y0, height)..cell(r.y1, height) {
            if let Some(row) = covered.get_mut(y * GRID + x0..y * GRID + x1) {
                row.fill(true);
            }
        }
    }
    covered.iter().filter(|c| **c).count() as f32 / (GRID * GRID) as f32
}

impl PdfDoc<'_> {
    /// Texto y cobertura de imágenes de la página `index`, incluidas las de los formularios y
    /// los rellenos que podrían ser un patrón (no se renderizan para confirmarlo).
    ///
    /// # Errors
    /// Los mismos que [`PdfDoc::extract_page`].
    pub fn page_text_info(&self, index: usize) -> SpResult<PageTextInfo> {
        let page = self.page(index)?;
        let geom = PageGeom::of(&page);
        let (width, height) = (page.width().value, page.height().value);

        let mut chars = 0;
        let mut legibility = Legibility::default();
        let text = page.text().map_err(engine_err)?;
        for c in text.chars().iter() {
            if let Some((ch, bad)) = decode_char(&c) {
                chars += usize::from(!ch.is_whitespace());
                legibility.add(ch, bad);
            }
        }

        let mut images: Vec<Rect> = Vec::new();
        scan(
            page.objects(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut |_, obj, forms| {
                match obj.object_type() {
                    PdfPageObjectType::XObjectForm => return Ok(true),
                    PdfPageObjectType::Image => {
                        images.extend(page_bounds(obj, forms, &geom).ok());
                    }
                    PdfPageObjectType::Path => images.extend(
                        classify_path(obj, forms, &geom)
                            .filter(|s| s.maybe_pattern && !solid_without_render(&s.path))
                            .map(|s| s.path.bbox),
                    ),
                    PdfPageObjectType::Text
                    | PdfPageObjectType::Shading
                    | PdfPageObjectType::Unsupported => {}
                }
                Ok(false)
            },
        )?;

        Ok(PageTextInfo {
            chars,
            unreadable_ratio: legibility.ratio(),
            image_coverage: union_coverage(images, width, height),
        })
    }
}
