//! Motor Microsoft Office: Word/Excel/PowerPoint por COM, solo con licencia activa.
//!
//! Se invoca `office-convert.ps1` con PowerShell (`-ExecutionPolicy Bypass` solo para ese
//! proceso; no se toca la política del sistema). El script va embebido y se escribe en el
//! temporal de cada tarea. Office no admite conversiones concurrentes por COM: el motor las
//! serializa con un `Mutex`.
//!
//! Limitación conocida: Microsoft Office, cuando es el motor activo, puede descargar contenido
//! remoto (p. ej. campos `INCLUDEPICTURE`, o vínculos en formatos que no sean OOXML). Se mitiga
//! abriendo en solo lectura, sin actualizar vínculos (`UpdateLinks=0`), con macros desactivadas
//! (`AutomationSecurity=3`) y, en OOXML, entregando a Office una copia sin relaciones externas
//! (plantilla adjunta, imágenes vinculadas…; ver `remote`). LibreOffice no tiene este problema
//! (rechaza HTML y no sigue vínculos).

use crate::license::{LicenseProbe, OfficeLicense, SystemLicense, locate_office_root};
use crate::proc::{Outcome, run_capture};
use crate::sniff;
use sp_convert::{Availability, ConversionEngine, ConvertRequest, EngineId, Format};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace, create_output};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SCRIPT: &str = include_str!("../scripts/office-convert.ps1");
/// Vigencia del resultado del sondeo guardado en disco.
const PROBE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const PROBE_FILE: &str = "office-probe.json";
/// Tiempo máximo de la conversión de prueba (arranque en frío de Office incluido).
const PROBE_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, PartialEq, Eq)]
enum App {
    Word,
    Excel,
    PowerPoint,
}

impl App {
    fn name(self) -> &'static str {
        match self {
            App::Word => "Word",
            App::Excel => "Excel",
            App::PowerPoint => "PowerPoint",
        }
    }
    fn image(self) -> &'static str {
        match self {
            App::Word => "WINWORD.EXE",
            App::Excel => "EXCEL.EXE",
            App::PowerPoint => "POWERPNT.EXE",
        }
    }
}

fn app_for(from: Format, to: Format) -> Option<App> {
    match (from, to) {
        (Format::Doc | Format::Docx | Format::Odt | Format::Rtf | Format::Txt, Format::Pdf)
        | (Format::Pdf, Format::Docx) => Some(App::Word),
        (Format::Xls | Format::Xlsx | Format::Ods | Format::Csv, Format::Pdf) => Some(App::Excel),
        (Format::Ppt | Format::Pptx | Format::Odp, Format::Pdf) => Some(App::PowerPoint),
        _ => None,
    }
}

/// Una invocación de `office-convert.ps1`.
#[derive(Clone, Copy)]
struct Job<'a> {
    app: App,
    input: &'a Path,
    from: Format,
    to: Format,
    output: &'a Path,
    ctx: Option<&'a JobCtx>,
    timeout: Duration,
}

/// Motor de conversión con Microsoft Office instalado y con licencia activa.
pub struct MsOfficeEngine {
    root: Option<PathBuf>,
    license: Arc<dyn LicenseProbe>,
    cache_dir: Option<PathBuf>,
    timeout: Duration,
    work_root: Option<PathBuf>,
    /// Una conversión de Office a la vez (COM no es concurrente). También la toma la conversión
    /// de prueba del sondeo. Orden de candados fijo: `probe_lock` y luego `run_lock`.
    run_lock: Mutex<()>,
    /// Un sondeo a la vez (el de la licencia puede tardar).
    probe_lock: Mutex<()>,
    /// Último resultado en memoria: evita repetir OSPP por cada par del registro.
    memo: Mutex<Option<Memo>>,
    /// Sube con cada invalidación: un sondeo que empezó antes no puede escribir su resultado.
    generation: AtomicU64,
    /// El `Ready` en memoria vino de `office-probe.json` (de otra sesión), no de un sondeo de
    /// ahora: la licencia puede haber caducado desde entonces (ver `recheck_license`).
    ready_from_disk: AtomicBool,
    /// Sustituye la conversión de prueba (solo pruebas; así no se arranca Office).
    probe_runner: Option<ProbeRunner>,
}

