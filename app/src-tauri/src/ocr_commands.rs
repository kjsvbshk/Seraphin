//! Comandos de OCR: detección de páginas sin texto e idiomas disponibles.
//!
//! Adaptadores finos: la lógica vive en `sp-pdf` (detección) y `sp-ocr` (idiomas). No hay
//! comando para lanzar OCR: el reconocimiento va por `submit_job` y la cola de tareas.

use crate::commands::{
    AppState, is_canonical_local_disk_path, is_local_disk_path, validate_input_path,
};
use crate::pdf_actor::TextStatus;
use sp_convert::Format;
use sp_core::{CancelToken, ErrorCode, JobCtx, SpError, SpResult};
use sp_ocr::{Lang, LangStatus, Tesseract};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::State;

fn join_err(e: tauri::Error) -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, e.to_string())
}

/// Carpeta de los modelos que importa el usuario, dentro de los datos de la aplicación.
#[must_use]
pub fn user_tessdata_dir(app_data: &Path) -> PathBuf {
    app_data.join("tessdata")
}

/// Los 17 idiomas de OCR con el origen de su modelo.
#[must_use]
pub fn language_list(tess: &Tesseract) -> Vec<LangStatus> {
    tess.data().statuses()
}

/// Plazo total de una importación (copiar y probar el modelo).
const IMPORT_TIMEOUT: Duration = Duration::from_secs(90);

/// Canonicaliza y valida el archivo de modelo elegido: disco local, existe y es archivo.
/// El nombre exacto `<idioma>.traineddata` lo exige `sp-ocr`, con frase para el usuario.
pub fn validate_traineddata_path(p: &Path) -> SpResult<PathBuf> {
    let bad = |why: &str| SpError::with_detail(ErrorCode::Unsupported, why);
    if !is_local_disk_path(p) {
        return Err(bad("solo se admiten rutas absolutas de disco local"));
    }
    let canon = dunce::canonicalize(p).map_err(|e| bad(&format!("ruta: {e}")))?;
    if !is_canonical_local_disk_path(&canon) {
        return Err(bad("ruta de red no permitida"));
    }
    if !canon.is_file() {
        return Err(bad("no es un archivo"));
    }
    Ok(canon)
}

/// Importa un modelo y devuelve los idiomas actualizados. Bloqueante.
pub fn import_language(tess: &Tesseract, path: &Path) -> SpResult<Vec<LangStatus>> {
    let canon = validate_traineddata_path(path)?;
    let ctx = JobCtx::standalone(CancelToken::new(), IMPORT_TIMEOUT);
    tess.import_language(&canon, &ctx)?;
    Ok(language_list(tess))
}

/// Quita un modelo importado y devuelve los idiomas actualizados.
pub fn remove_language(tess: &Tesseract, code: &str) -> SpResult<Vec<LangStatus>> {
    let lang = Lang::from_code(code)
        .ok_or_else(|| SpError::with_detail(ErrorCode::Unsupported, "idioma de OCR desconocido"))?;
    tess.data().remove(lang)?;
    Ok(language_list(tess))
}

/// Páginas del PDF sin texto útil (candidatas a OCR). Falla con `Password` si está protegido
/// y no se da la contraseña, y con `Cancelled` si llega otra petición antes de terminar.
#[tauri::command]
pub async fn text_status(
    state: State<'_, AppState>,
    path: String,
    password: Option<String>,
) -> Result<TextStatus, SpError> {
    let snapshot = state.documents.resolve(&path)?;
    let canon = validate_input_path(
        snapshot.as_ref().map_or(Path::new(&path), |s| s.path()),
        &[Format::Pdf],
    )?;
    let pdf = state.pdf.clone();
    // El turno se reserva aquí, en orden de llegada: las detecciones anteriores se cortan.
    let ticket = pdf.begin_text_status();
    tauri::async_runtime::spawn_blocking(move || pdf.text_status_with(ticket, &canon, password))
        .await
        .map_err(join_err)?
}

/// Idiomas de OCR y de dónde sale el modelo de cada uno.
#[tauri::command]
pub async fn ocr_languages(state: State<'_, AppState>) -> Result<Vec<LangStatus>, SpError> {
    let tess = std::sync::Arc::clone(&state.tess);
    tauri::async_runtime::spawn_blocking(move || language_list(&tess))
        .await
        .map_err(join_err)
}

/// Importa el modelo de un idioma desde un `.traineddata` elegido por el usuario.
#[tauri::command]
pub async fn import_ocr_language(
    state: State<'_, AppState>,
    path: String,
) -> Result<Vec<LangStatus>, SpError> {
    let tess = std::sync::Arc::clone(&state.tess);
    tauri::async_runtime::spawn_blocking(move || import_language(&tess, Path::new(&path)))
        .await
        .map_err(join_err)?
}

/// Quita un idioma importado por el usuario (los incluidos no se pueden quitar).
#[tauri::command]
pub async fn remove_ocr_language(
    state: State<'_, AppState>,
    code: String,
) -> Result<Vec<LangStatus>, SpError> {
    let tess = std::sync::Arc::clone(&state.tess);
    tauri::async_runtime::spawn_blocking(move || remove_language(&tess, &code))
        .await
        .map_err(join_err)?
}
