//! Redactar (tachar de verdad): lo que queda bajo una zona negra no está en la copia.
//!
//! **Por defecto** cada página de la copia es solo la imagen de lo que enseña el visor (anotaciones
//! y campos incluidos), con las zonas pintadas sobre los píxeles. La copia se escribe desde cero,
//! página a página: no hay fuentes, texto, enlaces, recursos compartidos ni nada del original. Lo
//! que se ve en otra parte sigue viéndose: se avisa de las páginas donde se repite lo tachado.
//!
//! **Conservando el texto** (`keep_text`, ver [`keep`]) las páginas sin zonas se copian, salvo las
//! que compartan algo con una tachada, repitan lo tachado, tengan capas o no se puedan copiar tal
//! cual. Es un esfuerzo, no una garantía.
//!
//! Comprobado con qpdf 12.4.2: `--empty --pages` conserva lo que cuelga de las páginas elegidas
//! aunque venga de las que no (respuestas de notas, patrones de recursos comunes, hilos de
//! artículo), por eso no se usa. Comprobado con la PDFium incluida: dibuja los campos y las notas
//! sin apariencia, no dibuja las capas apagadas, da el tamaño de página en unidades del PDF (sin
//! `/UserUnit`) y la posición de cada letra en coordenadas de la página sin girar.

mod exposure;
mod keep;
mod leftovers;
mod raster;
mod rebuild;
mod scan;
mod words;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sp_core::{ErrorCode, SpError, SpResult};
use sp_organize::path_text;
use sp_pdf::{PdfDoc, PdfService, TextChar};

use self::raster::{ImagePdf, Shape, picture};
use self::words::Words;
use crate::crop::{to_page, viewer_size};
use crate::deliver::Expected;
use crate::elements::Box2;
use crate::flatten;
use crate::inspect::Facts;
use crate::job::Job;
use crate::objects::unreviewable;
use crate::overlay::{self, Rect, View};

/// Zonas que se admiten en una tarea.
const MAX_AREAS: usize = 500;
/// Coordenada más grande que se admite.
const MAX_COORDINATE: f32 = 20_000.0;

const ALL_IMAGES: &str = "Todas las páginas de la copia son ahora imágenes: su texto ya no se puede seleccionar ni buscar (puedes recuperarlo con «PDF con OCR»).";
const LOST_ALL: &str = "La copia no conserva enlaces, marcadores, metadatos, adjuntos, capas, formularios ni comentarios: solo lo que se ve.";
const LOST: &str = "La copia no conserva marcadores, metadatos, adjuntos, etiquetado de accesibilidad, capas, JavaScript ni la numeración propia de las páginas. En las demás páginas, los comentarios y formularios quedan como dibujo: ya no se pueden editar.";
const NOT_GUARANTEED: &str = "Al conservar el texto no se puede garantizar que no quede nada de lo tachado: revisa la copia antes de compartirla.";
const DROPPED_LINKS: &str = "Se quitaron algunos enlaces que no llevaban a una página del documento ni a una dirección web segura de conservar.";
const SHORT_WORDS: &str = "Las palabras de menos de 4 caracteres no se han buscado sueltas en el resto del documento: solo junto con lo demás de su zona, si entre todo llegan a 4.";
const PRINT_ONLY: &str = "Las anotaciones que solo salían al imprimir no están en la copia.";
const NO_TEXT: &str = "Bajo las zonas no había texto que se pudiera leer, así que no se ha buscado si se repite en otras partes.";
const UNFAITHFUL: &str = "No se generó ninguna copia: el resultado no se veía como debía.";
const DYNAMIC_XFA: &str = "Es un formulario XFA dinámico: la copia es solo la imagen de lo que se ve, sin el formulario, pero no se ha buscado si lo que dicen sus campos se repite en otras partes.";

/// Una zona que tachar.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct RedactArea {
    /// Base 1.
    pub page: u32,
    /// En coordenadas del visor de esa página.
    pub at: Box2,
}

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

fn invalid(why: &str) -> SpError {
    SpError::with_user_detail(ErrorCode::InvalidOutput, why)
}

