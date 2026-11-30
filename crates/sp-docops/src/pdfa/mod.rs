//! Convertir a PDF/A-2b.
//!
//! 1. qpdf reescribe el original (repara, quita filtros LZW y deja los objetos sueltos).
//! 2. Si a alguna anotación o campo le falta la apariencia, PDFium la dibuja.
//! 3. Con lopdf se arregla lo que PDF/A-2b no admite y tiene arreglo: JavaScript y acciones
//!    prohibidas, adjuntos que no son PDF/A, anotaciones ocultas o multimedia, apariencias,
//!    imágenes interpoladas, funciones de transferencia, recursos heredados, capas, cajas de
//!    página, claves desconocidas, fuentes sin incrustar (ver `fonts.rs`), perfil de salida sRGB
//!    (ver `icc.rs`) y metadatos XMP coherentes con Info (ver `xmp.rs`). Lo que no tiene arreglo
//!    seguro o no se puede comprobar (cifrado, firma, color CMYK, fuentes que no se pueden
//!    incrustar o comprobar, XFA dinámico, JPEG 2000…) se rechaza diciendo por qué.
//! 4. qpdf escribe la copia (fija `/ID`, la versión y los saltos de línea de los flujos).
//! 5. La copia se vuelve a leer y se comprueba, en mundo cerrado, todo lo que pide PDF/A-2b
//!    ([`analyze::audit`]); si algo falla o no se puede comprobar, no se entrega. veraPDF la
//!    valida en las pruebas (`tests/pdfa_rules.rs`: un caso por regla).

mod analyze;
mod encodings;
pub(crate) mod fonts;
mod icc;
pub(crate) mod xmp;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::{ErrorCode, SpError, SpResult};
use sp_organize::path_text;
use sp_pdf::PdfService;

use crate::deliver::Expected;
use crate::inspect::Facts;
use crate::job::Job;
use analyze::{Space, dict, get, name, resolve};

pub(crate) const ENCRYPTED: &str =
    "Este PDF está protegido. Desbloquéalo antes de convertirlo: PDF/A no admite cifrado.";
const SIGNED: &str = "Este PDF tiene una firma digital y convertirlo la invalidaría. Conviértelo a PDF/A antes de firmarlo.";
const DYNAMIC_XFA: &str = "Es un formulario XFA dinámico: no se puede convertir a PDF/A.";
const PORTFOLIO: &str =
    "Es una cartera de PDF (varios documentos en uno): no se puede convertir a PDF/A.";
const BLEND: &str = "El documento usa un modo de fusión de colores que PDF/A no admite.";
const WIDGET: &str = "Un campo del formulario no tiene apariencia y no se pudo dibujar: no se puede convertir a PDF/A.";
const FAILED: &str = "La copia no cumple PDF/A-2b";

const NOTICE_ACTIONS: &str = "Se quitaron el JavaScript y las acciones automáticas o que abren programas: PDF/A no los admite.";
const NOTICE_ATTACHMENTS: &str =
    "Se quitaron los archivos adjuntos que no son PDF/A: PDF/A-2b solo admite adjuntos PDF/A.";
const NOTICE_KEYS: &str = "Se quitaron datos propios de otros programas en anotaciones o campos del formulario (claves que PDF no define); lo que se ve no cambia.";
const NOTICE_XFA: &str = "Se quitó la parte XFA del formulario; los campos siguen.";
const NOTICE_XMP: &str = "Se rehicieron los metadatos XMP a partir de las propiedades del documento: las propiedades adicionales del original (esquemas propios o de extensión) no se conservan.";

fn refuse(reason: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, reason)
}

fn unreviewable() -> SpError {
    SpError::with_user_detail(ErrorCode::InvalidOutput, analyze::UNREADABLE)
}

fn load(path: &Path) -> SpResult<Document> {
    Document::load(path).map_err(|_| unreviewable())
}

fn save(doc: &mut Document, path: &Path) -> SpResult<()> {
    let mut out = BufWriter::new(File::create_new(path)?);
    doc.save_to(&mut out).map_err(|_| unreviewable())?;
    out.into_inner().map_err(|e| e.into_error())?;
    Ok(())
}

/// Convierte `input` (ruta canónica) a PDF/A-2b en `out`.
///
/// # Errors
/// `Unsupported` (con el motivo para el usuario) si no se puede llevar a PDF/A-2b con seguridad;
/// `InvalidOutput` si la copia no pasa la comprobación final; `TooLarge`; los de qpdf y PDFium.
pub(crate) fn convert(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    input: &str,
    facts: &Facts,
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    if facts.encrypted {
        return Err(refuse(ENCRYPTED));
    }
    if facts.signed {
        return Err(refuse(SIGNED));
    }
    sp_pdf::check_layer_input_size(std::fs::metadata(input)?.len())?;
    let ctx = job.ctx;

    // 1. Reescrito por qpdf: lopdf lee mejor lo que qpdf ya ha reparado.
    let normal = job.work.path().join("normal.pdf");
    job.qpdf(&[
        input.to_owned(),
        "--object-streams=disable".to_owned(),
        path_text(&normal)?.to_owned(),
    ])?;
    ctx.check()?;
    let mut doc = load(&normal)?;

    // 2. Apariencias que faltan.
    if needs_redraw(&doc) {
        let drawn = job.work.path().join("dibujado.pdf");
        pdfium.redraw_form_fields(&normal, &drawn, &|| ctx.check())?;
        doc = load(&drawn)?;
    }
    ctx.check()?;

    // 3. Arreglos.
    let library = fonts::Library::system();
    fix(&mut doc, &library, notices)?;
    let fixed = job.work.path().join("arreglado.pdf");
    save(&mut doc, &fixed)?;
    drop(doc);
    ctx.check()?;

    // 4. Escrito por qpdf.
    job.qpdf(&[
        path_text(&fixed)?.to_owned(),
        "--object-streams=generate".to_owned(),
        "--newline-before-endstream".to_owned(),
        "--min-version=1.4".to_owned(),
        path_text(out)?.to_owned(),
    ])?;
    ctx.check()?;

    // 5. Comprobación de la copia.
    let failed = |reason: &str| {
        SpError::with_user_detail(
            ErrorCode::InvalidOutput,
            format!("{FAILED} ({reason}): no se generó ninguna copia."),
        )
    };
    file_structure(&std::fs::read(out)?).map_err(&failed)?;
    let written = load(out)?;
    analyze::audit(&written).map_err(|reason| failed(&reason))?;
    Ok(Expected {
        password: None,
        encrypted: false,
        needs_password: false,
        same_as: None,
    })
}

