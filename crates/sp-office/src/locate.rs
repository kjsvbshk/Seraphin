//! Localiza el lanzador de consola de LibreOffice: `soffice.com` en Windows y
//! `LibreOffice.app/Contents/MacOS/soffice` en macOS.

use std::path::{Path, PathBuf};

/// Ruta del lanzador dentro de la carpeta `libreoffice/` empaquetada (relativa a `resource_dir`).
#[cfg(windows)]
pub const BUNDLED_SOFFICE_REL: &str = "libreoffice/program/soffice.com";
/// Ruta del lanzador dentro de la carpeta `libreoffice/` empaquetada (relativa a `resource_dir`).
#[cfg(not(windows))]
pub const BUNDLED_SOFFICE_REL: &str = "libreoffice/LibreOffice.app/Contents/MacOS/soffice";

/// Nombre del lanzador (para pruebas que fabrican uno falso).
#[cfg(windows)]
pub const SOFFICE_NAME: &str = "soffice.com";
/// Nombre del lanzador (para pruebas que fabrican uno falso).
#[cfg(not(windows))]
pub const SOFFICE_NAME: &str = "soffice";

/// Busca LibreOffice, por orden:
/// 1. la copia que empaqueta el instalador, en `<resource_dir>/` ([`BUNDLED_SOFFICE_REL`]);
/// 2. Windows: `HKLM\SOFTWARE\LibreOffice\UNO\InstallPath` (instalación del sistema);
/// 3. Windows: `C:\Program Files\LibreOffice\program\soffice.com`; macOS:
///    `/Applications/LibreOffice.app/Contents/MacOS/soffice`.
pub fn locate_soffice(resource_dir: Option<&Path>) -> Option<PathBuf> {
    let bundled = resource_dir.map(|r| r.join(BUNDLED_SOFFICE_REL));
    let registry = registry_install_path().map(|p| p.join(SOFFICE_NAME));
    [bundled, registry, system_default()]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
}

#[cfg(windows)]
fn system_default() -> Option<PathBuf> {
    Some(PathBuf::from(r"C:\Program Files\LibreOffice\program").join(SOFFICE_NAME))
}

#[cfg(target_os = "macos")]
fn system_default() -> Option<PathBuf> {
    Some(PathBuf::from(
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
    ))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_default() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
fn registry_install_path() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW,
    };

    let subkey: Vec<u16> = std::ffi::OsStr::new(r"SOFTWARE\LibreOffice\UNO\InstallPath")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut buf = vec![0u16; 1024];
    let mut bytes = u32::try_from(buf.len() * 2).ok()?;
    // SAFETY: `subkey` termina en NUL; `buf` tiene `bytes` bytes escribibles; el valor por
    // defecto de la clave se pide con `lpvalue = null`.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    // `bytes` incluye el NUL final.
    let units = (bytes as usize / 2).min(buf.len());
    let end = buf[..units].iter().position(|&c| c == 0).unwrap_or(units);
    (end > 0).then(|| PathBuf::from(OsString::from_wide(&buf[..end])))
}

#[cfg(not(windows))]
fn registry_install_path() -> Option<PathBuf> {
    None
}
