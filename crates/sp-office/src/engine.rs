use crate::profile::write_profile;
use crate::sniff;
use crate::soffice::{exit_result, file_url, run_soffice_code};
use sp_convert::{Availability, ConversionEngine, ConvertRequest, EngineId, Format};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace, create_output};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::time::Instant;

/// Tiempo límite por conversión si no se indica otro (180 s).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(180);

/// Formatos que LibreOffice convierte a PDF. HWP y Pages son de «mejor esfuerzo».
const SOURCES: [Format; 15] = [
    Format::Doc,
    Format::Docx,
    Format::Odt,
    Format::Rtf,
    Format::Txt,
    Format::Hwp,
    Format::Pages,
    Format::Xls,
    Format::Xlsx,
    Format::Ods,
    Format::Csv,
    Format::Tsv,
    Format::Ppt,
    Format::Pptx,
    Format::Odp,
];

/// Motor de conversión sobre LibreOffice (`soffice.com`, sin interfaz).
///
/// Cada conversión usa su propio perfil de usuario temporal, así que no interfiere con un
/// LibreOffice que tenga abierto el usuario ni comparte estado entre tareas.
#[derive(Debug, Clone)]
pub struct LibreOfficeEngine {
    soffice: Option<PathBuf>,
    timeout: Duration,
    work_root: Option<PathBuf>,
}

impl LibreOfficeEngine {
    /// `soffice` es el resultado de [`locate_soffice`](crate::locate_soffice); `None` deja el
    /// motor como no disponible.
    pub fn new(soffice: Option<PathBuf>) -> Self {
        Self {
            soffice,
            timeout: DEFAULT_TIMEOUT,
            work_root: None,
        }
    }

    /// Tiempo límite por conversión (si la tarea trae `options.timeout_sec`, manda ése).
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Carpeta donde se crean los temporales de cada conversión (por defecto, la del sistema).
    /// Existe para que las pruebas comprueben que no queda nada.
    #[must_use]
    pub fn with_work_root(mut self, root: &Path) -> Self {
        self.work_root = Some(root.to_path_buf());
        self
    }

    fn workspace(&self) -> SpResult<TempWorkspace> {
        match &self.work_root {
            Some(root) => TempWorkspace::new_in(root, "sp-office"),
            None => TempWorkspace::new("sp-office"),
        }
    }
}

/// Cómo se pide la conversión a `soffice`.
struct Plan {
    /// `--infilter=<…>`, si hace falta forzar el filtro de importación.
    infilter: Option<String>,
    /// Valor de `--convert-to`.
    convert_to: &'static str,
}

fn plan(from: Format, input: &Path) -> Plan {
    // El texto siempre con filtro forzado: así LibreOffice no lo detecta como HTML aunque
    // empiece por «<» (y no descarga nada). CSV/TSV ya llevan el suyo.
    let convert_to = match from {
        Format::Xls | Format::Xlsx | Format::Ods | Format::Csv | Format::Tsv => {
            "pdf:calc_pdf_Export"
        }
        Format::Ppt | Format::Pptx | Format::Odp => "pdf:impress_pdf_Export",
        _ => "pdf:writer_pdf_Export",
    };
    let infilter = match from {
        Format::Csv | Format::Tsv => {
            let (sep, charset) = sniff::csv_params(input);
            let sep = if from == Format::Tsv { b'\t' } else { sep };
            Some(format!("CSV:{sep},34,{charset}"))
        }
        Format::Txt => Some(format!("Text (encoded):{}", sniff::text_charset(input))),
        _ => None,
    };
    Plan {
        infilter,
        convert_to,
    }
}

fn unsupported(detail: &str) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, detail)
}

impl ConversionEngine for LibreOfficeEngine {
    fn id(&self) -> EngineId {
        EngineId::LibreOffice
    }

    /// Solo Office/ODF/texto -> PDF. PDF -> Office no: la importación de PDF de LibreOffice usa
    /// `xpdfimport.exe` (Poppler, GPL), que no se empaqueta.
    fn supports(&self, from: Format, to: Format) -> bool {
        to == Format::Pdf && SOURCES.contains(&from)
    }

    fn probe(&self) -> Availability {
        match &self.soffice {
            None => Availability::Missing("LibreOffice".into()),
            Some(p) if p.is_file() => Availability::Ready,
            Some(p) => Availability::Missing(format!("no existe {}", p.display())),
        }
    }

    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        ctx.check()?;
        if !self.supports(req.from, req.to) {
            return Err(unsupported("conversión no soportada por LibreOffice"));
        }
        let soffice = match self.probe() {
            Availability::Ready => self.soffice.clone().unwrap_or_default(),
            other => {
                return Err(SpError::with_detail(
                    ErrorCode::EngineUnavailable,
                    format!("{other:?}"),
                ));
            }
        };
        // LibreOffice no pide contraseña en modo silencioso: se detecta antes de lanzarlo.
        if sniff::is_encrypted(&req.input, req.from) {
            return Err(SpError::new(ErrorCode::Password));
        }

