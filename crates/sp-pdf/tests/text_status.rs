//! ¿Tiene texto útil cada página? (`page_text_info`, decisión D6 del OCR).
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::path::{Path, PathBuf};

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use sp_pdf::{PageTextInfo, Rect, test_service, union_coverage};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn info(path: &Path, page: usize) -> PageTextInfo {
    let svc = test_service();
    let doc = svc.open(path, None).unwrap();
    doc.page_text_info(page).unwrap()
}

fn status(chars: usize, unreadable_ratio: f32, image_coverage: f32) -> PageTextInfo {
    PageTextInfo {
        chars,
        unreadable_ratio,
        image_coverage,
    }
}

#[test]
fn a_scanned_page_has_no_text_and_needs_ocr() {
    let i = info(&root().join("tests/fixtures/escaneado.pdf"), 0);
    assert_eq!(i.chars, 0);
    assert!(i.image_coverage > 0.5, "{i:?}");
    assert!(i.needs_ocr());
}

#[test]
fn a_digital_page_does_not_need_ocr() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let path = sp_examples::get(Role::Spreadsheet);
    let i = info(&path, 0);
    assert!(i.chars > 100, "{i:?}");
    assert!(!i.needs_ocr(), "{i:?}");
}

#[test]
fn needs_ocr_follows_the_table() {
    for (case, expected) in [
        (status(0, 0.0, 0.0), true),
        (status(5, 0.0, 0.9), true),
        (status(5, 0.0, 0.5), true),
        (status(5, 0.0, 0.1), false),
        (status(20, 0.0, 0.9), false),
        (status(500, 0.06, 0.0), true),
        (status(500, 0.05, 0.0), false),
        // Un escaneo ya buscable.
        (status(500, 0.0, 1.0), false),
    ] {
        assert_eq!(case.needs_ocr(), expected, "{case:?}");
    }
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect { x0, y0, x1, y1 }
}

#[test]
fn coverage_is_the_union_clipped_to_the_page() {
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert_eq!(union_coverage([], 100.0, 100.0), 0.0);
    // Dos medias páginas solapadas por completo cuentan una vez.
    let half = rect(0.0, 0.0, 100.0, 50.0);
    assert!(near(union_coverage([half, half], 100.0, 100.0), 0.5));
    // Tiras finas que embaldosan la página.
    let strips = (0..400).map(|i| {
        let y = i as f32 * 0.25;
        rect(0.0, y, 100.0, y + 0.25)
    });
    assert!(near(union_coverage(strips, 100.0, 100.0), 1.0));
    // Lo que se sale de la página no cuenta.
    let outside = rect(-100.0, -100.0, 50.0, 200.0);
    assert!(near(union_coverage([outside], 100.0, 100.0), 0.5));
    assert_eq!(union_coverage([half], 0.0, 100.0), 0.0);
}

/// Página única de 200 × 200 con el contenido y los recursos dados.
fn one_page(content: &str, resources: impl FnOnce(&mut Document) -> Dictionary) -> PageTextInfo {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let resources = resources(&mut doc);
    let content = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        "Resources" => resources,
    });
    let pages = dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.pdf");
    doc.save(&path).unwrap();
    info(&path, 0)
}

/// Imagen gris que declara 20 000 × 20 000 px con un byte de datos: si se intentara
/// decodificar, no habría nada que leer.
fn undecodable_image() -> Stream {
    Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 20000, "Height" => 20000,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 1,
        },
        vec![0],
    )
}

#[test]
fn images_inside_forms_count() {
    let i = one_page("q 1 0 0 1 0 0 cm /Fm Do Q", |doc| {
        let image = doc.add_object(undecodable_image());
        let form = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
                "Resources" => dictionary! { "XObject" => dictionary! { "Im" => image } },
            },
            b"q 200 0 0 150 0 0 cm /Im Do Q".to_vec(),
        ));
        dictionary! { "XObject" => dictionary! { "Fm" => form } }
    });
    assert!((i.image_coverage - 0.75).abs() < 0.02, "{i:?}");
}

#[test]
fn pattern_fills_count_as_images() {
    let i = one_page("/Pattern cs /P0 scn 0 0 200 120 re f", |doc| {
        let pattern = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "Pattern", "PatternType" => 1, "PaintType" => 1, "TilingType" => 1,
                "BBox" => vec![0.into(), 0.into(), 10.into(), 10.into()],
                "XStep" => 10, "YStep" => 10, "Resources" => dictionary! {},
            },
            b"1 0 0 rg 0 0 5 5 re f".to_vec(),
        ));
        dictionary! { "Pattern" => dictionary! { "P0" => pattern } }
    });
    assert!((i.image_coverage - 0.6).abs() < 0.02, "{i:?}");
}

#[test]
fn chars_ignore_blanks() {
    let i = one_page("BT /F1 12 Tf 10 100 Td (ab  cd) Tj ET", |doc| {
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        });
        dictionary! { "Font" => dictionary! { "F1" => font } }
    });
    assert_eq!(i, status(4, 0.0, 0.0));
}

#[test]
fn encrypted_documents_are_told_apart() {
    let svc = test_service();
    let mut cases = vec![
        (root().join("tests/fixtures/escaneado.pdf"), None, false),
        // Solo contraseña de propietario: se abre sin pedirla, pero está cifrado.
        (
            root().join("tests/fixtures/solo-propietario.pdf"),
            None,
            true,
        ),
        (
            root().join("tests/fixtures/protegido-123.pdf"),
            Some("123"),
            true,
        ),
    ];
    // Un PDF digital real sin cifrar, si hay ejemplos locales.
    if sp_examples::available(&[Role::Spreadsheet]) {
        cases.push((sp_examples::get(Role::Spreadsheet), None, false));
    }
    for (path, password, expected) in cases {
        let doc = svc.open(&path, password).unwrap();
        assert_eq!(doc.is_encrypted(), expected, "{}", path.display());
    }
}

#[test]
fn covering_images_can_be_left_undecoded() {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let huge = doc.add_object(undecodable_image());
    let small = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 2, "Height" => 2,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        vec![200; 4],
    ));
    let content = doc.add_object(Stream::new(
        Dictionary::new(),
        b"q 200 0 0 180 0 0 cm /Huge Do Q q 20 0 0 20 10 10 cm /Small Do Q".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "Huge" => huge, "Small" => small } },
    });
    let pages = dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.pdf");
    doc.save(&path).unwrap();
    let svc = test_service();
    let doc = svc.open(&path, None).unwrap();

    // Entera, la enorme no cabe en el tope de píxeles y se cuenta como omitida.
    assert_eq!(doc.extract_page(0).unwrap().skipped_images, 1);

    let content = doc.extract_page_skipping_covering(0, 0.8).unwrap();

    // Cubre el 90 %: sale con su caja y sin PNG, y no cuenta como omitida.
    assert_eq!(content.skipped_images, 0);
    assert_eq!(content.images.len(), 2);
    assert!(content.images[0].png.is_empty());
    assert!((content.images[0].bbox.share_of_page(200.0, 200.0) - 0.9).abs() < 0.01);
    assert!(!content.images[1].png.is_empty());
}
