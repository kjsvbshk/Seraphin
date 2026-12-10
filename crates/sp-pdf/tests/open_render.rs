#![allow(clippy::unwrap_used)]

use sp_core::ErrorCode;
use sp_examples::Role;
use sp_pdf::{PdfService, test_service};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

/// PDFium guarda el último error en una variable global: dos pruebas que abren a la vez un PDF
/// malo se lo pisan (en la app todo pasa por un único hilo). Las que comprueban el código de error
/// de `open` se turnan.
static OPEN_ERRORS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn fixture(name: &str) -> PathBuf {
    root().join("tests/fixtures").join(name)
}

#[test]
fn counts_pages_of_real_documents() {
    sp_examples::skip_unless!(
        Role::Thesis,
        Role::Manual,
        Role::Presentation,
        Role::Spreadsheet
    );
    let svc = test_service();
    for (name, pages) in [
        (Role::Thesis, 107),
        (Role::Manual, 36),
        (Role::Presentation, 16),
        (Role::Spreadsheet, 3),
    ] {
        let doc = svc.open(&example(name), None).unwrap();
        assert_eq!(doc.page_count(), pages, "{name}");
    }
}

#[test]
fn presentation_first_page_is_landscape() {
    sp_examples::skip_unless!(Role::Presentation);
    let svc = test_service();
    let doc = svc.open(&example(Role::Presentation), None).unwrap();
    let (w, h) = doc.page_size_pt(0);
    assert!(w > h, "{w} x {h}");
}

#[test]
fn renders_requested_width_and_not_blank() {
    sp_examples::skip_unless!(Role::Manual);
    let svc = test_service();
    let doc = svc.open(&example(Role::Manual), None).unwrap();
    let img = doc.render_page(0, 800).unwrap();
    assert_eq!(img.width(), 800);
    assert!(img.height() > 0);
    assert!(img.pixels().any(|p| p.0 != [255, 255, 255, 255]));
}

#[test]
fn encrypted_requires_correct_password() {
    let _turn = OPEN_ERRORS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let svc = test_service();
    let path = fixture("protegido-123.pdf");
    assert_eq!(svc.open(&path, None).unwrap_err().code, ErrorCode::Password);
    assert_eq!(
        svc.open(&path, Some("mal")).unwrap_err().code,
        ErrorCode::Password
    );
    let doc = svc.open(&path, Some("123")).unwrap();
    assert!(doc.page_count() >= 1);
}

#[test]
fn non_pdf_is_corrupt() {
    let _turn = OPEN_ERRORS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let svc = test_service();
    let err = svc.open(&fixture("no-es-pdf.pdf"), None).unwrap_err();
    assert_eq!(err.code, ErrorCode::CorruptPdf);
}

#[test]
fn missing_file_is_io() {
    let _turn = OPEN_ERRORS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let svc = test_service();
    let err = svc.open(&fixture("no-existe.pdf"), None).unwrap_err();
    assert_eq!(err.code, ErrorCode::Io);
}

#[test]
fn out_of_range_page_errors_without_panic() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let svc = test_service();
    let doc = svc.open(&example(Role::Spreadsheet), None).unwrap();
    let n = doc.page_count();
    let err = doc.render_page(n, 100).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert_eq!(doc.page_size_pt(n), (0.0, 0.0));
}

#[test]
fn missing_library_dir_is_engine_unavailable() {
    let err = PdfService::new(Path::new("no/existe")).err().unwrap();
    assert_eq!(err.code, ErrorCode::EngineUnavailable);
}

#[test]
fn render_refuses_pages_over_the_pixel_cap_without_allocating() {
    sp_examples::skip_unless!(Role::Manual);
    let svc = test_service();
    let doc = svc.open(&example(Role::Manual), None).unwrap();
    // A4 a 20000 px de ancho ≈ 560 MP: debe rechazarse antes de renderizar.
    let err = doc.render_page(0, 20_000).unwrap_err();
    assert_eq!(err.code, ErrorCode::TooLarge);
    // Justo bajo el tope sigue funcionando (ancho moderado).
    assert!(doc.render_page(0, 400).is_ok());
    // dpi 1200 de una página A4 (9921 px de ancho) supera 100 MP.
    let (w_pt, _) = doc.page_size_pt(0);
    let width_1200 = (w_pt * 1200.0 / 72.0).round() as u32;
    assert_eq!(
        doc.render_page(0, width_1200).unwrap_err().code,
        ErrorCode::TooLarge
    );
}
