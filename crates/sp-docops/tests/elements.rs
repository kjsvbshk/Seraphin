//! Elementos sobre la página (Editar y Firmar). Dónde sale cada uno se mide sobre la página **tal
//! como la muestra el visor**: se dibuja con PDFium antes y después y se compara lo que cambió.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ctx, listing, name, output, pdfium, read, spec, write};
use image::{Rgb as Pixel, Rgba, RgbaImage};
use lopdf::{Document, Object, Stream, dictionary};
use pdfium_render::prelude::Pdfium;
use sp_core::{CancelToken, ErrorCode, JobCtx, JobOutcome, OutputTarget, SpResult};
use sp_docops::{Align, Box2, DocOp, Element, Family, Placed, Request, Rgb, TextStyle, run};
use sp_organize::Qpdf;

const SCALE: f32 = 4.0;
/// Margen, en unidades del visor, entre lo que cambió y lo esperado.
const TOLERANCE: f32 = 1.5;

const BLACK: Rgb = Rgb(0, 0, 0);
const WHITE: Rgb = Rgb(255, 255, 255);
const RED: Rgb = Rgb(255, 0, 0);
const BLUE: Rgb = Rgb(0, 0, 255);

// --- Documentos --------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Page {
    media: [i64; 4],
    crop: Option<[i64; 4]>,
    trim: Option<[i64; 4]>,
    rotate: Option<i64>,
    user_unit: Option<f32>,
}

const PLAIN: Page = Page {
    media: [0, 0, 400, 400],
    crop: None,
    trim: None,
    rotate: None,
    user_unit: None,
};

fn rect_object(r: [i64; 4]) -> Object {
    Object::Array(r.iter().map(|&n| n.into()).collect())
}

