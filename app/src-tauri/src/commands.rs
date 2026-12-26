//! Comandos Tauri: adaptadores finos entre el frontend y los crates `sp-*`.
//!
//! Toda ruta que llega por IPC se canonicaliza y valida aquí; el frontend nunca es de fiar.

use crate::pdf_actor::{DocInfo, PdfHandle};
use serde_json::Value;
use sp_convert::{Capabilities, EngineStatus, Format, Registry};
use sp_core::{ErrorCode, JobId, JobQueue, JobSpec, OutputTarget, SpError, SpResult};
use sp_reflow::{EditableText, SelectableText};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

/// Herramientas que `submit_job` acepta (no hay un comando genérico «ejecutar»).
const KNOWN_TOOLS: [&str; 3] = ["convert", crate::organize::TOOL, crate::docops::TOOL];

/// Rutas de disco local, decididas sin tocar el disco (Windows: `C:\...`; Unix: absolutas fuera
/// de `/net` y `/Network`) y, ya canonicalizadas, comprobando el montaje en macOS. Viven en
/// `sp-core` para que la app y los motores usen la misma regla.
pub use sp_core::{is_canonical_local_disk_path, is_local_disk_path};

#[derive(Debug, Default)]
struct AllowInner {
    /// Archivos producidos por tareas.
    outputs: HashSet<PathBuf>,
    /// Documentos abiertos: `doc_id` → ruta canónica.
    docs: HashMap<String, PathBuf>,
}

/// Rutas que `open_path` y `reveal_in_folder` pueden tocar: documentos abiertos y archivos
/// producidos por tareas. Siempre rutas canónicas.
#[derive(Debug, Default)]
pub struct PathAllowlist(Mutex<AllowInner>);

impl PathAllowlist {
    fn lock(&self) -> std::sync::MutexGuard<'_, AllowInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Permite un archivo producido por una tarea (si existe). Los fallos se ignoran.
    pub fn allow_existing(&self, path: &Path) {
        if is_local_disk_path(path)
            && let Ok(canon) = dunce::canonicalize(path)
        {
            self.lock().outputs.insert(canon);
        }
    }

    /// Permite el documento abierto `doc_id` mientras siga abierto.
    pub fn allow_doc(&self, doc_id: &str, canonical: PathBuf) {
        self.lock().docs.insert(doc_id.to_owned(), canonical);
    }

    /// El documento se cerró: su ruta deja de estar permitida salvo que sea también una salida
    /// de tarea u otro documento abierto.
    pub fn release_doc(&self, doc_id: &str) {
        self.lock().docs.remove(doc_id);
    }

    fn contains(&self, path: &Path) -> bool {
        let g = self.lock();
        g.outputs.contains(path) || g.docs.values().any(|d| d == path)
    }

    /// `path` debe ser una ruta de disco local, existir y estar permitida; devuelve la canónica.
    /// La forma de la ruta se valida antes de cualquier acceso al disco (nunca toca la red).
    pub fn check(&self, path: &Path) -> SpResult<PathBuf> {
        if !is_local_disk_path(path) {
            return Err(unsupported("ruta no permitida"));
        }
        if self.contains(path) {
            return Ok(path.to_path_buf());
        }
        let canon = dunce::canonicalize(path).map_err(|e| unsupported(format!("ruta: {e}")))?;
        if is_canonical_local_disk_path(&canon) && self.contains(&canon) {
            Ok(canon)
        } else {
            Err(unsupported("ruta no permitida"))
        }
    }
}

/// Estado gestionado por Tauri.
pub struct AppState {
    pub runner: Arc<dyn sp_core::JobRunner>,
    pub documents: crate::session::Documents,
    pub pdf: PdfHandle,
    pub queue: Arc<JobQueue>,
    pub registry: Arc<Registry>,
    /// Serializa admisiones y cambios de consentimiento sin retener el bloqueo al convertir.
    #[cfg(windows)]
    pub admission: Arc<Mutex<()>>,
    #[cfg(windows)]
    pub ms_office: Arc<sp_office::SessionOffice>,
    /// Formatos que algún motor registrado sabe leer; las entradas de `submit_job` deben ser de
    /// estos. Se recalcula en `refresh_engines`.
    pub sources: Arc<RwLock<Vec<Format>>>,
    pub allowed: Arc<PathAllowlist>,
    /// Tesseract: idiomas de OCR (modelos del paquete y los importados por el usuario).
    pub tess: Arc<sp_ocr::Tesseract>,
    /// El `qpdf.exe` del paquete está (lo necesita Organizar).
    pub qpdf_ready: bool,
}

