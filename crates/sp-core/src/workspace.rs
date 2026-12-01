use crate::error::SpResult;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Carpeta temporal única que se borra al soltarse.
#[derive(Debug)]
pub struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    /// Crea la carpeta en el directorio temporal del sistema.
    pub fn new(prefix: &str) -> SpResult<Self> {
        Self::new_in(&std::env::temp_dir(), prefix)
    }

    /// Como [`new`](Self::new) pero dentro de `base` (que debe existir); útil para que las
    /// pruebas puedan comprobar que no queda nada tras una cancelación.
    pub fn new_in(base: &Path, prefix: &str) -> SpResult<Self> {
        // Solo [A-Za-z0-9_-]: evita separadores de ruta y `..` en el nombre de la carpeta.
        let prefix: String = prefix
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
            .collect();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("{prefix}-{}-{nanos:x}-{n}", std::process::id());
        let path = base.join(name);
        // `create_dir` (no `_all` en el último tramo) falla si ya existe: nunca reutiliza.
        std::fs::create_dir(&path)?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        // En Windows un proceso recién muerto (o un antivirus) puede retener archivos unos
        // instantes: se reintenta antes de rendirse. En Unix borrar no depende de quién tenga
        // abiertos los archivos: un intento basta.
        const ATTEMPTS: u32 = if cfg!(windows) { 20 } else { 1 };
        for attempt in 0..ATTEMPTS {
            if std::fs::remove_dir_all(&self.path).is_ok() || !self.path.exists() {
                return;
            }
            if attempt + 1 < ATTEMPTS {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

/// Borra de `root` las carpetas que [`TempWorkspace`] dejó con alguno de `prefixes` en procesos
/// que ya no viven (la aplicación se cerró o se cayó a mitad de una tarea).
///
/// Solo mira las entradas directas de `root` con el nombre exacto `{prefijo}-{pid}-{hex}-{n}`, y
/// solo borra carpetas de verdad (ver [`remove_dir_no_follow`]). Es al mejor esfuerzo: lo que no
/// se pueda borrar queda para otra vez.
pub fn sweep_stale_workspaces(root: &Path, prefixes: &[&str], is_alive: &dyn Fn(u32) -> bool) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|name| prefixes.iter().find_map(|p| workspace_pid(name, p)))
        else {
            continue;
        };
        if !is_alive(pid) {
            remove_dir_no_follow(&entry.path());
        }
    }
}

/// PID del nombre `{prefix}-{pid}-{nanos en hex}-{n}`; `None` si `name` no tiene esa forma.
fn workspace_pid(name: &str, prefix: &str) -> Option<u32> {
    let mut parts = name.strip_prefix(prefix)?.strip_prefix('-')?.split('-');
    let (pid, nanos, n) = (parts.next()?, parts.next()?, parts.next()?);
    let all = |s: &str, ok: fn(&u8) -> bool| !s.is_empty() && s.bytes().all(|b| ok(&b));
    let well_formed = parts.next().is_none()
        && all(pid, u8::is_ascii_digit)
        && all(nanos, u8::is_ascii_hexdigit)
        && all(n, u8::is_ascii_digit);
    if well_formed { pid.parse().ok() } else { None }
}

/// Borra `path` con su contenido solo si es una carpeta de verdad: un enlace simbólico, una unión
/// o cualquier otro punto de reanálisis se deja como está. Dentro, los enlaces se quitan sin
/// entrar en su destino (`remove_dir_all` de la biblioteca estándar). Al mejor esfuerzo.
pub fn remove_dir_no_follow(path: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return;
        }
    }
    if meta.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    }
}
