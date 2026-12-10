//! Extracción segura de archivos ZIP (EPUB y ZIP del usuario): rutas confinadas a la raíz y
//! límites de tamaño/entradas contra «bombas» de descompresión.

use sp_core::{ErrorCode, JobCtx, SpError, SpResult};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Máximo de entradas del archivo.
pub(crate) const MAX_ENTRIES: usize = 20_000;
/// Máximo de bytes descomprimidos en total (500 MB).
pub(crate) const MAX_UNCOMPRESSED: u64 = 500 * 1024 * 1024;

/// Resultado de extraer: archivos escritos y nombres de entradas omitidas (modo tolerante).
#[derive(Debug, Default)]
pub(crate) struct Extracted {
    pub files: Vec<PathBuf>,
    pub skipped: Vec<String>,
}

/// Une `dir` y `rel` (separador `/`) normalizando `.` y `..`; `None` si sale de la raíz o la
/// ruta es absoluta o contiene componentes raros.
pub(crate) fn resolve(dir: &[String], rel: &str) -> Option<Vec<String>> {
    let rel = rel.replace('\\', "/");
    if rel.starts_with('/') {
        return None;
    }
    let mut parts: Vec<String> = dir.to_vec();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => {
                let p = Path::new(s);
                if !p.components().all(|c| matches!(c, Component::Normal(_))) {
                    return None;
                }
                parts.push(s.to_owned());
            }
        }
    }
    (!parts.is_empty()).then_some(parts)
}

/// Nombres de dispositivo de Windows (`CON`, `NUL.txt`, `COM1`…): abrirlos escribiría en el
/// dispositivo, no en un archivo.
fn is_reserved(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
}

/// Ruta relativa segura de una entrada, o `None` si debe rechazarse (absoluta, `..` que sale de la
/// raíz, letra de unidad o flujo NTFS, NUL, nombre de dispositivo, punto o espacio final).
pub(crate) fn safe_entry_path(name: &str) -> Option<Vec<String>> {
    let name = name.replace('\\', "/");
    if name.contains(':') || name.contains('\0') {
        return None;
    }
    let rel = resolve(&[], name.trim_end_matches('/'))?;
    rel.iter()
        .all(|c| !is_reserved(c) && !c.ends_with('.') && !c.ends_with(' '))
        .then_some(rel)
}

fn damaged(label: &str) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, format!("{label} dañado"))
}

fn err(label: &str, what: &str) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, format!("{label} dañado: {what}"))
}

fn too_large(label: &str) -> SpError {
    SpError::with_user_detail(ErrorCode::TooLarge, format!("{label} demasiado grande"))
}

/// Extrae `archive` en `root`. Con `lenient == false` cualquier ruta peligrosa, duplicada o
/// ilegible aborta con error; con `true` esa entrada se omite y se anota en `skipped`. Los
/// límites (entradas y bytes totales, declarados y realmente escritos) abortan siempre.
pub(crate) fn extract_zip(
    archive: &Path,
    root: &Path,
    label: &str,
    lenient: bool,
    ctx: Option<&JobCtx>,
) -> SpResult<Extracted> {
    let file = File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| damaged(label))?;
    if zip.len() > MAX_ENTRIES {
        return Err(SpError::with_detail(
            ErrorCode::Unsupported,
            format!("{label} demasiado grande: demasiadas entradas"),
        ));
    }
    let mut declared = 0u64;
    for i in 0..zip.len() {
        let e = zip.by_index_raw(i).map_err(|_| damaged(label))?;
        declared = declared.saturating_add(e.size());
    }
    if declared > MAX_UNCOMPRESSED {
        return Err(too_large(label));
    }
    std::fs::create_dir_all(root)?;
    let mut out = Extracted::default();
    let mut written = 0u64;
    for i in 0..zip.len() {
        if let Some(ctx) = ctx {
            ctx.check()?;
        }
        let (raw_name, is_dir) = {
            let e = zip.by_index_raw(i).map_err(|_| damaged(label))?;
            (
                e.name().map_or_else(
                    |_| String::from_utf8_lossy(e.name_raw()).into_owned(),
                    |n| n.into_owned(),
                ),
                e.is_dir(),
            )
        };
        let Some(rel) = safe_entry_path(&raw_name) else {
            if lenient {
                out.skipped.push(raw_name);
                continue;
            }
            return Err(err(label, "ruta no válida"));
        };
        let dest = root.join(rel.join("/"));
        debug_assert!(dest.starts_with(root));
        if is_dir {
            match std::fs::create_dir_all(&dest) {
                Ok(()) => {}
                Err(_) if lenient => out.skipped.push(raw_name),
                Err(e) => return Err(e.into()),
            }
            continue;
        }
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            Err(_) if lenient => {
                out.skipped.push(raw_name);
                continue;
            }
            Err(_) => return Err(damaged(label)),
        };
        if let Some(parent) = dest.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            if lenient {
                out.skipped.push(raw_name);
                continue;
            }
            return Err(e.into());
        }
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
        {
            Ok(f) => f,
            Err(_) if lenient => {
                out.skipped.push(raw_name);
                continue;
            }
            Err(_) => return Err(err(label, "entradas duplicadas")),
        };
        let budget = MAX_UNCOMPRESSED - written;
        let copied = match std::io::copy(&mut (&mut entry).take(budget + 1), &mut file) {
            Ok(n) => n,
            Err(_) if lenient => {
                // Datos ilegibles (CRC, cifrado…): se descarta el archivo a medias.
                drop(file);
                let _ = std::fs::remove_file(&dest);
                out.skipped.push(raw_name);
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        written += copied;
        if copied > budget {
            return Err(too_large(label));
        }
        out.files.push(dest);
    }
    Ok(out)
}
