//! Editar el texto que ya trae el PDF: el párrafo viejo deja de estar en la copia (no queda
//! tapado) y en su caja se escribe el nuevo, que sigue siendo texto.
//!
//! PDFium quita los objetos de texto del párrafo en una copia temporal sin cifrar; aquí se
//! comprueba que fuera de la caja la página se ve igual que antes y que dentro no queda texto, y
//! solo entonces se escribe el párrafo nuevo ([`Element::Paragraph`]) y se devuelve la protección
//! del original. Si algo más cambia, no hay copia.
//!
//! El texto nuevo va con la fuente estándar más parecida (no con la incrustada, que suele traer
//! solo las letras que ya se usaban): se avisa.

use std::fmt;
use std::path::Path;

use image::RgbaImage;
use serde::Deserialize;
use sp_core::{ErrorCode, JobCtx, SpError, SpResult};
use sp_organize::path_text;
use sp_pdf::{Glyph, PdfService, Rect, TextZone};

use crate::deliver::Expected;
use crate::elements::{self, Box2, Element, Placed, Prepared, Rgb, TextStyle};
use crate::inspect::Facts;
use crate::job::{Job, password_arg};
use crate::objects::rewrite;

/// Párrafos que se editan en una tarea.
const MAX_EDITS: usize = 200;
/// Píxeles por punto al comparar la página, y tope de píxeles de cada dibujo.
const COMPARE_SCALE: f32 = 1.5;
const MAX_COMPARE_PIXELS: f32 = 6_000_000.0;
/// Margen alrededor de la caja que no se compara (lo que sobresale de las letras), en puntos.
const MARGIN: f32 = 3.0;
/// Diferencia de un canal a partir de la cual un píxel cuenta como distinto.
const PIXEL_TOLERANCE: u8 = 8;
/// Píxeles distintos fuera de las cajas que se toleran, por cada millón: lo mismo pintado dos
/// veces por el mismo motor sale igual, así que casi nada (un filete fino ya pasa de esto).
const CHANGED_PER_MILLION: usize = 20;
/// Lo que puede moverse una letra de fuera de las cajas al regenerar la página, en puntos.
const GLYPH_SLACK: f32 = 0.5;

pub(crate) const GROWN_NOTICE: &str = "Algún párrafo editado ocupa más sitio que el original: puede pisar lo que tiene debajo o salirse de su caja. Revisa la copia.";
pub(crate) const TAGS_NOTICE: &str = "El PDF tiene etiquetas de accesibilidad: en los párrafos editados ya no corresponden al texto y pueden conservar el anterior.";
pub(crate) const FONT_NOTICE: &str = "El texto editado se ha escrito con una letra estándar parecida a la original: puede no ser idéntica. Revisa la copia.";

/// Un párrafo que cambiar. En JSON, los campos de [`TextStyle`] van al mismo nivel.
#[derive(Clone, PartialEq, Deserialize)]
pub struct TextEdit {
    /// Base 1.
    pub page: u32,
    /// La caja del párrafo tal como está, en coordenadas del visor: el texto que cae en ella se
    /// quita, y el nuevo se parte a su ancho.
    pub at: Box2,
    /// El texto nuevo; vacío, el párrafo solo se quita.
    pub text: String,
    /// Letras (sin espacios) que tenía el párrafo cuando se enseñó: si en la caja hay otras, no
    /// se toca.
    pub glyphs: u32,
    pub size: f32,
    pub color: Rgb,
    #[serde(flatten)]
    pub style: TextStyle,
    /// Paso entre líneas base, en puntos (sin él, `1,2·size`).
    #[serde(default)]
    pub line_height: Option<f32>,
    /// De `at.y` a la primera línea base, en puntos (sin él, `0,93·size`).
    #[serde(default)]
    pub baseline: Option<f32>,
    #[serde(default)]
    pub justify: bool,
}

/// A mano: nunca el texto.
impl fmt::Debug for TextEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextEdit")
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

impl TextEdit {
    fn paragraph(&self) -> Element {
        Element::Paragraph {
            at: self.at,
            text: self.text.clone(),
            size: self.size,
            color: self.color,
            style: self.style,
            line_height: self.line_height,
            baseline: self.baseline,
            justify: self.justify,
        }
    }

    fn zone(&self) -> TextZone {
        TextZone {
            page: self.page.saturating_sub(1) as usize,
            at: Rect {
                x0: self.at.x,
                y0: self.at.y,
                x1: self.at.x + self.at.w,
                y1: self.at.y + self.at.h,
            },
        }
    }
}

