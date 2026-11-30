//! Extracción de contenido de página (glifos, imágenes, caminos) sobre el corpus `docs/examples`.
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::path::PathBuf;

use sp_pdf::{BackgroundRemove, Glyph, PageContent, PathKind, Rect, test_service};

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

const XLS: Role = Role::Spreadsheet;
const PPT: Role = Role::Presentation;
const MANUAL: Role = Role::Manual;

fn page(name: Role, index: usize) -> PageContent {
    let svc = test_service();
    let doc = svc.open(&example(name), None).unwrap();
    doc.extract_page(index).unwrap()
}

fn text_of(glyphs: &[Glyph]) -> String {
    glyphs.iter().map(|g| g.ch).collect()
}

/// Glifos de la primera aparición de `phrase` en el texto concatenado de la página.
fn glyphs_of<'a>(content: &'a PageContent, phrase: &str) -> &'a [Glyph] {
    let chars: Vec<char> = content.glyphs.iter().map(|g| g.ch).collect();
    let needle: Vec<char> = phrase.chars().collect();
    let start = chars
        .windows(needle.len())
        .position(|w| w == needle.as_slice())
        .unwrap_or_else(|| panic!("no aparece «{phrase}» en {:?}", text_of(&content.glyphs)));
    &content.glyphs[start..start + needle.len()]
}

fn union_of(glyphs: &[Glyph]) -> Rect {
    glyphs
        .iter()
        .skip(1)
        .fold(glyphs[0].bbox, |r, g| r.union(&g.bbox))
}

#[test]
fn rect_geometry_helpers() {
    let a = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 10.0,
        y1: 5.0,
    };
    let b = Rect {
        x0: 8.0,
        y0: 4.0,
        x1: 20.0,
        y1: 30.0,
    };
    let c = Rect {
        x0: 11.0,
        y0: 0.0,
        x1: 12.0,
        y1: 1.0,
    };
    assert_eq!(a.width(), 10.0);
    assert_eq!(a.height(), 5.0);
    assert!(a.intersects(&b));
    assert!(!a.intersects(&c));
    assert_eq!(
        a.union(&b),
        Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 20.0,
            y1: 30.0
        }
    );
}

#[test]
fn xls_page0_text_fonts_and_styles() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let p = page(XLS, 0);
    assert!(p.width < p.height, "A4 vertical: {}×{}", p.width, p.height);
    let text = text_of(&p.glyphs);
    assert!(text.contains("Hallazgos brutos detectados"), "{text}");
    assert!(text.contains("163"), "{text}");

    let title = glyphs_of(&p, "Anexo de Hallazgos");
    let label = glyphs_of(&p, "Herramienta:");
    for g in title.iter().filter(|g| !g.ch.is_whitespace()) {
        assert!(g.bold, "{g:?}");
        assert!(g.font.starts_with("Carlito"), "sin prefijo: {}", g.font);
        assert!(g.size > label[0].size, "{} <= {}", g.size, label[0].size);
    }
    assert!(!label[0].font.contains('+'), "{}", label[0].font);

    let date = glyphs_of(&p, "Fecha del análisis");
    assert!(date.iter().all(|g| g.italic), "{:?}", date[0]);
}

#[test]
fn glyph_boxes_use_top_left_origin() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let p = page(XLS, 0);
    let title = union_of(glyphs_of(&p, "Anexo de Hallazgos"));
    // El título está arriba: con origen arriba-izquierda su y es pequeña.
    assert!(title.y0 < p.height / 4.0, "{title:?}");
    assert!(title.y0 < title.y1);
    let g = glyphs_of(&p, "Anexo")[0].clone();
    assert!(
        g.baseline > g.bbox.y0 && g.baseline <= g.bbox.y1 + 0.5,
        "{g:?}"
    );
}

