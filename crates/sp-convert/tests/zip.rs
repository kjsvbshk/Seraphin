#![allow(clippy::unwrap_used)]

use sp_convert::{
    Availability, ConversionEngine, ConvertRequest, ConvertRunner, EngineId, Format, PdfInspector,
    Registry, pages_preview,
};
use sp_core::{
    CancelToken, ErrorCode, JobCtx, JobOutcome, JobRunner, JobSpec, OutputTarget, SpError,
    SpResult, create_output,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct FakePdf;

impl PdfInspector for FakePdf {
    fn page_count(&self, _: &Path) -> SpResult<usize> {
        Ok(1)
    }
}

/// Motor falso: convierte los formatos de `from` a PDF escribiendo un PDF mínimo con
/// `create_output`; registra las entradas que recibe.
struct Fake {
    id: EngineId,
    from: Vec<Format>,
    /// Formatos para los que falla (como un LibreOffice que no abre el archivo).
    fail_on: Vec<Format>,
    /// En la llamada n (1-based) cancela la tarea.
    cancel_on: Option<usize>,
    /// El motor no está disponible (como Office sin licencia).
    missing: bool,
    /// Tarda esto por formato, consultando `ctx.check()` como un motor real.
    delays: Vec<(Format, Duration)>,
    calls: AtomicUsize,
    seen: Mutex<Vec<(PathBuf, Format)>>,
}

impl Fake {
    fn new(id: EngineId, from: &[Format]) -> Self {
        Self {
            id,
            from: from.to_vec(),
            fail_on: Vec::new(),
            cancel_on: None,
            missing: false,
            delays: Vec::new(),
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
        }
    }
}

impl ConversionEngine for Fake {
    fn id(&self) -> EngineId {
        self.id
    }
    fn supports(&self, from: Format, to: Format) -> bool {
        to == Format::Pdf && self.from.contains(&from)
    }
    fn probe(&self) -> Availability {
        if self.missing {
            Availability::Missing("falta".into())
        } else {
            Availability::Ready
        }
    }
    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        self.seen
            .lock()
            .unwrap()
            .push((req.input.clone(), req.from));
        if self.fail_on.contains(&req.from) {
            return Err(SpError::new(ErrorCode::EngineFailed));
        }
        if let Some((_, d)) = self.delays.iter().find(|(f, _)| *f == req.from) {
            let until = Instant::now() + *d;
            while Instant::now() < until {
                ctx.check()?;
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let (path, mut file) = create_output(&req.input, "-convertido", "pdf", &req.output)?;
        file.write_all(b"%PDF-1.4 fake").unwrap();
        if self.cancel_on == Some(call) {
            ctx.cancel.cancel();
        }
        Ok(vec![path])
    }
}

fn runner(engines: Vec<Arc<Fake>>) -> ConvertRunner {
    let mut r = Registry::new();
    for e in engines {
        r.register(e);
    }
    ConvertRunner::new(Arc::new(r), Arc::new(FakePdf))
}

/// Office, imágenes y web falsos; `office` se puede ajustar antes de usarlo.
fn engines(office: Fake) -> (Arc<Fake>, Arc<Fake>, Arc<Fake>) {
    (
        Arc::new(office),
        Arc::new(Fake::new(EngineId::Image, &[Format::Jpg])),
        Arc::new(Fake::new(EngineId::WebView, &[Format::Html])),
    )
}

fn office() -> Fake {
    Fake::new(
        EngineId::LibreOffice,
        &[Format::Docx, Format::Txt, Format::Pages, Format::Hwp],
    )
}

fn make_runner(office: Fake) -> (ConvertRunner, Arc<Fake>, Arc<Fake>, Arc<Fake>) {
    let (o, i, w) = engines(office);
    (runner(vec![o.clone(), i.clone(), w.clone()]), o, i, w)
}

fn spec(input: &Path) -> JobSpec {
    JobSpec {
        tool: "convert".into(),
        inputs: vec![input.to_path_buf()],
        options: serde_json::json!({ "to": "pdf" }),
        output: OutputTarget::NextToInput,
    }
}

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, data) in entries {
        z.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap();
}

fn names(outcome: &JobOutcome) -> Vec<String> {
    let mut v: Vec<String> = outcome
        .outputs
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn zip_converts_supported_files_and_reports_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("muestra.zip");
    write_zip(
        &zip,
        &[
            ("informe.docx", b"d"),
            ("sub/foto.jpg", b"j"),
            ("notas.txt", b"hola"),
            ("app.exe", b"MZ"),
        ],
    );
    let (r, ..) = make_runner(office());
    let out = r.run(&spec(&zip), &ctx()).unwrap();
    assert_eq!(
        names(&out),
        [
            "foto-convertido.pdf",
            "informe-convertido.pdf",
            "notas-convertido.pdf"
        ]
    );
    let folder = dir.path().join("muestra-convertido");
    assert!(out.outputs.iter().all(|p| p.starts_with(&folder)));
    assert_eq!(out.notices.len(), 1);
    assert!(out.notices[0].contains("Se omitió 1 archivo no compatible"));
    assert!(out.notices[0].contains("app.exe"));
    // Cada archivo se convirtió con el motor que le toca.
    assert_eq!(out.engines.len(), 2);
    assert!(out.engines.contains(&"libre_office".to_owned()));
    assert!(out.engines.contains(&"image".to_owned()));
}

#[test]
fn unsafe_entries_are_skipped_and_nothing_escapes() {
    let dir = tempfile::tempdir().unwrap();
    let nest = dir.path().join("a").join("b");
    fs::create_dir_all(&nest).unwrap();
    let zip = nest.join("peligroso.zip");
    write_zip(
        &zip,
        &[
            ("../../fuera.txt", b"x"),
            ("..\\..\\fuera2.txt", b"x"),
            ("/abs.txt", b"x"),
            ("C:\\unidad.txt", b"x"),
            ("flujo.txt:oculto", b"x"),
            ("nul\0.txt", b"x"),
            ("CON.txt", b"x"),
            ("ok.txt", b"bien"),
        ],
    );
    let (r, o, ..) = make_runner(office());
    let out = r.run(&spec(&zip), &ctx()).unwrap();
    assert_eq!(names(&out), ["ok-convertido.pdf"]);
    assert!(out.notices[0].contains("Se omitieron 7 archivos"));
    for p in [
        dir.path().join("fuera.txt"),
        dir.path().join("a").join("fuera.txt"),
        dir.path().join("fuera2.txt"),
        dir.path().join("a").join("fuera2.txt"),
    ] {
        assert!(!p.exists(), "{} no debería existir", p.display());
    }
    // El motor solo vio el archivo seguro.
    assert_eq!(o.seen.lock().unwrap().len(), 1);
}

#[test]
fn nested_zip_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("inner.zip");
    write_zip(&inner, &[("dentro.txt", b"x")]);
    let zip = dir.path().join("fuera.zip");
    write_zip(
        &zip,
        &[
            ("inner.zip", &fs::read(&inner).unwrap()),
            ("a.txt", b"hola"),
        ],
    );
    let (r, o, ..) = make_runner(office());
    let out = r.run(&spec(&zip), &ctx()).unwrap();
    assert_eq!(names(&out), ["a-convertido.pdf"]);
    assert!(out.notices[0].contains("inner.zip"));
    assert_eq!(o.seen.lock().unwrap().len(), 1);
}

