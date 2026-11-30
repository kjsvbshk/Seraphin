#![allow(clippy::unwrap_used)]

//! HEIC → PDF mediante libheif cargada dinámicamente (`vendor/libheif/bin/heif.dll`).

use sp_convert::{Availability, ConversionEngine, ConvertRequest, Format, ImageEngine, Registry};
use sp_core::{CancelToken, ErrorCode, JobCtx, OutputTarget};
use sp_pdf::{PdfService, test_service};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn heif_dir() -> PathBuf {
    root().join("vendor/libheif/bin")
}

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn engine() -> (ImageEngine, Arc<PdfService>) {
    let svc = Arc::new(test_service());
    (ImageEngine::with_libheif_dir(svc.clone(), &heif_dir()), svc)
}

fn stage_heic() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let dst = dir.path().join("iphone.heic");
    fs::copy(root().join("tests/fixtures/img/iphone.heic"), &dst).unwrap();
    (dir, dst)
}

fn heic_req(input: &Path, options: serde_json::Value) -> ConvertRequest {
    ConvertRequest {
        input: input.to_path_buf(),
        from: Format::Heic,
        to: Format::Pdf,
        options,
        output: OutputTarget::NextToInput,
    }
}

/// El fixture se almacena 200x120 con `irot` de 90°: la foto visible es 120x200 (vertical).
#[test]
fn heic_to_pdf_keeps_photo_aspect_ratio() {
    let (e, svc) = engine();
    assert!(e.supports(Format::Heic, Format::Pdf));
    let (dir, input) = stage_heic();
    let opts = serde_json::json!({ "page": "auto", "margin": "none" });
    let out = e.convert(&heic_req(&input, opts), &ctx()).unwrap();
    assert_eq!(out, vec![dir.path().join("iphone-convertido.pdf")]);
    let doc = svc.open(&out[0], None).unwrap();
    assert_eq!(doc.page_count(), 1);
    let (w, h) = doc.page_size_pt(0);
    let got = f64::from(w) / f64::from(h);
    let want = 120.0 / 200.0;
    assert!(
        (got / want - 1.0).abs() < 0.01,
        "proporción {got} (esperada {want}); {w}x{h}"
    );
}

#[test]
fn heic_pdf_page_contains_the_image() {
    let (e, svc) = engine();
    let (_dir, input) = stage_heic();
    let out = e
        .convert(&heic_req(&input, serde_json::Value::Null), &ctx())
        .unwrap();
    let doc = svc.open(&out[0], None).unwrap();
    // A4 vertical (la foto es vertical).
    let (w, h) = doc.page_size_pt(0);
    assert!(h > w);
    // La página no está en blanco: tiene píxeles de color y claros/oscuros del patrón.
    let img = doc.render_page(0, 300).unwrap();
    let non_white = img
        .pixels()
        .filter(|p| p.0[0] < 240 || p.0[1] < 240 || p.0[2] < 240)
        .count();
    assert!(
        non_white * 4 > img.pixels().len(),
        "página casi en blanco: {non_white} px"
    );
}

#[test]
fn heic_with_accented_path_converts() {
    let (e, svc) = engine();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("año-vacaciones.heic");
    fs::copy(root().join("tests/fixtures/img/iphone.heic"), &input).unwrap();
    let out = e
        .convert(&heic_req(&input, serde_json::Value::Null), &ctx())
        .unwrap();
    assert_eq!(out, vec![dir.path().join("año-vacaciones-convertido.pdf")]);
    assert_eq!(svc.open(&out[0], None).unwrap().page_count(), 1);
}

#[test]
fn heif_extension_is_heic() {
    assert_eq!(Format::from_path(Path::new("x.HEIF")), Some(Format::Heic));
}

#[test]
fn missing_libheif_disables_only_heic() {
    let svc = Arc::new(test_service());
    let tmp = tempfile::tempdir().unwrap();
    let e = ImageEngine::with_libheif_dir(svc, tmp.path());
    assert!(e.supports(Format::Heic, Format::Pdf));
    assert!(e.supports(Format::Png, Format::Pdf));
    assert_eq!(e.probe(), Availability::Ready);
    assert_eq!(
        e.probe_pair(Format::Heic, Format::Pdf),
        Availability::Missing("libheif".into())
    );
    assert_eq!(e.probe_pair(Format::Png, Format::Pdf), Availability::Ready);
    // El registro informa de que falta libheif para este par, pero sigue sirviendo el resto.
    let mut reg = Registry::new();
    reg.register(Arc::new(e));
    let err = reg
        .select(Format::Heic, Format::Pdf, sp_convert::EngineMode::Auto)
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::EngineUnavailable);
    assert!(err.detail.unwrap().contains("libheif"));
    assert!(
        reg.select(Format::Png, Format::Pdf, sp_convert::EngineMode::Auto)
            .is_ok()
    );
}

#[test]
fn present_libheif_probes_ready() {
    let (e, _svc) = engine();
    assert_eq!(e.probe_pair(Format::Heic, Format::Pdf), Availability::Ready);
}

#[test]
fn corrupt_heic_is_unsupported_not_a_panic() {
    let (e, _svc) = engine();
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("roto.heic");
    fs::write(&bad, b"esto no es un heic").unwrap();
    let err = e
        .convert(&heic_req(&bad, serde_json::Value::Null), &ctx())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(!dir.path().join("roto-convertido.pdf").exists());
}

#[test]
fn runner_merges_jpg_and_heic_into_a_single_pdf() {
    use sp_convert::ConvertRunner;
    use sp_core::{JobRunner, JobSpec};
    let svc = Arc::new(test_service());
    let mut reg = Registry::new();
    reg.register(Arc::new(ImageEngine::with_libheif_dir(
        svc.clone(),
        &heif_dir(),
    )));
    let runner = ConvertRunner::new(Arc::new(reg), svc.clone());
    let dir = tempfile::tempdir().unwrap();
    let jpg = dir.path().join("a.jpg");
    let heic = dir.path().join("b.heic");
    fs::copy(root().join("tests/fixtures/img/vertical.jpg"), &jpg).unwrap();
    fs::copy(root().join("tests/fixtures/img/iphone.heic"), &heic).unwrap();
    let spec = JobSpec {
        tool: "convert".into(),
        inputs: vec![jpg, heic],
        options: serde_json::json!({ "to": "pdf", "merge": true }),
        output: OutputTarget::NextToInput,
    };
    let out = runner.run(&spec, &ctx()).unwrap();
    assert_eq!(
        out.outputs,
        vec![dir.path().join("a-convertido.pdf")],
        "con merge: exactamente un PDF"
    );
    assert_eq!(svc.open(&out.outputs[0], None).unwrap().page_count(), 2);
    let pdfs = fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "pdf")
        })
        .count();
    assert_eq!(pdfs, 1);
}
