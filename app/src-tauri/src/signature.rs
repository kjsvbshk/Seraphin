//! La firma dibujada o escrita en la interfaz: llega como PNG en base64, se valida entera aquí y
//! se escribe en una carpeta temporal propia (`sp-docops-sig-*`), nunca en una ruta que elija
//! quien llama. La tarea `docops` la recibe como una imagen más.
//!
//! Las carpetas viven mientras la app está abierta (una tarea en cola o un reintento las
//! necesitan), con un máximo de [`MAX_KEPT`]; la misma firma reutiliza su copia; al salir se borran y, si la app se cayó, las barre el arranque siguiente. Los
//! datos de la firma no salen en ningún error ni log.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use sp_convert::Format;
use sp_core::{ErrorCode, SpError, SpResult, TempWorkspace};
use sp_docops::inkphoto::{CleanOptions, InkTone, clean_signature};
use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::State;

/// Prefijo de las carpetas temporales de firmas.
pub const PREFIX: &str = "sp-docops-sig";
/// Peso máximo del PNG.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Largo máximo del base64, comprobado antes de decodificar.
pub const MAX_BASE64: usize = MAX_BYTES.div_ceil(3) * 4;
/// Ancho y alto máximos, en píxeles.
pub const MAX_SIDE: u32 = 4000;
/// Firmas distintas que se conservan a la vez (una tarea puede llevar 50); al pasar, se borra la
/// usada hace más tiempo.
pub const MAX_KEPT: usize = 64;
/// Nombre del archivo dentro de su carpeta.
const FILE: &str = "firma.png";
/// Memoria máxima del decodificador.
const MAX_ALLOC: u64 = 256 * 1024 * 1024;
/// Tareas terminadas que se recuerdan por si acaban antes de apuntar sus firmas.
const ENDED_KEPT: usize = 64;

fn too_large() -> SpError {
    SpError::with_user_detail(
        ErrorCode::TooLarge,
        "La firma es demasiado grande: el máximo son 4 MB y 4000 × 4000 píxeles.",
    )
}

// Sin el error original: el de base64 y el del decodificador pueden citar bytes de la firma.
fn invalid() -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, "La firma no es un PNG válido.")
}

/// El PNG que llega, ya comprobado: tamaño, dimensiones y que se decodifica entero.
fn decode(png_base64: &str) -> SpResult<Vec<u8>> {
    if png_base64.len() > MAX_BASE64 {
        return Err(too_large());
    }
    let bytes = STANDARD.decode(png_base64).map_err(|_| invalid())?;
    if bytes.len() > MAX_BYTES {
        return Err(too_large());
    }
    // Formato fijado: otra cosa con otra cabecera no pasa.
    let mut decoder = ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png)
        .into_decoder()
        .map_err(|_| invalid())?;
    let (width, height) = decoder.dimensions();
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(too_large());
    }
    if width == 0 || height == 0 {
        return Err(invalid());
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    decoder.set_limits(limits).map_err(|_| invalid())?;
    DynamicImage::from_decoder(decoder).map_err(|_| invalid())?;
    Ok(bytes)
}

/// Las firmas escritas en esta sesión.
pub struct SignatureStore {
    base: PathBuf,
    kept: Mutex<VecDeque<TempWorkspace>>,
    holds: Mutex<Holds>,
}

/// Lo que usan las tareas vivas: sus firmas no se borran aunque pasen del tope.
#[derive(Default)]
struct Holds {
    /// Las entradas de cada tarea (por su id), canónicas.
    jobs: HashMap<String, Vec<PathBuf>>,
    /// Tareas que terminaron sin estar apuntadas: la cola puede acabar una antes de que
    /// `submit_job` la apunte.
    ended: VecDeque<String>,
}

