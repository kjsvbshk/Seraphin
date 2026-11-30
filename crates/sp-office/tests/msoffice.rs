// Microsoft Office (COM, OSPP) solo existe en Windows.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]

//! Motor Microsoft Office. Las pruebas que conducen Office de verdad (conversiones) solo se
//! ejecutan si `office_license() == Active`; en un equipo sin licencia activa se saltan y Office
//! no se arranca nunca. El resto usa un `LicenseProbe` falso y procesos señuelo.

use sp_convert::{
    Availability, ConversionEngine, ConvertRequest, EngineId, EngineMode, Expect, Format,
    PdfInspector, Registry, validate_output,
};
use sp_core::{CancelToken, ErrorCode, JobCtx, OutputTarget};
use sp_office::{
    LibreOfficeEngine, LicenseProbe, MsOfficeEngine, OfficeLicense, SystemLicense, locate_soffice,
    office_license, run_script_for_test,
};
use sp_pdf::test_service;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Fake(OfficeLicense, AtomicUsize);

impl Fake {
    fn new(l: OfficeLicense) -> Arc<Self> {
        Arc::new(Self(l, AtomicUsize::new(0)))
    }
}

impl LicenseProbe for Fake {
    fn license(&self) -> OfficeLicense {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0
    }
}

/// Carpeta `Office16` falsa: solo necesita un `WINWORD.EXE` (nunca se ejecuta).
fn fake_root(dir: &Path) -> PathBuf {
    let root = dir.join("Office16");
    std::fs::create_dir_all(&root).unwrap();
    if !root.join("WINWORD.EXE").exists() {
        std::fs::write(root.join("WINWORD.EXE"), b"x").unwrap();
    }
    root
}

fn engine(lic: &Arc<Fake>, dir: &Path) -> MsOfficeEngine {
    MsOfficeEngine::new(
        Some(fake_root(dir)),
        Some(dir.join("config")),
        Arc::clone(lic) as Arc<dyn LicenseProbe>,
    )
}

fn calls(l: &Arc<Fake>) -> usize {
    l.1.load(Ordering::SeqCst)
}

/// Licencia real, calculada una sola vez (la consulta tarda unos segundos).
fn real_license() -> OfficeLicense {
    static L: OnceLock<OfficeLicense> = OnceLock::new();
    *L.get_or_init(office_license)
}

#[test]
fn inactive_license_probes_unlicensed_without_launching_office() {
    let dir = tempfile::tempdir().unwrap();
    let lic = Fake::new(OfficeLicense::Inactive);
    let e = engine(&lic, dir.path());
    // Si hubiera arrancado Word, el `WINWORD.EXE` falso habría dado `Failed`.
    assert_eq!(e.probe(), Availability::Unlicensed);
    assert_eq!(calls(&lic), 1);
}

#[test]
fn missing_office_is_missing() {
    let e = MsOfficeEngine::new(None, None, Fake::new(OfficeLicense::Active));
    assert!(matches!(e.probe(), Availability::Missing(_)));
    let dir = tempfile::tempdir().unwrap();
    let e = MsOfficeEngine::new(
        Some(dir.path().join("no-existe")),
        None,
        Fake::new(OfficeLicense::Active),
    );
    assert!(matches!(e.probe(), Availability::Missing(_)));
}

#[test]
fn unknown_license_is_unlicensed_and_not_cached() {
    let dir = tempfile::tempdir().unwrap();
    let lic = Fake::new(OfficeLicense::Unknown);
    let e = engine(&lic, dir.path());
    assert_eq!(e.probe(), Availability::Unlicensed);
    assert_eq!(e.probe(), Availability::Unlicensed);
    assert_eq!(calls(&lic), 1, "Unknown se recuerda solo en memoria");
    assert!(!dir.path().join("config/office-probe.json").exists());
    assert_eq!(e.probe_forced(), Availability::Unlicensed);
    assert_eq!(calls(&lic), 2, "el forzado vuelve a comprobar");
}