#[test]
fn html_content_inside_zip_goes_to_the_web_engine() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("web.zip");
    write_zip(
        &zip,
        &[("pagina.docx", b"<!DOCTYPE html><html><body>x</body></html>")],
    );
    let (r, o, _, w) = make_runner(office());
    let out = r.run(&spec(&zip), &ctx()).unwrap();
    assert_eq!(out.engines, ["web_view"]);
    assert_eq!(w.seen.lock().unwrap().len(), 1);
    assert!(o.seen.lock().unwrap().is_empty());
}

#[test]
fn text_starting_with_lt_is_printed_as_text_by_libreoffice_not_as_a_web_page() {
    let dir = tempfile::tempdir().unwrap();
    let lo = Arc::new(office());
    let ms = Arc::new(Fake::new(EngineId::MsOffice, &[Format::Txt, Format::Csv]));
    let web = Arc::new(Fake::new(EngineId::WebView, &[Format::Html]));
    // Office registrado antes: en Automático gana el orden de registro para el texto.
    let r = runner(vec![ms.clone(), lo.clone(), web.clone()]);
    let txt = dir.path().join("etiquetas.txt");
    fs::write(&txt, "<html> no es una web, es una nota").unwrap();
    let out = r.run(&spec(&txt), &ctx()).unwrap();
    assert_eq!(out.engines, ["libre_office"]);
    assert_eq!(lo.seen.lock().unwrap()[0].1, Format::Txt);
    assert!(web.seen.lock().unwrap().is_empty());
    assert!(ms.seen.lock().unwrap().is_empty());
    // Un texto normal sigue la elección de Automático (aquí, Office por rango).
    let plain = dir.path().join("normal.txt");
    fs::write(&plain, "hola").unwrap();
    let out = r.run(&spec(&plain), &ctx()).unwrap();
    assert_eq!(out.engines, ["ms_office"]);
}

