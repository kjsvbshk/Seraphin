//! Ejecución del plan de páginas con qpdf.
//!
//! qpdf **sobrescribe** una salida existente, así que solo escribe en un temporal propio; el
//! resultado se copia al archivo nuevo que crea [`create_output`] cuando todo ha ido bien.
//!
//! Comportamiento comprobado con qpdf 12.4.2:
//! - con un único documento de origen como principal se conservan marcadores, adjuntos,
//!   metadatos, formularios y el cifrado (con sus contraseñas y permisos);
//! - con `--empty` se conservan campos, anotaciones (los nombres repetidos ganan `+1`) y
//!   etiquetas de página, pero no marcadores, adjuntos, cifrado, título y demás metadatos, XFA,
//!   JavaScript del documento, destinos con nombre, etiquetado de accesibilidad ni la
//!   configuración de capas (las ocultas se ven);
//! - algunos reales mal escritos (`+0.0`, `+.5`) salen tal cual en `--json`, que deja de ser JSON
//!   (o qpdf falla al escribir los marcadores): lo que no se puede leer se da por presente;
//! - una página repetida se duplica (con sus campos), así que cada copia lleva su propio giro;
//! - `--rotate` se refiere a posiciones de la salida y se suma al giro propio o heredado.
//!
//! Páginas que no se eligen: cuando una copia omite páginas se añaden
//! `--remove-unreferenced-resources=yes` (fuera los XObject y fuentes que solo usaban ellas,
//! aunque cada página los liste) y `--remove-structure` (fuera el árbol de etiquetado, con su
//! texto alternativo). Si algún origen usado tiene una fuente Type 3 (sus glifos pueden dibujar
//! con XObject de los recursos de la página) no se pasa lo primero y se avisa de que la copia
//! puede conservar imágenes o contenido de las páginas quitadas. Aceptado: la fuente de un
//! campo de formulario que solo se nombra en su `/DA`, sin estar en el `/DR` del AcroForm, puede
//! podarse. Eso **no** garantiza que no quede nada suyo. Comprobado que pueden ir
//! dentro: patrones y propiedades de contenido marcado listados en recursos comunes, notas
//! alcanzables por respuestas, campos compartidos, hilos de artículo y, con documento principal,
//! marcadores, destinos con nombre, adjuntos, XFA y metadatos. No se podan a mano: se avisa.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Map, Value};
use sp_core::{
    ErrorCode, JobCtx, JobOutcome, OutputTarget, SpError, SpResult, TempWorkspace, create_output,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::blank::write_blank;
use crate::pdfa::{NO_LONGER_PDFA, pdfa_part, strip_pdfa_claim};
use crate::qpdf::BAD_JSON;
use crate::{Operation, OutputPlan, PageItem, Qpdf, Rotation, plan};

const ENGINE: &str = "qpdf";
const CHUNK: usize = 256 * 1024;

/// Aviso de una copia de un PDF firmado.
pub const SIGNED: &str = "El PDF tenía una firma digital: en la copia deja de ser válida.";
const NO_BOOKMARKS: &str = "Al combinar varios PDF no se conservan los marcadores.";
const NO_ATTACHMENTS: &str = "Al combinar varios PDF no se conservan los archivos adjuntos.";
const NO_PROTECTION: &str =
    "La copia no lleva la contraseña ni las restricciones de los originales.";
const NO_LAYERS: &str =
    "Al combinar varios PDF no se conservan las capas: lo que estaba oculto puede verse.";
const NO_METADATA: &str =
    "Al combinar varios PDF no se conservan el título, el autor ni los demás datos del documento.";
const KEEPS_RESOURCES: &str = "La copia puede conservar imágenes o contenido de las páginas que quitaste, porque el documento usa fuentes que lo impiden limpiar.";
const NO_TAGS: &str = "La copia no conserva el etiquetado de accesibilidad.";
const NO_XFA: &str =
    "Al combinar varios PDF no se conservan los formularios XFA: pueden salir sin sus datos.";
const NO_SCRIPTS: &str = "Al combinar varios PDF no se conserva el JavaScript del documento: los cálculos de los formularios pueden dejar de funcionar.";
const NO_DESTINATIONS: &str = "Al combinar varios PDF no se conservan los destinos con nombre: algunos enlaces pueden dejar de funcionar.";
/// Subtipos de anotación que son comentarios (no enlaces ni campos).
const COMMENTS: [&str; 17] = [
    "/Text",
    "/FreeText",
    "/Line",
    "/Square",
    "/Circle",
    "/Polygon",
    "/PolyLine",
    "/Highlight",
    "/Underline",
    "/Squiggly",
    "/StrikeOut",
    "/Stamp",
    "/Caret",
    "/Ink",
    "/Popup",
    "/FileAttachment",
    "/Redact",
];
/// Aviso de qpdf terminado con advertencias.
pub const REPAIRED: &str =
    "El PDF tenía errores y se recuperó con advertencias; revisa el resultado.";

/// Un documento de entrada. Solo se lee.
#[derive(Clone)]
pub struct Input {
    pub path: PathBuf,
    /// Contraseña para abrirlo, si la pide. Va a qpdf por su entrada estándar.
    pub password: Option<String>,
    /// Lugar (desde 1) que ocupa en la lista que ve el usuario, para nombrarlo en los errores.
    /// `None`: el que ocupa entre las entradas.
    pub position: Option<usize>,
}

impl fmt::Debug for Input {
    /// Sin la contraseña.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Input")
            .field("path", &self.path)
            .field("password", &self.password.as_ref().map(|_| "…"))
            .field("position", &self.position)
            .finish()
    }
}