#[test]
fn probe_result_is_cached_by_version_for_seven_days() {
    let dir = tempfile::tempdir().unwrap();
    let lic = Fake::new(OfficeLicense::Inactive);
    let e = engine(&lic, dir.path());
    assert_eq!(e.probe(), Availability::Unlicensed);
    assert_eq!(e.probe(), Availability::Unlicensed);
    assert_eq!(calls(&lic), 1, "segunda lectura desde la caché");
    let cache = dir.path().join("config/office-probe.json");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&cache).unwrap()).unwrap();
    assert_eq!(v["result"], "unlicensed");
    assert!(v["version"].as_str().is_some_and(|s| !s.is_empty()));

    // Otro motor (otro arranque de la app) con la misma versión reutiliza el archivo.
    let lic2 = Fake::new(OfficeLicense::Inactive);
    assert_eq!(engine(&lic2, dir.path()).probe(), Availability::Unlicensed);
    assert_eq!(calls(&lic2), 0);

    // Cambia la versión de WINWORD.EXE -> se vuelve a sondear.
    let lic3 = Fake::new(OfficeLicense::Inactive);
    let e3 = engine(&lic3, dir.path());
    std::fs::write(dir.path().join("Office16/WINWORD.EXE"), b"otra version").unwrap();
    assert_eq!(e3.probe(), Availability::Unlicensed);
    assert_eq!(calls(&lic3), 1);

    // Más de 7 días -> se vuelve a sondear.
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&cache).unwrap()).unwrap();
    v["checked_at"] = serde_json::json!(1_000_000u64);
    std::fs::write(&cache, v.to_string()).unwrap();
    let lic4 = Fake::new(OfficeLicense::Inactive);
    assert_eq!(engine(&lic4, dir.path()).probe(), Availability::Unlicensed);
    assert_eq!(calls(&lic4), 1);

    // `invalidate_cache` fuerza la siguiente comprobación.
    let lic5 = Fake::new(OfficeLicense::Inactive);
    let e5 = engine(&lic5, dir.path());
    e5.invalidate_cache();
    assert_eq!(e5.probe(), Availability::Unlicensed);
    assert_eq!(calls(&lic5), 1);
}

fn libreoffice_stub(dir: &Path) -> LibreOfficeEngine {
    let real = locate_soffice(Some(&workspace().join("vendor")));
    let path = real.unwrap_or_else(|| {
        let p = dir.join("soffice.com");
        std::fs::write(&p, b"x").unwrap();
        p
    });
    LibreOfficeEngine::new(Some(path))
}

#[test]
fn registry_auto_skips_unlicensed_office_and_explicit_mode_fails_helpfully() {
    let dir = tempfile::tempdir().unwrap();
    let mut reg = Registry::new();
    reg.register(Arc::new(libreoffice_stub(dir.path())));
    reg.register(Arc::new(engine(
        &Fake::new(OfficeLicense::Inactive),
        dir.path(),
    )));
    let auto = reg
        .select(Format::Docx, Format::Pdf, EngineMode::Auto)
        .unwrap();
    assert_eq!(auto.id(), EngineId::LibreOffice);

    let err = reg
        .select(Format::Docx, Format::Pdf, EngineMode::MsOffice)
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::EngineUnavailable);
    let d = err.detail.unwrap();
    assert!(d.contains("LibreOffice") && d.contains("Ajustes"), "{d}");
}

#[test]
fn registry_with_real_license_probe_on_this_machine() {
    let dir = tempfile::tempdir().unwrap();
    let mut reg = Registry::new();
    reg.register(Arc::new(libreoffice_stub(dir.path())));
    // Licencia real del equipo (sin caché en disco).
    reg.register(Arc::new(MsOfficeEngine::new(
        sp_office::locate_office_root(),
        None,
        Arc::new(SystemLicense),
    )));
    let picked = reg
        .select(Format::Docx, Format::Pdf, EngineMode::Auto)
        .unwrap();
    if real_license() == OfficeLicense::Active {
        eprintln!("Office con licencia activa: Auto puede elegir MsOffice");
    } else {
        assert_eq!(picked.id(), EngineId::LibreOffice);
    }
}

#[test]
fn html_input_is_refused_before_touching_office() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(&Fake::new(OfficeLicense::Active), dir.path());
    let input = dir.path().join("falso.doc");
    std::fs::write(
        &input,
        "<html><link rel=stylesheet href=http://127.0.0.1:9/x.css>",
    )
    .unwrap();
    let req = ConvertRequest {
        input,
        from: Format::Doc,
        to: Format::Pdf,
        options: serde_json::Value::Null,
        output: OutputTarget::NextToInput,
    };
    let err = e
        .convert(&req, &JobCtx::for_test(CancelToken::new()))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
}

// ---- cancelación: solo se mata el PID creado por la tarea -----------------------------------

