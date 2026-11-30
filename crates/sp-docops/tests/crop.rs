//! Recortar. Lo que queda se mide con PDFium: la página recortada tiene que ser, píxel a píxel, la
//! zona elegida de la página tal como la enseñaba el visor.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{encrypt, exec, exec_with, name, output, pdfium, read, spec, try_read, write};
use image::RgbaImage;
use lopdf::{Document, Object, Stream, dictionary};
use sp_core::{CancelToken, ErrorCode, JobCtx, JobOutcome, SpResult};
use sp_docops::{Box2, DocOp};

const SCALE: f32 = 4.0;

#[derive(Clone, Copy)]
struct Page {
    media: [i64; 4],
    crop: Option<[i64; 4]>,
    trim: Option<[i64; 4]>,
    bleed: Option<[i64; 4]>,
    art: Option<[i64; 4]>,
    rotate: Option<i64>,
    /// `MediaBox`, `CropBox` y `Rotate` en el nodo `Pages` en vez de en la página.
    inherit: bool,
}

const PLAIN: Page = Page {
    media: [0, 0, 400, 500],
    crop: None,
    trim: None,
    bleed: None,
    art: None,
    rotate: None,
    inherit: false,
};

fn rect_object(r: [i64; 4]) -> Object {
    Object::Array(r.iter().map(|&n| n.into()).collect())
}

/// Páginas cubiertas de celdas de 10×10 de colores distintos (de modo que cada trozo se
/// reconoce), con las que se puede ver si lo que queda es lo que se pidió.
fn build(dir: &Path, pages: &[Page]) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    let mut shared = lopdf::Dictionary::new();
    for page in pages {
        let [x0, y0, x1, y1] = page.media;
        let mut content = String::new();
        let (mut j, mut y) = (0_i64, y0);
        while y < y1 {
            let (mut i, mut x) = (0_i64, x0);
            while x < x1 {
                let r = ((i * 53 + j * 17) % 11) as f32 / 10.0;
                let g = ((i * 29 + j * 71 + 3) % 13) as f32 / 12.0;
                let b = ((i * 7 + j * 43 + 5) % 7) as f32 / 6.0;
                content.push_str(&format!("{r} {g} {b} rg {x} {y} 10 10 re f\n"));
                i += 1;
                x += 10;
            }
            j += 1;
            y += 10;
        }
        let content = d.add_object(Stream::new(lopdf::Dictionary::new(), content.into_bytes()));
        let mut dict = dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => content };
        let inherited = [("MediaBox", Some(page.media)), ("CropBox", page.crop)];
        for (key, value) in inherited {
            if let Some(value) = value {
                if page.inherit {
                    shared.set(key, rect_object(value));
                } else {
                    dict.set(key, rect_object(value));
                }
            }
        }
        if let Some(rotate) = page.rotate {
            if page.inherit {
                shared.set("Rotate", rotate);
            } else {
                dict.set("Rotate", rotate);
            }
        }
        for (key, value) in [
            ("TrimBox", page.trim),
            ("BleedBox", page.bleed),
            ("ArtBox", page.art),
        ] {
            if let Some(value) = value {
                dict.set(key, rect_object(value));
            }
        }
        kids.push(d.add_object(dict).into());
    }
    let mut tree_dict = dictionary! {
        "Type" => "Pages", "Count" => i64::try_from(pages.len()).unwrap(), "Kids" => kids,
    };
    for (key, value) in shared {
        tree_dict.set(key, value);
    }
    d.objects.insert(tree, tree_dict.into());
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    d.trailer.set("Root", catalog);
    let path = dir.join("doc.pdf");
    d.save(&path).unwrap();
    path
}

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn area(x: f32, y: f32, w: f32, h: f32) -> Box2 {
    Box2 { x, y, w, h }
}

fn crop_op(area: Box2, pages: Option<&str>, reference: Option<u32>) -> DocOp {
    DocOp::Crop {
        area,
        pages: pages.map(str::to_owned),
        reference,
    }
}

fn crop(
    q: &sp_organize::Qpdf,
    input: &Path,
    area: Box2,
    pages: Option<&str>,
) -> SpResult<JobOutcome> {
    exec(q, &crop_op(area, pages, None), input, None)
}

fn shot(path: &Path, index: usize) -> RgbaImage {
    let doc = pdfium().open(path, None).unwrap();
    let (width, _) = doc.page_size_pt(index);
    doc.render_page(index, (width * SCALE).round() as u32)
        .unwrap()
}