/// Cabecera y final del archivo (6.1.2 y 6.1.3-3): `%PDF-1.n`, una línea de comentario con
/// cuatro bytes binarios y nada tras el último `%%EOF` salvo un fin de línea.
fn file_structure(bytes: &[u8]) -> Result<(), &'static str> {
    let header = bytes.get(..9).ok_or("archivo vacío")?;
    if !header.starts_with(b"%PDF-1.") || !(b'4'..=b'7').contains(&header[7]) {
        return Err("cabecera");
    }
    let rest = match &bytes[8..] {
        [b'\r', b'\n', rest @ ..] | [b'\n' | b'\r', rest @ ..] => rest,
        _ => return Err("cabecera"),
    };
    match rest {
        [b'%', a, b, c, d, ..] if [a, b, c, d].iter().all(|&&x| x > 127) => {}
        _ => return Err("comentario binario de la cabecera"),
    }
    let end = bytes
        .windows(5)
        .rposition(|w| w == b"%%EOF")
        .ok_or("sin %%EOF")?;
    match &bytes[end + 5..] {
        [] | [b'\n'] | [b'\r'] | [b'\r', b'\n'] => Ok(()),
        _ => Err("datos tras %%EOF"),
    }
}

/// Hay que dibujar apariencias: `/NeedAppearances` o una anotación que se queda y no la tiene.
fn needs_redraw(doc: &Document) -> bool {
    let form = doc
        .catalog()
        .ok()
        .and_then(|c| get(doc, c, b"AcroForm"))
        .and_then(|f| f.as_dict().ok());
    if form.is_some_and(|f| matches!(get(doc, f, b"NeedAppearances"), Some(Object::Boolean(true))))
    {
        return true;
    }
    doc.get_pages().values().any(|&page| {
        doc.get_page_annotations(page)
            .unwrap_or_default()
            .iter()
            .any(|a| keeps(doc, a, &BTreeSet::new()).is_ok() && lacks_appearance(doc, a))
    })
}

fn lacks_appearance(doc: &Document, annot: &Dictionary) -> bool {
    let subtype = name(doc, annot, b"Subtype").unwrap_or(b"");
    subtype != b"Popup"
        && subtype != b"Link"
        && analyze::has_area(doc, annot)
        && !get(doc, annot, b"AP")
            .and_then(|a| a.as_dict().ok())
            .is_some_and(|ap| ap.has(b"N"))
}

/// Por qué se quita una anotación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Removal {
    Attachment,
    Hidden,
    Unsupported,
    /// Sin aviso propio: ya avisa el de las acciones.
    Dead,
}

/// `Ok` si la anotación se queda. `kept` son los adjuntos PDF/A que se conservan.
fn keeps(doc: &Document, annot: &Dictionary, kept: &BTreeSet<ObjectId>) -> Result<(), Removal> {
    let subtype = name(doc, annot, b"Subtype").unwrap_or(b"");
    if subtype == b"FileAttachment"
        && !annot
            .get(b"FS")
            .and_then(Object::as_reference)
            .is_ok_and(|id| kept.contains(&id))
    {
        return Err(Removal::Attachment);
    }
    // Un enlace que se ha quedado sin acción (era prohibida) no lleva a ninguna parte.
    if subtype == b"Link" && !annot.has(b"A") && !annot.has(b"Dest") {
        return Err(Removal::Dead);
    }
    if !analyze::ANNOTATIONS.contains(&subtype) {
        return Err(Removal::Unsupported);
    }
    let flags = get(doc, annot, b"F")
        .and_then(|f| f.as_i64().ok())
        .unwrap_or(0);
    if subtype != b"Popup" && flags & (analyze::F_HIDDEN | analyze::F_NO_VIEW) != 0 {
        return Err(Removal::Hidden);
    }
    Ok(())
}

/// Lo que se hizo, para los avisos.
#[derive(Default)]
struct Done {
    actions: bool,
    attachments: bool,
    xfa: bool,
    dropped: BTreeMap<&'static str, usize>,
    fonts: BTreeSet<String>,
    /// Se quitaron claves que ISO 32000-1 no define en anotaciones o campos.
    private_keys: bool,
}

/// Todos los arreglos, en el sitio.
fn fix(doc: &mut Document, library: &fonts::Library, notices: &mut Vec<String>) -> SpResult<()> {
    let mut done = Done::default();
    let original_xmp = original_metadata(doc);
    fonts_indirect(doc);
    let kept = attachments(doc, &mut done);
    catalog(doc, &mut done)?;
    strip(doc, &kept, &mut done)?;
    annotations(doc, &kept, &mut done)?;
    page_resources(doc);
    inherit_resources(doc)?;
    font_widths(doc);
    let space = output_intent(doc);
    let scanned = analyze::scan(doc, space);
    if let Some(reason) = scanned.blockers.first() {
        return Err(refuse(reason.clone()));
    }
    embed_fonts(doc, library, &scanned, &mut done)?;
    metadata(doc);

    if let Some(bytes) = original_xmp {
        if let Some((part, level)) = xmp::claim(&bytes)
            && (part != "2" || level != "B")
        {
            notices.push(format!(
                    "El original decía cumplir PDF/A-{part}{}; la copia cumple PDF/A-2b, el nivel que aquí se puede comprobar.",
                    level.to_lowercase()
                ));
        }
        if xmp::has_extra(&bytes) {
            notices.push(NOTICE_XMP.to_owned());
        }
    }
    if done.actions {
        notices.push(NOTICE_ACTIONS.to_owned());
    }
    if done.attachments {
        notices.push(NOTICE_ATTACHMENTS.to_owned());
    }
    if done.xfa {
        notices.push(NOTICE_XFA.to_owned());
    }
    if done.private_keys {
        notices.push(NOTICE_KEYS.to_owned());
    }
    for (what, n) in &done.dropped {
        notices.push(if *n == 1 {
            format!("Se quitó 1 anotación {what}: PDF/A no la admite.")
        } else {
            format!("Se quitaron {n} anotaciones {what}: PDF/A no las admite.")
        });
    }
    for font in &done.fonts {
        notices.push(font.clone());
    }
    Ok(())
}

