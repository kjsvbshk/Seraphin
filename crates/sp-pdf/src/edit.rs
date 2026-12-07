//! Quitar texto de una copia: los objetos de texto de la página que caen en una zona dejan de
//! estar en el archivo (no quedan tapados). Es la base de «Editar texto».
//!
//! PDFium vuelve a escribir el contenido de las páginas tocadas y el documento entero: quien
//! llama trabaja sobre un temporal y comprueba que el resto de la página se sigue viendo igual.

use std::fs::File;
use std::path::Path;

use pdfium_render::prelude::{
    PdfPageContentRegenerationStrategy, PdfPageObject, PdfPageObjectType, PdfPageObjectsCommon,
    PdfPageTextRenderMode,
};
use sp_core::{ErrorCode, SpError, SpResult};

use crate::content::{PageGeom, Rect, page_bounds};
use crate::create::engine_err;
use crate::service::PdfService;

/// Una zona de la que quitar el texto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextZone {
    /// Página, desde 0.
    pub page: usize,
    /// En el espacio visible de la página (como [`crate::Glyph::bbox`]).
    pub at: Rect,
}

/// Holgura de la zona, en puntos: las cajas de los objetos no son exactas.
const SLACK: f32 = 1.0;
/// Parte de un objeto que puede quedar al otro lado del borde de la zona sin que cuente como
/// «a medias».
const STRADDLE: f32 = 0.15;

/// Cuánto de `inner` (0 a 1) queda dentro de `zone`. Un objeto sin área (un espacio suelto)
/// cuenta como un punto.
fn share_inside(inner: &Rect, zone: &Rect) -> f32 {
    const POINT: f32 = 0.01;
    let (x1, y1) = (
        inner.x1.max(inner.x0 + POINT),
        inner.y1.max(inner.y0 + POINT),
    );
    let w = (x1.min(zone.x1) - inner.x0.max(zone.x0)).max(0.0);
    let h = (y1.min(zone.y1) - inner.y0.max(zone.y0)).max(0.0);
    (w * h / ((x1 - inner.x0) * (y1 - inner.y0))).clamp(0.0, 1.0)
}

/// Quita de `objects` los que diga `remove`, del último al primero (al quitar, los índices
/// anteriores no cambian).
fn strip<'a, C>(
    objects: &mut C,
    remove: &mut dyn FnMut(&PdfPageObject<'_>) -> SpResult<bool>,
) -> SpResult<()>
where
    C: PdfPageObjectsCommon<'a>,
{
    for i in (0..objects.len()).rev() {
        let obj = objects.get(i).map_err(engine_err)?;
        if remove(&obj)? {
            // El objeto devuelto ya no pertenece a la página; al soltarlo se libera.
            drop(objects.remove_object(obj).map_err(engine_err)?);
        }
    }
    Ok(())
}

impl PdfService {
    /// Guarda en `output` (que no debe existir) una copia de `input` (sin cifrar) sin los objetos
    /// de texto que caen en `zones`. Devuelve cuántos se quitaron de cada zona, en su orden.
    ///
    /// Solo se miran los objetos de la página, no los de dentro de sus formularios: una zona cuyo
    /// texto viva en un formulario da 0. `check` se consulta entre páginas.
    ///
    /// # Errors
    /// Los de [`open`](Self::open) y `check`; `Unsupported` si una página no existe o si un
    /// objeto de texto cae solo en parte en una zona (quitarlo se llevaría texto de fuera);
    /// `EngineFailed` si PDFium no puede quitar, regenerar o guardar; `Io`. Ningún error lleva
    /// texto del documento.
    pub fn remove_text(
        &self,
        input: &Path,
        output: &Path,
        zones: &[TextZone],
        check: &dyn Fn() -> SpResult<()>,
    ) -> SpResult<Vec<usize>> {
        let doc = self.open(input, None)?;
        let mut removed = vec![0_usize; zones.len()];
        let mut pages: Vec<usize> = zones.iter().map(|z| z.page).collect();
        pages.sort_unstable();
        pages.dedup();
        for index in pages {
            check()?;
            let mut page = doc.page(index)?;
            let geom = PageGeom::of(&page);
            page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
            let mut changed = false;
            let owner_of = |obj: &PdfPageObject<'_>| -> SpResult<Option<usize>> {
                if obj.object_type() != PdfPageObjectType::Text {
                    return Ok(None);
                }
                let bounds = page_bounds(obj, &[], &geom)?;
                let refuse = |why: &str| {
                    SpError::with_user_detail(
                        ErrorCode::Unsupported,
                        format!("En la página {} hay {why}", index + 1),
                    )
                };
                let shares = zones
                    .iter()
                    .enumerate()
                    .filter(|(_, z)| z.page == index)
                    .map(|(z, zone)| {
                        let grown = Rect {
                            x0: zone.at.x0 - SLACK,
                            y0: zone.at.y0 - SLACK,
                            x1: zone.at.x1 + SLACK,
                            y1: zone.at.y1 + SLACK,
                        };
                        (z, share_inside(&bounds, &grown))
                    });
                // Primero, la zona que lo tiene entero: rozar otra no lo impide.
                let Some((z, _)) = shares.clone().find(|(_, s)| *s >= 1.0 - STRADDLE) else {
                    if shares.clone().any(|(_, s)| s > STRADDLE) {
                        return Err(refuse(
                            "texto que solo cae en parte dentro del párrafo: no se puede editar sin tocar lo de alrededor.",
                        ));
                    }
                    return Ok(None);
                };
                // El texto que no se pinta (la capa de un escaneado con OCR): quitarlo no cambia
                // lo que se ve, y el nuevo quedaría encima de la imagen del viejo.
                let hidden = obj.as_text_object().is_some_and(|t| {
                    matches!(
                        t.render_mode(),
                        PdfPageTextRenderMode::Invisible | PdfPageTextRenderMode::InvisibleClipping
                    )
                });
                if hidden {
                    return Err(refuse(
                        "texto que no se ve (el de un escaneado con texto reconocido): no se puede editar en su sitio. Usa «Tapar y reescribir».",
                    ));
                }
                Ok(Some(z))
            };
            strip(page.objects_mut(), &mut |obj| {
                let owner = owner_of(obj)?;
                if let Some(z) = owner {
                    removed[z] += 1;
                    changed = true;
                }
                Ok(owner.is_some())
            })?;
            if changed {
                page.regenerate_content().map_err(engine_err)?;
            }
        }
        check()?;
        let mut file = File::create_new(output)?;
        // Sin el texto del error: podría citar contenido del documento.
        doc.doc
            .save_to_writer(&mut file)
            .map_err(|_| SpError::with_detail(ErrorCode::EngineFailed, "no se pudo guardar"))?;
        Ok(removed)
    }
}