impl AppState {
    /// Copia de los formatos de origen vigentes.
    pub fn sources(&self) -> Vec<Format> {
        self.sources
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Vuelve a sondear los motores, recalcula `sources` con el resultado y devuelve las
/// capacidades nuevas. Bloqueante (puede lanzar procesos de sondeo): llámalo fuera del hilo de UI.
pub fn refresh_capabilities(registry: &Registry, sources: &RwLock<Vec<Format>>) -> Capabilities {
    registry.refresh();
    let caps = registry.capabilities();
    *sources.write().unwrap_or_else(PoisonError::into_inner) = caps.sources.clone();
    caps
}

/// Añade qpdf (Organizar) a los motores: no es un motor de conversión del registro, pero la
/// interfaz decide con esta lista qué herramientas ofrece.
pub fn with_qpdf(mut caps: Capabilities, ready: bool) -> Capabilities {
    caps.engines.push(EngineStatus {
        id: "qpdf".into(),
        availability: if ready { "ready" } else { "missing" }.into(),
        detail: (!ready).then(|| format!("falta qpdf{}", std::env::consts::EXE_SUFFIX)),
    });
    caps
}

/// Añade a las capacidades la firma con certificado (`digital_sign`) donde existe (Windows). En
/// otros sistemas aún no hay firma: no se anuncia y la interfaz no ofrece la herramienta.
pub fn with_digital_sign(mut caps: Capabilities) -> Capabilities {
    if sp_sign::available() {
        caps.engines.push(EngineStatus {
            id: "digital_sign".into(),
            availability: "ready".into(),
            detail: None,
        });
    }
    caps
}

fn unsupported(detail: impl Into<String>) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, detail)
}

/// Canonicaliza y valida un archivo de entrada: existe, es archivo, no es UNC y su extensión
/// (tras canonicalizar, así `..` no la disfraza) pertenece a `allowed`.
pub fn validate_input_path(p: &Path, allowed: &[Format]) -> SpResult<PathBuf> {
    let canon = local_file(p)?;
    match Format::from_path(&canon) {
        Some(f) if allowed.contains(&f) => Ok(canon),
        _ => Err(unsupported("extensión no permitida")),
    }
}

/// Como [`validate_input_path`], para archivos que no son documentos (el certificado `.pfx`):
/// la extensión, sin distinguir mayúsculas, tiene que ser una de `extensions` (sin punto).
pub fn validate_input_file(p: &Path, extensions: &[&str]) -> SpResult<PathBuf> {
    let canon = local_file(p)?;
    let ext = canon.extension().and_then(|e| e.to_str()).unwrap_or("");
    if extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)) {
        Ok(canon)
    } else {
        Err(unsupported("extensión no permitida"))
    }
}

/// Canonicaliza un archivo de entrada: existe, es archivo y está en un disco local.
fn local_file(p: &Path) -> SpResult<PathBuf> {
    // Antes de tocar el disco: canonicalizar una ruta de red sería una petición de red (SMB/NTLM).
    if !is_local_disk_path(p) {
        return Err(unsupported(
            "solo se admiten rutas absolutas de disco local",
        ));
    }
    let canon = dunce::canonicalize(p).map_err(|e| unsupported(format!("ruta: {e}")))?;
    if !is_canonical_local_disk_path(&canon) {
        return Err(unsupported("ruta de red no permitida"));
    }
    if !canon.is_file() {
        return Err(unsupported("no es un archivo"));
    }
    Ok(canon)
}

/// Canonicaliza y valida una carpeta de salida: existe, es carpeta y no es UNC.
pub fn validate_output_dir(p: &Path) -> SpResult<PathBuf> {
    if !is_local_disk_path(p) {
        return Err(unsupported(
            "solo se admiten rutas absolutas de disco local",
        ));
    }
    let canon = dunce::canonicalize(p).map_err(|e| unsupported(format!("carpeta: {e}")))?;
    if !is_canonical_local_disk_path(&canon) || !canon.is_dir() {
        return Err(unsupported(
            "la salida debe ser una carpeta local existente",
        ));
    }
    Ok(canon)
}

