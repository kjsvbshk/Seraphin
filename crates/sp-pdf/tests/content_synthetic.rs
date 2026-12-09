//! Extracción de contenido sobre PDF sintéticos generados en el propio test (lopdf): CropBox
//! desplazada, `/Rotate`, formularios XObject, rellenos #BFBFBF y patrones de mosaico.
#![allow(clippy::unwrap_used)]

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use sp_pdf::{BackgroundRemove, PageContent, PathKind, Rect, test_service};

/// Página única. `xobjects`/`patterns`: recursos con nombre. Helvetica como `/F1`.
struct PageSpec<'a> {
    media: [f32; 4],
    crop: Option<[f32; 4]>,
    rotate: Option<i64>,
    content: &'a str,
    xobjects: Vec<(&'a str, Stream)>,
    patterns: Vec<(&'a str, Stream)>,
    /// La MediaBox va en el nodo `/Pages` (heredada) y no en la página.
    inherit_media: bool,
}

impl Default for PageSpec<'_> {
    fn default() -> Self {
        PageSpec {
            media: [0.0, 0.0, 300.0, 200.0],
            crop: None,
            rotate: None,
            content: "",
            xobjects: Vec::new(),
            patterns: Vec::new(),
            inherit_media: false,
        }
    }
}

fn arr(r: [f32; 4]) -> Object {
    Object::Array(r.iter().map(|v| Object::Real(*v)).collect())
}

fn write_pdf(spec: PageSpec<'_>) -> (tempfile::TempDir, std::path::PathBuf) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let mut xobjects = Dictionary::new();
    for (name, s) in spec.xobjects {
        xobjects.set(name, doc.add_object(s));
    }
    let mut patterns = Dictionary::new();
    for (name, s) in spec.patterns {
        patterns.set(name, doc.add_object(s));
    }
    let content = doc.add_object(Stream::new(
        Dictionary::new(),
        spec.content.as_bytes().to_vec(),
    ));
    let mut page = dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "Contents" => content,
        "Resources" => dictionary! {
            "Font" => dictionary! { "F1" => font },
            "XObject" => xobjects,
            "Pattern" => patterns,
        },
    };
    if !spec.inherit_media {
        page.set("MediaBox", arr(spec.media));
    }
    if let Some(c) = spec.crop {
        page.set("CropBox", arr(c));
    }
    if let Some(r) = spec.rotate {
        page.set("Rotate", r);
    }
    let page = doc.add_object(page);
    let mut pages = dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 };
    if spec.inherit_media {
        pages.set("MediaBox", arr(spec.media));
    }
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.pdf");
    doc.save(&path).unwrap();
    (dir, path)
}

fn extract(spec: PageSpec<'_>) -> (PageContent, image::RgbaImage) {
    let (_dir, path) = write_pdf(spec);
    let svc = test_service();
    let doc = svc.open(&path, None).unwrap();
    let p = doc.extract_page(0).unwrap();
    // Render a 1 px/pt: las coordenadas de la extracción deben caer sobre lo pintado.
    let img = doc.render_page(0, p.width.round() as u32).unwrap();
    (p, img)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0
}

fn assert_rect(r: &Rect, x0: f32, y0: f32, x1: f32, y1: f32) {
    assert!(
        near(r.x0, x0) && near(r.y0, y0) && near(r.x1, x1) && near(r.y1, y1),
        "{r:?} != ({x0}, {y0}, {x1}, {y1})"
    );
}

fn is_red(px: &image::Rgba<u8>) -> bool {
    px.0[0] > 200 && px.0[1] < 60 && px.0[2] < 60
}

fn is_blue(px: &image::Rgba<u8>) -> bool {
    px.0[2] > 200 && px.0[0] < 60 && px.0[1] < 60
}

fn is_dark(px: &image::Rgba<u8>) -> bool {
    px.0[..3].iter().map(|c| u16::from(*c)).sum::<u16>() < 300
}

/// Píxel central de `r` (en pt) en una imagen a `scale` px/pt.
fn center(img: &image::RgbaImage, r: &Rect, scale: f32) -> image::Rgba<u8> {
    let x = ((r.x0 + r.x1) / 2.0 * scale) as u32;
    let y = ((r.y0 + r.y1) / 2.0 * scale) as u32;
    *img.get_pixel(x, y)
}

