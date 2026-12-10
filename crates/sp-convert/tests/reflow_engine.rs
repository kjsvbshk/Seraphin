//! Motor propio PDF → Office (`ReflowEngine`): PDF → Excel, PowerPoint y Word.
//!
//! Las idas y vueltas con LibreOffice (xlsx → PDF) van al arnés del corpus (Task 9, ruling P15).
#![allow(clippy::unwrap_used)]

use sp_convert::{
    ConversionEngine, ConvertRequest, EngineId, Expect, Format, PdfInspector, ReflowEngine,
    validate_output,
};
use sp_core::{CancelToken, ErrorCode, JobCtx, OutputTarget, SpResult};
use sp_examples::Role;
use sp_pdf::test_service;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

/// Nombre del ejemplo sin extensión (las salidas se llaman `<nombre>-convertido.<ext>`).
fn stem(role: Role) -> String {
    example(role)
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn fixture(name: &str) -> PathBuf {
    root().join("tests/fixtures").join(name)
}

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn engine() -> ReflowEngine {
    ReflowEngine::new(Arc::new(test_service()))
}

/// Petición PDF → Xlsx con la salida en `out` (nunca junto a los originales).
fn req(input: PathBuf, out: &Path, options: serde_json::Value) -> ConvertRequest {
    ConvertRequest {
        input,
        from: Format::Pdf,
        to: Format::Xlsx,
        options,
        output: OutputTarget::Folder(out.to_path_buf()),
    }
}

fn files_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

struct NoPdf;

impl PdfInspector for NoPdf {
    fn page_count(&self, _: &Path) -> SpResult<usize> {
        Ok(0)
    }
}

#[test]
fn reflow_supports_pdf_to_xlsx_pptx_and_docx() {
    let e = engine();
    assert_eq!(e.id(), EngineId::Reflow);
    assert!(e.supports(Format::Pdf, Format::Xlsx));
    assert!(e.supports(Format::Pdf, Format::Pptx));
    assert!(e.supports(Format::Pdf, Format::Docx));
    assert!(!e.supports(Format::Docx, Format::Xlsx));
}

#[test]
fn xls_pdf_becomes_a_valid_workbook_with_one_sheet_per_page() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let dir = tempfile::tempdir().unwrap();
    let r = req(
        example(Role::Spreadsheet),
        dir.path(),
        serde_json::json!({ "to": "xlsx" }),
    );
    let (out, notices) = engine().convert_with_notices(&r, &ctx()).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].file_name().unwrap().to_string_lossy(),
        format!("{}-convertido.xlsx", stem(Role::Spreadsheet))
    );
    assert!(notices.is_empty(), "{notices:?}");
    validate_output(&out, Expect::Ooxml, &NoPdf).unwrap();
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out[0]).unwrap()).unwrap();
    let mut wb = String::new();
    z.by_name("xl/workbook.xml")
        .unwrap()
        .read_to_string(&mut wb)
        .unwrap();
    for n in 1..=3 {
        assert!(wb.contains(&format!("name=\"Página {n}\"")), "{wb}");
    }
    assert_eq!(
        files_in(dir.path()).len(),
        1,
        "solo la salida, sin temporales"
    );

    // Una segunda conversión no sobrescribe: «(2)».
    let (again, _) = engine().convert_with_notices(&r, &ctx()).unwrap();
    assert_eq!(
        again[0].file_name().unwrap().to_string_lossy(),
        format!("{}-convertido (2).xlsx", stem(Role::Spreadsheet))
    );
}

#[test]
fn scanned_pdf_without_text_is_no_text_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let r = req(
        fixture("escaneado.pdf"),
        dir.path(),
        serde_json::Value::Null,
    );
    let err = engine().convert(&r, &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::NoText);
    assert!(files_in(dir.path()).is_empty());
}

#[test]
fn protected_pdf_reads_the_password_option() {
    let dir = tempfile::tempdir().unwrap();
    let input = fixture("protegido-123.pdf");
    let err = engine()
        .convert(
            &req(input.clone(), dir.path(), serde_json::Value::Null),
            &ctx(),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Password);
    // Con la contraseña se abre: es una página en blanco, así que no hay texto.
    let opts = serde_json::json!({ "password": "123" });
    let err = engine()
        .convert(&req(input, dir.path(), opts), &ctx())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NoText);
    assert!(files_in(dir.path()).is_empty());
}

#[test]
fn cancelled_job_stops_before_writing() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let c = JobCtx::for_test(cancel);
    let r = req(
        example(Role::Spreadsheet),
        dir.path(),
        serde_json::Value::Null,
    );
    let err = engine().convert(&r, &c).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(files_in(dir.path()).is_empty());
}

fn req_to(input: PathBuf, out: &Path, to: Format) -> ConvertRequest {
    ConvertRequest {
        to,
        ..req(input, out, serde_json::Value::Null)
    }
}

