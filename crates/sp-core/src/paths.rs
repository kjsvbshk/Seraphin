use crate::error::{SpError, SpResult};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Dónde se escribe el resultado. En JSON: `"next_to_input"` o `{ "folder": "<ruta>" }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputTarget {
    NextToInput,
    Folder(PathBuf),
}

/// Carpeta, nombre base y generador de candidatos `<stem><suffix>[ (n)].<ext>`.
pub(crate) fn candidates<'a>(
    input: &Path,
    suffix: &'a str,
    ext: &'a str,
    target: &OutputTarget,
) -> impl Iterator<Item = PathBuf> + 'a {
    let dir = match target {
        OutputTarget::Folder(d) => d.clone(),
        OutputTarget::NextToInput => input.parent().map(Path::to_path_buf).unwrap_or_default(),
    };
    let stem = input.file_stem().map(OsString::from).unwrap_or_default();
    std::iter::once(None)
        .chain((2u64..).map(Some))
        .map(move |n| {
            let mut name = stem.clone();
            name.push(suffix);
            if let Some(n) = n {
                name.push(format!(" ({n})"));
            }
            name.push(".");
            name.push(ext);
            dir.join(name)
        })
}

/// Ruta de salida `<stem><suffix>.<ext>` que no existe todavía; si existe, añade ` (2)`, ` (3)`…
/// No crea el archivo, así que es solo una sugerencia: entre esta comprobación y la escritura otro
/// proceso puede ocupar el nombre. Para escribir usa [`create_output`].
pub fn output_path(input: &Path, suffix: &str, ext: &str, target: &OutputTarget) -> PathBuf {
    candidates(input, suffix, ext, target)
        .find(|c| !c.exists())
        .unwrap_or_default()
}

/// Crea de forma atómica el archivo de salida `<stem><suffix>.<ext>` (o ` (2)`, ` (3)`… si el
/// nombre ya está ocupado) y devuelve su ruta y el manejador abierto para escribir.
///
/// Usa `create_new`: nunca abre ni trunca un archivo existente y dos llamadas simultáneas jamás
/// obtienen el mismo nombre. Escribe SIEMPRE en el manejador devuelto y, si la escritura falla,
/// borra solo ese archivo (el que creaste tú); nunca reabras la ruta para escribir.
pub fn create_output(
    input: &Path,
    suffix: &str,
    ext: &str,
    target: &OutputTarget,
) -> SpResult<(PathBuf, File)> {
    for path in candidates(input, suffix, ext, target) {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            // Ocupado (por un archivo o una carpeta): siguiente nombre.
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            // En Windows, un nombre ocupado por una carpeta puede dar acceso denegado.
            Err(e) if e.kind() == ErrorKind::PermissionDenied && path.is_dir() => {}
            Err(e) => return Err(SpError::from(e)),
        }
    }
    // La secuencia de candidatos es infinita: solo se llega aquí si se agotan los números.
    Err(SpError::with_detail(
        crate::error::ErrorCode::Io,
        "sin nombre de salida libre",
    ))
}

/// Crea de forma atómica la carpeta `<stem><suffix>` (o ` (2)`, ` (3)`… si el nombre ya está
/// ocupado) junto a `input` o en la carpeta de destino, y devuelve su ruta. Nunca reutiliza una
/// carpeta o archivo existente.
pub fn create_output_dir(input: &Path, suffix: &str, target: &OutputTarget) -> SpResult<PathBuf> {
    let parent = match target {
        OutputTarget::Folder(d) => d.clone(),
        OutputTarget::NextToInput => input.parent().map(Path::to_path_buf).unwrap_or_default(),
    };
    let stem = input.file_stem().map(OsString::from).unwrap_or_default();
    for n in std::iter::once(None).chain((2u64..).map(Some)) {
        let mut name = stem.clone();
        name.push(suffix);
        if let Some(n) = n {
            name.push(format!(" ({n})"));
        }
        let path = parent.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) if e.kind() == ErrorKind::PermissionDenied && path.exists() => {}
            Err(e) => return Err(SpError::from(e)),
        }
    }
    Err(SpError::with_detail(
        crate::error::ErrorCode::Io,
        "sin nombre de carpeta libre",
    ))
}