/// Páginas en blanco salvo el texto `pagina<n>`, cerca de la esquina inferior izquierda de lo
/// que se ve sin girar.
fn build(dir: &Path, pages: &[Page]) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let font = d.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let resources = d.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let mut kids: Vec<Object> = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let [x0, y0, ..] = page.crop.unwrap_or(page.media);
        let content = format!(
            "BT /F1 6 Tf 0 g {} {} Td (pagina{}) Tj ET",
            x0.max(page.media[0]) + 2,
            y0.max(page.media[1]) + 2,
            i + 1
        );
        let content = d.add_object(Stream::new(lopdf::Dictionary::new(), content.into_bytes()));
        let mut dict = dictionary! {
            "Type" => "Page", "Parent" => tree, "MediaBox" => rect_object(page.media),
            "Resources" => resources, "Contents" => content,
        };
        if let Some(crop) = page.crop {
            dict.set("CropBox", rect_object(crop));
        }
        if let Some(trim) = page.trim {
            dict.set("TrimBox", rect_object(trim));
        }
        if let Some(rotate) = page.rotate {
            dict.set("Rotate", rotate);
        }
        if let Some(unit) = page.user_unit {
            dict.set("UserUnit", Object::Real(unit));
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

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// Imagen de un solo color.
fn picture(path: &Path, width: u32, height: u32, color: [u8; 3]) -> PathBuf {
    image::RgbImage::from_pixel(width, height, Pixel(color))
        .save(path)
        .unwrap();
    path.to_path_buf()
}

/// Cuatro cuadrantes: rojo y verde arriba, azul y negro abajo.
fn quadrants(path: &Path) -> PathBuf {
    image::RgbImage::from_fn(40, 20, |x, y| {
        Pixel(match (x < 20, y < 10) {
            (true, true) => [255, 0, 0],
            (false, true) => [0, 255, 0],
            (true, false) => [0, 0, 255],
            (false, false) => [0, 0, 0],
        })
    })
    .save(path)
    .unwrap();
    path.to_path_buf()
}

// --- Elementos ---------------------------------------------------------------------------------

fn at(x: f32, y: f32, w: f32, h: f32) -> Box2 {
    Box2 { x, y, w, h }
}

fn on(page: u32, element: Element) -> Placed {
    Placed { page, element }
}

fn filled(area: Box2, color: Rgb) -> Element {
    Element::Rect {
        at: area,
        stroke: None,
        fill: Some(color),
        width: 0.0,
    }
}

fn text(area: Box2, text: &str, size: f32) -> Element {
    Element::Text {
        at: area,
        text: text.to_owned(),
        size,
        color: BLACK,
        style: TextStyle::default(),
    }
}

fn line(from: [f32; 2], to: [f32; 2], width: f32, arrow: bool) -> Element {
    Element::Line {
        from,
        to,
        color: BLACK,
        width,
        arrow,
    }
}

fn ink(points: Vec<[f32; 2]>, width: f32) -> Element {
    Element::Ink {
        points,
        color: BLACK,
        width,
    }
}

fn picture_at(area: Box2, source: u32) -> Element {
    Element::Image { at: area, source }
}

// --- Ejecución ---------------------------------------------------------------------------------

/// Ejecuta junto a la entrada y comprueba que esta no cambia, que con error no aparece nada y que
/// el mensaje no lleva rutas.
fn exec_with(
    qpdf: &Qpdf,
    op: &DocOp,
    input: &Path,
    images: &[&Path],
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<JobOutcome> {
    let dir = input.parent().unwrap();
    let (before, files) = (fs::read(input).unwrap(), listing(dir));
    let request = Request {
        input,
        password,
        images,
        pdfium: pdfium(),
        certificate: None,
    };
    let result = run(qpdf, op, &request, &OutputTarget::NextToInput, ctx);
    assert!(fs::read(input).unwrap() == before, "la entrada cambió");
    if let Err(error) = &result {
        assert_eq!(listing(dir), files, "quedó un archivo tras un error");
        let detail = error.detail.clone().unwrap_or_default();
        let shown = dir.to_str().unwrap().trim_start_matches(r"\\?\");
        assert!(!detail.contains(shown), "el error lleva una ruta: {detail}");
    }
    result
}

fn edit(qpdf: &Qpdf, items: Vec<Placed>, input: &Path, images: &[&Path]) -> SpResult<JobOutcome> {
    exec_with(qpdf, &DocOp::Edit { items }, input, images, None, &ctx())
}

/// El mensaje de un rechazo pensado para el usuario.
fn refused(result: SpResult<JobOutcome>, what: &str) -> String {
    let error = result.err().unwrap_or_else(|| panic!("{what}: no falló"));
    assert_eq!(error.code, ErrorCode::Unsupported, "{what}: {error:?}");
    assert!(error.user_detail, "{what}");
    error.detail.unwrap()
}

// --- Lo que se ve ------------------------------------------------------------------------------

struct Shot {
    image: RgbaImage,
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

    /// En unidades del visor.
    fn size(&self) -> (f32, f32) {
        (
            self.image.width() as f32 / SCALE,
            self.image.height() as f32 / SCALE,
        )
    }

    fn color(&self, x: f32, y: f32) -> [u8; 4] {
        self.image
            .get_pixel((x * SCALE) as u32, (y * SCALE) as u32)
            .0
    }
}

/// Píxeles que cambiaron, en unidades.
fn changed_pixels(before: &Shot, after: &Shot) -> Vec<(f32, f32)> {
    assert_eq!(before.image.dimensions(), after.image.dimensions());
    after
        .image
        .enumerate_pixels()
        .filter(|&(x, y, pixel)| {
            let old = before.image.get_pixel(x, y);
            (0..3).any(|c| pixel.0[c].abs_diff(old.0[c]) > 90)
        })
        .map(|(x, y, _)| (x as f32 / SCALE, y as f32 / SCALE))
        .collect()
}

/// Caja (izquierda, arriba, derecha, abajo) de esos píxeles.
fn bounds(pixels: &[(f32, f32)]) -> Option<[f32; 4]> {
    let step = 1.0 / SCALE;
    pixels.iter().fold(None, |found, &(x, y)| {
        let f = found.unwrap_or([x, y, x + step, y + step]);
        Some([
            f[0].min(x),
            f[1].min(y),
            f[2].max(x + step),
            f[3].max(y + step),
        ])
    })
}

/// Cada cosa esperada está donde se dice (izquierda, arriba, derecha, abajo) y no hay nada más.
fn assert_lands(before: &Shot, after: &Shot, expected: &[(&str, [f32; 4], f32)], tag: &str) {
    let mut left = changed_pixels(before, after);
    assert!(!left.is_empty(), "{tag}: no se ve nada");
    for &(what, area, tolerance) in expected {
        const AROUND: f32 = 6.0;
        let (here, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|&(x, y)| {
            x >= area[0] - AROUND
                && x < area[2] + AROUND
                && y >= area[1] - AROUND
                && y < area[3] + AROUND
        });
        left = rest;
        let found = bounds(&here).unwrap_or_else(|| panic!("{tag}: no se ve {what}"));
        assert!(
            found
                .iter()
                .zip(area)
                .all(|(f, e)| (f - e).abs() <= tolerance),
            "{tag}: {what} en {found:?} en vez de {area:?}"
        );
    }
    assert!(
        left.is_empty(),
        "{tag}: algo fuera de sitio {:?}",
        bounds(&left)
    );
}

/// Uno de cada tipo, todos dentro de 400×400 para que quepan con cualquier giro.
fn one_of_each() -> Vec<Element> {
    vec![
        filled(at(20.0, 20.0, 60.0, 40.0), BLACK),
        Element::Ellipse {
            at: at(120.0, 20.0, 60.0, 40.0),
            stroke: None,
            fill: Some(BLACK),
            width: 1.0,
        },
        line([220.0, 30.0], [300.0, 30.0], 6.0, false),
        ink(vec![[20.0, 100.0], [60.0, 140.0], [100.0, 100.0]], 4.0),
        picture_at(at(120.0, 100.0, 80.0, 40.0), 0),
        text(at(220.0, 100.0, 80.0, 30.0), "HHHH", 20.0),
        Element::Rect {
            at: at(20.0, 200.0, 100.0, 60.0),
            stroke: Some(BLACK),
            fill: None,
            width: 4.0,
        },
        line([150.0, 230.0], [250.0, 230.0], 2.0, true),
        filled(at(340.0, 340.0, 40.0, 40.0), BLACK),
    ]
}

/// Dónde tiene que verse cada uno. La línea mide sus extremos redondos; la punta de la flecha,
/// 8 de largo y 8 de ancho; las «HHHH» a 20, 57,8 de ancho (menos el blanco de los lados) y 14,4
/// de alto sobre una línea base a 0,93 · 20 del borde superior de la caja.
fn where_seen() -> Vec<(&'static str, [f32; 4], f32)> {
    vec![
        ("rectángulo", [20.0, 20.0, 80.0, 60.0], TOLERANCE),
        ("elipse", [120.0, 20.0, 180.0, 60.0], TOLERANCE),
        ("línea", [217.0, 27.0, 303.0, 33.0], TOLERANCE),
        ("trazo", [18.0, 98.0, 102.0, 142.0], TOLERANCE),
        ("imagen", [120.0, 100.0, 200.0, 140.0], TOLERANCE),
        ("texto", [221.5, 104.2, 276.3, 118.6], 2.0),
        ("borde", [18.0, 198.0, 122.0, 262.0], TOLERANCE),
        ("flecha", [149.0, 226.0, 250.0, 234.0], TOLERANCE),
        ("esquina", [340.0, 340.0, 380.0, 380.0], TOLERANCE),
    ]
}

// --- Pruebas -----------------------------------------------------------------------------------

#[test]
fn each_element_lands_where_seen() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let four = quadrants(&dir.path().join("cuadrantes.png"));

    // Lo que se ve mide 400×500 sin girar.
    let cropped = Page {
        media: [0, 0, 640, 900],
        crop: Some([100, 150, 500, 650]),
        ..PLAIN
    };
    let mut cases = Vec::new();
    for rotate in [0, 90, 180, 270] {
        for (what, page) in [
            ("recortada", cropped),
            (
                "TrimBox desplazado",
                Page {
                    trim: Some([130, 210, 460, 630]),
                    ..cropped
                },
            ),
            (
                "TrimBox mayor",
                Page {
                    trim: Some([50, 100, 600, 800]),
                    ..cropped
                },
            ),
        ] {
            let size = if rotate % 180 == 0 {
                (400.0, 500.0)
            } else {
                (500.0, 400.0)
            };
            let page = Page {
                rotate: Some(rotate),
                ..page
            };
            cases.push((format!("{what} {rotate}"), page, size));
        }
    }
    cases.extend([
        ("entera".to_owned(), PLAIN, (400.0, 400.0)),
        (
            // Solo se ve lo que también está en el MediaBox.
            "CropBox que se sale".to_owned(),
            Page {
                media: [-100, -50, 300, 450],
                crop: Some([-300, -300, 900, 900]),
                trim: Some([0, 0, 200, 200]),
                rotate: Some(-90),
                ..PLAIN
            },
            (500.0, 400.0),
        ),
        (
            // El visor no aplica la escala: sus coordenadas son las de la página.
            "UserUnit".to_owned(),
            Page {
                rotate: Some(90),
                user_unit: Some(2.0),
                trim: Some([130, 210, 460, 630]),
                ..cropped
            },
            (500.0, 400.0),
        ),
    ]);

    for (tag, page, size) in cases {
        let input = build(dir.path(), &[page]);
        assert_eq!(Shot::new(&input, 0).size(), size, "{tag}");
        let items = one_of_each().into_iter().map(|e| on(1, e)).collect();
        let outcome = edit(&q, items, &input, &[&four]).unwrap();
        let out = output(&outcome);
        assert_eq!(name(out), "doc-editado.pdf");
        let (before, after) = (Shot::new(&input, 0), Shot::new(out, 0));
        assert_lands(&before, &after, &where_seen(), &tag);
        // La imagen (de 120,100 a 200,140) se ve derecha y sin reflejar.
        for (x, y, color) in [
            (140.0, 110.0, [255, 0, 0]),
            (180.0, 110.0, [0, 255, 0]),
            (140.0, 130.0, [0, 0, 255]),
            (180.0, 130.0, [0, 0, 0]),
        ] {
            assert_eq!(after.color(x, y)[..3], color, "{tag}: {x},{y}");
        }
        // PDFium (en `read`) solo extrae de `0,0` a `ancho,alto`: en las recortadas no sirve.
        if tag == "entera" {
            assert!(read(out, None).text[0].contains("HHHH"));
        }
        fs::remove_file(out).unwrap();
    }
}

#[test]
fn diagonal_arrow_points_at_to() {
    let q = qpdf_or_skip!();
    let dir = dir();
    for rotate in [0, 90] {
        let page = Page {
            rotate: Some(rotate),
            ..PLAIN
        };
        let input = build(dir.path(), &[page]);
        // Punta de 16 de largo y 16 de ancho en `to`.
        let (from, to) = ([100.0_f32, 300.0_f32], [300.0_f32, 100.0_f32]);
        let items = vec![on(1, line(from, to, 4.0, true))];
        let outcome = edit(&q, items, &input, &[]).unwrap();
        let after = Shot::new(output(&outcome), 0);
        // A `along` del extremo `end` hacia el otro y a `aside` de la línea.
        let dark = |end: [f32; 2], other: [f32; 2], along: f32, aside: f32| {
            let length = (other[0] - end[0]).hypot(other[1] - end[1]);
            let (ux, uy) = ((other[0] - end[0]) / length, (other[1] - end[1]) / length);
            let x = end[0] + ux * along - uy * aside;
            let y = end[1] + uy * along + ux * aside;
            after.color(x, y)[0] < 128
        };
        for side in [-1.0, 1.0] {
            assert!(dark(to, from, 13.0, 4.5 * side), "{rotate}: punta");
            assert!(!dark(from, to, 13.0, 4.5 * side), "{rotate}: cola");
        }
        assert!(dark(to, from, 2.0, 0.0), "{rotate}");
        assert!(dark(from, to, 13.0, 0.0), "{rotate}");
        // La línea no pasa de la punta.
        assert!(!dark(to, from, -2.0, 0.0), "{rotate}");
        fs::remove_file(output(&outcome)).unwrap();
    }
}

/// Un clic sin mover el ratón llega como el mismo punto repetido.
#[test]
fn repeated_point_draws_a_dot() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    for count in [1, 2, 3, 50] {
        // El segundo son puntos distintos, pero iguales al escribirlos.
        let items = vec![
            on(1, ink(vec![[100.0, 100.0]; count], 10.0)),
            on(
                1,
                ink([[200.0, 0.000_01], [200.0, -0.000_01]].repeat(count), 10.0),
            ),
        ];
        let outcome = edit(&q, items, &input, &[]).unwrap();
        let (before, after) = (Shot::new(&input, 0), Shot::new(output(&outcome), 0));
        assert_lands(
            &before,
            &after,
            &[
                ("punto", [95.0, 95.0, 105.0, 105.0], TOLERANCE),
                ("punto en el borde", [195.0, 0.0, 205.0, 5.0], TOLERANCE),
            ],
            &format!("{count} veces"),
        );
        fs::remove_file(output(&outcome)).unwrap();
    }
}

#[test]
fn draw_order() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN; 2]);
    let area = at(100.0, 100.0, 80.0, 80.0);

    // Mezcladas y desordenadas por página: en cada una manda el orden recibido.
    let items = vec![
        on(2, filled(area, BLUE)),
        on(1, filled(area, RED)),
        on(2, filled(area, RED)),
        on(1, filled(area, BLUE)),
        on(1, text(at(110.0, 120.0, 60.0, 30.0), "HHH", 24.0)),
        on(1, filled(at(140.0, 100.0, 40.0, 80.0), WHITE)),
    ];
    let outcome = edit(&q, items, &input, &[]).unwrap();
    let out = output(&outcome);

    let (first, second) = (Shot::new(out, 0), Shot::new(out, 1));
    assert_eq!(first.color(120.0, 170.0)[..3], [0, 0, 255]);
    assert_eq!(second.color(120.0, 170.0)[..3], [255, 0, 0]);
    // El texto quedó encima del azul y el blanco encima del texto.
    let dark = (110..140)
        .flat_map(|x| (120..150).map(move |y| (x, y)))
        .filter(|&(x, y)| first.color(x as f32, y as f32)[..3] == [0, 0, 0])
        .count();
    assert!(dark > 30, "{dark}");
    for x in 141..179 {
        for y in 101..179 {
            assert_eq!(first.color(x as f32, y as f32)[..3], [255, 255, 255]);
        }
    }
}