/// `after` es la parte `at` (unidades del visor) de `before`.
fn assert_is_part(before: &RgbaImage, after: &RgbaImage, at: Box2, tag: &str) {
    let (x0, y0) = ((at.x * SCALE).round() as u32, (at.y * SCALE).round() as u32);
    assert_eq!(
        after.dimensions(),
        ((at.w * SCALE).round() as u32, (at.h * SCALE).round() as u32),
        "{tag}: tamaño"
    );
    let wrong = after
        .enumerate_pixels()
        .filter(|&(x, y, p)| {
            let old = before.get_pixel(x0 + x, y0 + y);
            (0..3).any(|c| p.0[c].abs_diff(old.0[c]) > 24)
        })
        .count();
    assert_eq!(wrong, 0, "{tag}: {wrong} píxeles distintos");
}

fn boxes_of(path: &Path, index: usize) -> lopdf::Dictionary {
    let doc = Document::load(path).unwrap();
    let id = *doc.get_pages().get(&(index as u32 + 1)).unwrap();
    doc.get_dictionary(id).unwrap().clone()
}

fn numbers(dict: &lopdf::Dictionary, key: &[u8]) -> Option<[f32; 4]> {
    let array = dict.get(key).ok()?.as_array().ok()?;
    let v: Vec<f32> = array.iter().map(|o| o.as_float().unwrap()).collect();
    Some([v[0], v[1], v[2], v[3]])
}

fn refused(result: SpResult<JobOutcome>, what: &str) -> String {
    let error = result.err().unwrap_or_else(|| panic!("{what}: no falló"));
    assert_eq!(error.code, ErrorCode::Unsupported, "{what}: {error:?}");
    assert!(error.user_detail, "{what}");
    error.detail.unwrap()
}

// --- Pruebas -----------------------------------------------------------------------------------

#[test]
fn cropped_page_is_the_selected_part_in_every_rotation() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let shown = Page {
        media: [-100, -50, 540, 850],
        crop: Some([100, 150, 500, 650]),
        ..PLAIN
    };
    let cases = [
        ("entera", PLAIN),
        ("CropBox desplazado", shown),
        (
            "heredados",
            Page {
                inherit: true,
                ..shown
            },
        ),
        (
            "CropBox que se sale del MediaBox",
            Page {
                media: [0, 0, 400, 500],
                crop: Some([-50, -50, 450, 600]),
                ..PLAIN
            },
        ),
    ];
    for (what, base) in cases {
        for rotate in [0, 90, 180, 270] {
            let page = Page {
                rotate: Some(rotate),
                ..base
            };
            let input = build(dir.path(), &[page]);
            let before = shot(&input, 0);
            let (w, h) = (
                before.width() as f32 / SCALE,
                before.height() as f32 / SCALE,
            );
            // Lo que se ve mide 400×500 (500×400 girada).
            let size = if rotate % 180 == 0 {
                (400.0, 500.0)
            } else {
                (500.0, 400.0)
            };
            assert_eq!((w, h), size, "{what} {rotate}");
            let wanted = area(30.0, 50.0, 120.0, 80.0);
            let outcome = crop(&q, &input, wanted, None).unwrap();
            let out = output(&outcome);
            assert_eq!(name(out), "doc-recortado.pdf");
            assert_is_part(&before, &shot(out, 0), wanted, &format!("{what} {rotate}"));
            fs::remove_file(out).unwrap();
            // Y otra zona, para descartar simetrías.
            let wanted = area(w - 90.0 - 20.0, h - 60.0 - 10.0, 90.0, 60.0);
            let outcome = crop(&q, &input, wanted, None).unwrap();
            assert_is_part(
                &before,
                &shot(output(&outcome), 0),
                wanted,
                &format!("{what} {rotate} esquina"),
            );
            fs::remove_file(output(&outcome)).unwrap();
            fs::remove_file(&input).unwrap();
        }
    }
}

#[test]
fn mixed_sizes_keep_the_same_relative_part() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let second = Page {
        media: [0, 0, 300, 200],
        rotate: Some(90),
        ..PLAIN
    };
    let third = Page {
        media: [50, 50, 450, 300],
        crop: Some([100, 100, 300, 300]),
        rotate: Some(270),
        ..PLAIN
    };
    // Vistas de 400×500, 200×300 y 300×200 (la tercera, 200×200 de CropBox girada).
    let input = build(dir.path(), &[PLAIN, second, third]);
    let originals: Vec<_> = (0..3).map(|i| shot(&input, i)).collect();
    assert_eq!(originals[1].dimensions(), (800, 1200));
    assert_eq!(originals[2].dimensions(), (800, 800));
    let outcome = crop(&q, &input, area(40.0, 50.0, 200.0, 100.0), None).unwrap();
    let out = output(&outcome);
    for (i, wanted) in [
        area(40.0, 50.0, 200.0, 100.0),
        area(20.0, 30.0, 100.0, 60.0),
        area(20.0, 20.0, 100.0, 40.0),
    ]
    .into_iter()
    .enumerate()
    {
        assert_is_part(
            &originals[i],
            &shot(out, i),
            wanted,
            &format!("página {}", i + 1),
        );
    }
}