/// El XMP del catálogo del original, si lo hay.
fn original_metadata(doc: &Document) -> Option<Vec<u8>> {
    let catalog = doc.catalog().ok()?;
    get(doc, catalog, b"Metadata")
        .and_then(|m| m.as_stream().ok())
        .and_then(analyze::decoded)
}

/// Las fuentes que son diccionarios directos en unos recursos pasan a ser objetos (también
/// cuando el diccionario `/Font` es un objeto aparte): así cada una tiene un número con el que
/// contar sus caracteres. Cada fuente lleva `/Type /Font`.
fn fonts_indirect(doc: &mut Document) {
    fn take_fonts(fonts: &mut Dictionary, next: &mut u32, new: &mut Vec<(ObjectId, Object)>) {
        for (_, font) in fonts.iter_mut() {
            if let Object::Dictionary(f) = font
                && f.has(b"Subtype")
            {
                f.set("Type", "Font");
                *next += 1;
                let id = (*next, 0);
                let taken = std::mem::replace(font, Object::Reference(id));
                new.push((id, taken));
            }
        }
    }
    fn visit(
        object: &mut Object,
        next: &mut u32,
        new: &mut Vec<(ObjectId, Object)>,
        maps: &mut Vec<ObjectId>,
        depth: usize,
    ) {
        if depth > 32 {
            return;
        }
        let d = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            Object::Array(items) => {
                for item in items {
                    visit(item, next, new, maps, depth + 1);
                }
                return;
            }
            _ => return,
        };
        for (key, value) in d.iter_mut() {
            if key == b"Font" {
                match value {
                    Object::Dictionary(fonts) => {
                        take_fonts(fonts, next, new);
                        continue;
                    }
                    Object::Reference(id) => maps.push(*id),
                    _ => {}
                }
            }
            visit(value, next, new, maps, depth + 1);
        }
    }
    let mut next = doc.max_id;
    let mut new = Vec::new();
    let mut maps = Vec::new();
    for object in doc.objects.values_mut() {
        visit(object, &mut next, &mut new, &mut maps, 0);
    }
    for id in maps {
        if let Some(Object::Dictionary(fonts)) = doc.objects.get_mut(&id) {
            take_fonts(fonts, &mut next, &mut new);
        }
    }
    doc.max_id = next;
    doc.objects.extend(new);
    // Las fuentes que ya eran objetos (y sus descendientes CID) también llevan `/Type`: solo las
    // fuentes tienen estos subtipos.
    for object in doc.objects.values_mut() {
        if let Object::Dictionary(f) = object {
            let font = matches!(
                f.get(b"Subtype").and_then(Object::as_name),
                Ok(b"Type1"
                    | b"MMType1"
                    | b"TrueType"
                    | b"Type3"
                    | b"Type0"
                    | b"CIDFontType0"
                    | b"CIDFontType2")
            );
            if font && !f.has(b"Type") {
                f.set("Type", "Font");
            }
        }
    }
}

/// El valor de `key` en el diccionario `holder` como copia: se cambia y se vuelve a poner con
/// `put_back`.
fn take_dict(
    doc: &Document,
    holder: ObjectId,
    key: &[u8],
) -> Option<(Option<ObjectId>, Dictionary)> {
    let d = doc.get_dictionary(holder).ok()?;
    match d.get(key).ok()? {
        Object::Reference(id) => Some((Some(*id), doc.get_dictionary(*id).ok()?.clone())),
        Object::Dictionary(inner) => Some((None, inner.clone())),
        _ => None,
    }
}

fn put_back(
    doc: &mut Document,
    holder: ObjectId,
    key: &str,
    at: Option<ObjectId>,
    value: Dictionary,
) {
    match at {
        Some(id) => {
            doc.objects.insert(id, value.into());
        }
        None => {
            if let Ok(d) = doc.get_dictionary_mut(holder) {
                d.set(key, value);
            }
        }
    }
}

fn catalog_id(doc: &Document) -> SpResult<ObjectId> {
    doc.trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(|_| unreviewable())
}

