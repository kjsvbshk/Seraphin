//! Firma digital PAdES B-B (`ETSI.CAdES.detached`) como actualización incremental.
//!
//! La salida es el original **byte a byte** seguido de una sección nueva: el campo de firma (con
//! su widget y su apariencia) añadido al formulario (`/SigFlags 3`) y a la página, y el
//! diccionario `/Sig` con `/M`, `/ByteRange` y `/Contents` reservado. El resumen SHA-256 cubre
//! todo el archivo salvo la cadena de `/Contents`; el CMS lo firma `sp-sign` y se escribe en el
//! hueco. Las firmas anteriores siguen cubriendo exactamente lo que cubrían.
//!
//! Antes de entregar se comprueba por fuera: el prefijo sigue siendo el original, `qpdf --check`
//! no se queja, PDFium ve una firma más con ese CMS y el CMS verifica con la API de Windows.
//!
//! Sin red: ni sello de tiempo ni comprobación de revocación. La contraseña del `.pfx` va directa
//! de [`Certificate`] a [`sp_sign::Signer::open`], que la borra; el certificado se suelta en
//! cuanto se firma.

mod appearance;
mod incremental;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value, json};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult};
use sp_organize::path_text;
use sp_pdf::PdfService;
use sp_sign::{Password, PurposeNotice, Signer, ValidityNotice};

use crate::deliver::Expected;
use crate::elements::{Box2, Element, Placed};
use crate::inspect::Facts;
use crate::job::Job;
use crate::objects::{Objects, unreviewable};
use crate::overlay;
use crate::pdfa::xmp::Stamp;
use crate::picture::{self, Colors};
use appearance::{Look, Palette};
use incremental::{Update, XrefKind, hex_string, json_value, last_section, reference, text_string};

/// Ancho y alto mínimos del recuadro visible, en unidades del visor.
const MIN_W: f32 = 24.0;
const MIN_H: f32 = 12.0;
const MAX_COORD: f32 = 20_000.0;
const MAX_TEXT: usize = 300;
/// `/F`: imprimir y bloqueada.
const WIDGET_FLAGS: i64 = 4 | 128;
/// Bytes de holgura sobre el tamaño máximo que anuncia el certificado.
const SLACK: usize = 64;
const PLACEHOLDER: &str = "[0 0000000000 0000000000 0000000000]";
/// Sitio que se reserva tras el original para la sección nueva (sin la imagen del recuadro).
const ROOM: usize = 4 * 1024 * 1024;

pub(crate) const ENCRYPTED: &str =
    "Este PDF está protegido. Desbloquéalo antes de firmarlo: todavía no se firman PDF cifrados.";
const NO_CERTIFICATE: &str = "Falta el certificado (.pfx) con que firmar.";
const LOCKED: &str = "Este PDF está certificado: añadirle otra firma invalidaría su certificación, así que no se firma.";
const JUNK: &str = "El PDF tiene datos antes de su cabecera (%PDF): una firma añadida no se podría comprobar. Guárdalo de nuevo (por ejemplo con Comprimir u Organizar) y firma la copia.";
const EXPIRED: &str = "El certificado ha caducado: los lectores mostrarán la firma como no válida.";
const NOT_YET: &str =
    "El certificado todavía no es válido: los lectores mostrarán la firma como no válida.";
const PURPOSE: &str =
    "El certificado no está pensado para firmar documentos: algún lector puede advertirlo.";
const HYBRID: &str = "Este PDF guarda su índice de dos formas a la vez (lo hace Word, por ejemplo): la firma es correcta, pero algún validador estricto puede rechazarla. Si te la rechazan, guárdalo de nuevo (por ejemplo con Comprimir) y firma la copia.";

/// Quién firma, para decirlo al terminar.
fn signed_by(name: &str) -> String {
    format!("Firmado con el certificado de «{name}».")
}

/// La última sección es una tabla clásica con `/XRefStm` (archivo híbrido).
fn is_hybrid(original: &[u8], prev: usize, kind: XrefKind) -> bool {
    kind == XrefKind::Table
        && original
            .get(prev..)
            .is_some_and(|tail| tail.windows(b"/XRefStm".len()).any(|w| w == b"/XRefStm"))
}

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