type ProbeRunner = Arc<dyn Fn() -> SpResult<()> + Send + Sync>;

struct Memo {
    value: Availability,
    /// `None`: vale hasta que se invalide o se fuerce un sondeo.
    expires: Option<Instant>,
}

/// Vigencia en memoria de un resultado `Unknown` (OSPP sin salida utilizable).
const UNKNOWN_MEMO_TTL: Duration = Duration::from_secs(10 * 60);
/// Vigencia en memoria de un `Failed` (no se guarda en disco).
const FAILED_MEMO_TTL: Duration = Duration::from_secs(3600);

impl MsOfficeEngine {
    /// Detecta Office en el equipo. `cache_dir` es la carpeta de configuración de la app
    /// (`office-probe.json`); `None` desactiva la caché.
    pub fn detect(cache_dir: Option<PathBuf>) -> Self {
        Self::new(locate_office_root(), cache_dir, Arc::new(SystemLicense))
    }

    /// `root`: carpeta `Office16` (o `None` si no hay Office). `license` decide si está activo.
    pub fn new(
        root: Option<PathBuf>,
        cache_dir: Option<PathBuf>,
        license: Arc<dyn LicenseProbe>,
    ) -> Self {
        Self {
            root,
            license,
            cache_dir,
            timeout: crate::DEFAULT_TIMEOUT,
            work_root: None,
            run_lock: Mutex::new(()),
            probe_lock: Mutex::new(()),
            memo: Mutex::new(None),
            generation: AtomicU64::new(0),
            ready_from_disk: AtomicBool::new(false),
            probe_runner: None,
        }
    }

    /// Solo pruebas: sustituye la conversión de prueba del sondeo.
    #[doc(hidden)]
    #[must_use]
    pub fn with_probe_runner(mut self, f: ProbeRunner) -> Self {
        self.probe_runner = Some(f);
        self
    }

    /// Solo pruebas: retiene el candado de conversiones.
    #[doc(hidden)]
    pub fn hold_run_lock_for_test(&self) -> MutexGuard<'_, ()> {
        self.run_lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tiempo límite por conversión (si la tarea trae `options.timeout_sec`, manda ése).
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Carpeta de los temporales de cada conversión (por defecto, la del sistema).
    #[must_use]
    pub fn with_work_root(mut self, root: &Path) -> Self {
        self.work_root = Some(root.to_path_buf());
        self
    }

    /// Descarta el sondeo guardado: el siguiente `probe()` vuelve a comprobar licencia y
    /// conversión (p. ej. el usuario acaba de activar Office y pulsa «Volver a detectar»).
    pub fn invalidate_cache(&self) {
        // Primero la generación: un sondeo en curso ya no podrá escribir su resultado.
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.memo.lock().unwrap_or_else(PoisonError::into_inner) = None;
        if let Some(dir) = &self.cache_dir {
            let _ = std::fs::remove_file(dir.join(PROBE_FILE));
        }
    }

    /// Sondea de nuevo ignorando la memoria y el archivo, y sobrescribe ambos con el resultado
    /// (botón «Volver a detectar»). Espera a un sondeo en curso: el forzado siempre queda el último.
    pub fn probe_forced(&self) -> Availability {
        self.probe_impl(true)
    }

    fn memo_get(&self) -> Option<Availability> {
        let memo = self.memo.lock().unwrap_or_else(PoisonError::into_inner);
        let m = memo.as_ref()?;
        m.expires
            .is_none_or(|t| Instant::now() < t)
            .then(|| m.value.clone())
    }

    fn memo_set(&self, value: &Availability, expires: Option<Instant>) {
        *self.memo.lock().unwrap_or_else(PoisonError::into_inner) = Some(Memo {
            value: value.clone(),
            expires,
        });
    }

