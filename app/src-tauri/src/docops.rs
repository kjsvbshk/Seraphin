//! Tarea `docops` (proteger, desbloquear, aplanar, numerar, marca de agua, comprimir, editar, firmar, recortar,
//! redactar, rellenar formularios, anotar, convertir a PDF/A-2b, `{ "op": "pdf_a" }`, y firma digital,
//! `{ "op": "digital_sign" }`): adaptador fino sobre `sp_docops::run`.
//!
//! Contrato de `JobSpec`: `inputs = [pdf]`; `[pdf, imagen]` para una marca de agua de imagen, o
//! `[pdf, …imágenes]` (hasta 50; `source` es el índice entre ellas) para editar y firmar;
//! `[pdf, certificado]` o `[pdf, certificado, imagen]` (recuadro con imagen, `source: 0`) para la
//! firma digital, con el `.pfx`/`.p12` validado como cualquier entrada; `options = { op, …campos
//! de la operación, password?, pfx_password? }`. Las contraseñas (`password`, `new_password` y la
//! del certificado, `pfx_password`, que pasa a `sp_sign::Password` sin copiarse) solo viven el
//! tiempo de ejecutar la tarea: ningún error las repite (los de `serde` pueden citar el valor
//! recibido, así que se descartan) y `JobSpec` las oculta en `Debug`.
//! Lo mismo con los valores de un formulario (`values`) y el motivo y lugar de la firma.
//!
//! Lo mismo con lo que se escribe en las anotaciones (`add`).
//!
//! Consultas (sin tarea): `list_form_fields` (los campos de un PDF para pintarlos),
//! `list_annotations` (las anotaciones que se pueden quitar) y `page_text_rects` (dónde está el
//! texto de una página, sin el texto, para resaltar).

use crate::commands::{is_local_disk_path, validate_input_file, validate_input_path};
use serde_json::{Map, Value};
use sp_convert::Format;
use sp_core::{CancelToken, ErrorCode, JobCtx, JobOutcome, JobRunner, JobSpec, SpError, SpResult};
use sp_docops::{
    Box2, Certificate, Content, DocOp, Element, Existing, Field, PageViews, Placed, Request,
};
use sp_organize::Qpdf;
use sp_pdf::PdfService;
use sp_sign::Password;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use tauri::State;

/// Nombre de la herramienta en `JobSpec.tool`.
pub const TOOL: &str = "docops";

fn unsupported(detail: &str) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, detail)
}

/// Lo que llega en `options`: la operación, la contraseña del PDF (`password`) y la del
/// certificado de la firma digital (`pfx_password`, ya como [`Password`], que se borra al
/// soltarse). Sin `Debug`: lleva contraseñas.
pub struct Options {
    pub op: DocOp,
    pub password: Option<String>,
    pub certificate_password: Option<Password>,
}

/// Separa `options` en la operación y sus contraseñas.
///
/// # Errors
/// `Unsupported` si `options` no es un objeto, la operación no se conoce o sus valores no valen,
/// o una contraseña no es texto. **Los errores nunca incluyen lo recibido:** el texto de `serde`
/// puede citar un valor (una contraseña mal tipada) y se descarta.
pub fn parse_options(options: &Value) -> SpResult<Options> {
    let Value::Object(map) = options else {
        return Err(unsupported("Las opciones de la tarea no son válidas."));
    };
    let mut op_map: Map<String, Value> = map.clone();
    // Opciones que el frontend puede arrastrar en un reintento.
    op_map.remove("engine_mode");
    op_map.remove("inputs");
    let password = match op_map.remove("password") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err(unsupported("La contraseña no es válida.")),
    };
    // El `String` de esta copia de las opciones pasa a `Password` sin volver a copiarse y se borra
    // al soltarse. (El `JobSpec` conserva el suyo mientras dura la tarea, como las demás
    // contraseñas.) Vacía también vale: hay certificados sin contraseña.
    let certificate_password = match op_map.remove("pfx_password") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(Password::from(s)),
        Some(_) => {
            return Err(unsupported("La contraseña del certificado no es válida."));
        }
    };
    // Sin `{e}`: ver arriba.
    let op: DocOp = serde_json::from_value(Value::Object(op_map))
        .map_err(|_| unsupported("La operación pedida no es válida."))?;
    Ok(Options {
        op,
        password,
        certificate_password,
    })
}

/// Imágenes que admiten editar y firmar (como `sp_docops`).
const MAX_IMAGES: usize = 50;

/// Extensiones del certificado de la firma digital.
const CERTIFICATE_EXTENSIONS: [&str; 2] = ["pfx", "p12"];