#[test]
fn glyph_boxes_have_line_box_height_not_bogus_font_metrics() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    // Carlito declara 1536/−512 (2,048 em) en su FontDescriptor: la caja no debe heredarlo.
    let p = page(XLS, 0);
    for g in p.glyphs.iter().filter(|g| g.rotation_deg == 0.0) {
        assert!(g.bbox.height() <= 1.3 * g.size + 0.01, "{g:?}");
        assert!(g.baseline - g.bbox.y0 <= 1.0 * g.size + 0.01, "{g:?}");
        assert!(g.bbox.y0 < g.baseline && g.baseline < g.bbox.y1, "{g:?}");
    }
}

#[test]
fn xls_page0_filled_rects_and_severity_colour() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let p = page(XLS, 0);
    let coloured: Vec<_> = p
        .paths
        .iter()
        .filter(|o| o.kind == PathKind::FilledRect)
        .filter(|o| o.fill.is_some_and(|c| (c.0, c.1, c.2) != (255, 255, 255)))
        .collect();
    assert!(coloured.len() >= 6, "{coloured:?}");
    let critica = union_of(glyphs_of(&p, "Crítica"));
    assert!(
        coloured.iter().any(|o| {
            let c = o.fill.unwrap();
            o.bbox.intersects(&critica) && c.0 > 150 && c.1 < 80
        }),
        "sin relleno rojo bajo «Crítica» {critica:?}"
    );
}

#[test]
fn xls_has_no_unreadable_text() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let svc = test_service();
    let doc = svc.open(&example(XLS), None).unwrap();
    for i in 0..doc.page_count() {
        let p = doc.extract_page(i).unwrap();
        assert_eq!(p.unreadable_ratio, 0.0, "página {i}");
    }
}

#[test]
fn ppt_page0_is_landscape_with_an_image() {
    sp_examples::skip_unless!(Role::Presentation);
    let p = page(PPT, 0);
    assert!(p.width > p.height, "{}×{}", p.width, p.height);
    assert!(!p.images.is_empty(), "sin ImageObj");
    let img = &p.images[0];
    assert!(img.png.starts_with(b"\x89PNG"), "no es PNG");
    assert!(
        img.bbox.width() > 1.0 && img.bbox.height() > 1.0,
        "{:?}",
        img.bbox
    );
}

#[test]
fn manual_has_courier_glyphs() {
    sp_examples::skip_unless!(Role::Manual);
    let svc = test_service();
    let doc = svc.open(&example(MANUAL), None).unwrap();
    let found = (0..doc.page_count()).any(|i| {
        doc.extract_page(i)
            .unwrap()
            .glyphs
            .iter()
            .any(|g| g.font.contains("Courier"))
    });
    assert!(found);
}

fn is_dark(px: &image::Rgba<u8>) -> bool {
    let [r, g, b, _] = px.0;
    u16::from(r) + u16::from(g) + u16::from(b) < 3 * 100
}

/// Píxeles dentro de `r` (en pt) de una imagen renderizada a `scale` px/pt.
fn pixels_in(img: &image::RgbaImage, r: &Rect, scale: f32) -> Vec<image::Rgba<u8>> {
    let (x0, y0) = ((r.x0 * scale) as u32, (r.y0 * scale) as u32);
    let (x1, y1) = (
        ((r.x1 * scale).ceil() as u32).min(img.width()),
        ((r.y1 * scale).ceil() as u32).min(img.height()),
    );
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .map(|(x, y)| *img.get_pixel(x, y))
        .collect()
}

#[test]
fn render_background_without_text_keeps_fills() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let svc = test_service();
    let doc = svc.open(&example(XLS), None).unwrap();
    let p = doc.extract_page(0).unwrap();
    let remove = BackgroundRemove {
        text: true,
        ..Default::default()
    };
    let bg = doc.render_background(0, 800, remove).unwrap();
    assert_eq!(bg.width(), 800);
    let scale = 800.0 / p.width;

    let number = union_of(glyphs_of(&p, "163"));
    // Con texto, el número tiene píxeles oscuros; sin texto, ninguno.
    let full = doc.render_page(0, 800).unwrap();
    assert!(pixels_in(&full, &number, scale).iter().any(is_dark));
    assert!(!pixels_in(&bg, &number, scale).iter().any(is_dark));

    let critica = union_of(glyphs_of(&p, "Crítica"));
    let red = pixels_in(&bg, &critica, scale)
        .iter()
        .filter(|px| px.0[0] > 150 && px.0[1] < 80)
        .count();
    assert!(red > 0, "el rojo de «Crítica» desapareció");

    // El documento de origen no se mutó: la página sigue teniendo su texto.
    assert_eq!(
        text_of(&doc.extract_page(0).unwrap().glyphs),
        text_of(&p.glyphs)
    );
}