#[test]
fn a_failing_entry_is_skipped_with_its_own_notice() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("lote.zip");
    write_zip(
        &zip,
        &[
            ("a.txt", b"1"),
            ("b.docx", b"2"),
            ("c.txt", b"3"),
            ("x.exe", b"MZ"),
        ],
    );
    let mut o = office();
    o.fail_on = vec![Format::Docx];
    let (r, ..) = make_runner(o);
    let out = r.run(&spec(&zip), &ctx()).unwrap();
    assert_eq!(names(&out), ["a-convertido.pdf", "c-convertido.pdf"]);
    assert_eq!(out.notices.len(), 2);
    assert!(out.notices[0].contains("no compatible") && out.notices[0].contains("x.exe"));
    assert!(out.notices[1].starts_with("No se pudo convertir 1 archivo"));
    assert!(out.notices[1].contains("b.docx"));
    let folder = dir.path().join("lote-convertido");
    assert_eq!(fs::read_dir(folder).unwrap().count(), 2);
}

#[test]
fn all_entries_failing_fails_the_job_and_removes_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("lote.zip");
    write_zip(&zip, &[("a.docx", b"1"), ("b.docx", b"2")]);
    let mut o = office();
    o.fail_on = vec![Format::Docx];
    let (r, ..) = make_runner(o);
    let err = r.run(&spec(&zip), &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::EngineFailed);
    assert_eq!(err.engine.as_deref(), Some("libre_office"));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn unavailable_engine_entries_are_skipped_or_fail_the_job() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("mix.zip");
    write_zip(&zip, &[("a.txt", b"1"), ("f.jpg", b"j")]);
    let mut img = Fake::new(EngineId::Image, &[Format::Jpg]);
    img.missing = true;
    let o = Arc::new(office());
    let r = runner(vec![o, Arc::new(img)]);
    let out = r.run(&spec(&zip), &ctx()).unwrap();
    assert_eq!(names(&out), ["a-convertido.pdf"]);
    assert!(out.notices[0].contains("f.jpg"));

    // Si ningún archivo puede convertirse, falla con el error del motor.
    let zip2 = dir.path().join("solo.zip");
    write_zip(&zip2, &[("f.jpg", b"j")]);
    let mut img = Fake::new(EngineId::Image, &[Format::Jpg]);
    img.missing = true;
    let r = runner(vec![Arc::new(img)]);
    let err = r.run(&spec(&zip2), &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::EngineUnavailable);
    assert!(!dir.path().join("solo-convertido").exists());
}