/// Ejecuta `op` sobre `inputs` y crea **un** archivo nuevo: un PDF o, si la operación da varios,
/// un ZIP. El nombre sale del primer documento; nunca se toca un archivo existente.
///
/// Si las páginas salen de un solo documento, se conserva todo lo suyo (marcadores, adjuntos,
/// formularios, protección); si salen de varios, `notices` dice qué se ha perdido.
///
/// # Errors
/// Los que se deben a una entrada dicen su lugar en la lista ([`Input::position`]), nunca su ruta.
/// Los de [`plan`] y [`Qpdf::run`]; `Unsupported` sin documentos o con una ruta que no es texto;
/// `Io`; `InvalidOutput` si el resultado no tiene las páginas pedidas. Con error (también al
/// cancelar) no queda ningún archivo nuevo.
pub fn run(
    qpdf: &Qpdf,
    op: &Operation,
    inputs: &[Input],
    output: &OutputTarget,
    ctx: &JobCtx,
) -> SpResult<JobOutcome> {
    ctx.check()?;
    let Some(first) = inputs.first() else {
        return Err(SpError::with_user_detail(
            ErrorCode::Unsupported,
            "Elige al menos un PDF.",
        ));
    };
    let positions: Vec<usize> = (1..)
        .zip(inputs)
        .map(|(n, input)| input.position.unwrap_or(n))
        .collect();
    let sources = inputs
        .iter()
        .zip(&positions)
        .map(|(input, &n)| Source::new(input, n))
        .collect::<SpResult<Vec<_>>>()?;
    let mut job = Assembly {
        qpdf,
        ctx,
        sources,
        primary: None,
        blanks: BTreeMap::new(),
        counts: Vec::new(),
        used: BTreeSet::new(),
        warned: false,
        type3: false,
        pdfa: false,
        work: TempWorkspace::new("sp-organize")?,
        #[cfg(test)]
        reports: Vec::new(),
    };

    let mut counts = Vec::with_capacity(job.sources.len());
    let args: Vec<_> = job
        .sources
        .iter()
        .map(|s| (s.path.clone(), s.password_arg()))
        .collect();
    for (i, (path, password)) in args.into_iter().enumerate() {
        counts.push(
            job.page_count(&path, password)
                .map_err(|e| at_file(positions[i], e))?,
        );
    }
    let plans = plan(op, &counts)?;

    let used: BTreeSet<usize> = plans
        .iter()
        .flat_map(|p| &p.items)
        .filter_map(|item| match item {
            PageItem::Page { source, .. } => Some(*source),
            PageItem::Blank { .. } => None,
        })
        .collect();
    // Con un solo origen, ese es el documento principal de qpdf y conserva todo lo suyo.
    job.primary = used.first().copied().filter(|_| used.len() == 1);
    let omitted = plans
        .iter()
        .flat_map(|p| omitted(p, &used, &counts))
        .collect();
    job.counts = counts;
    job.used = used;
    let mut notices = job.losses(&omitted)?;
    // Solo el documento principal pasa su XMP a la copia; con `--empty` no va ninguno.
    if let Some(i) = job.primary {
        let source = &job.sources[i];
        job.pdfa = pdfa_part(
            qpdf,
            &source.path,
            source.password.as_deref(),
            job.work.path(),
            ctx,
        )
        .map_err(|e| at_file(positions[i], e))?
        .is_some();
    }
    if job.pdfa {
        notices.push(NO_LONGER_PDFA.to_owned());
    }
    job.write_blanks(&plans)?;

    let path = match plans.as_slice() {
        [only] => {
            ctx.progress(0.1, "organizando");
            let part = job.build(only, "salida.pdf")?;
            let suffix = match op {
                // Una sola parte no es un ZIP ni la «parte 1» de nada.
                Operation::Split { .. } => "-dividido",
                _ => only.suffix.as_str(),
            };
            deliver(File::open(&part)?, &first.path, suffix, "pdf", output, ctx)?
        }
        // Varias salidas solo las da dividir.
        _ => {
            let zip = job.zip_parts(&plans, &first.path)?;
            deliver(
                File::open(&zip)?,
                &first.path,
                "-dividido",
                "zip",
                output,
                ctx,
            )?
        }
    };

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

/// Una entrada tal como se le pasa a qpdf.
struct Source {
    /// Canonicalizada (`\\?\…`): absoluta, nunca parece una opción y admite rutas largas.
    path: String,
    password: Option<String>,
}

impl Source {
    fn new(input: &Input, position: usize) -> SpResult<Self> {
        let path = std::fs::canonicalize(&input.path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                SpError::with_user_detail(
                    ErrorCode::Io,
                    format!("No se encuentra el archivo {position} de la lista."),
                )
            } else {
                at_file(position, e.into())
            }
        })?;
        if !path.is_file() {
            let error = SpError::with_detail(ErrorCode::Io, "no es un archivo");
            return Err(at_file(position, error));
        }
        Ok(Self {
            path: path_text(&path)
                .map_err(|e| at_file(position, e))?
                .to_owned(),
            password: input.password.clone(),
        })
    }

    fn password_arg(&self) -> Option<String> {
        self.password.as_ref().map(|p| format!("--password={p}"))
    }
}