/// Valida un `JobSpec` recibido del frontend y devuelve la versión saneada (rutas canónicas).
pub fn validate_spec(mut spec: JobSpec, sources: &[Format]) -> SpResult<JobSpec> {
    if !KNOWN_TOOLS.contains(&spec.tool.as_str()) {
        return Err(unsupported("herramienta desconocida"));
    }
    if spec.inputs.is_empty() {
        return Err(unsupported("sin archivos de entrada"));
    }
    let organize = spec.tool == crate::organize::TOOL;
    let docops = spec.tool == crate::docops::TOOL;
    // El tope es de Organizar: las conversiones por lotes no lo tienen.
    if organize && spec.inputs.len() > crate::organize::MAX_INPUTS {
        return Err(SpError::with_user_detail(
            ErrorCode::TooLarge,
            format!(
                "Hay demasiados archivos (máximo {}).",
                crate::organize::MAX_INPUTS
            ),
        ));
    }
    // Organizar solo trabaja con PDF, tengan o no motor de conversión.
    let allowed: &[Format] = if organize { &[Format::Pdf] } else { sources };
    // Organizar junta varios archivos: sus errores dicen cuál de la lista falla.
    let positions = if organize {
        Some(crate::organize::list_positions(
            &spec.options,
            spec.inputs.len(),
        )?)
    } else {
        None
    };
    spec.inputs = if docops {
        // Operación y número de entradas primero; el PDF y la imagen de la marca de agua, también.
        crate::docops::validate_inputs(&spec.inputs, &spec.options)?
    } else {
        spec.inputs
            .iter()
            .enumerate()
            .map(|(i, p)| {
                validate_input_path(p, allowed).map_err(|e| match &positions {
                    Some(positions) => crate::organize::input_error(positions[i], p, e),
                    None => e,
                })
            })
            .collect::<SpResult<_>>()?
    };
    if organize {
        // Rechaza ya (y no al ejecutar) una operación o unas contraseñas mal formadas.
        crate::organize::parse_options(&spec.options, spec.inputs.len())?;
    }
    match &mut spec.options {
        Value::Null => {}
        // `inputs` lo rellena el runner a partir de `spec.inputs`; el frontend no puede colar rutas ahí.
        Value::Object(map) => {
            map.remove("inputs");
        }
        _ => return Err(unsupported("options debe ser un objeto")),
    }
    if let OutputTarget::Folder(dir) = &spec.output {
        spec.output = OutputTarget::Folder(validate_output_dir(dir)?);
    }
    Ok(spec)
}

fn join_err(e: tauri::Error) -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, e.to_string())
}

#[tauri::command]
pub async fn open_document(
    state: State<'_, AppState>,
    path: String,
    password: Option<String>,
) -> Result<DocInfo, SpError> {
    let snapshot = state.documents.resolve(&path)?;
    let canon = validate_input_path(
        snapshot.as_ref().map_or(Path::new(&path), |s| s.path()),
        &[Format::Pdf],
    )?;
    let pdf = state.pdf.clone();
    let target = canon.clone();
    let info = tauri::async_runtime::spawn_blocking(move || pdf.open(&target, password))
        .await
        .map_err(join_err)??;
    if snapshot.is_none() {
        state.allowed.allow_doc(&info.doc_id, canon);
    }
    Ok(info)
}

/// El texto seleccionable de la página `page` (base 0) de un documento abierto, para pintarlo
/// encima de su imagen. No se registra: es contenido del documento.
#[tauri::command]
pub async fn page_text(
    state: State<'_, AppState>,
    doc_id: String,
    page: u32,
) -> Result<SelectableText, SpError> {
    let pdf = state.pdf.clone();
    tauri::async_runtime::spawn_blocking(move || pdf.page_text(&doc_id, page as usize))
        .await
        .map_err(join_err)?
}

/// Los párrafos editables de la página `page` (base 0) de un documento abierto: su caja, su texto
/// y la letra con la que están escritos. No se registra: es contenido del documento.
#[tauri::command]
pub async fn page_blocks(
    state: State<'_, AppState>,
    doc_id: String,
    page: u32,
) -> Result<EditableText, SpError> {
    let pdf = state.pdf.clone();
    tauri::async_runtime::spawn_blocking(move || pdf.page_blocks(&doc_id, page as usize))
        .await
        .map_err(join_err)?
}

#[tauri::command]
pub fn close_document(state: State<'_, AppState>, doc_id: String) {
    state.allowed.release_doc(&doc_id);
    state.pdf.close(&doc_id);
}

#[tauri::command]
pub async fn submit_job(
    state: State<'_, AppState>,
    signatures: State<'_, Arc<crate::signature::SignatureStore>>,
    spec: JobSpec,
) -> Result<String, SpError> {
    let sources = state.sources();
    let spec = tauri::async_runtime::spawn_blocking(move || validate_spec(spec, &sources))
        .await
        .map_err(join_err)??;
    // Las imágenes de editar y firmar (las firmas entre ellas) no se borran mientras viva la tarea.
    let images = crate::docops::held_images(&spec);
    #[cfg(windows)]
    let _admission = state.admission.try_lock().map_err(|_| office_busy())?;
    #[cfg(windows)]
    if spec.options.get("engine_mode").and_then(Value::as_str) == Some("ms_office")
        && !state.ms_office.enabled()
    {
        return Err(SpError::with_user_detail(
            ErrorCode::EngineUnavailable,
            "Para utilizar Microsoft Office, actívalo en Ajustes.",
        ));
    }
    let id = state.queue.submit(spec).to_string();
    if !images.is_empty() {
        signatures.hold(&id, &images);
    }
    Ok(id)
}