    fn probe_impl(&self, force: bool) -> Availability {
        let Some(root) = &self.root else {
            return Availability::Missing("Microsoft Office".into());
        };
        let winword = root.join("WINWORD.EXE");
        if !winword.is_file() {
            return Availability::Missing("Microsoft Office".into());
        }
        if !force && let Some(a) = self.memo_get() {
            return a;
        }
        let version = file_version(&winword);
        let Ok(_guard) = self.lock(&self.probe_lock, None) else {
            return Availability::Failed("sondeo ocupado".into());
        };
        // Tras esperar el candado otro sondeo pudo dejar ya el resultado.
        if !force {
            if let Some(a) = self.memo_get() {
                return a;
            }
            if let Some(cached) = self.read_cache(&version) {
                self.memo_set(&cached, None);
                self.ready_from_disk
                    .store(cached == Availability::Ready, Ordering::SeqCst);
                return cached;
            }
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let (availability, persist, ttl) = self.probe_uncached();
        self.ready_from_disk.store(false, Ordering::SeqCst);
        // Si se invalidó mientras sondeaba, este resultado es viejo: se devuelve pero no se guarda.
        if self.generation.load(Ordering::SeqCst) == generation {
            self.memo_set(&availability, ttl.map(|t| Instant::now() + t));
            if persist {
                self.write_cache(&version, &availability);
            } else if force {
                // El forzado sustituye lo guardado también cuando su resultado no se persiste.
                if let Some(dir) = &self.cache_dir {
                    let _ = std::fs::remove_file(dir.join(PROBE_FILE));
                }
            }
        }
        availability
    }

    /// Si el `Ready` actual salió de la caché en disco, vuelve a comprobar solo la licencia
    /// (OSPP, sin conversión de prueba). Si ya no está activa, el motor pasa a `Unlicensed` en
    /// memoria y en disco y devuelve `true` (el registro debe refrescarse). Pensado para el
    /// arranque, en segundo plano, después del primer sondeo.
    pub fn recheck_license(&self) -> bool {
        if !self.ready_from_disk.load(Ordering::SeqCst)
            || self.memo_get() != Some(Availability::Ready)
        {
            return false;
        }
        let Some(winword) = self.root.as_ref().map(|r| r.join("WINWORD.EXE")) else {
            return false;
        };
        let Ok(_guard) = self.lock(&self.probe_lock, None) else {
            return false;
        };
        // Otro sondeo pudo sustituir el resultado mientras se esperaba el candado.
        if !self.ready_from_disk.swap(false, Ordering::SeqCst) {
            return false;
        }
        let generation = self.generation.load(Ordering::SeqCst);
        // Un «Unknown» (OSPP sin respuesta clara) no tumba un Ready comprobado antes.
        if self.license.license() != OfficeLicense::Inactive
            || self.generation.load(Ordering::SeqCst) != generation
        {
            return false;
        }
        self.memo_set(&Availability::Unlicensed, None);
        self.write_cache(&file_version(&winword), &Availability::Unlicensed);
        true
    }

    fn workspace(&self) -> SpResult<TempWorkspace> {
        match &self.work_root {
            Some(root) => TempWorkspace::new_in(root, "sp-office"),
            None => TempWorkspace::new("sp-office"),
        }
    }

    fn lock<'a>(&self, m: &'a Mutex<()>, ctx: Option<&JobCtx>) -> SpResult<MutexGuard<'a, ()>> {
        loop {
            match m.try_lock() {
                Ok(g) => return Ok(g),
                Err(TryLockError::Poisoned(p)) => return Ok(p.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    if let Some(ctx) = ctx {
                        ctx.check()?;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }

    /// Convierte `input` en `output` con la aplicación de Office que toque. Sin tocar `output`
    /// más que para crearlo; devuelve el error ya traducido.
    fn run_conversion(job: &Job<'_>, ws: &TempWorkspace) -> SpResult<()> {
        let Job {
            app,
            input,
            from,
            to,
            output,
            ctx,
            timeout,
        } = *job;
        let script = ws.path().join("office-convert.ps1");
        std::fs::write(&script, SCRIPT)?;
        let args: Vec<OsString> = vec![
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-ExecutionPolicy".into(),
            "Bypass".into(),
            "-File".into(),
            script.into(),
            "-InputPath".into(),
            input.into(),
            "-OutputPath".into(),
            output.into(),
            "-App".into(),
            app.name().into(),
            "-To".into(),
            to.extension().into(),
        ];
        let run = run_capture(&powershell(), &args, ctx, timeout, Some(app.image()));
        let stderr_tail = run.stderr_tail;
        let code = run.result?;
        let produced = std::fs::metadata(output).is_ok_and(|m| m.len() > 0);
        match code {
            0 if produced => Ok(()),
            2 => Err(SpError::new(ErrorCode::Password)),
            3 => Err(SpError::with_detail(
                ErrorCode::CorruptPdf,
                "el archivo no es un documento válido",
            )),
            code => {
                if sniff::is_encrypted(input, from) {
                    Err(SpError::new(ErrorCode::Password))
                } else if sniff::is_corrupt(input, from) {
                    Err(SpError::with_detail(
                        ErrorCode::CorruptPdf,
                        "el archivo no es un documento válido",
                    ))
                } else {
                    Err(SpError::with_detail(
                        ErrorCode::EngineFailed,
                        if stderr_tail.is_empty() {
                            format!("Office terminó con código {code}")
                        } else {
                            format!("Office terminó con código {code}: {stderr_tail}")
                        },
                    ))
                }
            }
        }
    }

    /// Conversión de prueba de un `.docx` mínimo con Word.
    fn probe_conversion(&self) -> SpResult<()> {
        // La prueba maneja Word como cualquier conversión: no puede solaparse con otra.
        let _serial = self.lock(&self.run_lock, None)?;
        if let Some(runner) = &self.probe_runner {
            return runner();
        }
        let ws = self.workspace()?;
        let input = ws.path().join("prueba.docx");
        write_sample_docx(&input)?;
        let output = ws.path().join("prueba.pdf");
        let job = Job {
            app: App::Word,
            input: &input,
            from: Format::Docx,
            to: Format::Pdf,
            output: &output,
            ctx: None,
            timeout: PROBE_TIMEOUT,
        };
        Self::run_conversion(&job, &ws)?;
        let mut head = [0u8; 4];
        let ok = std::fs::File::open(&output)
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
            .is_ok()
            && &head == b"%PDF";
        if ok {
            Ok(())
        } else {
            Err(SpError::with_detail(
                ErrorCode::EngineFailed,
                "la conversión de prueba no generó un PDF",
            ))
        }
    }

    /// Resultado, si se guarda en disco y cuánto vale en memoria (`None` = hasta invalidar).
    fn probe_uncached(&self) -> (Availability, bool, Option<Duration>) {
        // Primero la licencia; solo si está activa se arranca Office para la prueba.
        match self.license.license() {
            OfficeLicense::Active => {}
            OfficeLicense::Inactive => return (Availability::Unlicensed, true, None),
            // Sin poder determinarla se trata como sin licencia, sin guardarla y con memoria corta.
            OfficeLicense::Unknown => {
                return (Availability::Unlicensed, false, Some(UNKNOWN_MEMO_TTL));
            }
        }
        match self.probe_conversion() {
            Ok(()) => (Availability::Ready, true, None),
            // Un fallo puede ser pasajero: solo en memoria y con caducidad corta.
            Err(e) => (
                Availability::Failed(e.detail.unwrap_or_else(|| format!("{:?}", e.code))),
                false,
                Some(FAILED_MEMO_TTL),
            ),
        }
    }
}

fn powershell() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("powershell.exe"))
}

/// Ejecuta un script de PowerShell como lo hace el motor (Job Object, cancelación, tiempo
/// límite y muerte del PID `SPPID:` declarado si su imagen es `kill_image`). Solo para pruebas.
/// Devuelve `(resultado, PID declarado, ¿se mató?)`.
#[doc(hidden)]
pub fn run_script_for_test(
    script: &Path,
    ctx: &JobCtx,
    timeout: Duration,
    kill_image: &str,
) -> (SpResult<i32>, Option<u32>, bool) {
    let args: Vec<OsString> = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-File".into(),
        script.into(),
    ];
    let Outcome {
        result,
        declared_pid,
        killed_declared,
        ..
    } = run_capture(&powershell(), &args, Some(ctx), timeout, Some(kill_image));
    (result, declared_pid, killed_declared)
}

