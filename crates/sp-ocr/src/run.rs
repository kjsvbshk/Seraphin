//! Ejecución supervisada de `tesseract.exe`: sin ventana, dentro de un Job Object con tope de
//! memoria, cancelable y con tiempo límite. Y el reconocimiento de una página con él.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use image::{GrayImage, imageops};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace, TreeGuard};

use crate::lang::check_count;
use crate::tessdata::{SUPPORT_FILES, model_file};
use crate::{
    BUNDLED, Lang, PageImage, RecognizeOptions, Recognized, Recognizer, TessData, parse_hocr,
};

const POLL: Duration = Duration::from_millis(20);
/// Tope de memoria del proceso.
const MAX_MEMORY: usize = 1536 * 1024 * 1024;
/// Tope de salida estándar que se conserva (el resto se lee y se descarta).
const MAX_STDOUT: u64 = 1 << 20;
/// Tope del hOCR de una página.
const MAX_HOCR: u64 = 32 << 20;
/// Tope del PDF de solo texto de una página.
const MAX_TEXT_PDF: u64 = 64 << 20;
/// Confianza mínima de la detección de orientación para girar la imagen.
const MIN_ORIENTATION_CONFIDENCE: f32 = 2.0;
/// Imagen de trabajo, relativa a la carpeta temporal.
const PAGE: &str = "page.png";

/// Salida de una ejecución de Tesseract que terminó por sí sola.
#[derive(Debug)]
pub struct RunOutput {
    /// Código de salida (`-1` si no hay).
    pub code: i32,
    /// Salida estándar, como mucho 1 MiB.
    pub stdout: String,
}

/// Motor Tesseract empaquetado.
#[derive(Debug, Clone)]
pub struct Tesseract {
    exe: PathBuf,
    data: TessData,
    /// Compartido por los clones: serializa las importaciones de modelos.
    import_lock: std::sync::Arc<std::sync::Mutex<()>>,
}

impl Tesseract {
    /// `dir` es la carpeta de Tesseract: con `tesseract.exe` dentro (paquete instalado) o en
    /// `bin/` (`vendor/`), y los modelos en `tessdata/`.
    #[must_use]
    pub fn new(dir: &Path, user_tessdata: PathBuf) -> Self {
        // Absoluta: el proceso se lanza con otra carpeta actual.
        let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
        let exe_name = format!("tesseract{}", std::env::consts::EXE_SUFFIX);
        let packaged = dir.join(&exe_name);
        let exe = if packaged.is_file() {
            packaged
        } else {
            dir.join("bin").join(&exe_name)
        };
        Self {
            exe,
            import_lock: std::sync::Arc::default(),
            data: TessData {
                bundled: dir.join("tessdata"),
                user: user_tessdata,
            },
        }
    }

    /// Comprueba que están el ejecutable y lo que viaja en el paquete.
    ///
    /// # Errors
    /// El nombre del primer archivo que falta (sin rutas).
    pub fn probe(&self) -> Result<(), String> {
        if !self.exe.is_file() {
            return Err(format!("falta tesseract{}", std::env::consts::EXE_SUFFIX));
        }
        BUNDLED
            .into_iter()
            .map(model_file)
            .chain(SUPPORT_FILES.map(str::to_owned))
            .find(|name| !self.data.bundled.join(name).is_file())
            .map_or(Ok(()), |name| Err(format!("falta tessdata/{name}")))
    }

    pub(crate) fn import_lock(&self) -> &std::sync::Mutex<()> {
        &self.import_lock
    }

    #[must_use]
    pub fn data(&self) -> &TessData {
        &self.data
    }

    /// Acceso a la ejecución para las pruebas de integración.
    ///
    /// # Errors
    /// Los de la ejecución: `Cancelled`, `Timeout`, `EngineUnavailable` o `Io`.
    #[cfg(any(test, feature = "test-util"))]
    pub fn run_for_test(
        &self,
        work: &Path,
        args: &[&str],
        ctx: &JobCtx,
        timeout: Duration,
    ) -> SpResult<RunOutput> {
        self.run(work, args, ctx, timeout)
    }