/// El error de una entrada, diciendo cuál es por su lugar en la lista (nunca por su ruta). Los que
/// no se deben al archivo (cancelación, tiempo límite, falta qpdf) quedan como están.
fn at_file(position: usize, error: SpError) -> SpError {
    let which = format!("Es el archivo {position} de la lista.");
    let detail = match error.code {
        ErrorCode::Cancelled | ErrorCode::Timeout | ErrorCode::EngineUnavailable => return error,
        // La interfaz muestra solo el detalle en este código.
        ErrorCode::Unsupported => match error.detail {
            Some(said) if error.user_detail => format!("{said} {which}"),
            _ => format!("El archivo {position} de la lista usa un cifrado que no se admite."),
        },
        _ => which,
    };
    SpError::with_user_detail(error.code, detail)
}

/// La ruta como texto, para pasarla a qpdf.
///
/// # Errors
/// `Unsupported` si tiene caracteres que no son texto.
pub fn path_text(path: &Path) -> SpResult<&str> {
    path.to_str().ok_or_else(|| {
        SpError::with_user_detail(
            ErrorCode::Unsupported,
            "El nombre del archivo o de su carpeta tiene caracteres no admitidos.",
        )
    })
}

/// De `used`, los documentos de los que `plan` deja fuera alguna página.
fn omitted(plan: &OutputPlan, used: &BTreeSet<usize>, counts: &[u32]) -> Vec<usize> {
    let mut kept: BTreeMap<usize, BTreeSet<u32>> = BTreeMap::new();
    for item in &plan.items {
        if let PageItem::Page { source, page, .. } = *item {
            kept.entry(source).or_default().insert(page);
        }
    }
    used.iter()
        .copied()
        .filter(|&i| kept.get(&i).map_or(0, BTreeSet::len) < counts[i] as usize)
        .collect()
}

/// Lo que se mira de cada documento usado (`qpdf --json`). Nunca la clave `encrypt`: puede traer
/// en claro la contraseña de usuario, y el informe pasa por un archivo.
#[derive(Deserialize)]
struct Report {
    acroform: AcroForm,
    attachments: BTreeMap<String, IgnoredAny>,
    /// `None` si no se pidieron.
    outlines: Option<Vec<IgnoredAny>>,
}

/// La clave `acroform` del informe JSON de qpdf: los campos de formulario.
#[derive(Deserialize)]
pub struct AcroForm {
    fields: Vec<Field>,
}

impl AcroForm {
    /// Un campo de firma (el tipo puede ser heredado) con valor.
    #[must_use]
    pub fn is_signed(&self) -> bool {
        self.fields
            .iter()
            .any(|f| f.fieldtype == "/Sig" && f.value.is_some())
    }

    #[must_use]
    pub fn has_fields(&self) -> bool {
        !self.fields.is_empty()
    }
}

#[derive(Deserialize)]
struct Field {
    fieldtype: String,
    value: Option<IgnoredAny>,
}

/// Lo que tiene un documento según su [`Report`].
struct Contents {
    signed: bool,
    bookmarks: bool,
    attachments: bool,
    forms: bool,
}

/// Todos los objetos del documento, reducidos a si llevan un comentario.
#[derive(Deserialize)]
struct Objects {
    /// `[cabecera, objetos]`.
    qpdf: (IgnoredAny, BTreeMap<String, Traits>),
}

/// Lo que interesa de un objeto: si lleva un comentario y si es (o lleva) una fuente Type 3.
struct Traits {
    comment: bool,
    type3: bool,
}

impl<'de> Deserialize<'de> for Traits {
    /// Cada objeto se mira y se suelta: no se guarda el documento entero en memoria.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Value::deserialize(d).map(|object| Self {
            comment: has_comment(&object),
            type3: has_type3(&object),
        })
    }
}

/// `true` si hay dentro (el objeto o un diccionario directo suyo, p. ej. una fuente escrita en
/// los recursos de la página) una fuente Type 3. Conservador: basta el `/Subtype`.
fn has_type3(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            map.get("/Subtype").and_then(Value::as_str) == Some("/Type3")
                || map.values().any(has_type3)
        }
        Value::Array(items) => items.iter().any(has_type3),
        _ => false,
    }
}

/// `true` si hay dentro (el objeto o uno directo suyo) una anotación de comentario.
fn has_comment(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            let subtype = map.get("/Subtype").and_then(Value::as_str);
            subtype.is_some_and(|s| COMMENTS.contains(&s)) && map.contains_key("/Rect")
                || map.values().any(has_comment)
        }
        Value::Array(items) => items.iter().any(has_comment),
        _ => false,
    }
}

