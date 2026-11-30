//! Numerar páginas. Dónde sale el número se mide sobre la página **tal como se ve**: se dibuja con
//! PDFium antes y después y se toma el rectángulo de lo que cambió, que además delata cualquier
//! contenido perdido.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{exec, name, output, pdfium, read, spec, write};
use lopdf::{Document, Object, Stream, dictionary};
use pdfium_render::prelude::Pdfium;
use sp_core::{CancelToken, ErrorCode, JobCtx, SpError};
use sp_docops::{DocOp, Format, Margin, PageNumbers, Position};

/// Alto de las cifras de Helvetica a 12 pt.
const CAP: f32 = 12.0 * 0.718;
const TOLERANCE: f32 = 2.0;
/// Píxeles por unidad al dibujar.
const SCALE: f32 = 4.0;

#[derive(Clone, Copy)]
struct Page {
    media: [i64; 4],
    crop: Option<[i64; 4]>,
    trim: Option<[i64; 4]>,
    rotate: Option<i64>,
    user_unit: Option<f32>,
}

const PLAIN: Page = Page {
    media: [0, 0, 300, 400],
    crop: None,
    trim: None,
    rotate: None,
    user_unit: None,
};

/// Recortada de forma desigual por los cuatro lados, para que un giro mal hecho se note.
const CROPPED: Page = Page {
    media: [0, 0, 640, 900],
    crop: Some([100, 150, 500, 650]),
    ..PLAIN
};

fn rect(r: [i64; 4]) -> Object {
    Object::Array(r.iter().map(|&n| n.into()).collect())
}

/// Cada página lleva bloques de color en las cuatro esquinas y en el centro de su `MediaBox`
/// (para que se note si se recorta o se mueve algo) y el texto `pagina<n>`. Todas comparten un
/// mismo objeto de recursos.
fn build(dir: &Path, pages: &[Page], tree_rotate: Option<i64>) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let font = d.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let resources = d.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let mut kids: Vec<Object> = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let [x0, y0, x1, y1] = page.media;
        let (x0, x1) = (x0.min(x1), x0.max(x1));
        let (y0, y1) = (y0.min(y1), y0.max(y1));
        let (w, h) = (x1 - x0, y1 - y0);
        let mut content = String::new();
        for (x, y) in [(x0, y0), (x1 - 8, y0), (x0, y1 - 8), (x1 - 8, y1 - 8)] {
            content.push_str(&format!("0 0.6 0 rg {x} {y} 8 8 re f "));
        }
        let (cx, cy) = (x0 + w / 3, y0 + h / 2);
        let ty = cy + 40;
        content.push_str(&format!(
            "0.6 g {cx} {cy} 40 25 re f BT /F1 14 Tf 0 g {cx} {ty} Td (pagina{}) Tj ET",
            i + 1
        ));
        let content = d.add_object(Stream::new(lopdf::Dictionary::new(), content.into_bytes()));
        let mut dict = dictionary! {
            "Type" => "Page", "Parent" => tree, "MediaBox" => rect(page.media),
            "Resources" => resources, "Contents" => content,
        };
        for (key, value) in [("CropBox", page.crop), ("TrimBox", page.trim)] {
            if let Some(value) = value {
                dict.set(key, rect(value));
            }
        }
        if let Some(rotate) = page.rotate {
            dict.set("Rotate", rotate);
        }
        if let Some(unit) = page.user_unit {
            dict.set("UserUnit", Object::Real(unit));
        }
        kids.push(d.add_object(dict).into());
    }
    let mut root = dictionary! {
        "Type" => "Pages", "Count" => i64::try_from(pages.len()).unwrap(), "Kids" => kids,
    };
    if let Some(rotate) = tree_rotate {
        root.set("Rotate", rotate);
    }
    d.objects.insert(tree, root.into());
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    d.trailer.set("Root", catalog);
    let path = dir.join("doc.pdf");
    d.save(&path).unwrap();
    path
}

fn numbers(position: Position, margin: Margin) -> PageNumbers {
    PageNumbers {
        position,
        margin,
        format: Format::Number,
        start: 1,
        pages: None,
    }
}

fn op(numbers: PageNumbers) -> DocOp {
    DocOp::PageNumbers(numbers)
}

/// Lo que se ve de una página.
struct Shot {
    image: image::RgbaImage,
}