/// Lo que se puede rechazar sin abrir el PDF.
///
/// # Errors
/// `Unsupported` si no hay zonas, son demasiadas o alguna no es un rectángulo válido.
pub(crate) fn check(areas: &[RedactArea]) -> SpResult<()> {
    if areas.is_empty() {
        return Err(refuse("Marca al menos una zona."));
    }
    if areas.len() > MAX_AREAS {
        return Err(refuse(format!(
            "Son demasiadas zonas (máximo {MAX_AREAS})."
        )));
    }
    let valid = |a: &RedactArea| {
        let at = a.at;
        [at.x, at.y, at.w, at.h]
            .iter()
            .all(|n| n.is_finite() && n.abs() <= MAX_COORDINATE)
            && at.w >= 1.0
            && at.h >= 1.0
    };
    if !areas.iter().all(valid) {
        return Err(refuse("Alguna zona no es válida."));
    }
    Ok(())
}

/// «la página 2» o «las páginas 1, 3 y 4».
fn pages_text(pages: &BTreeSet<u32>) -> String {
    let all: Vec<String> = pages.iter().map(u32::to_string).collect();
    match all.split_last() {
        Some((last, [])) => format!("la página {last}"),
        Some((last, rest)) => format!("las páginas {} y {last}", rest.join(", ")),
        None => String::new(),
    }
}

fn redacted_notice(pages: &BTreeSet<u32>) -> String {
    let which = pages_text(pages);
    if pages.len() == 1 {
        let which = which.replacen("la", "La", 1);
        format!(
            "{which} es ahora imagen: su texto ya no se puede seleccionar ni buscar (puedes recuperarlo con «PDF con OCR»)."
        )
    } else {
        let which = which.replacen("las", "Las", 1);
        format!(
            "{which} son ahora imágenes: su texto ya no se puede seleccionar ni buscar (puedes recuperarlo con «PDF con OCR»)."
        )
    }
}

fn forced_notice(pages: &BTreeSet<u32>) -> String {
    let which = pages_text(pages);
    if pages.len() == 1 {
        format!(
            "También pasó a imagen {which}: compartía contenido con una tachada, repetía texto tachado o no se podía copiar tal cual. Lo que en ella se ve, sigue viéndose."
        )
    } else {
        format!(
            "También pasaron a imagen {which}: compartían contenido con una tachada, repetían texto tachado o no se podían copiar tal cual. Lo que en ellas se ve, sigue viéndose."
        )
    }
}

fn repeated_notice(pages: &BTreeSet<u32>) -> String {
    let check = if pages.len() == 1 {
        "Revísala"
    } else {
        "Revísalas"
    };
    format!(
        "Ojo: parte de lo que tachaste también se ve o se lee en {} del original, fuera de las zonas. {check}: lo que se vea ahí sigue sin tachar.",
        pages_text(pages)
    )
}

/// Páginas que se usan antes de cerrar y volver a abrir un documento.
const PAGES_PER_OPEN: usize = 8;

/// Un documento que se vuelve a abrir cada pocas páginas: PDFium guarda en memoria, mientras sigue
/// abierto, los datos de todo lo que ha leído (en un escaneado, casi el archivo entero).
struct Pager<'a> {
    pdfium: &'a PdfService,
    path: &'a Path,
    password: Option<&'a str>,
    doc: Option<PdfDoc<'a>>,
    used: usize,
}

impl<'a> Pager<'a> {
    fn new(pdfium: &'a PdfService, path: &'a Path, password: Option<&'a str>) -> Self {
        Self {
            pdfium,
            path,
            password,
            doc: None,
            used: 0,
        }
    }

    /// El documento, para trabajar con **una** página.
    fn next(&mut self) -> SpResult<&PdfDoc<'a>> {
        if self.used >= PAGES_PER_OPEN {
            self.doc = None;
        }
        let doc = match self.doc.take() {
            Some(doc) => doc,
            None => {
                self.used = 0;
                self.pdfium.open(self.path, self.password)?
            }
        };
        self.used += 1;
        Ok(self.doc.insert(doc))
    }
}

/// Una página del documento de partida.
struct Page {
    view: View,
    shape: Shape,
}

fn read_pages(
    job: &mut Job<'_>,
    input: &str,
    password: Option<&str>,
    mut original: Pager<'_>,
) -> SpResult<(Vec<Page>, bool)> {
    let (objects, refs) = overlay::read(job, input, password)?;
    if refs.len() != original.next()?.page_count() {
        return Err(unreviewable());
    }
    let pages = (1..)
        .zip(0..refs.len())
        .map(|(number, index)| {
            let (_, dict) = overlay::page(&objects, &refs, number)?;
            let view = overlay::view(&objects, number, dict)?;
            let unit = objects.get(dict, "/UserUnit").as_f64().unwrap_or(1.0);
            let size = original.next()?.page_size_pt(index);
            if !(unit.is_finite() && unit > 0.0 && size.0 > 0.0 && size.1 > 0.0) {
                return Err(refuse(format!(
                    "La página {number} tiene unas medidas que no permiten convertirla en imagen."
                )));
            }
            // Lo que se coloca y lo que se pinta tienen que ser la misma zona.
            let (w, h) = viewer_size(&view);
            if (w - f64::from(size.0)).abs() > 1.0 || (h - f64::from(size.1)).abs() > 1.0 {
                return Err(unreviewable());
            }
            Ok(Page {
                view,
                shape: Shape { size, unit },
            })
        })
        .collect::<SpResult<_>>()?;
    Ok((pages, flatten::dynamic_xfa(&objects)))
}