/// El límite de «tapar y reescribir»: lo de debajo sigue en el documento.
#[test]
fn cover_hides_but_text_remains_extractable() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let corner = at(0.0, 385.0, 60.0, 15.0);

    let items = vec![on(1, filled(corner, WHITE))];
    let outcome = edit(&q, items, &input, &[]).unwrap();

    let out = output(&outcome);
    let (before, after) = (Shot::new(&input, 0), Shot::new(out, 0));
    assert!(!changed_pixels(&before, &after).is_empty());
    assert!(
        after.image.pixels().all(|p| p.0[..3] == [255, 255, 255]),
        "el texto sigue a la vista"
    );
    assert!(read(out, None).text[0].contains("pagina1"));
}

#[test]
fn multiline_text() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let area = at(100.0, 100.0, 200.0, 100.0);

    // Con fines de línea de Windows y una línea vacía en medio.
    let items = vec![on(1, text(area, "HHHH\r\n\r\nHH\nñandú (€) \\", 20.0))];
    let outcome = edit(&q, items, &input, &[]).unwrap();

    let out = output(&outcome);
    let seen = read(out, None);
    assert!(seen.text[0].contains("ñandú (€) \\"), "{}", seen.text[0]);
    let (before, after) = (Shot::new(&input, 0), Shot::new(out, 0));
    let pixels = changed_pixels(&before, &after);
    // Líneas cada 1,2 · 20 = 24; la línea base de la primera, en 100 + 18,6.
    let band = |line: f32| {
        let baseline = 100.0 + 18.6 + 24.0 * line;
        let inside: Vec<_> = pixels
            .iter()
            .copied()
            .filter(|&(_, y)| y > baseline - 17.0 && y < baseline + 1.0)
            .collect();
        bounds(&inside)
    };
    let first = band(0.0).unwrap();
    assert!((first[1] - 104.24).abs() <= TOLERANCE, "{first:?}");
    assert!((first[3] - 118.6).abs() <= TOLERANCE, "{first:?}");
    assert!((first[2] - first[0] - 54.8).abs() <= 2.0, "{first:?}");
    assert_eq!(band(1.0), None);
    let third = band(2.0).unwrap();
    assert!((third[3] - (118.6 + 48.0)).abs() <= TOLERANCE, "{third:?}");
    assert!((third[2] - third[0] - 25.9).abs() <= 2.0, "{third:?}");
    assert!(band(3.0).is_some());
}

