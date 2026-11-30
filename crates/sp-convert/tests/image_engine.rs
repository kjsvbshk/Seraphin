#![allow(clippy::unwrap_used)]

use sp_convert::{ConversionEngine, ConvertRequest, ConvertRunner, Format, ImageEngine, Registry};
use sp_core::{CancelToken, ErrorCode, JobCtx, JobRunner, JobSpec, OutputTarget};
use sp_examples::Role;
use sp_pdf::{PdfService, test_service};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn img(name: &str) -> PathBuf {
    root().join("tests/fixtures/img").join(name)
}

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn engine() -> (ImageEngine, Arc<PdfService>) {
    let svc = Arc::new(test_service());
    (ImageEngine::new(svc.clone()), svc)
}

/// Copia fixtures a una carpeta temporal para que las salidas no ensucien el repositorio.
fn stage(names: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let files = names
        .iter()
        .map(|n| {
            let dst = dir.path().join(n);
            fs::copy(img(n), &dst).unwrap();
            dst
        })
        .collect();
    (dir, files)
}

fn req(input: &Path, to: Format, options: serde_json::Value, out: OutputTarget) -> ConvertRequest {
    ConvertRequest {
        input: input.to_path_buf(),
        from: Format::from_path(input).unwrap(),
        to,
        options,
        output: out,
    }
}

fn sizes(svc: &PdfService, pdf: &Path) -> Vec<(i32, i32)> {
    let doc = svc.open(pdf, None).unwrap();
    (0..doc.page_count())
        .map(|i| {
            let (w, h) = doc.page_size_pt(i);
            (w.round() as i32, h.round() as i32)
        })
        .collect()
}

const FIVE: [&str; 5] = [
    "vertical.jpg",
    "horizontal.png",
    "anim.gif",
    "plano.bmp",
    "foto.webp",
];

/// 6 imágenes de una sola página (las 5 anteriores más una copia del PNG).
fn six() -> (tempfile::TempDir, Vec<PathBuf>) {
    let (dir, mut files) = stage(&FIVE);
    let extra = dir.path().join("otra.png");
    fs::copy(img("horizontal.png"), &extra).unwrap();
    files.push(extra);
    (dir, files)
}

#[test]
fn merge_six_images_into_one_a4_pdf() {
    let (e, svc) = engine();
    let (dir, files) = six();
    let opts =
        serde_json::json!({ "page": "a4", "margin": "small", "merge": true, "inputs": files });
    let r = req(&files[0], Format::Pdf, opts, OutputTarget::NextToInput);
    let out = e.convert(&r, &ctx()).unwrap();
    assert_eq!(out, vec![dir.path().join("vertical-convertido.pdf")]);
    let s = sizes(&svc, &out[0]);
    assert_eq!(s.len(), 6);
    for (i, (w, h)) in s.iter().enumerate() {
        // Vertical: vertical.jpg (EXIF 6) y plano.bmp (cuadrada); el resto es apaisado.
        let landscape = matches!(i, 1 | 2 | 4 | 5);
        let want = if landscape { (842, 595) } else { (595, 842) };
        assert_eq!((*w, *h), want, "pagina {i}");
    }
}

#[test]
fn auto_page_no_margin_matches_image_size() {
    let (e, svc) = engine();
    let (_dir, files) = stage(&["horizontal.png"]);
    let opts = serde_json::json!({ "page": "auto", "margin": "none" });
    let out = e
        .convert(
            &req(&files[0], Format::Pdf, opts, OutputTarget::NextToInput),
            &ctx(),
        )
        .unwrap();
    assert_eq!(sizes(&svc, &out[0]), vec![(160, 100)]);
}

#[test]
fn merge_false_gives_one_pdf_per_image_via_runner() {
    let (_e, svc) = engine();
    let mut reg = Registry::new();
    reg.register(Arc::new(ImageEngine::new(svc.clone())));
    let runner = ConvertRunner::new(Arc::new(reg), svc.clone());
    let (dir, files) = six();
    let spec = JobSpec {
        tool: "convert".into(),
        inputs: files.clone(),
        options: serde_json::json!({ "to": "pdf", "merge": false }),
        output: OutputTarget::NextToInput,
    };
    let out = runner.run(&spec, &ctx()).unwrap();
    assert_eq!(out.outputs.len(), 6);
    for f in &files {
        let stem = f.file_stem().unwrap().to_str().unwrap();
        assert!(
            dir.path().join(format!("{stem}-convertido.pdf")).exists(),
            "{stem}"
        );
    }
}