/// Las zonas de cada página (índice base 0).
fn by_page(areas: &[RedactArea], pages: &[Page]) -> SpResult<BTreeMap<usize, Vec<Box2>>> {
    let mut found: BTreeMap<usize, Vec<Box2>> = BTreeMap::new();
    for area in areas {
        let index = usize::try_from(area.page)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .filter(|&i| i < pages.len())
            .ok_or_else(|| {
                refuse(format!(
                    "La página {} no existe: el PDF tiene {}.",
                    area.page,
                    pages.len()
                ))
            })?;
        let (width, height) = pages[index].shape.size;
        let at = area.at;
        if at.x >= width || at.y >= height || at.x + at.w <= 0.0 || at.y + at.h <= 0.0 {
            return Err(refuse(format!(
                "Una zona de la página {} queda fuera de la página.",
                area.page
            )));
        }
        found.entry(index).or_default().push(at);
    }
    Ok(found)
}

fn inside(c: &TextChar, r: Rect) -> bool {
    c.bounds.is_some_and(|b| {
        let [x0, y0, x1, y1] = b.map(f64::from);
        let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3]
    })
}

/// Lo que dice el documento: bajo las zonas y fuera de ellas.
struct Said {
    /// Trozos seguidos de texto bajo alguna zona.
    covered: BTreeSet<String>,
    /// De cada página, todo lo que se lee fuera de sus zonas, se vea o no.
    elsewhere: Vec<String>,
}

impl Said {
    fn add(&mut self, index: usize, chars: &[TextChar], zones: &[Rect]) {
        let mut run = String::new();
        let covered = &mut self.covered;
        let mut keep = |run: &mut String| {
            if !run.trim().is_empty() {
                covered.insert(run.trim().to_owned());
            }
            run.clear();
        };
        let rest = &mut self.elsewhere[index];
        for c in chars {
            let hidden = zones.iter().any(|&z| inside(c, z));
            if hidden && !c.ch.is_control() {
                run.push(c.ch);
                rest.push(' ');
            } else {
                // Un espacio sin caja puede quedar dentro de un trozo; lo demás lo corta.
                if c.ch == ' ' && !run.is_empty() {
                    run.push(' ');
                } else {
                    keep(&mut run);
                }
                rest.push(c.ch);
            }
        }
        keep(&mut run);
        rest.push('\n');
    }

    /// Apunta lo de `doc`. Se hace con el original y con la copia aplanada, donde lo que decían
    /// las anotaciones y los campos ya es texto de la página.
    fn read(
        &mut self,
        job: &Job<'_>,
        mut doc: Pager<'_>,
        pages: &[Page],
        areas: &BTreeMap<usize, Vec<Box2>>,
    ) -> SpResult<()> {
        if doc.next()?.page_count() != pages.len() {
            return Err(unreviewable());
        }
        for (index, page) in pages.iter().enumerate() {
            job.ctx.check()?;
            let zones: Vec<Rect> = areas
                .get(&index)
                .into_iter()
                .flatten()
                .map(|a| to_page(&page.view, [a.x, a.y, a.w, a.h].map(f64::from)))
                .collect();
            let chars = doc.next()?.page_chars(index)?;
            self.add(index, &chars, &zones);
        }
        Ok(())
    }
}

