//! La copia que conserva el texto de las páginas sin zonas. Se arma desde cero ([`super::rebuild`])
//! sobre la copia aplanada: de cada página conservada entran su contenido, lo que este nombra y sus
//! enlaces.
//!
//! Una página sin zonas pasa a ser imagen si comparte algo con una tachada ([`super::exposure`]),
//! si su texto (visible o no) o sus objetos ([`super::leftovers`]) repiten una palabra tachada, si
//! tiene contenido en capas o alguna anotación a la vista que no se pudo aplanar, o si copiada no
//! se ve igual.
//! Al final no puede quedar ninguna palabra en ningún objeto, o no hay copia.
//!
//! Lo que no se puede evitar: una fuente que también usan las demás páginas sigue teniendo las
//! formas de las letras que se usaron en las tachadas.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use lopdf::{Document, ObjectId};
use sp_core::{ErrorCode, SpError, SpResult};
use sp_organize::path_text;
use sp_pdf::PdfDoc;

use super::exposure::{self, Marks};
use super::leftovers::{self, Search};
use super::raster::{self, Shape, picture};
use super::rebuild::{self, Builder, Link, PageSource, Target};
use super::words::Words;
use super::{Pager, Task, UNFAITHFUL, invalid};
use crate::job::{Job, password_arg};
use crate::objects::unreviewable;

/// Peso máximo de la copia descomprimida que se carga en memoria.
const MAX_OPENED: u64 = 768 * 1024 * 1024;
/// Resolución y ancho máximo con los que se compara cada página copiada con la original.
const COMPARE_DPI: f64 = 96.0;
const COMPARE_MAX_WIDTH: f64 = 1600.0;
/// Diferencia de un canal que se nota, y cuántos píxeles así se perdonan.
const TOLERANCE: u8 = 12;
const ALLOWED_PIXELS: usize = 4;

const TOO_LARGE: &str = "El PDF es demasiado grande para tacharlo conservando el texto: usa la copia segura (todo como imagen) o divídelo antes.";
const NOT_CLEAN: &str = "No se generó ninguna copia: parte del texto tachado seguiría dentro del archivo. Usa la copia segura (todo como imagen).";

/// De dónde sale la copia y qué no puede llevar.
pub(super) struct Source<'a> {
    pub flat: &'a Path,
    pub password: Option<&'a str>,
    pub words: &'a Words,
    /// El texto de cada página fuera de sus zonas, se vea o no.
    pub elsewhere: &'a [String],
}

pub(super) struct Kept {
    /// Páginas sin zonas que han pasado a ser imagen (índices base 0).
    pub forced: BTreeSet<usize>,
    pub dropped_links: bool,
    /// Había anotaciones que solo salían al imprimir.
    pub print_only: bool,
}

/// La copia aplanada, sin cifrar y con los flujos sin comprimir, cargada en memoria.
fn load(job: &mut Job<'_>, flat: &Path, password: Option<&str>) -> SpResult<Document> {
    let opened = job.work.path().join("abierto-plano.pdf");
    let mut args: Vec<String> = password_arg(password).into_iter().collect();
    args.extend(
        [
            path_text(flat)?,
            "--decrypt",
            "--object-streams=disable",
            "--decode-level=specialized",
            "--stream-data=uncompress",
            path_text(&opened)?,
        ]
        .map(str::to_owned),
    );
    job.qpdf(&args)?;
    let doc = if fs::metadata(&opened)?.len() > MAX_OPENED {
        Err(SpError::with_user_detail(ErrorCode::TooLarge, TOO_LARGE))
    } else {
        Document::load(&opened).map_err(|_| unreviewable())
    };
    // Llevan el documento sin cifrar; si no se pueden borrar, se van con el temporal.
    let _ = fs::remove_file(&opened);
    let _ = fs::remove_file(flat);
    doc
}

/// Tiene alguna anotación a la vista que no es un enlace: aplanar no pudo con ella (no trae
/// apariencia, o lleva un archivo o multimedia) y la copia no la llevaría.
fn has_unflattened(doc: &Document, page: ObjectId) -> bool {
    // `Invisible`, `Hidden` y `NoView`.
    const NOT_ON_SCREEN: i64 = 1 | 2 | 32;
    annotations(doc, page).any(|(subtype, flags)| {
        !matches!(subtype, b"Link" | b"Popup") && flags & NOT_ON_SCREEN == 0
    })
}

/// Tiene alguna anotación que no se ve en pantalla pero sí al imprimir: la copia no la lleva.
fn has_print_only(doc: &Document, page: ObjectId) -> bool {
    // `Hidden`, `Print` y `NoView`.
    const HIDDEN_PRINT_NO_VIEW: i64 = 2 | 4 | 32;
    annotations(doc, page)
        .any(|(subtype, flags)| subtype != b"Popup" && flags & HIDDEN_PRINT_NO_VIEW == 4 | 32)
}

/// El tipo y las marcas de cada anotación de la página.
fn annotations(doc: &Document, page: ObjectId) -> impl Iterator<Item = (&[u8], i64)> {
    doc.get_dictionary(page)
        .ok()
        .and_then(|p| p.get(b"Annots").ok())
        .and_then(|a| rebuild::resolve(doc, a).as_array().ok())
        .into_iter()
        .flatten()
        .filter_map(move |annotation| {
            let annotation = rebuild::dict_of(doc, annotation)?;
            let flags = annotation
                .get(b"F")
                .ok()
                .and_then(|f| rebuild::resolve(doc, f).as_i64().ok())
                .unwrap_or(0);
            Some((rebuild::name_of(doc, annotation, b"Subtype"), flags))
        })
}

