//! Quitar texto de una copia con PDFium (la base de «Editar texto»).
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use sp_core::ErrorCode;
use sp_pdf::{BackgroundRemove, Rect, TextZone, test_service};

/// Una página de 300×200 con Helvetica como `/F1` y, si se da, un formulario `/X1`.
fn write_pdf(dir: &Path, content: &str, form: Option<&str>) -> PathBuf {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let fonts = dictionary! { "F1" => font };
    let mut xobjects = Dictionary::new();
    if let Some(inner) = form {
        let stream = Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![0.into(), 0.into(), 300.into(), 200.into()],
                "Resources" => dictionary! { "Font" => fonts.clone() },
            },
            inner.as_bytes().to_vec(),
        );
        xobjects.set("X1", doc.add_object(stream));
    }
    let body = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => body,
        "MediaBox" => vec![0.into(), 0.into(), 300.into(), 200.into()],
        "Resources" => dictionary! { "Font" => fonts, "XObject" => xobjects },
    });
    let pages = dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let path = dir.join("t.pdf");
    doc.save(&path).unwrap();
    path
}

/// Dos líneas (la primera a 40 pt del borde de arriba, la segunda a 70) y un cuadrado rojo.
const TWO_LINES: &str = "1 0 0 rg 200 20 40 40 re f 0 g \
    BT /F1 12 Tf 20 160 Td (Primera linea) Tj ET \
    BT /F1 12 Tf 20 130 Td (Segunda linea) Tj ET";

fn zone(y0: f32, y1: f32) -> TextZone {
    TextZone {
        page: 0,
        at: Rect {
            x0: 15.0,
            y0,
            x1: 150.0,
            y1,
        },
    }
}

fn text_of(path: &Path) -> String {
    let svc = test_service();
    svc.open(path, None).unwrap().page_text(0).unwrap()
}

#[test]
fn the_text_of_the_zone_is_gone_from_the_copy_and_the_rest_stays() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_pdf(dir.path(), TWO_LINES, None);
    let output = dir.path().join("sin.pdf");
    let svc = test_service();

    let removed = svc
        .remove_text(&input, &output, &[zone(25.0, 45.0)], &|| Ok(()))
        .unwrap();

    assert_eq!(removed, [1]);
    let text = text_of(&output);
    assert!(!text.contains("Primera"), "{text:?}");
    assert!(text.contains("Segunda linea"), "{text:?}");
    // Ni en el archivo: no queda tapado, no está.
    let bytes = std::fs::read(&output).unwrap();
    let raw = Document::load_mem(&bytes).unwrap();
    let page = raw.page_iter().next().unwrap();
    let content = String::from_utf8_lossy(&raw.get_page_content(page)).into_owned();
    assert!(!content.contains("Primera"), "{content}");
    // El cuadrado rojo sigue pintado donde estaba, y lo demás igual.
    let before = svc.open(&input, None).unwrap().render_page(0, 300).unwrap();
    let after = svc
        .open(&output, None)
        .unwrap()
        .render_page(0, 300)
        .unwrap();
    assert_eq!(after.get_pixel(220, 160), before.get_pixel(220, 160));
    assert!(after.get_pixel(220, 160).0[0] > 200);
    for y in 50..200 {
        for x in 0..300 {
            assert_eq!(after.get_pixel(x, y), before.get_pixel(x, y), "({x}, {y})");
        }
    }
    // El original no se toca.
    assert!(text_of(&input).contains("Primera linea"));
}

#[test]
fn an_object_half_inside_the_zone_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_pdf(dir.path(), TWO_LINES, None);
    let output = dir.path().join("sin.pdf");
    let half = TextZone {
        page: 0,
        at: Rect {
            x0: 15.0,
            y0: 25.0,
            x1: 55.0,
            y1: 45.0,
        },
    };

    let err = test_service()
        .remove_text(&input, &output, &[half], &|| Ok(()))
        .unwrap_err();

    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(!output.exists());
}