fn invalid(what: &str) -> SpError {
    SpError::with_detail(ErrorCode::InvalidOutput, what.to_owned())
}

/// El `.pfx` con que firmar y su contraseña. La contraseña se entrega una sola vez a
/// [`Signer::open`] (que la borra al soltarla): un `Certificate` sirve para una firma.
pub struct Certificate {
    path: PathBuf,
    password: Mutex<Option<Password>>,
}

impl Certificate {
    #[must_use]
    pub fn new(path: impl Into<PathBuf>, password: Password) -> Self {
        Self {
            path: path.into(),
            password: Mutex::new(Some(password)),
        }
    }

    fn take_password(&self) -> Option<Password> {
        self.password.lock().ok().and_then(|mut p| p.take())
    }
}

/// Sin la ruta ni la contraseña.
impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Certificate { … }")
    }
}

/// El recuadro visible ya comprobado.
pub(crate) struct Field {
    page: u32,
    at: Box2,
    look: Look,
}

/// Lo comprobado antes de abrir el PDF.
pub(crate) struct Prepared {
    field: Option<Field>,
    reason: Option<String>,
    location: Option<String>,
}

impl Prepared {
    /// Lo que puede ocupar la imagen del recuadro en la copia (pasada a CMYK, algo más).
    fn retained(&self) -> usize {
        match &self.field {
            Some(Field {
                look: Look::Picture(picture),
                ..
            }) => usize::try_from(picture.retained())
                .unwrap_or(usize::MAX)
                .saturating_mul(2),
            _ => 0,
        }
    }
}

fn check_text(text: Option<&String>, what: &str) -> SpResult<Option<String>> {
    let Some(text) = text.map(|t| t.trim()).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > MAX_TEXT || text.chars().any(char::is_control) {
        return Err(refuse(format!(
            "{what} puede tener hasta {MAX_TEXT} caracteres, sin saltos de línea."
        )));
    }
    Ok(Some(text.to_owned()))
}

/// Comprueba el recuadro, el motivo y el lugar, y carga la imagen. No abre el PDF ni el `.pfx`.
///
/// # Errors
/// `Unsupported` si falta el certificado o algo no vale; los de la imagen.
pub(crate) fn prepare(
    (field, reason, location): (Option<&Placed>, Option<&String>, Option<&String>),
    images: &[&Path],
    certificate: Option<&Certificate>,
    ctx: &JobCtx,
) -> SpResult<Prepared> {
    if certificate.is_none() {
        return Err(refuse(NO_CERTIFICATE));
    }
    let reason = check_text(reason, "El motivo")?;
    let location = check_text(location, "El lugar")?;
    let field = match field {
        None => None,
        Some(Placed { page, element }) => {
            if *page == 0 {
                return Err(refuse("Las páginas se cuentan desde 1."));
            }
            let (at, look) = match element {
                Element::Image { at, source } => {
                    let path = usize::try_from(*source)
                        .ok()
                        .and_then(|i| images.get(i))
                        .ok_or_else(|| refuse("Falta la imagen de la firma."))?;
                    let found = picture::inspect(
                        path,
                        "No se encuentra el archivo de la imagen de la firma.",
                    )?;
                    (*at, Look::Picture(picture::load(&found, ctx)?))
                }
                Element::Rect {
                    at,
                    stroke,
                    fill,
                    width,
                } => {
                    if !(0.0..=1000.0).contains(width) || (stroke.is_some() && *width <= 0.0) {
                        return Err(refuse("El grosor del borde va de más de 0 a 1000 puntos."));
                    }
                    (
                        *at,
                        Look::Plain {
                            stroke: *stroke,
                            fill: *fill,
                            width: *width,
                        },
                    )
                }
                _ => {
                    return Err(refuse(
                        "El recuadro de la firma tiene que ser un rectángulo o una imagen.",
                    ));
                }
            };
            let near = |v: f32| (-MAX_COORD..=MAX_COORD).contains(&v);
            if !(near(at.x) && near(at.y) && near(at.w) && near(at.h)) {
                return Err(refuse(
                    "El recuadro de la firma tiene una posición o un tamaño que no es válido.",
                ));
            }
            if at.w < MIN_W || at.h < MIN_H {
                return Err(refuse(format!(
                    "El recuadro de la firma es demasiado pequeño: como mínimo {MIN_W} × {MIN_H}."
                )));
            }
            Some(Field {
                page: *page,
                at,
                look,
            })
        }
    };
    Ok(Prepared {
        field,
        reason,
        location,
    })
}

