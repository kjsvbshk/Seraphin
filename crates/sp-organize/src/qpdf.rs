//! Ejecución supervisada de `qpdf.exe`: sin ventana, dentro de un Job Object con tope de memoria,
//! cancelable y con el tiempo límite de la tarea.
//!
//! Los argumentos van por la entrada estándar (`@-`, uno por línea, en UTF-8): así ni las
//! contraseñas ni las rutas aparecen en la línea de órdenes, que otros procesos pueden ver.
//! Comprobado con qpdf 12.4.2: cada línea es un argumento literal (no se expanden `@archivo`
//! anidados, se conservan los espacios y las líneas vacías cuentan), y un `\r`, `\n` o NUL lo
//! partiría o recortaría, por eso se rechazan.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::JoinHandle;
use std::time::Duration;

use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TreeGuard};

/// Detalle del error cuando qpdf no consigue escribir su propio informe JSON (le pasa con algunos
/// números mal formados del PDF): el documento se puede procesar igual.
pub const BAD_JSON: &str = "qpdf no pudo escribir su informe JSON";

const POLL: Duration = Duration::from_millis(20);
/// Tope de memoria del proceso.
const MAX_MEMORY: usize = 1536 * 1024 * 1024;
/// Tope de salida estándar que se conserva (el resto se lee y se descarta).
const MAX_STDOUT: u64 = 1 << 20;
/// Cola de la salida de error que se conserva para clasificar el fallo: el mensaje que importa es
/// el último.
const ERROR_TAIL: usize = 16 * 1024;
/// Salida de error que se conserva con [`Qpdf::run_check`]: todos los avisos de `--check`.
const CHECK_STDERR: usize = 8 * 1024 * 1024;
/// Variables con las que el entorno del usuario podría cambiar la criptografía de qpdf o hacer que
/// el OpenSSL que enlaza cargue DLL ajenas.
const UNTRUSTED_ENV: [&str; 5] = [
    "OPENSSL_CONF",
    "OPENSSL_CONF_INCLUDE",
    "OPENSSL_MODULES",
    "OPENSSL_ENGINES",
    "QPDF_CRYPTO_PROVIDER",
];

/// El `qpdf.exe` incluido en la app.
#[derive(Debug, Clone)]
pub struct Qpdf {
    exe: PathBuf,
}

/// Una ejecución de qpdf que terminó bien.
pub struct QpdfRun {
    /// Salida estándar, como mucho 1 MiB.
    pub stdout: String,
    /// qpdf terminó con avisos (código 3): hizo el trabajo, pero tuvo que reparar o ignorar algo.
    pub warnings: bool,
    /// Final de la salida de error (como mucho 16 KiB; con [`Qpdf::run_check`], 8 MiB): los
    /// avisos de `--check`. Lleva rutas y puede citar el documento: nunca se registra ni va en un
    /// error.
    pub stderr: String,
    /// `stderr` es solo el final: qpdf escribió más.
    pub stderr_truncated: bool,
}

/// Sin las salidas: llevan rutas y contenido del documento.
impl std::fmt::Debug for QpdfRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QpdfRun")
            .field("warnings", &self.warnings)
            .finish_non_exhaustive()
    }
}

impl Qpdf {
    /// `dir` es la carpeta que contiene `qpdf.exe` y sus DLL (`qpdf/` en el paquete instalado,
    /// `vendor/qpdf/bin` en el repositorio).
    ///
    /// # Errors
    /// `EngineUnavailable` si no está.
    pub fn locate(dir: &Path) -> SpResult<Self> {
        // Absoluta: el proceso se lanza con esa carpeta como actual.
        let exe = std::path::absolute(dir.join(format!("qpdf{}", std::env::consts::EXE_SUFFIX)))?;
        if !exe.is_file() {
            return Err(SpError::with_detail(
                ErrorCode::EngineUnavailable,
                format!("falta qpdf{}", std::env::consts::EXE_SUFFIX),
            ));
        }
        Ok(Self { exe })
    }

    /// Ejecuta qpdf con `args` (un argumento cada uno, sin comillas) y espera a que termine.
    ///
    /// Las rutas de `args` deben ser **absolutas**: así nunca se confunden con una opción. Las
    /// canonicalizadas de Rust (`\\?\…`) sirven y son necesarias a partir de 260 caracteres.
    ///
    /// El código de salida decide el resultado, así que las preguntas que qpdf contesta con él
    /// (`--is-encrypted`, `--requires-password`) no se pueden hacer por aquí.
    ///
    /// # Errors
    /// `Cancelled` y `Timeout` (el proceso se mata); `Unsupported` si un argumento lleva un salto
    /// de línea o un NUL, o el PDF usa un cifrado que qpdf no conoce; `Password` si falta la
    /// contraseña o no vale; `CorruptPdf`; `Io`; `TooLarge` si se queda sin memoria;
    /// `EngineUnavailable` si no se puede lanzar con su límite; `EngineFailed` en lo demás.
    /// Ningún error lleva rutas, argumentos ni la salida de qpdf.
    pub fn run(&self, args: &[String], ctx: &JobCtx) -> SpResult<QpdfRun> {
        self.run_keeping(args, ctx, ERROR_TAIL)
    }