impl Said {
    /// Apunta lo que dicen las anotaciones y los campos de `doc` sin aplanarlo: entero bajo una
    /// zona si su caja la toca, y si no, fuera de ellas. Más grueso que leerlo aplanado (un campo
    /// medio tapado cuenta entero como tachado), pero solo decide avisos.
    fn read_annotations(
        &mut self,
        job: &Job<'_>,
        mut doc: Pager<'_>,
        pages: &[Page],
        areas: &BTreeMap<usize, Vec<Box2>>,
    ) -> SpResult<()> {
        for (index, page) in pages.iter().enumerate() {
            job.ctx.check()?;
            let zones: Vec<Rect> = areas
                .get(&index)
                .into_iter()
                .flatten()
                .map(|a| to_page(&page.view, [a.x, a.y, a.w, a.h].map(f64::from)))
                .collect();
            for found in doc.next()?.annotation_texts(index)? {
                let [x0, y0, x1, y1] = found.rect.map(f64::from);
                let touches = |z: &Rect| x0 < z[2] && z[0] < x1 && y0 < z[3] && z[1] < y1;
                if zones.iter().any(touches) {
                    self.covered.insert(found.text.trim().to_owned());
                } else {
                    let rest = &mut self.elsewhere[index];
                    rest.push_str(&found.text);
                    rest.push('\n');
                }
            }
        }
        Ok(())
    }
}

/// Las zonas se ven negras en la copia.
fn blacked_out(copy: &PdfDoc<'_>, index: usize, page: &Shape, areas: &[Box2]) -> SpResult<bool> {
    let natural = f64::from(page.size.0) * page.unit / 72.0 * 96.0;
    let width = natural.clamp(64.0, 1600.0);
    // Una página altísima no puede pasar del tope de píxeles.
    let ratio = f64::from(page.size.1) / f64::from(page.size.0);
    let image = raster::render(copy, index, width.min((raster::MAX_PIXELS / ratio).sqrt()))?;
    Ok(areas.iter().all(|area| {
        let (x0, y0, x1, y1) = raster::pixels(area, page.size, image.dimensions(), 0);
        // Un píxel hacia dentro: el borde se mezcla al reducir.
        (y0 + 1..y1.saturating_sub(1))
            .all(|y| (x0 + 1..x1.saturating_sub(1)).all(|x| image.get_pixel(x, y).0[0] < 48))
    }))
}

/// Todo lo que hace falta saber para armar la copia.
struct Task<'a> {
    pdfium: &'a PdfService,
    input: &'a Path,
    password: Option<&'a str>,
    pages: &'a [Page],
    areas: &'a BTreeMap<usize, Vec<Box2>>,
}

impl<'a> Task<'a> {
    fn original(&self) -> Pager<'a> {
        Pager::new(self.pdfium, self.input, self.password)
    }

    /// La copia que es toda imágenes, escrita en `target` página a página.
    fn images(&self, job: &Job<'_>, target: &Path) -> SpResult<()> {
        let mut pdf = ImagePdf::create(target)?;
        let mut original = self.original();
        for (index, page) in self.pages.iter().enumerate() {
            job.ctx.check()?;
            job.ctx.progress(
                0.3 + 0.55 * index as f32 / self.pages.len() as f32,
                "tachando",
            );
            let areas = self.areas.get(&index).map_or(&[][..], Vec::as_slice);
            let drawn = picture(original.next()?, index, &page.shape, areas)?;
            pdf.page(&drawn, &page.shape)?;
        }
        pdf.finish()
    }

    /// # Errors
    /// `InvalidOutput` si `built` no tiene las páginas o alguna zona no se ve negra.
    fn check_built(&self, job: &Job<'_>, built: &Path) -> SpResult<()> {
        let mut copy = Pager::new(self.pdfium, built, None);
        if copy.next()?.page_count() != self.pages.len() {
            return Err(invalid(UNFAITHFUL));
        }
        for (&index, areas) in self.areas {
            job.ctx.check()?;
            if !blacked_out(copy.next()?, index, &self.pages[index].shape, areas)? {
                return Err(invalid(UNFAITHFUL));
            }
        }
        Ok(())
    }
}

/// Pasa `built` a `out` con la protección del original.
fn protect(
    job: &mut Job<'_>,
    (input, facts, password): (&str, &Facts, Option<&str>),
    built: PathBuf,
    rewrite: bool,
    out: &Path,
) -> SpResult<()> {
    if !facts.encrypted && !rewrite {
        fs::rename(&built, out)?;
        return Ok(());
    }
    let mut args = vec![path_text(&built)?.to_owned()];
    if facts.encrypted {
        args.push(format!("--copy-encryption={input}"));
        args.extend(password.map(|p| format!("--encryption-file-password={p}")));
    }
    args.push(path_text(out)?.to_owned());
    job.qpdf(&args)?;
    let _ = fs::remove_file(&built);
    Ok(())
}

fn numbered<'a>(indices: impl Iterator<Item = &'a usize>) -> BTreeSet<u32> {
    indices.filter_map(|&i| u32::try_from(i + 1).ok()).collect()
}

