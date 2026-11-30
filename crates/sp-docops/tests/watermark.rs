//! Marca de agua. Dónde y cómo sale se mide sobre la página **tal como se ve**: se dibuja con
//! PDFium antes y después y se compara lo que cambió.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ctx, listing, name, output, pdfium, read, spec, write};
use image::{Rgba, RgbaImage};
use lopdf::{Document, Object, Stream, dictionary};
use sp_core::{ErrorCode, JobOutcome, OutputTarget, SpResult};
use sp_docops::{Content, DocOp, Ink, Layout, Request, Watermark, run};
use sp_organize::Qpdf;

const SCALE: f32 = 4.0;
const TOLERANCE: f32 = 3.0;

#[derive(Clone, Copy)]
struct Page {
    media: [i64; 4],
    crop: Option<[i64; 4]>,
    rotate: Option<i64>,
}

const PLAIN: Page = Page {
    media: [0, 0, 300, 400],
    crop: None,
    rotate: None,
};

fn rect(r: [i64; 4]) -> Object {
    Object::Array(r.iter().map(|&n| n.into()).collect())
}

/// Páginas con un bloque gris y el texto `pagina<n>`.
fn build(dir: &Path, pages: &[Page]) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let font = d.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let resources = d.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let mut kids: Vec<Object> = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let [x0, y0, ..] = page.media;
        let content = format!(
            "0.6 g {} {} 40 25 re f BT /F1 14 Tf 0 g {} {} Td (pagina{}) Tj ET",
            x0 + 100,
            y0 + 200,
            x0 + 10,
            y0 + 10,
            i + 1
        );
        let content = d.add_object(Stream::new(lopdf::Dictionary::new(), content.into_bytes()));
        let mut dict = dictionary! {
            "Type" => "Page", "Parent" => tree, "MediaBox" => rect(page.media),
            "Resources" => resources, "Contents" => content,
        };
        if let Some(crop) = page.crop {
            dict.set("CropBox", rect(crop));
        }
        if let Some(rotate) = page.rotate {
            dict.set("Rotate", rotate);
        }
        kids.push(d.add_object(dict).into());
    }
    d.objects.insert(
        tree,
        dictionary! {
            "Type" => "Pages", "Count" => i64::try_from(pages.len()).unwrap(), "Kids" => kids,
        }
        .into(),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    d.trailer.set("Root", catalog);
    let path = dir.join("doc.pdf");
    d.save(&path).unwrap();
    path
}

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

    /// El color en el punto (en unidades de la página como se ve).
    fn at(&self, x: f32, y: f32) -> [u8; 4] {
        self.image
            .get_pixel((x * SCALE) as u32, (y * SCALE) as u32)
            .0
    }
}

fn differs(before: &Shot, after: &Shot, x: u32, y: u32) -> bool {
    let (a, b) = (before.image.get_pixel(x, y), after.image.get_pixel(x, y));
    (0..3).any(|c| a.0[c].abs_diff(b.0[c]) > 90)
}

/// Rectángulo de lo que cambió: izquierda, arriba, derecha, abajo (en unidades).
fn changed(before: &Shot, after: &Shot) -> Option<[f32; 4]> {
    assert_eq!(before.image.dimensions(), after.image.dimensions());
    let mut found: Option<[u32; 4]> = None;
    for (x, y, _) in after.image.enumerate_pixels() {
        if differs(before, after, x, y) {
            let f = found.get_or_insert([x, y, x + 1, y + 1]);
            *f = [f[0].min(x), f[1].min(y), f[2].max(x + 1), f[3].max(y + 1)];
        }
    }
    found.map(|f| f.map(|v| v as f32 / SCALE))
}

/// Píxeles cambiados en el rectángulo (en unidades).
fn changed_in(before: &Shot, after: &Shot, area: [f32; 4]) -> usize {
    let px = |v: f32| (v * SCALE) as u32;
    let mut count = 0;
    for y in px(area[1])..px(area[3]).min(after.image.height()) {
        for x in px(area[0])..px(area[2]).min(after.image.width()) {
            if differs(before, after, x, y) {
                count += 1;
            }
        }
    }
    count
}