#[test]
fn range_and_reference_page() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let narrow = Page {
        media: [0, 0, 200, 250],
        ..PLAIN
    };
    let input = build(dir.path(), &[PLAIN, narrow, PLAIN]);
    let originals: Vec<_> = (0..3).map(|i| shot(&input, i)).collect();

    // Sin referencia, la primera de las elegidas es la de referencia: la 2 (200×250).
    let outcome = crop(&q, &input, area(100.0, 100.0, 100.0, 125.0), Some("2-3")).unwrap();
    let out = output(&outcome);
    assert_eq!(shot(out, 0).dimensions(), originals[0].dimensions());
    assert_is_part(
        &originals[1],
        &shot(out, 1),
        area(100.0, 100.0, 100.0, 125.0),
        "2",
    );
    // En la 3 (400×500), la misma fracción.
    assert_is_part(
        &originals[2],
        &shot(out, 2),
        area(200.0, 200.0, 200.0, 250.0),
        "3",
    );
    fs::remove_file(out).unwrap();

    // Dibujada sobre la 1 (400×500) y aplicada a la 2 (200×250).
    let op = crop_op(area(100.0, 100.0, 200.0, 250.0), Some("2"), Some(1));
    let outcome = exec(&q, &op, &input, None).unwrap();
    let out = output(&outcome);
    assert_eq!(shot(out, 0).dimensions(), originals[0].dimensions());
    assert_is_part(
        &originals[1],
        &shot(out, 1),
        area(50.0, 50.0, 100.0, 125.0),
        "2",
    );
    assert_eq!(shot(out, 2).dimensions(), originals[2].dimensions());
    fs::remove_file(out).unwrap();

    // Páginas que no existen.
    for (op, what) in [
        (
            crop_op(area(0.0, 0.0, 50.0, 50.0), Some("9"), None),
            "rango",
        ),
        (crop_op(area(0.0, 0.0, 50.0, 50.0), Some("0"), None), "cero"),
        (
            crop_op(area(0.0, 0.0, 50.0, 50.0), None, Some(9)),
            "referencia",
        ),
        (
            crop_op(area(0.0, 0.0, 50.0, 50.0), None, Some(0)),
            "referencia cero",
        ),
    ] {
        assert!(exec(&q, &op, &input, None).is_err(), "{what}");
    }
}

#[test]
fn boxes_stay_inside_the_new_crop_box() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let page = Page {
        trim: Some([20, 20, 380, 480]),
        // Solo en parte dentro de la zona elegida.
        bleed: Some([0, 0, 150, 120]),
        // Fuera por completo.
        art: Some([300, 300, 390, 490]),
        ..PLAIN
    };
    let input = build(dir.path(), &[page]);
    // De 100,100 a 250,250 sobre la página (abajo-izquierda): en el visor, y = 500 - 250.
    let outcome = crop(&q, &input, area(100.0, 250.0, 150.0, 150.0), None).unwrap();
    let dict = boxes_of(output(&outcome), 0);
    let new = numbers(&dict, b"CropBox").unwrap();
    assert_eq!(new, [100.0, 100.0, 250.0, 250.0]);
    for key in [&b"TrimBox"[..], b"BleedBox", b"ArtBox"] {
        let b = numbers(&dict, key).unwrap_or_else(|| panic!("falta {key:?}"));
        assert!(
            b[0] >= new[0] && b[1] >= new[1] && b[2] <= new[2] && b[3] <= new[3],
            "{key:?} {b:?} se sale de {new:?}"
        );
    }
    // Lo que cruza se recorta; lo que queda fuera pasa a ser la caja nueva.
    assert_eq!(
        numbers(&dict, b"TrimBox").unwrap(),
        [100.0, 100.0, 250.0, 250.0]
    );
    assert_eq!(
        numbers(&dict, b"BleedBox").unwrap(),
        [100.0, 100.0, 150.0, 120.0]
    );
    assert_eq!(numbers(&dict, b"ArtBox").unwrap(), new);
    fs::remove_file(output(&outcome)).unwrap();

    // Sin esas cajas, no se inventan.
    let plain = build(dir.path(), &[PLAIN]);
    let outcome = crop(&q, &plain, area(100.0, 250.0, 150.0, 150.0), None).unwrap();
    let dict = boxes_of(output(&outcome), 0);
    assert!(numbers(&dict, b"TrimBox").is_none());
    assert!(numbers(&dict, b"BleedBox").is_none());
    assert!(numbers(&dict, b"ArtBox").is_none());
    assert_eq!(
        numbers(&dict, b"MediaBox").unwrap(),
        [0.0, 0.0, 400.0, 500.0]
    );
}