/// La firma digital lleva un recuadro con imagen (la entrada que sigue al certificado).
fn signs_with_image(op: &DocOp) -> bool {
    matches!(
        op,
        DocOp::DigitalSign {
            field: Some(Placed {
                element: Element::Image { .. },
                ..
            }),
            ..
        }
    )
}

/// Cuántas entradas puede llevar la operación: el PDF y, detrás, sus imágenes; en la firma
/// digital, el PDF, el certificado y, si el recuadro la lleva, la imagen.
pub fn inputs_needed(op: &DocOp) -> RangeInclusive<usize> {
    match op {
        DocOp::Watermark(mark) if matches!(mark.content, Content::Image { .. }) => 2..=2,
        DocOp::Edit { .. } | DocOp::Sign { .. } | DocOp::Compose(_) => 1..=1 + MAX_IMAGES,
        DocOp::DigitalSign { .. } if signs_with_image(op) => 3..=3,
        DocOp::DigitalSign { .. } => 2..=2,
        _ => 1..=1,
    }
}

/// Las entradas que son imágenes: detrás del PDF (y del certificado, en la firma digital).
fn first_image(op: &DocOp) -> usize {
    if matches!(op, DocOp::DigitalSign { .. }) {
        2
    } else {
        1
    }
}

/// Las imágenes de una tarea ya validada (las de editar, firmar y la firma digital): se retienen
/// para que no se borren mientras dura. Nunca el PDF ni el certificado.
#[must_use]
pub fn held_images(spec: &sp_core::JobSpec) -> Vec<PathBuf> {
    if spec.tool != TOOL {
        return Vec::new();
    }
    let digital = spec.options.get("op").and_then(Value::as_str) == Some("digital_sign");
    let first = if digital { 2 } else { 1 };
    spec.inputs.get(first..).unwrap_or_default().to_vec()
}

/// Error de validar una entrada, dicho para el usuario y sin su ruta.
fn input_error(what: &str, path: &Path, error: SpError) -> SpError {
    // La forma de la ruta se mira antes de tocar el disco: una de red sería una petición de red.
    if !is_local_disk_path(path) {
        return SpError::with_user_detail(
            error.code,
            format!("{what} no está en un disco local de este equipo."),
        );
    }
    if matches!(path.try_exists(), Ok(false)) {
        // Una firma generada aquí que ya se borró (al salir o por el tope de firmas guardadas).
        let signature = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|f| f.to_str())
            .is_some_and(|f| f.starts_with(&format!("{}-", crate::signature::PREFIX)));
        if signature {
            return SpError::with_user_detail(
                ErrorCode::Io,
                "La firma ya no está guardada: vuelve a crearla y aplica de nuevo.",
            );
        }
        let mut chars = what.chars();
        let lower: String = chars
            .next()
            .into_iter()
            .flat_map(char::to_lowercase)
            .chain(chars)
            .collect();
        return SpError::with_user_detail(ErrorCode::Io, format!("No se encuentra {lower}."));
    }
    SpError::with_user_detail(error.code, format!("{what} no se puede usar."))
}

/// Valida las entradas de una tarea `docops` ya con sus opciones: número, PDF y, si las hay,
/// imágenes `png`/`jpg`; todas en disco local. Devuelve las rutas canónicas.
///
/// # Errors
/// `Unsupported` (u `Io` si falta un archivo) con un texto para el usuario.
pub fn validate_inputs(inputs: &[PathBuf], options: &Value) -> SpResult<Vec<PathBuf>> {
    // La contraseña del certificado se suelta (y se borra) al salir de aquí.
    let Options { op, .. } = parse_options(options)?;
    let needed = inputs_needed(&op);
    let digital = matches!(op, DocOp::DigitalSign { .. });
    if !needed.contains(&inputs.len()) {
        return Err(unsupported(match (needed.start(), needed.end()) {
            _ if digital && signs_with_image(&op) => {
                "La firma digital con imagen necesita el PDF, el certificado (.pfx) y la imagen."
            }
            _ if digital => "La firma digital necesita el PDF y el certificado (.pfx).",
            (2, _) => "La marca de agua con imagen necesita el PDF y la imagen.",
            (_, 1) => "Esta operación trabaja con un solo PDF.",
            _ => "Se admiten el PDF y hasta 50 imágenes.",
        }));
    }
    let mut checked = vec![
        validate_input_path(&inputs[0], &[Format::Pdf])
            .map_err(|e| input_error("El PDF", &inputs[0], e))?,
    ];
    if digital {
        let pfx = validate_input_file(&inputs[1], &CERTIFICATE_EXTENSIONS)
            .map_err(|e| input_error("El certificado", &inputs[1], e))?;
        checked.push(pfx);
    }
    let mark = matches!(op, DocOp::Watermark(_));
    for (i, image) in inputs.iter().enumerate().skip(first_image(&op)) {
        let path = validate_input_path(image, &[Format::Png, Format::Jpg]).map_err(|e| {
            let what = if mark {
                "La imagen de la marca de agua".to_owned()
            } else if digital {
                "La imagen de la firma".to_owned()
            } else {
                format!("La imagen {i}")
            };
            input_error(&what, image, e)
        })?;
        checked.push(path);
    }
    Ok(checked)
}