/// Los adjuntos que se conservan: los que son a su vez PDF/A-2b (comprobado con [`analyze::audit`])
/// y su especificación tiene `/F` y `/UF` (se completa si falta una). Quedan como objetos en un
/// árbol de nombres plano; los demás se quitan.
fn attachments(doc: &mut Document, done: &mut Done) -> BTreeSet<ObjectId> {
    let mut kept = BTreeSet::new();
    let Ok(catalog) = catalog_id(doc) else {
        return kept;
    };
    let compliant = |doc: &Document, spec: &Dictionary| -> bool {
        let Some(ef) = get(doc, spec, b"EF").and_then(|e| e.as_dict().ok()) else {
            return false;
        };
        !ef.is_empty()
            && ef.iter().all(|(_, file)| {
                resolve(doc, file)
                    .as_stream()
                    .ok()
                    .and_then(analyze::decoded)
                    .and_then(|bytes| Document::load_mem(&bytes).ok())
                    .is_some_and(|inner| analyze::audit(&inner).is_ok())
            })
    };
    // Del árbol de nombres de adjuntos.
    let mut entries: Vec<(Vec<u8>, Object)> = Vec::new();
    if let Some(names) = doc
        .catalog()
        .ok()
        .and_then(|c| get(doc, c, b"Names"))
        .and_then(|n| n.as_dict().ok())
        && let Some(tree) = get(doc, names, b"EmbeddedFiles")
    {
        let mut stack = vec![tree];
        let mut steps = 0;
        while let Some(node) = stack.pop() {
            steps += 1;
            if steps > 10_000 {
                break;
            }
            let Some(node) = dict(doc, node) else {
                continue;
            };
            if let Some(Object::Array(list)) = get(doc, node, b"Names") {
                for pair in list.chunks(2) {
                    if let [Object::String(key, _), spec] = pair {
                        entries.push((key.clone(), spec.clone()));
                    }
                }
            }
            if let Some(Object::Array(kids)) = get(doc, node, b"Kids") {
                stack.extend(kids.iter());
            }
        }
    }
    // De las anotaciones de adjunto.
    let mut annotation_specs = Vec::new();
    for &page in doc.get_pages().values() {
        for annot in doc.get_page_annotations(page).unwrap_or_default() {
            if name(doc, annot, b"Subtype") == Some(b"FileAttachment")
                && let Ok(Object::Reference(id)) = annot.get(b"FS")
            {
                annotation_specs.push(*id);
            }
        }
    }
    let mut tree = Vec::new();
    for (key, spec) in entries {
        let Some(d) = dict(doc, &spec).cloned() else {
            continue;
        };
        if !compliant(doc, &d) {
            done.attachments = true;
            continue;
        }
        let id = match spec {
            Object::Reference(id) => id,
            _ => doc.add_object(d.clone()),
        };
        kept.insert(id);
        tree.push(Object::String(key, lopdf::StringFormat::Literal));
        tree.push(id.into());
    }
    for id in annotation_specs {
        if let Ok(d) = doc.get_dictionary(id)
            && compliant(doc, &d.clone())
        {
            kept.insert(id);
        }
    }
    // Con /F y /UF.
    for id in &kept {
        if let Ok(spec) = doc.get_dictionary_mut(*id) {
            match (spec.get(b"F").ok().cloned(), spec.get(b"UF").ok().cloned()) {
                (Some(f), None) => spec.set("UF", f),
                (None, Some(uf)) => spec.set("F", uf),
                _ => {}
            }
        }
    }
    if let Some((at, mut names)) = take_dict(doc, catalog, b"Names")
        && names.has(b"EmbeddedFiles")
    {
        if tree.is_empty() {
            names.remove(b"EmbeddedFiles");
        } else {
            names.set("EmbeddedFiles", dictionary! { "Names" => tree });
        }
        put_back(doc, catalog, "Names", at, names);
    }
    kept
}

/// Catálogo (solo sus claves conocidas), formulario, nombres y capas.
fn catalog(doc: &mut Document, done: &mut Done) -> SpResult<()> {
    let catalog_id = catalog_id(doc)?;
    let catalog = doc.get_dictionary(catalog_id).map_err(|_| unreviewable())?;
    if catalog.has(b"Collection") {
        return Err(refuse(PORTFOLIO));
    }
    if matches!(
        get(doc, catalog, b"NeedsRendering"),
        Some(Object::Boolean(true))
    ) {
        return Err(refuse(DYNAMIC_XFA));
    }
    let catalog = doc
        .get_dictionary_mut(catalog_id)
        .map_err(|_| unreviewable())?;
    if catalog.has(b"AA") {
        done.actions = true;
    }
    let unknown: Vec<Vec<u8>> = catalog
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| !analyze::CATALOG_KEYS.contains(&k.as_slice()))
        .collect();
    for k in unknown {
        catalog.remove(&k);
    }
    if let Ok(Object::Name(v)) = catalog.get(b"Version")
        && v.as_slice() > b"1.7".as_slice()
    {
        catalog.remove(b"Version");
    }
    if let Some((at, mut form)) = take_dict(doc, catalog_id, b"AcroForm") {
        form.remove(b"NeedAppearances");
        done.xfa |= form.remove(b"XFA").is_some();
        put_back(doc, catalog_id, "AcroForm", at, form);
    }
    if let Some((at, mut names)) = take_dict(doc, catalog_id, b"Names") {
        done.actions |= names.remove(b"JavaScript").is_some();
        names.remove(b"AlternatePresentations");
        put_back(doc, catalog_id, "Names", at, names);
    }
    if let Some((at, oc)) = take_dict(doc, catalog_id, b"OCProperties") {
        let oc = layers(doc, oc);
        put_back(doc, catalog_id, "OCProperties", at, oc);
    }
    Ok(())
}

/// Capas (6.9): cada configuración sin `/AS`, con un nombre que no se repite, y su `/Order` con
/// todas las capas (las que faltan, al final).
fn layers(doc: &mut Document, mut oc: Dictionary) -> Dictionary {
    let all: Vec<ObjectId> = get(doc, &oc, b"OCGs")
        .and_then(|g| g.as_array().ok())
        .map(|g| g.iter().filter_map(|x| x.as_reference().ok()).collect())
        .unwrap_or_default();
    let mut names: BTreeSet<Vec<u8>> = BTreeSet::new();
    let mut counter = 0;
    let mut fix_config = |doc: &Document, mut c: Dictionary| -> Dictionary {
        c.remove(b"AS");
        let current = get(doc, &c, b"Name")
            .and_then(|n| n.as_str().ok())
            .filter(|n| !n.is_empty())
            .map(<[u8]>::to_vec);
        let name = match current {
            Some(n) if !names.contains(&n) => n,
            _ => loop {
                counter += 1;
                let candidate = format!("Capas {counter}").into_bytes();
                if !names.contains(&candidate) {
                    break candidate;
                }
            },
        };
        names.insert(name.clone());
        c.set("Name", Object::String(name, lopdf::StringFormat::Literal));
        if let Some(Object::Array(order)) = get(doc, &c, b"Order").cloned() {
            let mut listed = BTreeSet::new();
            let mut stack: Vec<&Object> = order.iter().collect();
            while let Some(item) = stack.pop() {
                match item {
                    Object::Reference(id) => match doc.get_object(*id) {
                        Ok(Object::Array(inner)) => stack.extend(inner.iter()),
                        _ => {
                            listed.insert(*id);
                        }
                    },
                    Object::Array(inner) => stack.extend(inner.iter()),
                    _ => {}
                }
            }
            let mut order = order;
            order.extend(
                all.iter()
                    .filter(|g| !listed.contains(g))
                    .map(|&g| g.into()),
            );
            c.set("Order", order);
        }
        c
    };
    if let Some(d) = oc.get(b"D").ok().and_then(|d| dict(doc, d)).cloned() {
        let fixed = fix_config(doc, d);
        oc.set("D", fixed);
    }
    if let Some(Object::Array(list)) = get(doc, &oc, b"Configs").cloned() {
        let fixed: Vec<Object> = list
            .iter()
            .filter_map(|c| dict(doc, c).cloned())
            .map(|c| fix_config(doc, c).into())
            .collect();
        oc.set("Configs", fixed);
    }
    oc
}