    /// Como [`Qpdf::run`], conservando hasta 8 MiB de la salida de error: para comparar todos los
    /// avisos de `--check` (con [`QpdfRun::stderr_truncated`] si aun así no caben).
    ///
    /// # Errors
    /// Los de [`Qpdf::run`].
    pub fn run_check(&self, args: &[String], ctx: &JobCtx) -> SpResult<QpdfRun> {
        self.run_keeping(args, ctx, CHECK_STDERR)
    }

    fn run_keeping(&self, args: &[String], ctx: &JobCtx, keep: usize) -> SpResult<QpdfRun> {
        let input = stdin_lines(args)?;
        ctx.check()?;

        let mut cmd = Command::new(&self.exe);
        cmd.arg("@-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = self.exe.parent() {
            cmd.current_dir(dir);
        }
        for name in UNTRUSTED_ENV {
            cmd.env_remove(name);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        TreeGuard::configure(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| unavailable(format!("qpdf.exe: {e}")))?;
        let guard = TreeGuard::attach_limited(&child, MAX_MEMORY);
        if !guard.is_active() {
            // Sin Job Object no hay tope de memoria: no se sigue sin él.
            guard.kill_tree(&mut child);
            return Err(unavailable(
                "qpdf.exe: no se pudo aplicar el límite de memoria",
            ));
        }

        // Cada tubería en su hilo: con una llena el proceso se bloquearía y no terminaría nunca.
        // Los argumentos se escriben ya con el límite puesto, así que qpdf no trabaja sin él.
        let writer = child.stdin.take().map(|mut stdin| {
            std::thread::spawn(move || {
                // Si qpdf muere antes de leerlo todo, su código de salida ya lo cuenta.
                let _ = stdin.write_all(input.as_bytes());
            })
        });
        let stdout = child
            .stdout
            .take()
            .map(|pipe| std::thread::spawn(move || read_head(pipe)));
        let stderr = child
            .stderr
            .take()
            .map(|pipe| std::thread::spawn(move || read_tail(pipe, keep)));

        let waited = ctx.wait_child(&mut child, POLL);
        match waited {
            Ok(_) => guard.reap(),
            Err(_) => guard.kill_tree(&mut child),
        }
        if let Some(writer) = writer {
            // El hilo no puede entrar en pánico: solo escribe.
            let _ = writer.join();
        }
        let stdout = joined(stdout);
        let (stderr, stderr_truncated) = stderr.and_then(|r| r.join().ok()).unwrap_or_default();
        if guard.memory_exceeded() {
            // Solo en macOS (el vigilante mató el grupo); en Windows es el `bad_alloc` de qpdf,
            // que `classify` traduce al mismo `TooLarge`.
            return Err(waited
                .err()
                .unwrap_or_else(|| SpError::new(ErrorCode::TooLarge)));
        }

        let warnings = classify(waited?.code(), &String::from_utf8_lossy(&stderr))?;
        Ok(QpdfRun {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            warnings,
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            stderr_truncated,
        })
    }
}

fn unavailable(detail: impl Into<String>) -> SpError {
    SpError::with_detail(ErrorCode::EngineUnavailable, detail)
}

/// Lo que se escribe en la entrada estándar de `qpdf @-`.
fn stdin_lines(args: &[String]) -> SpResult<String> {
    if args.iter().any(|arg| arg.contains(['\n', '\r', '\0'])) {
        return Err(SpError::with_user_detail(
            ErrorCode::Unsupported,
            "Un nombre de archivo o una contraseña tiene un salto de línea u otro carácter no admitido.",
        ));
    }
    Ok(args.iter().flat_map(|arg| [arg.as_str(), "\n"]).collect())
}

fn read_head(mut pipe: impl Read) -> Vec<u8> {
    let mut kept = Vec::new();
    // Un fallo de lectura deja la salida truncada; quien la interpreta lo detecta.
    let _ = (&mut pipe).take(MAX_STDOUT).read_to_end(&mut kept);
    let _ = std::io::copy(&mut pipe, &mut std::io::sink());
    kept
}

/// Los últimos `keep` bytes de `pipe`, y si había más.
fn read_tail(mut pipe: impl Read, keep: usize) -> (Vec<u8>, bool) {
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut chunk = [0; 4096];
    loop {
        match pipe.read(&mut chunk) {
            Ok(0) | Err(_) => return (kept, truncated),
            Ok(n) => {
                kept.extend_from_slice(&chunk[..n]);
                let excess = kept.len().saturating_sub(keep);
                truncated |= excess > 0;
                kept.drain(..excess);
            }
        }
    }
}

fn joined(reader: Option<JoinHandle<Vec<u8>>>) -> Vec<u8> {
    reader.and_then(|r| r.join().ok()).unwrap_or_default()
}

/// Traduce el código de salida (0 bien, 3 bien con avisos, 2 error) y, si es un error, el mensaje
/// de qpdf (que no está traducido a otros idiomas). `Ok(true)` = hubo avisos.
///
/// Los nombres de archivo salen en esos mensajes, pero en Windows no pueden contener `:`, así que
/// no pueden imitar ni el principio `qpdf: open ` ni los finales `: …`.
fn classify(code: Option<i32>, stderr: &str) -> SpResult<bool> {
    match code {
        Some(0) => return Ok(false),
        Some(3) => return Ok(true),
        _ => {}
    }
    let line = |found: &dyn Fn(&str) -> bool| stderr.lines().any(|l| found(l.trim_end()));
    if code == Some(2) && line(&|l| l.starts_with("qpdf: JSON: ")) {
        return Err(SpError::with_detail(ErrorCode::EngineFailed, BAD_JSON));
    }
    let error = if code != Some(2) {
        ErrorCode::EngineFailed
    } else if line(&|l| l.ends_with(": invalid password")) {
        ErrorCode::Password
    } else if line(&|l| l.starts_with("qpdf: open ") || l.ends_with(": No space left on device")) {
        ErrorCode::Io
    } else if line(&|l| l.ends_with(": bad allocation") || l.ends_with("std::bad_alloc")) {
        ErrorCode::TooLarge
    } else if line(&|l| l.ends_with(": unsupported encryption filter")) {
        ErrorCode::Unsupported
    } else if line(&|l| l == "For help:" || l.contains(": error at * in numeric range ")) {
        // Una orden mal construida: fallo nuestro, no del archivo.
        ErrorCode::EngineFailed
    } else {
        // Con una orden bien construida, lo que queda son PDF que qpdf no pudo leer.
        ErrorCode::CorruptPdf
    };
    let code = code.map_or_else(|| "desconocido".to_owned(), |c| c.to_string());
    Err(SpError::with_detail(
        error,
        format!("qpdf.exe terminó con el código {code}"),
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Mensajes copiados de qpdf 12.4.2.
    #[test]
    fn exit_codes_and_messages_map_to_error_codes() {
        let code = |exit, stderr| classify(Some(exit), stderr).unwrap_err().code;

        assert!(!classify(Some(0), "").unwrap());
        assert!(classify(Some(3), "WARNING: a.pdf: file is damaged\r\n").unwrap());
        assert_eq!(
            code(2, "qpdf: C:\\a b\\x.pdf: invalid password\r\n"),
            ErrorCode::Password
        );
        assert_eq!(
            code(2, "qpdf: open C:\\x.pdf: No such file or directory\r\n"),
            ErrorCode::Io
        );
        assert_eq!(
            code(2, "qpdf: C:\\x.pdf: write: No space left on device\r\n"),
            ErrorCode::Io
        );
        assert_eq!(code(2, "qpdf: bad allocation\r\n"), ErrorCode::TooLarge);
        assert_eq!(
            code(
                2,
                "qpdf: x.pdf (encryption dictionary, offset 266): unsupported encryption filter\r\n"
            ),
            ErrorCode::Unsupported
        );
        assert_eq!(
            code(
                2,
                "\r\nqpdf: unrecognized argument --x\r\n\r\nFor help:\r\n"
            ),
            ErrorCode::EngineFailed
        );
        assert_eq!(
            code(
                2,
                "qpdf: parsing numeric range for x.pdf: error at * in numeric range *9: \
                 number 9 out of range\r\n"
            ),
            ErrorCode::EngineFailed
        );
        assert_eq!(
            code(
                2,
                "WARNING: x.pdf: file is damaged\r\n\
                 qpdf: x.pdf: unable to find trailer dictionary while recovering damaged file\r\n"
            ),
            ErrorCode::CorruptPdf
        );
        // Un nombre de archivo no decide el código.
        assert_eq!(
            code(
                2,
                "qpdf: C:\\invalid password.pdf: root of pages tree has no /Kids array\r\n"
            ),
            ErrorCode::CorruptPdf
        );
        assert_eq!(
            classify(Some(2), "qpdf: JSON: offset 25: unexpected character +\r\n")
                .unwrap_err()
                .detail
                .as_deref(),
            Some(BAD_JSON)
        );
        // Terminado desde fuera o por una caída (p. ej. violación de acceso).
        assert_eq!(code(-1_073_741_819, ""), ErrorCode::EngineFailed);
        assert_eq!(
            classify(None, "").unwrap_err().code,
            ErrorCode::EngineFailed
        );
    }

    #[test]
    fn one_argument_per_line() {
        let args = ["--empty".to_owned(), String::new(), "a b".to_owned()];
        assert_eq!(stdin_lines(&args).unwrap(), "--empty\n\na b\n");
        assert_eq!(stdin_lines(&[]).unwrap(), "");
    }

    #[test]
    fn stderr_keeps_only_its_tail() {
        let mut long = vec![b'a'; 3 * ERROR_TAIL];
        long.extend_from_slice(b"final");

        let (tail, truncated) = read_tail(long.as_slice(), ERROR_TAIL);

        assert_eq!(tail.len(), ERROR_TAIL);
        assert!(tail.ends_with(b"final"));
        assert!(truncated);
        assert_eq!(
            read_tail(&b"corto"[..], ERROR_TAIL),
            (b"corto".to_vec(), false)
        );
    }
}
