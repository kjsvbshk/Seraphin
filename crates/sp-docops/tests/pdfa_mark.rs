//! Las herramientas que cambian un PDF/A (todas salvo «PDF a PDF/A» y la firma digital) entregan
//! una copia que ya no dice cumplir PDF/A y lo avisan, contra el `qpdf.exe` real.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use common::*;
use lopdf::{Document, Stream, dictionary};
use sp_core::OutputTarget;
use sp_docops::{DocOp, Request, run};
use sp_organize::{Qpdf, pdfa_part};

const NOTICE: &str = "«PDF a PDF/A»";

fn op(json: &str) -> DocOp {
    serde_json::from_str(json).unwrap()
}

/// La parte de PDF/A que declara `path`.
fn declared(q: &Qpdf, path: &Path, password: Option<&str>) -> Option<String> {
    let work = tempfile::tempdir().unwrap();
    pdfa_part(q, path.to_str().unwrap(), password, work.path(), &ctx()).unwrap()
}

/// Un PDF/A-2b hecho con «PDF a PDF/A» de `plain`, en su carpeta y con su nombre + `-pdfa`.
fn pdfa_of(q: &Qpdf, plain: &Path) -> PathBuf {
    let out = exec(q, &DocOp::PdfA, plain, None).unwrap();
    let path = output(&out).to_path_buf();
    assert_eq!(declared(q, &path, None).as_deref(), Some("2"));
    path
}

fn has_notice(outcome: &sp_core::JobOutcome) -> bool {
    outcome.notices.iter().any(|n| n.contains(NOTICE))
}

#[test]
fn every_tool_drops_the_pdfa_claim_and_says_so() {
    let q = qpdf_or_skip!();
    let d = tempfile::tempdir().unwrap();
    let plain = write(
        &d.path().join("doc.pdf"),
        &Spec {
            field: Some(Field {
                value: "Ana",
                need_appearances: false,
                drawn: Some("Ana"),
            }),
            ..spec(2)
        },
    );
    let input = pdfa_of(&q, &plain);
    let rect = r##"{"type":"rect","at":{"x":20,"y":20,"w":60,"h":30},"stroke":"#722f38","fill":null,"width":1}"##;
    let ops = [
        r#"{"op":"protect","new_password":"Clave-nueva-1"}"#.to_owned(),
        r#"{"op":"flatten"}"#.to_owned(),
        r#"{"op":"page_numbers","position":"bottom_center","margin":"medium","format":"of_total"}"#.to_owned(),
        r#"{"op":"watermark","content":{"kind":"text","text":"COPIA","size_pt":40,"ink":"gray"},"layout":"center","angle":45,"opacity":30}"#.to_owned(),
        format!(r#"{{"op":"edit","items":[{{"page":1,"element":{rect}}}]}}"#),
        r#"{"op":"crop","area":{"x":10,"y":10,"w":200,"h":200}}"#.to_owned(),
        r#"{"op":"redact","areas":[{"page":1,"at":{"x":10,"y":10,"w":50,"h":50}}]}"#.to_owned(),
        r#"{"op":"redact","areas":[{"page":1,"at":{"x":10,"y":10,"w":50,"h":50}}],"keep_text":true}"#.to_owned(),
        r#"{"op":"fill_form","values":{"nombre":["Bea"]}}"#.to_owned(),
        r##"{"op":"annotate","add":[{"page":1,"mark":{"type":"note","at":[30,30],"text":"Revisar","color":"#ffd400"}}]}"##.to_owned(),
    ];

    for json in &ops {
        let outcome = exec(&q, &op(json), &input, None).unwrap_or_else(|e| panic!("{json}: {e:?}"));
        let copy = output(&outcome);
        let password = json.contains("protect").then_some("Clave-nueva-1");
        assert_eq!(declared(&q, copy, password), None, "{json}");
        assert!(has_notice(&outcome), "{json}: {:?}", outcome.notices);
        fs::remove_file(copy).unwrap();
    }

    // Firmar (visual) coloca una imagen.
    let stamp = d.path().join("firma.png");
    image::RgbImage::from_pixel(40, 20, image::Rgb([20, 20, 120]))
        .save(&stamp)
        .unwrap();
    let request = Request {
        input: &input,
        password: None,
        images: &[&stamp],
        pdfium: pdfium(),
        certificate: None,
    };
    let sign = op(
        r#"{"op":"sign","items":[{"page":1,"element":{"type":"image","at":{"x":20,"y":20,"w":60,"h":30},"source":0}}]}"#,
    );
    let outcome = run(&q, &sign, &request, &OutputTarget::NextToInput, &ctx()).unwrap();
    assert_eq!(declared(&q, output(&outcome), None), None);
    assert!(has_notice(&outcome), "{:?}", outcome.notices);
}

/// Una página con una foto gris sin comprimir apenas: Comprimir la reduce.
fn photo_pdf(path: &Path) -> PathBuf {
    let (w, h) = (1200_u32, 1200_u32);
    let pixels: Vec<u8> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let n = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
            ((x + y) / 10 % 200) as u8 + ((n >> 24) % 24) as u8
        })
        .collect();
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&pixels).unwrap();
    let mut d = Document::with_version("1.7");
    let image = d.add_object(
        Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(w),
                "Height" => i64::from(h), "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
                "Filter" => "FlateDecode",
            },
            z.finish().unwrap(),
        )
        .with_compression(false),
    );
    let content = d.add_object(Stream::new(
        dictionary! {},
        b"q 260 0 0 260 20 20 cm /Im0 Do Q".to_vec(),
    ));
    let pages = d.new_object_id();
    let page = d.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages,
        "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
        "Contents" => content,
    });
    d.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    d.trailer.set("Root", catalog);
    d.save(path).unwrap();
    path.to_path_buf()
}