/// Las dos páginas se ven igual.
fn same_look(
    original: &PdfDoc<'_>,
    copy: &PdfDoc<'_>,
    index: usize,
    page: &Shape,
) -> SpResult<bool> {
    let natural = f64::from(page.size.0) * page.unit / 72.0 * COMPARE_DPI;
    let width = natural.clamp(64.0, COMPARE_MAX_WIDTH);
    // Una página altísima no puede pasar del tope de píxeles.
    let ratio = f64::from(page.size.1) / f64::from(page.size.0);
    let width = width.min((raster::MAX_PIXELS / ratio).sqrt());
    let a = raster::render(original, index, width)?;
    let b = raster::render(copy, index, width)?;
    if a.dimensions() != b.dimensions() {
        return Ok(false);
    }
    let different = a
        .pixels()
        .zip(b.pixels())
        .filter(|(a, b)| a.0.iter().zip(b.0).any(|(&a, b)| a.abs_diff(b) > TOLERANCE))
        .take(ALLOWED_PIXELS + 1)
        .count();
    Ok(different <= ALLOWED_PIXELS)
}

/// La copia con las páginas `forced` (además de las tachadas) como imagen, y si se ha descartado
/// algún enlace.
fn assemble(
    job: &Job<'_>,
    task: &Task<'_>,
    plain: &Document,
    sources: &[PageSource],
    forced: &BTreeSet<usize>,
    words: &Words,
) -> SpResult<(Document, bool)> {
    let indices: HashMap<ObjectId, usize> =
        sources.iter().enumerate().map(|(i, s)| (s.id, i)).collect();
    let mut builder = Builder::new(plain, sources.len());
    let mut dropped = false;
    let mut original = task.original();
    for (index, (page, source)) in task.pages.iter().zip(sources).enumerate() {
        job.ctx.check()?;
        let areas = task.areas.get(&index);
        if areas.is_some() || forced.contains(&index) {
            let areas = areas.map_or(&[][..], Vec::as_slice);
            let drawn = picture(original.next()?, index, &page.shape, areas)?;
            builder.image_page(index, drawn, &page.shape);
        } else {
            let (links, lost) = rebuild::links(plain, source.id, &indices);
            dropped |= lost;
            let safe: Vec<Link> = links
                .into_iter()
                .filter(|link| match &link.target {
                    // Una dirección que repite lo tachado no se conserva.
                    Target::Uri(uri) => {
                        let leaks = words.in_bytes(uri);
                        dropped |= leaks;
                        !leaks
                    }
                    Target::Page(..) => true,
                })
                .collect();
            builder.kept_page(index, source, safe)?;
        }
    }
    Ok((builder.finish(), dropped))
}

/// Escribe en `target` (sin cifrar) la copia que conserva el texto.
///
/// # Errors
/// `InvalidOutput` si alguna palabra tachada seguiría dentro; `TooLarge`; los de qpdf y PDFium.
pub(super) fn build(
    job: &mut Job<'_>,
    task: &Task<'_>,
    source: &Source<'_>,
    target: &Path,
) -> SpResult<Kept> {
    let plain = load(job, source.flat, source.password)?;
    let ids: Vec<ObjectId> = plain.get_pages().into_values().collect();
    if ids.len() != task.pages.len() {
        return Err(unreviewable());
    }
    let sources = ids
        .iter()
        .map(|&id| rebuild::page_source(&plain, id))
        .collect::<SpResult<Vec<_>>>()?;

    let mut redacted = Marks::default();
    for &index in task.areas.keys() {
        redacted.add(exposure::marks(&plain, &sources[index]));
    }
    let mut forced = BTreeSet::new();
    for (index, page) in sources.iter().enumerate() {
        if task.areas.contains_key(&index) {
            continue;
        }
        job.ctx.check()?;
        let marks = exposure::marks(&plain, page);
        if marks.shares(&redacted)
            || marks.layered
            || has_unflattened(&plain, page.id)
            || source.words.in_text(&source.elsewhere[index])
        {
            forced.insert(index);
        }
    }

    let print_only = ids.iter().any(|&id| has_print_only(&plain, id));
    let search = Search::new(source.words);
    // Cada vuelta añade páginas a las que son imagen, hasta que ninguna da motivo.
    loop {
        job.ctx.progress(0.4, "componiendo");
        let (mut copy, dropped_links) =
            assemble(job, task, &plain, &sources, &forced, source.words)?;
        let _ = fs::remove_file(target);
        copy.save(target)?;
        let mut drawn = Pager::new(task.pdfium, target, None);
        let mut original = task.original();
        if drawn.next()?.page_count() != task.pages.len() {
            return Err(invalid(UNFAITHFUL));
        }
        let kinds = leftovers::kinds(&copy);
        let numbers: Vec<ObjectId> = copy.get_pages().into_values().collect();
        let mut more = Vec::new();
        for (index, page) in task.pages.iter().enumerate() {
            job.ctx.check()?;
            if task.areas.contains_key(&index) || forced.contains(&index) {
                continue;
            }
            if search.in_page(&copy, &kinds, numbers[index])
                || !same_look(original.next()?, drawn.next()?, index, &page.shape)?
            {
                more.push(index);
            }
        }
        if more.is_empty() {
            if search.anywhere(&copy) {
                return Err(invalid(NOT_CLEAN));
            }
            return Ok(Kept {
                forced,
                dropped_links,
                print_only,
            });
        }
        forced.extend(more);
    }
}