/// Lo más oscuro (canal rojo) dentro de `area` entre lo que era blanco antes.
fn darkest_on_white(before: &Shot, after: &Shot, area: [f32; 4]) -> u8 {
    let px = |v: f32| (v * SCALE) as u32;
    let mut darkest = 255;
    for y in px(area[1])..px(area[3]) {
        for x in px(area[0])..px(area[2]) {
            if before.image.get_pixel(x, y).0[0] > 250 {
                darkest = darkest.min(after.image.get_pixel(x, y).0[0]);
            }
        }
    }
    darkest
}

fn close(found: f32, expected: f32, what: &str) {
    assert!(
        (found - expected).abs() <= TOLERANCE,
        "{what}: {found} en vez de {expected}"
    );
}

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

// --- Marcas ------------------------------------------------------------------------------------

fn text_mark(text: &str, size_pt: f32) -> Watermark {
    Watermark {
        content: Content::Text {
            text: text.to_owned(),
            size_pt,
            ink: Ink::Black,
        },
        layout: Layout::Center,
        angle: 0,
        opacity: 100,
        pages: None,
    }
}

fn image_mark(width_percent: u8) -> Watermark {
    Watermark {
        content: Content::Image { width_percent },
        layout: Layout::Center,
        angle: 0,
        opacity: 100,
        pages: None,
    }
}

/// Ejecuta junto a la entrada y comprueba que esta no cambia, que con error no aparece nada y que
/// el mensaje no lleva rutas.
fn exec_image(
    qpdf: &Qpdf,
    mark: &Watermark,
    input: &Path,
    image: Option<&Path>,
    password: Option<&str>,
) -> SpResult<JobOutcome> {
    let dir = input.parent().unwrap();
    let (before, files) = (fs::read(input).unwrap(), listing(dir));
    let images: Vec<&Path> = image.into_iter().collect();
    let request = Request {
        input,
        password,
        images: &images,
        pdfium: pdfium(),
        certificate: None,
    };
    let op = DocOp::Watermark(mark.clone());
    let result = run(qpdf, &op, &request, &OutputTarget::NextToInput, &ctx());
    assert!(fs::read(input).unwrap() == before, "la entrada cambió");
    if let Err(error) = &result {
        assert_eq!(listing(dir), files, "quedó un archivo tras un error");
        let detail = error.detail.clone().unwrap_or_default();
        let shown = dir.to_str().unwrap().trim_start_matches(r"\\?\");
        assert!(!detail.contains(shown), "el error lleva una ruta: {detail}");
    }
    result
}

fn exec(qpdf: &Qpdf, mark: &Watermark, input: &Path) -> SpResult<JobOutcome> {
    exec_image(qpdf, mark, input, None, None)
}

/// Marca `input` y devuelve la página `index` antes y después.
fn marked(
    q: &Qpdf,
    mark: &Watermark,
    input: &Path,
    image: Option<&Path>,
    index: usize,
) -> (Shot, Shot) {
    let outcome = exec_image(q, mark, input, image, None).unwrap();
    let out = output(&outcome);
    assert!(name(out).ends_with("-marca-de-agua.pdf"), "{}", name(out));
    let shots = (Shot::new(input, index), Shot::new(out, index));
    fs::remove_file(out).unwrap();
    shots
}

// --- Imágenes ----------------------------------------------------------------------------------

fn png(path: &Path, image: &RgbaImage) -> PathBuf {
    image.save(path).unwrap();
    path.to_path_buf()
}

/// Mitad izquierda roja y opaca; derecha verde y transparente.
fn half_transparent(path: &Path) -> PathBuf {
    let image = RgbaImage::from_fn(100, 100, |x, _| {
        if x < 50 {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 255, 0, 0])
        }
    });
    png(path, &image)
}

/// Ruido que no se comprime.
fn noise(path: &Path) -> PathBuf {
    let mut seed = 12345_u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    };
    let image = RgbaImage::from_fn(200, 200, |_, _| Rgba([next(), next(), next(), 255]));
    png(path, &image)
}