#[test]
fn too_many_entries_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("mil.zip");
    {
        let mut z = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..20_001 {
            z.start_file(format!("f{i}.txt"), opts).unwrap();
        }
        z.finish().unwrap();
    }
    let (r, o, ..) = make_runner(office());
    let err = r.run(&spec(&zip), &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(o.seen.lock().unwrap().is_empty());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn cancelled_before_extraction_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("c.zip");
    write_zip(&zip, &[("a.txt", b"1")]);
    let cancel = CancelToken::new();
    cancel.cancel();
    let (r, o, ..) = make_runner(office());
    let err = r.run(&spec(&zip), &JobCtx::for_test(cancel)).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(o.seen.lock().unwrap().is_empty());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn cancellation_rolls_back() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("lote.zip");
    write_zip(&zip, &[("a.txt", b"1"), ("b.txt", b"2"), ("c.txt", b"3")]);
    let mut o = office();
    o.cancel_on = Some(2);
    let (r, ..) = make_runner(o);
    let err = r.run(&spec(&zip), &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn each_zip_entry_gets_its_own_deadline() {
    // 5 entradas de 0,6 s con un límite de 1 s: juntas superan el límite, cada una no.
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("lento.zip");
    let entries: Vec<(String, &[u8])> = (0..5).map(|i| (format!("d{i}.docx"), &b"d"[..])).collect();
    let refs: Vec<(&str, &[u8])> = entries.iter().map(|(n, b)| (n.as_str(), *b)).collect();
    write_zip(&zip, &refs);
    let mut o = office();
    o.delays = vec![(Format::Docx, Duration::from_millis(600))];
    let (r, ..) = make_runner(o);
    let ctx = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::from_secs(1));
    let out = r.run(&spec(&zip), &ctx).unwrap();
    assert_eq!(out.outputs.len(), 5);
    assert!(out.notices.is_empty(), "{:?}", out.notices);
}

#[test]
fn an_entry_over_its_deadline_is_skipped_and_the_rest_convert() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("mixto.zip");
    write_zip(
        &zip,
        &[("a.txt", b"1"), ("lento.docx", b"2"), ("c.txt", b"3")],
    );
    let mut o = office();
    o.delays = vec![
        (Format::Docx, Duration::from_millis(1500)),
        (Format::Txt, Duration::from_millis(300)),
    ];
    let (r, ..) = make_runner(o);
    let ctx = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::from_secs(1));
    let out = r.run(&spec(&zip), &ctx).unwrap();
    assert_eq!(names(&out), ["a-convertido.pdf", "c-convertido.pdf"]);
    assert!(out.notices[0].contains("lento.docx"), "{:?}", out.notices);
}

#[test]
fn existing_output_folder_is_never_reused() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("muestra.zip");
    write_zip(&zip, &[("a.txt", b"1")]);
    let taken = dir.path().join("muestra-convertido");
    fs::create_dir(&taken).unwrap();
    fs::write(taken.join("previo.pdf"), b"viejo").unwrap();
    let (r, ..) = make_runner(office());
    let out = r.run(&spec(&zip), &ctx()).unwrap();
    assert!(
        out.outputs[0].starts_with(dir.path().join("muestra-convertido (2)")),
        "{:?}",
        out.outputs
    );
    assert_eq!(fs::read(taken.join("previo.pdf")).unwrap(), b"viejo");
}