#[test]
fn text_inside_a_form_is_left_alone_and_counted_as_zero() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_pdf(
        dir.path(),
        "/X1 Do",
        Some("BT /F1 12 Tf 20 160 Td (Dentro) Tj ET"),
    );
    let output = dir.path().join("sin.pdf");

    let removed = test_service()
        .remove_text(&input, &output, &[zone(25.0, 45.0)], &|| Ok(()))
        .unwrap();

    assert_eq!(removed, [0]);
    assert!(text_of(&output).contains("Dentro"));
}

/// Con PDF de verdad (fuentes incrustadas, PDF/A): quitar todo el texto y guardar deja la página
/// como la pinta PDFium sin su texto. Si PDFium no supiera volver a escribir algo, aquí se nota.
#[test]
fn real_documents_look_the_same_without_their_text() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/pdfa");
    let svc = test_service();
    for name in ["edge.pdf", "externo-2b.pdf", "externo-2u.pdf"] {
        let input = fixtures.join(name);
        let doc = svc.open(&input, None).unwrap();
        let (w, h) = doc.page_size_pt(0);
        assert!(
            !doc.page_text(0).unwrap().trim().is_empty(),
            "{name}: sin texto"
        );
        let wanted = doc
            .render_background(
                0,
                w.round() as u32,
                BackgroundRemove {
                    text: true,
                    ..BackgroundRemove::default()
                },
            )
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("sin.pdf");
        let all = TextZone {
            page: 0,
            at: Rect {
                x0: -10.0,
                y0: -10.0,
                x1: w + 10.0,
                y1: h + 10.0,
            },
        };
        let removed = svc
            .remove_text(&input, &output, &[all], &|| Ok(()))
            .unwrap();
        let after = svc.open(&output, None).unwrap();
        let got = after.render_page(0, w.round() as u32).unwrap();
        let differ = wanted
            .pixels()
            .zip(got.pixels())
            .filter(|(a, b)| a.0.iter().zip(b.0).any(|(x, y)| x.abs_diff(y) > 24))
            .count();
        let total = (wanted.width() * wanted.height()) as usize;
        eprintln!(
            "{name}: {} objetos quitados, {differ}/{total} píxeles distintos, texto que queda: {} caracteres",
            removed[0],
            after.page_text(0).unwrap().trim().chars().count()
        );
        assert!(removed[0] > 0, "{name}");
        assert!(differ * 1000 <= total, "{name}: {differ}/{total}");
    }
}

fn wide(x0: f32, x1: f32) -> TextZone {
    TextZone {
        page: 0,
        at: Rect {
            x0,
            y0: 25.0,
            x1,
            y1: 45.0,
        },
    }
}

#[test]
fn an_object_that_sticks_out_a_fifth_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_pdf(dir.path(), TWO_LINES, None);
    let output = dir.path().join("sin.pdf");

    // «Primera linea» va de 20 a ~91: de la zona se sale el último quinto.
    let err = test_service()
        .remove_text(&input, &output, &[wide(15.0, 75.0)], &|| Ok(()))
        .unwrap_err();

    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(!output.exists());
}

#[test]
fn an_object_whole_in_one_zone_is_not_refused_for_touching_another() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_pdf(dir.path(), TWO_LINES, None);
    let output = dir.path().join("sin.pdf");

    let removed = test_service()
        .remove_text(
            &input,
            &output,
            &[wide(15.0, 41.0), wide(15.0, 150.0)],
            &|| Ok(()),
        )
        .unwrap();

    assert_eq!(removed, [0, 1]);
}

#[test]
fn invisible_text_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_pdf(
        dir.path(),
        "BT 3 Tr /F1 12 Tf 20 160 Td (Oculta) Tj ET",
        None,
    );
    let output = dir.path().join("sin.pdf");

    let err = test_service()
        .remove_text(&input, &output, &[zone(25.0, 45.0)], &|| Ok(()))
        .unwrap_err();

    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(
        err.detail
            .as_deref()
            .unwrap_or_default()
            .contains("no se ve"),
        "{err:?}"
    );
    assert!(!output.exists());
}