/// JPEG de 120×60: mitad izquierda roja, derecha azul; con `orientation` EXIF si se da.
fn jpeg(path: &Path, orientation: Option<u16>) -> PathBuf {
    let image = image::RgbImage::from_fn(120, 60, |x, _| {
        if x < 60 {
            image::Rgb([255, 0, 0])
        } else {
            image::Rgb([0, 0, 255])
        }
    });
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode_image(&image)
        .unwrap();
    if let Some(value) = orientation {
        // APP1 «Exif» con una sola etiqueta (0x0112) en TIFF little endian.
        let mut exif = vec![b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0];
        exif.extend_from_slice(&[1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0]);
        exif.extend_from_slice(&value.to_le_bytes());
        exif.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let length = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
        let mut segment = vec![0xFF, 0xE1, length[0], length[1]];
        segment.extend(exif);
        bytes.splice(2..2, segment);
    }
    fs::write(path, bytes).unwrap();
    path.to_path_buf()
}

/// Filtro y espacio de color de cada imagen del PDF.
fn images(path: &Path) -> Vec<(Option<String>, Option<String>)> {
    let doc = Document::load(path).unwrap();
    let text = |s: &Stream, key: &[u8]| {
        s.dict
            .get(key)
            .ok()
            .and_then(|v| v.as_name().ok())
            .map(|n| String::from_utf8_lossy(n).into_owned())
    };
    doc.objects
        .values()
        .filter_map(|o| match o {
            Object::Stream(s) if text(s, b"Subtype").as_deref() == Some("Image") => {
                Some((text(s, b"Filter"), text(s, b"ColorSpace")))
            }
            _ => None,
        })
        .collect()
}

// --- Pruebas -----------------------------------------------------------------------------------

#[test]
fn text_appears_on_chosen_pages() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN; 4]);
    let mark = Watermark {
        pages: Some("2,4".to_owned()),
        ..text_mark("BORRADOR", 40.0)
    };
    let outcome = exec(&q, &mark, &input).unwrap();
    let out = output(&outcome);
    let seen = read(out, None);
    for (i, text) in seen.text.iter().enumerate() {
        assert_eq!(text.contains("BORRADOR"), i == 1 || i == 3, "{i}: {text}");
        assert!(text.contains(&format!("pagina{}", i + 1)), "{text}");
    }
    for index in 0..4 {
        let (before, after) = (Shot::new(&input, index), Shot::new(out, index));
        let found = changed(&before, &after);
        if index == 1 || index == 3 {
            // «BORRADOR» a 40 pt mide 231 pt (228 de tinta) y las mayúsculas 28,7, centrado en la página.
            let [left, top, right, bottom] = found.expect("no se ve la marca");
            close(right - left, 228.0, "ancho");
            close(bottom - top, 28.7, "alto");
            close(f32::midpoint(left, right), 150.0, "centro x");
            close(f32::midpoint(top, bottom), 200.0, "centro y");
        } else {
            assert!(found.is_none(), "la página {} cambió: {found:?}", index + 1);
        }
    }
}