/// Lo que se arregla objeto a objeto.
fn strip(doc: &mut Document, kept: &BTreeSet<ObjectId>, done: &mut Done) -> SpResult<()> {
    // Acciones que son objetos y no están admitidas (con su cadena `/Next`).
    let forbidden: BTreeSet<ObjectId> = doc
        .objects
        .iter()
        .filter(|(_, o)| {
            dict(doc, o).is_some_and(|d| d.has(b"S") && analyze::is_action(doc, d))
                && analyze::forbidden_action(doc, o, 0)
        })
        .map(|(id, _)| *id)
        .collect();
    let mut blend = false;
    let catalog_id = doc.trailer.get(b"Root").and_then(Object::as_reference).ok();
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for id in ids {
        let Some(object) = doc.objects.get_mut(&id) else {
            continue;
        };
        if let Object::Stream(s) = object {
            for key in ["F", "FFilter", "FDecodeParms"] {
                s.dict.remove(key.as_bytes());
            }
        }
        let place = Place {
            catalog: Some(id) == catalog_id,
            attachment: kept.contains(&id),
        };
        fix_object(object, &forbidden, done, &mut blend, place, 0);
    }
    // Cajas de página que no cuentan para lo que se ve: fuera si no valen.
    let nodes: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter(|(_, o)| {
            dict(doc, o).is_some_and(|d| matches!(name(doc, d, b"Type"), Some(b"Page" | b"Pages")))
        })
        .map(|(id, _)| *id)
        .collect();
    for id in nodes {
        let bad: Vec<&[u8]> = [&b"BleedBox"[..], b"TrimBox", b"ArtBox"]
            .into_iter()
            .filter(|k| {
                doc.get_dictionary(id)
                    .ok()
                    .and_then(|d| d.get(k).ok())
                    .is_some_and(|b| !analyze::box_ok(doc, b))
            })
            .collect();
        if let Ok(d) = doc.get_dictionary_mut(id) {
            for k in bad {
                d.remove(k);
            }
            if matches!(d.get(b"Type"), Ok(Object::Name(n)) if n == b"Page") {
                let unknown: Vec<Vec<u8>> = d
                    .iter()
                    .map(|(k, _)| k.clone())
                    .filter(|k| !analyze::PAGE_KEYS.contains(&k.as_slice()))
                    .collect();
                for k in unknown {
                    d.remove(&k);
                }
            }
        }
    }
    if blend {
        return Err(refuse(BLEND));
    }
    Ok(())
}

/// Dónde está el objeto que se arregla.
#[derive(Clone, Copy)]
struct Place {
    catalog: bool,
    /// Una especificación de adjunto PDF/A que se conserva.
    attachment: bool,
}

fn is_forbidden(value: &Object, forbidden: &BTreeSet<ObjectId>, depth: usize) -> bool {
    if depth > 32 {
        return true;
    }
    match value {
        Object::Reference(id) => forbidden.contains(id),
        Object::Array(items) => items.iter().any(|i| is_forbidden(i, forbidden, depth + 1)),
        // Sin `/S` no es una acción (p. ej. los atributos `/A` de la estructura).
        Object::Dictionary(a) if !a.has(b"S") => false,
        Object::Dictionary(a) => {
            let kind = a.get(b"S").and_then(Object::as_name).unwrap_or(b"");
            !analyze::ALLOWED_ACTIONS.contains(&kind)
                || (kind == b"Named"
                    && !a
                        .get(b"N")
                        .and_then(Object::as_name)
                        .is_ok_and(|n| analyze::NAMED_ALLOWED.contains(&n)))
                || a.get(b"Next")
                    .is_ok_and(|n| is_forbidden(n, forbidden, depth + 1))
        }
        _ => false,
    }
}

fn fix_object(
    object: &mut Object,
    forbidden: &BTreeSet<ObjectId>,
    done: &mut Done,
    blend: &mut bool,
    place: Place,
    depth: usize,
) {
    if depth > 32 {
        return;
    }
    let inner = Place {
        catalog: false,
        attachment: false,
    };
    let d = match object {
        Object::Dictionary(d) => d,
        Object::Stream(s) => &mut s.dict,
        Object::Array(items) => {
            for item in items {
                fix_object(item, forbidden, done, blend, inner, depth + 1);
            }
            return;
        }
        // Reales casi cero (6.1.13-5): son cero.
        Object::Real(r) if *r != 0.0 && r.abs() < 1.175e-38 => {
            *r = 0.0;
            return;
        }
        _ => return,
    };
    if d.remove(b"AA").is_some() {
        done.actions = true;
    }
    for key in [&b"A"[..], b"OpenAction", b"Next"] {
        if d.get(key).is_ok_and(|a| {
            matches!(
                a,
                Object::Reference(_) | Object::Dictionary(_) | Object::Array(_)
            ) && is_forbidden(a, forbidden, 0)
        }) {
            d.remove(key);
            done.actions = true;
        }
    }
    if !place.attachment && d.remove(b"EF").is_some() {
        done.attachments = true;
    }
    d.remove(b"AF");
    d.remove(b"PieceInfo");
    if !place.catalog {
        d.remove(b"Metadata");
    }
    d.remove(b"PresSteps");
    let subtype = d
        .get(b"Subtype")
        .and_then(Object::as_name)
        .ok()
        .map(<[u8]>::to_vec);
    let kind = d
        .get(b"Type")
        .and_then(Object::as_name)
        .ok()
        .map(<[u8]>::to_vec);
    match subtype.as_deref() {
        Some(b"Image") => {
            d.remove(b"Alternates");
            d.remove(b"OPI");
            if matches!(d.get(b"Interpolate"), Ok(Object::Boolean(true))) {
                d.remove(b"Interpolate");
            }
            if d.get(b"Intent")
                .and_then(Object::as_name)
                .is_ok_and(|i| !analyze::INTENTS.contains(&i))
            {
                d.remove(b"Intent");
            }
        }
        Some(b"Form") => {
            d.remove(b"OPI");
            d.remove(b"Ref");
            d.remove(b"PS");
        }
        Some(b"CIDFontType2") if !d.has(b"CIDToGIDMap") => {
            d.set("CIDToGIDMap", "Identity");
        }
        Some(b"Widget") => {
            d.remove(b"A");
        }
        _ => {}
    }
    if kind.as_deref() == Some(b"FontDescriptor") {
        d.remove(b"CharSet");
        d.remove(b"CIDSet");
    }
    // Estado gráfico: funciones de transferencia, medios tonos y sobreimpresión (6.2.5, 6.2.4.2-2).
    d.remove(b"TR");
    d.remove(b"HTP");
    d.remove(b"HT");
    if d.get(b"TR2")
        .is_ok_and(|t| t.as_name().ok() != Some(b"Default"))
    {
        d.remove(b"TR2");
    }
    if d.get(b"RI")
        .and_then(Object::as_name)
        .is_ok_and(|i| !analyze::INTENTS.contains(&i))
    {
        d.remove(b"RI");
    }
    if d.get(b"OPM").and_then(Object::as_i64).is_ok_and(|o| o == 1) {
        d.set("OPM", 0);
    }
    if let Ok(bm) = d.get(b"BM") {
        let ok = match bm {
            Object::Name(n) => analyze::BLEND_MODES.contains(&n.as_slice()),
            Object::Array(a) => a
                .iter()
                .all(|m| m.as_name().is_ok_and(|n| analyze::BLEND_MODES.contains(&n))),
            _ => false,
        };
        *blend |= !ok;
    }
    for (_, value) in d.iter_mut() {
        fix_object(value, forbidden, done, blend, inner, depth + 1);
    }
}

