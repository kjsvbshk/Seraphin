use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use image::{GrayImage, Luma};
use serde::Serialize;
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, process_alive, remove_dir_no_follow};

use crate::{BUNDLED, Lang, Tesseract};

/// Tamaño mínimo y máximo de un modelo importado.
const MIN_MODEL_BYTES: u64 = 100 * 1024;
const MAX_MODEL_BYTES: u64 = 100 * 1024 * 1024;
/// Plazo de la prueba de un modelo recién importado.
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// Archivos de `bundled` que acompañan a cualquier idioma: orientación y fuente de la capa de
/// texto de los PDF.
pub(crate) const SUPPORT_FILES: [&str; 2] = ["osd.traineddata", "pdf.ttf"];

/// De dónde sale el modelo de un idioma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LangSource {
    Bundled,
    User,
    Missing,
}

/// Estado de un idioma, para Ajustes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LangStatus {
    pub code: &'static str,
    pub name: &'static str,
    pub source: LangSource,
}

/// Las dos carpetas de modelos: la del paquete y la de los importados por el usuario.
#[derive(Debug, Clone)]
pub struct TessData {
    pub bundled: PathBuf,
    pub user: PathBuf,
}

pub(crate) fn model_file(lang: Lang) -> String {
    format!("{}.traineddata", lang.code())
}

impl TessData {
    /// Los 17 idiomas en el orden de [`Lang::ALL`].
    #[must_use]
    pub fn statuses(&self) -> Vec<LangStatus> {
        Lang::ALL
            .into_iter()
            .map(|lang| LangStatus {
                code: lang.code(),
                name: lang.name_es(),
                source: self.find(lang).0,
            })
            .collect()
    }

    /// El del paquete gana al del usuario.
    fn find(&self, lang: Lang) -> (LangSource, Option<PathBuf>) {
        let file = model_file(lang);
        [
            (LangSource::Bundled, &self.bundled),
            (LangSource::User, &self.user),
        ]
        .into_iter()
        .map(|(source, dir)| (source, dir.join(&file)))
        .find(|(_, path)| path.is_file())
        .map_or((LangSource::Missing, None), |(source, path)| {
            (source, Some(path))
        })
    }

    /// Copia en `into` (que debe existir) los modelos de `langs`, `osd.traineddata` y
    /// `pdf.ttf`, para usar Tesseract con `--tessdata-dir .`.
    ///
    /// # Errors
    /// `EngineUnavailable` si falta un idioma (con mensaje para el usuario) o un archivo del
    /// paquete; `Io` si no se puede copiar.
    pub fn stage(&self, langs: &[Lang], into: &Path) -> SpResult<()> {
        let models = langs
            .iter()
            .map(|&lang| {
                let source = self.find(lang).1.ok_or_else(|| {
                    SpError::with_user_detail(
                        ErrorCode::EngineUnavailable,
                        format!("Falta el idioma {}. Instálalo en Ajustes.", lang.name_es()),
                    )
                })?;
                Ok((source, model_file(lang)))
            })
            .collect::<SpResult<Vec<_>>>()?;
        for (source, name) in models {
            fs::copy(source, into.join(name))?;
        }
        for name in SUPPORT_FILES {
            let source = self.bundled.join(name);
            if !source.is_file() {
                return Err(SpError::with_detail(
                    ErrorCode::EngineUnavailable,
                    format!("falta {name} en el paquete"),
                ));
            }
            fs::copy(source, into.join(name))?;
        }
        Ok(())
    }
}

impl TessData {
    /// Quita el modelo que importó el usuario. Quitar uno que no está no es un error.
    ///
    /// # Errors
    /// `Unsupported` para los idiomas que viajan en el paquete; `Io` si no se puede borrar.
    pub fn remove(&self, lang: Lang) -> SpResult<()> {
        if BUNDLED.contains(&lang) {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                "Este idioma viene con la aplicación y no se puede quitar.",
            ));
        }
        match fs::remove_file(self.user.join(model_file(lang))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

/// Prefijo de las carpetas de trabajo de una importación: `.import-<idioma>-<pid>-<n>`.
const STAGING_PREFIX: &str = ".import-";

/// Carpeta única por llamada dentro de la del usuario; se borra al soltarse.
struct StagingDir(PathBuf);

impl StagingDir {
    fn create(user: &Path, lang: Lang) -> SpResult<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "{STAGING_PREFIX}{}-{}-{}",
            lang.code(),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = user.join(name);
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Restos de importaciones interrumpidas, de cualquier idioma, salvo las de un PID que
/// `in_use` dé por vivo. Solo con el cerrojo de importación.
fn remove_stale_staging(user: &Path, in_use: &dyn Fn(u32) -> bool) {
    let Ok(entries) = fs::read_dir(user) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(STAGING_PREFIX) {
            continue;
        }
        let pid = name.rsplit('-').nth(1).and_then(|p| p.parse().ok());
        if !pid.is_some_and(in_use) {
            remove_dir_no_follow(&entry.path());
        }
    }
}

fn user_error(why: &str) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

/// Idioma que corresponde a un nombre exactamente `<código>.traineddata`.
fn lang_of_file_name(file: &Path) -> SpResult<Lang> {
    file.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".traineddata"))
        .and_then(Lang::from_code)
        .ok_or_else(|| {
            user_error("El archivo debe llamarse como el idioma, por ejemplo deu.traineddata.")
        })
}