#[test]
fn runner_merges_images_into_single_request() {
    let (_e, svc) = engine();
    let mut reg = Registry::new();
    reg.register(Arc::new(ImageEngine::new(svc.clone())));
    let runner = ConvertRunner::new(Arc::new(reg), svc.clone());
    let (dir, files) = six();
    let spec = JobSpec {
        tool: "convert".into(),
        inputs: files,
        options: serde_json::json!({ "to": "pdf", "merge": true }),
        output: OutputTarget::NextToInput,
    };
    let out = runner.run(&spec, &ctx()).unwrap();
    assert_eq!(
        out.outputs,
        vec![dir.path().join("vertical-convertido.pdf")]
    );
    assert_eq!(sizes(&svc, &out.outputs[0]).len(), 6);
}

#[test]
fn multipage_tiff_is_one_page_per_frame_and_gif_only_first() {
    let (e, svc) = engine();
    let (_dir, files) = stage(&["multi.tif", "anim.gif"]);
    let opts = serde_json::json!({ "page": "auto", "margin": "none" });
    let tif = e
        .convert(
            &req(
                &files[0],
                Format::Pdf,
                opts.clone(),
                OutputTarget::NextToInput,
            ),
            &ctx(),
        )
        .unwrap();
    assert_eq!(sizes(&svc, &tif[0]), vec![(100, 60), (60, 100)]);
    let gif = e
        .convert(
            &req(&files[1], Format::Pdf, opts, OutputTarget::NextToInput),
            &ctx(),
        )
        .unwrap();
    assert_eq!(sizes(&svc, &gif[0]), vec![(64, 48)]);
}

#[test]
fn exif_orientation_6_rotates_page() {
    let (e, svc) = engine();
    let (_dir, files) = stage(&["vertical.jpg"]);
    // Auto/None: el JPEG almacenado es 200x120, con EXIF 6 se ve 120x200.
    let opts = serde_json::json!({ "page": "auto", "margin": "none" });
    let out = e
        .convert(
            &req(&files[0], Format::Pdf, opts, OutputTarget::NextToInput),
            &ctx(),
        )
        .unwrap();
    let s = sizes(&svc, &out[0]);
    assert_eq!(s, vec![(120, 200)]);
    assert!(s[0].0 < s[0].1);
}

#[test]
fn never_overwrites_existing_output() {
    let (e, _svc) = engine();
    let (dir, files) = stage(&["plano.bmp"]);
    let opts = serde_json::json!({});
    let a = e
        .convert(
            &req(
                &files[0],
                Format::Pdf,
                opts.clone(),
                OutputTarget::NextToInput,
            ),
            &ctx(),
        )
        .unwrap();
    let b = e
        .convert(
            &req(&files[0], Format::Pdf, opts, OutputTarget::NextToInput),
            &ctx(),
        )
        .unwrap();
    assert_eq!(a, vec![dir.path().join("plano-convertido.pdf")]);
    assert_eq!(b, vec![dir.path().join("plano-convertido (2).pdf")]);
}

#[test]
fn cancelled_before_start_creates_nothing() {
    let (e, _svc) = engine();
    let (dir, files) = stage(&["plano.bmp"]);
    let token = CancelToken::new();
    token.cancel();
    let err = e
        .convert(
            &req(
                &files[0],
                Format::Pdf,
                serde_json::json!({}),
                OutputTarget::NextToInput,
            ),
            &JobCtx::for_test(token),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(!dir.path().join("plano-convertido.pdf").exists());
}

#[test]
fn pdf_to_png_pages_at_150_dpi() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (e, _svc) = engine();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("anexo_xls.pdf");
    fs::copy(example(Role::Spreadsheet), &input).unwrap();
    let opts = serde_json::json!({ "mode": "pages", "dpi": 150 });
    let out = e
        .convert(
            &req(&input, Format::Png, opts, OutputTarget::NextToInput),
            &ctx(),
        )
        .unwrap();
    let names: Vec<_> = out
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        names,
        [
            "anexo_xls-pagina-1.png",
            "anexo_xls-pagina-2.png",
            "anexo_xls-pagina-3.png"
        ]
    );
    let first = image::open(&out[0]).unwrap();
    assert!(
        (1235..=1245).contains(&first.width()),
        "ancho {}",
        first.width()
    );
}

#[test]
fn pdf_to_jpg_pages_writes_jpegs() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (e, _svc) = engine();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("p.pdf");
    fs::copy(example(Role::Spreadsheet), &input).unwrap();
    let out = e
        .convert(
            &req(
                &input,
                Format::Jpg,
                serde_json::json!({ "dpi": 72 }),
                OutputTarget::NextToInput,
            ),
            &ctx(),
        )
        .unwrap();
    assert_eq!(out.len(), 3);
    assert!(out[0].ends_with("p-pagina-1.jpg"));
    assert_eq!(
        image::ImageReader::open(&out[0])
            .unwrap()
            .with_guessed_format()
            .unwrap()
            .format(),
        Some(image::ImageFormat::Jpeg)
    );
}