#[test]
fn accents_ok_and_cjk_rejected() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);

    let outcome = exec(&q, &text_mark("Confidencial ñandú", 30.0), &input).unwrap();
    assert!(read(output(&outcome), None).text[0].contains("Confidencial ñandú"));
    fs::remove_file(output(&outcome)).unwrap();

    let error = exec(&q, &text_mark("机密 y 秘", 30.0), &input).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(error.user_detail);
    let detail = error.detail.unwrap();
    assert!(detail.contains('机') && detail.contains('秘'), "{detail}");

    let long = "a".repeat(101);
    for (text, size, angle, opacity) in [
        ("", 30.0, 0, 50),
        ("   ", 30.0, 0, 50),
        (long.as_str(), 30.0, 0, 50),
        ("dos\nlíneas", 30.0, 0, 50),
        ("x", 11.0, 0, 50),
        ("x", 201.0, 0, 50),
        ("x", f32::NAN, 0, 50),
        ("x", 30.0, 30, 50),
        ("x", 30.0, 0, 9),
        ("x", 30.0, 0, 101),
    ] {
        let mark = Watermark {
            angle,
            opacity,
            ..text_mark(text, size)
        };
        let error = exec(&q, &mark, &input).unwrap_err();
        assert_eq!(
            error.code,
            ErrorCode::Unsupported,
            "{text:?} {size} {angle} {opacity}"
        );
        assert!(error.user_detail);
    }
    let image = half_transparent(&dir.path().join("a.png"));
    let error = exec_image(&q, &image_mark(9), &input, Some(&image), None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
    let error = exec_image(&q, &image_mark(101), &input, Some(&image), None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
}

#[test]
fn opacity_and_angle_in_stamp() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);

    // Negro al 30 % sobre blanco: gris de 255 · 0,7 = 178.
    let (before, solid) = marked(&q, &text_mark("BORRADOR", 40.0), &input, None, 0);
    let area = changed(&before, &solid).unwrap();
    assert!(darkest_on_white(&before, &solid, area) < 40);
    let faint = Watermark {
        opacity: 30,
        ..text_mark("BORRADOR", 40.0)
    };
    let (before, after) = marked(&q, &faint, &input, None, 0);
    let darkest = darkest_on_white(&before, &after, area);
    assert!((165..=195).contains(&darkest), "{darkest}");

    // A 45 grados, subiendo hacia la derecha: la caja es cuadrada y el texto la cruza.
    let turned = Watermark {
        angle: 45,
        ..text_mark("BORRADOR", 40.0)
    };
    let (before, after) = marked(&q, &turned, &input, None, 0);
    let [left, top, right, bottom] = changed(&before, &after).unwrap();
    let side = (228.0 + 28.7) * std::f32::consts::FRAC_1_SQRT_2;
    // Las letras redondas no llenan las esquinas de la caja: algo menos que el cálculo exacto.
    assert!((right - left - side).abs() < 7.0, "{}", right - left);
    assert!((bottom - top - side).abs() < 7.0, "{}", bottom - top);
    // Arriba a la derecha hay tinta; arriba a la izquierda, no.
    assert!(changed_in(&before, &after, [right - 40.0, top, right, top + 40.0]) > 50);
    assert_eq!(
        changed_in(&before, &after, [left, top, left + 40.0, top + 40.0]),
        0
    );
}

#[test]
fn tile_covers_page() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    for angle in [0, 45] {
        let mark = Watermark {
            layout: Layout::Tile,
            angle,
            ..text_mark("COPIA", 24.0)
        };
        let (before, after) = marked(&q, &mark, &input, None, 0);
        let (w, h) = after.size();
        let [left, top, right, bottom] = changed(&before, &after).unwrap();
        assert!(left < 20.0 && top < 20.0 && right > w - 20.0 && bottom > h - 20.0);
        // Ninguna novena parte de la página queda sin marca.
        for row in 0..3 {
            for column in 0..3 {
                let area = [
                    w / 3.0 * column as f32,
                    h / 3.0 * row as f32,
                    w / 3.0 * (column + 1) as f32,
                    h / 3.0 * (row + 1) as f32,
                ];
                assert!(changed_in(&before, &after, area) > 50, "{angle} {area:?}");
            }
        }
    }
}

#[test]
fn image_with_alpha_keeps_transparency() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let image = half_transparent(&dir.path().join("mitad.png"));
    // 50 % de 300 = 150 de ancho y alto, centrada: de 75 a 225 y de 125 a 275.
    let (before, after) = marked(&q, &image_mark(50), &input, Some(&image), 0);
    let [left, top, right, bottom] = changed(&before, &after).unwrap();
    close(left, 75.0, "izquierda");
    close(top, 125.0, "arriba");
    close(bottom, 275.0, "abajo");
    // Solo se ve la mitad opaca: la verde transparente no cambia nada.
    close(right, 150.0, "derecha");
    let red = after.at(110.0, 240.0);
    assert!(red[0] > 200 && red[1] < 60, "{red:?}");
    assert_eq!(after.at(200.0, 240.0), before.at(200.0, 240.0));

    // Con opacidad del 50 % el rojo se mezcla con el blanco.
    let mark = Watermark {
        opacity: 50,
        ..image_mark(50)
    };
    let (_, after) = marked(&q, &mark, &input, Some(&image), 0);
    let mixed = after.at(110.0, 240.0);
    assert!(
        mixed[0] > 230 && (110..150).contains(&mixed[1]),
        "{mixed:?}"
    );
}

