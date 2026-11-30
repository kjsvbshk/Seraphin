#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::pdf_actor::PdfHandle;
use sp_examples::Role;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn pdfium_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium/bin")
}

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

#[test]
fn thesis_first_page_renders_fast() {
    sp_examples::skip_unless!(Role::Thesis);
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let start = Instant::now();
    let info = pdf.open(&example(Role::Thesis), None).unwrap();
    assert_eq!(info.page_count, 107);
    let png = pdf.render(&info.doc_id, 0, 1200).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(&png[..4], b"\x89PNG");
    let limit = if cfg!(not(debug_assertions)) {
        Duration::from_millis(1500)
    } else {
        Duration::from_millis(4000)
    };
    assert!(
        elapsed < limit,
        "abrir + render pág. 0 tardó {elapsed:?} (límite {limit:?})"
    );
}

#[test]
fn ppt_export_pages_are_landscape() {
    sp_examples::skip_unless!(Role::Presentation);
    let pdf = PdfHandle::spawn(&pdfium_dir()).unwrap();
    let info = pdf.open(&example(Role::Presentation), None).unwrap();
    assert!(
        info.pages.iter().all(|(w, h)| w > h),
        "se esperaban páginas apaisadas"
    );
}
