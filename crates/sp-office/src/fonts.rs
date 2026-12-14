//! Fuentes instaladas en el equipo (para avisar cuando un documento convertido usa una fuente que
//! Word no tiene y va a sustituir).

use std::collections::HashSet;

/// Fuentes instaladas, en minúsculas, tal como las registra Windows (sin «(TrueType)» y con las
/// entradas «A & B» separadas): `calibri`, `calibri bold`, `cambria math`… En otros sistemas, o
/// si no se puede leer el registro, vacío (no se comprueba).
#[must_use]
pub fn installed_fonts() -> InstalledFonts {
    InstalledFonts(registry_font_names())
}

/// Conjunto de fuentes instaladas (ver [`installed_fonts`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstalledFonts(HashSet<String>);

impl InstalledFonts {
    /// Conjunto a partir de nombres de entrada del registro (`"Cambria & Cambria Math (TrueType)"`).
    #[must_use]
    pub fn from_entries<I: IntoIterator<Item = S>, S: AsRef<str>>(entries: I) -> Self {
        let mut set = HashSet::new();
        for e in entries {
            let e = e.as_ref();
            let name = e.rfind(" (").map_or(e, |i| &e[..i]);
            for part in name.split(" & ") {
                let part = part.trim().to_lowercase();
                if !part.is_empty() {
                    set.insert(part);
                }
            }
        }
        Self(set)
    }

    /// `true` si no se sabe qué hay instalado.
    #[must_use]
    pub fn is_unknown(&self) -> bool {
        self.0.is_empty()
    }

    /// `true` si hay alguna fuente de la familia `family` (`"Segoe UI"` está si hay
    /// `segoe ui semibold`). Con el conjunto desconocido, siempre `true`.
    #[must_use]
    pub fn has_family(&self, family: &str) -> bool {
        if self.is_unknown() {
            return true;
        }
        let f = family.trim().to_lowercase();
        let prefix = format!("{f} ");
        self.0.iter().any(|n| *n == f || n.starts_with(&prefix))
    }
}

#[cfg(windows)]
fn registry_font_names() -> HashSet<String> {
    let mut names = Vec::new();
    for root in [
        windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE,
        windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
    ] {
        names.extend(value_names(
            root,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
        ));
    }
    InstalledFonts::from_entries(names).0
}

#[cfg(not(windows))]
fn registry_font_names() -> HashSet<String> {
    HashSet::new()
}

/// Nombres de los valores de `root\subkey` (vacío si no se puede abrir).
#[cfg(windows)]
fn value_names(root: windows_sys::Win32::System::Registry::HKEY, subkey: &str) -> Vec<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
    };

    let wide: Vec<u16> = std::ffi::OsStr::new(subkey)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: `wide` termina en NUL; `key` recibe el identificador abierto, que se cierra abajo.
    let status = unsafe { RegOpenKeyExW(root, wide.as_ptr(), 0, KEY_READ, &mut key) };
    if status != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut buf = vec![0u16; 1024];
    for index in 0u32.. {
        let mut len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        // SAFETY: `key` está abierto; `buf` tiene `len` caracteres escribibles; no se piden el
        // tipo ni los datos (punteros nulos).
        let status = unsafe {
            RegEnumValueW(
                key,
                index,
                buf.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if status != 0 {
            // ERROR_NO_MORE_ITEMS (o un nombre más largo que el búfer: se salta el resto).
            break;
        }
        let n = (len as usize).min(buf.len());
        out.push(String::from_utf16_lossy(&buf[..n]));
    }
    // SAFETY: `key` lo abrió `RegOpenKeyExW` y no se usa después.
    unsafe {
        RegCloseKey(key);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::InstalledFonts;

    #[test]
    fn entries_are_split_and_matched_by_family() {
        let f = InstalledFonts::from_entries([
            "Cambria & Cambria Math (TrueType)",
            "Calibri Bold (TrueType)",
            "Segoe UI Semibold (TrueType)",
        ]);
        assert!(f.has_family("Cambria"));
        assert!(f.has_family("cambria math"));
        assert!(f.has_family("Calibri"));
        assert!(f.has_family("Segoe UI"));
        assert!(!f.has_family("Cambr"));
        assert!(!f.has_family("LMRoman10"));
        assert!(InstalledFonts::default().has_family("Lo que sea"));
    }

    #[cfg(windows)]
    #[test]
    fn this_machine_has_arial() {
        // Ruta completa: la prueba solo existe en Windows y un `use` arriba sobraría en macOS.
        let f = super::installed_fonts();
        assert!(!f.is_unknown());
        assert!(f.has_family("Arial"));
    }
}
