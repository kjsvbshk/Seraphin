//! Archivos contenedores: ZIP (un PDF por archivo compatible) y vista previa de Pages.
//!
//! No son motores: el runner los resuelve eligiendo, para cada archivo interior, el motor que
//! corresponda a través del registro (así hereda cancelación, tiempo límite y deshacer).

use crate::extract::extract_zip;
use crate::runner::{Done, Job, Plan};
use crate::{ConvertRunner, Format};
use sp_core::{
    ErrorCode, JobCtx, OutputTarget, SpError, SpResult, TempWorkspace, create_output_dir,
};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Cuántos nombres de archivos omitidos se muestran en el aviso.
const MAX_LISTED: usize = 5;

/// Cada cuántos archivos se consulta la cancelación al clasificar.
const CHECK_EVERY: usize = 256;

/// Tope de una vista previa de Pages (un PDF/JPG incrustado nunca debería acercarse).
const MAX_PREVIEW: u64 = 200 * 1024 * 1024;

/// Saca de un `.pages` su vista previa a `work` y devuelve la ruta: `QuickLook/Preview.pdf` si
/// existe; si no, `preview.jpg` (que el runner convierte con el motor de imágenes). El archivo
/// resultante se llama como el `.pages` (`<nombre>.pdf` / `<nombre>.jpg`) para que la salida
/// conserve el nombre original.
pub fn pages_preview(pages: &Path, work: &Path) -> SpResult<PathBuf> {
    let unsupported = |d: &str| SpError::with_user_detail(ErrorCode::Unsupported, d);
    let mut zip = zip::ZipArchive::new(File::open(pages)?)
        .map_err(|_| unsupported("Pages dañado: no es un ZIP válido"))?;
    let find = |zip: &mut zip::ZipArchive<File>, wanted: &str| -> Option<usize> {
        (0..zip.len()).find(|&i| {
            zip.by_index_raw(i).is_ok_and(|e| {
                let name = e.name().map_or_else(
                    |_| String::from_utf8_lossy(e.name_raw()).into_owned(),
                    |n| n.into_owned(),
                );
                let name = name.replace('\\', "/");
                !e.is_dir() && name.eq_ignore_ascii_case(wanted)
            })
        })
    };
    let stem = pages.file_stem().unwrap_or_default();
    let (index, ext) = if let Some(i) = find(&mut zip, "QuickLook/Preview.pdf") {
        (i, "pdf")
    } else if let Some(i) = find(&mut zip, "preview.jpg") {
        (i, "jpg")
    } else {
        return Err(unsupported("El archivo Pages no incluye vista previa"));
    };
    let mut name = stem.to_os_string();
    name.push(".");
    name.push(ext);
    let dest = work.join(name);
    let mut entry = zip
        .by_index(index)
        .map_err(|_| unsupported("Pages dañado: vista previa ilegible"))?;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&dest)?;
    let copied = std::io::copy(&mut (&mut entry).take(MAX_PREVIEW + 1), &mut out)?;
    if copied > MAX_PREVIEW {
        drop(out);
        let _ = std::fs::remove_file(&dest);
        return Err(SpError::with_user_detail(
            ErrorCode::TooLarge,
            "Vista previa de Pages demasiado grande",
        ));
    }
    Ok(dest)
}