#[test]
fn zip_without_supported_files_fails_without_leaving_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("nada.zip");
    write_zip(&zip, &[("a.exe", b"MZ"), ("b.bin", b"x")]);
    let (r, ..) = make_runner(office());
    let err = r.run(&spec(&zip), &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    // El detalle es una frase para el usuario: la interfaz lo muestra.
    assert!(err.user_detail);
    assert_eq!(
        err.detail.as_deref(),
        Some("El ZIP no contiene archivos compatibles")
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn output_folder_option_receives_the_zip_folder() {
    let dir = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let zip = dir.path().join("z.zip");
    write_zip(&zip, &[("a.txt", b"1")]);
    let (r, ..) = make_runner(office());
    let mut s = spec(&zip);
    s.output = OutputTarget::Folder(dest.path().to_path_buf());
    let out = r.run(&s, &ctx()).unwrap();
    assert!(out.outputs[0].starts_with(dest.path().join("z-convertido")));
}

#[test]
fn not_a_zip_is_a_clean_error() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("roto.zip");
    fs::write(&zip, b"esto no es un zip").unwrap();
    let (r, ..) = make_runner(office());
    let err = r.run(&spec(&zip), &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
}

fn fixture_pages(dir: &Path) -> PathBuf {
    let src =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/office/muestra.pages");
    let dst = dir.join("muestra.pages");
    fs::copy(src, &dst).unwrap();
    dst
}

#[test]
fn pages_falls_back_to_the_embedded_preview_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let pages = fixture_pages(dir.path());
    let mut o = office();
    o.fail_on = vec![Format::Pages];
    let (r, ..) = make_runner(o);
    let out = r.run(&spec(&pages), &ctx()).unwrap();
    assert_eq!(out.outputs, [dir.path().join("muestra-convertido.pdf")]);
    assert!(fs::read(&out.outputs[0]).unwrap().starts_with(b"%PDF"));
    assert!(
        out.notices
            .contains(&"Formato con soporte parcial; revisa el resultado.".to_owned())
    );
    assert!(out.notices.iter().any(|n| n.contains("vista previa")));
}

#[test]
fn pages_converted_by_the_engine_still_warns_about_partial_support() {
    let dir = tempfile::tempdir().unwrap();
    let pages = fixture_pages(dir.path());
    let (r, o, ..) = make_runner(office());
    let out = r.run(&spec(&pages), &ctx()).unwrap();
    assert_eq!(o.seen.lock().unwrap().len(), 1);
    assert_eq!(
        out.notices,
        ["Formato con soporte parcial; revisa el resultado."]
    );
}

#[test]
fn pages_with_only_a_jpg_preview_uses_the_image_engine() {
    let dir = tempfile::tempdir().unwrap();
    let pages = dir.path().join("carta.pages");
    write_zip(&pages, &[("preview.jpg", b"jpgbytes"), ("Index.zip", b"")]);
    let mut o = office();
    o.fail_on = vec![Format::Pages];
    let (r, _, img, _) = make_runner(o);
    let out = r.run(&spec(&pages), &ctx()).unwrap();
    assert_eq!(out.outputs, [dir.path().join("carta-convertido.pdf")]);
    assert_eq!(img.seen.lock().unwrap().len(), 1);
    assert_eq!(out.engines, ["image"]);
    assert!(out.notices.len() == 2);
}

#[test]
fn pages_without_preview_reports_the_original_failure() {
    let dir = tempfile::tempdir().unwrap();
    let pages = dir.path().join("vacio.pages");
    write_zip(&pages, &[("Index.zip", b"")]);
    let mut o = office();
    o.fail_on = vec![Format::Pages];
    let (r, ..) = make_runner(o);
    let err = r.run(&spec(&pages), &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::EngineFailed);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn hwp_conversion_carries_the_partial_support_notice() {
    let dir = tempfile::tempdir().unwrap();
    let hwp = dir.path().join("doc.hwp");
    fs::write(&hwp, b"hwp").unwrap();
    let (r, ..) = make_runner(office());
    let out = r.run(&spec(&hwp), &ctx()).unwrap();
    assert_eq!(
        out.notices,
        ["Formato con soporte parcial; revisa el resultado."]
    );
}

#[test]
fn pages_preview_prefers_the_pdf_and_keeps_the_name() {
    let dir = tempfile::tempdir().unwrap();
    let pages = fixture_pages(dir.path());
    let work = tempfile::tempdir().unwrap();
    let p = pages_preview(&pages, work.path()).unwrap();
    assert_eq!(p, work.path().join("muestra.pdf"));
    assert!(fs::read(&p).unwrap().starts_with(b"%PDF"));
}

#[test]
fn zip_is_listed_as_a_source_when_pdf_conversion_exists() {
    let (_, o, i, w) = make_runner(office());
    let mut r = Registry::new();
    assert!(!r.source_formats().contains(&Format::Zip));
    r.register(o);
    r.register(i);
    r.register(w);
    assert!(r.source_formats().contains(&Format::Zip));
    let caps = r.capabilities();
    let pair = caps
        .pairs
        .iter()
        .find(|p| p.from == Format::Zip && p.to == Format::Pdf)
        .unwrap();
    assert!(pair.available);
}