/// Lo que se puede rechazar sin abrir el archivo.
///
/// # Errors
/// `Unsupported`, con un mensaje en español.
pub(crate) fn check(edits: &[TextEdit]) -> SpResult<()> {
    if edits.is_empty() {
        return Err(refuse("No hay ningún texto que cambiar."));
    }
    if edits.len() > MAX_EDITS {
        return Err(refuse(format!(
            "Hay demasiados párrafos editados: el máximo son {MAX_EDITS}."
        )));
    }
    for edit in edits {
        if edit.page == 0 {
            return Err(refuse("Las páginas se cuentan desde 1."));
        }
        // La caja y la letra, con las reglas de un párrafo; el texto puede ir vacío.
        let probe = TextEdit {
            text: "x".to_owned(),
            ..edit.clone()
        };
        elements::check(&probe.paragraph())?;
    }
    Ok(())
}

/// Los párrafos nuevos, listos para escribirse; `None` si todos se quitan sin más.
///
/// # Errors
/// Los de [`elements::prepare`]: un carácter que no se puede escribir, un texto demasiado largo.
pub(crate) fn prepare(edits: &[TextEdit], ctx: &JobCtx) -> SpResult<Option<Prepared>> {
    let items: Vec<Placed> = edits
        .iter()
        .filter(|e| !e.text.trim().is_empty())
        .map(|e| Placed {
            page: e.page,
            element: e.paragraph(),
        })
        .collect();
    if items.is_empty() {
        return Ok(None);
    }
    elements::prepare(&items, false, &[], ctx).map(Some)
}

/// Las letras (sin espacios) de `glyphs`, partidas en las que caen dentro de alguna zona (cuántas
/// en cada una, en el orden de `zones`) y las de fuera (carácter y centro), ordenadas.
fn split_glyphs(glyphs: &[Glyph], zones: &[&TextZone]) -> (Vec<u32>, Vec<(char, f32, f32)>) {
    let mut inside = vec![0_u32; zones.len()];
    let mut outside = Vec::new();
    for g in glyphs.iter().filter(|g| !g.ch.is_whitespace()) {
        let (x, y) = (
            f32::midpoint(g.bbox.x0, g.bbox.x1),
            f32::midpoint(g.bbox.y0, g.bbox.y1),
        );
        let mut owned = false;
        for (z, n) in zones.iter().zip(&mut inside) {
            if x > z.at.x0 && x < z.at.x1 && y > z.at.y0 && y < z.at.y1 {
                *n += 1;
                owned = true;
            }
        }
        if !owned {
            outside.push((g.ch, x, y));
        }
    }
    outside.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.total_cmp(&b.2))
    });
    (inside, outside)
}

fn not_the_same(page: usize) -> SpError {
    refuse(format!(
        "En la página {} un párrafo ha cambiado desde que se eligió, o comparte su sitio con otro texto: no se generó ninguna copia. Vuelve a elegirlo o usa «Tapar y reescribir».",
        page + 1
    ))
}

fn changed(page: usize) -> SpError {
    SpError::with_user_detail(
        ErrorCode::InvalidOutput,
        format!(
            "Al quitar el texto de la página {} cambiaba algo más de la página: no se generó ninguna copia. Para ese texto usa «Tapar y reescribir».",
            page + 1
        ),
    )
}

/// Píxeles que difieren fuera de `masked` (rectángulos en píxeles: `x0, y0, x1, y1`).
fn differing(a: &RgbaImage, b: &RgbaImage, masked: &[[u32; 4]]) -> usize {
    a.enumerate_pixels()
        .zip(b.pixels())
        .filter(|((x, y, pa), pb)| {
            pa.0.iter()
                .zip(pb.0)
                .any(|(u, v)| u.abs_diff(v) > PIXEL_TOLERANCE)
                && !masked
                    .iter()
                    .any(|m| (m[0]..m[2]).contains(x) && (m[1]..m[3]).contains(y))
        })
        .count()
}

