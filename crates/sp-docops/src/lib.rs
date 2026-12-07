//! Seguridad y ajustes de un PDF (proteger, desbloquear, aplanar…) con `qpdf.exe`.
//!
//! El original solo se lee. Todo se escribe en un temporal propio, se comprueba y solo entonces se
//! entrega como archivo nuevo. Nunca se registran rutas, contraseñas ni la salida de qpdf: las
//! contraseñas solo viajan a qpdf por su entrada estándar.
//!
//! **Numerar**, la **marca de agua**, **editar** y **firmar** no reescriben el documento: lo que
//! se añade va en un PDF aparte que qpdf superpone. **Comprimir** es la única que cambia objetos del documento (las
//! imágenes, con lopdf) y solo entrega la copia si se ve como el original.
//!
//! **Recortar** solo cambia las cajas de las páginas (`qpdf --update-from-json`): oculta, no borra.
//!
//! **Redactar** borra de verdad: por defecto la copia es solo la imagen de cada página; conservar
//! el texto es opcional y menos seguro (ver `redact.rs`).
//!
//! **Anotar** crea anotaciones de verdad y quita solo las elegidas, sin dejar su texto en el
//! archivo (ver `annotate.rs`).
//!
//! **Rellenar un formulario** escribe los valores con qpdf, deja que PDFium dibuje las apariencias y
//! solo entrega la copia si, releída, tiene los valores y cada carácter se ve (ver `forms.rs`).
//!
//! **Aplanar un formulario** reescribe una copia con PDFium antes de pasarla a qpdf: las
//! apariencias que qpdf sabe generar pierden los caracteres que no están en la fuente del campo.
//! Si el original está cifrado, por el temporal pasan copias **sin cifrar**, que se borran en
//! cuanto se usan.

mod annotate;
mod compose;
mod compress;
mod crop;
mod deliver;
mod edittext;
mod elements;
mod flatten;
mod forms;
mod images;
pub mod inkphoto;
mod inspect;
mod job;
mod numbers;
mod objects;
mod op;
mod overlay;
mod pdfa;
mod picture;
mod redact;
mod secure;
mod sign;
mod usage;
mod watermark;
mod winansi;

pub use annotate::{
    Annotation, AnnotationRef, Existing, Mark, PageViews, list_annotations, page_text_lines,
    page_views,
};
pub use compose::{Compose, Step};
pub use edittext::TextEdit;
pub use elements::{Align, Box2, Element, Placed, Rgb, TextStyle};
pub use forms::{Field, FieldKind, list_fields};
pub use op::{
    Content, DocOp, Format, Ink, Layout, Level, Margin, PageNumbers, Position, Watermark,
};
pub use redact::RedactArea;
pub use sign::Certificate;
pub use winansi::Family;

use std::fmt;
use std::fs::File;
use std::path::Path;

use sp_core::{ErrorCode, JobCtx, JobOutcome, OutputTarget, SpError, SpResult, TempWorkspace};
use sp_organize::{NO_LONGER_PDFA, Qpdf, REPAIRED, SIGNED, path_text, strip_pdfa_claim};
use sp_pdf::PdfService;

use crate::job::Job;

const ENGINE: &str = "qpdf";
const MAYBE_SIGNED: &str = "Si el PDF tenía una firma digital, en la copia deja de ser válida.";

/// Sobre qué se trabaja. Solo se leen archivos.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub input: &'a Path,
    /// Contraseña del PDF de entrada, si la tiene. Vacía es como ninguna.
    pub password: Option<&'a str>,
    /// Imágenes que usa la operación: la marca de agua, la primera; Editar y Firmar, la que diga
    /// cada [`Element::Image`] con su índice.
    pub images: &'a [&'a Path],
    /// Con qué se dibujan los campos de formulario al aplanar.
    pub pdfium: &'a PdfService,
    /// El certificado de la firma digital ([`DocOp::DigitalSign`]); las demás no lo usan.
    pub certificate: Option<&'a Certificate>,
}

/// Sin la contraseña.
impl fmt::Debug for Request<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("input", &self.input)
            .field("password", &self.password.map(|_| "…"))
            .field("images", &self.images)
            .field("certificate", &self.certificate)
            .finish_non_exhaustive()
    }
}

