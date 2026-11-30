#![allow(clippy::unwrap_used)]

use sp_core::ErrorCode;
use sp_pdf::{ImageToPdfOptions, Margin, Orientation, PageSize, test_service};
use std::path::{Path, PathBuf};

fn png() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/img/horizontal.png")
}

#[test]
fn options_use_snake_case_json() {
    let o: ImageToPdfOptions = serde_json::from_value(serde_json::json!({
        "page": "auto", "margin": "none", "orientation": "auto", "merge": true
    }))
    .unwrap();
    assert_eq!(o.page, PageSize::Auto);
    assert_eq!(o.margin, Margin::None);
    assert_eq!(o.orientation, Orientation::Auto);
    assert!(o.merge);
    let back = serde_json::to_value(o).unwrap();
    assert_eq!(
        back,
        serde_json::json!({ "page": "auto", "margin": "none", "orientation": "auto", "merge": true })
    );
}

#[test]
fn images_to_pdf_never_overwrites_and_keeps_foreign_files() {
    let svc = test_service();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("x.pdf");
    std::fs::write(&out, b"ajeno").unwrap();
    let err = svc
        .images_to_pdf(&[png()], &ImageToPdfOptions::default(), &out)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Io);
    assert_eq!(std::fs::read(&out).unwrap(), b"ajeno");
}

#[test]
fn images_to_pdf_failure_removes_only_its_own_file() {
    let svc = test_service();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("y.pdf");
    let bad = dir.path().join("no-existe.png");
    // Con una imagen ilegible no se llega a crear la salida.
    assert!(
        svc.images_to_pdf(&[bad], &ImageToPdfOptions::default(), &out)
            .is_err()
    );
    assert!(!out.exists());
    svc.images_to_pdf(&[png()], &ImageToPdfOptions::default(), &out)
        .unwrap();
    assert!(std::fs::metadata(&out).unwrap().len() > 0);
}

#[test]
fn images_to_pdf_with_writes_into_the_given_writer() {
    let svc = test_service();
    let mut buf = Vec::new();
    svc.images_to_pdf_with(
        &[png()],
        &ImageToPdfOptions::default(),
        &mut buf,
        &|_, _| Ok(()),
    )
    .unwrap();
    assert!(buf.starts_with(b"%PDF"));
}