#[test]
fn bad_areas_are_refused() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    for (wanted, what) in [
        (area(0.0, 0.0, 9.0, 100.0), "estrecha"),
        (area(0.0, 0.0, 100.0, 9.9), "baja"),
        (area(0.0, 0.0, 0.0, 0.0), "vacía"),
        (area(10.0, 10.0, -50.0, 50.0), "negativa"),
        (area(395.0, 0.0, 50.0, 50.0), "se sale por la derecha"),
        (area(0.0, 480.0, 50.0, 50.0), "se sale por abajo"),
        (area(-20.0, 0.0, 50.0, 50.0), "se sale por la izquierda"),
        (area(0.0, -20.0, 50.0, 50.0), "se sale por arriba"),
        (area(1000.0, 1000.0, 50.0, 50.0), "lejos"),
        (area(f32::NAN, 0.0, 50.0, 50.0), "NaN"),
        (area(0.0, 0.0, f32::INFINITY, 50.0), "infinita"),
    ] {
        refused(crop(&q, &input, wanted, None), what);
    }
    // La página entera vale; justo 10×10, también.
    for wanted in [area(0.0, 0.0, 400.0, 500.0), area(5.0, 5.0, 10.0, 10.0)] {
        let outcome = crop(&q, &input, wanted, None).unwrap();
        assert_is_part(
            &shot(&input, 0),
            &shot(output(&outcome), 0),
            wanted,
            "límite",
        );
        fs::remove_file(output(&outcome)).unwrap();
    }
}

#[test]
fn small_pages_that_would_shrink_too_much_are_refused() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let tiny = Page {
        media: [0, 0, 40, 40],
        ..PLAIN
    };
    let input = build(dir.path(), &[PLAIN, tiny]);
    // 10 de 400 son 1 de 40.
    let message = refused(
        crop(&q, &input, area(0.0, 0.0, 10.0, 50.0), None),
        "pequeña",
    );
    assert!(message.contains("página 2"), "{message}");
}

#[test]
fn keeps_links_bookmarks_and_encryption() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(
        &dir.path().join("doc.pdf"),
        &common::Spec {
            links: true,
            bookmark: true,
            ..spec(3)
        },
    );
    let before = read(&input, None);
    assert_eq!(before.links.len(), 2);
    // Zona de 300×300 que contiene los enlaces (entre 40 y 60 de abajo).
    let wanted = area(10.0, 150.0, 280.0, 140.0);
    let outcome = crop(&q, &input, wanted, None).unwrap();
    let out = output(&outcome);
    assert_eq!(read(out, None).links, before.links);
    let doc = Document::load(out).unwrap();
    let catalog = doc.catalog().unwrap();
    let outlines = doc
        .get_dictionary(catalog.get(b"Outlines").unwrap().as_reference().unwrap())
        .unwrap();
    let item = doc
        .get_dictionary(outlines.get(b"First").unwrap().as_reference().unwrap())
        .unwrap();
    assert_eq!(item.get(b"Title").unwrap().as_str().unwrap(), b"Capitulo");
    let last = *doc.get_pages().get(&3).unwrap();
    let destination = item.get(b"Dest").unwrap().as_array().unwrap();
    assert_eq!(destination[0].as_reference().unwrap(), last);
    for i in 0..3 {
        assert_eq!(shot(out, i).dimensions(), (1120, 560));
    }
    assert!(!read(out, None).encrypted);

    // Cifrado: se abre con la misma contraseña y no sin ella.
    let locked = encrypt(&q, &input, "cifrado.pdf", "abre", "dueno", &[]);
    let outcome = exec(&q, &crop_op(wanted, None, None), &locked, Some("abre")).unwrap();
    let out = output(&outcome);
    assert!(try_read(out, None).is_none());
    let seen = read(out, Some("abre"));
    assert!(seen.encrypted);
    assert_eq!(seen.links, before.links);
    let doc = pdfium().open(out, Some("abre")).unwrap();
    assert_eq!(doc.page_size_pt(0), (280.0, 140.0));
}