/// Comprueba que en cada caja de `before` están exactamente las letras que se enseñaron
/// (`counts`, en el orden de `zones`): ni otras, ni más (un texto que no se vio y cae ahí).
fn same_letters(
    pdfium: &PdfService,
    before: &Path,
    zones: &[TextZone],
    counts: &[u32],
    ctx: &JobCtx,
) -> SpResult<()> {
    let original = pdfium.open(before, None)?;
    let mut pages: Vec<usize> = zones.iter().map(|z| z.page).collect();
    pages.sort_unstable();
    pages.dedup();
    for page in pages {
        ctx.check()?;
        let (here, expected): (Vec<&TextZone>, Vec<u32>) = zones
            .iter()
            .zip(counts)
            .filter(|(z, _)| z.page == page)
            .map(|(z, n)| (z, *n))
            .unzip();
        if split_glyphs(&original.page_glyphs(page)?, &here).0 != expected {
            return Err(not_the_same(page));
        }
    }
    Ok(())
}

/// Comprueba que, de `before` a `after`, en las páginas de `zones` solo ha cambiado lo que hay
/// dentro de ellas (lo que se ve y las letras que hay), y que dentro ya no queda texto.
fn verify(
    pdfium: &PdfService,
    before: &Path,
    after: &Path,
    zones: &[TextZone],
    ctx: &JobCtx,
) -> SpResult<()> {
    let original = pdfium.open(before, None)?;
    let copy = pdfium.open(after, None)?;
    if original.page_count() != copy.page_count() {
        return Err(changed(0));
    }
    let mut pages: Vec<usize> = zones.iter().map(|z| z.page).collect();
    pages.sort_unstable();
    pages.dedup();
    for page in pages {
        ctx.check()?;
        let (width, height) = original.page_size_pt(page);
        if copy.page_size_pt(page) != (width, height) || !(width > 0.0 && height > 0.0) {
            return Err(changed(page));
        }
        let scale = COMPARE_SCALE.min((MAX_COMPARE_PIXELS / (width * height)).sqrt());
        let side = (width * scale).round().max(1.0) as u32;
        let (a, b) = (
            original.render_page(page, side)?,
            copy.render_page(page, side)?,
        );
        if a.dimensions() != b.dimensions() {
            return Err(changed(page));
        }
        let px = a.width() as f32 / width;
        let here: Vec<&TextZone> = zones.iter().filter(|z| z.page == page).collect();
        let masked: Vec<[u32; 4]> = here
            .iter()
            .map(|z| {
                [
                    ((z.at.x0 - MARGIN) * px).floor().max(0.0) as u32,
                    ((z.at.y0 - MARGIN) * px).floor().max(0.0) as u32,
                    ((z.at.x1 + MARGIN) * px).ceil().max(0.0) as u32,
                    ((z.at.y1 + MARGIN) * px).ceil().max(0.0) as u32,
                ]
            })
            .collect();
        let total = (a.width() as usize) * (a.height() as usize);
        if differing(&a, &b, &masked) * 1_000_000 > total * CHANGED_PER_MILLION {
            return Err(changed(page));
        }
        let (_, kept) = split_glyphs(&original.page_glyphs(page)?, &here);
        let (left, now) = split_glyphs(&copy.page_glyphs(page)?, &here);
        // Dentro no puede quedar texto (el que viviera en un formulario no se ha quitado).
        if left.iter().any(|&n| n > 0) {
            return Err(not_editable(page));
        }
        // Fuera, las mismas letras en el mismo sitio: ni una menos.
        let same = kept.len() == now.len()
            && kept.iter().zip(&now).all(|(a, b)| {
                a.0 == b.0 && (a.1 - b.1).abs() <= GLYPH_SLACK && (a.2 - b.2).abs() <= GLYPH_SLACK
            });
        if !same {
            return Err(changed(page));
        }
    }
    Ok(())
}

fn not_editable(page: usize) -> SpError {
    refuse(format!(
        "En la página {} hay un párrafo cuyo texto no se puede quitar (es una imagen o va dentro de un bloque que no se puede tocar): no se generó ninguna copia. Para ese texto usa «Tapar y reescribir».",
        page + 1
    ))
}