/// El aviso de una copia a la que le faltan páginas: lo que puede seguir hablando de ellas y si
/// se queda sin etiquetado.
fn omission_notice(may_carry: &[&str], tags_lost: bool) -> Option<String> {
    let Some((last, rest)) = may_carry.split_last() else {
        return tags_lost.then(|| NO_TAGS.to_owned());
    };
    let list = if rest.is_empty() {
        (*last).to_owned()
    } else {
        format!("{} y {last}", rest.join(", "))
    };
    let mut notice = format!(
        "Revisa la copia antes de compartirla: sus {list} pueden incluir datos de páginas que no \
         están en ella."
    );
    if tags_lost {
        notice.push_str(" Además, no conserva el etiquetado de accesibilidad.");
    }
    Some(notice)
}

/// `true` si `dictionary` tiene `key` o no se pudo leer.
fn may_have(dictionary: Option<&Map<String, Value>>, key: &str) -> bool {
    dictionary.is_none_or(|d| d.contains_key(key))
}

fn unreadable() -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, "informe de qpdf ilegible")
}

struct Assembly<'a> {
    qpdf: &'a Qpdf,
    ctx: &'a JobCtx,
    sources: Vec<Source>,
    /// Índice del documento principal; `None` = `--empty`.
    primary: Option<usize>,
    /// Ruta de la página en blanco de cada tamaño (bits de ancho y alto).
    blanks: BTreeMap<(u32, u32), String>,
    /// Páginas de cada origen.
    counts: Vec<u32>,
    /// Orígenes de los que sale alguna página.
    used: BTreeSet<usize>,
    /// qpdf tuvo que reparar o ignorar algo.
    warned: bool,
    /// Algún origen usado tiene una fuente Type 3 (solo se mira si se omiten páginas).
    type3: bool,
    /// El documento principal dice cumplir PDF/A: sus copias van sin esa marca.
    pdfa: bool,
    work: TempWorkspace,
    /// Lo que se ha escrito en cada informe, para comprobar en las pruebas que no lleva secretos.
    #[cfg(test)]
    reports: Vec<String>,
}