#[test]
fn extract_images_from_presentation_and_nothing_from_xls() {
    sp_examples::skip_unless!(Role::Presentation, Role::Spreadsheet);
    let (e, _svc) = engine();
    let dir = tempfile::tempdir().unwrap();
    let ppt = dir.path().join("ppt.pdf");
    fs::copy(example(Role::Presentation), &ppt).unwrap();
    let out = e
        .convert(
            &req(
                &ppt,
                Format::Jpg,
                serde_json::json!({ "mode": "extract" }),
                OutputTarget::NextToInput,
            ),
            &ctx(),
        )
        .unwrap();
    assert!(!out.is_empty());
    assert!(out[0].ends_with("ppt-imagen-1.jpg"));
    assert!(out.iter().all(|p| p.metadata().unwrap().len() > 0));

    let xls = dir.path().join("xls.pdf");
    fs::copy(example(Role::Spreadsheet), &xls).unwrap();
    let err = e
        .convert(
            &req(
                &xls,
                Format::Jpg,
                serde_json::json!({ "mode": "extract" }),
                OutputTarget::NextToInput,
            ),
            &ctx(),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NothingToExtract);
}

#[test]
fn supports_matrix() {
    let (e, _svc) = engine();
    for f in [
        Format::Jpg,
        Format::Png,
        Format::Gif,
        Format::Bmp,
        Format::Tiff,
        Format::Webp,
    ] {
        assert!(e.supports(f, Format::Pdf), "{f:?}");
    }
    assert!(e.supports(Format::Pdf, Format::Jpg));
    assert!(e.supports(Format::Pdf, Format::Png));
    assert!(!e.supports(Format::Pdf, Format::Gif));
    assert!(!e.supports(Format::Docx, Format::Pdf));
    // HEIC → PDF se soporta siempre; si falta libheif lo señala `probe_pair` (Missing).
    assert!(e.supports(Format::Heic, Format::Pdf));
}

#[test]
fn unrotated_jpeg_is_embedded_without_recompression() {
    let (e, _svc) = engine();
    let dir = tempfile::tempdir().unwrap();
    let jpg = dir.path().join("foto.jpg");
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
        .encode_image(&image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(
            64,
            48,
            |x, y| image::Rgb([(x * 4) as u8, (y * 5) as u8, 90]),
        )))
        .unwrap();
    fs::write(&jpg, &bytes).unwrap();
    let out = e
        .convert(
            &req(
                &jpg,
                Format::Pdf,
                serde_json::json!({}),
                OutputTarget::NextToInput,
            ),
            &ctx(),
        )
        .unwrap();
    let pdf = fs::read(&out[0]).unwrap();
    assert!(
        pdf.windows(bytes.len()).any(|w| w == bytes.as_slice()),
        "los bytes del JPEG deben aparecer intactos en el PDF"
    );
}

#[test]
fn concurrent_conversions_of_the_same_input_never_collide() {
    use std::sync::Barrier;
    let svc = Arc::new(test_service());
    let e = Arc::new(ImageEngine::new(svc));
    let (dir, files) = stage(&["plano.bmp"]);
    let n = 6;
    let barrier = Arc::new(Barrier::new(n));
    let handles: Vec<_> = (0..n)
        .map(|_| {
            let (e, barrier, input) = (e.clone(), barrier.clone(), files[0].clone());
            std::thread::spawn(move || {
                barrier.wait();
                e.convert(
                    &req(
                        &input,
                        Format::Pdf,
                        serde_json::json!({}),
                        OutputTarget::NextToInput,
                    ),
                    &ctx(),
                )
            })
        })
        .collect();
    let mut outs: Vec<PathBuf> = handles
        .into_iter()
        .map(|h| h.join().unwrap().unwrap().remove(0))
        .collect();
    outs.sort();
    outs.dedup();
    assert_eq!(outs.len(), n, "cada conversión escribe su propio archivo");
    assert!(outs.contains(&dir.path().join("plano-convertido.pdf")));
    assert!(outs.contains(&dir.path().join("plano-convertido (2).pdf")));
    for o in &outs {
        assert!(fs::metadata(o).unwrap().len() > 0);
    }
}

#[test]
fn pdf_to_images_skips_taken_names_without_failing() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (e, _svc) = engine();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("p.pdf");
    fs::copy(example(Role::Spreadsheet), &input).unwrap();
    // Un archivo ajeno ocupa el primer nombre: no se toca y se usa el siguiente libre.
    let foreign = dir.path().join("p-pagina-1.png");
    fs::write(&foreign, b"ajeno").unwrap();
    let out = e
        .convert(
            &req(
                &input,
                Format::Png,
                serde_json::json!({ "dpi": 72 }),
                OutputTarget::NextToInput,
            ),
            &ctx(),
        )
        .unwrap();
    assert_eq!(out.len(), 3);
    assert_eq!(fs::read(&foreign).unwrap(), b"ajeno");
    assert!(out.iter().all(|p| p != &foreign));
}