fn spawn_ping() -> Child {
    Command::new("ping.exe")
        .args(["-n", "120", "127.0.0.1"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn alive(pid: u32) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

/// Script señuelo: lanza un `ping.exe` FUERA del Job (vía WMI, como DCOM lanza Office), declara su
/// PID con `SPPID:` y se queda esperando.
const DECOY: &str = r#"
$r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = 'ping.exe -n 120 127.0.0.1' }
[Console]::Out.WriteLine("SPPID:$($r.ProcessId)")
[Console]::Out.Flush()
Start-Sleep -Seconds 120
"#;

fn decoy_script(dir: &Path) -> PathBuf {
    let script = dir.join("decoy.ps1");
    std::fs::write(&script, DECOY).unwrap();
    script
}

fn cancel_after(secs: u64, cancel: &CancelToken) -> std::thread::JoinHandle<()> {
    let c = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(secs));
        c.cancel();
    })
}

#[test]
fn cancel_kills_only_the_process_the_task_declared() {
    let dir = tempfile::tempdir().unwrap();
    let script = decoy_script(dir.path());

    // «Office del usuario»: mismo nombre de imagen, no lo ha lanzado la tarea.
    let mut bystander = spawn_ping();

    let cancel = CancelToken::new();
    let ctx = JobCtx::for_test(cancel.clone());
    let canceller = cancel_after(6, &cancel);
    let t0 = Instant::now();
    let (result, declared, killed) =
        run_script_for_test(&script, &ctx, Duration::from_secs(60), "PING.EXE");
    canceller.join().unwrap();

    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    assert!(t0.elapsed() < Duration::from_secs(30));
    let pid = declared.expect("el señuelo declara su PID");
    assert!(killed, "se mató el PID declarado");
    assert!(!alive(pid), "el PID de la tarea ya no existe");
    assert!(
        bystander.try_wait().unwrap().is_none(),
        "el proceso del usuario sigue vivo"
    );
    let _ = bystander.kill();
    let _ = bystander.wait();
}

#[test]
fn declared_pid_with_a_different_image_is_not_killed() {
    let dir = tempfile::tempdir().unwrap();
    let script = decoy_script(dir.path());
    let cancel = CancelToken::new();
    let ctx = JobCtx::for_test(cancel.clone());
    let canceller = cancel_after(6, &cancel);
    // Se espera WINWORD.EXE pero el PID declarado es un ping: protege de PIDs reutilizados.
    let (result, declared, killed) =
        run_script_for_test(&script, &ctx, Duration::from_secs(60), "WINWORD.EXE");
    canceller.join().unwrap();
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    let pid = declared.unwrap();
    assert!(!killed);
    assert!(alive(pid));
    let _ = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output();
}

#[test]
fn timeout_kills_the_declared_process_too() {
    let dir = tempfile::tempdir().unwrap();
    let script = decoy_script(dir.path());
    let ctx = JobCtx::for_test(CancelToken::new());
    let (result, declared, killed) =
        run_script_for_test(&script, &ctx, Duration::from_secs(6), "PING.EXE");
    assert_eq!(result.unwrap_err().code, ErrorCode::Timeout);
    assert!(killed);
    assert!(!alive(declared.unwrap()));
}

#[test]
fn shipped_script_parses_and_exposes_the_documented_parameters() {
    let script = workspace().join("crates/sp-office/scripts/office-convert.ps1");
    let ps = format!(
        "$e=$null;$t=$null;$ast=[System.Management.Automation.Language.Parser]::ParseFile('{}',[ref]$t,[ref]$e);\
         if ($e.Count -ne 0) {{ exit 9 }}; \
         $n=($ast.ParamBlock.Parameters | ForEach-Object {{ $_.Name.VariablePath.UserPath }}) -join ',';\
         if ($n -ne 'InputPath,OutputPath,App,To') {{ Write-Output $n; exit 8 }}",
        script.display()
    );
    let st = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "código {st:?}");
}

// ---- conversiones reales: solo con licencia activa ------------------------------------------

fn licensed_engine() -> Option<MsOfficeEngine> {
    if real_license() != OfficeLicense::Active {
        require_or_skip("Office sin licencia activa");
        return None;
    }
    let e = MsOfficeEngine::detect(None);
    if e.probe() != Availability::Ready {
        require_or_skip("Office con licencia pero sondeo no Ready");
        return None;
    }
    Some(e)
}