/// Aplica `op` a `req.input` y crea **un** PDF nuevo; nunca toca un archivo existente.
///
/// Comprimir recomprime imágenes (dos niveles) y la estructura; su último aviso dice cuánto
/// ocupaba y cuánto ocupa, y si no sale al menos un 3 % más pequeño no crea nada.
///
/// Editar y firmar pintan los [`Element`] sobre la página tal como la enseña el visor, en el orden
/// recibido y debajo de las anotaciones. Tapar algo no lo elimina del documento.
///
/// Redactar elimina de la copia lo que hay en cada zona. Por defecto cada página es solo su imagen
/// (sin texto, enlaces ni nada más del original); con `keep_text` las páginas sin zonas conservan
/// su texto salvo que compartan contenido con una tachada o repitan lo tachado. Sus avisos dicen
/// qué páginas son imagen y dónde se ve o se lee también algo de lo tachado.
///
/// Anotar añade anotaciones PDF reales (encima de las que haya, sin autor) y quita las elegidas
/// con sus notas emergentes; las respuestas a lo quitado se quedan sueltas.
///
/// Rellenar cambia los campos pedidos y ninguno más; rechaza lo que no puede quedar escrito tal
/// cual (campo desconocido o de solo lectura, opción que no existe, texto demasiado largo,
/// caracteres que no se pueden dibujar) y, al aplanar, el texto que no cabe en su campo.
///
/// Editar, firmar, anotar, redactar, rellenar, aplanar, numerar, comprimir y poner marca de agua conservan la protección del original; proteger deja
/// solo la contraseña nueva y desbloquear, ninguna. Las dos últimas, sobre un PDF ya cifrado,
/// exigen una contraseña que le quite las restricciones: la de propietario si abre sin
/// contraseña, y si no, cualquiera de las suyas.
///
/// # Errors
/// `Unsupported` si la contraseña nueva no vale, el PDF que se quiere desbloquear no está
/// protegido, las páginas o el primer número pedidos no valen, el número no cabe en alguna
/// página (o su giro, escala o recuadros no permiten saber dónde se vería), los valores de la
/// marca de agua o su imagen no valen, algún elemento o imagen de editar o firmar no vale, o el
/// PDF ya está bien comprimido, o las zonas que redactar no valen; `TooLarge` al comprimir o
/// redactar conservando el texto más de 512 MiB, o si una página que redactar no cabe como imagen; `NoPages`; `Password` si
/// falta la contraseña o no vale; `InvalidOutput` si el resultado no es el esperado (o, al redactar, si
/// parte del texto tachado seguiría dentro); los de
/// [`Qpdf::run`]; `Io` (también si no se encuentra la imagen). Con error (también al cancelar)
/// no queda ningún archivo nuevo. Ningún error lleva contraseñas ni rutas.
pub fn run(
    qpdf: &Qpdf,
    op: &DocOp,
    req: &Request<'_>,
    output: &OutputTarget,
    ctx: &JobCtx,
) -> SpResult<JobOutcome> {
    ctx.check()?;
    if let DocOp::Compose(plan) = op {
        return compose::compose(qpdf, plan, req, output, ctx);
    }
    if let DocOp::ApplyRedactions { areas, keep_text } = op {
        // Las marcas que trae el PDF, más las zonas que se piden ahora.
        let mut all = annotate::redact_zones(qpdf, req.input, req.password, ctx)?;
        // Como las marcas: un recuadro de menos de un punto (un signo suelto) sigue siendo una zona.
        all.extend(areas.iter().map(|area| RedactArea {
            at: Box2 {
                w: area.at.w.max(1.0),
                h: area.at.h.max(1.0),
                ..area.at
            },
            ..*area
        }));
        if all.is_empty() {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                "El PDF no tiene marcas de redacción que aplicar.",
            ));
        }
        let redact = DocOp::Redact {
            areas: all,
            keep_text: *keep_text,
        };
        return run(qpdf, &redact, req, output, ctx);
    }
    // Lo que se puede rechazar sin abrir el archivo.
    let suffix = match op {
        DocOp::Protect { new_password } => {
            secure::check_new_password(new_password)?;
            "-protegido"
        }
        DocOp::Unlock => "-desbloqueado",
        DocOp::Flatten => "-aplanado",
        DocOp::PageNumbers(_) => "-numerado",
        DocOp::Watermark(_) => "-marca-de-agua",
        DocOp::Compress { .. } => "-comprimido",
        DocOp::Edit { .. } => "-editado",
        DocOp::EditText { edits } => {
            edittext::check(edits)?;
            "-editado"
        }
        DocOp::Sign { .. } => "-firmado",
        DocOp::Crop { area, .. } => {
            crop::check(area)?;
            "-recortado"
        }
        DocOp::Redact { areas, .. } => {
            redact::check(areas)?;
            "-redactado"
        }
        DocOp::FillForm { values, flatten } => {
            forms::check(values, *flatten)?;
            "-rellenado"
        }
        DocOp::Annotate { add, remove } => {
            annotate::check(add, remove)?;
            "-anotado"
        }
        DocOp::PdfA => "-pdfa",
        DocOp::DigitalSign { .. } => "-firmado-digital",
        // Ya se han ido por su camino.
        DocOp::Compose(_) | DocOp::ApplyRedactions { .. } => return Err(unavailable()),
    };
    let given = secure::given_password(req.password)?;
    let source = canonical(req.input)?;
    let input = path_text(&source)?;
    // Las dos cargan el documento en memoria.
    if matches!(
        op,
        DocOp::Compress { .. }
            | DocOp::DigitalSign { .. }
            | DocOp::Redact {
                keep_text: true,
                ..
            }
    ) {
        sp_pdf::check_layer_input_size(std::fs::metadata(&source)?.len())?;
    }
    // Valores e imagen, antes de abrir el PDF.
    let mut mark = match op {
        DocOp::Watermark(options) => Some(watermark::prepare(
            options,
            req.images.first().copied(),
            ctx,
        )?),
        _ => None,
    };

    let mut placed = match op {
        DocOp::Edit { items } => Some(elements::prepare(items, false, req.images, ctx)?),
        DocOp::Sign { items } => Some(elements::prepare(items, true, req.images, ctx)?),
        _ => None,
    };

    let mut paragraphs = match op {
        DocOp::EditText { edits } => edittext::prepare(edits, ctx)?,
        _ => None,
    };

    let mut signing = match op {
        DocOp::DigitalSign {
            field,
            reason,
            location,
        } => Some(sign::prepare(
            (field.as_ref(), reason.as_ref(), location.as_ref()),
            req.images,
            req.certificate,
            ctx,
        )?),
        _ => None,
    };

    ctx.progress(0.05, "revisando");
    let facts = match inspect::inspect(qpdf, &source, given, ctx) {
        // PDF/A no admite cifrado: no tiene sentido pedir la contraseña.
        Err(e) if e.code == ErrorCode::Password && matches!(op, DocOp::PdfA) => {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                pdfa::ENCRYPTED,
            ));
        }
        // Tampoco se firman PDF cifrados.
        Err(e) if e.code == ErrorCode::Password && matches!(op, DocOp::DigitalSign { .. }) => {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                sign::ENCRYPTED,
            ));
        }
        found => found?,
    };
    let mut job = Job {
        qpdf,
        ctx,
        work: TempWorkspace::new("sp-docops")?,
        warned: facts.warned,
    };
    let out = job.work.path().join("salida.pdf");
    let mut notices = Vec::new();

    ctx.progress(0.2, "procesando");
    let expected = match op {
        DocOp::Protect { new_password } => {
            secure::protect(&mut job, input, &facts, given, new_password, &out)?
        }
        DocOp::Unlock => secure::unlock(&mut job, input, &facts, given, &out)?,
        DocOp::Flatten => flatten::flatten(
            &mut job,
            req.pdfium,
            input,
            &facts,
            given,
            &out,
            &mut notices,
        )?,
        DocOp::PageNumbers(options) => {
            numbers::number_pages(&mut job, input, &facts, given, options, &out, &mut notices)?
        }
        DocOp::Watermark(options) => {
            let prepared = mark.take().ok_or_else(unavailable)?;
            watermark::watermark(
                &mut job,
                input,
                &facts,
                given,
                (options, prepared),
                &out,
                &mut notices,
            )?
        }
        DocOp::Compress { level } => compress::compress(
            &mut job,
            req.pdfium,
            (input, &facts, given),
            *level,
            &out,
            &mut notices,
        )?,
        DocOp::Crop {
            area,
            pages,
            reference,
        } => crop::crop(
            &mut job,
            input,
            &facts,
            given,
            (area, pages.as_deref(), *reference),
            &out,
            &mut notices,
        )?,
        DocOp::Redact { areas, keep_text } => redact::redact(
            &mut job,
            req.pdfium,
            (input, &facts, given),
            (areas, *keep_text),
            &out,
            &mut notices,
        )?,
        DocOp::FillForm { values, flatten } => forms::fill(
            &mut job,
            req.pdfium,
            (input, &facts, given),
            (values, *flatten),
            &out,
            &mut notices,
        )?,
        DocOp::Annotate { add, remove } => annotate::annotate(
            &mut job,
            input,
            &facts,
            given,
            (add, remove),
            &out,
            &mut notices,
        )?,
        DocOp::PdfA => pdfa::convert(&mut job, req.pdfium, input, &facts, &out, &mut notices)?,
        DocOp::DigitalSign { .. } => sign::sign(
            &mut job,
            req.pdfium,
            (&source, input, &facts),
            signing.take().ok_or_else(unavailable)?,
            req.certificate,
            &out,
            &mut notices,
        )?,
        DocOp::Compose(_) | DocOp::ApplyRedactions { .. } => return Err(unavailable()),
        DocOp::EditText { edits } => edittext::edit(
            &mut job,
            req.pdfium,
            (input, &facts, given),
            (edits, paragraphs.take()),
            &out,
            &mut notices,
        )?,
        DocOp::Edit { .. } | DocOp::Sign { .. } => {
            let prepared = placed.take().ok_or_else(unavailable)?;
            elements::apply(&mut job, input, &facts, given, prepared, &out, &mut notices)?
        }
    };

    // La copia de un PDF/A ya no lo cumple: que no lo diga. «PDF a PDF/A» lo comprueba y la firma
    // digital lo conserva (solo añade una sección).
    let keeps_pdfa = matches!(op, DocOp::PdfA | DocOp::DigitalSign { .. });
    let out = if facts.pdfa.is_some() && !keeps_pdfa {
        notices.push(NO_LONGER_PDFA.to_owned());
        let stripped = job.work.path().join("salida-sin-pdfa.pdf");
        match strip_pdfa_claim(
            qpdf,
            path_text(&out)?,
            expected.password.as_deref(),
            &stripped,
            job.work.path(),
            ctx,
        )? {
            Some(warned) => {
                job.warned |= warned;
                stripped
            }
            // Ya no la lleva (Redactar rehace el documento).
            None => out,
        }
    } else {
        out
    };

    ctx.progress(0.9, "comprobando");
    deliver::check(&job, &out, facts.pages, &expected)?;
    let path = sp_organize::deliver(File::open(&out)?, req.input, suffix, "pdf", output, ctx)?;

    // Firmar con actualización incremental conserva las firmas anteriores.
    let keeps_signatures = matches!(op, DocOp::DigitalSign { .. });
    if facts.signed && !keeps_signatures {
        notices.insert(0, SIGNED.to_owned());
    } else if facts.signature_unknown && !keeps_signatures {
        notices.insert(0, MAYBE_SIGNED.to_owned());
    }
    if job.warned {
        notices.push(REPAIRED.to_owned());
    }
    ctx.progress(1.0, "listo");
    Ok(JobOutcome {
        outputs: vec![path],
        engine: Some(ENGINE.to_owned()),
        engines: vec![ENGINE.to_owned()],
        notices,
    })
}

fn unavailable() -> SpError {
    SpError::with_user_detail(
        ErrorCode::Unsupported,
        "Esta operación todavía no está disponible.",
    )
}

/// La ruta canonicalizada (`\\?\…`): absoluta, nunca parece una opción y admite rutas largas.
fn canonical(path: &Path) -> SpResult<std::path::PathBuf> {
    let missing =
        || SpError::with_user_detail(ErrorCode::Io, "No se encuentra el archivo de entrada.");
    let canonical = std::fs::canonicalize(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => missing(),
        _ => e.into(),
    })?;
    if canonical.is_file() {
        Ok(canonical)
    } else {
        Err(missing())
    }
}