/// Detalle visible cuando un archivo con pinta de HTML no se entrega a Office. Los formatos de
/// texto plano sí los imprime LibreOffice como texto, así que ahí no se sugiere «página web».
fn html_rejection_detail(from: Format) -> &'static str {
    if matches!(from, Format::Txt | Format::Csv | Format::Tsv) {
        "Office no puede convertir este texto con seguridad; prueba con LibreOffice."
    } else {
        "El archivo contiene HTML; conviértelo como página web"
    }
}

/// ¿Hay que entregar a Office una copia sin relaciones externas? OOXML por extensión, o un
/// paquete OOXML (empieza por `PK`) renombrado a `.doc`/`.xls`/`.ppt`.
fn needs_rels_strip(from: Format, input: &Path) -> bool {
    if matches!(from, Format::Docx | Format::Xlsx | Format::Pptx) {
        return true;
    }
    if !matches!(from, Format::Doc | Format::Xls | Format::Ppt) {
        return false;
    }
    let mut magic = [0u8; 2];
    std::fs::File::open(input)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic))
        .is_ok()
        && magic == *b"PK"
}

/// La app empieza sin detectar Office, incluso si existe un sondeo guardado.
/// Cada uso conserva un permiso de lectura. Desactivar espera al último uso y
/// descarta el motor, también para referencias antiguas del registro.
#[derive(Default)]
pub struct SessionOffice(std::sync::RwLock<Option<MsOfficeEngine>>);