impl Shot {
    fn new(path: &Path, index: usize) -> Self {
        let doc = pdfium().open(path, None).unwrap();
        let (width, _) = doc.page_size_pt(index);
        let image = doc
            .render_page(index, (width * SCALE).round() as u32)
            .unwrap();
        Self { image }
    }

    fn size(&self) -> (f32, f32) {
        (
            self.image.width() as f32 / SCALE,
            self.image.height() as f32 / SCALE,
        )
    }
}

/// Rectángulo de lo que cambió, como se ve: izquierda, arriba, derecha, abajo (en unidades).
fn changed(before: &Shot, after: &Shot) -> Option<[f32; 4]> {
    assert_eq!(before.image.dimensions(), after.image.dimensions());
    let mut found: Option<[u32; 4]> = None;
    for (x, y, pixel) in after.image.enumerate_pixels() {
        let old = before.image.get_pixel(x, y);
        if (0..3).any(|c| pixel.0[c].abs_diff(old.0[c]) > 90) {
            let f = found.get_or_insert([x, y, x + 1, y + 1]);
            *f = [f[0].min(x), f[1].min(y), f[2].max(x + 1), f[3].max(y + 1)];
        }
    }
    found.map(|f| f.map(|v| v as f32 / SCALE))
}

fn close(found: f32, expected: f32, what: &str) {
    assert!(
        (found - expected).abs() <= TOLERANCE,
        "{what}: {found} en vez de {expected}"
    );
}

/// El número está en `position`, a `margin` unidades de los bordes del rectángulo `area`
/// (izquierda, arriba, derecha, abajo de la página como se ve).
fn assert_placed(found: [f32; 4], area: [f32; 4], position: Position, margin: f32, unit: f32) {
    let [left, top, right, bottom] = found;
    let at = format!("{position:?} {found:?} en {area:?}");
    close(bottom - top, CAP / unit, &format!("alto, {at}"));
    match position {
        Position::TopLeft | Position::TopCenter | Position::TopRight => {
            close(top, area[1] + margin, &format!("arriba, {at}"));
        }
        _ => close(bottom, area[3] - margin, &format!("abajo, {at}")),
    }
    match position {
        Position::TopLeft | Position::BottomLeft => {
            close(left, area[0] + margin, &format!("izquierda, {at}"));
        }
        Position::TopRight | Position::BottomRight => {
            close(right, area[2] - margin, &format!("derecha, {at}"));
        }
        _ => close(
            f32::midpoint(left, right),
            f32::midpoint(area[0], area[2]),
            &format!("centro, {at}"),
        ),
    }
}

/// Numera la única página de `input` con un 8 (una cifra sin apenas blanco a los lados) y
/// comprueba dónde sale. `area`: `None` = la página entera como se ve.
fn check(input: &Path, numbers: PageNumbers, margin: f32, unit: f32, area: Option<[f32; 4]>) {
    let q = common::qpdf().unwrap();
    let position = numbers.position;
    let numbers = PageNumbers {
        start: 8,
        ..numbers
    };
    let outcome = exec(&q, &op(numbers), input, None).unwrap();
    let out = output(&outcome);
    let (before, after) = (Shot::new(input, 0), Shot::new(out, 0));
    let (w, h) = before.size();
    let found = changed(&before, &after).expect("no se ve ningún número");
    assert_placed(
        found,
        area.unwrap_or([0.0, 0.0, w, h]),
        position,
        margin / unit,
        unit,
    );
    fs::remove_file(out).unwrap();
}

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn six_positions_land_inside_margin() {
    let _ = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN], None);

    for position in [
        Position::TopLeft,
        Position::TopCenter,
        Position::TopRight,
        Position::BottomLeft,
        Position::BottomCenter,
        Position::BottomRight,
    ] {
        check(&input, numbers(position, Margin::Medium), 30.0, 1.0, None);
    }
}

#[test]
fn margins_10_30_60() {
    let _ = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN], None);

    for (margin, points) in [
        (Margin::Small, 10.0),
        (Margin::Medium, 30.0),
        (Margin::Large, 60.0),
    ] {
        for position in [Position::TopRight, Position::BottomLeft] {
            check(&input, numbers(position, margin), points, 1.0, None);
        }
    }
}