impl Assembly<'_> {
    fn qpdf(&mut self, args: &[String]) -> SpResult<String> {
        let run = self.qpdf.run(args, self.ctx)?;
        self.warned |= run.warnings;
        Ok(run.stdout)
    }

    fn page_count(&mut self, path: &str, password: Option<String>) -> SpResult<u32> {
        let mut args: Vec<String> = password.into_iter().collect();
        args.extend(["--show-npages".to_owned(), path.to_owned()]);
        self.qpdf(&args)?.trim().parse().map_err(|_| {
            SpError::with_detail(ErrorCode::EngineFailed, "qpdf no dio el número de páginas")
        })
    }

    /// Avisos por lo que la copia no va a conservar y por lo que puede llevar de las páginas que
    /// faltan (`omitted`: orígenes a los que se les quita alguna).
    fn losses(&mut self, omitted: &BTreeSet<usize>) -> SpResult<Vec<String>> {
        let combined = self.primary.is_none();
        let [
            mut signed,
            mut bookmarks,
            mut attachments,
            mut protection,
            mut layers,
        ] = [false; 5];
        let [mut metadata, mut tags_lost] = [false; 2];
        let [mut xfa, mut scripts, mut destinations] = [false; 3];
        // Lo que puede viajar en la copia desde las páginas quitadas.
        let [
            mut in_bookmarks,
            mut in_attachments,
            mut in_forms,
            mut in_comments,
        ] = [false; 4];
        for i in self.used.clone() {
            let has = self.contents(i)?;
            signed |= has.signed;
            bookmarks |= has.bookmarks;
            attachments |= has.attachments;
            let omits = omitted.contains(&i);
            if !omitted.is_empty() {
                // El filtro de recursos es de toda la copia: cualquier origen con Type 3 cuenta.
                let (comments, type3) = self.scan(i)?;
                in_comments |= omits && comments;
                self.type3 |= type3;
            }
            if omits {
                // Con `--empty` los marcadores y adjuntos no van en la copia.
                in_bookmarks |= !combined && has.bookmarks;
                in_attachments |= !combined && has.attachments;
                in_forms |= has.forms;
            }
            if combined || omits {
                // `None` = no se pudo leer: se da por presente lo que se busca.
                let trailer = self
                    .object(i, "trailer")?
                    .map(|mut t| t["trailer"]["value"].take());
                let catalog = match &trailer {
                    Some(t) => self.dictionary(i, t.get("/Root"))?,
                    None => None,
                };
                tags_lost |= may_have(catalog.as_ref(), "/StructTreeRoot");
                if combined {
                    protection |= trailer.as_ref().is_none_or(|t| t.get("/Encrypt").is_some());
                    metadata |= trailer.as_ref().is_none_or(|t| t.get("/Info").is_some())
                        || may_have(catalog.as_ref(), "/Metadata");
                    layers |= may_have(catalog.as_ref(), "/OCProperties");
                    let form = self.entry(i, catalog.as_ref(), "/AcroForm")?;
                    xfa |= may_have(form.as_ref(), "/XFA");
                    let names = self.entry(i, catalog.as_ref(), "/Names")?;
                    scripts |= may_have(names.as_ref(), "/JavaScript");
                    // Los destinos con nombre pueden estar en `/Names` o, a la antigua, sueltos.
                    destinations |=
                        may_have(names.as_ref(), "/Dests") || may_have(catalog.as_ref(), "/Dests");
                }
            }
        }
        let may_carry: Vec<&str> = [
            (in_bookmarks, "marcadores"),
            (in_attachments, "archivos adjuntos"),
            (in_forms, "formularios"),
            (in_comments, "comentarios"),
        ]
        .into_iter()
        .filter_map(|(present, what)| present.then_some(what))
        .collect();
        Ok([
            (signed, SIGNED),
            (combined && bookmarks, NO_BOOKMARKS),
            (combined && attachments, NO_ATTACHMENTS),
            (layers, NO_LAYERS),
            (protection, NO_PROTECTION),
            (metadata, NO_METADATA),
            (xfa, NO_XFA),
            (scripts, NO_SCRIPTS),
            (destinations, NO_DESTINATIONS),
        ]
        .into_iter()
        .filter(|&(lost, _)| lost)
        .map(|(_, notice)| notice.to_owned())
        .chain(omission_notice(&may_carry, tags_lost))
        .chain((!omitted.is_empty() && self.type3).then(|| KEEPS_RESOURCES.to_owned()))
        .collect())
    }

    /// Marcadores, adjuntos y formularios. Si qpdf no puede escribir los marcadores, se pide el
    /// resto aparte y se dan por presentes; si tampoco, todo salvo la firma.
    fn contents(&mut self, source: usize) -> SpResult<Contents> {
        let keys = [
            "--json-key=acroform",
            "--json-key=attachments",
            "--json-key=outlines",
        ];
        let report = match self.json::<Report>(source, &keys)? {
            Some(report) => Some(report),
            None => self.json::<Report>(source, &keys[..2])?,
        };
        Ok(match report {
            Some(r) => Contents {
                signed: r.acroform.is_signed(),
                bookmarks: r.outlines.as_ref().is_none_or(|o| !o.is_empty()),
                attachments: !r.attachments.is_empty(),
                forms: !r.acroform.fields.is_empty(),
            },
            None => Contents {
                // Afirmar que había una firma sin saberlo confundiría.
                signed: false,
                bookmarks: true,
                attachments: true,
                forms: true,
            },
        })
    }

    /// El diccionario que es `value`, directo o referido; vacío si no está o no es un
    /// diccionario, y `None` si no se puede leer.
    fn dictionary(
        &mut self,
        source: usize,
        value: Option<&Value>,
    ) -> SpResult<Option<Map<String, Value>>> {
        let reference = match value {
            Some(Value::Object(map)) => return Ok(Some(map.clone())),
            // Una referencia: «1 0 R».
            Some(Value::String(text)) => text.strip_suffix(" R").and_then(|r| r.split_once(' ')),
            _ => None,
        };
        let Some((number, generation)) = reference else {
            return Ok(Some(Map::new()));
        };
        let object = self.object(source, &format!("{number},{generation}"))?;
        Ok(object.map(
            |mut o| match o[format!("obj:{number} {generation} R")]["value"].take() {
                Value::Object(map) => map,
                _ => Map::new(),
            },
        ))
    }

    /// El diccionario de la clave `key` de `parent`; `None` si alguno no se puede leer.
    fn entry(
        &mut self,
        source: usize,
        parent: Option<&Map<String, Value>>,
        key: &str,
    ) -> SpResult<Option<Map<String, Value>>> {
        match parent {
            Some(parent) => self.dictionary(source, parent.get(key)),
            None => Ok(None),
        }
    }

    /// Si el documento tiene comentarios y si tiene alguna fuente Type 3; sin poder leerlo, se
    /// supone que sí (no se podan recursos y se avisa).
    fn scan(&mut self, source: usize) -> SpResult<(bool, bool)> {
        let Some(objects) = self.json::<Objects>(source, &["--json-key=qpdf"])? else {
            return Ok((true, true));
        };
        let all = objects.qpdf.1.values();
        Ok((
            all.clone().any(|o| o.comment),
            all.into_iter().any(|o| o.type3),
        ))
    }

    /// Un objeto del documento tal como lo describe qpdf (`trailer` o `número,generación`);
    /// `None` si el informe no se puede leer.
    fn object(&mut self, source: usize, selector: &str) -> SpResult<Option<Value>> {
        let selector = format!("--json-object={selector}");
        let Some(mut report) = self.json::<Value>(source, &["--json-key=qpdf", &selector])? else {
            return Ok(None);
        };
        // `qpdf: [cabecera, objetos]`.
        report["qpdf"]
            .get_mut(1)
            .map(|objects| Some(objects.take()))
            .ok_or_else(unreadable)
    }

    /// `qpdf --json` de un documento de entrada. `None` solo si lo que escribe qpdf no es JSON
    /// (o él mismo no consigue escribirlo); los demás fallos son errores.
    fn json<T: DeserializeOwned>(&mut self, source: usize, keys: &[&str]) -> SpResult<Option<T>> {
        // A un archivo: con formularios grandes no cabe en la salida estándar que se conserva.
        let json = self.work.path().join("informe.json");
        let mut args: Vec<String> = self.sources[source].password_arg().into_iter().collect();
        args.push("--json=2".to_owned());
        args.extend(keys.iter().map(|&k| k.to_owned()));
        args.push(self.sources[source].path.clone());
        args.push(path_text(&json)?.to_owned());
        let report = match self.qpdf(&args) {
            Ok(_) => {
                #[cfg(test)]
                self.reports.push(std::fs::read_to_string(&json)?);
                // Sin el texto del error: podría citar contenido del documento.
                match serde_json::from_reader(BufReader::new(File::open(&json)?)) {
                    Ok(report) => Ok(Some(report)),
                    Err(e) if e.is_syntax() || e.is_eof() => Ok(None),
                    Err(_) => Err(unreadable()),
                }
            }
            Err(e) if e.detail.as_deref() == Some(BAD_JSON) => Ok(None),
            Err(e) => Err(e),
        };
        // Lleva contenido del documento: fuera cuanto antes (si falla, se va con el temporal).
        let _ = std::fs::remove_file(&json);
        report
    }

    fn write_blanks(&mut self, plans: &[OutputPlan]) -> SpResult<()> {
        for item in plans.iter().flat_map(|p| &p.items) {
            let PageItem::Blank {
                width_pt,
                height_pt,
            } = *item
            else {
                continue;
            };
            let key = (width_pt.to_bits(), height_pt.to_bits());
            if self.blanks.contains_key(&key) {
                continue;
            }
            self.ctx.check()?;
            let path = self
                .work
                .path()
                .join(format!("blanco-{}.pdf", self.blanks.len()));
            write_blank(&path, width_pt, height_pt)?;
            self.blanks.insert(key, path_text(&path)?.to_owned());
        }
        Ok(())
    }

    /// Genera una salida en el temporal y comprueba que tiene las páginas del plan.
    fn build(&mut self, plan: &OutputPlan, name: &str) -> SpResult<PathBuf> {
        self.ctx.check()?;
        let out = self.work.path().join(name);
        let omits = !omitted(plan, &self.used, &self.counts).is_empty();
        let args = self.arguments(&plan.items, omits, path_text(&out)?)?;
        self.qpdf(&args)?;
        let out = if self.pdfa {
            self.without_pdfa(out, name)?
        } else {
            out
        };

        let password = self.primary.and_then(|i| self.sources[i].password_arg());
        let invalid = || SpError::with_detail(ErrorCode::InvalidOutput, "faltan o sobran páginas");
        match self.page_count(path_text(&out)?, password) {
            Ok(n) if usize::try_from(n) == Ok(plan.items.len()) => Ok(out),
            Err(e) if matches!(e.code, ErrorCode::Cancelled | ErrorCode::Timeout) => Err(e),
            _ => Err(invalid()),
        }
    }

    /// `out` sin la marca PDF/A del documento principal (en otro archivo del temporal; `out` se
    /// borra).
    fn without_pdfa(&mut self, out: PathBuf, name: &str) -> SpResult<PathBuf> {
        let password = self.primary.and_then(|i| self.sources[i].password.clone());
        let stripped = self.work.path().join(format!("sin-pdfa-{name}"));
        let result = strip_pdfa_claim(
            self.qpdf,
            path_text(&out)?,
            password.as_deref(),
            &stripped,
            self.work.path(),
            self.ctx,
        )?;
        match result {
            Some(warned) => {
                self.warned |= warned;
                // Si no se puede borrar, se va con el temporal.
                let _ = std::fs::remove_file(&out);
                Ok(stripped)
            }
            // La copia ya no la lleva.
            None => Ok(out),
        }
    }

    /// Los argumentos de qpdf para formar `items` en `out`; `omits` si se dejan páginas fuera.
    fn arguments(&self, items: &[PageItem], omits: bool, out: &str) -> SpResult<Vec<String>> {
        let mut args = Vec::new();
        match self.primary {
            Some(i) => {
                args.extend(self.sources[i].password_arg());
                args.push(self.sources[i].path.clone());
            }
            None => args.push("--empty".to_owned()),
        }
        if omits {
            // Que no viaje lo de las páginas que faltan (las copias completas no se tocan). Con
            // fuentes Type 3 no se podan recursos: sus glifos pueden usar los de la página.
            if !self.type3 {
                args.push("--remove-unreferenced-resources=yes".to_owned());
            }
            args.push("--remove-structure".to_owned());
        }
        args.push("--pages".to_owned());
        // Un grupo por cada tramo seguido del mismo archivo.
        for group in items.chunk_by(|a, b| file_key(a) == file_key(b)) {
            match group.first() {
                Some(&PageItem::Page { source, .. }) => {
                    if self.primary == Some(source) {
                        args.push("--file=.".to_owned());
                    } else {
                        args.push(format!("--file={}", self.sources[source].path));
                        args.extend(self.sources[source].password_arg());
                    }
                }
                Some(&PageItem::Blank {
                    width_pt,
                    height_pt,
                }) => {
                    let key = (width_pt.to_bits(), height_pt.to_bits());
                    let path = self.blanks.get(&key).ok_or_else(|| {
                        SpError::with_detail(ErrorCode::EngineFailed, "falta la página en blanco")
                    })?;
                    args.push(format!("--file={path}"));
                }
                None => continue,
            }
            args.push(format!("--range={}", range(group.iter().map(page_number))));
        }
        args.push("--".to_owned());

        let mut turns: BTreeMap<u16, Vec<u32>> = BTreeMap::new();
        for (position, item) in (1..).zip(items) {
            let degrees = match item {
                PageItem::Page { rotate, .. } => match rotate {
                    Rotation::R0 => continue,
                    Rotation::R90 => 90,
                    Rotation::R180 => 180,
                    Rotation::R270 => 270,
                },
                PageItem::Blank { .. } => continue,
            };
            turns.entry(degrees).or_default().push(position);
        }
        for (degrees, positions) in turns {
            args.push(format!(
                "--rotate=+{degrees}:{}",
                range(positions.into_iter())
            ));
        }
        args.push(out.to_owned());
        Ok(args)
    }

    /// Genera las partes una a una y las mete en un ZIP del temporal, borrando cada una al
    /// guardarla.
    fn zip_parts(&mut self, plans: &[OutputPlan], first: &Path) -> SpResult<PathBuf> {
        let stem = first.file_stem().unwrap_or_default().to_string_lossy();
        let path = self.work.path().join("partes.zip");
        let mut zip = ZipWriter::new(File::create_new(&path)?);
        for (i, plan) in plans.iter().enumerate() {
            self.ctx
                .progress(i as f32 / plans.len() as f32 * 0.95, "dividiendo");
            let part = self.build(plan, &format!("parte-{i}.pdf"))?;
            add_part(
                &mut zip,
                &part,
                format!("{stem}{}.pdf", plan.suffix),
                self.ctx,
            )?;
        }
        zip.finish().map_err(zip_error)?;
        Ok(path)
    }
}