/// La letra elegida llega al PDF: cada línea mide lo que mide su fuente, la alineación a la
/// derecha deja las líneas cortas pegadas al final de la más larga y el subrayado se pinta.
#[test]
fn styled_text_lands_with_its_font() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let styled = |y: f32, text: &str, style: TextStyle| Element::Text {
        at: at(100.0, y, 200.0, 60.0),
        text: text.to_owned(),
        size: 20.0,
        color: BLACK,
        style,
    };
    let mono = TextStyle {
        family: Family::Mono,
        ..TextStyle::default()
    };
    let serif_right = TextStyle {
        family: Family::Serif,
        bold: true,
        italic: true,
        align: Align::Right,
        ..TextStyle::default()
    };
    let underlined = TextStyle {
        underline: true,
        ..TextStyle::default()
    };
    let items = vec![
        on(1, styled(100.0, "HHHH", mono)),
        on(
            1,
            styled(
                160.0,
                "HHHHHH
HH",
                serif_right,
            ),
        ),
        on(1, styled(260.0, "HH", underlined)),
    ];
    let outcome = edit(&q, items, &input, &[]).unwrap();

    let out = output(&outcome);
    assert!(read(out, None).text[0].contains("HHHHHH"));
    let (before, after) = (Shot::new(&input, 0), Shot::new(out, 0));
    let pixels = changed_pixels(&before, &after);
    let band = |top: f32, bottom: f32| {
        let inside: Vec<_> = pixels
            .iter()
            .copied()
            .filter(|&(_, y)| y > top && y < bottom)
            .collect();
        bounds(&inside).unwrap()
    };
    // Courier: cuatro letras de 0,6 · 20 (la última sin su blanco de la derecha).
    let fixed = band(100.0, 120.0);
    assert!((fixed[0] - 100.0).abs() <= 2.0, "{fixed:?}");
    assert!((fixed[2] - fixed[0] - 46.0).abs() <= 4.0, "{fixed:?}");
    // Times negrita cursiva, a la derecha: la línea corta acaba donde la larga.
    let (long, short) = (band(160.0, 180.0), band(184.0, 204.0));
    assert!((long[0] - 100.0).abs() <= 3.0, "{long:?}");
    assert!((short[2] - long[2]).abs() <= 2.0, "{long:?} {short:?}");
    assert!(short[0] - long[0] > 40.0, "{long:?} {short:?}");
    // Subrayado: una raya bajo la línea base (260 + 18,6), del ancho de «HH» en Helvetica.
    let rule = band(279.5, 282.0);
    assert!((rule[2] - rule[0] - 28.9).abs() <= 2.0, "{rule:?}");

    let fonts: Vec<String> = Document::load(out)
        .unwrap()
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| {
            d.get(b"Type")
                .and_then(Object::as_name)
                .is_ok_and(|n| n == b"Font")
        })
        .filter_map(|d| d.get(b"BaseFont").and_then(Object::as_name).ok())
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect();
    for wanted in ["Courier", "Times-BoldItalic", "Helvetica"] {
        assert!(fonts.iter().any(|f| f == wanted), "{wanted} en {fonts:?}");
    }
}