#[test]
fn jpeg_with_exif_orientation() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let image = jpeg(&dir.path().join("foto.jpg"), Some(6));
    // 30 % de 300 = 90 de ancho. Con orientación 6 se ve de pie: 60×120 → 90×180, con el rojo
    // (la izquierda del archivo) arriba y el azul abajo.
    let (before, after) = marked(&q, &image_mark(30), &input, Some(&image), 0);
    let [left, top, right, bottom] = changed(&before, &after).unwrap();
    close(left, 105.0, "izquierda");
    close(right, 195.0, "derecha");
    close(top, 110.0, "arriba");
    close(bottom, 290.0, "abajo");
    let (up, down) = (after.at(150.0, 140.0), after.at(150.0, 260.0));
    assert!(up[0] > 200 && up[2] < 80, "{up:?}");
    assert!(down[2] > 200 && down[0] < 80, "{down:?}");

    // Sin EXIF se ve apaisada: 90×45.
    let plain = jpeg(&dir.path().join("ancha.jpg"), None);
    let (before, after) = marked(&q, &image_mark(30), &input, Some(&plain), 0);
    let [left, top, right, bottom] = changed(&before, &after).unwrap();
    close(right - left, 90.0, "ancho");
    close(bottom - top, 45.0, "alto");
}

#[test]
fn jpeg_without_exif_is_embedded_as_is() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let image = jpeg(&dir.path().join("ancha.jpg"), None);
    let outcome = exec_image(&q, &image_mark(30), &input, Some(&image), None).unwrap();
    assert_eq!(
        images(output(&outcome)),
        [(Some("DCTDecode".to_owned()), Some("DeviceRGB".to_owned()))]
    );
}

#[test]
fn image_shared_once() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let image = noise(&dir.path().join("ruido.png"));
    let one = build(dir.path(), &[PLAIN]);
    let more = dir.path().join("seis");
    fs::create_dir(&more).unwrap();
    let six = build(&more, &[PLAIN; 6]);

    let small = exec_image(&q, &image_mark(50), &one, Some(&image), None).unwrap();
    let big = exec_image(&q, &image_mark(50), &six, Some(&image), None).unwrap();
    let (small, big) = (output(&small), output(&big));
    assert_eq!(images(big).len(), 1);
    // La imagen pesa más de 100 kB y no se comprime: seis copias serían medio megabyte más.
    assert!(fs::metadata(&image).unwrap().len() > 100_000);
    let growth = fs::metadata(big).unwrap().len() - fs::metadata(small).unwrap().len();
    let pages_alone = fs::metadata(&six).unwrap().len() - fs::metadata(&one).unwrap().len();
    assert!(growth < pages_alone + 20_000, "{growth} {pages_alone}");
    assert_eq!(read(big, None).text.len(), 6);
}

