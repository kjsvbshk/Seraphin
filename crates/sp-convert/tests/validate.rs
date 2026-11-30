#![allow(clippy::unwrap_used)]

use sp_convert::{
    Availability, ConversionEngine, ConvertRequest, ConvertRunner, EngineId, Expect, Format,
    Registry, validate_output,
};
use sp_core::{
    CancelToken, ErrorCode, JobCtx, JobRunner, JobSpec, OutputTarget, SpResult, output_path,
};
use sp_examples::Role;
use sp_pdf::test_service;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Un PDF real de tres páginas: la hoja de cálculo de los ejemplos locales.
fn three_page_pdf() -> PathBuf {
    sp_examples::get(Role::Spreadsheet)
}

fn zip_with(path: &Path, names: &[&str]) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for n in names {
        z.start_file(*n, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"<x/>").unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn empty_file_is_invalid() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.pdf");
    fs::write(&p, b"").unwrap();
    let err = validate_output(&[p], Expect::PdfPages(None), &test_service())
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::InvalidOutput);
}

#[test]
fn no_outputs_is_invalid() {
    let err = validate_output(&[], Expect::Ooxml, &test_service())
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::InvalidOutput);
}

#[test]
fn pdf_page_count_checked() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let svc = test_service();
    let p = three_page_pdf();
    validate_output(std::slice::from_ref(&p), Expect::PdfPages(Some(3)), &svc).unwrap();
    validate_output(std::slice::from_ref(&p), Expect::PdfPages(None), &svc).unwrap();
    let err = validate_output(&[p], Expect::PdfPages(Some(4)), &svc)
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::InvalidOutput);
}

#[test]
fn garbage_pdf_is_invalid() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.pdf");
    fs::write(&p, b"no soy un pdf").unwrap();
    let err = validate_output(&[p], Expect::PdfPages(None), &test_service())
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::InvalidOutput);
}

#[test]
fn ooxml_must_be_zip_with_content_types() {
    let dir = tempfile::tempdir().unwrap();
    let svc = test_service();

    let not_zip = dir.path().join("a.docx");
    fs::write(&not_zip, b"texto plano").unwrap();
    let e = validate_output(&[not_zip], Expect::Ooxml, &svc)
        .err()
        .unwrap();
    assert_eq!(e.code, ErrorCode::InvalidOutput);

    let no_ct = dir.path().join("b.docx");
    zip_with(&no_ct, &["word/document.xml"]);
    let e = validate_output(&[no_ct], Expect::Ooxml, &svc)
        .err()
        .unwrap();
    assert_eq!(e.code, ErrorCode::InvalidOutput);

    let ok = dir.path().join("c.docx");
    zip_with(&ok, &["[Content_Types].xml", "word/document.xml"]);
    validate_output(&[ok], Expect::Ooxml, &svc).unwrap();
}

#[test]
fn images_count_checked() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.png");
    fs::write(&a, b"x").unwrap();
    let svc = test_service();
    validate_output(std::slice::from_ref(&a), Expect::Images(1), &svc).unwrap();
    let e = validate_output(&[a], Expect::Images(2), &svc)
        .err()
        .unwrap();
    assert_eq!(e.code, ErrorCode::InvalidOutput);
}

/// Motor falso que escribe contenido fijo con la extensión pedida.
struct Writer(&'static [u8]);

impl ConversionEngine for Writer {
    fn id(&self) -> EngineId {
        EngineId::LibreOffice
    }
    fn supports(&self, from: Format, to: Format) -> bool {
        from == Format::Docx && to == Format::Pdf
    }
    fn probe(&self) -> Availability {
        Availability::Ready
    }
    fn convert(&self, req: &ConvertRequest, _: &JobCtx) -> SpResult<Vec<PathBuf>> {
        let out = output_path(&req.input, "-convertido", "pdf", &req.output);
        fs::write(&out, self.0).unwrap();
        Ok(vec![out])
    }
}

fn runner(engine: Writer) -> ConvertRunner {
    let mut r = Registry::new();
    r.register(Arc::new(engine));
    ConvertRunner::new(Arc::new(r), Arc::new(test_service()))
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
fn runner_deletes_invalid_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("a.docx");
    fs::write(&input, b"x").unwrap();
    let ctx = JobCtx::for_test(CancelToken::new());
    let err = runner(Writer(b"basura"))
        .run(&spec(input), &ctx)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidOutput);
    let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(left.len(), 1, "solo queda la entrada");
}

#[test]
fn runner_reports_engine_snake_case_on_success() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("a.docx");
    fs::write(&input, b"x").unwrap();
    let pdf = fs::read(three_page_pdf()).unwrap();
    let leaked: &'static [u8] = Box::leak(pdf.into_boxed_slice());
    let ctx = JobCtx::for_test(CancelToken::new());
    let out = runner(Writer(leaked)).run(&spec(input), &ctx).unwrap();
    assert_eq!(out.engine.as_deref(), Some("libre_office"));
    assert_eq!(out.outputs.len(), 1);
    assert!(out.outputs[0].exists());
}

#[test]
fn runner_rejects_unknown_input_and_missing_target() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = JobCtx::for_test(CancelToken::new());
    let r = runner(Writer(b""));
    let e = r.run(&spec(dir.path().join("a.exe")), &ctx).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported);
    let mut s = spec(dir.path().join("a.docx"));
    s.options = serde_json::json!({});
    assert_eq!(r.run(&s, &ctx).unwrap_err().code, ErrorCode::Unsupported);
}

#[test]
fn odf_needs_a_zip_with_a_non_empty_mimetype() {
    let dir = tempfile::tempdir().unwrap();
    let svc = test_service();
    let good = dir.path().join("a.odt");
    zip_with(&good, &["mimetype", "content.xml"]);
    validate_output(&[good], Expect::Odf, &svc).unwrap();

    let no_mime = dir.path().join("b.odt");
    zip_with(&no_mime, &["content.xml"]);
    let not_zip = dir.path().join("c.odt");
    fs::write(&not_zip, b"texto plano").unwrap();
    for p in [no_mime, not_zip] {
        let err = validate_output(&[p], Expect::Odf, &svc).err().unwrap();
        assert_eq!(err.code, ErrorCode::InvalidOutput);
    }
}

#[test]
fn non_empty_accepts_text_and_rejects_empty_files() {
    let dir = tempfile::tempdir().unwrap();
    let svc = test_service();
    let ok = dir.path().join("a.txt");
    fs::write(&ok, "hola").unwrap();
    validate_output(std::slice::from_ref(&ok), Expect::NonEmpty, &svc).unwrap();
    let empty = dir.path().join("b.txt");
    fs::write(&empty, "").unwrap();
    let err = validate_output(&[ok, empty], Expect::NonEmpty, &svc)
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::InvalidOutput);
}