fn any_in(img: &image::RgbaImage, r: &Rect, f: impl Fn(&image::Rgba<u8>) -> bool) -> bool {
    let (x0, y0) = (r.x0.max(0.0) as u32, r.y0.max(0.0) as u32);
    let x1 = (r.x1.ceil() as u32).min(img.width());
    let y1 = (r.y1.ceil() as u32).min(img.height());
    (y0..y1).any(|y| (x0..x1).any(|x| f(img.get_pixel(x, y))))
}

const RED_RECT_AND_TEXT: &str =
    "1 0 0 rg 120 120 50 30 re f 0 0 0 rg BT /F1 20 Tf 150 250 Td (Hola) Tj ET";

#[test]
fn offset_cropbox_coordinates_match_the_render() {
    let (p, img) = extract(PageSpec {
        media: [0.0, 0.0, 400.0, 400.0],
        crop: Some([100.0, 100.0, 300.0, 300.0]),
        content: RED_RECT_AND_TEXT,
        ..PageSpec::default()
    });
    assert!(
        near(p.width, 200.0) && near(p.height, 200.0),
        "{}×{}",
        p.width,
        p.height
    );
    let rect = p
        .paths
        .iter()
        .find(|o| o.kind == PathKind::FilledRect)
        .unwrap();
    // Usuario (120,120)-(170,150) → recorte (100,100) → arriba-izquierda sobre 200 pt de alto.
    assert_rect(&rect.bbox, 20.0, 150.0, 70.0, 180.0);
    assert!(is_red(&center(&img, &rect.bbox, 1.0)));
    let h = &p.glyphs[0];
    assert_eq!(h.ch, 'H');
    assert!(near(h.bbox.x0, 50.0), "{h:?}");
    assert!(near(h.baseline, 50.0), "{h:?}");
    assert!(any_in(&img, &h.bbox, is_dark), "{h:?}");
}

#[test]
fn rotated_page_coordinates_match_the_render() {
    let (p, img) = extract(PageSpec {
        media: [0.0, 0.0, 300.0, 200.0],
        rotate: Some(90),
        content: "1 0 0 rg 10 20 50 20 re f 0 0 0 rg BT /F1 20 Tf 100 100 Td (Hola) Tj ET",
        ..PageSpec::default()
    });
    // /Rotate 90: se ve de 200 de ancho por 300 de alto.
    assert!(
        near(p.width, 200.0) && near(p.height, 300.0),
        "{}×{}",
        p.width,
        p.height
    );
    let rect = p
        .paths
        .iter()
        .find(|o| o.kind == PathKind::FilledRect)
        .unwrap();
    // Usuario x 10..60, y 20..40 → girado 90° en sentido horario: u = y, v = x.
    assert_rect(&rect.bbox, 20.0, 10.0, 40.0, 60.0);
    assert!(is_red(&center(&img, &rect.bbox, 1.0)));
    let word = p
        .glyphs
        .iter()
        .skip(1)
        .fold(p.glyphs[0].bbox, |r, g| r.union(&g.bbox));
    assert!(
        word.height() > word.width(),
        "el texto corre en vertical: {word:?}"
    );
    assert!(any_in(&img, &word, is_dark), "{word:?}");
    // El texto horizontal de una página girada 90° en sentido horario se lee hacia abajo.
    assert!(
        p.glyphs.iter().all(|g| near(g.rotation_deg, 270.0)),
        "{:?}",
        p.glyphs[0]
    );
}

fn form_xobject() -> Stream {
    Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "Matrix" => vec![2.into(), 0.into(), 0.into(), 2.into(), 10.into(), 20.into()],
        },
        b"1 0 0 rg 0 0 10 10 re f".to_vec(),
    )
}

