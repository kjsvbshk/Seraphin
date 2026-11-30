//! Apariencias de los campos de formulario, dibujadas por PDFium.

use std::fs::File;
use std::path::Path;

use pdfium_render::prelude::{PdfFormField, PdfPageAnnotationCommon, PdfRenderConfig};
use sp_core::{ErrorCode, SpError, SpResult};

use crate::{PdfDoc, PdfService};

/// Un carácter tal como PDFium lo lee de una página.
#[derive(Clone, Copy)]
pub struct PageGlyph {
    pub ch: char,
    /// Centro de su caja, en coordenadas de la página sin girar.
    pub center: (f32, f32),
    /// La fuente no tiene dibujo para él: se lee, pero no se ve.
    pub blank: bool,
}

/// Lo que dice una anotación o un campo, y dónde está. Sin `Debug`: es contenido del documento.
pub struct AnnotationText {
    /// `[izquierda, abajo, derecha, arriba]`, en coordenadas de la página sin girar.
    pub rect: [f32; 4],
    pub text: String,
}

/// Alto de lo dibujado, respecto al de la caja del carácter, por debajo del cual no hay dibujo
/// (un glifo vacío mide casi nada; un guion bajo, unas cincuenta veces más que este umbral).
const BLANK_RATIO: f32 = 0.005;

/// Lado del dibujo que solo sirve para que PDFium cargue los campos de la página. Cuadrado sea
/// cual sea la forma de la página: con una proporción extrema un lado saldría de 0 píxeles.
const TOUCH_SIZE: i32 = 32;

impl PdfService {
    /// Guarda en `output` (que no debe existir) una copia de `input`, **sin cifrar**, en la que
    /// PDFium ha dibujado las apariencias que faltaban a los campos de formulario o que el
    /// documento pedía rehacer (`/NeedAppearances`), con sus acentos y otros alfabetos: es como
    /// los muestra un visor. No toca las apariencias que ya valían.
    ///
    /// PDFium reescribe el documento entero: úsalo sobre un temporal. `/NeedAppearances` queda
    /// como estaba. `check` se consulta entre páginas.
    ///
    /// # Errors
    /// Los de [`open`](Self::open) y `check`; `EngineFailed` si no se puede dibujar o guardar;
    /// `Io`.
    pub fn redraw_form_fields(
        &self,
        input: &Path,
        output: &Path,
        check: &dyn Fn() -> SpResult<()>,
    ) -> SpResult<()> {
        let doc = self.open(input, None)?;
        let failed = |e| SpError::with_detail(ErrorCode::EngineFailed, format!("{e:?}"));
        let config = PdfRenderConfig::new().set_fixed_size(TOUCH_SIZE, TOUCH_SIZE);
        for index in 0..doc.page_count() {
            check()?;
            // Al dibujar una página con sus campos, PDFium genera sus apariencias.
            doc.page(index)?
                .render_with_config(&config)
                .map_err(failed)?;
        }
        check()?;
        let mut file = File::create_new(output)?;
        doc.doc.save_to_writer(&mut file).map_err(failed)
    }

    /// Los caracteres de cada página de `path` (sin cifrar), con si se ven: para comprobar que una
    /// apariencia, ya fundida con la página, enseña de verdad lo que tiene que enseñar.
    ///
    /// # Errors
    /// Los de [`open`](Self::open) y `check`; `EngineFailed` si no se puede leer una página.
    pub fn page_glyphs(
        &self,
        path: &Path,
        check: &dyn Fn() -> SpResult<()>,
    ) -> SpResult<Vec<Vec<PageGlyph>>> {
        let doc = self.open(path, None)?;
        // Sin el texto del error: podría citar contenido del documento.
        let failed =
            |_| SpError::with_detail(ErrorCode::EngineFailed, "no se pudo leer una página");
        let mut pages = Vec::new();
        for index in 0..doc.page_count() {
            check()?;
            let page = doc.page(index)?;
            let text = page.text().map_err(failed)?;
            let glyphs = text
                .chars()
                .iter()
                .map(|c| {
                    let loose = c.loose_bounds().map_err(failed)?;
                    let tight = c.tight_bounds().map_err(failed)?;
                    Ok(PageGlyph {
                        ch: c.unicode_char().unwrap_or(char::REPLACEMENT_CHARACTER),
                        center: (
                            f32::midpoint(loose.left().value, loose.right().value),
                            f32::midpoint(loose.bottom().value, loose.top().value),
                        ),
                        blank: tight.height().value < loose.height().value * BLANK_RATIO,
                    })
                })
                .collect::<SpResult<_>>()?;
            pages.push(glyphs);
        }
        Ok(pages)
    }

    /// El contenido (`/Contents`, ya descodificado, con su relleno) de cada firma digital de
    /// `path` (sin cifrar), en el orden en que las cuenta PDFium: para comprobar que una firma
    /// recién escrita se ve.
    ///
    /// # Errors
    /// Los de [`open`](Self::open); `CorruptPdf` si PDFium no puede leer una firma.
    pub fn signature_contents(&self, path: &Path) -> SpResult<Vec<Vec<u8>>> {
        let doc = self.open(path, None)?;
        let signatures = doc.doc.signatures();
        signatures
            .as_range()
            .map(|i| {
                signatures
                    .get(i)
                    .map(|s| s.bytes())
                    .map_err(|e| SpError::with_detail(ErrorCode::CorruptPdf, format!("{e:?}")))
            })
            .collect()
    }
}

impl PdfDoc<'_> {
    /// Lo que dicen las anotaciones y los campos de la página `index`, se vean o no: el valor de
    /// los campos de texto y de lista, y el `/Contents` de las demás anotaciones. Sin aplanar ni
    /// guardar nada (guardar con PDFium retiene en memoria casi todo el archivo).
    ///
    /// # Errors
    /// `Unsupported` si la página no existe; `CorruptPdf` si no se puede cargar.
    pub fn annotation_texts(&self, index: usize) -> SpResult<Vec<AnnotationText>> {
        let page = self.page(index)?;
        let mut found = Vec::new();
        for annotation in page.annotations().iter() {
            let text = match annotation.as_form_field() {
                Some(PdfFormField::Text(field)) => field.value(),
                Some(PdfFormField::ComboBox(field)) => field.value(),
                Some(PdfFormField::ListBox(field)) => field.value(),
                Some(_) => None,
                None => annotation.contents(),
            };
            let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
                continue;
            };
            // Sin caja no se sabe si está bajo una zona: cuenta como fuera de ellas.
            let rect = annotation.bounds().map_or([0.0; 4], |r| {
                [
                    r.left().value,
                    r.bottom().value,
                    r.right().value,
                    r.top().value,
                ]
            });
            found.push(AnnotationText { rect, text });
        }
        Ok(found)
    }
}