#[test]
fn compressing_a_pdfa_drops_the_claim() {
    let q = qpdf_or_skip!();
    let d = tempfile::tempdir().unwrap();
    let input = pdfa_of(&q, &photo_pdf(&d.path().join("foto.pdf")));

    let outcome = exec(
        &q,
        &op(r#"{"op":"compress","level":"strong"}"#),
        &input,
        None,
    )
    .unwrap();

    assert_eq!(declared(&q, output(&outcome), None), None);
    assert!(has_notice(&outcome), "{:?}", outcome.notices);
}

#[test]
fn converting_a_pdfa_again_keeps_the_claim_without_the_notice() {
    let q = qpdf_or_skip!();
    let d = tempfile::tempdir().unwrap();
    let input = pdfa_of(&q, &write(&d.path().join("doc.pdf"), &spec(1)));

    let outcome = exec(&q, &DocOp::PdfA, &input, None).unwrap();

    assert_eq!(declared(&q, output(&outcome), None).as_deref(), Some("2"));
    assert!(!has_notice(&outcome), "{:?}", outcome.notices);
}

#[test]
fn a_plain_pdf_gets_no_pdfa_notice() {
    let q = qpdf_or_skip!();
    let d = tempfile::tempdir().unwrap();
    let plain = write(&d.path().join("doc.pdf"), &spec(1));

    let outcome = exec(&q, &op(r#"{"op":"flatten"}"#), &plain, None).unwrap();

    assert!(!has_notice(&outcome), "{:?}", outcome.notices);
}

/// veraPDF: la copia recortada de un PDF/A ya no se identifica como PDF/A (y el original sí).
#[test]
fn verapdf_sees_no_pdfa_identification_after_cropping() {
    let q = qpdf_or_skip!();
    let Some(v) = verapdf() else { return };
    let d = tempfile::tempdir().unwrap();
    let input = pdfa_of(&q, &write(&d.path().join("doc.pdf"), &spec(2)));
    validate_2b(&v, &input).unwrap();

    let outcome = exec(
        &q,
        &op(r#"{"op":"crop","area":{"x":10,"y":10,"w":200,"h":200}}"#),
        &input,
        None,
    )
    .unwrap();

    let failed = failed_rules(&v, output(&outcome)).expect("veraPDF no pudo leer la copia");
    assert!(
        failed.iter().any(|r| r.starts_with("6.6.4")),
        "la copia sigue identificándose como PDF/A: {failed:?}"
    );
}