#[cfg(windows)]
fn office_busy() -> SpError {
    SpError::with_user_detail(
        ErrorCode::EngineUnavailable,
        "Espera a que terminen las tareas o cancélalas antes de cambiar el acceso a Office.",
    )
}

#[derive(Clone, Copy)]
enum Probe {
    Cached,
    Refresh,
    #[cfg(windows)]
    Office(bool),
}

async fn capabilities(state: State<'_, AppState>, probe: Probe) -> SpResult<Capabilities> {
    let registry = Arc::clone(&state.registry);
    let sources = Arc::clone(&state.sources);
    let qpdf = state.qpdf_ready;
    #[cfg(windows)]
    let (office, admission, queue) = (
        Arc::clone(&state.ms_office),
        Arc::clone(&state.admission),
        Arc::clone(&state.queue),
    );
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(windows)]
        let _guard = if let Probe::Office(enabled) = probe {
            let guard = admission.try_lock().map_err(|_| office_busy())?;
            if !queue.is_idle() {
                return Err(office_busy());
            }
            office.set_enabled(enabled);
            Some(guard)
        } else {
            None
        };
        #[cfg(windows)]
        if matches!(probe, Probe::Refresh) {
            office.refresh_if_enabled();
        }
        let mut caps = if matches!(probe, Probe::Cached) {
            registry.capabilities()
        } else {
            refresh_capabilities(&registry, &sources)
        };
        mark_office_access(&mut caps, {
            #[cfg(windows)]
            {
                office.enabled()
            }
            #[cfg(not(windows))]
            {
                false
            }
        });
        Ok(with_digital_sign(with_qpdf(caps, qpdf)))
    })
    .await
    .map_err(join_err)?
}

fn mark_office_access(caps: &mut Capabilities, enabled: bool) {
    if !enabled && let Some(engine) = caps.engines.iter_mut().find(|e| e.id == "ms_office") {
        engine.availability = "disabled".into();
        engine.detail = None;
    }
}

#[tauri::command]
pub async fn get_capabilities(state: State<'_, AppState>) -> SpResult<Capabilities> {
    capabilities(state, Probe::Cached).await
}

#[tauri::command]
pub async fn refresh_engines(state: State<'_, AppState>) -> SpResult<Capabilities> {
    capabilities(state, Probe::Refresh).await
}

/// Elección explícita para esta ejecución. Nunca se restaura desde preferencias antiguas.
#[tauri::command]
pub async fn set_office_access(
    state: State<'_, AppState>,
    enabled: bool,
) -> SpResult<Capabilities> {
    #[cfg(windows)]
    {
        capabilities(state, Probe::Office(enabled)).await
    }
    #[cfg(not(windows))]
    {
        let _ = (state, enabled);
        Err(unsupported(
            "Microsoft Office solo está disponible en Windows",
        ))
    }
}

#[tauri::command]
pub fn cancel_job(state: State<'_, AppState>, id: String) -> Result<(), SpError> {
    let id: JobId = serde_json::from_value(Value::String(id))
        .map_err(|_| unsupported("identificador de tarea"))?;
    state.queue.cancel(&id);
    Ok(())
}

#[tauri::command]
pub async fn reveal_in_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<(), SpError> {
    let allowed = Arc::clone(&state.allowed);
    tauri::async_runtime::spawn_blocking(move || {
        let canon = allowed.check(Path::new(&path))?;
        app.opener()
            .reveal_item_in_dir(&canon)
            .map_err(|e| SpError::with_detail(ErrorCode::Io, e.to_string()))
    })
    .await
    .map_err(join_err)?
}

#[tauri::command]
pub async fn open_path(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<(), SpError> {
    let allowed = Arc::clone(&state.allowed);
    tauri::async_runtime::spawn_blocking(move || {
        let canon = allowed.check(Path::new(&path))?;
        app.opener()
            .open_path(canon.to_string_lossy(), None::<&str>)
            .map_err(|e| SpError::with_detail(ErrorCode::Io, e.to_string()))
    })
    .await
    .map_err(join_err)?
}

/// Miniatura PNG (`data:` URL) de una imagen; se decodifica fuera del hilo de la interfaz.
#[tauri::command]
pub async fn image_thumbnail(path: String, max_px: u32) -> Result<String, SpError> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::thumbnail::thumbnail_data_url(Path::new(&path), max_px)
    })
    .await
    .map_err(join_err)?
}