/// Quita los párrafos de `edits` y escribe los nuevos (`prepared`, de [`prepare`]). Conserva la
/// protección de la entrada.
///
/// # Errors
/// `Unsupported` si una página no existe, un párrafo no tiene texto que quitar o comparte texto
/// con lo de alrededor; `InvalidOutput` si al quitarlo cambia algo más de la página; los de
/// PDFium, [`rewrite`] y [`elements::apply`]. Ningún error lleva texto del documento.
pub(crate) fn edit(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    (input, facts, given): (&str, &Facts, Option<&str>),
    (edits, prepared): (&[TextEdit], Option<Prepared>),
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    if edits.iter().any(|e| e.page > facts.pages) {
        return Err(refuse("Uno de los párrafos va a una página que no existe."));
    }
    let password = facts.opening_password(given);
    // PDFium trabaja sobre una copia: si hay cifrado, sin él (se borra en cuanto se usa).
    let plain = if facts.encrypted {
        let plain = job.work.path().join("abierto.pdf");
        let mut args: Vec<String> = password_arg(password).into_iter().collect();
        args.extend(["--decrypt", input, path_text(&plain)?].map(str::to_owned));
        job.qpdf(&args)?;
        Some(plain)
    } else {
        None
    };
    let source = plain.as_deref().unwrap_or_else(|| Path::new(input));

    let zones: Vec<TextZone> = edits.iter().map(TextEdit::zone).collect();
    let stripped = job.work.path().join("sin-texto.pdf");
    let ctx = job.ctx;
    let counts: Vec<u32> = edits.iter().map(|e| e.glyphs).collect();
    let outcome = same_letters(pdfium, source, &zones, &counts, ctx)
        .and_then(|()| pdfium.remove_text(source, &stripped, &zones, &|| ctx.check()))
        .and_then(|removed| match removed.iter().position(|&n| n == 0) {
            Some(i) => Err(not_editable(zones[i].page)),
            None => Ok(()),
        })
        .and_then(|()| {
            ctx.progress(0.45, "comprobando la página");
            verify(pdfium, source, &stripped, &zones, ctx)
        });
    if let Some(plain) = &plain {
        let _ = std::fs::remove_file(plain);
    }
    if outcome.is_err() {
        let _ = std::fs::remove_file(&stripped);
    }
    outcome?;

    // Las etiquetas apuntaban al texto que ya no está.
    let tagged = lopdf::Document::load(&stripped).is_ok_and(|doc| {
        doc.catalog()
            .is_ok_and(|catalog| catalog.has(b"StructTreeRoot"))
    });
    if tagged {
        notices.push(TAGS_NOTICE.to_owned());
    }
    let grown = edits.iter().any(|e| {
        !e.text.trim().is_empty()
            && elements::paragraph_overflows(
                &e.at,
                &e.text,
                e.size,
                e.style,
                (e.line_height, e.baseline),
            )
    });

    // Con la protección del original.
    let options: Vec<String> = if facts.encrypted {
        std::iter::once(format!("--copy-encryption={input}"))
            .chain(password.map(|p| format!("--encryption-file-password={p}")))
            .collect()
    } else {
        Vec::new()
    };
    let bare = job.work.path().join("sin-texto-protegido.pdf");
    let target = if prepared.is_some() {
        bare.as_path()
    } else {
        out
    };
    rewrite(job, path_text(&stripped)?, None, None, &options, target)?;
    let _ = std::fs::remove_file(&stripped);

    let Some(prepared) = prepared else {
        return Ok(Expected {
            password: password.map(str::to_owned),
            encrypted: facts.encrypted,
            needs_password: !facts.opens_without_password,
            same_as: Some(facts.protection.clone()),
        });
    };
    job.ctx.progress(0.6, "escribiendo");
    notices.push(FONT_NOTICE.to_owned());
    if grown {
        notices.push(GROWN_NOTICE.to_owned());
    }
    let bare_text = path_text(&bare)?.to_owned();
    let expected = elements::apply(job, &bare_text, facts, given, prepared, out, notices);
    // El aviso general de etiquetas sobra junto al de este paso.
    if tagged {
        notices.retain(|n| n != crate::overlay::TAGGED);
    }
    let _ = std::fs::remove_file(&bare);
    expected
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use image::Rgba;

    use super::*;

    #[test]
    fn a_pale_shading_that_disappears_counts_as_a_change() {
        let white = RgbaImage::from_pixel(20, 20, Rgba([255, 255, 255, 255]));
        let mut shaded = white.clone();
        for x in 0..10 {
            shaded.put_pixel(x, 5, Rgba([0xE6, 0xE6, 0xE6, 255]));
        }
        assert_eq!(differing(&shaded, &white, &[]), 10);
        // Lo de dentro de la caja no cuenta; el ruido mínimo, tampoco.
        assert_eq!(differing(&shaded, &white, &[[0, 0, 20, 10]]), 0);
        let mut noise = white.clone();
        noise.put_pixel(3, 3, Rgba([250, 250, 250, 255]));
        assert_eq!(differing(&noise, &white, &[]), 0);
    }
}