#[test]
fn render_background_can_drop_filled_rects() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let svc = test_service();
    let doc = svc.open(&example(XLS), None).unwrap();
    let p = doc.extract_page(0).unwrap();
    let remove = BackgroundRemove {
        text: true,
        images: true,
        filled_rects: true,
    };
    let bg = doc.render_background(0, 400, remove).unwrap();
    let critica = union_of(glyphs_of(&p, "Crítica"));
    let red = pixels_in(&bg, &critica, 400.0 / p.width)
        .iter()
        .filter(|px| px.0[0] > 150 && px.0[1] < 80)
        .count();
    assert_eq!(red, 0);
}

#[test]
fn out_of_range_page_is_an_error() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let svc = test_service();
    let doc = svc.open(&example(XLS), None).unwrap();
    assert!(doc.extract_page(99).is_err());
    assert!(
        doc.render_background(99, 100, BackgroundRemove::default())
            .is_err()
    );
}

#[test]
fn page_content_is_send() {
    fn assert_send<T: Send + 'static>() {}
    assert_send::<PageContent>();
}

#[test]
fn line_end_hyphen_is_a_readable_dash() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    // PDFium da U+0002 al guion de fin de línea; debe salir como «-», no como ilegible.
    let p = page(XLS, 1);
    let text = text_of(&p.glyphs);
    assert!(text.contains("Content-Security-Policy"), "{text}");
    assert!(!text.contains('\u{FFFD}'));
}

#[test]
fn ppt_pattern_fill_becomes_a_page_sized_image() {
    sp_examples::skip_unless!(Role::Presentation);
    let p = page(PPT, 0);
    let img = p
        .images
        .iter()
        .find(|i| i.from_pattern)
        .expect("sin patrón");
    assert!(
        img.bbox.width() > 900.0 && img.bbox.height() > 500.0,
        "{:?}",
        img.bbox
    );
    let decoded = image::load_from_memory(&img.png).unwrap();
    assert!(decoded.width() >= 1900, "a 2 px/pt: {}", decoded.width());
    // El patrón no aparece además como un camino gris.
    assert!(
        !p.paths
            .iter()
            .any(|o| o.fill.is_some_and(|c| (c.0, c.1, c.2) == (191, 191, 191))),
        "{:?}",
        p.paths
    );
}

#[test]
fn render_background_can_drop_pattern_images() {
    sp_examples::skip_unless!(Role::Presentation);
    let svc = test_service();
    let doc = svc.open(&example(PPT), None).unwrap();
    let white = |img: &image::RgbaImage| {
        img.pixels()
            .filter(|p| p.0[..3].iter().all(|c| *c >= 250))
            .count() as f32
            / img.pixels().len() as f32
    };
    let full = doc.render_page(0, 480).unwrap();
    let all = BackgroundRemove {
        text: true,
        images: true,
        filled_rects: false,
    };
    let bg = doc.render_background(0, 480, all).unwrap();
    assert!(
        white(&full) < 0.9,
        "la diapositiva ya era blanca: {}",
        white(&full)
    );
    assert!(white(&bg) > 0.98, "quedó el patrón: {}", white(&bg));
}