#[test]
fn form_xobject_children_are_placed_with_composed_matrices() {
    let spec = || PageSpec {
        media: [0.0, 0.0, 200.0, 200.0],
        content: "q 1 0 0 1 100 100 cm /Fm1 Do Q",
        xobjects: vec![("Fm1", form_xobject())],
        ..PageSpec::default()
    };
    let (p, img) = extract(spec());
    let rect = p
        .paths
        .iter()
        .find(|o| o.kind == PathKind::FilledRect)
        .unwrap();
    // (0,0)-(10,10) ×2 +(10,20) +(100,100) → (110,120)-(130,140); arriba-izquierda en 200 pt.
    assert_rect(&rect.bbox, 110.0, 60.0, 130.0, 80.0);
    assert!(is_red(&center(&img, &rect.bbox, 1.0)));

    // Se puede quitar desde dentro del formulario.
    let (_dir, path) = write_pdf(spec());
    let svc = test_service();
    let doc = svc.open(&path, None).unwrap();
    let remove = BackgroundRemove {
        filled_rects: true,
        ..Default::default()
    };
    let bg = doc.render_background(0, 200, remove).unwrap();
    assert!(!is_red(&center(&bg, &rect.bbox, 1.0)));
}

#[test]
fn small_and_thin_bfbfbf_fills_stay_paths() {
    // #BFBFBF es el «color» que PDFium da a los patrones: estos rellenos lisos no lo son.
    let (p, _) = extract(PageSpec {
        content: "0.749 0.749 0.749 rg 50.3 50.3 80 15 re f 50.3 100.3 200 0.6 re f \
                  50.3 140.3 150 40 re f 200.3 20.3 m 260.3 20.3 l 230.3 38.3 l h f",
        ..PageSpec::default()
    });
    assert!(
        p.images.is_empty(),
        "{:?}",
        p.images.iter().map(|i| i.bbox).collect::<Vec<_>>()
    );
    let grey: Vec<_> = p
        .paths
        .iter()
        .filter(|o| o.fill.is_some_and(|c| (c.0, c.1, c.2) == (191, 191, 191)))
        .collect();
    // Dos celdas, un borde fino y un triángulo pequeño (bordes antialias en diagonal).
    assert_eq!(grey.len(), 4, "{:?}", p.paths);
    assert_eq!(
        grey.iter()
            .filter(|o| o.kind == PathKind::FilledRect)
            .count(),
        2
    );
    assert_eq!(grey.iter().filter(|o| o.kind == PathKind::Line).count(), 1);
}

fn tiling_pattern() -> Stream {
    Stream::new(
        dictionary! {
            "Type" => "Pattern", "PatternType" => 1, "PaintType" => 1, "TilingType" => 1,
            "BBox" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "XStep" => 10, "YStep" => 10, "Resources" => Dictionary::new(),
        },
        b"1 0 0 rg 0 0 5 10 re f 0 0 1 rg 5 0 5 10 re f".to_vec(),
    )
}

fn pattern_page() -> PageSpec<'static> {
    PageSpec {
        content: "/Pattern cs /P1 scn 40.5 40.5 100 60 re f",
        patterns: vec![("P1", tiling_pattern())],
        ..PageSpec::default()
    }
}

#[test]
fn tiling_pattern_fill_is_an_image() {
    let (p, _) = extract(pattern_page());
    assert_eq!(p.images.len(), 1, "{:?}", p.paths);
    let img = &p.images[0];
    assert!(img.from_pattern);
    assert_rect(&img.bbox, 40.5, 99.5, 140.5, 159.5);
    let png = image::load_from_memory(&img.png).unwrap().to_rgba8();
    assert!(png.width() >= 199, "2 px/pt: {}", png.width());
    assert!(png.pixels().any(is_red) && png.pixels().any(is_blue));
    assert!(p.paths.is_empty(), "{:?}", p.paths);
}

#[test]
fn background_keeps_patterns_unless_images_are_removed() {
    let (_dir, path) = write_pdf(pattern_page());
    let svc = test_service();
    let doc = svc.open(&path, None).unwrap();
    let area = Rect {
        x0: 41.0,
        y0: 100.0,
        x1: 140.0,
        y1: 159.0,
    };
    let only_rects = BackgroundRemove {
        filled_rects: true,
        ..Default::default()
    };
    let bg = doc.render_background(0, 300, only_rects).unwrap();
    assert!(
        any_in(&bg, &area, is_red),
        "filled_rects no debe quitar patrones"
    );
    let images = BackgroundRemove {
        images: true,
        ..Default::default()
    };
    let bg = doc.render_background(0, 300, images).unwrap();
    assert!(!any_in(&bg, &area, |px| is_red(px) || is_blue(px)));
}

