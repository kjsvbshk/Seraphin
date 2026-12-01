//! Ejecución de `soffice.com` como proceso controlado: sin ventana, dentro de un Job Object de
//! Windows (al cerrarlo mueren también `soffice.exe` y `soffice.bin`) y con cancelación y tiempo
//! límite.

use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TreeGuard};
use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Cada cuánto se consulta el proceso, la cancelación y el tiempo límite.
const POLL: Duration = Duration::from_millis(20);

/// `file:///` de una ruta absoluta, con los caracteres no seguros codificados en porcentaje
/// (UTF-8 en Windows; los bytes tal cual en Unix): válido para `-env:UserInstallation=`.
///
/// Windows: `C:\a` → `file:///C:/a` (también desde la forma verbatim `\\?\C:\a`). Unix: `/a` →
/// `file:///a` (`file://` + la ruta absoluta).
pub(crate) fn file_url(path: &Path) -> String {
    #[cfg(windows)]
    let (bytes, prefix) = {
        let s = path.to_string_lossy().replace('\\', "/");
        let s = s.strip_prefix("//?/").unwrap_or(&s).to_owned();
        (s.into_bytes(), "file:///")
    };
    #[cfg(not(windows))]
    let (bytes, prefix) = {
        use std::os::unix::ffi::OsStrExt;
        (path.as_os_str().as_bytes().to_vec(), "file://")
    };
    let mut out = String::from(prefix);
    for b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/' | b':') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Lanza `soffice` con `args` y espera a que termine.
///
/// - Cancelación (`ctx`) o límite de la tarea: mata todo el árbol y devuelve `Cancelled` /
///   `Timeout`.
/// - `timeout` propio (por conversión): al vencer, mata el árbol y devuelve `Timeout`.
/// - Código de salida distinto de 0: `EngineFailed` (LibreOffice no distingue «contraseña» de
///   «archivo dañado»; eso lo deduce quien llama inspeccionando la entrada).
///
/// Nunca deja procesos: el Job Object tiene `KILL_ON_JOB_CLOSE` y se espera a que quede vacío.
pub fn run_soffice(
    soffice: &Path,
    args: &[OsString],
    ctx: &JobCtx,
    timeout: Duration,
) -> SpResult<()> {
    exit_result(run_soffice_code(soffice, args, ctx, timeout)?)
}

/// Código de salida -> resultado (distinto de 0: `EngineFailed`).
pub(crate) fn exit_result(code: i32) -> SpResult<()> {
    match code {
        0 => Ok(()),
        code => Err(SpError::with_detail(
            ErrorCode::EngineFailed,
            format!("soffice terminó con código {code}"),
        )),
    }
}

/// Como [`run_soffice`], devolviendo el código de salida en vez de interpretarlo.
pub(crate) fn run_soffice_code(
    soffice: &Path,
    args: &[OsString],
    ctx: &JobCtx,
    timeout: Duration,
) -> SpResult<i32> {
    ctx.check()?;
    let deadline = Instant::now() + timeout;

    let mut cmd = Command::new(soffice);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    TreeGuard::configure(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| {
        SpError::with_detail(
            ErrorCode::EngineUnavailable,
            format!("{}: {e}", soffice.display()),
        )
    })?;
    // Si no se puede crear el Job Object se sigue solo con `kill()` del proceso directo.
    let guard = TreeGuard::attach(&child);

    let outcome = wait(&mut child, ctx, deadline);
    match &outcome {
        Ok(_) => guard.reap(),
        Err(_) => guard.kill_tree(&mut child),
    }
    outcome
}

/// Espera al proceso. `Err` = cancelado, vencido o fallo de E/S (el proceso sigue vivo).
fn wait(child: &mut Child, ctx: &JobCtx, deadline: Instant) -> SpResult<i32> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code().unwrap_or(-1));
        }
        ctx.check()?;
        if Instant::now() >= deadline {
            return Err(SpError::new(ErrorCode::Timeout));
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::file_url;
    use std::path::Path;

    #[cfg(unix)]
    #[test]
    fn unix_file_url_is_file_slashes_plus_the_encoded_absolute_path() {
        assert_eq!(
            file_url(Path::new("/Users/José Año/Library/Caches/p")),
            "file:///Users/Jos%C3%A9%20A%C3%B1o/Library/Caches/p"
        );
        assert_eq!(
            file_url(Path::new("/tmp/a#b%c?d/e")),
            "file:///tmp/a%23b%25c%3Fd/e"
        );
        assert_eq!(file_url(Path::new("/")), "file:///");
    }

    #[cfg(windows)]
    #[test]
    fn file_url_encodes_spaces_and_non_ascii_as_utf8() {
        assert_eq!(
            file_url(Path::new(r"C:\Users\José Año\AppData\Local\Temp\p")),
            "file:///C:/Users/Jos%C3%A9%20A%C3%B1o/AppData/Local/Temp/p"
        );
        assert_eq!(file_url(Path::new(r"\\?\C:\a")), "file:///C:/a");
    }
}