/// Anotaciones: se quitan las que PDF/A no admite y las ocultas; las demás quedan visibles al
/// imprimir, con solo sus claves conocidas y su apariencia normal.
fn annotations(doc: &mut Document, kept: &BTreeSet<ObjectId>, done: &mut Done) -> SpResult<()> {
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for page in pages {
        let Ok(page_dict) = doc.get_dictionary(page) else {
            continue;
        };
        let (holder, list) = match page_dict.get(b"Annots") {
            Ok(Object::Reference(id)) => (Some(*id), doc.get_object(*id).ok().cloned()),
            Ok(other) => (None, Some(other.clone())),
            Err(_) => continue,
        };
        let Some(Object::Array(items)) = list else {
            continue;
        };
        let mut list = Vec::new();
        for item in items {
            let Some(annot) = dict(doc, &item).cloned() else {
                continue;
            };
            if let Err(why) = keeps(doc, &annot, kept) {
                match why {
                    Removal::Attachment => done.attachments = true,
                    Removal::Dead => done.actions = true,
                    Removal::Hidden => *done.dropped.entry("oculta").or_default() += 1,
                    Removal::Unsupported => {
                        *done
                            .dropped
                            .entry("multimedia o de un tipo no admitido")
                            .or_default() += 1;
                    }
                }
                continue;
            }
            let fixed = fix_annotation(doc, annot, done)?;
            let Some(fixed) = fixed else { continue };
            match item {
                Object::Reference(id) => {
                    doc.objects.insert(id, fixed.into());
                    list.push(item);
                }
                _ => list.push(fixed.into()),
            }
        }
        let list = Object::Array(list);
        match holder {
            Some(id) => {
                doc.objects.insert(id, list);
            }
            None => {
                if let Ok(p) = doc.get_dictionary_mut(page) {
                    p.set("Annots", list);
                }
            }
        }
    }
    Ok(())
}

/// La anotación arreglada; `None` si se quita (sin apariencia que dibujar).
fn fix_annotation(
    doc: &mut Document,
    mut annot: Dictionary,
    done: &mut Done,
) -> SpResult<Option<Dictionary>> {
    let subtype = name(doc, &annot, b"Subtype").unwrap_or(b"").to_vec();
    let unknown: Vec<Vec<u8>> = annot
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| !analyze::ANNOTATION_KEYS.contains(&k.as_slice()))
        .collect();
    done.private_keys |= !unknown.is_empty();
    for k in unknown {
        annot.remove(&k);
    }
    if subtype == b"Widget" {
        annot.remove(b"A");
    }
    if subtype == b"Popup" {
        annot.remove(b"F");
    } else {
        let flags = get(doc, &annot, b"F")
            .and_then(|f| f.as_i64().ok())
            .unwrap_or(0);
        annot.set(
            "F",
            (flags | analyze::F_PRINT) & !(analyze::F_INVISIBLE | analyze::F_TOGGLE_NO_VIEW),
        );
    }
    // Solo la apariencia normal, del tipo que toca.
    let ap = match annot.get(b"AP") {
        Ok(Object::Reference(id)) => doc.get_dictionary(*id).ok().cloned(),
        Ok(Object::Dictionary(d)) => Some(d.clone()),
        _ => None,
    };
    if let Some(ap) = ap {
        match ap.get(b"N") {
            Ok(normal) => {
                let mut normal = normal.clone();
                let button =
                    subtype == b"Widget" && analyze::field_type(doc, &annot) == Some(b"Btn");
                let is_stream = resolve(doc, &normal).as_stream().is_ok();
                if button && is_stream {
                    // Un botón tiene estados: el único que tiene pasa a llamarse `/On`.
                    normal = dictionary! { "On" => normal }.into();
                    annot.set("AS", "On");
                } else if !button && !is_stream {
                    // Otra anotación con estados: se queda la apariencia del suyo.
                    let state = annot
                        .get(b"AS")
                        .and_then(Object::as_name)
                        .ok()
                        .map(<[u8]>::to_vec);
                    let states = dict(doc, &normal).cloned().unwrap_or_default();
                    let chosen = state
                        .and_then(|s| states.get(&s).ok().cloned())
                        .or_else(|| {
                            (states.len() == 1)
                                .then(|| states.iter().next().map(|(_, v)| v.clone()))
                                .flatten()
                        });
                    match chosen {
                        Some(stream) if resolve(doc, &stream).as_stream().is_ok() => {
                            normal = stream;
                            annot.remove(b"AS");
                        }
                        _ => {
                            annot.remove(b"AP");
                            return finish_annotation(doc, annot, &subtype, done);
                        }
                    }
                }
                annot.set("AP", dictionary! { "N" => normal });
            }
            Err(_) => {
                annot.remove(b"AP");
            }
        }
    }
    finish_annotation(doc, annot, &subtype, done)
}