#[test]
fn ppt_pdf_becomes_a_valid_presentation_with_one_slide_per_page() {
    sp_examples::skip_unless!(Role::Presentation);
    let dir = tempfile::tempdir().unwrap();
    let r = req_to(example(Role::Presentation), dir.path(), Format::Pptx);
    let (out, notices) = engine().convert_with_notices(&r, &ctx()).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].file_name().unwrap().to_string_lossy(),
        format!("{}-convertido.pptx", stem(Role::Presentation))
    );
    assert!(notices.is_empty(), "{notices:?}");
    validate_output(&out, Expect::Ooxml, &NoPdf).unwrap();
    let z = zip::ZipArchive::new(std::fs::File::open(&out[0]).unwrap()).unwrap();
    let slides = z
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .count();
    assert_eq!(slides, 16);
    assert_eq!(
        files_in(dir.path()).len(),
        1,
        "solo la salida, sin temporales"
    );
}

#[test]
fn scanned_pdf_to_pptx_is_no_text_too() {
    let dir = tempfile::tempdir().unwrap();
    let r = req_to(fixture("escaneado.pdf"), dir.path(), Format::Pptx);
    let err = engine().convert(&r, &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::NoText);
    assert!(files_in(dir.path()).is_empty());
}

#[test]
fn tesis_pdf_becomes_a_valid_word_document() {
    sp_examples::skip_unless!(Role::Thesis);
    let dir = tempfile::tempdir().unwrap();
    let r = req_to(example(Role::Thesis), dir.path(), Format::Docx);
    let (out, notices) = engine().convert_with_notices(&r, &ctx()).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].file_name().unwrap().to_string_lossy(),
        format!("{}-convertido.docx", stem(Role::Thesis))
    );
    assert!(notices.is_empty(), "{notices:?}");
    validate_output(&out, Expect::Ooxml, &NoPdf).unwrap();
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out[0]).unwrap()).unwrap();
    let mut doc = String::new();
    z.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut doc)
        .unwrap();
    assert!(doc.contains(r#"<w:pgSz w:w="12240" w:h="15840"/>"#));
    assert!(doc.contains(r#"<w:pStyle w:val="Heading1"/>"#));
    assert!(z.by_name("word/numbering.xml").is_ok());
    assert_eq!(
        files_in(dir.path()).len(),
        1,
        "solo la salida, sin temporales"
    );
}

#[test]
fn scanned_or_cancelled_pdf_to_docx_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let r = req_to(fixture("escaneado.pdf"), dir.path(), Format::Docx);
    let err = engine().convert(&r, &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::NoText);
    assert!(files_in(dir.path()).is_empty());

    sp_examples::skip_unless!(Role::Manual);

    let cancel = CancelToken::new();
    cancel.cancel();
    let r = req_to(example(Role::Manual), dir.path(), Format::Docx);
    let err = engine().convert(&r, &JobCtx::for_test(cancel)).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(files_in(dir.path()).is_empty());
}

/// PDF de una página con texto y una imagen que **declara** 20 000 × 20 000 px (con un byte de
/// datos: nunca llega a decodificarse). Sin tabla xref: PDFium la reconstruye.
fn huge_image_pdf(dir: &Path) -> PathBuf {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> /XObject << /Im 6 0 R >> >> >>",
        "<< /Length 64 >>\nstream\nq 50 0 0 50 10 10 cm /Im Do Q BT /F1 12 Tf 10 150 Td (Hola) Tj ET\nendstream",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /XObject /Subtype /Image /Width 20000 /Height 20000 /ColorSpace /DeviceGray \
         /BitsPerComponent 1 /Length 1 >>\nstream\n0\nendstream",
    ];
    let mut pdf = String::from("%PDF-1.5\n");
    for (i, body) in objects.iter().enumerate() {
        pdf.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    pdf.push_str("trailer\n<< /Root 1 0 R /Size 7 >>\n%%EOF\n");
    let path = dir.join("enorme.pdf");
    std::fs::write(&path, pdf).unwrap();
    path
}

#[test]
fn skipped_huge_images_are_announced_in_word_and_powerpoint() {
    let dir = tempfile::tempdir().unwrap();
    let input = huge_image_pdf(dir.path());
    for (to, expected) in [
        (Format::Docx, 1),
        (Format::Pptx, 1),
        (Format::Xlsx, 0), // las hojas no llevan imágenes
    ] {
        let mut r = req(input.clone(), dir.path(), serde_json::Value::Null);
        r.to = to;
        let (_, notices) = engine().convert_with_notices(&r, &ctx()).unwrap();
        let told = notices
            .iter()
            .filter(|n| *n == "Se omitieron imágenes demasiado grandes.")
            .count();
        assert_eq!(told, expected, "{to:?}: {notices:?}");
    }
}