    /// Ejecuta `tesseract args…` con `work` como carpeta actual (las rutas de `args` van
    /// relativas a ella) y espera como mucho `timeout`, o lo que le quede a la tarea si es
    /// menos. Un código de salida distinto de cero no es un error aquí. La salida de error se
    /// descarta: puede contener nombres de archivo.
    pub(crate) fn run(
        &self,
        work: &Path,
        args: &[&str],
        ctx: &JobCtx,
        timeout: Duration,
    ) -> SpResult<RunOutput> {
        ctx.check()?;
        let limit = ctx.remaining().map_or(timeout, |left| left.min(timeout));
        let start = Instant::now();

        let mut cmd = Command::new(&self.exe);
        cmd.args(args)
            .current_dir(work)
            // Un solo hilo por proceso: la concurrencia la decide la cola de tareas.
            .env("OMP_THREAD_LIMIT", "1")
            // Una instalación ajena de Tesseract no debe influir.
            .env_remove("TESSDATA_PREFIX")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        TreeGuard::configure(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| {
            SpError::with_detail(ErrorCode::EngineUnavailable, format!("tesseract.exe: {e}"))
        })?;
        let guard = TreeGuard::attach_limited(&child, MAX_MEMORY);
        if !guard.is_active() {
            // Sin Job Object no hay tope de memoria: no se sigue sin él.
            guard.kill_tree(&mut child);
            return Err(SpError::with_detail(
                ErrorCode::EngineUnavailable,
                "tesseract.exe: no se pudo aplicar el límite de memoria",
            ));
        }

        // En otro hilo: con la tubería llena el proceso se bloquearía y no terminaría nunca.
        let reader = child.stdout.take().map(|mut out| {
            std::thread::spawn(move || {
                let mut kept = Vec::new();
                // Un fallo de lectura deja la salida truncada; quien la interpreta lo detecta.
                let _ = (&mut out).take(MAX_STDOUT).read_to_end(&mut kept);
                let _ = std::io::copy(&mut out, &mut std::io::sink());
                kept
            })
        });

        let waited = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status.code().unwrap_or(-1)),
                Ok(None) => {}
                Err(e) => break Err(SpError::from(e)),
            }
            if let Err(e) = ctx.check() {
                break Err(e);
            }
            if start.elapsed() >= limit {
                break Err(SpError::new(ErrorCode::Timeout));
            }
            std::thread::sleep(POLL);
        };
        match waited {
            Ok(_) => guard.reap(),
            Err(_) => guard.kill_tree(&mut child),
        }
        let stdout = reader.and_then(|r| r.join().ok()).unwrap_or_default();
        // Una cancelación o un plazo vencido mandan sobre la memoria (como en qpdf).
        if guard.memory_exceeded() && waited.is_ok() {
            // Solo en macOS (el vigilante mató el grupo). En Windows la reserva falla dentro de
            // Tesseract y sale con un código distinto de cero: el mismo `EngineFailed`.
            return Err(SpError::with_detail(
                ErrorCode::EngineFailed,
                "tesseract: superó el límite de memoria",
            ));
        }
        Ok(RunOutput {
            code: waited?,
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
        })
    }
}

impl Recognizer for Tesseract {
    fn available(&self) -> bool {
        self.probe().is_ok()
    }

    /// Dos pasadas: orientación (`--psm 0`) y, con la imagen ya derecha, reconocimiento.
    /// `opts.timeout` es el plazo de la página entera.
    fn recognize(
        &self,
        image: &PageImage,
        opts: &RecognizeOptions,
        ctx: &JobCtx,
    ) -> SpResult<Recognized> {
        ctx.check()?;
        check_count(&opts.langs)?;
        let start = Instant::now();
        let ws = TempWorkspace::new("sp-ocr")?;
        let work = ws.path();
        self.data.stage(&opts.langs, work)?;
        save_page(&image.gray, work)?;

        let dpi = image.dpi.to_string();
        let left = opts.timeout.saturating_sub(start.elapsed());
        let rotation = self.detect_rotation(work, &dpi, ctx, left)?;
        // Los giros de `imageops` son en sentido horario, como el `Rotate` de Tesseract.
        let turned = match rotation {
            90 => Some(imageops::rotate90(&image.gray)),
            180 => Some(imageops::rotate180(&image.gray)),
            270 => Some(imageops::rotate270(&image.gray)),
            _ => None,
        };
        if let Some(gray) = &turned {
            save_page(gray, work)?;
        }
        let (width_px, height_px) = turned.as_ref().unwrap_or(&image.gray).dimensions();
        // Antes de esperar al reconocimiento: son hasta 25 MB que ya están en disco.
        drop(turned);

        let langs: Vec<&str> = opts.langs.iter().copied().map(Lang::code).collect();
        let langs = langs.join("+");
        let mut args = vec![
            PAGE,
            "out",
            "--tessdata-dir",
            ".",
            "-l",
            &langs,
            "--oem",
            "1",
            "--psm",
            "3",
            "--dpi",
            &dpi,
            "-c",
            "tessedit_create_hocr=1",
        ];
        if opts.text_pdf {
            args.extend(["-c", "tessedit_create_pdf=1", "-c", "textonly_pdf=1"]);
        }
        let left = opts.timeout.saturating_sub(start.elapsed());
        let out = self.run(work, &args, ctx, left)?;
        if out.code != 0 {
            return Err(SpError::with_detail(
                ErrorCode::EngineFailed,
                format!("tesseract.exe terminó con el código {}", out.code),
            ));
        }

        let hocr = read_output(&work.join("out.hocr"), MAX_HOCR)?;
        let hocr = std::str::from_utf8(&hocr)
            .map_err(|_| SpError::with_detail(ErrorCode::EngineFailed, "hOCR ilegible"))?;
        let lines = parse_hocr(hocr)?;
        let text_pdf = opts
            .text_pdf
            .then(|| read_output(&work.join("out.pdf"), MAX_TEXT_PDF))
            .transpose()?;
        Ok(Recognized {
            rotation,
            width_px,
            height_px,
            dpi: image.dpi,
            lines,
            text_pdf,
        })
    }
}

