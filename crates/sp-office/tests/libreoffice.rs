#![allow(clippy::unwrap_used)]

//! Motor LibreOffice contra el LibreOffice real (`vendor/libreoffice`, ver
//! `scripts/fetch-libreoffice.ps1`, o una instalación del sistema). Sin LibreOffice las pruebas
//! se saltan con un aviso, salvo con `SP_REQUIRE_LIBREOFFICE=1`, que las hace fallar.

use sp_convert::{
    ConversionEngine, ConvertRequest, EngineId, Expect, Format, PdfInspector, validate_output,
};
use sp_core::{CancelToken, ErrorCode, JobCtx, OutputTarget, SpResult};
use sp_office::{LibreOfficeEngine, locate_soffice};
use sp_pdf::test_service;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture(name: &str) -> PathBuf {
    workspace().join("tests/fixtures/office").join(name)
}

/// `locate_soffice` mirando primero `vendor/libreoffice` del repositorio.
fn soffice() -> Option<PathBuf> {
    let found = locate_soffice(Some(&workspace().join("vendor")));
    if found.is_none() {
        assert!(
            std::env::var_os("SP_REQUIRE_LIBREOFFICE").is_none(),
            "SP_REQUIRE_LIBREOFFICE=1 pero no hay LibreOffice (scripts/fetch-libreoffice.ps1)"
        );
        eprintln!("LibreOffice no encontrado");
    }
    found
}

struct Env {
    soffice: PathBuf,
    /// Entradas y salidas de la prueba.
    dir: tempfile::TempDir,
    /// Carpeta donde el motor crea sus temporales (debe quedar vacía al terminar).
    work: tempfile::TempDir,
}

fn env() -> Option<Env> {
    Some(Env {
        soffice: soffice()?,
        dir: tempfile::tempdir().unwrap(),
        work: tempfile::tempdir().unwrap(),
    })
}

impl Env {
    fn engine(&self) -> LibreOfficeEngine {
        LibreOfficeEngine::new(Some(self.soffice.clone())).with_work_root(self.work.path())
    }

    /// Copia el fixture a la carpeta de la prueba (la salida va junto a la entrada).
    fn input(&self, name: &str) -> PathBuf {
        let dst = self.dir.path().join(name);
        std::fs::copy(fixture(name), &dst).unwrap();
        dst
    }

    fn convert(
        &self,
        engine: &LibreOfficeEngine,
        input: &Path,
        to: Format,
    ) -> SpResult<Vec<PathBuf>> {
        self.convert_with(engine, input, to, &JobCtx::for_test(CancelToken::new()))
    }

    fn convert_with(
        &self,
        engine: &LibreOfficeEngine,
        input: &Path,
        to: Format,
        ctx: &JobCtx,
    ) -> SpResult<Vec<PathBuf>> {
        let req = ConvertRequest {
            input: input.to_path_buf(),
            from: Format::from_path(input).unwrap(),
            to,
            options: serde_json::Value::Null,
            output: OutputTarget::NextToInput,
        };
        engine.convert(&req, ctx)
    }

    fn work_is_empty(&self) -> bool {
        std::fs::read_dir(self.work.path())
            .unwrap()
            .next()
            .is_none()
    }
}

fn page0_text(pdf: &Path) -> String {
    let svc = test_service();
    let doc = svc.open(pdf, None).unwrap();
    doc.page_text(0).unwrap()
}

fn assert_valid_pdf(outputs: &[PathBuf]) {
    assert_eq!(outputs.len(), 1);
    let svc = test_service();
    validate_output(outputs, Expect::PdfPages(None), &svc as &dyn PdfInspector).unwrap();
}

macro_rules! office_to_pdf {
    ($($name:ident: $ext:literal),+ $(,)?) => {$(
        #[test]
        fn $name() {
            let Some(env) = env() else { return };
            let input = env.input(concat!("muestra.", $ext));
            let out = env.convert(&env.engine(), &input, Format::Pdf).unwrap();
            assert_valid_pdf(&out);
            let text = page0_text(&out[0]);
            assert!(
                text.contains(concat!("Seraphin prueba ", $ext)),
                "texto extraído: {text:?}"
            );
            assert_eq!(out[0].file_name().unwrap(), "muestra-convertido.pdf");
            assert!(env.work_is_empty(), "quedó un temporal");
        }
    )+};
}