/// `«12 0 R»` → (12, 0), o que la estructura no se puede revisar.
fn parse_ref(text: &str) -> SpResult<(u32, u16)> {
    reference(text).ok_or_else(unreviewable)
}

/// Reescribe el objeto `object` con `value`.
fn rewrite(update: &mut Update, object: &str, value: &Value) -> SpResult<()> {
    let (number, generation) = parse_ref(object)?;
    let mut body = Vec::new();
    json_value(&mut body, value)?;
    update.object(number, generation, &body);
    Ok(())
}

/// Una certificación (`/Perms /DocMDP`), con cualquier `/P`: el campo nuevo que se añade siempre
/// la invalidaría (también con P 2 y 3, sin que el lector lo diga claro).
fn certified(objects: &Objects, catalog: &Value) -> bool {
    !objects
        .get(objects.get(catalog, "/Perms"), "/DocMDP")
        .is_null()
}

/// Los avisos de `qpdf --check` sin la ruta del archivo (que es `path`) ni la posición de un objeto
/// (`object N G at offset M`: un objeto reescrito en la sección nueva cambia de sitio), ordenados.
fn check_warnings(stderr: &str, path: &str) -> Vec<String> {
    let mut found: Vec<String> = stderr
        .lines()
        .filter(|l| l.starts_with("WARNING"))
        .map(|l| {
            without_object_offset(&l.replace(path, ""))
                .trim()
                .to_owned()
        })
        .collect();
    found.sort();
    found
}

/// `true` si `has` tiene algún aviso más que `had`, contando las repeticiones (los dos ordenados,
/// como los da [`check_warnings`]).
fn adds_warnings(had: &[String], has: &[String]) -> bool {
    let mut count = std::collections::BTreeMap::<&str, isize>::new();
    for w in had {
        *count.entry(w).or_default() += 1;
    }
    for w in has {
        *count.entry(w).or_default() -= 1;
    }
    count.values().any(|&n| n < 0)
}