impl Tesseract {
    /// Giro horario que pone derecha la imagen; 0 si Tesseract no lo tiene claro (p. ej. con
    /// muy pocos caracteres termina con un código distinto de cero).
    fn detect_rotation(
        &self,
        work: &Path,
        dpi: &str,
        ctx: &JobCtx,
        timeout: Duration,
    ) -> SpResult<u16> {
        let args = [
            PAGE,
            "stdout",
            "--tessdata-dir",
            ".",
            "-l",
            "osd",
            "--psm",
            "0",
            "--dpi",
            dpi,
        ];
        let out = self.run(work, &args, ctx, timeout)?;
        Ok(if out.code == 0 {
            parse_osd(&out.stdout)
        } else {
            0
        })
    }
}

/// `Rotate:` de la salida de `--psm 0`, si la confianza llega a
/// [`MIN_ORIENTATION_CONFIDENCE`].
fn parse_osd(stdout: &str) -> u16 {
    let field = |name: &str| {
        stdout
            .lines()
            .find_map(|line| line.trim().strip_prefix(name))
            .map(str::trim)
    };
    let confident = field("Orientation confidence:")
        .and_then(|v| v.parse::<f32>().ok())
        .is_some_and(|v| v >= MIN_ORIENTATION_CONFIDENCE);
    field("Rotate:")
        .and_then(|v| v.parse().ok())
        .filter(|rotate| confident && matches!(rotate, 90 | 180 | 270))
        .unwrap_or(0)
}

fn save_page(gray: &GrayImage, work: &Path) -> SpResult<()> {
    gray.save(work.join(PAGE))
        .map_err(|e| SpError::with_detail(ErrorCode::Io, format!("{PAGE}: {e}")))
}

/// Lee un archivo que Tesseract debía haber escrito, con tope de tamaño.
fn read_output(path: &Path, max: u64) -> SpResult<Vec<u8>> {
    let failed = |why: &str| SpError::with_detail(ErrorCode::EngineFailed, why);
    let file = File::open(path).map_err(|_| failed("tesseract.exe no escribió el resultado"))?;
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(failed("el resultado de tesseract.exe es demasiado grande"));
    }
    Ok(bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn osd(rotate: &str, confidence: &str) -> String {
        format!(
            "Page number: 0\r\nOrientation in degrees: 90\r\nRotate: {rotate}\r\n\
             Orientation confidence: {confidence}\r\nScript: Latin\r\n"
        )
    }

    #[test]
    fn osd_rotation_needs_confidence() {
        assert_eq!(parse_osd(&osd("270", "7.32")), 270);
        assert_eq!(parse_osd(&osd("90", "2.00")), 90);
        assert_eq!(parse_osd(&osd("180", "1.99")), 0);
        assert_eq!(parse_osd(&osd("45", "9.00")), 0);
        assert_eq!(parse_osd(&osd("90", "x")), 0);
        assert_eq!(parse_osd(""), 0);
    }

    #[test]
    fn read_output_is_capped() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("out.hocr");
        std::fs::write(&path, "12345").unwrap();
        assert_eq!(read_output(&path, 5).unwrap(), b"12345");
        assert_eq!(
            read_output(&path, 4).unwrap_err().code,
            ErrorCode::EngineFailed
        );
        assert_eq!(
            read_output(&tmp.path().join("no"), 4).unwrap_err().code,
            ErrorCode::EngineFailed
        );
    }
}