office_to_pdf! {
    doc_to_pdf: "doc",
    docx_to_pdf: "docx",
    odt_to_pdf: "odt",
    rtf_to_pdf: "rtf",
    txt_to_pdf: "txt",
    xls_to_pdf: "xls",
    xlsx_to_pdf: "xlsx",
    ods_to_pdf: "ods",
    csv_to_pdf: "csv",
    tsv_to_pdf: "tsv",
    ppt_to_pdf: "ppt",
    pptx_to_pdf: "pptx",
    odp_to_pdf: "odp",
}

#[test]
fn csv_with_semicolons_and_accents_keeps_columns_and_text() {
    let Some(env) = env() else { return };
    for name in ["punto-y-coma.csv", "ansi-punto-y-coma.csv"] {
        let input = env.input(name);
        let out = env.convert(&env.engine(), &input, Format::Pdf).unwrap();
        assert_valid_pdf(&out);
        let text = page0_text(&out[0]);
        assert!(text.contains("Año"), "{name}: {text:?}");
        assert!(text.contains("Señal"), "{name}: {text:?}");
        // Dos columnas: «Año» y «Señal» no se funden en una sola celda.
        assert!(!text.contains("Año;Señal"), "{name}: {text:?}");
    }
}

#[test]
fn password_protected_docx_maps_to_password_quickly() {
    let Some(env) = env() else { return };
    let input = env.input("protegido.docx");
    let started = Instant::now();
    let err = env.convert(&env.engine(), &input, Format::Pdf).unwrap_err();
    assert_eq!(err.code, ErrorCode::Password, "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(30));
    // Nunca queda salida a medias junto a la entrada.
    assert!(!env.dir.path().join("protegido-convertido.pdf").exists());
}

#[test]
fn damaged_docx_fails_cleanly_without_hanging() {
    let Some(env) = env() else { return };
    let input = env.input("danado.docx");
    let started = Instant::now();
    let err = env.convert(&env.engine(), &input, Format::Pdf).unwrap_err();
    assert!(
        matches!(err.code, ErrorCode::CorruptPdf | ErrorCode::EngineFailed),
        "{err:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(60));
    assert!(env.work_is_empty());
    assert!(!env.dir.path().join("danado-convertido.pdf").exists());
}

#[test]
fn unreadable_best_effort_format_fails_cleanly() {
    // `muestra.pages` es sintético (solo contiene `QuickLook/Preview.pdf`): LibreOffice no puede
    // importarlo, y el motor debe devolver un error normal, no colgarse ni dejar archivos.
    let Some(env) = env() else { return };
    let input = env.input("muestra.pages");
    let err = env.convert(&env.engine(), &input, Format::Pdf).unwrap_err();
    assert!(
        matches!(err.code, ErrorCode::CorruptPdf | ErrorCode::EngineFailed),
        "{err:?}"
    );
    assert!(env.work_is_empty());
}

/// Un `soffice` del usuario (con su propio perfil y un puerto UNO abierto).
struct UserSoffice {
    child: Child,
    port: u16,
    _profile: tempfile::TempDir,
}

impl UserSoffice {
    fn start(soffice: &Path) -> Self {
        let profile = tempfile::tempdir().unwrap();
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let path = profile.path().to_string_lossy().replace('\\', "/");
        let url = format!(
            "-env:UserInstallation=file://{}{path}",
            if cfg!(windows) { "/" } else { "" }
        );
        let child = Command::new(soffice)
            .args([
                &url,
                "--headless",
                "--norestore",
                "--nolockcheck",
                "--nodefault",
                "--nologo",
                &format!("--accept=socket,host=127.0.0.1,port={port};urp;"),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let me = Self {
            child,
            port,
            _profile: profile,
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        while !me.listening() {
            assert!(
                Instant::now() < deadline,
                "el soffice del usuario no arrancó"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        me
    }

    fn listening(&self) -> bool {
        std::net::TcpStream::connect_timeout(
            &format!("127.0.0.1:{}", self.port).parse().unwrap(),
            Duration::from_millis(300),
        )
        .is_ok()
    }
}

impl Drop for UserSoffice {
    fn drop(&mut self) {
        // Windows: `/T` mata también `soffice.bin`. macOS: `soffice` es el propio proceso.
        #[cfg(windows)]
        let _ = Command::new("taskkill")
            .args(["/PID", &self.child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        #[cfg(not(windows))]
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn works_while_a_user_soffice_is_open_and_leaves_it_alive() {
    let Some(env) = env() else { return };
    let mut user = UserSoffice::start(&env.soffice);
    let input = env.input("muestra.docx");
    let out = env.convert(&env.engine(), &input, Format::Pdf).unwrap();
    assert_valid_pdf(&out);
    assert!(page0_text(&out[0]).contains("Seraphin prueba docx"));
    assert!(
        user.child.try_wait().unwrap().is_none(),
        "el soffice del usuario murió"
    );
    assert!(user.listening(), "el soffice del usuario dejó de escuchar");
}

/// Procesos `soffice.bin` cuya línea de órdenes menciona `needle` (la carpeta temporal única).
#[cfg(not(windows))]
fn soffice_bin_count(needle: &str) -> usize {
    // `pgrep -f` ve la línea de órdenes completa; se cuentan los soffice cuyo perfil contiene
    // `needle` (el propio pgrep no se cuenta: su línea lleva el patrón, pero -f lo excluye).
    let out = Command::new("pgrep")
        .args(["-f", "--", &format!("UserInstallation=file://.*{needle}")])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).lines().count()
}

#[cfg(windows)]
fn soffice_bin_count(needle: &str) -> usize {
    let script = format!(
        "@(Get-CimInstance Win32_Process -Filter \"Name='soffice.bin'\" | \
         Where-Object {{ $_.CommandLine -like '*{}*' }}).Count",
        needle.replace('\'', "''")
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

#[test]
fn cancel_kills_the_whole_process_tree_and_removes_the_temp_folder() {
    let Some(env) = env() else { return };
    let input = env.input("muestra.pptx");
    let token = CancelToken::new();
    let ctx = JobCtx::for_test(token.clone());
    // Control positivo: se cancela solo cuando ya hay un soffice.bin de esta conversión vivo.
    let needle = command_line_needle(env.work.path());
    let canceller = {
        let token = token.clone();
        let needle = needle.clone();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(60);
            let mut seen = false;
            while Instant::now() < deadline {
                if soffice_bin_count(&needle) > 0 {
                    seen = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            token.cancel();
            seen
        })
    };
    let started = Instant::now();
    let err = env
        .convert_with(&env.engine(), &input, Format::Pdf, &ctx)
        .unwrap_err();
    let seen = canceller.join().unwrap();
    assert!(
        seen,
        "nunca se vio el soffice.bin: la prueba no ejercita la muerte del árbol"
    );
    assert_eq!(err.code, ErrorCode::Cancelled, "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(70));
    assert_eq!(soffice_bin_count(&needle), 0, "quedó un soffice.bin");
    assert!(env.work_is_empty(), "quedó la carpeta temporal");
    assert!(!env.dir.path().join("muestra-convertido.pdf").exists());
}

#[test]
fn one_millisecond_timeout_reports_timeout() {
    let Some(env) = env() else { return };
    let input = env.input("muestra.docx");
    let engine = env.engine().with_timeout(Duration::from_millis(1));
    let err = env.convert(&engine, &input, Format::Pdf).unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout, "{err:?}");
    assert_eq!(soffice_bin_count(&command_line_needle(env.work.path())), 0);
    assert!(env.work_is_empty());
}

#[test]
fn the_job_deadline_also_stops_the_conversion() {
    let Some(env) = env() else { return };
    let input = env.input("muestra.docx");
    let ctx = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::from_millis(1));
    let err = env
        .convert_with(&env.engine(), &input, Format::Pdf, &ctx)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout, "{err:?}");
    assert!(env.work_is_empty());
}

#[test]
fn never_overwrites_an_existing_output() {
    let Some(env) = env() else { return };
    let input = env.input("muestra.txt");
    std::fs::write(env.dir.path().join("muestra-convertido.pdf"), b"ajeno").unwrap();
    let out = env.convert(&env.engine(), &input, Format::Pdf).unwrap();
    assert_eq!(out[0].file_name().unwrap(), "muestra-convertido (2).pdf");
    assert_eq!(
        std::fs::read(env.dir.path().join("muestra-convertido.pdf")).unwrap(),
        b"ajeno"
    );
}

#[test]
fn input_path_with_accents_and_spaces_converts() {
    let Some(env) = env() else { return };
    let dir = env.dir.path().join("Documentos año 2024");
    std::fs::create_dir(&dir).unwrap();
    let input = dir.join("Informe señal.docx");
    std::fs::copy(fixture("muestra.docx"), &input).unwrap();
    let out = env.convert(&env.engine(), &input, Format::Pdf).unwrap();
    assert_valid_pdf(&out);
    assert_eq!(out[0].file_name().unwrap(), "Informe señal-convertido.pdf");
}

#[test]
fn pdf_to_office_is_not_offered_because_it_needs_poppler() {
    // La importación de PDF de LibreOffice usa `xpdfimport.exe` (Poppler, GPL): se quita del
    // paquete y el motor no ofrece PDF -> Office.
    let Some(env) = env() else { return };
    let pdf = {
        let docx = env.input("muestra.docx");
        env.convert(&env.engine(), &docx, Format::Pdf)
            .unwrap()
            .remove(0)
    };
    for to in [Format::Docx, Format::Pptx] {
        let err = env.convert(&env.engine(), &pdf, to).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{to:?}");
    }
}

#[test]
fn supports_matrix_and_probe() {
    let e = LibreOfficeEngine::new(None);
    assert_eq!(e.id(), EngineId::LibreOffice);
    for from in [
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
    ] {
        assert!(e.supports(from, Format::Pdf), "{from:?} -> pdf");
    }
    // Sin Poppler (GPL) no hay PDF -> Office en LibreOffice.
    for to in [Format::Docx, Format::Pptx, Format::Odt] {
        assert!(!e.supports(Format::Pdf, to), "pdf -> {to:?}");
    }
    // LibreOffice no tiene ruta PDF -> Excel (Excel lo cubrirá el motor propio).
    assert!(!e.supports(Format::Pdf, Format::Xlsx));
    // LibreOffice nunca importa HTML (descarga CSS remoto): lo cubre otro motor.
    assert!(!e.supports(Format::Html, Format::Pdf));
    assert!(!e.supports(Format::Png, Format::Pdf));
    assert!(!e.supports(Format::Epub, Format::Pdf));
    assert!(matches!(e.probe(), sp_convert::Availability::Missing(_)));
    if let Some(path) = soffice() {
        let e = LibreOfficeEngine::new(Some(path));
        assert_eq!(e.probe(), sp_convert::Availability::Ready);
    }
}

#[test]
fn office_to_pdf_works_end_to_end_through_registry_runner_and_queue() {
    use sp_convert::{ConvertRunner, Registry};
    use sp_core::{JobEvent, JobQueue, JobSpec};
    use std::sync::Arc;

    let Some(env) = env() else { return };
    let mut registry = Registry::new();
    registry.register(Arc::new(env.engine()));
    registry.refresh();
    let caps = registry.capabilities();
    assert!(caps.sources.contains(&Format::Docx));
    assert!(!caps.sources.contains(&Format::Pdf)); // sin PDF -> Office (Poppler, GPL)
    let runner = ConvertRunner::new(Arc::new(registry), Arc::new(test_service()));
    let queue = JobQueue::new(1, Arc::new(runner));
    let mut rx = queue.subscribe();
    let input = env.input("muestra.docx");
    let id = queue.submit(JobSpec {
        tool: "convert".into(),
        inputs: vec![input],
        options: serde_json::json!({ "to": "pdf" }),
        output: OutputTarget::NextToInput,
    });
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let outcome = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(120), async {
            loop {
                match rx.recv().await.unwrap() {
                    JobEvent::Done { id: i, outcome } if i == id => break outcome,
                    JobEvent::Failed { id: i, error } if i == id => panic!("{error:?}"),
                    _ => {}
                }
            }
        })
        .await
        .unwrap()
    });
    assert_eq!(outcome.engines, vec!["libre_office".to_owned()]);
    assert!(page0_text(&outcome.outputs[0]).contains("Seraphin prueba docx"));
}

/// Trozo de la línea de órdenes de `soffice.bin` que identifica esta prueba: la carpeta de
/// trabajo tal como aparece en `-env:UserInstallation=file:///…` (barras normales).
fn command_line_needle(work: &Path) -> String {
    let s = work.to_string_lossy().replace('\\', "/");
    s.trim_start_matches("//?/").to_owned()
}

#[test]
fn html_is_refused_as_unsupported_without_launching_libreoffice() {
    let Some(env) = env() else { return };
    assert!(!env.engine().supports(Format::Html, Format::Pdf));
    for name in ["pagina.html", "pagina.doc"] {
        let input = env.dir.path().join(name);
        std::fs::write(&input, "<html><body><p>Seraphin</p></body></html>").unwrap();
        let err = env.convert(&env.engine(), &input, Format::Pdf).unwrap_err();
        assert_eq!(err.code, sp_core::ErrorCode::Unsupported, "{name}");
    }
}