#[test]
fn non_winansi_rejected() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let area = at(10.0, 10.0, 100.0, 50.0);

    let items = vec![
        on(1, text(area, "bien", 12.0)),
        on(1, text(area, "机密\ny 秘", 12.0)),
    ];
    let detail = refused(edit(&q, items, &input, &[]), "chino");
    assert!(
        detail.contains('机') && detail.contains('密') && detail.contains('秘'),
        "{detail}"
    );
    let items = vec![on(1, text(area, "a\tb", 12.0))];
    let detail = refused(edit(&q, items, &input, &[]), "tabulador");
    assert!(detail.contains("control"), "{detail}");
}

#[test]
fn image_shared_once() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN; 3]);
    let red = picture(&dir.path().join("roja.png"), 20, 20, [255, 0, 0]);
    let blue = picture(&dir.path().join("azul.png"), 20, 20, [0, 0, 255]);
    let images = |path: &Path| {
        Document::load(path)
            .unwrap()
            .objects
            .values()
            .filter(|o| {
                matches!(o, Object::Stream(s)
                    if s.dict.get(b"Subtype").and_then(Object::as_name).is_ok_and(|n| n == b"Image"))
            })
            .count()
    };
    let small = at(10.0, 10.0, 30.0, 30.0);
    let other = at(100.0, 10.0, 30.0, 30.0);

    let items = vec![
        on(1, picture_at(small, 0)),
        on(1, picture_at(other, 0)),
        on(2, picture_at(small, 0)),
        on(3, picture_at(small, 0)),
    ];
    // La segunda imagen no la usa nadie: no va.
    let outcome = edit(&q, items.clone(), &input, &[&red, &blue]).unwrap();
    assert_eq!(images(output(&outcome)), 1);
    fs::remove_file(output(&outcome)).unwrap();

    let mut both = items;
    both.push(on(3, picture_at(other, 1)));
    let outcome = edit(&q, both, &input, &[&red, &blue]).unwrap();
    let out = output(&outcome);
    assert_eq!(images(out), 2);
    let third = Shot::new(out, 2);
    assert_eq!(third.color(25.0, 25.0)[..3], [255, 0, 0]);
    assert_eq!(third.color(115.0, 25.0)[..3], [0, 0, 255]);
}