impl SessionOffice {
    pub fn enabled(&self) -> bool {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    pub fn set_enabled(&self, enabled: bool) {
        let mut slot = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if enabled != slot.is_some() {
            // No reutilizar una licencia en disco de otra sesión.
            *slot = enabled.then(|| MsOfficeEngine::detect(None));
        }
    }

    pub fn refresh_if_enabled(&self) {
        if let Some(engine) = self
            .0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            engine.probe_forced();
        }
    }
}

impl ConversionEngine for SessionOffice {
    fn id(&self) -> EngineId {
        EngineId::MsOffice
    }

    fn supports(&self, from: Format, to: Format) -> bool {
        app_for(from, to).is_some()
    }

    fn probe(&self) -> Availability {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or_else(
                || Availability::Missing("Office desactivado".into()),
                ConversionEngine::probe,
            )
    }

    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .ok_or_else(|| {
                SpError::with_user_detail(
                    ErrorCode::EngineUnavailable,
                    "Activa Microsoft Office en Ajustes para usar este motor.",
                )
            })?
            .convert(req, ctx)
    }
}

#[test]
fn office_requires_consent_for_each_session() {
    let engine = SessionOffice::default();
    assert!(!engine.enabled());
    engine.refresh_if_enabled();
    assert!(matches!(engine.probe(), Availability::Missing(_)));
    engine.set_enabled(true);
    assert!(engine.enabled());
    engine.set_enabled(false);
    assert!(!engine.enabled());
    let ctx = JobCtx::for_test(sp_core::CancelToken::new());
    let request = ConvertRequest {
        input: "sin-abrir.pdf".into(),
        from: Format::Pdf,
        to: Format::Docx,
        options: serde_json::Value::Null,
        output: sp_core::OutputTarget::NextToInput,
    };
    assert_eq!(
        engine.convert(&request, &ctx).map_err(|e| e.code),
        Err(ErrorCode::EngineUnavailable)
    );
    assert!(matches!(engine.probe(), Availability::Missing(_)));
}