fn canonical(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl SignatureStore {
    /// `base` es la carpeta temporal donde crear las de las firmas.
    pub fn new(base: PathBuf) -> Self {
        Self {
            base,
            kept: Mutex::default(),
            holds: Mutex::default(),
        }
    }

    /// Valida el PNG y lo escribe en una carpeta nueva (o devuelve la copia que ya tiene de él);
    /// devuelve la ruta del archivo.
    ///
    /// # Errors
    /// `TooLarge` o `Unsupported` si no vale (no se crea nada); `Io` si no se puede escribir.
    pub fn save(&self, png_base64: &str) -> SpResult<PathBuf> {
        let bytes = decode(png_base64)?;
        // Con el candado puesto: dos pulsaciones a la vez no dejan dos copias.
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let same = |workspace: &TempWorkspace| {
            let path = workspace.path().join(FILE);
            std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64)
                && std::fs::read(&path).is_ok_and(|kept| kept == bytes)
        };
        if let Some(at) = kept.iter().position(same)
            && let Some(workspace) = kept.remove(at)
        {
            let path = workspace.path().join(FILE);
            kept.push_back(workspace);
            return Ok(path);
        }
        let workspace = TempWorkspace::new_in(&self.base, PREFIX)?;
        let path = workspace.path().join(FILE);
        std::fs::write(&path, &bytes)?;
        kept.push_back(workspace);
        let mut dropped = Vec::new();
        if kept.len() > MAX_KEPT {
            // La usada hace más tiempo que no lleve ninguna tarea viva; si todas las llevan, se
            // pasa del tope hasta que alguna termine.
            let held: Vec<PathBuf> = self
                .holds
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .jobs
                .values()
                .flatten()
                .cloned()
                .collect();
            while kept.len() > MAX_KEPT {
                let free = kept
                    .iter()
                    .position(|w| !held.contains(&canonical(&w.path().join(FILE))));
                match free.and_then(|at| kept.remove(at)) {
                    Some(workspace) => dropped.push(workspace),
                    None => break,
                }
            }
        }
        // Fuera del candado: borrar puede tardar.
        drop(kept);
        drop(dropped);
        Ok(path)
    }

    /// La tarea `job` lleva `inputs`: mientras viva, sus firmas no se borran.
    pub fn hold(&self, job: &str, inputs: &[PathBuf]) {
        let inputs: Vec<PathBuf> = inputs.iter().map(|p| canonical(p)).collect();
        let mut holds = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = holds.ended.iter().position(|j| j == job) {
            // Ya terminó.
            holds.ended.remove(at);
            return;
        }
        holds.jobs.insert(job.to_owned(), inputs);
    }

    /// La tarea `job` terminó (bien, con error o cancelada).
    pub fn release(&self, job: &str) {
        let mut holds = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        if holds.jobs.remove(job).is_none() {
            holds.ended.push_back(job.to_owned());
            if holds.ended.len() > ENDED_KEPT {
                holds.ended.pop_front();
            }
        }
    }

    /// Borra todas las carpetas (al salir de la app).
    pub fn clear(&self) {
        let all = std::mem::take(&mut *self.kept.lock().unwrap_or_else(PoisonError::into_inner));
        drop(all);
    }
}

/// Lado mayor con el que se limpia la foto de una firma.
const PHOTO_SIDE: u32 = 1600;

/// La firma sacada de una foto: un PNG transparente (`data:` URL) y sus medidas.
#[derive(Clone, serde::Serialize)]
pub struct CleanedPhoto {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
}

/// Deja solo el trazo de la foto de una firma (PNG o JPEG del disco). La foto no se modifica; ni
/// ella ni su ruta salen en los errores.
pub fn clean_photo(path: &Path, sensitivity: u8, ink: &str) -> SpResult<CleanedPhoto> {
    let ink = match ink {
        "original" => InkTone::Original,
        "black" => InkTone::Black,
        "blue" => InkTone::Blue,
        _ => {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                "La tinta elegida no es válida.",
            ));
        }
    };
    // Sin el error original: puede citar la ruta o bytes de la foto.
    let photo =
        crate::thumbnail::load_reduced(path, &[Format::Png, Format::Jpg], PHOTO_SIDE, false)
            .map_err(|e| {
                SpError::with_user_detail(
                    e.code,
                    "No se pudo leer la foto: elige un PNG o un JPEG de este equipo.",
                )
            })?
            .to_rgba8();
    let options = CleanOptions {
        sensitivity: sensitivity.min(100),
        ink,
    };
    let cleaned = clean_signature(&photo, options)?;
    drop(photo);
    let (width, height) = cleaned.dimensions();
    let data_url = crate::thumbnail::png_data_url(&DynamicImage::ImageRgba8(cleaned))?;
    Ok(CleanedPhoto {
        data_url,
        width,
        height,
    })
}

/// Limpia el fondo de la foto de una firma; se trabaja fuera del hilo de la interfaz.
#[tauri::command]
pub async fn clean_signature_photo(
    path: String,
    sensitivity: u8,
    ink: String,
) -> Result<CleanedPhoto, SpError> {
    tauri::async_runtime::spawn_blocking(move || clean_photo(Path::new(&path), sensitivity, &ink))
        .await
        .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))?
}

/// Guarda la firma generada en la interfaz y devuelve la ruta temporal para la tarea.
#[tauri::command]
pub async fn save_signature_image(
    store: State<'_, Arc<SignatureStore>>,
    png_base64: String,
) -> Result<String, SpError> {
    let store = Arc::clone(&store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .save(&png_base64)
            .map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))?
}