#[test]
fn transparent_image_keeps_transparency() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let half = dir.path().join("firma.png");
    RgbaImage::from_fn(40, 20, |x, _| {
        if x < 20 {
            Rgba([0, 0, 0, 255])
        } else {
            Rgba([255, 0, 0, 0])
        }
    })
    .save(&half)
    .unwrap();

    let items = vec![on(1, picture_at(at(100.0, 100.0, 80.0, 40.0), 0))];
    let outcome = exec_with(&q, &DocOp::Sign { items }, &input, &[&half], None, &ctx()).unwrap();

    let out = output(&outcome);
    assert_eq!(name(out), "doc-firmado.pdf");
    let (before, after) = (Shot::new(&input, 0), Shot::new(out, 0));
    assert_lands(
        &before,
        &after,
        &[("mitad opaca", [100.0, 100.0, 140.0, 140.0], TOLERANCE)],
        "firma",
    );
}

#[test]
fn image_problems_rejected() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let good = picture(&dir.path().join("buena.png"), 4, 4, [0, 0, 0]);
    let item = |source| vec![on(1, picture_at(at(0.0, 0.0, 10.0, 10.0), source))];

    refused(edit(&q, item(0), &input, &[]), "sin imágenes");
    refused(edit(&q, item(1), &input, &[&good]), "índice de más");

    let missing = dir.path().join("nada.png");
    let error = edit(&q, item(0), &input, &[&missing]).unwrap_err();
    assert_eq!(error.code, ErrorCode::Io);
    assert!(error.user_detail);

    let corrupt = dir.path().join("rota.png");
    fs::write(&corrupt, b"esto no es una imagen").unwrap();
    let detail = refused(edit(&q, item(0), &input, &[&corrupt]), "dañada");
    assert!(detail.contains("imagen"), "{detail}");

    // 7000 × 7000 = 49 megapíxeles.
    let big = dir.path().join("enorme.png");
    image::GrayImage::new(7000, 7000).save(&big).unwrap();
    let detail = refused(edit(&q, item(0), &input, &[&big]), "enorme");
    assert!(detail.contains("megapíxeles"), "{detail}");
}

/// PNG con una cabecera válida y datos que no se pueden decodificar.
fn header_only(path: &Path, width: u32, height: u32) -> PathBuf {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        let body = [kind.as_slice(), data].concat();
        let mut crc = flate2::Crc::new();
        crc.update(&body);
        bytes.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
        bytes.extend(body);
        bytes.extend(crc.sum().to_be_bytes());
    };
    let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
    header.extend([8, 0, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", b"no es zlib");
    chunk(b"IEND", b"");
    fs::write(path, bytes).unwrap();
    path.to_path_buf()
}

/// Uno de cada imagen, en la primera página.
fn each_source(count: u32) -> Vec<Placed> {
    (0..count)
        .map(|i| on(1, picture_at(at(10.0, 10.0, 20.0, 20.0), i)))
        .collect()
}

#[test]
fn pixel_budget_is_checked_before_decoding() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    // 40 Mpx cada una: la cuarta pasa del total. Ninguna se puede decodificar.
    let paths: Vec<PathBuf> = (0..4)
        .map(|i| header_only(&dir.path().join(format!("{i}.png")), 8000, 5000))
        .collect();
    let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();

    let detail = refused(edit(&q, each_source(4), &input, &paths), "píxeles");

    assert!(detail.contains("entre todas"), "{detail}");
}