#[test]
fn rotated_and_cropped_pages() {
    let _ = qpdf_or_skip!();
    let dir = dir();
    for rotate in [0, 90, 180, 270, -90, 450] {
        for inherited in [false, true] {
            let page = Page {
                rotate: (!inherited).then_some(rotate),
                ..CROPPED
            };
            let input = build(dir.path(), &[page], inherited.then_some(rotate));
            let expected = if rotate.rem_euclid(180) == 0 {
                (400.0, 500.0)
            } else {
                (500.0, 400.0)
            };
            assert_eq!(Shot::new(&input, 0).size(), expected, "{rotate}");
            for position in [
                Position::TopLeft,
                Position::BottomRight,
                Position::BottomCenter,
            ] {
                check(&input, numbers(position, Margin::Medium), 30.0, 1.0, None);
            }
        }
    }
}

/// qpdf, al superponer, recorta la página a su `TrimBox`: no se puede perder nada de lo que se ve
/// fuera de él, y el número va dentro.
#[test]
fn trim_box_places_the_number_without_clipping_the_page() {
    let q = qpdf_or_skip!();
    let dir = dir();
    // La página deja 20 a la izquierda, 50 abajo, 30 a la derecha y 10 arriba; al girar, esos
    // márgenes (izquierda, arriba, derecha, abajo como se ve) cambian de sitio.
    for (rotate, insets) in [
        (0, [20.0, 10.0, 30.0, 50.0]),
        (90, [50.0, 20.0, 10.0, 30.0]),
        (180, [30.0, 50.0, 20.0, 10.0]),
        (270, [10.0, 30.0, 50.0, 20.0]),
    ] {
        let page = Page {
            trim: Some([120, 200, 470, 640]),
            rotate: Some(rotate),
            ..CROPPED
        };
        let input = build(dir.path(), &[page], None);
        let (w, h) = Shot::new(&input, 0).size();
        let area = [insets[0], insets[1], w - insets[2], h - insets[3]];
        for position in [Position::TopLeft, Position::BottomRight] {
            // Si se recortara algo, lo que cambió abarcaría media página.
            let wanted = numbers(position, Margin::Small);
            check(&input, wanted, 10.0, 1.0, Some(area));
        }

        // Los recuadros de la página quedan como estaban.
        let wanted = op(numbers(Position::TopLeft, Margin::Small));
        let outcome = exec(&q, &wanted, &input, None).unwrap();
        let out = Document::load(output(&outcome)).unwrap();
        let page = out.get_dictionary(out.get_pages()[&1]).unwrap();
        let read = |key: &[u8]| -> Vec<i64> {
            let array = page.get(key).unwrap().as_array().unwrap();
            array.iter().map(|n| n.as_i64().unwrap()).collect()
        };
        assert_eq!(read(b"TrimBox"), [120, 200, 470, 640]);
        assert_eq!(read(b"CropBox"), [100, 150, 500, 650]);
        assert_eq!(read(b"MediaBox"), [0, 0, 640, 900]);
        fs::remove_file(output(&outcome)).unwrap();
    }
}

#[test]
fn unusual_boxes() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let cases = [
        // Recuadro visible más grande que la página.
        Page {
            crop: Some([-100, -100, 900, 900]),
            ..PLAIN
        },
        // Origen negativo.
        Page {
            media: [-150, -200, 150, 200],
            ..PLAIN
        },
        // Escrito al revés.
        Page {
            media: [300, 400, 0, 0],
            rotate: Some(90),
            ..PLAIN
        },
        // TrimBox mayor que lo que se ve.
        Page {
            trim: Some([0, 0, 600, 800]),
            ..CROPPED
        },
        Page {
            user_unit: Some(2.0),
            ..CROPPED
        },
        Page {
            user_unit: Some(0.5),
            rotate: Some(270),
            ..CROPPED
        },
    ];
    for page in cases {
        let input = build(dir.path(), &[page], None);
        let unit = page.user_unit.unwrap_or(1.0);
        for position in [Position::TopRight, Position::BottomLeft] {
            check(&input, numbers(position, Margin::Large), 60.0, unit, None);
        }
        // Página sin `TrimBox`: la copia tampoco lo tiene.
        let wanted = op(numbers(Position::TopRight, Margin::Large));
        let outcome = exec(&q, &wanted, &input, None).unwrap();
        let out = Document::load(output(&outcome)).unwrap();
        let dict = out.get_dictionary(out.get_pages()[&1]).unwrap();
        assert_eq!(dict.has(b"TrimBox"), page.trim.is_some());
        fs::remove_file(output(&outcome)).unwrap();
    }
}