/// `line` sin el ` at offset M` que sigue a cada `object N G`.
fn without_object_offset(line: &str) -> String {
    const OBJECT: &str = "object ";
    const AT: &str = " at offset ";
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(found) = rest.find(OBJECT) {
        // `object N G`, y justo detrás ` at offset M`.
        let after = &rest[found + OBJECT.len()..];
        let number = digits(after);
        let generation = after
            .get(number..)
            .and_then(|s| s.strip_prefix(' '))
            .map_or(0, digits);
        let end = found + OBJECT.len() + number + 1 + generation;
        let offset = rest
            .get(end..)
            .and_then(|s| s.strip_prefix(AT))
            .map_or(0, digits);
        if number > 0 && generation > 0 && offset > 0 {
            out.push_str(&rest[..end]);
            rest = &rest[end + AT.len() + offset..];
        } else {
            out.push_str(&rest[..found + OBJECT.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Avisos que dicen que qpdf tuvo que rehacer las referencias: con ellas rotas, la sección nueva
/// enlazaría con datos que no valen.
fn broken_xref(warnings: &[String]) -> bool {
    warnings.iter().any(|w| {
        let w = w.to_ascii_lowercase();
        w.contains("reconstruct") || w.contains("file is damaged") || w.contains("recover")
    })
}

/// `qpdf --check` de `path`: todos sus avisos, o `None` si qpdf no pudo leerlo o avisó de tanto que
/// no se pueden comparar.
fn qpdf_check(job: &Job<'_>, path: &str) -> SpResult<Option<Vec<String>>> {
    match job
        .qpdf
        .run_check(&["--check".to_owned(), path.to_owned()], job.ctx)
    {
        Ok(run) if run.stderr_truncated => Ok(None),
        Ok(run) => Ok(Some(check_warnings(&run.stderr, path))),
        Err(e) if e.code == ErrorCode::CorruptPdf => Ok(None),
        Err(e) => Err(e),
    }
}

/// Con qué colores se puede dibujar el recuadro sin romper el PDF/A que dice cumplir el original:
/// los del espacio de su perfil de salida (`/N` del `DestOutputProfile` de `GTS_PDFA1`; gris si no
/// se sabe) y, en PDF/A-1, sin transparencia.
fn palette(
    job: &mut Job<'_>,
    input: &str,
    facts: &Facts,
    objects: &Objects,
    catalog: &Value,
) -> SpResult<Palette> {
    let Some(part) = &facts.pdfa else {
        return Ok(Palette::ANY);
    };
    let profile = items(objects, objects.get(catalog, "/OutputIntents"))
        .iter()
        .find(|intent| objects.get(intent, "/S").as_str() == Some("/GTS_PDFA1"))
        .and_then(|intent| {
            objects
                .resolve(intent)
                .get("/DestOutputProfile")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    let components = match profile.as_deref().and_then(reference) {
        Some((number, generation)) => {
            let selector = format!("--json-object={number},{generation}");
            job.json::<Value>(input, None, &["--json-key=qpdf", &selector])?
                .and_then(|report| {
                    report["qpdf"][1][format!("obj:{number} {generation} R")]["stream"]["dict"]
                        ["/N"]
                        .as_i64()
                })
        }
        None => None,
    };
    Ok(Palette {
        colors: match components {
            Some(3) => Colors::Rgb,
            Some(4) => Colors::Cmyk,
            _ => Colors::Gray,
        },
        pdfa1: part == "1",
    })
}

/// Los elementos de una lista (directa o por referencia).
fn items(objects: &Objects, value: &Value) -> Vec<Value> {
    objects
        .resolve(value)
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Un nombre `FirmaN` que no tenga ningún campo de primer nivel.
fn field_name(objects: &Objects, fields: &[Value]) -> String {
    let taken: Vec<&str> = fields
        .iter()
        .filter_map(|f| objects.get(f, "/T").as_str())
        .collect();
    (1..)
        .map(|n| format!("Firma{n}"))
        .find(|name| !taken.contains(&format!("u:{name}").as_str()))
        .unwrap_or_else(|| "Firma".to_owned())
}

fn notices_of(signer: &Signer) -> Vec<String> {
    let mut found = Vec::new();
    match signer.validity_notice() {
        Some(ValidityNotice::Expired) => found.push(EXPIRED.to_owned()),
        Some(ValidityNotice::NotYetValid) => found.push(NOT_YET.to_owned()),
        _ => {}
    }
    if matches!(
        signer.purpose_notice(),
        Some(PurposeNotice::NotForDocuments)
    ) {
        found.push(PURPOSE.to_owned());
    }
    found
}

/// `/ID` del original o, si no tiene, uno nuevo al azar.
fn trailer_id(objects: &Objects) -> SpResult<Vec<u8>> {
    let mut out = Vec::new();
    let id = objects.get(&objects.trailer, "/ID");
    if id.as_array().is_some_and(|a| a.len() == 2) {
        json_value(&mut out, id)?;
    } else {
        use std::hash::BuildHasher;
        let random = std::collections::hash_map::RandomState::new();
        let bytes: Vec<u8> = [random.hash_one(0_u8), random.hash_one(1_u8)]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        out.push(b'[');
        hex_string(&mut out, &bytes);
        out.push(b' ');
        hex_string(&mut out, &bytes);
        out.push(b']');
    }
    Ok(out)
}

/// Firma `source` (cuyo texto para qpdf es `input`) y deja el resultado en `out`.
///
/// # Errors
/// `Unsupported` si el PDF está cifrado, dañado o certificado sin cambios, o el recuadro no vale
/// en su página; `Password` y los demás de [`Signer::open`]; `InvalidOutput` si la copia no pasa
/// las comprobaciones; `Io`; los de qpdf.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn sign(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    (source, input, facts): (&Path, &str, &Facts),
    prepared: Prepared,
    certificate: Option<&Certificate>,
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    if facts.encrypted {
        return Err(refuse(ENCRYPTED));
    }
    let certificate = certificate.ok_or_else(|| refuse(NO_CERTIFICATE))?;
    if let Some(field) = &prepared.field
        && field.page > facts.pages
    {
        return Err(refuse(format!(
            "La página {} no existe: el PDF tiene {}.",
            field.page, facts.pages
        )));
    }

    // Solo se firma un archivo cuyas referencias valen: la sección nueva enlaza con ellas. Los
    // avisos inofensivos (objeto en la posición 0, pistas de linealización…) se toleran.
    // Con sitio para la sección nueva: así no se copia entero al añadirla.
    let original = read_with_room(source, ROOM + prepared.retained())?;
    if !original.starts_with(b"%PDF-") {
        return Err(refuse(JUNK));
    }
    let had = match qpdf_check(job, input)? {
        Some(warnings) if !broken_xref(&warnings) => warnings,
        _ => return Err(incremental::damaged()),
    };
    let (prev, kind) = last_section(&original)?;
    let hybrid = is_hybrid(&original, prev, kind);
    let objects = Objects::read(job, input, None)?.ok_or_else(unreviewable)?;
    let (_, refs) = overlay::read(job, input, None)?;
    let catalog_ref = objects
        .trailer
        .get("/Root")
        .and_then(Value::as_str)
        .ok_or_else(unreviewable)?
        .to_owned();
    let catalog = objects.resolve_ref(&catalog_ref).clone();
    if !catalog.is_object() {
        return Err(unreviewable());
    }
    if certified(&objects, &catalog) {
        return Err(refuse(LOCKED));
    }
    let before = pdfium.signature_contents(source)?.len();
    job.ctx.check()?;

    // El certificado: abierto lo justo.
    let password = certificate
        .take_password()
        .ok_or_else(|| refuse(NO_CERTIFICATE))?;
    let signer = Signer::open(&certificate.path, password)?;
    notices.extend(notices_of(&signer));
    let signer_name = signer.subject_name();
    let reserved = signer.max_signature_len() + SLACK;
    let (secs, offset) = sp_sign::signing_time();
    let when = Stamp::local(secs, offset);

    // La página y la apariencia.
    let page_number = prepared.field.as_ref().map_or(1, |f| f.page);
    let page_ref = usize::try_from(page_number)
        .ok()
        .and_then(|n| refs.get(n.checked_sub(1)?))
        .ok_or_else(unreviewable)?
        .clone();
    let page = objects.resolve_ref(&page_ref).clone();
    if !page.is_object() {
        return Err(unreviewable());
    }
    let (rect, built) = match prepared.field {
        None => ([0.0; 4], appearance::empty()),
        Some(field) => {
            let view = overlay::view(&objects, page_number, &page)?;
            let at = field.at;
            let (width, height) = crate::crop::viewer_size(&view);
            let margin = 0.5;
            let inside = f64::from(at.x) >= -margin
                && f64::from(at.y) >= -margin
                && f64::from(at.x + at.w) <= width + margin
                && f64::from(at.y + at.h) <= height + margin;
            if !inside {
                return Err(refuse(format!(
                    "El recuadro de la firma queda fuera de la página {page_number}: colócalo entero dentro de ella."
                )));
            }
            let rect = crate::crop::to_page(&view, [at.x, at.y, at.w, at.h].map(f64::from))
                .map(|v| (v * 10_000.0).round() / 10_000.0);
            let shown = format!("Fecha: {}", when.shown());
            let palette = palette(job, input, facts, &objects, &catalog)?;
            let built =
                appearance::build(&view, rect, at, field.look, (&signer_name, &shown), palette)?;
            (rect, built)
        }
    };
    job.ctx.check()?;

    // Números nuevos.
    let size = objects
        .trailer
        .get("/Size")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .max(objects.next_id());
    let mut next = u32::try_from(size).map_err(|_| unreviewable())?;
    let mut take = || {
        let n = next;
        next += 1;
        n
    };
    let mut numbers = std::collections::BTreeMap::new();
    for id in built.doc.objects.keys() {
        numbers.insert(*id, take());
    }
    let form_number = numbers.get(&built.form).copied().ok_or_else(unreviewable)?;
    let widget = take();
    let signature = take();
    let widget_ref = format!("{widget} 0 R");

    let original_len = original.len();
    // El original pasa a ser el principio de la salida: no se guarda dos veces.
    let mut update = Update::new(original);

    // El formulario: el campo nuevo detrás de los que había.
    let acroform = catalog.get("/AcroForm").cloned().unwrap_or(Value::Null);
    let mut form = objects.resolve(&acroform).clone();
    if !form.is_object() {
        form = json!({});
    }
    let mut fields = items(&objects, form.get("/Fields").unwrap_or(&Value::Null));
    let name = field_name(&objects, &fields);
    fields.push(json!(widget_ref));
    let form_map = form.as_object_mut().ok_or_else(unreviewable)?;
    form_map.insert("/Fields".to_owned(), Value::Array(fields));
    let flags = form_map
        .get("/SigFlags")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        | 3;
    form_map.insert("/SigFlags".to_owned(), json!(flags));
    let mut catalog = catalog;
    match acroform.as_str().filter(|r| reference(r).is_some()) {
        Some(form_ref) => rewrite(&mut update, form_ref, &form)?,
        None if acroform.is_object() => {
            catalog
                .as_object_mut()
                .ok_or_else(unreviewable)?
                .insert("/AcroForm".to_owned(), form);
            rewrite(&mut update, &catalog_ref, &catalog)?;
        }
        None => {
            let form_object = take();
            catalog
                .as_object_mut()
                .ok_or_else(unreviewable)?
                .insert("/AcroForm".to_owned(), json!(format!("{form_object} 0 R")));
            rewrite(&mut update, &catalog_ref, &catalog)?;
            rewrite(&mut update, &format!("{form_object} 0 R"), &form)?;
        }
    }

    // La página: el widget detrás de sus anotaciones.
    let annots = page.get("/Annots").cloned().unwrap_or(Value::Null);
    let mut list = items(&objects, &annots);
    list.push(json!(widget_ref));
    match annots.as_str().filter(|r| reference(r).is_some()) {
        Some(list_ref) if list_ref != page_ref => {
            rewrite(&mut update, list_ref, &Value::Array(list))?;
        }
        _ => {
            let mut page = page;
            page.as_object_mut()
                .ok_or_else(unreviewable)?
                .insert("/Annots".to_owned(), Value::Array(list));
            rewrite(&mut update, &page_ref, &page)?;
        }
    }

    // La apariencia, el widget y la firma.
    update.lopdf_objects(&built.doc, &numbers)?;
    let mut widget_dict = Map::new();
    for (key, value) in [
        ("/Type", json!("/Annot")),
        ("/Subtype", json!("/Widget")),
        ("/FT", json!("/Sig")),
        ("/T", json!(format!("u:{name}"))),
        ("/V", json!(format!("{signature} 0 R"))),
        ("/F", json!(WIDGET_FLAGS)),
        ("/Rect", json!(rect)),
        ("/P", json!(page_ref)),
        ("/AP", json!({ "/N": format!("{form_number} 0 R") })),
    ] {
        widget_dict.insert(key.to_owned(), value);
    }
    rewrite(&mut update, &widget_ref, &Value::Object(widget_dict))?;

    let mut body =
        b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /ETSI.CAdES.detached /M ".to_vec();
    text_string(&mut body, &when.pdf());
    body.extend_from_slice(b" /Name ");
    text_string(&mut body, &signer_name);
    for (key, value) in [
        (" /Reason ", &prepared.reason),
        (" /Location ", &prepared.location),
    ] {
        if let Some(value) = value {
            body.extend_from_slice(key.as_bytes());
            text_string(&mut body, value);
        }
    }
    body.extend_from_slice(b" /ByteRange ");
    let range_at = body.len();
    body.extend_from_slice(PLACEHOLDER.as_bytes());
    body.extend_from_slice(b" /Contents ");
    let contents_at = body.len();
    let hex_len = 2 * reserved;
    body.push(b'<');
    body.resize(body.len() + hex_len, b'0');
    body.push(b'>');
    body.extend_from_slice(b" >>");
    let start = update.object(signature, 0, &body);
    let (range_at, contents_at) = (start + range_at, start + contents_at);

    // Cierre: /Root, /Info y /ID como antes.
    let mut trailer = b" /Root ".to_vec();
    trailer.extend_from_slice(catalog_ref.as_bytes());
    if let Some(info) = objects
        .trailer
        .get("/Info")
        .and_then(Value::as_str)
        .filter(|r| reference(r).is_some())
    {
        trailer.extend_from_slice(b" /Info ");
        trailer.extend_from_slice(info.as_bytes());
    }
    trailer.extend_from_slice(b" /ID ");
    trailer.extend_from_slice(&trailer_id(&objects)?);
    let mut bytes = update.finish(kind, prev, next, &trailer);

    // `/ByteRange` y la firma.
    let hole_end = contents_at + hex_len + 2;
    let range = format!("[0 {contents_at} {hole_end} {}", bytes.len() - hole_end);
    if range.len() + 1 > PLACEHOLDER.len() {
        return Err(invalid("ByteRange demasiado largo"));
    }
    let padded = format!("{range:<width$}]", width = PLACEHOLDER.len() - 1);
    bytes[range_at..range_at + PLACEHOLDER.len()].copy_from_slice(padded.as_bytes());
    let digest = sp_sign::sha256(&[&bytes[..contents_at], &bytes[hole_end..]])?;
    let cms = signer.sign_detached(&digest)?;
    let certificate_der = signer.certificate_der().to_vec();
    drop(signer);
    if cms.len() > reserved {
        return Err(invalid("la firma no cabe en el hueco reservado"));
    }
    let mut hex = Vec::with_capacity(2 * cms.len() + 2);
    hex_string(&mut hex, &cms);
    bytes[contents_at..contents_at + hex.len() - 1].copy_from_slice(&hex[..hex.len() - 1]);
    job.ctx.check()?;
    std::fs::write(out, &bytes)?;
    // El CMS verifica con la API de Windows sobre lo que se escribió (comparado con el disco por
    // tramos): sin volver a cargar la copia entera.
    let signer_der = sp_sign::verify_detached(&cms, &[&bytes[..contents_at], &bytes[hole_end..]])?;
    if signer_der != certificate_der {
        return Err(invalid("la firma es de otro certificado"));
    }
    if !same_file(out, &bytes)? {
        return Err(invalid("la copia escrita no es la firmada"));
    }
    drop(bytes);

    verify(job, pdfium, (source, original_len, out), &had, before, &cms)?;
    // Lo primero que se lee del resultado: con qué certificado quedó firmado.
    notices.insert(0, signed_by(&signer_name));
    if hybrid {
        notices.push(HYBRID.to_owned());
    }
    Ok(Expected {
        password: None,
        encrypted: false,
        needs_password: false,
        same_as: None,
    })
}

/// Las comprobaciones por fuera de la copia ya escrita (sin cargarla en memoria).
fn verify(
    job: &Job<'_>,
    pdfium: &PdfService,
    (source, original_len, out): (&Path, usize, &Path),
    had: &[String],
    before: usize,
    cms: &[u8],
) -> SpResult<()> {
    if !same_prefix(source, out, original_len)? {
        return Err(invalid("la copia no empieza por el original"));
    }
    // Ningún aviso que el original no tuviera ya (con la ruta de cada uno quitada), tampoco uno
    // repetido.
    match qpdf_check(job, path_text(out)?)? {
        Some(has) if !adds_warnings(had, &has) => {}
        Some(_) => {
            return Err(invalid(
                "qpdf --check avisa de algo nuevo en la copia firmada",
            ));
        }
        None => return Err(invalid("qpdf --check falla en la copia firmada")),
    }
    let seen = pdfium.signature_contents(out)?;
    if seen.len() != before + 1 || !seen.iter().any(|s| s.starts_with(cms)) {
        return Err(invalid("PDFium no ve la firma nueva"));
    }
    job.ctx.check()
}

/// `path` entero, con sitio para `room` bytes más sin tener que moverlo.
fn read_with_room(path: &Path, room: usize) -> SpResult<Vec<u8>> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let len =
        usize::try_from(file.metadata()?.len()).map_err(|_| SpError::new(ErrorCode::TooLarge))?;
    let mut bytes = Vec::with_capacity(len.saturating_add(room));
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `path` tiene exactamente `bytes`. Por tramos: sin cargarlo.
fn same_file(path: &Path, bytes: &[u8]) -> SpResult<bool> {
    use std::io::Read;
    if std::fs::metadata(path)?.len() != bytes.len() as u64 {
        return Ok(false);
    }
    let mut file = std::io::BufReader::new(std::fs::File::open(path)?);
    let mut chunk = vec![0_u8; 1 << 16];
    for expected in bytes.chunks(chunk.len()) {
        let got = &mut chunk[..expected.len()];
        file.read_exact(got)?;
        if got != expected {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `source` mide `len` y `out` empieza por sus mismos bytes. Por tramos: sin cargar ninguno.
fn same_prefix(source: &Path, out: &Path, len: usize) -> SpResult<bool> {
    use std::io::Read;
    let len = u64::try_from(len).unwrap_or(u64::MAX);
    if std::fs::metadata(source)?.len() != len || std::fs::metadata(out)?.len() < len {
        return Ok(false);
    }
    let mut a = std::io::BufReader::new(std::fs::File::open(source)?).take(len);
    let mut b = std::io::BufReader::new(std::fs::File::open(out)?).take(len);
    let (mut x, mut y) = (vec![0_u8; 1 << 16], vec![0_u8; 1 << 16]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{adds_warnings, check_warnings, read_with_room};

    /// Solo se ignora la posición de un objeto (`object N G at offset M`): otra posición que cambia
    /// es otro aviso.
    #[test]
    fn only_the_object_offset_is_ignored() {
        let a = "WARNING: a.pdf: reported number of objects (5) is not one plus the highest object number (7) at offset 100\n";
        let b = "WARNING: b.pdf: reported number of objects (5) is not one plus the highest object number (7) at offset 900\n";
        assert_ne!(check_warnings(a, "a.pdf"), check_warnings(b, "b.pdf"));
        let c = "WARNING: a.pdf (object 3 0, offset 77): bad at offset 12\n";
        assert_eq!(
            check_warnings(c, "a.pdf"),
            ["WARNING:  (object 3 0, offset 77): bad at offset 12"]
        );
    }

    /// El mismo aviso una vez más también es nuevo.
    #[test]
    fn a_repeated_warning_is_new() {
        let had = check_warnings("WARNING: a.pdf, object 3 0 at offset 125: x\n", "a.pdf");
        let has = check_warnings(
            "WARNING: b.pdf, object 3 0 at offset 125: x\nWARNING: b.pdf, object 3 0 at offset 900: x\n",
            "b.pdf",
        );
        assert!(adds_warnings(&had, &has));
        assert!(!adds_warnings(&has, &had));
        assert!(!adds_warnings(&had, &had));
    }

    /// La sección nueva cabe detrás del original sin mover el archivo entero en memoria.
    #[test]
    fn the_original_is_read_with_room_for_the_update() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pdf");
        std::fs::write(&path, b"%PDF-1.7 prueba").unwrap();
        let bytes = read_with_room(&path, 1000).unwrap();
        assert_eq!(bytes, b"%PDF-1.7 prueba");
        assert!(bytes.capacity() >= bytes.len() + 1000);
    }

    /// Un objeto reescrito en la sección nueva cambia de posición: el mismo aviso de qpdf sobre él
    /// no es un aviso nuevo.
    #[test]
    fn warnings_do_not_depend_on_the_object_offset() {
        let before = "WARNING: a.pdf, object 3 0 at offset 125: kid 0 (from 0) Resources is missing or invalid; repairing\n";
        let after = "WARNING: b.pdf, object 3 0 at offset 9071: kid 0 (from 0) Resources is missing or invalid; repairing\n";
        assert_eq!(
            check_warnings(before, "a.pdf"),
            check_warnings(after, "b.pdf")
        );
        assert_eq!(
            check_warnings(before, "a.pdf"),
            ["WARNING: , object 3 0: kid 0 (from 0) Resources is missing or invalid; repairing"]
        );
    }
}
