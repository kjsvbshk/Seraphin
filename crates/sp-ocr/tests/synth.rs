//! De un resultado de OCR a `PageContent` (glifos sintéticos) y fondo sin texto.
#![allow(clippy::unwrap_used)]

use std::io::Cursor;

use image::{Rgb, RgbImage};
use sp_ocr::{MIN_WORD_CONF, OcrLine, OcrWord, PxRect, Recognized, erase_words, synthetic_page};
use sp_pdf::{Glyph, ImageObj, PageContent, Rect, Rgba};

const DPI: u32 = 300;
/// Puntos por píxel a [`DPI`].
const PT: f32 = 72.0 / DPI as f32;
/// Puntos de letra por píxel de `x_size` (calibrado contra el texto digital del corpus).
const SIZE_PER_PX: f32 = 1.12 * PT;

fn word(text: &str, x0: f32, x1: f32, y0: f32, y1: f32) -> OcrWord {
    OcrWord {
        text: text.to_owned(),
        bbox: PxRect { x0, y0, x1, y1 },
        conf: 95.0,
    }
}

fn line(baseline: f32, x_size: f32, words: Vec<OcrWord>) -> OcrLine {
    OcrLine {
        bbox: PxRect {
            x0: words.first().map_or(0.0, |w| w.bbox.x0),
            y0: baseline - x_size,
            x1: words.last().map_or(0.0, |w| w.bbox.x1),
            y1: baseline,
        },
        baseline,
        x_size,
        words,
    }
}

/// Página A4 a 300 ppp.
fn recognized(lines: Vec<OcrLine>) -> Recognized {
    Recognized {
        rotation: 0,
        width_px: 2480,
        height_px: 3508,
        dpi: DPI,
        lines,
        text_pdf: None,
    }
}

fn texts(page: &PageContent) -> Vec<String> {
    sp_reflow::words(&page.glyphs)
        .into_iter()
        .map(|w| w.text)
        .collect()
}