#[test]
fn mixed_page_sizes() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let pages = [
        PLAIN,
        Page {
            media: [0, 0, 842, 595],
            ..PLAIN
        },
        Page {
            media: [0, 0, 200, 200],
            rotate: Some(180),
            ..PLAIN
        },
        Page {
            rotate: Some(90),
            ..CROPPED
        },
    ];
    let input = build(dir.path(), &pages, None);
    // Empezando en 6: cifras sin apenas blanco a los lados.
    let wanted = op(PageNumbers {
        start: 6,
        ..numbers(Position::BottomRight, Margin::Medium)
    });

    let outcome = exec(&q, &wanted, &input, None).unwrap();

    let out = output(&outcome);
    assert_eq!(name(out), "doc-numerado.pdf");
    for i in 0..pages.len() {
        let (before, after) = (Shot::new(&input, i), Shot::new(out, i));
        let (w, h) = before.size();
        let found = changed(&before, &after).unwrap();
        assert_placed(found, [0.0, 0.0, w, h], Position::BottomRight, 30.0, 1.0);
    }
    assert!(outcome.notices.is_empty(), "{:?}", outcome.notices);
}

/// El texto de cada página sin su `pagina<n>`.
fn stamped(path: &Path) -> Vec<String> {
    read(path, None)
        .text
        .iter()
        .enumerate()
        .map(|(i, text)| {
            text.replace(&format!("pagina{}", i + 1), "")
                .trim()
                .to_owned()
        })
        .collect()
}

#[test]
fn range_and_start() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN; 6], None);
    let wanted = PageNumbers {
        // Desordenadas y repetidas: cuentan una vez, en el orden del documento.
        pages: Some("4-5, 2, 4".to_owned()),
        start: 5,
        ..numbers(Position::BottomCenter, Margin::Medium)
    };

    let outcome = exec(&q, &op(wanted), &input, None).unwrap();

    assert_eq!(stamped(output(&outcome)), ["", "5", "", "6", "7", ""]);
    for i in [0, 2, 5] {
        let (before, after) = (Shot::new(&input, i), Shot::new(output(&outcome), i));
        assert_eq!(changed(&before, &after), None, "página {}", i + 1);
    }
}

#[test]
fn of_total() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN; 3], None);
    let wanted = PageNumbers {
        format: Format::OfTotal,
        ..numbers(Position::BottomCenter, Margin::Medium)
    };

    let all = exec(&q, &op(wanted.clone()), &input, None).unwrap();
    assert_eq!(stamped(output(&all)), ["1 de 3", "2 de 3", "3 de 3"]);

    let some = PageNumbers {
        pages: Some("2-".to_owned()),
        start: 9,
        ..wanted
    };
    let some = exec(&q, &op(some), &input, None).unwrap();
    assert_eq!(stamped(output(&some)), ["", "9 de 10", "10 de 10"]);

    // El texto entero queda centrado.
    let (before, after) = (Shot::new(&input, 0), Shot::new(output(&all), 0));
    let found = changed(&before, &after).unwrap();
    close(f32::midpoint(found[0], found[2]), 150.0, "centro");
}

fn bookmarks(path: &Path, password: Option<&str>) -> Vec<String> {
    let bytes = fs::read(path).unwrap();
    let library = Pdfium::default();
    let doc = library.load_pdf_from_byte_slice(&bytes, password).unwrap();
    doc.bookmarks().iter().filter_map(|b| b.title()).collect()
}