pub(crate) fn redact(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    (input, facts, given): (&str, &Facts, Option<&str>),
    (areas, keep_text): (&[RedactArea], bool),
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    let measured = Pager::new(pdfium, Path::new(input), password);
    let (pages, xfa) = read_pages(job, input, password, measured)?;
    let areas = by_page(areas, &pages)?;

    let mut said = Said {
        covered: BTreeSet::new(),
        elsewhere: vec![String::new(); pages.len()],
    };
    let task = Task {
        pdfium,
        input: Path::new(input),
        password,
        pages: &pages,
        areas: &areas,
    };
    said.read(job, task.original(), &pages, &areas)?;
    // Conservando el texto, la copia sale de la aplanada, que además dice lo que se lee en
    // anotaciones y campos; rechaza los formularios XFA dinámicos. La copia segura no la
    // necesita (es la imagen de lo que se ve): lo que dicen se lee de cada página sin aplanar,
    // porque aplanar guarda el documento entero con PDFium y eso retiene en memoria casi todo el
    // archivo (un escaneado largo con un campo no cabría).
    let flat = job.work.path().join("plano.pdf");
    if keep_text {
        flatten::flatten(job, pdfium, input, facts, given, &flat, &mut Vec::new()).map_err(|e| {
            if e.code == ErrorCode::Unsupported {
                refuse("Es un formulario XFA dinámico o un documento que no se puede revisar: no se puede tachar con seguridad.")
            } else {
                e
            }
        })?;
        said.read(job, Pager::new(pdfium, &flat, password), &pages, &areas)?;
    } else {
        said.read_annotations(job, task.original(), &pages, &areas)?;
    }
    let words = Words::new(said.covered.iter().map(String::as_str));

    let built = job.work.path().join("nuevo.pdf");
    let kept = if keep_text {
        let source = keep::Source {
            flat: &flat,
            password,
            words: &words,
            elsewhere: &said.elsewhere,
        };
        Some(keep::build(job, &task, &source, &built)?)
    } else {
        task.images(job, &built)?;
        None
    };
    task.check_built(job, &built)?;
    protect(job, (input, facts, password), built, keep_text, out)?;

    match &kept {
        Some(kept) => {
            notices.push(redacted_notice(&numbered(areas.keys())));
            if !kept.forced.is_empty() {
                notices.push(forced_notice(&numbered(kept.forced.iter())));
            }
        }
        None => notices.push(ALL_IMAGES.to_owned()),
    }
    let repeated: BTreeSet<u32> = (1_u32..)
        .zip(&said.elsewhere)
        .filter(|(_, text)| words.in_text(text))
        .map(|(number, _)| number)
        .collect();
    if !repeated.is_empty() {
        notices.push(repeated_notice(&repeated));
    }
    if xfa && !keep_text {
        notices.push(DYNAMIC_XFA.to_owned());
    }
    if said.covered.is_empty() {
        notices.push(NO_TEXT.to_owned());
    } else if words.short {
        notices.push(SHORT_WORDS.to_owned());
    }
    match kept {
        Some(kept) => {
            notices.push(LOST.to_owned());
            notices.push(NOT_GUARANTEED.to_owned());
            if kept.dropped_links {
                notices.push(DROPPED_LINKS.to_owned());
            }
            if kept.print_only {
                notices.push(PRINT_ONLY.to_owned());
            }
        }
        None => notices.push(LOST_ALL.to_owned()),
    }

    Ok(Expected {
        password: password.map(str::to_owned),
        encrypted: facts.encrypted,
        needs_password: !facts.opens_without_password,
        same_as: Some(facts.protection.clone()),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn set(pages: &[u32]) -> BTreeSet<u32> {
        pages.iter().copied().collect()
    }

    #[test]
    fn notices_agree_in_number() {
        assert_eq!(pages_text(&set(&[2])), "la página 2");
        assert_eq!(pages_text(&set(&[1, 3, 4])), "las páginas 1, 3 y 4");
        assert!(redacted_notice(&set(&[1])).starts_with("La página 1 es ahora imagen:"));
        assert!(
            redacted_notice(&set(&[1, 3])).starts_with("Las páginas 1 y 3 son ahora imágenes:")
        );
        assert!(
            forced_notice(&set(&[2])).starts_with("También pasó a imagen la página 2: compartía")
        );
        assert!(
            forced_notice(&set(&[2, 4]))
                .starts_with("También pasaron a imagen las páginas 2 y 4: compartían")
        );
        assert!(repeated_notice(&set(&[2, 4])).contains("Revísalas"));
    }
}