/// Ruta absoluta de disco local: nada de relativas ni de red (UNC), antes de tocar el disco.
/// Vale la forma verbatim de un disco que da `canonicalize` con rutas largas.
#[cfg(windows)]
fn is_local_disk_file(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let mut parts = path.components();
    matches!(
        (parts.next(), parts.next()),
        (Some(Component::Prefix(p)), Some(Component::RootDir)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    )
}

/// Unix: absoluta y fuera de `/net`/`/Network` por la forma (antes de tocar el disco) y, ya
/// resuelta, en un montaje local (macOS: `statfs` con `MNT_LOCAL`).
#[cfg(not(windows))]
fn is_local_disk_file(path: &Path) -> bool {
    sp_core::is_local_disk_path(path)
        && fs::canonicalize(path).is_ok_and(|c| sp_core::is_canonical_local_disk_path(&c))
}

impl Tesseract {
    /// Borra de la carpeta del usuario las carpetas de trabajo (`.import-*`) que dejó una
    /// importación interrumpida, de cualquier idioma, salvo las de un proceso vivo. Para el
    /// arranque: espera a que termine la importación en curso, si la hay.
    pub fn sweep_stale_imports(&self, is_alive: &dyn Fn(u32) -> bool) {
        let _guard = self
            .import_lock()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        remove_stale_staging(&self.data().user, is_alive);
    }

    /// Importa el modelo de un idioma desde un archivo `<código>.traineddata` que eligió el
    /// usuario. Solo se usa el idioma que sale del nombre; el archivo se copia a la carpeta del
    /// usuario con un nombre fijo, se prueba con Tesseract y solo entonces se renombra. El
    /// original no se toca y nunca se reemplaza un modelo del paquete.
    ///
    /// # Errors
    /// `Unsupported` (con frase para el usuario) si la ruta, el nombre, el tamaño o el modelo
    /// no valen; `Cancelled`, `Timeout`, `EngineUnavailable` o `Io`.
    pub fn import_language(&self, file: &Path, ctx: &JobCtx) -> SpResult<Lang> {
        if !is_local_disk_file(file) {
            return Err(user_error("Elige un archivo de un disco local."));
        }
        let lang = lang_of_file_name(file)?;
        if BUNDLED.contains(&lang) {
            return Err(user_error("Este idioma ya viene con la aplicación."));
        }
        let size_error = || user_error("El archivo no tiene el tamaño de un modelo de idioma.");
        let mut src = File::open(file).map_err(|_| user_error("No se pudo abrir el archivo."))?;
        let meta = src.metadata()?;
        if !meta.is_file() {
            return Err(user_error("Elige un archivo, no una carpeta."));
        }
        if !(MIN_MODEL_BYTES..=MAX_MODEL_BYTES).contains(&meta.len()) {
            return Err(size_error());
        }

        // Una importación a la vez: así la limpieza de restos no pisa a otra en curso.
        let _guard = self
            .import_lock()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let user = &self.data().user;
        fs::create_dir_all(user)?;
        // Con el cerrojo tomado, las de este proceso también son restos.
        let own = std::process::id();
        remove_stale_staging(user, &|pid| pid != own && process_alive(pid));
        let final_path = user.join(model_file(lang));
        // Carpeta propia de esta llamada: el archivo que se prueba es el que se publica.
        let staging = StagingDir::create(user, lang)?;
        let staged = staging.0.join(model_file(lang));
        let copied = {
            let mut dst = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&staged)?;
            // Tope aunque el archivo crezca mientras se lee.
            let n = std::io::copy(&mut (&mut src).take(MAX_MODEL_BYTES + 1), &mut dst)?;
            dst.flush()?;
            n
        };
        drop(src);
        if !(MIN_MODEL_BYTES..=MAX_MODEL_BYTES).contains(&copied) {
            return Err(size_error());
        }
        ctx.check()?;
        self.probe_model(lang, &staging.0, ctx)?;
        fs::rename(&staged, &final_path)?;
        Ok(lang)
    }

    /// Reconoce una imagen pequeña con el modelo en una carpeta temporal; un modelo que
    /// Tesseract no carga termina con un código distinto de cero.
    /// `dir` contiene el modelo `<código>.traineddata` tal como se va a publicar.
    fn probe_model(&self, lang: Lang, dir: &Path, ctx: &JobCtx) -> SpResult<()> {
        let mut img = GrayImage::from_pixel(240, 80, Luma([255]));
        for (x, y) in (30..210).flat_map(|x| (30..50).map(move |y| (x, y))) {
            img.put_pixel(x, y, Luma([0]));
        }
        img.save(dir.join("probe.png"))
            .map_err(|e| SpError::with_detail(ErrorCode::Io, format!("probe.png: {e}")))?;
        let out = self.run(
            dir,
            &[
                "probe.png",
                "stdout",
                "--tessdata-dir",
                ".",
                "-l",
                lang.code(),
                "--oem",
                "1",
                "--psm",
                "3",
                "--dpi",
                "300",
            ],
            ctx,
            PROBE_TIMEOUT,
        )?;
        if out.code == 0 {
            Ok(())
        } else {
            Err(user_error("El archivo no es un modelo de idioma válido."))
        }
    }
}