/// Mete una parte en el ZIP y la borra del temporal.
fn add_part(zip: &mut ZipWriter<File>, part: &Path, name: String, ctx: &JobCtx) -> SpResult<()> {
    let mut source = File::open(part)?;
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(source.metadata()?.len() >= u64::from(u32::MAX));
    zip.start_file(name, options).map_err(zip_error)?;
    copy(&mut source, zip, ctx)?;
    drop(source);
    // Si no se puede borrar (p. ej. un antivirus lo tiene abierto), se va con el temporal.
    let _ = std::fs::remove_file(part);
    Ok(())
}

fn zip_error(e: zip::result::ZipError) -> SpError {
    SpError::with_detail(ErrorCode::Io, format!("ZIP: {e}"))
}

/// Qué archivo aporta la página: el origen, o la página en blanco de su tamaño.
fn file_key(item: &PageItem) -> (Option<usize>, u32, u32) {
    match *item {
        PageItem::Page { source, .. } => (Some(source), 0, 0),
        PageItem::Blank {
            width_pt,
            height_pt,
        } => (None, width_pt.to_bits(), height_pt.to_bits()),
    }
}

/// Número de página dentro de su archivo.
fn page_number(item: &PageItem) -> u32 {
    match *item {
        PageItem::Page { page, .. } => page,
        PageItem::Blank { .. } => 1,
    }
}