/// Ejecuta tareas `docops` con el `qpdf.exe` del paquete y el `PdfService` de los motores (un solo
/// PDFium en la app: no se crea otro enlace).
pub struct DocopsRunner {
    qpdf: SpResult<Qpdf>,
    pdfium: Arc<PdfService>,
    /// Cómo se ven las páginas del último PDF del que se pidió el texto: así cada página no
    /// vuelve a leer el documento entero. Solo geometría; vale mientras el archivo no cambie.
    views: Mutex<Option<(FileState, PageViews)>>,
    queries: QueryTokens,
}

/// Las consultas (campos, anotaciones, texto de una página) son del PDF a la vista: pedir las de
/// otro cancela las que sigan en curso del anterior, que leen el documento entero con qpdf o
/// PDFium y compiten con el visor. Las del mismo PDF comparten señal y no se cancelan entre sí.
#[derive(Default)]
pub struct QueryTokens(Mutex<Option<(PathBuf, CancelToken)>>);

impl QueryTokens {
    /// La señal de cancelación para una consulta sobre `path`.
    pub fn for_document(&self, path: &Path) -> CancelToken {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((known, token)) = current.as_ref()
            && known == path
        {
            return token.clone();
        }
        if let Some((_, previous)) = current.take() {
            previous.cancel();
        }
        let token = CancelToken::new();
        *current = Some((path.to_path_buf(), token.clone()));
        token
    }
}

/// Un archivo tal como está: si cambia su tamaño o su fecha, es otro.
#[derive(PartialEq)]
struct FileState {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

impl DocopsRunner {
    /// `dir` es la carpeta con `qpdf.exe`. Si falta, el ejecutor se crea igual y cada tarea
    /// falla con `EngineUnavailable` (la app arranca).
    pub fn new(dir: &Path, pdfium: Arc<PdfService>) -> Self {
        Self {
            qpdf: Qpdf::locate(dir),
            pdfium,
            views: Mutex::new(None),
            queries: QueryTokens::default(),
        }
    }

    /// `true` si `qpdf.exe` está.
    pub fn available(&self) -> bool {
        self.qpdf.is_ok()
    }

    /// Los campos del formulario de `path`, validado aquí como cualquier entrada.
    ///
    /// # Errors
    /// `Unsupported` o `Io` si la ruta no vale; los de [`sp_docops::list_fields`]. Ningún error
    /// lleva la ruta, la contraseña ni valores.
    pub fn form_fields(&self, path: &Path, password: Option<&str>) -> SpResult<Vec<Field>> {
        let checked = validate_input_path(path, &[Format::Pdf])
            .map_err(|e| input_error("El PDF", path, e))?;
        let qpdf = self.qpdf.as_ref().map_err(Clone::clone)?;
        let ctx = JobCtx::standalone(self.queries.for_document(&checked), LIST_TIMEOUT);
        sp_docops::list_fields(qpdf, &checked, password, &ctx)
    }

    /// Las anotaciones de `path` que se pueden quitar, validado aquí como cualquier entrada.
    ///
    /// # Errors
    /// Como [`form_fields`](Self::form_fields), y los de [`sp_docops::list_annotations`].
    pub fn annotations(&self, path: &Path, password: Option<&str>) -> SpResult<Vec<Existing>> {
        let checked = validate_input_path(path, &[Format::Pdf])
            .map_err(|e| input_error("El PDF", path, e))?;
        let qpdf = self.qpdf.as_ref().map_err(Clone::clone)?;
        let ctx = JobCtx::standalone(self.queries.for_document(&checked), LIST_TIMEOUT);
        sp_docops::list_annotations(qpdf, &checked, password, &ctx)
    }