#[test]
fn says_that_cropping_hides_but_does_not_delete() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let outcome = crop(&q, &input, area(0.0, 0.0, 100.0, 100.0), None).unwrap();
    assert!(
        outcome
            .notices
            .iter()
            .any(|n| n.contains("oculta") && n.contains("no lo borra")),
        "{:?}",
        outcome.notices
    );
}

#[test]
fn cancel_leaves_nothing() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let token = CancelToken::new();
    token.cancel();
    let error = exec_with(
        &q,
        &crop_op(area(0.0, 0.0, 100.0, 100.0), None, None),
        &input,
        None,
        &JobCtx::for_test(token),
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
}

#[test]
fn deserializes_from_the_ui_payload() {
    let op: DocOp = serde_json::from_str(
        r#"{"op":"crop","area":{"x":1,"y":2,"w":30,"h":40},"pages":"1-2","reference":2}"#,
    )
    .unwrap();
    assert!(matches!(
        op,
        DocOp::Crop { area: Box2 { w, .. }, pages: Some(ref p), reference: Some(2) }
            if w == 30.0 && p == "1-2"
    ));
    let bare: DocOp =
        serde_json::from_str(r#"{"op":"crop","area":{"x":1,"y":2,"w":30,"h":40}}"#).unwrap();
    assert!(matches!(
        bare,
        DocOp::Crop {
            pages: None,
            reference: None,
            ..
        }
    ));
}

/// Con `/UserUnit 2` el área sigue en las unidades que da PDFium (las del visor), sin escalar.
#[test]
fn area_is_in_viewer_units_with_a_user_unit() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = build(dir.path(), &[PLAIN]);
    let mut doc = Document::load(&input).unwrap();
    let page = doc.get_pages()[&1];
    doc.get_object_mut(page)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("UserUnit", 2);
    doc.save(&input).unwrap();
    assert_eq!(
        pdfium().open(&input, None).unwrap().page_size_pt(0),
        (400.0, 500.0)
    );
    let op = DocOp::Crop {
        area: Box2 {
            x: 100.0,
            y: 50.0,
            w: 200.0,
            h: 300.0,
        },
        pages: None,
        reference: None,
    };

    let done = exec(&qpdf, &op, &input, None).unwrap();

    let out = output(&done);
    let size = pdfium().open(out, None).unwrap().page_size_pt(0);
    assert_eq!(size, (200.0, 300.0));
    let doc = Document::load(out).unwrap();
    let crop: Vec<f32> = doc
        .get_dictionary(doc.get_pages()[&1])
        .unwrap()
        .get(b"CropBox")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_float().unwrap())
        .collect();
    assert_eq!(crop, [100.0, 150.0, 300.0, 450.0]);
}

#[test]
fn a_page_object_listed_twice_only_crops_the_chosen_positions() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let first = build(dir.path(), &[PLAIN, PLAIN]);
    // El mismo objeto de página en las posiciones 1 y 3: recortar una no puede recortar la otra.
    let mut d = Document::load(&first).unwrap();
    let pages = d.get_pages();
    let (one, two) = (pages[&1], pages[&2]);
    let tree = d
        .catalog()
        .unwrap()
        .get(b"Pages")
        .unwrap()
        .as_reference()
        .unwrap();
    let node = d.get_dictionary_mut(tree).unwrap();
    node.set("Kids", vec![one.into(), two.into(), one.into()]);
    node.set("Count", 3);
    let input = dir.path().join("repetida.pdf");
    d.save(&input).unwrap();
    for (pages, chosen) in [
        (Some("1"), [true, false, false]),
        (Some("3"), [false, false, true]),
        (Some("1,3"), [true, false, true]),
        (None, [true, true, true]),
    ] {
        match crop(&q, &input, area(0.0, 0.0, 100.0, 100.0), pages) {
            Ok(outcome) => {
                let out = output(&outcome).to_path_buf();
                let cropped: Vec<bool> = (0..3)
                    .map(|i| numbers(&boxes_of(&out, i), b"CropBox").is_some())
                    .collect();
                fs::remove_file(&out).unwrap();
                assert_eq!(cropped, chosen, "{pages:?}");
            }
            // Rechazarlo también vale, si lo dice.
            Err(error) => {
                assert_eq!(error.code, ErrorCode::Unsupported, "{pages:?}: {error:?}");
                assert!(
                    error
                        .detail
                        .as_deref()
                        .is_some_and(|d| d.contains("comparte")),
                    "{pages:?}: {error:?}"
                );
            }
        }
    }
}