#[test]
fn inherited_mediabox_with_rotate_270_matches_the_render() {
    let (p, img) = extract(PageSpec {
        media: [50.0, 50.0, 350.0, 250.0],
        rotate: Some(270),
        inherit_media: true,
        content: "1 0 0 rg 60 70 50 20 re f",
        ..PageSpec::default()
    });
    assert!(
        near(p.width, 200.0) && near(p.height, 300.0),
        "{}x{}",
        p.width,
        p.height
    );
    let rect = p
        .paths
        .iter()
        .find(|o| o.kind == PathKind::FilledRect)
        .unwrap();
    // 270°: u = y1 - y, v = x1 - x, con (x1, y1) = (350, 250) de la MediaBox heredada.
    assert_rect(&rect.bbox, 160.0, 240.0, 180.0, 290.0);
    assert!(is_red(&center(&img, &rect.bbox, 1.0)));
}

#[test]
fn bfbfbf_fill_touching_a_pattern_stays_solid() {
    // Relleno gris de 10 pt de ancho pegado al patrón: su región no debe verse contaminada por
    // la columna de píxeles del vecino.
    let (p, _) = extract(PageSpec {
        content: "0.749 0.749 0.749 rg 40.5 40.5 10 100 re f \
                  /Pattern cs /P1 scn 50.5 40.5 100 100 re f",
        patterns: vec![("P1", tiling_pattern())],
        ..PageSpec::default()
    });
    assert_eq!(
        p.images.len(),
        1,
        "{:?}",
        p.images.iter().map(|i| i.bbox).collect::<Vec<_>>()
    );
    assert_eq!(
        p.paths
            .iter()
            .filter(|o| o.fill.is_some_and(|c| (c.0, c.1, c.2) == (191, 191, 191)))
            .count(),
        1,
        "{:?}",
        p.paths
    );
}

#[test]
fn candidates_beyond_the_per_page_cap_are_solid() {
    // 66 patrones de 22 pt sin solapes: se renderizan 64; los 2 restantes se dan por lisos.
    let mut content = String::from("/Pattern cs /P1 scn ");
    for i in 0..66 {
        let (x, y) = (5 + 25 * (i % 11), 5 + 25 * (i / 11));
        content.push_str(&format!("{x}.5 {y}.5 22 22 re f "));
    }
    let (p, _) = extract(PageSpec {
        content: &content,
        patterns: vec![("P1", tiling_pattern())],
        ..PageSpec::default()
    });
    assert_eq!(p.images.len(), 64);
    assert_eq!(p.paths.len(), 2, "{:?}", p.paths);
}

#[test]
fn rotated_and_mirrored_text_keeps_its_font_size() {
    // Texto girado 90° (matrix.d = 0) y espejado en vertical (matrix.d < 0).
    let (p, _) = extract(PageSpec {
        content: "BT /F1 20 Tf 0 1 -1 0 100 50 Tm (A) Tj ET \
                  BT /F1 20 Tf 1 0 0 -1 150 100 Tm (B) Tj ET",
        ..PageSpec::default()
    });
    let g = |ch| p.glyphs.iter().find(|g| g.ch == ch).unwrap();
    assert!(near(g('A').size, 20.0), "{:?}", g('A'));
    assert!(near(g('B').size, 20.0), "{:?}", g('B'));
    // Girado 90° en sentido antihorario: se lee hacia arriba.
    assert!(near(g('A').rotation_deg, 90.0), "{:?}", g('A'));
}