#[test]
fn rotated_page() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let image = jpeg(&dir.path().join("foto.jpg"), None);
    for (media, crop) in [
        ([0, 0, 300, 400], None),
        ([0, 0, 640, 900], Some([100, 150, 500, 650])),
    ] {
        for rotate in [0, 90, 180, 270, -90] {
            let page = Page {
                media,
                crop,
                rotate: Some(rotate),
            };
            let input = build(dir.path(), &[page]);
            let tag = format!("{rotate} {crop:?}");

            // Texto: centrado en lo que se ve y derecho tal como se ve, gire lo que gire la página.
            let (before, after) = marked(&q, &text_mark("BORRADOR", 40.0), &input, None, 0);
            let (w, h) = after.size();
            let [left, top, right, bottom] = changed(&before, &after).unwrap();
            close(f32::midpoint(left, right), w / 2.0, &format!("x {tag}"));
            close(f32::midpoint(top, bottom), h / 2.0, &format!("y {tag}"));
            close(right - left, 228.0, &format!("ancho {tag}"));
            close(bottom - top, 28.7, &format!("alto {tag}"));

            // Imagen apaisada 2:1, roja a la izquierda: el 40 % del ancho visible, también
            // derecha tal como se ve.
            let (before, after) = marked(&q, &image_mark(40), &input, Some(&image), 0);
            let [left, top, right, bottom] = changed(&before, &after).unwrap();
            let wide = w * 0.4;
            close(right - left, wide, &format!("imagen ancho {tag}"));
            close(bottom - top, wide / 2.0, &format!("imagen alto {tag}"));
            close(
                f32::midpoint(left, right),
                w / 2.0,
                &format!("imagen x {tag}"),
            );
            close(
                f32::midpoint(top, bottom),
                h / 2.0,
                &format!("imagen y {tag}"),
            );
            let at = |fx: f32| after.at(left + (right - left) * fx, f32::midpoint(top, bottom));
            let (red, blue) = (at(0.25), at(0.75));
            assert!(red[0] > 200 && red[2] < 80, "{tag} {red:?}");
            assert!(blue[2] > 200 && blue[0] < 80, "{tag} {blue:?}");

            // Mosaico: cubre la página girada.
            let mark = Watermark {
                layout: Layout::Tile,
                ..text_mark("COPIA", 24.0)
            };
            let (before, after) = marked(&q, &mark, &input, None, 0);
            let [left, top, right, bottom] = changed(&before, &after).unwrap();
            assert!(
                left < 20.0 && top < 20.0 && right > w - 20.0 && bottom > h - 20.0,
                "{tag}"
            );
        }
    }
}

#[test]
fn huge_image_rejected() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    // 7000 × 7000 = 49 megapíxeles, que apenas pesan en disco.
    let big = dir.path().join("enorme.png");
    image::GrayImage::new(7000, 7000).save(&big).unwrap();
    let error = exec_image(&q, &image_mark(50), &input, Some(&big), None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(error.detail.unwrap().contains("megapíxeles"));
}

#[test]
fn missing_image_rejected() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);

    // Sin imagen.
    let error = exec_image(&q, &image_mark(50), &input, None, None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
    // Que no existe.
    let missing = dir.path().join("nada.png");
    let error = exec_image(&q, &image_mark(50), &input, Some(&missing), None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Io);
    // Una carpeta.
    let folder = dir.path().join("carpeta.png");
    fs::create_dir(&folder).unwrap();
    let error = exec_image(&q, &image_mark(50), &input, Some(&folder), None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Io);
    // Dañada, truncada, de otro tipo y con otra extensión.
    let corrupt = dir.path().join("rota.png");
    fs::write(&corrupt, b"esto no es una imagen").unwrap();
    let valid = half_transparent(&dir.path().join("buena.png"));
    let cut = dir.path().join("cortada.png");
    let bytes = fs::read(&valid).unwrap();
    fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let text = dir.path().join("nota.txt");
    fs::write(&text, &bytes).unwrap();
    let gif = dir.path().join("a.gif");
    image::RgbaImage::new(4, 4).save(&gif).unwrap();
    for bad in [&corrupt, &cut, &text, &gif] {
        let error = exec_image(&q, &image_mark(50), &input, Some(bad), None).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported, "{bad:?}");
        assert!(error.user_detail);
        assert!(error.detail.unwrap().contains("imagen"));
    }
}

#[test]
fn keeps_encryption() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let plain = write(&dir.path().join("plano.pdf"), &spec(2));
    let (user, owner) = ("abre ñ", "dueño");
    let locked = common::encrypt(&q, &plain, "cifrado.pdf", user, owner, &["--print=none"]);
    let image = half_transparent(&dir.path().join("mitad.png"));

    for mark in [text_mark("RESERVADO", 30.0), image_mark(30)] {
        let outcome = exec_image(&q, &mark, &locked, Some(&image), Some(user)).unwrap();
        let out = output(&outcome);
        assert!(common::try_read(out, None).is_none());
        let seen = read(out, Some(user));
        assert!(seen.encrypted);
        assert!(seen.text[0].contains("pagina1"));
        if matches!(mark.content, Content::Text { .. }) {
            assert!(seen.text[1].contains("RESERVADO"));
        }
        assert!(common::try_read(out, Some(owner)).is_some());
        fs::remove_file(out).unwrap();
    }
    let error = exec_image(&q, &text_mark("x", 30.0), &locked, None, None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Password);
}