#[test]
fn whole_corpus_extracts_without_errors() {
    sp_examples::skip_unless!(
        Role::Spreadsheet,
        Role::Presentation,
        Role::Manual,
        Role::Thesis,
        Role::Cv1,
        Role::Cv2
    );
    let svc = test_service();
    for name in [XLS, PPT, MANUAL, Role::Thesis, Role::Cv1, Role::Cv2] {
        let doc = svc.open(&example(name), None).unwrap();
        let t = std::time::Instant::now();
        let mut worst = 0.0f32;
        let (mut images, mut patterns) = (0, 0);
        for i in 0..doc.page_count() {
            let p = doc
                .extract_page(i)
                .unwrap_or_else(|e| panic!("{name} pág. {i}: {e:?}"));
            assert!(
                !p.glyphs.is_empty() || name == PPT,
                "{name} pág. {i} sin texto"
            );
            worst = worst.max(p.unreadable_ratio);
            images += p.images.iter().filter(|i| !i.from_pattern).count();
            patterns += p.images.iter().filter(|i| i.from_pattern).count();
        }
        println!(
            "{name}: {} págs, {images} imágenes, {patterns} patrones, ilegible máx {worst}, {:?}",
            doc.page_count(),
            t.elapsed()
        );
        assert!(worst <= 0.05, "{name}: {worst}");
        match name {
            // 34 patrones de mosaico con imagen (recuento de los recursos con pypdf).
            PPT => assert_eq!(patterns, 34),
            Role::Thesis => assert!(images >= 15, "{images}"),
            _ => {}
        }
    }
}

#[test]
fn white_logo_pattern_is_an_image_not_a_grey_box() {
    sp_examples::skip_unless!(Role::Presentation);
    // Pág. idx 3 del _ppt: el logotipo blanco (con alfa) de la cabecera es un patrón; PDFium da
    // gris #BFBFBF como «color» de los rellenos con patrón.
    let p = page(PPT, 3);
    let logo = Rect {
        x0: 31.0,
        y0: 2.0,
        x1: 227.0,
        y1: 89.0,
    };
    assert!(
        p.images
            .iter()
            .any(|i| i.from_pattern && i.bbox.intersects(&logo)),
        "{:?}",
        p.images.iter().map(|i| i.bbox).collect::<Vec<_>>()
    );
    assert!(
        !p.paths
            .iter()
            .any(|o| o.fill.is_some_and(|c| (c.0, c.1, c.2) == (191, 191, 191))),
        "{:?}",
        p.paths
    );
}

#[test]
fn transparent_background_leaves_removed_areas_see_through() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let svc = test_service();
    let doc = svc.open(&example(XLS), None).unwrap();
    let p = doc.extract_page(0).unwrap();
    let remove = BackgroundRemove {
        text: true,
        images: true,
        filled_rects: true,
    };
    let bg = doc
        .render_background_transparent(0, 400, remove, &[])
        .unwrap();
    assert_eq!(bg.width(), 400);
    // Sin texto ni rellenos, la celda «Crítica» queda transparente (no blanca).
    let critica = union_of(glyphs_of(&p, "Crítica"));
    let px = pixels_in(&bg, &critica, 400.0 / p.width);
    assert!(!px.is_empty() && px.iter().all(|px| px.0[3] == 0));
    // La versión opaca de siempre sigue siendo opaca.
    let opaque = doc.render_background(0, 400, remove).unwrap();
    assert!(opaque.pixels().all(|px| px.0[3] == 255));
}

#[test]
fn transparent_background_can_keep_chosen_filled_rects() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let svc = test_service();
    let doc = svc.open(&example(XLS), None).unwrap();
    let p = doc.extract_page(0).unwrap();
    let critica = union_of(glyphs_of(&p, "Crítica"));
    let (cx, cy) = (
        (critica.x0 + critica.x1) / 2.0,
        (critica.y0 + critica.y1) / 2.0,
    );
    let red = p
        .paths
        .iter()
        .rev()
        .find(|r| {
            r.kind == PathKind::FilledRect
                && r.bbox.x0 <= cx
                && cx <= r.bbox.x1
                && r.bbox.y0 <= cy
                && cy <= r.bbox.y1
        })
        .unwrap();
    let remove = BackgroundRemove {
        text: true,
        images: true,
        filled_rects: true,
    };
    let bg = doc
        .render_background_transparent(0, 400, remove, &[red.bbox])
        .unwrap();
    let px = pixels_in(&bg, &critica, 400.0 / p.width);
    let reds = px
        .iter()
        .filter(|px| px.0[3] > 200 && px.0[0] > 150 && px.0[1] < 80)
        .count();
    assert!(
        reds > px.len() / 2,
        "el relleno conservado no está: {reds}/{}",
        px.len()
    );
}