#[test]
fn keeps_bookmarks_links_and_encryption() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let plain = write(
        &dir.path().join("plano.pdf"),
        &common::Spec {
            links: true,
            link_with_appearance: true,
            bookmark: true,
            attachment: true,
            ..spec(2)
        },
    );
    let (user, owner) = ("abre ñ", "dueño");
    let locked = common::encrypt(&q, &plain, "cifrado.pdf", user, owner, &["--print=none"]);
    let restricted = common::encrypt(&q, &plain, "solo.pdf", "", owner, &["--modify=none"]);
    // Algoritmo y permisos, sin las líneas que dicen qué contraseña se dio.
    let encryption = |path: &Path| {
        let args = [
            format!("--password={owner}"),
            "--show-encryption".to_owned(),
            path.to_str().unwrap().to_owned(),
        ];
        let run = q.run(&args, &common::ctx()).unwrap();
        run.stdout
            .lines()
            .filter(|l| !l.contains("password"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let wanted = op(numbers(Position::TopCenter, Margin::Medium));

    for (input, given) in [
        (&plain, None),
        (&locked, Some(user)),
        (&locked, Some(owner)),
        (&restricted, None),
    ] {
        let outcome = exec(&q, &wanted, input, given).unwrap();
        let out = output(&outcome);
        let password = given.filter(|_| input == &locked);
        let seen = read(out, password);
        assert_eq!(seen.links, ["https://example.invalid/x", "page2"]);
        assert_eq!(bookmarks(out, password), ["Capitulo"]);
        assert!(seen.text[0].contains("pagina1"), "{:?}", seen.text);
        assert!(seen.text[0].contains('1') && seen.text[1].contains('2'));
        assert_eq!(seen.encrypted, input != &plain);
        if input == &locked {
            assert!(common::try_read(out, None).is_none());
            assert!(common::try_read(out, Some(owner)).is_some());
            assert!(common::try_read(out, Some(user)).is_some());
        }
        if input != &plain {
            assert_eq!(encryption(out), encryption(input));
        }
        fs::remove_file(out).unwrap();
    }
}

/// Cifrados antiguos: la copia los conserva.
#[test]
fn keeps_old_encryption() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let plain = build(dir.path(), &[PLAIN], None);
    for (file, bits, extra) in [
        ("rc4.pdf", "40", None),
        ("aes.pdf", "128", Some("--use-aes=y")),
    ] {
        let locked = dir.path().join(file);
        let mut args = vec![
            "--allow-weak-crypto".to_owned(),
            "--encrypt".to_owned(),
            "--user-password=u".to_owned(),
            "--owner-password=o".to_owned(),
            format!("--bits={bits}"),
        ];
        args.extend(extra.map(str::to_owned));
        args.extend([
            "--".to_owned(),
            plain.to_str().unwrap().to_owned(),
            locked.to_str().unwrap().to_owned(),
        ]);
        q.run(&args, &common::ctx()).unwrap();
        let wanted = op(numbers(Position::TopCenter, Margin::Medium));

        let outcome = exec(&q, &wanted, &locked, Some("u")).unwrap();

        assert!(common::try_read(output(&outcome), None).is_none());
        assert!(read(output(&outcome), Some("u")).text[0].contains('1'));
    }
}

#[test]
fn signed_input_warns() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(
        &dir.path().join("firmado.pdf"),
        &common::Spec {
            signed: true,
            ..spec(1)
        },
    );
    let wanted = op(numbers(Position::TopLeft, Margin::Small));

    let outcome = exec(&q, &wanted, &input, None).unwrap();

    assert_eq!(outcome.notices, [sp_organize::SIGNED]);
}

#[test]
fn tagged_input_warns() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN], None);
    let mut doc = Document::load(&input).unwrap();
    let tags = doc.add_object(dictionary! { "Type" => "StructTreeRoot" });
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(root)
        .unwrap()
        .set("StructTreeRoot", tags);
    doc.save(&input).unwrap();
    let wanted = op(numbers(Position::TopLeft, Margin::Small));

    let outcome = exec(&q, &wanted, &input, None).unwrap();

    assert_eq!(outcome.notices.len(), 1);
    assert!(outcome.notices[0].contains("accesibilidad"));
}

/// El mismo objeto de página dos veces: cada aparición lleva su número.
#[test]
fn a_page_used_twice_gets_both_numbers() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let trimmed = Page {
        trim: Some([120, 200, 470, 640]),
        ..CROPPED
    };
    let input = build(dir.path(), &[trimmed], None);
    let mut doc = Document::load(&input).unwrap();
    let page = doc.get_pages()[&1];
    let tree = doc.get_dictionary(page).unwrap().get(b"Parent").unwrap();
    let tree = tree.as_reference().unwrap();
    let tree = doc.get_dictionary_mut(tree).unwrap();
    tree.set("Kids", vec![page.into(), page.into()]);
    tree.set("Count", 2);
    doc.save(&input).unwrap();
    let wanted = op(numbers(Position::BottomCenter, Margin::Medium));

    let outcome = exec(&q, &wanted, &input, None).unwrap();

    let text = read(output(&outcome), None).text;
    assert_eq!(text.len(), 2);
    assert!(text[0].contains('1') && !text[0].contains('2'), "{text:?}");
    let second = text[1].replace("pagina1", "");
    assert_eq!(second.trim(), "2", "{text:?}");
}