#[test]
fn retained_bytes_are_limited() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    // JPEG diminutos que irían tal cual, con 60 MB de relleno detrás.
    let paths: Vec<PathBuf> = (0..4)
        .map(|i| {
            let path = dir.path().join(format!("{i}.jpg"));
            image::RgbImage::new(8, 8).save(&path).unwrap();
            let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_len(60 * 1024 * 1024).unwrap();
            path
        })
        .collect();
    let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();

    let detail = refused(edit(&q, each_source(4), &input, &paths), "bytes");

    assert!(detail.contains("entre todas"), "{detail}");
}

#[test]
fn repeated_path_is_loaded_once() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let red = picture(&dir.path().join("roja.png"), 20, 20, [255, 0, 0]);
    // El mismo archivo escrito de otra forma.
    let again = dir.path().join(".").join("roja.png");

    let outcome = edit(&q, each_source(3), &input, &[&red, &red, &again]).unwrap();

    let out = output(&outcome);
    let images = Document::load(out)
        .unwrap()
        .objects
        .values()
        .filter(|o| {
            matches!(o, Object::Stream(s)
                if s.dict.get(b"Subtype").and_then(Object::as_name).is_ok_and(|n| n == b"Image"))
        })
        .count();
    assert_eq!(images, 1);
    assert_eq!(Shot::new(out, 0).color(20.0, 20.0)[..3], [255, 0, 0]);
}

#[test]
fn limits_rejected() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN; 2]);
    let good = picture(&dir.path().join("buena.png"), 4, 4, [0, 0, 0]);
    let area = at(10.0, 10.0, 20.0, 20.0);
    let square = filled(area, BLACK);
    let reject = |items: Vec<Placed>, what: &str| {
        refused(edit(&q, items, &input, &[&good]), what);
    };
    let one = |element: Element, what: &str| reject(vec![on(1, element)], what);

    reject(Vec::new(), "sin elementos");
    reject(vec![on(1, square.clone()); 2001], "2001 elementos");
    reject(vec![on(0, square.clone())], "página 0");
    reject(vec![on(3, square.clone())], "página que no existe");

    one(ink(Vec::new(), 1.0), "trazo sin puntos");
    one(ink(vec![[1.0, 1.0]; 20_001], 1.0), "trazo enorme");
    let mut many = vec![on(1, ink(vec![[1.0, 1.0]; 20_000], 1.0)); 10];
    many.push(on(2, ink(vec![[1.0, 1.0]], 1.0)));
    reject(many, "200 001 puntos");

    one(text(area, "", 12.0), "texto vacío");
    one(text(area, " \n ", 12.0), "texto en blanco");
    one(text(area, &"a".repeat(5001), 12.0), "texto enorme");
    one(text(area, "a", 0.0), "tamaño 0");
    one(text(area, "a", 2000.0), "tamaño enorme");

    one(filled(at(0.0, 0.0, 0.0, 10.0), BLACK), "ancho 0");
    one(filled(at(0.0, 0.0, 10.0, -5.0), BLACK), "alto negativo");
    one(filled(at(20_001.0, 0.0, 10.0, 10.0), BLACK), "x lejísimos");
    one(
        filled(at(0.0, 0.0, 10.0, 20_001.0), BLACK),
        "alto lejísimos",
    );
    one(
        line([0.0, -20_001.0], [1.0, 1.0], 1.0, false),
        "punto lejísimos",
    );
    one(
        ink(vec![[0.0, 0.0], [20_001.0, 0.0]], 1.0),
        "trazo lejísimos",
    );
    one(line([0.0, 0.0], [1.0, 1.0], 0.0, false), "grosor 0");
    one(ink(vec![[0.0, 0.0]], -1.0), "grosor negativo");
    one(ink(vec![[0.0, 0.0]], 1001.0), "grosor enorme");
    for (stroke, fill, width) in [
        (None, None, 1.0),
        (Some(BLACK), None, 0.0),
        (Some(BLACK), Some(BLACK), -1.0),
    ] {
        one(
            Element::Rect {
                at: area,
                stroke,
                fill,
                width,
            },
            "rectángulo sin nada que pintar",
        );
        one(
            Element::Ellipse {
                at: area,
                stroke,
                fill,
                width,
            },
            "elipse sin nada que pintar",
        );
    }
    let paths: Vec<&Path> = vec![&good; 51];
    refused(
        edit(&q, vec![on(1, square.clone())], &input, &paths),
        "51 imágenes",
    );

    // Justo en los topes sí se puede.
    let mut most = vec![on(1, square); 1989];
    most.extend(vec![on(1, ink(vec![[5.0, 5.0]; 20_000], 1.0)); 10]);
    most.push(on(2, text(area, &"a".repeat(5000), 12.0)));
    assert_eq!(most.len(), 2000);
    edit(&q, most, &input, &vec![good.as_path(); 50]).unwrap();
}

