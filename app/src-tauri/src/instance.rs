//! Instancia única y «Abrir con»: los PDF pasados por línea de comandos (arranque en frío o
//! segunda instancia) llegan a la ventana principal como el evento `app://open-files`.
//!
//! Carrera del arranque en frío: el frontend aún no escucha cuando Rust recibe los argumentos.
//! Por eso los archivos se guardan en `PendingFiles` hasta que el frontend, ya suscrito al
//! evento, llama a `take_pending_files`; desde ese momento los siguientes se emiten directamente.

use crate::commands::{is_local_disk_path, validate_input_path};
use serde::Serialize;
use sp_convert::Format;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Emitter, Manager};

/// Evento hacia el frontend: `string[]` con rutas canónicas de PDF ya validadas.
pub const OPEN_FILES_EVENT: &str = "app://open-files";

/// Aviso para el usuario cuando se rechaza un archivo de red (UNC) recibido por línea de comandos.
pub const NETWORK_NOTICE: &str = "No se pueden abrir archivos de red.";

/// Evento hacia el frontend: `string` con un aviso en español para mostrar al usuario.
pub const NOTICE_EVENT: &str = "app://open-notice";

/// Resultado de leer los argumentos de una instancia.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ArgFiles {
    /// Archivos locales existentes, en el orden recibido.
    pub files: Vec<PathBuf>,
    /// Cuántos argumentos eran rutas de red (UNC) y se rechazaron sin tocar el disco.
    pub network_rejected: usize,
}

/// Rutas de red: prefijo UNC, UNC verbatim o de dispositivo (formas `//servidor/recurso`).
fn is_network_path(p: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(
        p.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(
                prefix.kind(),
                Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(_)
            )
    )
}

/// Analiza `args` (el primer elemento es el ejecutable y se salta): ignora los que empiezan por
/// `-` (opciones) y resuelve las relativas contra `cwd`. La FORMA de la ruta se valida antes de
/// cualquier acceso al disco: `is_file()` sobre un recurso de red sería una petición SMB (y
/// filtraría credenciales NTLM), así que solo se consultan rutas absolutas de disco local.
pub fn scan_args(args: &[String], cwd: &Path) -> ArgFiles {
    let mut out = ArgFiles::default();
    for arg in args
        .iter()
        .skip(1)
        .filter(|a| !a.is_empty() && !a.starts_with('-'))
    {
        let p = cwd.join(arg);
        if !is_local_disk_path(&p) {
            if is_network_path(&p) {
                out.network_rejected += 1;
            }
            tracing::warn!("argumento descartado: no es una ruta de disco local");
            continue;
        }
        if p.is_file() {
            out.files.push(p);
        }
    }
    out
}

/// Archivos locales existentes de `args` (ver [`scan_args`]).
pub fn files_from_args(args: &[String], cwd: &Path) -> Vec<PathBuf> {
    scan_args(args, cwd).files
}

/// Solo PDF locales válidos, como rutas canónicas en texto.
pub fn pdfs_to_open(files: Vec<PathBuf>) -> Vec<String> {
    files
        .iter()
        .filter_map(|p| match validate_input_path(p, &[Format::Pdf]) {
            Ok(canon) => Some(canon.to_string_lossy().into_owned()),
            Err(_) => {
                tracing::warn!("archivo de la línea de comandos descartado: no es un PDF local");
                None
            }
        })
        .collect()
}

#[derive(Debug, Default)]
struct Inner {
    ready: bool,
    files: Vec<String>,
    notices: Vec<String>,
}

/// Cola de archivos a abrir hasta que el frontend esté listo.
#[derive(Debug, Default)]
pub struct PendingFiles(Mutex<Inner>);

impl PendingFiles {
    /// Entrega `files`: si el frontend ya está listo llama a `emit`; si no, los encola.
    /// Todo ocurre bajo el mismo candado que `take`, así que ningún archivo se pierde ni se
    /// entrega fuera de orden.
    pub fn deliver(&self, files: Vec<String>, emit: impl FnOnce(Vec<String>)) {
        if files.is_empty() {
            return;
        }
        let mut g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if g.ready {
            emit(files);
        } else {
            g.files.extend(files);
        }
    }

    /// Como [`deliver`](Self::deliver) para un aviso al usuario.
    pub fn deliver_notice(&self, notice: &str, emit: impl FnOnce(&str)) {
        let mut g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if g.ready {
            emit(notice);
        } else if !g.notices.iter().any(|n| n == notice) {
            g.notices.push(notice.to_owned());
        }
    }

    /// El frontend ya escucha: devuelve lo acumulado y pasa a modo directo.
    pub fn take(&self) -> Vec<String> {
        self.take_all().files
    }

    /// Como [`take`](Self::take), con los avisos acumulados.
    pub fn take_all(&self) -> PendingOpen {
        let mut g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        g.ready = true;
        PendingOpen {
            files: std::mem::take(&mut g.files),
            notices: std::mem::take(&mut g.notices),
        }
    }
}

/// Lo que el frontend recoge al arrancar: archivos por abrir y avisos para el usuario.
#[derive(Debug, Default, Serialize)]
pub struct PendingOpen {
    pub files: Vec<String>,
    pub notices: Vec<String>,
}

/// Procesa los argumentos de una instancia (propia en frío o segunda instancia).
pub fn handle_args(app: &AppHandle, args: &[String], cwd: &Path) {
    let scanned = scan_args(args, cwd);
    let files = pdfs_to_open(scanned.files);
    let Some(pending) = app.try_state::<PendingFiles>() else {
        return;
    };
    if scanned.network_rejected > 0 {
        pending.deliver_notice(NETWORK_NOTICE, |notice| {
            if let Err(e) = app.emit_to("main", NOTICE_EVENT, notice) {
                tracing::warn!(error = %e, "no se pudo emitir app://open-notice");
            }
        });
    }
    pending.deliver(files, |files| {
        if let Err(e) = app.emit_to("main", OPEN_FILES_EVENT, files) {
            tracing::warn!(error = %e, "no se pudo emitir app://open-files");
        }
    });
}

/// Trae la ventana principal al frente (restaura si está minimizada).
pub fn focus_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// El frontend ya escucha `app://open-files`: entrega los archivos del arranque en frío.
#[tauri::command]
pub fn take_pending_files(state: tauri::State<'_, PendingFiles>) -> PendingOpen {
    state.take_all()
}