#[test]
fn keeps_form_fields_and_attachments() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(
        &dir.path().join("campos.pdf"),
        &common::Spec {
            field: Some(common::Field {
                value: "José",
                need_appearances: true,
                drawn: None,
            }),
            attachment: true,
            ..spec(1)
        },
    );
    let wanted = op(numbers(Position::TopLeft, Margin::Small));

    let outcome = exec(&q, &wanted, &input, None).unwrap();

    assert_eq!(read(output(&outcome), None).annotations, 1);
    let doc = Document::load(output(&outcome)).unwrap();
    let catalog = doc.catalog().unwrap();
    assert!(catalog.has(b"AcroForm") && catalog.has(b"Names"));
}

/// Con error no queda ningún archivo (lo comprueba `exec`).
fn refused(input: &Path, numbers: PageNumbers) -> SpError {
    let q = common::qpdf().unwrap();
    let error = exec(&q, &op(numbers), input, None).unwrap_err();
    assert!(error.user_detail, "{error:?}");
    error
}

#[test]
fn bad_range_is_rejected() {
    let _ = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN; 3], None);
    let base = numbers(Position::TopLeft, Margin::Small);

    for pages in ["", "0", "2-9", "uno", "1,,2"] {
        let wanted = PageNumbers {
            pages: Some(pages.to_owned()),
            ..base.clone()
        };
        let code = refused(&input, wanted).code;
        assert_eq!(code, ErrorCode::Unsupported, "{pages}");
    }
    let wanted = PageNumbers {
        start: u32::MAX,
        ..base
    };
    assert_eq!(refused(&input, wanted).code, ErrorCode::Unsupported);
}

#[test]
fn refuses_pages_where_the_number_would_not_be_seen_right() {
    let _ = qpdf_or_skip!();
    let dir = dir();
    let cases = [
        // Un visor y qpdf no giran igual lo que no es un cuarto de vuelta.
        Page {
            rotate: Some(100),
            ..PLAIN
        },
        // El número no cabe.
        Page {
            media: [0, 0, 300, 65],
            ..PLAIN
        },
        Page {
            media: [0, 0, 40, 400],
            ..PLAIN
        },
        // No se ve nada.
        Page {
            media: [0, 0, 0, 0],
            ..PLAIN
        },
        Page {
            crop: Some([400, 500, 500, 600]),
            ..PLAIN
        },
        Page {
            user_unit: Some(-1.0),
            ..PLAIN
        },
    ];
    for page in cases {
        // La página mala es la segunda: se dice cuál es.
        let input = build(dir.path(), &[PLAIN, page], None);
        let error = refused(&input, numbers(Position::BottomRight, Margin::Large));
        assert_eq!(error.code, ErrorCode::Unsupported);
        let detail = error.detail.unwrap();
        assert!(detail.contains("página 2"), "{detail}");
    }
}

#[test]
fn a_bad_page_outside_the_range_does_not_matter() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let odd = Page {
        rotate: Some(45),
        ..PLAIN
    };
    let input = build(dir.path(), &[PLAIN, odd], None);
    let wanted = PageNumbers {
        pages: Some("1".to_owned()),
        ..numbers(Position::BottomRight, Margin::Large)
    };

    let outcome = exec(&q, &op(wanted), &input, None).unwrap();

    assert_eq!(stamped(output(&outcome)), ["1", ""]);
}

#[test]
fn cancel_leaves_no_output() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN], None);
    let token = CancelToken::new();
    token.cancel();
    let wanted = op(numbers(Position::TopLeft, Margin::Small));

    let error = common::exec_with(&q, &wanted, &input, None, &JobCtx::for_test(token)).unwrap_err();

    assert_eq!(error.code, ErrorCode::Cancelled);
}