fn finish_annotation(
    doc: &Document,
    annot: Dictionary,
    subtype: &[u8],
    done: &mut Done,
) -> SpResult<Option<Dictionary>> {
    if lacks_appearance(doc, &annot) {
        if subtype == b"Widget" {
            return Err(refuse(WIDGET));
        }
        *done
            .dropped
            .entry("sin apariencia que se pudiera dibujar")
            .or_default() += 1;
        return Ok(None);
    }
    Ok(Some(annot))
}

/// Cada página con sus `/Resources` escritos en ella (6.2.2-2 no admite heredarlos del árbol de
/// páginas): los mismos que ya usaba un visor.
fn page_resources(doc: &mut Document) {
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for page in pages {
        let own = doc
            .get_dictionary(page)
            .ok()
            .is_some_and(|p| p.has(b"Resources"));
        if own {
            continue;
        }
        let inherited = analyze::page_resources(doc, page)
            .cloned()
            .unwrap_or_default();
        if let Ok(p) = doc.get_dictionary_mut(page) {
            p.set("Resources", inherited);
        }
    }
}

/// Formularios, patrones y apariencias sin `/Resources` que usan recursos con nombre (6.2.2-2):
/// reciben los de quien los dibuja si todos los que lo hacen usan los mismos (las apariencias,
/// los `/DR` del formulario). Si no, se rechaza.
fn inherit_resources(doc: &mut Document) -> SpResult<()> {
    // Quién usa cada objeto como XObject o patrón, y con qué recursos.
    let mut parents: BTreeMap<ObjectId, BTreeMap<String, Dictionary>> = BTreeMap::new();
    fn visit(
        doc: &Document,
        object: &Object,
        parents: &mut BTreeMap<ObjectId, BTreeMap<String, Dictionary>>,
        depth: usize,
    ) {
        if depth > 32 {
            return;
        }
        let d = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            Object::Array(items) => {
                for item in items {
                    visit(doc, item, parents, depth + 1);
                }
                return;
            }
            _ => return,
        };
        for key in [&b"XObject"[..], b"Pattern"] {
            if let Some(map) = get(doc, d, key).and_then(|m| m.as_dict().ok()) {
                for (_, child) in map.iter() {
                    if let Ok(id) = child.as_reference() {
                        parents
                            .entry(id)
                            .or_default()
                            .insert(format!("{d:?}"), d.clone());
                    }
                }
            }
        }
        for (_, v) in d.iter() {
            if !matches!(v, Object::Reference(_)) {
                visit(doc, v, parents, depth + 1);
            }
        }
    }
    for object in doc.objects.values() {
        visit(doc, object, &mut parents, 0);
    }
    let dr = doc
        .catalog()
        .ok()
        .and_then(|c| get(doc, c, b"AcroForm"))
        .and_then(|f| f.as_dict().ok())
        .and_then(|f| get(doc, f, b"DR"))
        .and_then(|r| r.as_dict().ok())
        .cloned();
    let appearances: BTreeSet<ObjectId> = doc
        .get_pages()
        .values()
        .flat_map(|&p| doc.get_page_annotations(p).unwrap_or_default())
        .filter_map(|a| get(doc, a, b"AP").and_then(|ap| ap.as_dict().ok()))
        .flat_map(|ap| {
            ap.iter()
                .flat_map(|(_, state)| match state {
                    Object::Reference(id) => match doc.get_object(*id) {
                        Ok(Object::Dictionary(d)) => d
                            .iter()
                            .filter_map(|(_, s)| s.as_reference().ok())
                            .collect(),
                        _ => vec![*id],
                    },
                    Object::Dictionary(d) => d
                        .iter()
                        .filter_map(|(_, s)| s.as_reference().ok())
                        .collect(),
                    _ => Vec::new(),
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let mut changes = Vec::new();
    for (id, object) in &doc.objects {
        let Object::Stream(s) = object else { continue };
        let drawable = name(doc, &s.dict, b"Subtype") == Some(b"Form")
            || get(doc, &s.dict, b"PatternType").and_then(|t| t.as_i64().ok()) == Some(1)
            || appearances.contains(id);
        if !drawable || s.dict.has(b"Resources") {
            continue;
        }
        let content = analyze::decoded(s).ok_or_else(|| refuse(analyze::UNREADABLE))?;
        match analyze::content_uses_resources(&content) {
            Some(false) => continue,
            None => return Err(refuse(analyze::UNREADABLE)),
            Some(true) => {}
        }
        let from = parents.get(id).map(|p| p.values().collect::<Vec<_>>());
        let resources = match from.as_deref() {
            Some([one]) => (*one).clone(),
            None | Some([]) if appearances.contains(id) => {
                dr.clone().ok_or_else(|| refuse(analyze::INHERITED))?
            }
            _ => return Err(refuse(analyze::INHERITED)),
        };
        changes.push((*id, resources));
    }
    for (id, resources) in changes {
        if let Ok(Object::Stream(s)) = doc.get_object_mut(id) {
            s.dict.set("Resources", resources);
        }
    }
    Ok(())
}

/// `/Widths` de las fuentes simples con tantos anchos como códigos de `FirstChar` a `LastChar`
/// (6.2.11.2-6): los que sobran no los usa nadie; los que faltan valen `MissingWidth`, como
/// ya los leía un visor.
fn font_widths(doc: &mut Document) {
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for id in ids {
        let Ok(font) = doc.get_dictionary(id) else {
            continue;
        };
        if name(doc, font, b"Type") != Some(b"Font")
            || !matches!(
                name(doc, font, b"Subtype"),
                Some(b"TrueType" | b"Type1" | b"MMType1" | b"Type3")
            )
        {
            continue;
        }
        let (Some(first), Some(last), Some(Object::Array(widths))) = (
            get(doc, font, b"FirstChar").and_then(|f| f.as_i64().ok()),
            get(doc, font, b"LastChar").and_then(|f| f.as_i64().ok()),
            get(doc, font, b"Widths").cloned(),
        ) else {
            continue;
        };
        let Ok(want) = usize::try_from(last - first + 1) else {
            continue;
        };
        if widths.len() == want || want > 256 {
            continue;
        }
        let missing = get(doc, font, b"FontDescriptor")
            .and_then(|d| d.as_dict().ok())
            .and_then(|d| get(doc, d, b"MissingWidth"))
            .cloned()
            .unwrap_or(Object::Integer(0));
        let mut widths = widths;
        widths.resize(want, missing);
        if let Ok(f) = doc.get_dictionary_mut(id) {
            f.set("Widths", widths);
        }
    }
}

/// Deja un `OutputIntent` PDF/A: el que ya tenga el documento si es válido, o sRGB.
fn output_intent(doc: &mut Document) -> Space {
    if let Ok(Some((space, profile))) = analyze::output_intent(doc) {
        let intent = dictionary! {
            "Type" => "OutputIntent", "S" => "GTS_PDFA1",
            "OutputConditionIdentifier" => Object::string_literal("Custom"),
            "DestOutputProfile" => profile,
        };
        // Se conserva su descripción si la tiene.
        let mut original = doc
            .catalog()
            .ok()
            .and_then(|c| get(doc, c, b"OutputIntents"))
            .and_then(|i| i.as_array().ok())
            .and_then(|list| {
                list.iter()
                    .filter_map(|i| dict(doc, i))
                    .find(|i| name(doc, i, b"S") == Some(b"GTS_PDFA1"))
                    .cloned()
            })
            .unwrap_or(intent);
        original.remove(b"DestOutputProfileRef");
        set_intents(doc, original);
        return space;
    }
    let profile = doc.add_object(Stream::new(dictionary! { "N" => 3 }, icc::srgb()));
    let text = || Object::string_literal(icc::DESCRIPTION);
    set_intents(
        doc,
        dictionary! {
            "Type" => "OutputIntent", "S" => "GTS_PDFA1",
            "OutputConditionIdentifier" => text(), "Info" => text(),
            "RegistryName" => Object::string_literal("http://www.color.org"),
            "DestOutputProfile" => profile,
        },
    );
    Space::Rgb
}

fn set_intents(doc: &mut Document, intent: Dictionary) {
    let intent = doc.add_object(intent);
    if let Ok(catalog) = doc.catalog_mut() {
        catalog.set("OutputIntents", vec![intent.into()]);
    }
}

/// Incrusta las fuentes que faltan y comprueba todas: la que no cumple o no se puede comprobar
/// se rechaza diciendo cuál es.
fn embed_fonts(
    doc: &mut Document,
    library: &fonts::Library,
    scanned: &analyze::Scan,
    done: &mut Done,
) -> SpResult<()> {
    let empty = BTreeSet::new();
    for &id in &scanned.fonts {
        let Ok(font) = doc.get_dictionary(id) else {
            return Err(refuse(analyze::UNREADABLE));
        };
        let original = analyze::font_name(doc, font);
        let used = scanned.used.get(&id).unwrap_or(&empty);
        let subtype = name(doc, font, b"Subtype").unwrap_or(b"").to_vec();
        let embedded = get(doc, font, b"FontDescriptor")
            .and_then(|d| d.as_dict().ok())
            .is_some_and(|d| d.has(b"FontFile") || d.has(b"FontFile2") || d.has(b"FontFile3"));
        if matches!(subtype.as_slice(), b"Type1" | b"MMType1" | b"TrueType") && !embedded {
            let bytes: BTreeSet<u8> = used.iter().filter_map(|&c| u8::try_from(c).ok()).collect();
            let result = fonts::embed(doc, library, id, &bytes)
                .map_err(|why| refuse(why.message(&original)))?;
            if let Some(other) = result.substitute {
                done.fonts.insert(format!(
                    "Se incrustó «{other}» en lugar de «{original}», que no está en el equipo (son de medidas compatibles: el texto ocupa casi lo mismo)."
                ));
            }
        }
        let font = doc
            .get_dictionary(id)
            .map_err(|_| refuse(analyze::UNREADABLE))?;
        analyze::audit_font(doc, font, used).map_err(|reason| {
            refuse(format!(
                "La fuente «{original}» del PDF no cumple PDF/A o no se puede comprobar aquí ({reason}): no se puede convertir."
            ))
        })?;
    }
    Ok(())
}

/// Info y XMP, diciendo lo mismo.
fn metadata(doc: &mut Document) {
    let mut info = xmp::read_info(doc);
    let now = xmp::Stamp::now();
    info.modified = Some(now);
    let info_id = doc.add_object(xmp::to_info_dict(&info));
    doc.trailer.set("Info", info_id);
    let packet = xmp::packet(&info, now);
    let stream = Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        packet.into_bytes(),
    )
    .with_compression(false);
    let metadata = doc.add_object(stream);
    if let Ok(catalog) = doc.catalog_mut() {
        catalog.set("Metadata", metadata);
    }
    if doc.version.as_str() > "1.7" {
        "1.7".clone_into(&mut doc.version);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_file_structure() {
        assert_eq!(
            file_structure(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n...%%EOF\n"),
            Ok(())
        );
        assert_eq!(
            file_structure(b"%PDF-1.7\r\n%\xE2\xE3\xCF\xD3\n%%EOF"),
            Ok(())
        );
        assert!(file_structure(b"%PDF-2.0\n%\xE2\xE3\xCF\xD3\n%%EOF\n").is_err());
        assert!(file_structure(b"%PDF-1.7\n%abcd\n%%EOF\n").is_err());
        assert!(file_structure(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n%%EOF\nbasura").is_err());
        assert!(file_structure(b" %PDF-1.7\n%\xE2\xE3\xCF\xD3\n%%EOF\n").is_err());
    }
}