/// Alfa medio de la fila (o columna) `i` de la imagen.
fn mean_alpha(img: &image::RgbaImage, row: bool, i: u32) -> u64 {
    let n = if row { img.width() } else { img.height() };
    let sum: u64 = (0..n)
        .map(|k| {
            let (x, y) = if row { (k, i) } else { (i, k) };
            u64::from(img.get_pixel(x, y).0[3])
        })
        .sum();
    sum / u64::from(n.max(1))
}

#[test]
fn pattern_images_have_no_washed_out_edge_and_match_their_box() {
    sp_examples::skip_unless!(Role::Presentation);
    // El render aislado no debe incluir píxeles que el patrón no cubre del todo: donde la
    // segunda fila (o columna) es opaca, la del borde también; y la caja es la de los píxeles.
    let svc = test_service();
    let doc = svc.open(&example(PPT), None).unwrap();
    let mut edges = 0;
    for page in 0..doc.page_count() {
        let p = doc.extract_page(page).unwrap();
        for im in p.images.iter().filter(|i| i.from_pattern) {
            let img = image::load_from_memory(&im.png).unwrap().into_rgba8();
            let (w, h) = img.dimensions();
            let b = im.bbox;
            assert!(
                b.x0 >= -0.01 && b.y0 >= -0.01 && b.x1 <= p.width + 0.01 && b.y1 <= p.height + 0.01,
                "pág. {page}: {b:?} fuera de la página"
            );
            assert!(
                (b.width() * 2.0 - w as f32).abs() < 0.05
                    && (b.height() * 2.0 - h as f32).abs() < 0.05,
                "pág. {page}: {b:?} no coincide con {w}×{h} px"
            );
            for (row, edge, inner) in [
                (true, 0, 1),
                (true, h - 1, h - 2),
                (false, 0, 1),
                (false, w - 1, w - 2),
            ] {
                if mean_alpha(&img, row, inner) >= 250 {
                    edges += 1;
                    let a = mean_alpha(&img, row, edge);
                    assert!(
                        a >= 250,
                        "pág. {page} {b:?}: borde (fila: {row}) {edge} con alfa {a}"
                    );
                }
            }
        }
    }
    assert!(edges >= 16, "pocos bordes opacos que comprobar: {edges}");
}

#[test]
fn paint_order_is_shared_by_images_and_paths() {
    sp_examples::skip_unless!(Role::Presentation);
    // Pág. 2 del _ppt: la regla roja bajo la cabecera se pinta encima de la imagen de cabecera.
    let p = page(PPT, 1);
    let banner = p
        .images
        .iter()
        .find(|i| i.bbox.y0 < 1.0 && i.bbox.y1 > 140.0 && i.bbox.y1 < 200.0)
        .expect("imagen de cabecera");
    let rule = p
        .paths
        .iter()
        .find(|r| (r.bbox.y0 - 137.14).abs() < 0.1 && r.bbox.height() < 8.0)
        .expect("regla bajo la cabecera");
    assert!(rule.z > banner.z, "regla {} imagen {}", rule.z, banner.z);
    let mut all: Vec<usize> = p
        .images
        .iter()
        .map(|i| i.z)
        .chain(p.paths.iter().map(|r| r.z))
        .collect();
    let n = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), n, "posiciones repetidas");
    assert!(p.paths.windows(2).all(|w| w[0].z < w[1].z));
}