fn visible(page: &PageContent) -> Vec<&Glyph> {
    page.glyphs.iter().filter(|g| g.ch != ' ').collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn glyphs_take_size_baseline_and_an_equal_share_of_the_word_box() {
    let r = recognized(vec![line(
        248.0,
        50.0,
        vec![word("Hola", 100.0, 220.0, 205.0, 250.0)],
    )]);
    let page = synthetic_page(&r, Vec::new());

    assert!(close(page.width, 2480.0 * PT));
    assert!(close(page.height, 3508.0 * PT));
    assert_eq!(page.unreadable_ratio, 0.0);
    assert_eq!(page.skipped_images, 0);
    assert!(page.paths.is_empty());
    assert_eq!(page.glyphs.len(), 4);
    for (i, g) in page.glyphs.iter().enumerate() {
        assert!(close(g.size, 50.0 * SIZE_PER_PX), "{}", g.size);
        assert!(close(g.baseline, 248.0 * 72.0 / 300.0));
        assert!(close(g.bbox.x0, (100.0 + 30.0 * i as f32) * PT));
        assert!(close(g.bbox.x1, (130.0 + 30.0 * i as f32) * PT));
        assert!(g.bbox.y0 < g.baseline && g.baseline < g.bbox.y1);
        assert_eq!(g.font, "Arial");
        assert_eq!(g.color, Rgba(0, 0, 0, 255));
        assert!(!g.bold && !g.italic);
        assert_eq!(g.rotation_deg, 0.0);
    }
    assert_eq!(page.glyphs.iter().map(|g| g.ch).collect::<String>(), "Hola");
}

#[test]
fn words_two_pixels_apart_stay_separate() {
    let r = recognized(vec![line(
        248.0,
        50.0,
        vec![
            word("Hola", 100.0, 220.0, 205.0, 250.0),
            word("mundo", 222.0, 380.0, 205.0, 250.0),
        ],
    )]);
    let page = synthetic_page(&r, Vec::new());

    assert_eq!(texts(&page), ["Hola", "mundo"]);
    assert_eq!(
        page.glyphs.iter().map(|g| g.ch).collect::<String>(),
        "Hola mundo"
    );
    let glyphs = visible(&page);
    let gap = glyphs[4].bbox.x0 - glyphs[3].bbox.x1;
    assert!(gap >= 0.26 * 12.0 - 1e-3, "hueco {gap}");
}

#[test]
fn overlapping_words_keep_a_gap_and_positive_widths() {
    // La segunda caja empieza antes de que acabe la primera, que es estrechísima.
    let r = recognized(vec![line(
        248.0,
        50.0,
        vec![
            word("i", 100.0, 108.0, 205.0, 250.0),
            word("de", 101.0, 160.0, 205.0, 250.0),
        ],
    )]);
    let page = synthetic_page(&r, Vec::new());

    assert_eq!(texts(&page), ["i", "de"]);
    assert!(page.glyphs.iter().all(|g| g.bbox.x1 > g.bbox.x0));
}

#[test]
fn contiguous_cjk_words_are_one_word() {
    // Pegadas y con el hueco de tinta habitual entre ideogramas (0,2 em).
    for second_x0 in [150.0, 160.0] {
        let r = recognized(vec![line(
            248.0,
            50.0,
            vec![
                word("中", 100.0, 150.0, 200.0, 250.0),
                word("文", second_x0, second_x0 + 50.0, 200.0, 250.0),
            ],
        )]);
        let page = synthetic_page(&r, Vec::new());

        assert_eq!(texts(&page), ["中文"], "x0 = {second_x0}");
        assert!(page.glyphs.iter().all(|g| g.ch != ' '));
    }
}

#[test]
fn distant_cjk_words_and_hangul_words_stay_separate() {
    let r = recognized(vec![
        line(
            248.0,
            50.0,
            vec![
                word("中", 100.0, 150.0, 200.0, 250.0),
                word("文", 600.0, 650.0, 200.0, 250.0),
            ],
        ),
        line(
            400.0,
            50.0,
            vec![
                word("한", 100.0, 150.0, 350.0, 400.0),
                word("글", 152.0, 202.0, 350.0, 400.0),
            ],
        ),
    ]);
    let page = synthetic_page(&r, Vec::new());

    assert_eq!(texts(&page), ["中", "文", "한", "글"]);
}

#[test]
fn line_sizes_near_the_median_are_unified() {
    let lines = [48.0, 50.0, 52.0, 100.0, 70.0]
        .iter()
        .enumerate()
        .map(|(i, &x_size)| {
            let y = 200.0 + 150.0 * i as f32;
            // Las líneas grandes son cortas: no mueven la mediana.
            let text = if x_size > 60.0 { "AB" } else { "texto" };
            line(y, x_size, vec![word(text, 100.0, 300.0, y - x_size, y)])
        })
        .collect();
    let page = synthetic_page(&recognized(lines), Vec::new());

    let size_at = |i: usize| {
        let baseline = (200.0 + 150.0 * i as f32) * PT;
        page.glyphs
            .iter()
            .find(|g| close(g.baseline, baseline))
            .unwrap()
            .size
    };
    assert!(close(size_at(0), 50.0 * SIZE_PER_PX));
    assert!(close(size_at(1), 50.0 * SIZE_PER_PX));
    assert!(close(size_at(2), 50.0 * SIZE_PER_PX));
    // 100 px = 26,88 pt y 70 px = 18,8 pt: lejos de la mediana, al medio punto.
    assert_eq!(size_at(3), 27.0);
    assert_eq!(size_at(4), 19.0);
}

#[test]
fn low_confidence_words_are_omitted() {
    let mut noise = word("ruido", 400.0, 500.0, 205.0, 250.0);
    noise.conf = 10.0;
    let mut limit = word("vale", 600.0, 700.0, 205.0, 250.0);
    limit.conf = MIN_WORD_CONF;
    let mut lost = word("nada", 100.0, 200.0, 505.0, 550.0);
    lost.conf = 29.9;
    let r = recognized(vec![
        line(
            248.0,
            50.0,
            vec![word("Hola", 100.0, 220.0, 205.0, 250.0), noise, limit],
        ),
        line(548.0, 50.0, vec![lost]),
    ]);
    let page = synthetic_page(&r, Vec::new());

    assert_eq!(MIN_WORD_CONF, 30.0);
    assert_eq!(texts(&page), ["Hola", "vale"]);
}

fn image_obj(bbox: Rect, png: Vec<u8>) -> ImageObj {
    ImageObj {
        bbox,
        png,
        from_pattern: false,
        z: 3,
    }
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect { x0, y0, x1, y1 }
}

#[test]
fn small_images_are_kept() {
    let r = recognized(Vec::new());
    let (w, h) = (2480.0 * PT, 3508.0 * PT);
    let logo = image_obj(rect(0.0, 0.0, w, h * 0.1), vec![1]);
    let photo = image_obj(rect(0.0, h * 0.5, w, h * 0.9), vec![2]);
    let page = synthetic_page(&r, vec![logo.clone(), photo.clone()]);

    assert_eq!(page.images, [logo, photo]);
    assert!(page.glyphs.is_empty());
}

#[test]
fn images_that_together_cover_the_page_are_the_scan() {
    let r = recognized(Vec::new());
    let (w, h) = (2480.0 * PT, 3508.0 * PT);
    let whole = image_obj(rect(-2.0, 0.0, w + 2.0, h), vec![1]);
    let logo = image_obj(rect(0.0, 0.0, 40.0, 40.0), vec![2]);
    // Si una sola ya es el escaneo, solo se quita esa.
    assert_eq!(
        synthetic_page(&r, vec![whole.clone(), logo.clone()]).images,
        [logo]
    );
    // Aunque las demás, juntas, también cubran la página.
    let half = |y0: f32| image_obj(rect(0.0, y0, w, y0 + h * 0.5), vec![4]);
    assert_eq!(
        synthetic_page(&r, vec![whole, half(0.0), half(h * 0.5)]).images,
        [half(0.0), half(h * 0.5)]
    );

    // Un escaneo en tiras: ninguna llega al 80 %, juntas sí.
    let strips: Vec<ImageObj> = (0..4)
        .map(|i| {
            let y = h * 0.25 * i as f32;
            image_obj(rect(0.0, y, w, y + h * 0.25), vec![3])
        })
        .collect();
    assert!(synthetic_page(&r, strips.clone()).images.is_empty());
    // Tres de las cuatro tiras: 75 %, se conservan.
    assert_eq!(synthetic_page(&r, strips[..3].to_vec()).images.len(), 3);
}

#[test]
fn images_follow_the_page_when_it_was_turned_upright() {
    let (w, h) = (2480.0 * PT, 3508.0 * PT);
    // Rojo a la izquierda y azul a la derecha.
    let source = RgbImage::from_fn(2, 1, |x, _| {
        if x == 0 {
            Rgb([255, 0, 0])
        } else {
            Rgb([0, 0, 255])
        }
    });
    let mut png = Vec::new();
    source
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    // Caja original (10, 20)-(110, 70); tamaño de la imagen girada y dónde queda el rojo.
    let (red, blue) = (Rgb([255, 0, 0]), Rgb([0, 0, 255]));
    for (rotation, expected, size, first) in [
        (90, rect(w - 70.0, 10.0, w - 20.0, 110.0), (1, 2), red),
        (
            180,
            rect(w - 110.0, h - 70.0, w - 10.0, h - 20.0),
            (2, 1),
            blue,
        ),
        (270, rect(20.0, h - 110.0, 70.0, h - 10.0), (1, 2), blue),
    ] {
        let r = Recognized {
            rotation,
            ..recognized(Vec::new())
        };
        let small = image_obj(rect(10.0, 20.0, 110.0, 70.0), png.clone());
        let broken = image_obj(rect(0.0, 0.0, 50.0, 50.0), vec![1]);
        let page = synthetic_page(&r, vec![small, broken]);

        // La que no se puede decodificar no se puede girar: se cuenta como omitida.
        assert_eq!(page.skipped_images, 1);
        assert_eq!(page.images.len(), 1);
        let kept = &page.images[0];
        assert_eq!(kept.z, 3);
        let b = kept.bbox;
        assert!(
            close(b.x0, expected.x0)
                && close(b.y0, expected.y0)
                && close(b.x1, expected.x1)
                && close(b.y1, expected.y1),
            "{rotation}: {b:?}"
        );
        let turned = image::load_from_memory(&kept.png).unwrap().into_rgb8();
        assert_eq!(turned.dimensions(), size, "{rotation}");
        assert_eq!(turned.get_pixel(0, 0), &first, "{rotation}");
    }
}

const CREAM: Rgb<u8> = Rgb([240, 230, 200]);

fn paint(image: &mut RgbImage, x0: u32, x1: u32, y0: u32, y1: u32) {
    for y in y0..y1 {
        for x in x0..x1 {
            image.put_pixel(x, y, Rgb([0, 0, 0]));
        }
    }
}

#[test]
fn erased_words_take_the_surrounding_colour() {
    let mut image = RgbImage::from_pixel(200, 100, CREAM);
    paint(&mut image, 60, 140, 45, 55);
    // Tinta ajena justo fuera del margen y lejos: no se toca ni contamina el relleno.
    paint(&mut image, 152, 154, 40, 60);
    paint(&mut image, 5, 10, 5, 10);
    // Palabra pegada al borde de la imagen.
    paint(&mut image, 0, 20, 85, 100);
    // Palabra de baja confianza: no habrá texto que la sustituya, así que no se borra.
    paint(&mut image, 175, 185, 15, 25);
    let mut noise = word("??", 170.0, 190.0, 10.0, 30.0);
    noise.conf = 10.0;
    let r = recognized(vec![line(
        55.0,
        20.0,
        vec![
            word("Hola", 50.0, 150.0, 40.0, 60.0),
            word("borde", -4.0, 22.0, 85.0, 104.0),
            noise,
        ],
    )]);

    let erased = erase_words(image.clone(), &r);

    assert_eq!(erased.dimensions(), image.dimensions());
    let near_cream = |p: &Rgb<u8>| p.0.iter().zip(CREAM.0).all(|(&a, b)| a.abs_diff(b) < 10);
    let inside = |x: u32, y: u32, x0: u32, x1: u32, y0: u32, y1: u32| {
        (x0..x1).contains(&x) && (y0..y1).contains(&y)
    };
    for (x, y, pixel) in erased.enumerate_pixels() {
        if inside(x, y, 50, 150, 40, 60) || inside(x, y, 0, 22, 85, 100) {
            assert!(near_cream(pixel), "({x}, {y}) = {pixel:?}");
        }
        // Fuera de las cajas más 2 px no cambia nada.
        if !inside(x, y, 48, 152, 38, 62) && !inside(x, y, 0, 24, 83, 100) {
            assert_eq!(pixel, image.get_pixel(x, y), "({x}, {y})");
        }
    }
}

#[test]
fn erasing_a_box_as_big_as_the_image_does_not_fail() {
    let image = RgbImage::from_pixel(10, 10, CREAM);
    let r = recognized(vec![line(
        8.0,
        8.0,
        vec![word("todo", 0.0, 10.0, 0.0, 10.0)],
    )]);

    assert_eq!(erase_words(image.clone(), &r), image);
}

#[test]
fn blank_words_and_boxes_outside_the_image_are_left_alone() {
    let mut image = RgbImage::from_pixel(100, 100, CREAM);
    // Tinta en los bordes y bajo una «palabra» que solo son espacios.
    paint(&mut image, 0, 2, 40, 60);
    paint(&mut image, 98, 100, 40, 60);
    paint(&mut image, 40, 60, 0, 2);
    paint(&mut image, 40, 60, 98, 100);
    paint(&mut image, 20, 30, 20, 30);
    let r = recognized(vec![line(
        55.0,
        20.0,
        vec![
            word("  ", 18.0, 32.0, 18.0, 32.0),
            word("izquierda", -50.0, 0.0, 40.0, 60.0),
            word("derecha", 100.0, 150.0, 40.0, 60.0),
            word("arriba", 40.0, 60.0, -30.0, -1.0),
            word("abajo", 40.0, 60.0, 101.0, 130.0),
        ],
    )]);

    assert_eq!(erase_words(image.clone(), &r), image);
    assert_eq!(
        texts(&synthetic_page(
            &recognized(vec![line(
                55.0,
                20.0,
                vec![word("  ", 18.0, 32.0, 18.0, 32.0)]
            )]),
            Vec::new()
        )),
        Vec::<String>::new()
    );
}

#[test]
fn usable_words_are_confident_and_visible() {
    assert!(word("a", 0.0, 1.0, 0.0, 1.0).is_usable());
    assert!(!word(" \u{a0}", 0.0, 1.0, 0.0, 1.0).is_usable());
    let mut faint = word("a", 0.0, 1.0, 0.0, 1.0);
    faint.conf = MIN_WORD_CONF - 0.1;
    assert!(!faint.is_usable());
}