    /// Las líneas de texto de la página `page` (base 1) de `path`, palabra a palabra, sin el
    /// texto.
    ///
    /// # Errors
    /// Como [`form_fields`](Self::form_fields); `Unsupported` si la página no existe.
    pub fn text_lines(
        &self,
        path: &Path,
        password: Option<&str>,
        page: u32,
    ) -> SpResult<Vec<Vec<Box2>>> {
        let checked = validate_input_path(path, &[Format::Pdf])
            .map_err(|e| input_error("El PDF", path, e))?;
        let qpdf = self.qpdf.as_ref().map_err(Clone::clone)?;
        let ctx = JobCtx::standalone(self.queries.for_document(&checked), LIST_TIMEOUT);
        let meta = std::fs::metadata(&checked)?;
        let state = FileState {
            path: checked.clone(),
            len: meta.len(),
            modified: meta.modified().ok(),
        };
        let cached = {
            let guard = self.views.lock().unwrap_or_else(PoisonError::into_inner);
            guard
                .as_ref()
                .filter(|(known, _)| *known == state)
                .map(|(_, views)| views.clone())
        };
        let views = match cached {
            Some(views) => views,
            None => {
                // Sin el candado mientras trabaja qpdf.
                let views = sp_docops::page_views(qpdf, &checked, password, &ctx)?;
                *self.views.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some((state, views.clone()));
                views
            }
        };
        // La contraseña se comprueba igual: PDFium abre el documento cada vez.
        sp_docops::page_text_lines(&self.pdfium, &checked, password, &views, page, &ctx)
    }
}

/// Tiempo máximo para leer los campos de un formulario, las anotaciones o el texto de una página.
const LIST_TIMEOUT: Duration = Duration::from_secs(120);

/// Los campos de un formulario con lo que tienen; se lee fuera del hilo de la interfaz.
#[tauri::command]
pub async fn list_form_fields(
    state: State<'_, crate::commands::AppState>,
    runner: State<'_, Arc<DocopsRunner>>,
    path: String,
    password: Option<String>,
) -> Result<Vec<Field>, SpError> {
    let snapshot = state.documents.resolve(&path)?;
    let runner = Arc::clone(&runner);
    tauri::async_runtime::spawn_blocking(move || {
        runner.form_fields(
            snapshot.as_ref().map_or(Path::new(&path), |s| s.path()),
            password.as_deref(),
        )
    })
    .await
    .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))?
}

/// Las anotaciones que se pueden quitar, con dónde se ven; se lee fuera del hilo de la interfaz.
#[tauri::command]
pub async fn list_annotations(
    state: State<'_, crate::commands::AppState>,
    runner: State<'_, Arc<DocopsRunner>>,
    path: String,
    password: Option<String>,
) -> Result<Vec<Existing>, SpError> {
    let snapshot = state.documents.resolve(&path)?;
    let runner = Arc::clone(&runner);
    tauri::async_runtime::spawn_blocking(move || {
        runner.annotations(
            snapshot.as_ref().map_or(Path::new(&path), |s| s.path()),
            password.as_deref(),
        )
    })
    .await
    .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))?
}

/// Dónde está el texto de una página (líneas de palabras, en puntos del visor), sin el texto.
#[tauri::command]
pub async fn page_text_rects(
    state: State<'_, crate::commands::AppState>,
    runner: State<'_, Arc<DocopsRunner>>,
    path: String,
    password: Option<String>,
    page: u32,
) -> Result<Vec<Vec<Box2>>, SpError> {
    let snapshot = state.documents.resolve(&path)?;
    let runner = Arc::clone(&runner);
    tauri::async_runtime::spawn_blocking(move || {
        runner.text_lines(
            snapshot.as_ref().map_or(Path::new(&path), |s| s.path()),
            password.as_deref(),
            page,
        )
    })
    .await
    .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))?
}

impl JobRunner for DocopsRunner {
    fn run(&self, spec: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome> {
        let qpdf = self.qpdf.as_ref().map_err(Clone::clone)?;
        let Options {
            op,
            password,
            certificate_password,
        } = parse_options(&spec.options)?;
        if !inputs_needed(&op).contains(&spec.inputs.len()) {
            return Err(unsupported("El número de archivos no corresponde."));
        }
        // La contraseña pasa al certificado sin copiarse; sin ella, la de un `.pfx` sin contraseña.
        let certificate = matches!(op, DocOp::DigitalSign { .. }).then(|| {
            Certificate::new(
                spec.inputs[1].clone(),
                certificate_password.unwrap_or_else(|| Password::from(String::new())),
            )
        });
        let images: Vec<&Path> = spec.inputs[first_image(&op)..]
            .iter()
            .map(PathBuf::as_path)
            .collect();
        let req = Request {
            input: &spec.inputs[0],
            password: password.as_deref(),
            images: &images,
            pdfium: &self.pdfium,
            certificate: certificate.as_ref(),
        };
        sp_docops::run(qpdf, &op, &req, &spec.output, ctx)
    }
}