#[test]
fn rotate_90_with_counter_rotated_text_reads_upright() {
    // Lo habitual en hojas apaisadas: /Rotate 90 y texto girado 90° en sentido antihorario en el
    // espacio de usuario, que se ve horizontal. Dos palabras sin carácter de espacio.
    let (p, img) = extract(PageSpec {
        media: [0.0, 0.0, 300.0, 200.0],
        rotate: Some(90),
        content: "BT /F1 12 Tf 0 1 -1 0 100 30 Tm (Hola) Tj 40 0 Td (mundo) Tj ET",
        ..PageSpec::default()
    });
    let text: String = p.glyphs.iter().map(|g| g.ch).collect();
    assert_eq!(text, "Holamundo");
    for g in &p.glyphs {
        assert!(near(g.size, 12.0), "{g:?}");
        assert_eq!(g.rotation_deg, 0.0, "{g:?}");
        assert!(near(g.baseline, p.glyphs[0].baseline), "{g:?}");
        // Caja de línea horizontal (ascendente + descendente de la fuente), no la caja girada.
        assert!(
            g.bbox.width() > 1.0 && g.bbox.height() <= 1.3 * 12.0,
            "{g:?}"
        );
    }
    // De izquierda a derecha, pegadas dentro de cada palabra y separadas entre ellas.
    let gaps: Vec<f32> = p
        .glyphs
        .windows(2)
        .map(|w| w[1].bbox.x0 - w[0].bbox.x1)
        .collect();
    for (i, gap) in gaps.iter().enumerate() {
        if i == 3 {
            assert!(*gap > 0.5 * 12.0, "entre palabras: {gaps:?}");
        } else {
            assert!(gap.abs() < 1.0, "dentro de la palabra: {gaps:?}");
        }
    }
    let word = p
        .glyphs
        .iter()
        .fold(p.glyphs[0].bbox, |r, g| r.union(&g.bbox));
    assert!(any_in(&img, &word, is_dark), "{word:?}");
}

#[test]
fn sheared_italic_text_keeps_its_font_size() {
    // Cursiva sintética: Tm con cizalla (c = 0,333) no agranda la letra.
    let (p, _) = extract(PageSpec {
        content: "BT /F1 11 Tf 1 0 0.333 1 50 100 Tm (A) Tj ET \
                  BT /F1 11 Tf 0 1 -1 0.333 150 50 Tm (B) Tj ET",
        ..PageSpec::default()
    });
    for g in &p.glyphs {
        assert!((g.size - 11.0).abs() < 0.05, "{g:?}");
    }
    assert_eq!(p.glyphs.len(), 2);
}

// ---------- rectángulos redondeados y polilíneas (spec 2026-12-08 §6.4) ----------

#[test]
fn rounded_rects_and_polylines_have_their_own_kind_and_segments() {
    let content = concat!(
        // Rectángulo redondeado (radio 5) relleno y trazado: x 20–120, y 20–70 (PDF).
        "0 0 1 RG 1 1 0 rg 1 w ",
        "25 20 m 115 20 l 118 20 120 22 120 25 c 120 65 l 120 68 118 70 115 70 c ",
        "25 70 l 22 70 20 68 20 65 c 20 25 l 20 22 22 20 25 20 c h B ",
        // Polilínea trazada de tres tramos.
        "0 0 0 RG 150 50 m 200 50 l 200 100 l 250 100 l S"
    );
    let (p, _img) = extract(PageSpec {
        content,
        ..PageSpec::default()
    });
    let rounded: Vec<_> = p
        .paths
        .iter()
        .filter(|q| q.kind == PathKind::RoundedRect)
        .collect();
    assert_eq!(rounded.len(), 1, "{:?}", p.paths);
    // En la página (y hacia abajo, alto 200): y 130–180.
    assert_rect(&rounded[0].bbox, 19.5, 129.5, 120.5, 180.5);
    assert!(rounded[0].fill.is_some() && rounded[0].stroke.is_some());
    let poly: Vec<_> = p
        .paths
        .iter()
        .filter(|q| q.kind == PathKind::Polyline)
        .collect();
    assert_eq!(poly.len(), 1, "{:?}", p.paths);
    let s = &poly[0].segments;
    assert_eq!(s.len(), 3, "{s:?}");
    let (x0, y0, x1, y1) = s[0];
    assert!(
        near(x0, 150.0) && near(y0, 150.0) && near(x1, 200.0) && near(y1, 150.0),
        "{s:?}"
    );
    let (x0, y0, x1, y1) = s[1];
    assert!(
        near(x0, 200.0) && near(y0, 150.0) && near(x1, 200.0) && near(y1, 100.0),
        "{s:?}"
    );
}
