#![allow(clippy::unwrap_used)]

use sp_convert::{
    Availability, ConversionEngine, ConvertRunner, EngineId, Format, HtmlPrinter, PdfInspector,
    Registry, WebViewEngine,
};
use sp_core::{CancelToken, ErrorCode, JobCtx, JobRunner, JobSpec, OutputTarget, SpResult};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct FakePdf;
impl PdfInspector for FakePdf {
    fn page_count(&self, _: &Path) -> SpResult<usize> {
        Ok(1)
    }
}

/// Impresor falso: apunta qué archivo recibió y su contenido, y escribe un «PDF».
#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<(PathBuf, String)>>,
}
impl HtmlPrinter for Fake {
    fn print(&self, html: &Path, out: &Path, ctx: &JobCtx) -> SpResult<()> {
        ctx.check()?;
        let text = std::fs::read_to_string(html).unwrap();
        self.seen.lock().unwrap().push((html.to_owned(), text));
        std::fs::write(out, b"%PDF-1.4 fake").unwrap();
        Ok(())
    }
}

fn runner(printer: Arc<Fake>) -> ConvertRunner {
    let mut r = Registry::new();
    r.register(Arc::new(WebViewEngine::new(printer)));
    ConvertRunner::new(Arc::new(r), Arc::new(FakePdf))
}

fn spec(input: PathBuf) -> JobSpec {
    JobSpec {
        tool: "convert".into(),
        inputs: vec![input],
        options: serde_json::json!({ "to": "pdf" }),
        output: OutputTarget::NextToInput,
    }
}

#[test]
fn doc_that_is_really_html_converts_via_webview() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("pagina.doc");
    std::fs::write(
        &input,
        "<html><body><p>hola</p><img src=http://x.invalid/a.png>",
    )
    .unwrap();
    let printer = Arc::new(Fake::default());
    let out = runner(printer.clone())
        .run(&spec(input.clone()), &JobCtx::for_test(CancelToken::new()))
        .unwrap();
    assert_eq!(out.engine.as_deref(), Some("web_view"));
    assert_eq!(out.outputs, vec![dir.path().join("pagina-convertido.pdf")]);
    let seen = printer.seen.lock().unwrap();
    // Se imprime una copia .html (la original no se toca ni se entrega con extensión .doc).
    assert_eq!(seen[0].0.extension().unwrap(), "html");
    assert_ne!(seen[0].0, input);
    assert!(seen[0].1.contains("hola"));
}

#[test]
fn html_file_is_printed_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("p.html");
    std::fs::write(&input, "<p>x</p>").unwrap();
    let printer = Arc::new(Fake::default());
    runner(printer.clone())
        .run(&spec(input.clone()), &JobCtx::for_test(CancelToken::new()))
        .unwrap();
    // En macOS el temporal está bajo /var, que es un enlace a /private/var: se comparan canónicas.
    let seen = printer.seen.lock().unwrap()[0].0.clone();
    assert_eq!(seen.canonicalize().unwrap(), input.canonicalize().unwrap());
}

#[test]
fn forced_libreoffice_mode_still_goes_to_webview_for_html() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("a.html");
    std::fs::write(&input, "<p>x</p>").unwrap();
    let mut s = spec(input);
    s.options = serde_json::json!({ "to": "pdf", "engine_mode": "libre_office" });
    let out = runner(Arc::new(Fake::default()))
        .run(&s, &JobCtx::for_test(CancelToken::new()))
        .unwrap();
    assert_eq!(out.engine.as_deref(), Some("web_view"));
}

#[test]
fn cancelled_job_leaves_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("a.html");
    std::fs::write(&input, "<p>x</p>").unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = runner(Arc::new(Fake::default()))
        .run(&spec(input), &JobCtx::for_test(cancel))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(!dir.path().join("a-convertido.pdf").exists());
}

#[test]
fn engine_supports_only_html_and_epub_to_pdf() {
    let e = WebViewEngine::new(Arc::new(Fake::default()));
    assert_eq!(e.id(), EngineId::WebView);
    assert!(e.supports(Format::Html, Format::Pdf));
    assert!(e.supports(Format::Epub, Format::Pdf));
    assert!(!e.supports(Format::Docx, Format::Pdf));
    assert!(!e.supports(Format::Html, Format::Docx));
    assert_eq!(e.probe(), Availability::Ready);
}

#[test]
fn html_in_the_profile_folder_is_printed_from_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("perfil");
    std::fs::create_dir(&profile).unwrap();
    let input = profile.join("p.html");
    std::fs::write(&input, "<p>x</p>").unwrap();
    // SAFETY: ninguna otra prueba de este binario lee USERPROFILE ni HOME.
    #[cfg(windows)]
    unsafe {
        std::env::set_var("USERPROFILE", &profile)
    };
    #[cfg(not(windows))]
    unsafe {
        std::env::set_var("HOME", &profile)
    };
    let printer = Arc::new(Fake::default());
    runner(printer.clone())
        .run(&spec(input.clone()), &JobCtx::for_test(CancelToken::new()))
        .unwrap();
    assert_ne!(
        printer.seen.lock().unwrap()[0].0,
        input,
        "debe ser una copia"
    );
}
