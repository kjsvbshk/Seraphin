//! Adaptador de sesión. Los identificadores recibidos nunca se usan como rutas de disco.
use crate::commands::{AppState, validate_input_path, validate_output_dir, validate_spec};
use crate::pdf_actor::PdfHandle;
use sp_convert::Format;
use sp_core::session::document::{Change, CheckPdf, Cursor, Document, SharedDocument, Snapshot};
use sp_core::session::{RevisionId, SessionId};
use sp_core::{ErrorCode, JobSpec, OutputTarget, SpError, SpResult};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::{State, Window};

#[derive(Default)]
pub struct Documents(Mutex<Option<SharedDocument>>);

fn reject(message: &str) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, message)
}

fn main_window(window: &Window) -> SpResult<()> {
    if window.label() != "main" {
        return Err(reject("Esta ventana no puede usar la sesión."));
    }
    Ok(())
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Documents {
    fn current(&self) -> SpResult<SharedDocument> {
        lock(&self.0)
            .clone()
            .ok_or_else(|| reject("La sesión ya no está abierta."))
    }

    fn get(&self, id: SessionId) -> SpResult<SharedDocument> {
        let document = self.current()?;
        if lock(&document).cursor().status.session != id {
            return Err(reject("La sesión ha cambiado."));
        }
        Ok(document)
    }

    pub fn clear(&self) {
        lock(&self.0).take();
    }

    pub fn resolve(&self, path: &str) -> SpResult<Option<Arc<Snapshot>>> {
        if !path.starts_with("sp-session://") {
            return Ok(None);
        }
        let doc = self.current()?;
        Ok(Some(lock(&doc).resolve(path)?))
    }
}

struct Inspector(PdfHandle);

impl CheckPdf for Inspector {
    fn check(&self, path: &Path) -> SpResult<()> {
        let info = self.0.open(path, None)?;
        self.0.close(&info.doc_id);
        if info.page_count == 0 {
            return Err(SpError::new(ErrorCode::NoPages));
        }
        Ok(())
    }
}

fn join_error(e: tauri::Error) -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, e.to_string())
}

#[tauri::command]
pub async fn session_open(
    window: Window,
    state: State<'_, AppState>,
    path: String,
) -> SpResult<Cursor> {
    main_window(&window)?;
    let pdf = Inspector(state.pdf.clone());
    let doc = tauri::async_runtime::spawn_blocking(move || {
        let source = validate_input_path(Path::new(&path), &[Format::Pdf])?;
        validate_output_dir(&std::env::temp_dir())?;
        let doc = Document::open(&source)?;
        pdf.check(doc.current()?.path())?;
        Ok::<_, SpError>(doc)
    })
    .await
    .map_err(join_error)??;
    let cursor = doc.cursor();
    let mut slot = lock(&state.documents.0);
    if slot.is_some() {
        return Err(reject("Cierra primero el documento de la sesión."));
    }
    *slot = Some(Arc::new(Mutex::new(doc)));
    Ok(cursor)
}

/// La sesión que ya estaba abierta, para recuperarla si se recarga la interfaz.
#[tauri::command]
pub fn session_current(window: Window, state: State<'_, AppState>) -> SpResult<Option<Cursor>> {
    main_window(&window)?;
    let doc = lock(&state.documents.0).clone();
    Ok(doc.map(|doc| lock(&doc).cursor()))
}

#[tauri::command]
pub fn session_status(
    window: Window,
    state: State<'_, AppState>,
    session: SessionId,
) -> SpResult<Cursor> {
    main_window(&window)?;
    let doc = state.documents.get(session)?;
    Ok(lock(&doc).cursor())
}

#[tauri::command]
pub fn session_undo(
    window: Window,
    state: State<'_, AppState>,
    session: SessionId,
    revision: RevisionId,
) -> SpResult<Cursor> {
    main_window(&window)?;
    let doc = state.documents.get(session)?;
    lock(&doc).undo(revision)
}

#[tauri::command]
pub fn session_redo(
    window: Window,
    state: State<'_, AppState>,
    session: SessionId,
    revision: RevisionId,
) -> SpResult<Cursor> {
    main_window(&window)?;
    let doc = state.documents.get(session)?;
    lock(&doc).redo(revision)
}

#[tauri::command]
pub async fn session_close(
    window: Window,
    state: State<'_, AppState>,
    session: SessionId,
    revision: RevisionId,
    discard: bool,
) -> SpResult<()> {
    main_window(&window)?;
    let doc = {
        let mut slot = lock(&state.documents.0);
        let status = lock(
            slot.as_ref()
                .ok_or_else(|| reject("La sesión ya está cerrada."))?,
        )
        .cursor()
        .status;
        if status.session != session
            || status.revision != revision
            || status.busy
            || (status.dirty && !discard)
        {
            return Err(reject(
                "Hay cambios pendientes. Revisa el documento antes de cerrarlo.",
            ));
        }
        slot.take()
    };
    tauri::async_runtime::spawn_blocking(move || drop(doc))
        .await
        .map_err(join_error)
}