fn page0_text(pdf: &Path) -> String {
    test_service()
        .open(pdf, None)
        .unwrap()
        .page_text(0)
        .unwrap()
}

fn request(input: PathBuf, to: Format) -> ConvertRequest {
    ConvertRequest {
        from: Format::from_path(&input).unwrap(),
        input,
        to,
        options: serde_json::Value::Null,
        output: OutputTarget::NextToInput,
    }
}

macro_rules! licensed_office_to_pdf {
    ($($name:ident: $ext:literal),+ $(,)?) => {$(
        #[test]
        fn $name() {
            let Some(e) = licensed_engine() else { return };
            let dir = tempfile::tempdir().unwrap();
            let input = dir.path().join(concat!("muestra.", $ext));
            std::fs::copy(
                workspace().join("tests/fixtures/office").join(concat!("muestra.", $ext)),
                &input,
            ).unwrap();
            let out = e
                .convert(&request(input, Format::Pdf), &JobCtx::for_test(CancelToken::new()))
                .unwrap();
            let svc = test_service();
            validate_output(&out, Expect::PdfPages(None), &svc as &dyn PdfInspector).unwrap();
            assert!(page0_text(&out[0]).contains(concat!("Seraphin prueba ", $ext)));
        }
    )+};
}

licensed_office_to_pdf!(licensed_docx: "docx", licensed_xlsx: "xlsx", licensed_pptx: "pptx");

/// Salto visible; con `SP_REQUIRE_OFFICE=1` la falta de Office con licencia es un fallo.
fn require_or_skip(why: &str) {
    assert!(
        std::env::var_os("SP_REQUIRE_OFFICE").is_none(),
        "SP_REQUIRE_OFFICE=1 pero: {why}"
    );
    eprintln!("SKIP (prueba con Office real omitida): {why}");
}

fn word_pids() -> Vec<u32> {
    let out = Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq WINWORD.EXE", "/FO", "CSV", "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split(',').nth(1))
        .filter_map(|p| p.trim_matches('"').parse().ok())
        .collect()
}

#[test]
fn licensed_cancel_leaves_a_preexisting_word_alone() {
    let Some(e) = licensed_engine() else { return };
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("muestra.docx");
    std::fs::copy(
        workspace().join("tests/fixtures/office/muestra.docx"),
        &input,
    )
    .unwrap();
    let before = word_pids();
    let cancel = CancelToken::new();
    let canceller = cancel_after(2, &cancel);
    let r = e.convert(&request(input, Format::Pdf), &JobCtx::for_test(cancel));
    canceller.join().unwrap();
    if let Err(err) = r {
        assert_eq!(err.code, ErrorCode::Cancelled);
    }
    for pid in before {
        assert!(alive(pid), "el Word que ya estaba abierto sigue vivo");
    }
}

#[test]
fn capabilities_report_each_engine_status() {
    let dir = tempfile::tempdir().unwrap();
    let mut reg = Registry::new();
    reg.register(Arc::new(libreoffice_stub(dir.path())));
    reg.register(Arc::new(engine(
        &Fake::new(OfficeLicense::Inactive),
        dir.path(),
    )));
    let caps = reg.capabilities();
    let by_id = |id: &str| caps.engines.iter().find(|e| e.id == id).unwrap();
    assert_eq!(by_id("libre_office").availability, "ready");
    assert_eq!(by_id("ms_office").availability, "unlicensed");
    // Office sin licencia no aparece como motor de ningún par.
    assert!(
        caps.pairs
            .iter()
            .all(|p| p.engine.as_deref() != Some("ms_office"))
    );
}

#[test]
fn encrypted_pdf_is_refused_with_password_without_launching_word() {
    // Con el `WINWORD.EXE` falso, llegar a sondear o a convertir daría otro error.
    let dir = tempfile::tempdir().unwrap();
    let lic = Fake::new(OfficeLicense::Active);
    let e = engine(&lic, dir.path());
    let req = ConvertRequest {
        input: workspace().join("tests/fixtures/protegido-123.pdf"),
        from: Format::Pdf,
        to: Format::Docx,
        options: serde_json::Value::Null,
        output: OutputTarget::Folder(dir.path().to_path_buf()),
    };
    let err = e
        .convert(&req, &JobCtx::for_test(CancelToken::new()))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Password);
    assert_eq!(calls(&lic), 0);
}