impl ConversionEngine for MsOfficeEngine {
    fn id(&self) -> EngineId {
        EngineId::MsOffice
    }

    fn supports(&self, from: Format, to: Format) -> bool {
        app_for(from, to).is_some()
    }

    fn probe(&self) -> Availability {
        self.probe_impl(false)
    }

    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        ctx.check()?;
        let Some(app) = app_for(req.from, req.to) else {
            return Err(SpError::with_detail(
                ErrorCode::Unsupported,
                "conversión no soportada por Microsoft Office",
            ));
        };
        if !self
            .root
            .as_ref()
            .is_some_and(|r| r.join("WINWORD.EXE").is_file())
        {
            return Err(SpError::with_user_detail(
                ErrorCode::EngineUnavailable,
                "Microsoft Office no está instalado",
            ));
        }
        if sniff::is_encrypted(&req.input, req.from) {
            return Err(SpError::new(ErrorCode::Password));
        }
        // Word y Excel abren HTML (y pueden descargar contenido remoto): no se les entrega.
        if sp_convert::looks_like_html(&sp_convert::html_head(&req.input)) {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                html_rejection_detail(req.from),
            ));
        }

        let _serial = self.lock(&self.run_lock, Some(ctx))?;
        ctx.check()?;
        let ws = self.workspace()?;
        let in_dir = ws.path().join("in");
        let out_dir = ws.path().join("out");
        std::fs::create_dir(&in_dir)?;
        std::fs::create_dir(&out_dir)?;
        let safe_input = in_dir.join(format!("entrada.{}", req.from.extension()));
        if needs_rels_strip(req.from, &req.input) {
            // Sin plantilla adjunta, imágenes vinculadas ni otras referencias externas.
            crate::remote::copy_without_remote_refs(&req.input, &safe_input)?;
        } else {
            std::fs::copy(&req.input, &safe_input)?;
        }
        let produced = out_dir.join(format!("salida.{}", req.to.extension()));

        ctx.progress(0.1, "convirtiendo con Microsoft Office");
        let timeout = req
            .options
            .get("timeout_sec")
            .and_then(serde_json::Value::as_u64)
            .map_or(self.timeout, |s| Duration::from_secs(s.max(1)));
        let job = Job {
            app,
            input: &safe_input,
            from: req.from,
            to: req.to,
            output: &produced,
            ctx: Some(ctx),
            timeout,
        };
        Self::run_conversion(&job, &ws)?;

        ctx.check()?;
        ctx.progress(0.9, "guardando");
        let (path, mut file) =
            create_output(&req.input, "-convertido", req.to.extension(), &req.output)?;
        let copied = std::fs::File::open(&produced)
            .and_then(|mut src| std::io::copy(&mut src, &mut file))
            .and_then(|_| file.flush());
        if let Err(e) = copied {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(e.into());
        }
        Ok(vec![path])
    }
}

// ---- caché del sondeo -----------------------------------------------------------------------

impl MsOfficeEngine {
    fn read_cache(&self, version: &str) -> Option<Availability> {
        let path = self.cache_dir.as_ref()?.join(PROBE_FILE);
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        if v.get("version")?.as_str()? != version {
            return None;
        }
        let at = v.get("checked_at")?.as_u64()?;
        let age = now_secs().checked_sub(at)?;
        if age > PROBE_TTL.as_secs() {
            return None;
        }
        match v.get("result")?.as_str()? {
            "ready" => Some(Availability::Ready),
            "unlicensed" => Some(Availability::Unlicensed),
            // Los `failed` ya no se escriben; si queda uno antiguo se ignora.
            _ => None,
        }
    }

