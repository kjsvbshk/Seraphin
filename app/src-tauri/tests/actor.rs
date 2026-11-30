#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::pdf_actor::{PdfHandle, RenderError};
use seraphin_pdf_app_lib::protocol::serve_page;
use sp_convert::PdfInspector;
use sp_core::ErrorCode;
use sp_examples::Role;
use std::path::{Path, PathBuf};

fn pdfium_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium/bin")
}

/// Un PDF real de tres páginas: la hoja de cálculo de los ejemplos locales.
fn xls_pdf() -> PathBuf {
    sp_examples::get(Role::Spreadsheet)
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

#[test]
fn concurrent_open_and_render_from_8_threads_do_not_panic() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let pdf = pdf.clone();
            std::thread::spawn(move || {
                let info = pdf.open(&xls_pdf(), None).unwrap();
                assert_eq!(info.page_count, 3);
                assert_eq!(info.pages.len(), 3);
                assert_eq!(info.name, xls_pdf().file_name().unwrap().to_string_lossy());
                for i in 0..3 {
                    let png = pdf.render(&info.doc_id, i, 200 + n * 10).unwrap();
                    assert_eq!(&png[..4], b"\x89PNG");
                }
                pdf.close(&info.doc_id);
                assert!(matches!(
                    pdf.render(&info.doc_id, 0, 200),
                    Err(RenderError::NotFound)
                ));
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
}

#[test]
fn render_is_cached_and_out_of_range_is_not_found() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let info = pdf.open(&xls_pdf(), None).unwrap();
    let a = pdf.render(&info.doc_id, 0, 300).unwrap();
    let b = pdf.render(&info.doc_id, 0, 300).unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&a, &b),
        "segunda llamada sale de la caché"
    );
    assert!(matches!(
        pdf.render(&info.doc_id, 99, 300),
        Err(RenderError::NotFound)
    ));
}

#[test]
fn open_errors_keep_their_code() {
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let e = pdf.open(&fixture("protegido-123.pdf"), None).unwrap_err();
    assert_eq!(e.code, ErrorCode::Password);
    assert!(
        pdf.open(&fixture("protegido-123.pdf"), Some("123".into()))
            .is_ok()
    );
    let e = pdf.open(&fixture("no-es-pdf.pdf"), None).unwrap_err();
    assert_eq!(e.code, ErrorCode::CorruptPdf);
}

#[test]
fn actor_is_a_pdf_inspector() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    assert_eq!(pdf.page_count(&xls_pdf()).unwrap(), 3);
}

#[test]
fn spawn_fails_cleanly_without_dll() {
    let e = PdfHandle::spawn(Path::new("no-existe-esta-carpeta")).unwrap_err();
    assert_eq!(e.code, ErrorCode::EngineUnavailable);
}

#[test]
fn protocol_serves_png_and_404_for_unknown_doc() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let info = pdf.open(&xls_pdf(), None).unwrap();

    let ok = serve_page(&format!("spdf://page/{}/1?w=300", info.doc_id), &pdf);
    assert_eq!(ok.status, 200);
    assert_eq!(ok.content_type, "image/png");
    assert_eq!(&ok.body[..4], b"\x89PNG");

    // Esquema real de WebView2 en Windows.
    let win = serve_page(
        &format!("http://spdf.localhost/page/{}/1?w=300", info.doc_id),
        &pdf,
    );
    assert_eq!(win.status, 200);

    let unknown = serve_page(
        "spdf://page/6f1c2b1e-0000-4000-8000-000000000000/0?w=300",
        &pdf,
    );
    assert_eq!(unknown.status, 404);

    // `doc_id` solo acepta UUID; página fuera de rango = 404; URL malformada = 400.
    assert_eq!(serve_page("spdf://page/abc/0?w=300", &pdf).status, 400);
    assert_eq!(serve_page("spdf://page/../0?w=300", &pdf).status, 400);
    assert_eq!(serve_page("spdf://otra/cosa", &pdf).status, 400);
    let oob = serve_page(&format!("spdf://page/{}/99?w=300", info.doc_id), &pdf);
    assert_eq!(oob.status, 404);
}

#[test]
fn text_status_lists_pages_without_text() {
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let scanned = pdf.text_status(&fixture("escaneado.pdf"), None).unwrap();
    assert_eq!(scanned.page_count, 1);
    assert_eq!(scanned.pages_without_text, vec![0]);
    sp_examples::skip_unless!(Role::Spreadsheet);
    // Un PDF digital no necesita OCR en ninguna página.
    let digital = pdf.text_status(&xls_pdf(), None).unwrap();
    assert_eq!(digital.page_count, 3);
    assert!(digital.pages_without_text.is_empty());
}

#[test]
fn text_status_of_protected_pdf_asks_for_password() {
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let path = fixture("protegido-123.pdf");
    let err = pdf.text_status(&path, None).unwrap_err();
    assert_eq!(err.code, ErrorCode::Password);
    // Con la contraseña correcta se puede mirar (la detección no hace OCR).
    assert!(pdf.text_status(&path, Some("123".into())).is_ok());
}

#[test]
fn text_status_goes_page_by_page_so_renders_interleave() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    // Un documento abierto para la vista y otro para la detección, pedida página a página.
    let view = pdf.open(&xls_pdf(), None).unwrap();
    let probe = pdf.open(&xls_pdf(), None).unwrap();
    for page in 0..probe.page_count {
        assert!(!pdf.page_needs_ocr(&probe.doc_id, page).unwrap());
        // Entre página y página el actor atiende otras peticiones.
        assert_eq!(
            &pdf.render(&view.doc_id, page, 100).unwrap()[..4],
            b"\x89PNG"
        );
    }
    pdf.close(&probe.doc_id);
    let err = pdf.page_needs_ocr(&probe.doc_id, 0).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
}

#[test]
fn text_status_says_whether_the_pdf_is_protected() {
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    // Solo contraseña de propietario: se abre y se analiza, pero el OCR la rechaza.
    let owner = pdf
        .text_status(&fixture("solo-propietario.pdf"), None)
        .unwrap();
    assert!(owner.protected);
    let user = pdf
        .text_status(&fixture("protegido-123.pdf"), Some("123".into()))
        .unwrap();
    assert!(user.protected);
    let plain = pdf.text_status(&fixture("escaneado.pdf"), None).unwrap();
    assert!(!plain.protected);
    assert_eq!(serde_json::to_value(&plain).unwrap()["protected"], false);
}

#[test]
fn a_newer_text_status_or_an_explicit_cancel_ends_the_older_ones() {
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let path = fixture("escaneado.pdf");
    let older = pdf.begin_text_status();
    let newer = pdf.begin_text_status();
    let err = pdf.text_status_with(older, &path, None).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(pdf.text_status_with(newer, &path, None).is_ok());

    let ticket = pdf.begin_text_status();
    // Las asas clonadas comparten el contador.
    pdf.clone().cancel_text_status();
    let err = pdf.text_status_with(ticket, &path, None).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    // Después se puede volver a pedir.
    assert!(pdf.text_status(&path, None).is_ok());
}