// --- Formatos de imagen ------------------------------------------------------------------------

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/img")
        .join(name)
}

/// Pone `image` al 50 % del ancho de una página de 300 y devuelve la página antes y después. Con
/// 40×20 de origen, sale de 75 a 225 en horizontal y de 162,5 a 237,5 en vertical.
fn stamped(q: &Qpdf, image: &Path) -> (Shot, Shot) {
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    marked(q, &image_mark(50), &input, Some(image), 0)
}

#[test]
fn cmyk_jpeg_keeps_its_colours() {
    let q = qpdf_or_skip!();
    // Izquierda cian y derecha amarillo: un negativo saldría rojo y azul.
    let (before, after) = stamped(&q, &fixture("cmyk-adobe.jpg"));
    let [left, ..] = changed(&before, &after).unwrap();
    close(left, 75.0, "izquierda");
    let (cyan, yellow) = (after.at(110.0, 200.0), after.at(190.0, 200.0));
    assert!(cyan[0] < 90 && cyan[1] > 170 && cyan[2] > 170, "{cyan:?}");
    assert!(
        yellow[2] < 90 && yellow[0] > 170 && yellow[1] > 170,
        "{yellow:?}"
    );
}

#[test]
fn gray_jpeg_is_embedded_as_gray() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let gray =
        image::GrayImage::from_fn(40, 20, |x, _| image::Luma([if x < 20 { 30 } else { 200 }]));
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode_image(&gray)
        .unwrap();
    let path = dir.path().join("gris.jpg");
    fs::write(&path, bytes).unwrap();
    let outcome = exec_image(&q, &image_mark(50), &input, Some(&path), None).unwrap();
    assert_eq!(
        images(output(&outcome)),
        [(Some("DCTDecode".to_owned()), Some("DeviceGray".to_owned()))]
    );
    let after = Shot::new(output(&outcome), 0);
    let (dark, light) = (after.at(110.0, 200.0), after.at(190.0, 200.0));
    assert!(dark[0] < 60 && dark[0] == dark[2], "{dark:?}");
    assert!((180..230).contains(&light[0]), "{light:?}");
}

#[test]
fn sixteen_bit_png_keeps_its_colours() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let wide = image::ImageBuffer::from_fn(40, 20, |x, _| {
        if x < 20 {
            image::Rgb([65535_u16, 0, 0])
        } else {
            image::Rgb([0, 0, 65535])
        }
    });
    let path = dir.path().join("16bit.png");
    wide.save(&path).unwrap();
    let (_, after) = stamped(&q, &path);
    let (red, blue) = (after.at(110.0, 200.0), after.at(190.0, 200.0));
    assert!(red[0] > 230 && red[1] < 30 && red[2] < 30, "{red:?}");
    assert!(blue[2] > 230 && blue[0] < 30 && blue[1] < 30, "{blue:?}");
}

#[test]
fn palette_png_keeps_transparency() {
    let q = qpdf_or_skip!();
    let (before, after) = stamped(&q, &fixture("paleta-transparente.png"));
    let red = after.at(110.0, 200.0);
    assert!(red[0] > 230 && red[1] < 30 && red[2] < 30, "{red:?}");
    // La mitad verde es transparente.
    assert_eq!(after.at(190.0, 200.0), before.at(190.0, 200.0));
    let [_, _, right, _] = changed(&before, &after).unwrap();
    close(right, 150.0, "derecha");
}

#[test]
fn gray_alpha_png_keeps_transparency() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let image = image::GrayAlphaImage::from_fn(40, 20, |x, _| {
        if x < 20 {
            image::LumaA([0, 255])
        } else {
            image::LumaA([255, 0])
        }
    });
    let path = dir.path().join("gris-alfa.png");
    image.save(&path).unwrap();
    let (before, after) = stamped(&q, &path);
    let dark = after.at(110.0, 200.0);
    assert!(dark[0] < 30 && dark[1] < 30 && dark[2] < 30, "{dark:?}");
    assert_eq!(after.at(190.0, 200.0), before.at(190.0, 200.0));
}