    fn write_cache(&self, version: &str, a: &Availability) {
        let Some(dir) = &self.cache_dir else { return };
        let (result, detail) = match a {
            Availability::Ready => ("ready", String::new()),
            Availability::Unlicensed => ("unlicensed", String::new()),
            // Un fallo no se guarda en disco (puede ser pasajero).
            Availability::Failed(_) => return,
            Availability::Missing(_) => return,
        };
        let json = serde_json::json!({
            "version": version,
            "checked_at": now_secs(),
            "result": result,
            "detail": detail,
        });
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join(PROBE_FILE), json.to_string());
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Versión del archivo (`16.0.20625.20000`); si no se puede leer, tamaño y fecha de modificación.
fn file_version(path: &Path) -> String {
    version_resource(path).unwrap_or_else(|| {
        std::fs::metadata(path)
            .map(|m| {
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                format!("{}-{mtime}", m.len())
            })
            .unwrap_or_default()
    })
}

#[cfg(windows)]
fn version_resource(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` termina en NUL; el búfer tiene el tamaño que pidió la API; el puntero que
    // devuelve `VerQueryValueW` apunta dentro de ese búfer, vivo durante el uso.
    unsafe {
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let sub: Vec<u16> = "\\".encode_utf16().chain(Some(0)).collect();
        let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(
            buf.as_ptr().cast(),
            sub.as_ptr(),
            &raw mut ptr,
            &raw mut len,
        ) == 0
            || ptr.is_null()
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let info = &*ptr.cast::<VS_FIXEDFILEINFO>();
        Some(format!(
            "{}.{}.{}.{}",
            info.dwFileVersionMS >> 16,
            info.dwFileVersionMS & 0xFFFF,
            info.dwFileVersionLS >> 16,
            info.dwFileVersionLS & 0xFFFF
        ))
    }
}

/// `.docx` mínimo con el texto «Seraphin prueba docx».
fn write_sample_docx(path: &Path) -> SpResult<()> {
    use zip::write::SimpleFileOptions;
    let file = std::fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    let parts: [(&str, &str); 3] = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Seraphin prueba docx</w:t></w:r></w:p></w:body></w:document>"#,
        ),
    ];
    let zerr = |e: zip::result::ZipError| SpError::with_detail(ErrorCode::Io, e.to_string());
    for (name, body) in parts {
        zip.start_file(name, opts).map_err(zerr)?;
        zip.write_all(body.as_bytes())?;
    }
    zip.finish().map_err(zerr)?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn sample_docx_is_a_valid_zip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.docx");
        write_sample_docx(&p).unwrap();
        let z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        assert_eq!(z.len(), 3);
    }

    #[test]
    fn supports_matches_the_brief() {
        let e = MsOfficeEngine::new(None, None, Arc::new(SystemLicense));
        assert!(e.supports(Format::Docx, Format::Pdf));
        assert!(e.supports(Format::Csv, Format::Pdf));
        assert!(e.supports(Format::Odp, Format::Pdf));
        assert!(e.supports(Format::Pdf, Format::Docx));
        assert!(!e.supports(Format::Pdf, Format::Pptx));
        assert!(!e.supports(Format::Html, Format::Pdf));
    }

    #[test]
    fn rels_strip_applies_to_ooxml_and_renamed_packages() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("a.doc");
        std::fs::write(&zip, b"PKresto").unwrap();
        assert!(needs_rels_strip(Format::Doc, &zip));
        assert!(needs_rels_strip(Format::Docx, &zip));
        let cfb = dir.path().join("b.xls");
        std::fs::write(&cfb, [0xD0, 0xCF, 0x11, 0xE0]).unwrap();
        assert!(!needs_rels_strip(Format::Xls, &cfb));
        assert!(!needs_rels_strip(
            Format::Doc,
            &dir.path().join("no-existe.doc")
        ));
        assert!(!needs_rels_strip(Format::Odt, &zip));
    }

    #[test]
    fn html_rejection_message_depends_on_format() {
        for f in [Format::Txt, Format::Csv, Format::Tsv] {
            assert_eq!(
                html_rejection_detail(f),
                "Office no puede convertir este texto con seguridad; prueba con LibreOffice."
            );
        }
        assert!(html_rejection_detail(Format::Docx).contains("página web"));
    }
}
