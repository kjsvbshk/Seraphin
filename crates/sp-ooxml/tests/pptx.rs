//! PDF → PowerPoint: modelo de diapositiva y escritor pptx sobre el `_ppt` del corpus.
//!
//! Se lee la salida con `zip` + `quick-xml`. La fidelidad visual (pptx → PDF con LibreOffice,
//! diferencia < 6 % por página) va al arnés del corpus (Task 9, ruling P15).
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use quick_xml::Reader as XmlReader;
use quick_xml::events::Event;
use sp_ooxml::{SlideModel, font_family, slide_model, write_pptx};
use sp_pdf::{Glyph, ImageToPdfOptions, Rect, Rgba, test_service};
use sp_reflow::{Span, blocks, lines, words};

const PPT: Role = Role::Presentation;

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

/// Datos de cada página del PDF original que los tests comparan con la salida.
struct PageFacts {
    width: f32,
    height: f32,
    words: Vec<String>,
    images: usize,
}

struct Built {
    path: PathBuf,
    pages: Vec<PageFacts>,
    slides: Vec<SlideModel>,
}

/// La presentación del `_ppt`, construida una sola vez (es lo caro) en el temporal de cargo.
fn built() -> &'static Built {
    static B: OnceLock<Built> = OnceLock::new();
    B.get_or_init(|| {
        let svc = test_service();
        let doc = svc.open(&example(PPT), None).unwrap();
        let mut pages = Vec::new();
        let mut slides = Vec::new();
        for i in 0..doc.page_count() {
            let pc = doc.extract_page(i).unwrap();
            pages.push(PageFacts {
                width: pc.width,
                height: pc.height,
                words: words(&pc.glyphs).into_iter().map(|w| w.text).collect(),
                images: pc.images.len(),
            });
            slides.push(slide_model(&doc, i, pc).unwrap());
        }
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sp-ooxml-pptx");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("ppt-{}.pptx", std::process::id()));
        let _ = std::fs::remove_file(&path);
        write_pptx(&slides, &path).unwrap();
        Built {
            path,
            pages,
            slides,
        }
    })
}

fn entry(path: &Path, name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    Some(s)
}

fn names(path: &Path) -> Vec<String> {
    let z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    z.file_names().map(|n| n.unwrap().into_owned()).collect()
}

/// Nodo XML mínimo para consultar la salida.
#[derive(Debug, Default)]
struct Node {
    name: String,
    attrs: HashMap<String, String>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn descendants<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.descendants(name, out);
        }
    }

    fn all(&self, name: &str) -> Vec<&Node> {
        let mut v = Vec::new();
        self.descendants(name, &mut v);
        v
    }

    fn first(&self, name: &str) -> Option<&Node> {
        self.all(name).into_iter().next()
    }
}