/// Aviso con una lista de nombres (máximo `MAX_LISTED`); `many` lleva `{n}` por el recuento.
fn list_notice(names: &[String], one: &str, many: &str) -> String {
    let n = names.len();
    let mut listed = names
        .iter()
        .take(MAX_LISTED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if n > MAX_LISTED {
        listed.push('…');
    }
    let head = if n == 1 {
        one.to_owned()
    } else {
        many.replace("{n}", &n.to_string())
    };
    format!("{head}: {listed}")
}

impl ConvertRunner {
    /// ZIP → un PDF por archivo compatible en `<zip>-convertido/`. Las entradas peligrosas, los
    /// ZIP anidados y los formatos sin motor se omiten (con aviso); un archivo compatible que
    /// falla al convertir (error, motor no disponible…) también se omite con su propio aviso. La
    /// tarea falla solo si no se produce ningún PDF (con el primer error) o si se cancela: el
    /// runner deshace entonces todo lo creado.
    ///
    /// `ctx` no lleva plazo: cada entrada se convierte con su propio límite `per_entry` (el de
    /// la tarea), y una entrada que lo agota se omite con aviso como cualquier otro fallo.
    pub(crate) fn convert_zip(
        &self,
        plan: &Plan<'_>,
        zip: &Path,
        ctx: &JobCtx,
        per_entry: Option<Duration>,
        done: &mut Done,
    ) -> SpResult<()> {
        let ws = TempWorkspace::new("sp-zip")?;
        ctx.progress(0.02, "leyendo el ZIP");
        let root = ws.path().join("zip");
        let extracted = extract_zip(zip, &root, "ZIP", true, Some(ctx))?;
        let mut skipped = extracted.skipped;
        let mut todo: Vec<(PathBuf, Format, String)> = Vec::new();
        for (i, file) in extracted.files.into_iter().enumerate() {
            if i % CHECK_EVERY == 0 {
                ctx.check()?;
            }
            let shown = file
                .strip_prefix(&root)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            match Format::from_path(&file) {
                // Sin recursión: un ZIP dentro de un ZIP no se abre. Un PDF ya es el resultado.
                Some(f) if f != Format::Zip && f != Format::Pdf => {
                    match self.registry.select(f, plan.to, plan.mode) {
                        Err(e) if e.code == ErrorCode::Unsupported => skipped.push(shown),
                        // Motor no disponible u otro error: se reproduce al convertir y se
                        // trata como un archivo que no se pudo convertir.
                        _ => todo.push((file, f, shown)),
                    }
                }
                _ => skipped.push(shown),
            }
        }
        if todo.is_empty() {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                "El ZIP no contiene archivos compatibles",
            ));
        }
        todo.sort_by(|a, b| a.0.cmp(&b.0));

        let dir = create_output_dir(zip, "-convertido", &plan.spec.output)?;
        done.dirs.push(dir.clone());
        let target = OutputTarget::Folder(dir);
        let total = todo.len() as f32;
        let before = done.outputs.len();
        let mut failed: Vec<String> = Vec::new();
        let mut first_error: Option<SpError> = None;
        for (i, (file, from, shown)) in todo.iter().enumerate() {
            ctx.check()?;
            ctx.progress(
                0.05 + 0.95 * (i as f32 / total),
                &format!("convirtiendo {} de {}", i + 1, todo.len()),
            );
            let job = Job {
                input: file,
                from: *from,
                to: plan.to,
                mode: plan.mode,
                options: &plan.spec.options,
                output: &target,
            };
            match self.convert_file(&job, &ctx.child_with_deadline(per_entry), done) {
                Ok(()) => {}
                Err(e) if e.code == ErrorCode::Cancelled || ctx.cancel.is_cancelled() => {
                    return Err(SpError::new(ErrorCode::Cancelled));
                }
                Err(e) => {
                    failed.push(shown.clone());
                    first_error.get_or_insert(e);
                }
            }
        }
        if done.outputs.len() == before {
            // Ningún PDF: la tarea falla con el primer error y el runner quita la carpeta.
            return Err(first_error.unwrap_or_else(|| SpError::new(ErrorCode::EngineFailed)));
        }
        if !skipped.is_empty() {
            done.notice(list_notice(
                &skipped,
                "Se omitió 1 archivo no compatible",
                "Se omitieron {n} archivos no compatibles",
            ));
        }
        if !failed.is_empty() {
            done.notice(list_notice(
                &failed,
                "No se pudo convertir 1 archivo",
                "No se pudieron convertir {n} archivos",
            ));
        }
        Ok(())
    }
}