#[test]
fn nan_rejected() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let good = picture(&dir.path().join("buena.png"), 4, 4, [0, 0, 0]);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut elements = Vec::new();
        for i in 0..4 {
            let mut v = [10.0, 10.0, 20.0, 20.0];
            v[i] = bad;
            let area = at(v[0], v[1], v[2], v[3]);
            elements.extend([
                filled(area, BLACK),
                Element::Ellipse {
                    at: area,
                    stroke: Some(BLACK),
                    fill: None,
                    width: 1.0,
                },
                picture_at(area, 0),
                text(area, "a", 12.0),
                line([v[0], v[1]], [v[2], v[3]], 1.0, true),
                ink(vec![[v[0], v[1]], [v[2], v[3]]], 1.0),
            ]);
        }
        let area = at(1.0, 1.0, 5.0, 5.0);
        elements.extend([
            text(area, "a", bad),
            line([0.0, 0.0], [1.0, 1.0], bad, false),
            ink(vec![[0.0, 0.0]], bad),
            // El grosor se mira aunque no haya borde.
            Element::Rect {
                at: area,
                stroke: None,
                fill: Some(BLACK),
                width: bad,
            },
            Element::Ellipse {
                at: area,
                stroke: Some(BLACK),
                fill: None,
                width: bad,
            },
        ]);
        for element in elements {
            let what = format!("{bad} {element:?}");
            refused(edit(&q, vec![on(1, element)], &input, &[&good]), &what);
        }
    }
}

#[test]
fn sign_rejects_non_image() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let good = picture(&dir.path().join("buena.png"), 4, 4, [0, 0, 0]);
    let area = at(10.0, 10.0, 20.0, 20.0);
    for element in one_of_each() {
        if matches!(element, Element::Image { .. }) {
            continue;
        }
        let items = vec![on(1, picture_at(area, 0)), on(1, element.clone())];
        let result = exec_with(&q, &DocOp::Sign { items }, &input, &[&good], None, &ctx());
        refused(result, &format!("{element:?}"));
    }
}

#[test]
fn keeps_encryption_and_bookmarks() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let mut source = spec(3);
    source.bookmark = true;
    source.links = true;
    let plain = write(&dir.path().join("plano.pdf"), &source);
    let (user, owner) = ("abre ñ", "dueño");
    let locked = common::encrypt(&q, &plain, "cifrado.pdf", user, owner, &["--print=none"]);
    let items = vec![on(2, text(at(20.0, 20.0, 100.0, 30.0), "EDITADO", 20.0))];
    let op = DocOp::Edit { items };

    let outcome = exec_with(&q, &op, &locked, &[], Some(user), &ctx()).unwrap();

    let out = output(&outcome);
    assert!(common::try_read(out, None).is_none());
    assert!(common::try_read(out, Some(owner)).is_some());
    let seen = read(out, Some(user));
    assert!(seen.encrypted);
    assert!(seen.text[1].contains("EDITADO") && seen.text[1].contains("pagina2"));
    assert!(!seen.text[0].contains("EDITADO"));
    assert_eq!(seen.links, ["https://example.invalid/x", "page3"]);
    let bytes = fs::read(out).unwrap();
    let library = Pdfium::default();
    let doc = library
        .load_pdf_from_byte_slice(&bytes, Some(user))
        .unwrap();
    let mark = doc.bookmarks().root().expect("se perdió el marcador");
    assert_eq!(mark.title().as_deref(), Some("Capitulo"));
    assert_eq!(mark.destination().unwrap().page_index().unwrap(), 2);

    let error = exec_with(&q, &op, &locked, &[], None, &ctx()).unwrap_err();
    assert_eq!(error.code, ErrorCode::Password);
}

#[test]
fn signed_input_is_warned() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let mut source = spec(1);
    source.signed = true;
    let input = write(&dir.path().join("a.pdf"), &source);
    let items = vec![on(1, filled(at(1.0, 1.0, 10.0, 10.0), BLACK))];
    let outcome = edit(&q, items, &input, &[]).unwrap();
    assert_eq!(outcome.notices.len(), 1, "{:?}", outcome.notices);
    assert!(outcome.notices[0].contains("firma"));
}

#[test]
fn cancel_leaves_nothing() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = build(dir.path(), &[PLAIN]);
    let token = CancelToken::new();
    token.cancel();
    let op = DocOp::Edit {
        items: vec![on(1, filled(at(1.0, 1.0, 10.0, 10.0), BLACK))],
    };
    let error = exec_with(&q, &op, &input, &[], None, &JobCtx::for_test(token)).unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
}

#[test]
fn debug_never_prints_text() {
    let area = at(1.0, 2.0, 3.0, 4.0);
    let items = vec![
        on(1, text(area, "SECRETO", 12.0)),
        on(1, ink(vec![[7777.0, 8888.0]], 1.0)),
    ];
    let edit = DocOp::Edit {
        items: items.clone(),
    };
    let sign = DocOp::Sign {
        items: items.clone(),
    };
    let shown = format!(
        "{edit:?} {edit:#?} {sign:?} {sign:#?} {items:?} {:#?}",
        items[0]
    );
    for secret in ["SECRETO", "7777", "8888"] {
        assert!(!shown.contains(secret), "{shown}");
    }
}