/// Rango de qpdf para `pages`, en ese orden y con repetidas; las seguidas se abrevian (`1-3`).
fn range(pages: impl Iterator<Item = u32>) -> String {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for page in pages {
        match runs.last_mut() {
            Some((_, end)) if end.checked_add(1) == Some(page) => *end = page,
            _ => runs.push((page, page)),
        }
    }
    let parts: Vec<String> = runs
        .into_iter()
        .map(|(start, end)| {
            if start == end {
                start.to_string()
            } else {
                format!("{start}-{end}")
            }
        })
        .collect();
    parts.join(",")
}

/// Copia por trozos, atendiendo a la cancelación y al tiempo límite.
fn copy(from: &mut impl Read, to: &mut impl Write, ctx: &JobCtx) -> SpResult<()> {
    let mut chunk = vec![0; CHUNK];
    loop {
        ctx.check()?;
        let n = from.read(&mut chunk)?;
        if n == 0 {
            to.flush()?;
            return Ok(());
        }
        to.write_all(&chunk[..n])?;
    }
}

/// Copia el resultado del temporal a un archivo nuevo junto a `input` (o en la carpeta elegida).
/// Si falla, borra solo ese archivo, que acaba de crear.
///
/// # Errors
/// `Cancelled`, `Timeout` o `Io`; no queda ningún archivo nuevo.
pub fn deliver(
    mut source: impl Read,
    input: &Path,
    suffix: &str,
    extension: &str,
    target: &OutputTarget,
    ctx: &JobCtx,
) -> SpResult<PathBuf> {
    ctx.check()?;
    let (path, mut file) = create_output(input, suffix, extension, target)?;
    let copied = copy(&mut source, &mut file, ctx);
    drop(file);
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;

    use sp_core::CancelToken;

    use super::*;

    fn ctx() -> JobCtx {
        JobCtx::for_test(CancelToken::new())
    }

    /// Como en `tests/exec.rs`.
    fn qpdf() -> Option<Qpdf> {
        let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/qpdf/bin");
        if !vendor
            .join(format!("qpdf{}", std::env::consts::EXE_SUFFIX))
            .is_file()
        {
            assert!(
                std::env::var_os("SP_REQUIRE_QPDF").is_none_or(|v| v != "1"),
                "SP_REQUIRE_QPDF=1 y no hay vendor/qpdf/bin/qpdf.exe"
            );
            eprintln!("SKIP: sin vendor/qpdf (scripts/fetch-qpdf.ps1)");
            return None;
        }
        Some(Qpdf::locate(&vendor).unwrap())
    }

    /// Con la contraseña de propietario, qpdf puede recuperar la de usuario (cifrados anteriores
    /// a AES-256) y la escribe en claro en su informe de cifrado.
    #[test]
    fn no_report_on_disk_carries_a_password() {
        let Some(qpdf) = qpdf() else { return };
        let ctx = ctx();
        let work = TempWorkspace::new("sp-organize").unwrap();
        let plain = work.path().join("plano.pdf");
        write_blank(&plain, 100.0, 100.0).unwrap();
        let locked = work.path().join("cifrado.pdf");
        let args = [
            "--encrypt",
            "--user-password=CLAVE-DE-USUARIO",
            "--owner-password=CLAVE-DE-PROPIETARIO",
            "--bits=128",
            "--use-aes=y",
            "--",
            path_text(&plain).unwrap(),
            path_text(&locked).unwrap(),
        ]
        .map(str::to_owned);
        qpdf.run(&args, &ctx).unwrap();
        let input = Input {
            path: locked,
            password: Some("CLAVE-DE-PROPIETARIO".into()),
            position: None,
        };
        let source = Source::new(&input, 1).unwrap();
        let mut job = Assembly {
            qpdf: &qpdf,
            ctx: &ctx,
            sources: vec![source],
            primary: None,
            blanks: BTreeMap::new(),
            counts: vec![1],
            used: BTreeSet::from([0]),
            warned: false,
            type3: false,
            pdfa: false,
            work,
            reports: Vec::new(),
        };

        // Con el origen recortado se hacen todas las consultas.
        let notices = job.losses(&BTreeSet::from([0])).unwrap();

        assert!(notices.iter().any(|n| n == NO_PROTECTION), "{notices:?}");
        assert!(!job.reports.is_empty());
        for report in &job.reports {
            assert!(!report.contains("CLAVE-DE"), "contraseña en un informe");
        }
    }

    // Solo Windows impide borrar un archivo abierto (modo de compartición); en Unix el borrado
    // de un archivo abierto siempre funciona.
    #[cfg(windows)]
    #[test]
    fn a_part_that_cannot_be_deleted_does_not_abort_the_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("parte.pdf");
        std::fs::write(&part, b"contenido").unwrap();
        // Abierto sin compartir el borrado (como haría un antivirus): no se puede borrar.
        let _held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .open(&part)
            .unwrap();
        let mut zip = ZipWriter::new(File::create_new(tmp.path().join("partes.zip")).unwrap());

        add_part(&mut zip, &part, "a-parte-1.pdf".to_owned(), &ctx()).unwrap();

        zip.finish().unwrap();
        assert!(part.exists(), "la prueba no llegó a impedir el borrado");
    }

    /// Da un trozo y después cancela o falla, ya con el archivo del usuario creado.
    struct Interrupted<'a> {
        cancel: Option<&'a CancelToken>,
        given: bool,
        created: PathBuf,
    }

    impl Read for Interrupted<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            assert!(self.created.is_file());
            match self.cancel {
                Some(token) => token.cancel(),
                None if self.given => return Err(std::io::Error::other("disco lleno")),
                None => {}
            }
            self.given = true;
            buf.fill(b'x');
            Ok(buf.len())
        }
    }

    #[test]
    fn an_interrupted_final_copy_removes_only_the_file_it_created() {
        for cancelled in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let input = tmp.path().join("a.pdf");
            std::fs::write(&input, b"original").unwrap();
            let taken = tmp.path().join("a-extraido.pdf");
            std::fs::write(&taken, b"del usuario").unwrap();
            let token = CancelToken::new();
            let source = Interrupted {
                cancel: cancelled.then_some(&token),
                given: false,
                created: tmp.path().join("a-extraido (2).pdf"),
            };
            let created = source.created.clone();
            let ctx = JobCtx::for_test(token.clone());
            let target = OutputTarget::NextToInput;

            let error = deliver(source, &input, "-extraido", "pdf", &target, &ctx).unwrap_err();

            let expected = if cancelled {
                ErrorCode::Cancelled
            } else {
                ErrorCode::Io
            };
            assert_eq!(error.code, expected);
            assert!(!created.exists());
            assert_eq!(std::fs::read(&taken).unwrap(), b"del usuario");
            assert_eq!(std::fs::read(&input).unwrap(), b"original");
        }
    }

    #[test]
    fn ranges_keep_order_and_repeats() {
        assert_eq!(range([1, 2, 3].into_iter()), "1-3");
        assert_eq!(range([5, 4, 3].into_iter()), "5,4,3");
        assert_eq!(range([1, 1, 2, 4, 5, 2].into_iter()), "1,1-2,4-5,2");
        assert_eq!(range([u32::MAX, 1].into_iter()), format!("{},1", u32::MAX));
    }
}