fn is_export(spec: &JobSpec) -> SpResult<bool> {
    let op = spec
        .options
        .get("op")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    if (spec.tool == "docops"
        && (matches!(
            op,
            "protect" | "digital_sign" | "pdf_a" | "redact" | "apply_redactions"
        ) || (op == "compose"
            && spec
                .options
                .get("steps")
                .and_then(|s| s.as_array())
                .is_some_and(|steps| steps.iter().any(|s| s["op"] == "apply_redactions")))))
        || (spec.tool == "organize" && op == "split")
        || (spec.tool == "convert"
            && spec.inputs.len() == 1
            && matches!(
                spec.options["to"].as_str(),
                Some("jpg" | "png" | "docx" | "pptx" | "xlsx")
            ))
    {
        if !matches!(spec.output, OutputTarget::Folder(_)) {
            return Err(reject("Elige una carpeta para exportar el resultado."));
        }
        return Ok(true);
    }
    let allowed = match spec.tool.as_str() {
        "docops" => matches!(
            op,
            "edit"
                | "edit_text"
                | "sign"
                | "compose"
                | "page_numbers"
                | "watermark"
                | "compress"
                | "crop"
                | "annotate"
                | "flatten"
                | "fill_form"
        ),
        "organize" => matches!(op, "merge" | "rotate" | "extract" | "delete" | "organize"),
        "convert" => {
            spec.inputs.len() == 1
                && spec.options["to"] == "pdf"
                && spec.options.get("engine_mode").is_none()
        }
        _ => false,
    };
    if !allowed {
        return Err(reject("Esta operación no admite sesiones."));
    }
    Ok(false)
}

#[tauri::command]
pub async fn session_apply(
    window: Window,
    state: State<'_, AppState>,
    signatures: State<'_, Arc<crate::signature::SignatureStore>>,
    session: SessionId,
    revision: RevisionId,
    mut spec: JobSpec,
) -> SpResult<String> {
    main_window(&window)?;
    let doc = state.documents.get(session)?;
    let (snapshot, handle) = {
        let doc = lock(&doc);
        let cursor = doc.cursor();
        if cursor.status.revision != revision {
            return Err(reject("La revisión ya no está activa."));
        }
        (doc.current()?, cursor.handle)
    };
    if !spec.inputs.iter().any(|p| p.as_os_str() == handle.as_str()) {
        return Err(reject("Esta herramienta necesita el documento activo."));
    }
    let export = is_export(&spec)?;
    for input in &mut spec.inputs {
        if input.as_os_str() == handle.as_str() {
            *input = snapshot.path().to_owned();
        }
    }
    if !export {
        spec.output = OutputTarget::NextToInput;
    }
    let sources = state.sources();
    let spec = tauri::async_runtime::spawn_blocking(move || validate_spec(spec, &sources))
        .await
        .map_err(join_error)??;
    let images = crate::docops::held_images(&spec);
    #[cfg(windows)]
    let _admission = state
        .admission
        .try_lock()
        .map_err(|_| reject("Se están actualizando los motores."))?;
    let slot = lock(&state.documents.0);
    if !slot
        .as_ref()
        .is_some_and(|active| Arc::ptr_eq(active, &doc))
    {
        return Err(reject("La sesión ya se cerró."));
    }
    let change = if export {
        Change::export(doc, revision, state.runner.clone())?
    } else {
        Change::apply(
            doc,
            revision,
            state.runner.clone(),
            Arc::new(Inspector(state.pdf.clone())),
        )?
    };
    let id = state.queue.submit_with(spec, Arc::new(change)).to_string();
    if !images.is_empty() {
        signatures.hold(&id, &images);
    }
    Ok(id)
}

#[tauri::command]
pub async fn session_finalize(
    window: Window,
    state: State<'_, AppState>,
    session: SessionId,
    revision: RevisionId,
    folder: PathBuf,
) -> SpResult<String> {
    main_window(&window)?;
    let folder = tauri::async_runtime::spawn_blocking(move || validate_output_dir(&folder))
        .await
        .map_err(join_error)??;
    let doc = state.documents.get(session)?;
    let slot = lock(&state.documents.0);
    if !slot
        .as_ref()
        .is_some_and(|active| Arc::ptr_eq(active, &doc))
    {
        return Err(reject("La sesión ya se cerró."));
    }
    let change = Change::finish(doc, revision, folder)?;
    let spec = JobSpec {
        tool: "session_finalize".into(),
        inputs: vec![],
        options: serde_json::Value::Null,
        output: OutputTarget::NextToInput,
    };
    Ok(state.queue.submit_with(spec, Arc::new(change)).to_string())
}