fn parse(xml: &str) -> Node {
    let mut rd = XmlReader::from_str(xml);
    let mut stack = vec![Node::default()];
    let attrs = |e: &quick_xml::events::BytesStart<'_>| {
        e.attributes()
            .map(|a| {
                let a = a.unwrap();
                (a.key.as_ref().to_string(), a.value.to_string())
            })
            .collect::<HashMap<_, _>>()
    };
    loop {
        match rd.read_event().unwrap() {
            Event::Start(e) => stack.push(Node {
                name: e.name().as_ref().to_string(),
                attrs: attrs(&e),
                ..Node::default()
            }),
            Event::Empty(e) => {
                let n = Node {
                    name: e.name().as_ref().to_string(),
                    attrs: attrs(&e),
                    ..Node::default()
                };
                stack.last_mut().unwrap().children.push(n);
            }
            Event::Text(t) => {
                let s: &str = &t;
                stack.last_mut().unwrap().text.push_str(s);
            }
            Event::GeneralRef(r) => {
                let s = match &*r {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => "",
                };
                stack.last_mut().unwrap().text.push_str(s);
            }
            Event::End(_) => {
                let n = stack.pop().unwrap();
                stack.last_mut().unwrap().children.push(n);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    stack.pop().unwrap()
}

fn slide_xml(n: usize) -> Node {
    parse(&entry(&built().path, &format!("ppt/slides/slide{n}.xml")).unwrap())
}

#[test]
fn ppt_gives_16_slides_of_the_page_size() {
    sp_examples::skip_unless!(Role::Presentation);
    let b = built();
    let pres = parse(&entry(&b.path, "ppt/presentation.xml").unwrap());
    assert_eq!(pres.all("p:sldId").len(), 16);
    let sz = pres.first("p:sldSz").unwrap();
    let cx: i64 = sz.attrs["cx"].parse().unwrap();
    let cy: i64 = sz.attrs["cy"].parse().unwrap();
    let want = |pt: f32| (f64::from(pt) * 12_700.0).round() as i64;
    assert!((cx - want(b.pages[0].width)).abs() <= 1, "cx {cx}");
    assert!((cy - want(b.pages[0].height)).abs() <= 1, "cy {cy}");
    assert_eq!((cx, cy), (12_192_000, 6_858_000));
    for n in 1..=16 {
        assert!(entry(&b.path, &format!("ppt/slides/slide{n}.xml")).is_some());
    }
}

#[test]
fn every_part_is_well_formed_and_referenced() {
    sp_examples::skip_unless!(Role::Presentation);
    let b = built();
    let all = names(&b.path);
    let types = entry(&b.path, "[Content_Types].xml").unwrap();
    for n in &all {
        if n.ends_with(".xml") || n.ends_with(".rels") {
            parse(&entry(&b.path, n).unwrap());
        }
        if n.starts_with("ppt/slides/slide") && n.ends_with(".xml") {
            assert!(types.contains(&format!("PartName=\"/{n}\"")), "{n}");
        }
    }
    // Cada destino de las relaciones de cada diapositiva existe.
    for n in all.iter().filter(|n| n.starts_with("ppt/slides/_rels/")) {
        let rels = parse(&entry(&b.path, n).unwrap());
        for r in rels.all("Relationship") {
            let target = r.attrs["Target"].trim_start_matches("../");
            assert!(
                all.iter().any(|x| x == &format!("ppt/{target}")),
                "{n}: {target}"
            );
        }
    }
}

/// Palabras de la diapositiva: los `a:t` de cada párrafo seguidos, párrafos separados.
fn slide_words(slide: &Node) -> Vec<String> {
    let mut text = String::new();
    for p in slide.all("a:p") {
        for t in p.all("a:t") {
            text.push_str(&t.text);
        }
        text.push(' ');
    }
    text.split_whitespace().map(str::to_string).collect()
}

#[test]
fn every_slide_keeps_at_least_98_percent_of_its_words() {
    sp_examples::skip_unless!(Role::Presentation);
    let b = built();
    for (i, page) in b.pages.iter().enumerate() {
        let mut have: HashMap<&str, usize> = HashMap::new();
        let got = slide_words(&slide_xml(i + 1));
        for w in &got {
            *have.entry(w.as_str()).or_default() += 1;
        }
        let mut found = 0usize;
        for w in &page.words {
            if let Some(n) = have.get_mut(w.as_str())
                && *n > 0
            {
                *n -= 1;
                found += 1;
            }
        }
        let share = found as f32 / page.words.len().max(1) as f32;
        assert!(share >= 0.98, "diapositiva {}: {share:.3}", i + 1);
    }
}

#[test]
fn pictures_cover_every_extracted_image() {
    sp_examples::skip_unless!(Role::Presentation);
    let b = built();
    let images: usize = b.pages.iter().map(|p| p.images).sum();
    assert_eq!(images, 34, "patrones del _ppt");
    let model_pics: usize = b.slides.iter().map(|s| s.pictures.len()).sum();
    assert_eq!(model_pics, images);
    let pics: usize = (1..=16).map(|n| slide_xml(n).all("p:pic").len()).sum();
    assert!(pics >= images, "{pics} p:pic < {images}");
}

fn dominant(spans: &[&Span]) -> Span {
    (*spans.iter().max_by_key(|s| s.text.chars().count()).unwrap()).clone()
}

#[test]
fn text_boxes_keep_font_size_and_weight_of_their_dominant_span() {
    sp_examples::skip_unless!(Role::Presentation);
    let b = built();
    for (i, slide) in b.slides.iter().enumerate() {
        let xml = slide_xml(i + 1);
        let boxes: Vec<&Node> = xml
            .all("p:sp")
            .into_iter()
            .filter(|sp| sp.first("p:txBody").is_some())
            .collect();
        let blocks = all_boxes(slide);
        assert_eq!(boxes.len(), blocks.len(), "diapositiva {}", i + 1);
        for (sp, block) in boxes.iter().zip(blocks) {
            let spans: Vec<&Span> = block
                .lines
                .iter()
                .flat_map(|l| &l.words)
                .flat_map(|w| &w.spans)
                .collect();
            // El tramo dominante (más caracteres) sale en un run con su fuente, tamaño y peso.
            let want = dominant(&spans);
            let want_sz = (f64::from(want.size) * 100.0).round() as i64;
            let want_b = if want.bold { "1" } else { "0" };
            let ok = sp.all("a:r").iter().any(|r| {
                let rpr = r.first("a:rPr").unwrap();
                r.first("a:t").is_some_and(|t| t.text.contains(&want.text))
                    && rpr.attrs["sz"].parse::<i64>().unwrap() == want_sz
                    && rpr.attrs.get("b").map(String::as_str) == Some(want_b)
                    && rpr.first("a:latin").unwrap().attrs["typeface"] == font_family(&want.font)
            });
            assert!(ok, "diapositiva {}: «{}» sin su estilo", i + 1, want.text);
            assert!(
                sp.all("a:rPr")
                    .iter()
                    .all(|r| !r.attrs.contains_key("lang")),
                "sin lang fijo"
            );
        }
    }
}

#[test]
fn text_box_geometry_follows_the_baselines() {
    sp_examples::skip_unless!(Role::Presentation);
    let b = built();
    let xml = slide_xml(1);
    let boxes: Vec<&Node> = xml
        .all("p:sp")
        .into_iter()
        .filter(|sp| sp.first("p:txBody").is_some())
        .collect();
    for (sp, block) in boxes.iter().zip(all_boxes(&b.slides[0])) {
        let off = sp.first("a:off").unwrap();
        let y: f64 = off.attrs["y"].parse::<f64>().unwrap() / 12_700.0;
        let first = &block.lines[0];
        let size = first
            .words
            .iter()
            .flat_map(|w| &w.spans)
            .map(|s| s.size)
            .fold(0.0, f32::max);
        // El _ppt es todo Arial: la primera línea base queda a 0,975 em del borde superior (el
        // modelo de primera línea de PowerPoint), no en la caja inflada de los glifos.
        let above = f64::from(first.baseline) - y;
        assert!(
            (above - 0.975 * f64::from(size)).abs() < 0.05,
            "arriba {above:.2} para tamaño {size}"
        );
        let body = sp.first("a:bodyPr").unwrap();
        for k in ["lIns", "tIns", "rIns", "bIns"] {
            assert_eq!(body.attrs[k], "0");
        }
        assert_eq!(body.attrs["wrap"], "square");
        assert!(body.first("a:noAutofit").is_some());
        assert_eq!(
            sp.first("p:txBody").unwrap().all("a:p").len(),
            block.lines.len(),
            "un párrafo por línea"
        );
    }
}

/// Cuadros de texto en el orden en que se escriben: los ocultos (detrás de todo) y luego los
/// visibles.
fn all_boxes(s: &SlideModel) -> Vec<&sp_reflow::Block> {
    s.hidden_text_boxes.iter().chain(&s.text_boxes).collect()
}

/// Nombres de las formas de primer nivel del árbol, en orden («Fondo», «Rectángulo», …).
fn layer_names(xml: &Node) -> Vec<String> {
    xml.first("p:spTree")
        .unwrap()
        .children
        .iter()
        .filter(|c| c.name == "p:sp" || c.name == "p:pic")
        .filter_map(|c| c.first("p:cNvPr"))
        .map(|n| {
            n.attrs["name"]
                .split(' ')
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

#[test]
fn layers_go_hidden_text_then_shapes_then_text() {
    sp_examples::skip_unless!(Role::Presentation);
    let b = built();
    let rank = |n: &str| match n {
        "Oculto" => 0,
        // Rectángulos, fondo e imágenes se intercalan en su orden de pintado.
        "Rectángulo" | "Fondo" | "Imagen" => 1,
        "Texto" => 2,
        other => panic!("forma inesperada {other}"),
    };
    let mut with_bg = 0;
    for (i, s) in b.slides.iter().enumerate() {
        let xml = slide_xml(i + 1);
        let names = layer_names(&xml);
        let ranks: Vec<i32> = names.iter().map(|n| rank(n)).collect();
        assert!(
            ranks.windows(2).all(|w| w[0] <= w[1]),
            "diapositiva {}: {names:?}",
            i + 1
        );
        if !s.background_png.is_empty() {
            with_bg += 1;
            let bg = xml
                .all("p:pic")
                .into_iter()
                .find(|p| p.first("p:cNvPr").unwrap().attrs["name"].starts_with("Fondo"))
                .unwrap();
            let ext = bg.first("a:ext").unwrap();
            assert_eq!(ext.attrs["cx"], "12192000");
            assert_eq!(ext.attrs["cy"], "6858000");
        }
    }
    assert!(with_bg > 0);
}

#[test]
fn text_hidden_under_a_picture_stays_hidden_and_visible_text_stays_on_top() {
    sp_examples::skip_unless!(Role::Presentation);
    let b = built();
    let text_of = |blocks: &[sp_reflow::Block]| {
        blocks
            .iter()
            .flat_map(|bl| &bl.lines)
            .map(sp_reflow::Line::text)
            .collect::<Vec<_>>()
            .join(" | ")
    };
    // Diapositiva 2 (idx 1): «TABLA DE CONTENIDO» y el índice están tapados por la imagen de las
    // tarjetas; «TÍTULO» (blanco sobre la pestaña roja) se ve.
    let s = &b.slides[1];
    let hidden = text_of(&s.hidden_text_boxes);
    let shown = text_of(&s.text_boxes);
    assert!(hidden.contains("TABLA DE CONTENIDO"), "ocultos: {hidden}");
    assert!(shown.contains("TÍTULO"), "visibles: {shown}");
    assert!(!shown.contains("TABLA"), "visibles: {shown}");
    // La diapositiva 4 (idx 3) tiene todo su texto a la vista.
    assert!(
        b.slides[3].hidden_text_boxes.is_empty(),
        "{}",
        text_of(&b.slides[3].hidden_text_boxes)
    );
}

// ---------- páginas de distinto tamaño ----------

fn glyph(ch: char, x0: f32, baseline: f32, size: f32) -> Glyph {
    Glyph {
        ch,
        bbox: Rect {
            x0,
            y0: baseline - 0.8 * size,
            x1: x0 + 0.5 * size,
            y1: baseline + 0.2 * size,
        },
        baseline,
        font: "Arial".into(),
        size,
        bold: false,
        italic: false,
        color: Rgba(0, 0, 0, 255),
        rotation_deg: 0.0,
    }
}

/// Bloques de una línea de texto sintética.
fn text_blocks(text: &str, x0: f32, baseline: f32, size: f32) -> Vec<sp_reflow::Block> {
    let gs: Vec<Glyph> = text
        .chars()
        .enumerate()
        .map(|(i, c)| glyph(c, x0 + i as f32 * 0.5 * size, baseline, size))
        .collect();
    blocks(lines(words(&gs)))
}

/// Cada `a:off` + `a:ext` de la diapositiva cae dentro de `(cx, cy)`.
fn assert_inside(slide: &Node, cx: i64, cy: i64, what: &str) {
    for x in slide.all("a:xfrm") {
        let (Some(off), Some(ext)) = (x.first("a:off"), x.first("a:ext")) else {
            continue;
        };
        let v = |n: &Node, k: &str| n.attrs[k].parse::<i64>().unwrap();
        let (x0, y0, w, h) = (v(off, "x"), v(off, "y"), v(ext, "cx"), v(ext, "cy"));
        if w == 0 && h == 0 {
            continue; // grupo raíz
        }
        assert!(
            x0 >= -1 && y0 >= -1 && x0 + w <= cx + 1 && y0 + h <= cy + 1,
            "{what}: ({x0},{y0},{w},{h}) fuera de {cx}×{cy}"
        );
    }
}

fn sld_sz(path: &Path) -> (i64, i64) {
    let pres = parse(&entry(path, "ppt/presentation.xml").unwrap());
    let sz = pres.first("p:sldSz").unwrap();
    (
        sz.attrs["cx"].parse().unwrap(),
        sz.attrs["cy"].parse().unwrap(),
    )
}

#[test]
fn a_page_of_another_size_is_fitted_and_centred() {
    // PDF de dos páginas: apaisada (A4) y vertical (A4), con las imágenes de las fixtures.
    let dir = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/img");
    let pdf = dir.path().join("dos.pdf");
    let svc = test_service();
    svc.images_to_pdf(
        &[
            fixtures.join("horizontal.png"),
            fixtures.join("vertical.jpg"),
        ],
        &ImageToPdfOptions::default(),
        &pdf,
    )
    .unwrap();
    let doc = svc.open(&pdf, None).unwrap();
    let mut slides = Vec::new();
    for i in 0..doc.page_count() {
        let pc = doc.extract_page(i).unwrap();
        slides.push(slide_model(&doc, i, pc).unwrap());
    }
    let (w0, h0) = (slides[0].width_pt, slides[0].height_pt);
    let (w1, h1) = (slides[1].width_pt, slides[1].height_pt);
    assert!(
        w0 > h0 && w1 < h1,
        "apaisada + vertical: {w0}×{h0}, {w1}×{h1}"
    );
    // Texto de 20 pt al pie de la página vertical (fuera del lienzo apaisado sin escalar).
    slides[1]
        .text_boxes
        .extend(text_blocks("Pie", 40.0, h1 - 40.0, 20.0));
    let out = dir.path().join("dos.pptx");
    write_pptx(&slides, &out).unwrap();

    let (cx, cy) = sld_sz(&out);
    let s2 = parse(&entry(&out, "ppt/slides/slide2.xml").unwrap());
    assert_inside(&s2, cx, cy, "diapositiva 2");
    assert!(!s2.all("p:pic").is_empty());
    let scale = (f64::from(w0) / f64::from(w1)).min(f64::from(h0) / f64::from(h1));
    let sz: i64 = s2.first("a:rPr").unwrap().attrs["sz"].parse().unwrap();
    assert_eq!(sz, (2000.0 * scale).round() as i64, "tamaño escalado");
    // Centrada: la imagen (centrada en su página) queda centrada en la diapositiva.
    let pic = s2.first("p:pic").unwrap();
    let off: i64 = pic.first("a:off").unwrap().attrs["x"].parse().unwrap();
    let ext: i64 = pic.first("a:ext").unwrap().attrs["cx"].parse().unwrap();
    assert!(
        (off + ext / 2 - cx / 2).abs() <= 12_700,
        "centro {} vs {}",
        off + ext / 2,
        cx / 2
    );
    let s1 = parse(&entry(&out, "ppt/slides/slide1.xml").unwrap());
    assert_inside(&s1, cx, cy, "diapositiva 1");
}

#[test]
fn a_first_page_beyond_powerpoint_limits_is_scaled_too() {
    // 5 000 pt de ancho: más que el máximo de sldSz (56 pulgadas = 4 032 pt).
    let mut slide = SlideModel {
        width_pt: 5_000.0,
        height_pt: 200.0,
        ..SlideModel::default()
    };
    slide.text_boxes = text_blocks("Ancho", 4_800.0, 100.0, 40.0);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("ancha.pptx");
    write_pptx(&[slide], &out).unwrap();
    let (cx, cy) = sld_sz(&out);
    assert_eq!(cx, 51_206_400);
    let s1 = parse(&entry(&out, "ppt/slides/slide1.xml").unwrap());
    assert_inside(&s1, cx, cy, "diapositiva 1");
    let sz: i64 = s1.first("a:rPr").unwrap().attrs["sz"].parse().unwrap();
    assert!(sz < 4000, "tamaño sin escalar: {sz}");
}

#[test]
fn ppt_keeps_title_tracking_and_each_line_pitch() {
    sp_examples::skip_unless!(Role::Presentation);
    // Pág. 6: «MODELO ML / ENSEMBLE» a 36 pt lleva 1,03 pt entre letras.
    let title = slide_xml(6);
    let spaced: Vec<i64> = title
        .all("a:rPr")
        .into_iter()
        .filter(|r| r.attrs["sz"] == "3600")
        .map(|r| r.attrs.get("spc").map_or(0, |v| v.parse().unwrap()))
        .collect();
    assert!(
        spaced.len() == 2 && spaced.iter().all(|v| (101..=103).contains(v)),
        "{spaced:?}"
    );
    // Pág. 1: líneas base a 279,10 / 298,30 / 322,41 con 16 pt: el primer paso es el sencillo y
    // el segundo pide 4,91 pt más.
    let cover = slide_xml(1);
    let before: Vec<i64> = cover
        .all("p:sp")
        .into_iter()
        .find(|sp| sp.all("a:t").iter().any(|t| t.text == "Machine Learning"))
        .unwrap()
        .all("a:spcBef")
        .into_iter()
        .map(|n| n.first("a:spcPts").unwrap().attrs["val"].parse().unwrap())
        .collect();
    assert_eq!(before[..2], [0, 0]);
    assert!((before[2] - 491).abs() <= 2, "{before:?}");
}

#[test]
fn ppt_header_rule_is_drawn_over_the_header_picture() {
    sp_examples::skip_unless!(Role::Presentation);
    // Pág. 2: la regla roja (y = 137,14 pt) se pinta sobre la imagen de cabecera.
    let xml = slide_xml(2);
    let tree = xml.first("p:spTree").unwrap();
    let place = |n: &Node| {
        let num = |e: &Node, k: &str| e.attrs[k].parse::<f64>().unwrap() / 12_700.0;
        (
            num(n.first("a:off").unwrap(), "y"),
            num(n.first("a:ext").unwrap(), "cy"),
        )
    };
    let position = |name: &str, found: &dyn Fn(f64, f64) -> bool| {
        tree.children
            .iter()
            .position(|c| {
                c.first("p:cNvPr")
                    .is_some_and(|p| p.attrs["name"].starts_with(name))
                    && found(place(c).0, place(c).1)
            })
            .unwrap()
    };
    let banner = position("Imagen", &|y, h| y < 1.0 && h > 135.0 && h < 200.0);
    let rule = position("Rectángulo", &|y, h| (y - 137.14).abs() < 0.1 && h < 8.0);
    assert!(rule > banner, "regla {rule}, imagen {banner}");
}
