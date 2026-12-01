//! ¿Es una ruta de disco local? Toda ruta que llega por IPC o por argumentos pasa por aquí antes
//! de tocar el disco: abrir una ruta de red sería una petición de red (en Windows, además, SMB
//! con credenciales NTLM).

use std::path::Path;
#[cfg(windows)]
use std::path::{Component, Prefix};

/// `true` solo para rutas absolutas de disco local, decidido **sin tocar el sistema de
/// archivos**.
///
/// - Windows: `C:\...`. Rechaza UNC (incluidas las formas con barras mezcladas, que Windows
///   interpreta como UNC), `\\?\`, `\\.\`, rutas relativas y relativas a unidad (`C:foo`).
/// - Unix: ruta absoluta que no cae (tras resolver `..` de forma léxica) bajo `/net` ni
///   `/Network`, los puntos de montaje automático de red de macOS (sin distinguir mayúsculas,
///   como APFS). Los montajes de red en `/Volumes` solo se detectan con el disco:
///   [`is_canonical_local_disk_path`].
///
/// Riesgo residual en Unix: la forma no sigue enlaces. Un enlace local que apunte a `/net/…`
/// pasa esta comprobación y `canonicalize` dispara el montaje automático (luego `statfs` lo
/// rechaza). Lo mismo con `/home` (`auto_home` de macOS, que monta según `/etc/auto_home`, en
/// un equipo sin configurar no apunta a la red y se deja pasar).
#[must_use]
pub fn is_local_disk_path(p: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut it = p.components();
        matches!(
            (it.next(), it.next()),
            (Some(Component::Prefix(prefix)), Some(Component::RootDir))
                if matches!(prefix.kind(), Prefix::Disk(_))
        )
    }
    #[cfg(not(windows))]
    {
        p.is_absolute() && !unix_network_shape(p)
    }
}

/// Como [`is_local_disk_path`], para rutas ya canonicalizadas.
///
/// - Windows: con más de 260 caracteres `canonicalize` devuelve la forma verbatim
///   (`VerbatimDisk`), que sigue siendo un disco local. Sigue rechazando UNC, `VerbatimUNC`,
///   `DeviceNS` y cualquier otro prefijo. No toca el disco.
/// - macOS: además consulta el sistema de archivos (`statfs`) y exige `MNT_LOCAL`: rechaza SMB,
///   AFP, NFS o WebDAV montados en `/Volumes`. Si `statfs` falla, `false`.
#[must_use]
pub fn is_canonical_local_disk_path(p: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut it = p.components();
        matches!(
            (it.next(), it.next()),
            (Some(Component::Prefix(prefix)), Some(Component::RootDir))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
    }
    #[cfg(not(windows))]
    {
        is_local_disk_path(p) && is_local_mount(p)
    }
}

/// ¿Tiene `p` forma de ruta de red? (No es lo contrario de [`is_local_disk_path`]: una ruta
/// relativa no es ni una cosa ni otra.) Windows: UNC, UNC verbatim o de dispositivo. Unix:
/// absoluta bajo `/net` o `/Network`.
#[must_use]
pub fn is_network_path(p: &Path) -> bool {
    #[cfg(windows)]
    {
        matches!(
            p.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(
                    prefix.kind(),
                    Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(_)
                )
        )
    }
    #[cfg(not(windows))]
    {
        p.is_absolute() && unix_network_shape(p)
    }
}

/// Primer tramo (tras resolver `.` y `..` de forma léxica) de una ruta absoluta Unix: `/net` o
/// `/Network` montan recursos de red con solo nombrarlos (autofs).
#[cfg(not(windows))]
fn unix_network_shape(p: &Path) -> bool {
    use std::path::Component;
    let mut stack: Vec<&std::ffi::OsStr> = Vec::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => stack.push(s),
            Component::ParentDir => {
                stack.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    stack.first().and_then(|s| s.to_str()).is_some_and(|first| {
        first.eq_ignore_ascii_case("net") || first.eq_ignore_ascii_case("Network")
    })
}

#[cfg(target_os = "macos")]
fn is_local_mount(p: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `statfs` es una estructura de enteros y arrays de `c_char`: los ceros son válidos.
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` es una cadena C válida y `st` un búfer propio del tamaño de `statfs`.
    let r = unsafe { libc::statfs(c.as_ptr(), &raw mut st) };
    r == 0 && st.f_flags & (libc::MNT_LOCAL as u32) != 0
}

/// Fuera de macOS (no es una plataforma del producto) solo cuenta la forma.
#[cfg(all(unix, not(target_os = "macos")))]
fn is_local_mount(_p: &Path) -> bool {
    true
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn unix_shapes() {
        for ok in [
            "/Users/a/b.pdf",
            "/tmp/x",
            "/Volumes/USB/a.pdf",
            "/a/../b",
            "/netx/a",
        ] {
            assert!(is_local_disk_path(Path::new(ok)), "{ok}");
            assert!(!is_network_path(Path::new(ok)), "{ok}");
        }
        for net in [
            "/net/host/share/a.pdf",
            "/Network/Servers/h/a.pdf",
            "/NET/host/a",
            "/network/x",
            "/tmp/../net/host/a",
            "/a/b/../../net/host",
            "/./net/host",
            "/net",
        ] {
            assert!(!is_local_disk_path(Path::new(net)), "{net}");
            assert!(is_network_path(Path::new(net)), "{net}");
        }
        for rel in ["a.pdf", "../a.pdf", "", "net/host"] {
            assert!(!is_local_disk_path(Path::new(rel)), "{rel}");
            assert!(!is_network_path(Path::new(rel)), "{rel}");
        }
    }

    #[test]
    fn the_temp_dir_is_a_local_mount() {
        let dir = std::env::temp_dir().canonicalize().unwrap_or_default();
        assert!(is_canonical_local_disk_path(&dir), "{}", dir.display());
    }
}