        // LibreOffice importa como HTML todo contenido que lo parezca, sea cual sea la extensión,
        // y ese importador descarga CSS remoto: no se le entrega (100 % local). El texto y el CSV
        // se abren con su filtro forzado (ver `plan`) y se imprimen como texto.
        if !matches!(req.from, Format::Txt | Format::Csv | Format::Tsv)
            && sp_convert::looks_like_html(&sp_convert::html_head(&req.input))
        {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                "El archivo contiene HTML; conviértelo como página web",
            ));
        }

        let ws = self.workspace()?;
        // Entrada con nombre ASCII seguro: evita problemas de rutas con acentos o espacios en la
        // línea de órdenes. El archivo original no se toca.
        let in_dir = ws.path().join("in");
        let out_dir = ws.path().join("out");
        std::fs::create_dir(&in_dir)?;
        std::fs::create_dir(&out_dir)?;
        let safe_input = in_dir.join(format!("entrada.{}", req.from.extension()));
        std::fs::copy(&req.input, &safe_input)?;
        let profile = ws.path().join("lo-profile");
        write_profile(&profile)?;

        let plan = plan(req.from, &safe_input);
        let mut args: Vec<OsString> = vec![
            format!("-env:UserInstallation={}", file_url(&profile)).into(),
            "--headless".into(),
            "--norestore".into(),
            "--nolockcheck".into(),
            "--nodefault".into(),
            "--nologo".into(),
        ];
        if let Some(f) = &plan.infilter {
            args.push(format!("--infilter={f}").into());
        }
        args.push("--convert-to".into());
        args.push(plan.convert_to.into());
        args.push("--outdir".into());
        args.push(out_dir.clone().into());
        args.push(safe_input.clone().into());

        ctx.progress(0.1, "convirtiendo con LibreOffice");
        let timeout = req
            .options
            .get("timeout_sec")
            .and_then(serde_json::Value::as_u64)
            .map_or(self.timeout, |s| Duration::from_secs(s.max(1)));
        let started = Instant::now();
        let mut ran = run_soffice_code(&soffice, &args, ctx, timeout);
        // Con varias instancias arrancando a la vez, LibreOffice puede abortar en frío (código de
        // salida de excepción de Windows, `0xC…`): se reintenta una vez con un perfil nuevo.
        if ran.as_ref().is_ok_and(|c| crashed(*c)) {
            let _ = std::fs::remove_dir_all(&profile);
            write_profile(&profile)?;
            // El reintento solo dispone del tiempo que quedaba.
            ran = run_soffice_code(
                &soffice,
                &args,
                ctx,
                timeout.saturating_sub(started.elapsed()),
            );
        }
        let ran = ran.and_then(exit_result);

        let produced = out_dir.join(format!("entrada.{}", req.to.extension()));
        let has_output = std::fs::metadata(&produced).is_ok_and(|m| m.len() > 0);
        match ran {
            Ok(()) if has_output => {}
            // Cancelación o límite de tiempo: se propagan tal cual.
            Err(e) if matches!(e.code, ErrorCode::Cancelled | ErrorCode::Timeout) => {
                return Err(e);
            }
            // LibreOffice falló o no produjo salida: se deduce la causa mirando la entrada.
            other => return Err(failure(req, other.err())),
        }

        ctx.check()?;
        ctx.progress(0.9, "guardando");
        let (path, mut file) =
            create_output(&req.input, "-convertido", req.to.extension(), &req.output)?;
        if let Err(e) = copy_into(&produced, &mut file) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        Ok(vec![path])
    }
}

/// ¿Código de salida de un fallo de proceso (NTSTATUS `0xC0000000..`) en vez de un error normal?
fn crashed(code: i32) -> bool {
    code as u32 >= 0xC000_0000
}

/// Error cuando LibreOffice termina sin salida: contraseña > archivo dañado > fallo genérico.
fn failure(req: &ConvertRequest, cause: Option<SpError>) -> SpError {
    if sniff::is_encrypted(&req.input, req.from) {
        return SpError::new(ErrorCode::Password);
    }
    if sniff::is_corrupt(&req.input, req.from) {
        return SpError::with_detail(
            ErrorCode::CorruptPdf,
            "el archivo no es un documento válido",
        );
    }
    match cause {
        Some(e) => e,
        None => SpError::with_detail(ErrorCode::EngineFailed, "LibreOffice no generó salida"),
    }
}

fn copy_into(src: &Path, dst: &mut std::fs::File) -> SpResult<()> {
    let mut from = std::fs::File::open(src)?;
    std::io::copy(&mut from, dst)?;
    dst.flush()?;
    Ok(())
}
