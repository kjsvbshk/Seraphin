//! Licencia de Microsoft Office: Office solo se usa si hay una licencia activa que no sea la
//! gratuita de OneNote (sin licencia, Word/Excel abren en modo «producto sin licencia» y no
//! exportan de forma fiable).

use crate::proc::{Outcome, run_capture};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Estado de la licencia de Office.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeLicense {
    Active,
    Inactive,
    /// No se pudo determinar (sin salida utilizable).
    Unknown,
}

/// Cómo se consulta la licencia (sustituible en pruebas).
pub trait LicenseProbe: Send + Sync {
    fn license(&self) -> OfficeLicense;
}

/// Consulta real: `OSPP.VBS /dstatus` y, si no concluye, las licencias de suscripción.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemLicense;

impl LicenseProbe for SystemLicense {
    fn license(&self) -> OfficeLicense {
        office_license()
    }
}

/// Interpreta la salida de `OSPP.VBS /dstatus`. Cada producto es un bloque con
/// `LICENSE NAME:` y `LICENSE STATUS:`. `Active` si algún bloque está `---LICENSED---` y no es
/// OneNote gratuito; `Inactive` si hay bloques pero ninguno cumple; `Unknown` si no hay bloques.
pub fn parse_ospp(output: &str) -> OfficeLicense {
    let mut name = String::new();
    let mut blocks = 0usize;
    let mut active = false;
    for line in output.lines() {
        let line = line.trim();
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("SKU ID:") || upper.starts_with("PRODUCT ID:") {
            name.clear();
        } else if let Some(v) = upper.strip_prefix("LICENSE NAME:") {
            name = v.trim().to_owned();
        } else if let Some(v) = upper.strip_prefix("LICENSE STATUS:") {
            blocks += 1;
            if v.contains("---LICENSED---") && !name.contains("ONENOTEFREE") {
                active = true;
            }
        }
    }
    match (blocks, active) {
        (0, _) => OfficeLicense::Unknown,
        (_, true) => OfficeLicense::Active,
        _ => OfficeLicense::Inactive,
    }
}

/// Carpeta `Office16` de la instalación (donde están `WINWORD.EXE` y `OSPP.VBS`).
pub fn locate_office_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Some(pf) = std::env::var_os(var) {
            let pf = PathBuf::from(pf);
            candidates.push(pf.join(r"Microsoft Office\root\Office16"));
            candidates.push(pf.join(r"Microsoft Office\Office16"));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.join("WINWORD.EXE").is_file())
}

/// Tiempo máximo de `OSPP.VBS` (consulta WMI; puede tardar minutos en equipos lentos).
const OSPP_TIMEOUT: Duration = Duration::from_secs(300);

/// Licencia del Office instalado: `cscript //nologo OSPP.VBS /dstatus` y, si da `Unknown`, la
/// existencia de licencias de suscripción en `%LOCALAPPDATA%\Microsoft\Office\Licenses`.
pub fn office_license() -> OfficeLicense {
    let Some(root) = locate_office_root() else {
        return OfficeLicense::Unknown;
    };
    let ospp = root.join("OSPP.VBS");
    let mut result = OfficeLicense::Unknown;
    if ospp.is_file() {
        let args: Vec<OsString> = vec!["//nologo".into(), ospp.into(), "/dstatus".into()];
        let run = run_capture(Path::new("cscript.exe"), &args, None, OSPP_TIMEOUT, None);
        if let Outcome {
            result: Ok(_),
            stdout,
            ..
        } = run
        {
            result = parse_ospp(&stdout);
        }
    }
    if result == OfficeLicense::Unknown && subscription_licenses_present() {
        result = OfficeLicense::Active;
    }
    result
}

/// ¿Hay licencias de suscripción (Microsoft 365) en el perfil del usuario? Office las guarda,
/// firmadas, en `%LOCALAPPDATA%\Microsoft\Office\Licenses`; si no hay ninguna vigente la carpeta
/// está vacía o no existe. La conversión de prueba del sondeo confirma que de verdad funciona.
fn subscription_licenses_present() -> bool {
    let Some(base) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    has_files(&PathBuf::from(base).join(r"Microsoft\Office\Licenses"))
}

fn has_files(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    rd.flatten().any(|e| match e.file_type() {
        Ok(t) if t.is_dir() => has_files(&e.path()),
        Ok(t) => t.is_file() && e.metadata().is_ok_and(|m| m.len() > 0),
        Err(_) => false,
    })
}
