//! PDF → Word: escritor docx sobre el análisis de documento (`sp-reflow`) y el corpus.
//!
//! Se lee la salida con `zip` + `quick-xml`. La ida y vuelta docx → PDF (páginas entre 0,8× y
//! 1,2× el original) va al arnés del corpus (Task 9, rulings P15/P16).
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use quick_xml::Reader as XmlReader;
use quick_xml::events::Event;
use sp_ooxml::{PageSetup, PageStats, write_docx, write_docx_fixed};
use sp_pdf::{Glyph, Rect, Rgba, test_service};
use sp_reflow::{
    Align, Block, Cell, CellBorders, CellValue, ColumnLayout, DocItem, DocumentAnalysis,
    DocumentAnalyzer, Line, Shape, ShapeKind, Table, TableKind, lines, words,
};

const TESIS: Role = Role::Thesis;
const MANUAL: Role = Role::Manual;
const XLS: Role = Role::Spreadsheet;
const CVS: [Role; 2] = [Role::Cv1, Role::Cv2];

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

/// Carpeta de salida en el temporal de cargo, vaciada una vez por ejecución (los nombres son
/// fijos: cada ejecución reemplaza la anterior).
fn out_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sp-ooxml-docx");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    })
    .clone()
}

/// Un documento del corpus convertido una vez.
struct Built {
    path: PathBuf,
    /// Palabras del PDF (por geometría de glifos) que deben llegar a la salida: todas menos las
    /// de las cabeceras y pies repetidos (que el análisis quita a propósito, Review Focus 4) y
    /// las marcas de las listas numeradas (pasan a `w:numPr`).
    words: Vec<String>,
    /// Todas las palabras del PDF, para informar.
    raw_words: usize,
    setup: PageSetup,
    /// Elementos aplanados (ver [`flatten`]).
    items: Vec<DocItem>,
}

fn build(name: Role) -> Built {
    let svc = test_service();
    let doc = svc.open(&example(name), None).unwrap();
    let mut an = DocumentAnalyzer::new();
    let mut stats = PageStats::new();
    let mut page_lines: Vec<(f32, Vec<Line>)> = Vec::new();
    for i in 0..doc.page_count() {
        let pc = doc.extract_page(i).unwrap();
        page_lines.push((pc.height, lines(words(&pc.glyphs))));
        stats.push(&pc);
        an.push_page(pc);
    }
    let analysis = an.finish().unwrap();
    let raw_words = page_lines
        .iter()
        .map(|(_, ls)| ls.iter().map(|l| l.words.len()).sum::<usize>())
        .sum();
    let flat = flatten(&analysis.items);
    let all_words = expected_words(&page_lines, &flat);
    let setup = stats.setup(&analysis);
    let path = out_dir().join(format!("{name}.docx"));
    let _ = std::fs::remove_file(&path);
    write_docx(&analysis.items, &analysis.item_pages, &setup, &path).unwrap();
    Built {
        path,
        words: all_words,
        raw_words,
        setup,
        items: flat,
    }
}

/// Elementos del análisis con los de dentro de cada [`DocItem::Columns`] en su lugar.
fn flatten(items: &[DocItem]) -> Vec<DocItem> {
    let mut out = Vec::new();
    for it in items {
        match it {
            DocItem::Columns { cols, .. } => {
                for c in cols {
                    out.extend(flatten(c));
                }
            }
            other => out.push(other.clone()),
        }
    }
    out
}

/// Clave de cabecera o pie: tiradas de dígitos → `#`.
fn running_key(t: &str) -> String {
    let mut out = String::new();
    let mut digits = false;
    for c in t.trim().chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('#');
            }
            digits = true;
        } else {
            out.push(c);
            digits = false;
        }
    }
    out
}

/// Palabras que deben llegar a la salida (ver [`Built::words`]): fuera las líneas del 8 %
/// superior o inferior cuya clave se repite en ≥ 50 % de las páginas (y en ≥ 2), y una
/// aparición de cada marca de lista numerada.
fn expected_words(pages: &[(f32, Vec<Line>)], items: &[DocItem]) -> Vec<String> {
    let in_band = |l: &Line, h: f32| l.bbox.y1 <= 0.08 * h || l.bbox.y0 >= 0.92 * h;
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (h, ls) in pages {
        let keys: std::collections::HashSet<String> = ls
            .iter()
            .filter(|l| in_band(l, *h))
            .map(|l| running_key(&l.text()))
            .collect();
        for k in keys {
            *seen.entry(k).or_insert(0) += 1;
        }
    }
    let min = (pages.len() as f64 * 0.5).ceil().max(2.0) as usize;
    let mut markers: HashMap<&str, usize> = HashMap::new();
    let mut bullets = 0usize;
    for it in items {
        match it {
            DocItem::ListItem {
                marker: Some(m), ..
            } => *markers.entry(m.as_str()).or_insert(0) += 1,
            DocItem::ListItem { marker: None, .. } => bullets += 1,
            _ => {}
        }
    }
    let is_bullet = |t: &str| t.chars().all(|c| "•▪◦‣∙·-–\u{F0B7}\u{F0A7}".contains(c));
    let mut out = Vec::new();
    for (h, ls) in pages {
        for l in ls {
            if in_band(l, *h) && seen.get(&running_key(&l.text())).copied().unwrap_or(0) >= min {
                continue;
            }
            for w in &l.words {
                if let Some(n) = markers.get_mut(w.text.as_str())
                    && *n > 0
                {
                    *n -= 1;
                    continue;
                }
                if bullets > 0 && is_bullet(&w.text) {
                    bullets -= 1;
                    continue;
                }
                out.push(w.text.clone());
            }
        }
    }
    out
}

fn cached(name: Role) -> &'static Built {
    static CACHE: OnceLock<std::sync::Mutex<HashMap<Role, &'static Built>>> = OnceLock::new();
    let map = CACHE.get_or_init(Default::default);
    let mut m = map.lock().unwrap();
    m.entry(name)
        .or_insert_with(|| Box::leak(Box::new(build(name))))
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

    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }

    /// Texto visible de un párrafo: `w:t`, con `w:br`/`w:tab` como espacio.
    fn para_text(&self) -> String {
        let mut s = String::new();
        self.collect_text(&mut s);
        s
    }

    fn collect_text(&self, s: &mut String) {
        for c in &self.children {
            match c.name.as_str() {
                "w:t" => s.push_str(&c.text),
                "w:br" | "w:tab" => s.push(' '),
                _ => c.collect_text(s),
            }
        }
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
                let ch = match &*r {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    other => panic!("entidad inesperada {other}"),
                };
                stack.last_mut().unwrap().text.push_str(ch);
            }
            Event::End(_) => {
                let n = stack.pop().unwrap();
                stack.last_mut().unwrap().children.push(n);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(stack.len(), 1, "XML mal cerrado");
    stack.pop().unwrap()
}

fn document(b: &Built) -> Node {
    parse(&entry(&b.path, "word/document.xml").unwrap())
}

/// Párrafos del cuerpo que no están dentro de una tabla.
fn body_paragraphs(doc: &Node) -> Vec<&Node> {
    let body = doc.first("w:body").unwrap();
    body.children.iter().filter(|c| c.name == "w:p").collect()
}

/// Multiconjunto de palabras del texto de la salida (párrafos y celdas).
fn output_words(doc: &Node) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    for p in doc.all("w:p") {
        for w in p.para_text().split_whitespace() {
            *m.entry(w.to_string()).or_insert(0) += 1;
        }
    }
    m
}

/// Fracción de las palabras del PDF presentes en la salida (contando repeticiones).
fn word_coverage(b: &Built) -> f64 {
    let mut have = output_words(&document(b));
    let total = b.words.len();
    let mut found = 0usize;
    for w in &b.words {
        if let Some(n) = have.get_mut(w)
            && *n > 0
        {
            *n -= 1;
            found += 1;
        }
    }
    if std::env::var_os("SP_DOCX_MISSING").is_some() {
        let mut have = output_words(&document(b));
        let mut miss: HashMap<&str, usize> = HashMap::new();
        for w in &b.words {
            match have.get_mut(w) {
                Some(n) if *n > 0 => *n -= 1,
                _ => *miss.entry(w).or_insert(0) += 1,
            }
        }
        let mut v: Vec<_> = miss.into_iter().collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.1));
        eprintln!(
            "total {total} (de {}), faltan: {:?}",
            b.raw_words,
            &v[..v.len().min(80)]
        );
    }
    found as f64 / total.max(1) as f64
}

fn every_part_is_well_formed(path: &Path) {
    for n in names(path) {
        if n.ends_with(".xml") || n.ends_with(".rels") {
            parse(&entry(path, &n).unwrap());
        }
    }
}

// ---------- corpus ----------

#[test]
fn tesis_has_the_page_size_headings_images_and_its_words() {
    sp_examples::skip_unless!(Role::Thesis);
    let b = cached(TESIS);
    every_part_is_well_formed(&b.path);
    let doc = document(b);

    // Carta: 612 × 792 pt = 12 240 × 15 840 twips.
    let pg = doc.first("w:sectPr").unwrap().first("w:pgSz").unwrap();
    assert_eq!(pg.attr("w:w"), Some("12240"));
    assert_eq!(pg.attr("w:h"), Some("15840"));

    let styles: Vec<&str> = doc
        .all("w:pStyle")
        .into_iter()
        .filter_map(|s| s.attr("w:val"))
        .collect();
    let h1 = styles.iter().filter(|s| **s == "Heading1").count();
    let h2 = styles.iter().filter(|s| **s == "Heading2").count();
    eprintln!("tesis: Heading1 {h1}, Heading2 {h2}");
    assert!(h1 >= 1);

    let drawings = doc.all("w:drawing").len();
    eprintln!("tesis: {drawings} w:drawing");
    assert!(drawings >= 15, "{drawings}");
    let media = names(&b.path)
        .iter()
        .filter(|n| n.starts_with("word/media/"))
        .count();
    assert_eq!(media, drawings);

    let cov = word_coverage(b);
    eprintln!("tesis: {:.2} % de las palabras", cov * 100.0);
    assert!(cov >= 0.99, "{cov}");

    for p in body_paragraphs(&doc) {
        let t = p.para_text();
        let t = t.trim();
        assert!(
            t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()),
            "párrafo que es solo un número de página: {t:?}"
        );
    }
}

#[test]
fn heading_styles_are_defined_with_the_detected_fonts() {
    sp_examples::skip_unless!(Role::Thesis);
    let b = cached(TESIS);
    let styles = parse(&entry(&b.path, "word/styles.xml").unwrap());
    let ids: Vec<&str> = styles
        .all("w:style")
        .into_iter()
        .filter_map(|s| s.attr("w:styleId"))
        .collect();
    for id in ["Normal", "Heading1", "Heading2", "Heading3"] {
        assert!(ids.contains(&id), "{ids:?}");
    }
    let h1 = styles
        .all("w:style")
        .into_iter()
        .find(|s| s.attr("w:styleId") == Some("Heading1"))
        .unwrap();
    let font = h1.first("w:rFonts").unwrap().attr("w:ascii").unwrap();
    assert_eq!(font, "Times New Roman");
    assert!(h1.first("w:sz").is_some());
    assert!(h1.first("w:outlineLvl").is_some());
}

#[test]
fn italics_bold_and_times_new_roman_survive_in_the_runs() {
    sp_examples::skip_unless!(Role::Thesis);
    let doc = document(cached(TESIS));
    let runs = doc.all("w:r");
    let with = |tag: &str| {
        runs.iter()
            .filter(|r| r.first("w:rPr").and_then(|p| p.first(tag)).is_some())
            .count()
    };
    let (bold, italic) = (with("w:b"), with("w:i"));
    eprintln!("tesis: {bold} runs en negrita, {italic} en cursiva");
    assert!(bold > 0 && italic > 0);
    assert!(
        doc.all("w:rFonts")
            .iter()
            .any(|f| f.attr("w:ascii") == Some("Times New Roman"))
    );
}

#[test]
fn manual_code_blocks_use_courier_new_and_a_break_per_line() {
    sp_examples::skip_unless!(Role::Manual);
    let b = cached(MANUAL);
    every_part_is_well_formed(&b.path);
    let doc = document(b);
    let code: Vec<&Node> = body_paragraphs(&doc)
        .into_iter()
        .filter(|p| {
            p.all("w:rFonts")
                .iter()
                .any(|f| f.attr("w:ascii") == Some("Courier New"))
        })
        .collect();
    let with_breaks = code.iter().filter(|p| !p.all("w:br").is_empty()).count();
    let n_code = b
        .items
        .iter()
        .filter(|i| matches!(i, DocItem::Code(_)))
        .count();
    eprintln!(
        "manual: {n_code} bloques Code, {} párrafos Courier, {with_breaks} con w:br",
        code.len()
    );
    assert!(n_code > 0 && with_breaks > 0);
    // Cada bloque Code de varias líneas: tantos w:br como líneas − 1.
    let multi = b
        .items
        .iter()
        .filter_map(|i| match i {
            DocItem::Code(bl) if bl.lines.len() > 1 => Some(bl.lines.len() - 1),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut brs: Vec<usize> = code
        .iter()
        .map(|p| p.all("w:br").len())
        .filter(|&n| n > 0)
        .collect();
    let mut want = multi.clone();
    brs.sort_unstable();
    want.sort_unstable();
    assert_eq!(brs, want);
    let cov = word_coverage(b);
    eprintln!("manual: {:.2} % de las palabras", cov * 100.0);
    assert!(cov >= 0.99, "{cov}");
}

#[test]
fn cv_bullets_are_real_lists_and_two_columns_only_when_detected() {
    sp_examples::skip_unless!(Role::Cv1, Role::Cv2);
    for name in CVS {
        let b = cached(name);
        every_part_is_well_formed(&b.path);
        let doc = document(b);
        let numbered = doc.all("w:numPr").len();
        let lists = b
            .items
            .iter()
            .filter(|i| matches!(i, DocItem::ListItem { .. }))
            .count();
        eprintln!("{name}: {lists} ListItem, {numbered} w:numPr");
        assert!(lists > 0);
        assert_eq!(numbered, lists);
        assert!(entry(&b.path, "word/numbering.xml").is_some());
        for p in doc.all("w:p") {
            let t = p.para_text();
            let t = t.trim_start();
            assert!(
                !t.starts_with(['•', '\u{F0B7}', '▪', '◦']),
                "viñeta como carácter: {t:?}"
            );
        }
        let cols = doc.first("w:sectPr").unwrap().first("w:cols");
        let num = cols.and_then(|c| c.attr("w:num"));
        eprintln!("{name}: columnas {} → w:cols {num:?}", b.setup.columns);
        if b.setup.columns == 2 {
            assert_eq!(num, Some("2"));
        } else {
            assert_ne!(num, Some("2"));
        }
        let cov = word_coverage(b);
        eprintln!("{name}: {:.2} % de las palabras", cov * 100.0);
        assert!(cov >= 0.99, "{cov}");
    }
}

#[test]
fn tables_keep_their_rows_and_columns() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let b = cached(XLS);
    every_part_is_well_formed(&b.path);
    let doc = document(b);
    let want: Vec<(usize, usize)> = b
        .items
        .iter()
        .filter_map(|i| match i {
            DocItem::Table(t) => Some((t.rows(), t.cols())),
            _ => None,
        })
        .collect();
    let got: Vec<(usize, usize)> = doc
        .all("w:tbl")
        .iter()
        .map(|t| (t.all("w:tr").len(), t.all("w:gridCol").len()))
        .collect();
    eprintln!("xls: tablas {want:?}");
    assert!(!want.is_empty());
    assert_eq!(got, want);
    // Cada fila suma las columnas de la rejilla (gridSpan incluido).
    for t in doc.all("w:tbl") {
        let cols = t.all("w:gridCol").len();
        for tr in t.all("w:tr") {
            let span: usize = tr
                .children
                .iter()
                .filter(|c| c.name == "w:tc")
                .map(|tc| {
                    tc.first("w:gridSpan")
                        .and_then(|g| g.attr("w:val"))
                        .map_or(1, |v| v.parse().unwrap())
                })
                .sum();
            assert_eq!(span, cols);
        }
    }
    let cov = word_coverage(b);
    eprintln!("xls: {:.2} % de las palabras", cov * 100.0);
    assert!(cov >= 0.99, "{cov}");
}

// ---------- sintéticos ----------

fn glyph(ch: char, x0: f32, baseline: f32, size: f32, font: &str) -> Glyph {
    Glyph {
        ch,
        bbox: Rect {
            x0,
            y0: baseline - 0.8 * size,
            x1: x0 + 0.5 * size,
            y1: baseline + 0.2 * size,
        },
        baseline,
        font: font.into(),
        size,
        bold: false,
        italic: false,
        color: Rgba(0, 0, 0, 255),
        rotation_deg: 0.0,
    }
}

/// Una línea con `text` (los espacios dejan hueco de un carácter) a partir de `x0`.
fn line(text: &str, x0: f32, baseline: f32, font: &str) -> Line {
    let size = 10.0;
    let glyphs: Vec<Glyph> = text
        .chars()
        .enumerate()
        .filter(|(_, c)| *c != ' ')
        .map(|(i, c)| glyph(c, x0 + i as f32 * 0.5 * size, baseline, size, font))
        .collect();
    lines(words(&glyphs)).into_iter().next().unwrap()
}

fn block(ls: Vec<Line>) -> Block {
    let bbox = ls
        .iter()
        .filter(|l| !l.words.is_empty())
        .map(|l| l.bbox)
        .reduce(|a, b| Rect {
            x0: a.x0.min(b.x0),
            y0: a.y0.min(b.y0),
            x1: a.x1.max(b.x1),
            y1: a.y1.max(b.y1),
        })
        .unwrap();
    Block {
        bbox,
        lines: ls,
        align: Align::Left,
    }
}

fn blank(baseline: f32) -> Line {
    Line {
        bbox: Rect {
            x0: 72.0,
            y0: baseline,
            x1: 72.0,
            y1: baseline,
        },
        baseline,
        words: Vec::new(),
    }
}

fn letter() -> PageSetup {
    PageSetup {
        width_pt: 612.0,
        height_pt: 792.0,
        margins: Rect {
            x0: 72.0,
            y0: 72.0,
            x1: 72.0,
            y1: 72.0,
        },
        columns: 1,
    }
}

fn write_items(items: &[DocItem], setup: &PageSetup, tag: &str) -> PathBuf {
    write_paged(items, &[], setup, tag)
}

fn write_paged(items: &[DocItem], pages: &[usize], setup: &PageSetup, tag: &str) -> PathBuf {
    let path = out_dir().join(format!("{tag}.docx"));
    let _ = std::fs::remove_file(&path);
    write_docx(items, pages, setup, &path).unwrap();
    every_part_is_well_formed(&path);
    path
}

fn analysis(items: Vec<DocItem>, layouts: Vec<ColumnLayout>) -> DocumentAnalysis {
    let n = layouts.len();
    DocumentAnalysis {
        item_pages: vec![0; items.len()],
        items,
        layouts,
        regions: vec![Vec::new(); n],
        page_modes: vec![sp_reflow::PageMode::Flow; n],
    }
}

#[test]
fn code_keeps_blank_lines_and_indentation() {
    // Bloque de código con una línea en blanco al principio y otra en medio (Line sin
    // palabras: nunca se indexa words[0]).
    let mut indented = line("x", 72.0, 124.0, "CourierNewPSMT");
    indented.words[0].text.insert_str(0, "    ");
    indented.words[0].spans[0].text.insert_str(0, "    ");
    let code = DocItem::Code(Block {
        bbox: Rect {
            x0: 72.0,
            y0: 90.0,
            x1: 200.0,
            y1: 130.0,
        },
        lines: vec![
            blank(100.0),
            line("fn main() {", 72.0, 112.0, "CourierNewPSMT"),
            blank(118.0),
            indented,
            line("}", 72.0, 130.0, "CourierNewPSMT"),
        ],
        align: Align::Left,
    });
    let path = write_items(&[code], &letter(), "code");
    let xml = entry(&path, "word/document.xml").unwrap();
    let doc = parse(&xml);
    let p = body_paragraphs(&doc)[0];
    assert_eq!(p.all("w:br").len(), 4);
    assert!(
        p.all("w:rFonts")
            .iter()
            .all(|f| f.attr("w:ascii") == Some("Courier New"))
    );
    assert!(
        p.all("w:t")
            .iter()
            .any(|t| t.text == "    x" && t.attr("xml:space") == Some("preserve")),
        "{xml}"
    );
    assert_eq!(p.para_text(), " fn main() {      x }");
}

#[test]
fn ordered_lists_continue_from_their_marker_and_keep_the_format() {
    let item = |marker: &str, text: &str, level: u8| DocItem::ListItem {
        ordered: true,
        level,
        marker: Some(marker.into()),
        marker_x: None,
        block: block(vec![line(text, 90.0, 100.0, "Arial")]),
    };
    let items = vec![
        item("6.", "seis", 0),
        item("7.", "siete", 0),
        item("a)", "letra", 1),
        DocItem::Paragraph(block(vec![line("pausa", 72.0, 100.0, "Arial")])),
        item("8.", "ocho", 0),
        DocItem::ListItem {
            ordered: false,
            level: 0,
            marker: None,
            marker_x: None,
            block: block(vec![line("viñeta", 90.0, 100.0, "Arial")]),
        },
    ];
    let path = write_items(&items, &letter(), "lists");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let numbering = parse(&entry(&path, "word/numbering.xml").unwrap());
    let nums: Vec<String> = doc
        .all("w:numId")
        .iter()
        .map(|n| n.attr("w:val").unwrap().to_string())
        .collect();
    let ilvl: Vec<&str> = doc
        .all("w:ilvl")
        .iter()
        .map(|n| n.attr("w:val").unwrap())
        .collect();
    assert_eq!(nums.len(), 5);
    assert_eq!(ilvl, ["0", "0", "1", "0", "0"]);
    // 6, 7 y su subnivel comparten lista.
    assert_eq!(nums[0], nums[1]);
    assert_eq!(nums[1], nums[2]);
    // Lo que define cada w:num: su abstractNum.
    let abstract_of = |num_id: &str| {
        let num = numbering
            .all("w:num")
            .into_iter()
            .find(|n| n.attr("w:numId") == Some(num_id))
            .unwrap();
        let aid = num
            .first("w:abstractNumId")
            .unwrap()
            .attr("w:val")
            .unwrap()
            .to_string();
        numbering
            .all("w:abstractNum")
            .into_iter()
            .find(|a| a.attr("w:abstractNumId") == Some(aid.as_str()))
            .unwrap()
    };
    let lvl = |a: &Node, i: &str| -> (String, String, String) {
        let l = a
            .all("w:lvl")
            .into_iter()
            .find(|l| l.attr("w:ilvl") == Some(i))
            .unwrap();
        let get = |t: &str| {
            l.first(t)
                .and_then(|n| n.attr("w:val"))
                .unwrap_or_default()
                .to_string()
        };
        (get("w:start"), get("w:numFmt"), get("w:lvlText"))
    };
    let first = abstract_of(&nums[0]);
    assert_eq!(
        lvl(first, "0"),
        ("6".into(), "decimal".into(), "%1.".into())
    );
    assert_eq!(
        lvl(first, "1"),
        ("1".into(), "lowerLetter".into(), "%2)".into())
    );
    // «8.» tras un párrafo sigue en 8.
    let eighth = abstract_of(&nums[3]);
    assert_eq!(lvl(eighth, "0").0, "8");
    // La viñeta es otra lista, de tipo bullet.
    assert_ne!(nums[4], nums[3]);
    assert_eq!(lvl(abstract_of(&nums[4]), "0").1, "bullet");
}

#[test]
fn text_is_escaped_and_invalid_xml_chars_are_dropped() {
    let mut l = line("a<b&c", 72.0, 100.0, "Arial");
    l.words[0].text = "a<b&c\u{1}\"'".into();
    l.words[0].spans[0].text = "a<b&c\u{1}\"'".into();
    let items = vec![DocItem::Paragraph(block(vec![l]))];
    let path = write_items(&items, &letter(), "escape");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    assert_eq!(body_paragraphs(&doc)[0].para_text(), "a<b&c\"'");
}

#[test]
fn tables_write_spans_as_grid_span_and_vertical_merge() {
    let cell = |row, col, rowspan, colspan, text: &str| Cell {
        row,
        col,
        rowspan,
        colspan,
        text: text.into(),
        spans: Vec::new(),
        fill: Some(Rgba(30, 39, 97, 255)),
        align: Align::Center,
        value: CellValue::Text(text.into()),
    };
    // 3×3: (0,0) ocupa 2 columnas; (1,0) ocupa 2 filas.
    let t = Table::new(
        TableKind::Ruled,
        Rect {
            x0: 72.0,
            y0: 100.0,
            x1: 372.0,
            y1: 160.0,
        },
        vec![72.0, 172.0, 272.0, 372.0],
        vec![100.0, 120.0, 140.0, 160.0],
        vec![
            cell(0, 0, 1, 2, "ab"),
            cell(0, 2, 1, 1, "c"),
            cell(1, 0, 2, 1, "d\ne"),
            cell(1, 1, 1, 1, "f"),
            cell(1, 2, 1, 1, "g"),
            cell(2, 1, 1, 1, "h"),
        ],
    );
    let path = write_items(&[DocItem::Table(t)], &letter(), "table");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let tbl = doc.first("w:tbl").unwrap();
    assert_eq!(tbl.all("w:gridCol").len(), 3);
    let rows = tbl.all("w:tr");
    assert_eq!(rows.len(), 3);
    let tcs = |r: &Node| -> Vec<String> {
        r.children
            .iter()
            .filter(|c| c.name == "w:tc")
            .map(|c| {
                let span = c
                    .first("w:gridSpan")
                    .and_then(|g| g.attr("w:val"))
                    .unwrap_or("1")
                    .to_string();
                let vm = match c.first("w:vMerge") {
                    Some(v) => v.attr("w:val").unwrap_or("continue").to_string(),
                    None => "-".into(),
                };
                format!("{span}/{vm}/{}", c.para_text().trim())
            })
            .collect()
    };
    assert_eq!(tcs(rows[0]), ["2/-/ab", "1/-/c"]);
    assert_eq!(tcs(rows[1]), ["1/restart/d e", "1/-/f", "1/-/g"]);
    assert_eq!(tcs(rows[2]), ["1/continue/", "1/-/h", "1/-/"]);
    assert!(tbl.first("w:shd").is_some());
    // Una tabla no puede ser lo último del cuerpo antes de sectPr.
    let body = doc.first("w:body").unwrap();
    let n = body.children.len();
    assert_eq!(body.children[n - 1].name, "w:sectPr");
    assert_eq!(body.children[n - 2].name, "w:p");
    // …y el párrafo de cierre ocupa 1 pt (no empuja la tabla a otra página).
    let spacer = body.children[n - 2].first("w:spacing").unwrap();
    assert_eq!(spacer.attr("w:line"), Some("20"));
    assert_eq!(spacer.attr("w:lineRule"), Some("exact"));
}

#[test]
fn page_stats_use_two_columns_only_when_they_cover_most_of_the_height() {
    let col = |x0: f32, y0: f32, x1: f32, y1: f32| Rect { x0, y0, x1, y1 };
    let page = |glyphs: Vec<Glyph>| sp_pdf::PageContent {
        width: 612.0,
        height: 792.0,
        glyphs,
        images: Vec::new(),
        paths: Vec::new(),
        unreadable_ratio: 0.0,
        skipped_images: 0,
    };
    let text = |x: f32, y: f32| glyph('a', x, y, 10.0, "Arial");
    let mut stats = PageStats::new();
    stats.push(&page(vec![text(60.0, 80.0), text(540.0, 700.0)]));
    let tall = ColumnLayout::Columns(vec![
        col(60.0, 80.0, 290.0, 700.0),
        col(320.0, 80.0, 550.0, 700.0),
    ]);
    let short = ColumnLayout::Columns(vec![
        col(60.0, 80.0, 290.0, 200.0),
        col(320.0, 80.0, 550.0, 200.0),
    ]);
    let setup = stats.setup(&analysis(Vec::new(), vec![tall]));
    assert_eq!(setup.columns, 2);
    assert_eq!(stats.setup(&analysis(Vec::new(), vec![short])).columns, 1);
    assert_eq!(
        stats
            .setup(&analysis(Vec::new(), vec![ColumnLayout::Single]))
            .columns,
        1
    );
    // Márgenes desde el texto: izquierda 60 pt, derecha 612 − 545 pt.
    assert!((setup.margins.x0 - 60.0).abs() < 0.5, "{:?}", setup.margins);
    assert!((setup.margins.x1 - 67.0).abs() < 0.5, "{:?}", setup.margins);
    // Una sola página: media línea de tolerancia abajo (792 − 702 − 5 pt).
    assert!((setup.margins.y1 - 85.0).abs() < 0.5, "{:?}", setup.margins);
    assert_eq!(setup.width_pt, 612.0);
}

#[test]
fn margins_use_a_low_percentile_and_include_tables() {
    let page = |glyphs: Vec<Glyph>| sp_pdf::PageContent {
        width: 612.0,
        height: 792.0,
        glyphs,
        images: Vec::new(),
        paths: Vec::new(),
        unreadable_ratio: 0.0,
        skipped_images: 0,
    };
    let text = |x: f32, y: f32| glyph('a', x, y, 10.0, "Arial");
    let mut stats = PageStats::new();
    // Tres páginas de texto a 72 pt y una con el texto a 50 pt: la mediana daría 72.
    for x in [72.0, 72.0, 72.0, 50.0] {
        stats.push(&page(vec![text(x, 120.0), text(535.0, 600.0)]));
    }
    let single = vec![ColumnLayout::Single; 4];
    let mut a = analysis(Vec::new(), single.clone());
    let setup = stats.setup(&a);
    assert!((setup.margins.x0 - 50.0).abs() < 0.5, "{:?}", setup.margins);
    // Una tabla que sale del texto por la derecha en la página 1 cuenta para el margen.
    let t = Table::new(
        TableKind::Ruled,
        Rect {
            x0: 72.0,
            y0: 200.0,
            x1: 590.0,
            y1: 260.0,
        },
        vec![72.0, 590.0],
        vec![200.0, 260.0],
        Vec::new(),
    );
    a.items = vec![DocItem::Table(t)];
    a.item_pages = vec![1];
    let setup = stats.setup(&a);
    assert!((setup.margins.x1 - 22.0).abs() < 0.5, "{:?}", setup.margins);
}

#[test]
fn space_before_comes_from_the_vertical_gap_on_the_same_page() {
    let para =
        |baseline: f32| DocItem::Paragraph(block(vec![line("texto", 72.0, baseline, "Arial")]));
    // Cajas de 10 pt: 92–102 y 132–142 → hueco 30 pt, menos 1,5 pt de interlineado sencillo.
    // Tras el salto, desde el margen superior (72 pt): línea base 300 = 72 + antes + 11,5 − 2,2,
    // antes = 218,7 pt.
    let items = vec![para(100.0), para(140.0), DocItem::PageBreak, para(300.0)];
    let path = write_items(&items, &letter(), "gaps");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let before: Vec<&str> = doc
        .all("w:spacing")
        .iter()
        .map(|s| s.attr("w:before").unwrap())
        .collect();
    assert_eq!(before, ["0", "570", "4374"]);
}

#[test]
fn line_spacing_is_the_measured_baseline_step() {
    // Paso de línea base 27,6 pt (doble espacio) → w:line 552 «exact» (el paso deja sitio de sobra
    // a la letra de 10 pt: Word y LibreOffice no lo agrandan por la fuente sustituta ni por la
    // viñeta); un párrafo de una línea del mismo tamaño usa la mediana del documento.
    let two = DocItem::Paragraph(block(vec![
        line("primera linea", 72.0, 100.0, "Arial"),
        line("segunda linea", 72.0, 127.6, "Arial"),
    ]));
    let one = DocItem::Paragraph(block(vec![line("sola", 72.0, 200.0, "Arial")]));
    let path = write_items(&[two, one], &letter(), "spacing");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let sp: Vec<(String, String)> = doc
        .all("w:spacing")
        .iter()
        .map(|s| {
            (
                s.attr("w:line").unwrap().to_string(),
                s.attr("w:lineRule").unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        sp,
        [
            ("552".to_string(), "exact".to_string()),
            ("552".to_string(), "exact".to_string())
        ]
    );
}

#[test]
fn a_new_page_resets_the_measured_space_before() {
    let para =
        |baseline: f32| DocItem::Paragraph(block(vec![line("texto", 72.0, baseline, "Arial")]));
    // Mismo hueco que en el test anterior, pero el segundo párrafo está en otra página.
    let path = write_paged(&[para(100.0), para(140.0)], &[0, 1], &letter(), "pages");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let before: Vec<&str> = doc
        .all("w:spacing")
        .iter()
        .map(|s| s.attr("w:before").unwrap())
        .collect();
    assert_eq!(before, ["0", "0"]);
}

#[test]
fn a_heading_that_opens_a_new_pdf_page_keeps_its_default_space_before() {
    let para =
        |baseline: f32| DocItem::Paragraph(block(vec![line("texto", 72.0, baseline, "Arial")]));
    let head = DocItem::Heading {
        level: 1,
        block: block(vec![line("Capitulo", 72.0, 90.0, "Arial")]),
    };
    // Primer elemento del documento: 0; título al principio de otra página: 240 (12 pt).
    let path = write_paged(&[para(600.0), head], &[0, 1], &letter(), "page-heading");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let before: Vec<&str> = doc
        .all("w:spacing")
        .iter()
        .map(|s| s.attr("w:before").unwrap())
        .collect();
    assert_eq!(before, ["0", "240"]);
}

#[test]
fn margins_fall_back_when_every_page_ends_early() {
    let page = |glyphs: Vec<Glyph>| sp_pdf::PageContent {
        width: 612.0,
        height: 792.0,
        glyphs,
        images: Vec::new(),
        paths: Vec::new(),
        unreadable_ratio: 0.0,
        skipped_images: 0,
    };
    let text = |x: f32, y: f32| glyph('a', x, y, 10.0, "Arial");
    let mut stats = PageStats::new();
    // Dos páginas que acaban a media altura: el margen inferior sería ~490 pt (tope del 30 %).
    for _ in 0..2 {
        stats.push(&page(vec![text(72.0, 90.0), text(500.0, 300.0)]));
    }
    let setup = stats.setup(&analysis(Vec::new(), vec![ColumnLayout::Single; 2]));
    // Arriba: cima del glifo (90 − 8 = 82 pt) menos 0,2 em del hueco que Word deja sobre la
    // primera línea = 80 pt; abajo pasa a ese mismo margen.
    assert!((setup.margins.y0 - 80.0).abs() < 0.5, "{:?}", setup.margins);
    assert!((setup.margins.y1 - 80.0).abs() < 0.5, "{:?}", setup.margins);
}

#[test]
fn columns_item_is_a_borderless_one_row_table_with_its_own_lists() {
    let head = |t: &str, x: f32| DocItem::Heading {
        level: 2,
        block: block(vec![line(t, x, 300.0, "Arial")]),
    };
    let bullet = |t: &str, x: f32, y: f32| DocItem::ListItem {
        ordered: false,
        level: 0,
        marker: None,
        marker_x: None,
        block: block(vec![line(t, x, y, "Arial")]),
    };
    let cols = DocItem::Columns {
        cols: vec![
            vec![
                head("Aptitudes", 72.0),
                bullet("uno", 90.0, 320.0),
                bullet("dos", 90.0, 335.0),
            ],
            vec![head("Idiomas", 340.0), bullet("tres", 358.0, 320.0)],
        ],
        widths: vec![268.0, 200.0],
    };
    let items = vec![
        DocItem::Paragraph(block(vec![line("antes", 72.0, 200.0, "Arial")])),
        cols,
        DocItem::Paragraph(block(vec![line("despues", 72.0, 400.0, "Arial")])),
    ];
    let path = write_items(&items, &letter(), "columns");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let tbl = doc.first("w:tbl").unwrap();
    assert_eq!(tbl.all("w:tr").len(), 1);
    let grid: Vec<u32> = tbl
        .all("w:gridCol")
        .iter()
        .map(|g| g.attr("w:w").unwrap().parse().unwrap())
        .collect();
    // 268 + 200 pt caben en los 468 pt del área de texto: sin escalar.
    assert_eq!(grid, [5360, 4000]);
    // Sin bordes y sin márgenes de celda.
    let borders = tbl.first("w:tblBorders").unwrap();
    assert!(
        borders
            .children
            .iter()
            .all(|b| b.attr("w:val") == Some("nil"))
    );
    let mar = tbl.first("w:tblCellMar").unwrap();
    assert!(mar.children.iter().all(|m| m.attr("w:w") == Some("0")));
    let tcs: Vec<&Node> = tbl.all("w:tc");
    assert_eq!(tcs.len(), 2);
    // Títulos y listas dentro de cada celda; cada columna, su propia lista.
    let num_of = |tc: &Node| -> Vec<String> {
        tc.all("w:numId")
            .iter()
            .map(|n| n.attr("w:val").unwrap().to_string())
            .collect()
    };
    let (a, b) = (num_of(tcs[0]), num_of(tcs[1]));
    assert_eq!(a.len(), 2);
    assert_eq!(b.len(), 1);
    assert_eq!(a[0], a[1]);
    assert_ne!(a[0], b[0]);
    assert!(
        tcs[0]
            .all("w:pStyle")
            .iter()
            .any(|s| s.attr("w:val") == Some("Heading2"))
    );
    for tc in &tcs {
        assert_eq!(tc.children.last().unwrap().name, "w:p");
    }
    assert_eq!(doc.all("w:p").len(), 7);
    // El hueco sobre la región (90 pt, tope 36 pt) va en el primer párrafo de cada celda.
    for tc in &tcs {
        let first = tc.first("w:spacing").unwrap();
        assert_eq!(first.attr("w:before"), Some("720"), "{:?}", first.attrs);
    }
}

#[test]
fn columns_region_that_opens_a_new_page_keeps_the_default_space_before() {
    let head = |t: &str, x: f32| DocItem::Heading {
        level: 2,
        block: block(vec![line(t, x, 90.0, "Arial")]),
    };
    let cols = DocItem::Columns {
        cols: vec![vec![head("Aptitudes", 72.0)], vec![head("Idiomas", 340.0)]],
        widths: vec![268.0, 200.0],
    };
    let para = DocItem::Paragraph(block(vec![line("antes", 72.0, 600.0, "Arial")]));
    // La región es lo primero de la página 1: su hueco no se puede medir (como un título que
    // abre página), no es el principio del documento.
    let path = write_paged(&[para, cols], &[0, 1], &letter(), "columns-new-page");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let tcs: Vec<&Node> = doc.all("w:tc");
    assert_eq!(tcs.len(), 2);
    for tc in &tcs {
        let first = tc.first("w:spacing").unwrap();
        assert_eq!(first.attr("w:before"), Some("240"), "{:?}", first.attrs);
    }
}

#[test]
fn last_column_takes_the_remaining_width() {
    let para = |t: &str, x: f32| DocItem::Paragraph(block(vec![line(t, x, 300.0, "Arial")]));
    let cols = DocItem::Columns {
        cols: vec![vec![para("izquierda", 72.0)], vec![para("derecha", 340.0)]],
        widths: vec![268.0, 100.0],
    };
    let path = write_items(&[cols], &letter(), "columns-rest");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let grid: Vec<u32> = doc
        .all("w:gridCol")
        .iter()
        .map(|g| g.attr("w:w").unwrap().parse().unwrap())
        .collect();
    // Área de 468 pt = 9 360 twips: la última columna llega al borde.
    assert_eq!(grid, [5360, 4000]);
}

#[test]
fn two_column_section_and_a_wide_image_scaled_to_the_column_and_centred() {
    // PNG mínimo válido (1×1).
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let img = sp_pdf::ImageObj {
        z: 0,
        bbox: Rect {
            x0: 0.0,
            y0: 100.0,
            x1: 612.0,
            y1: 200.0,
        },
        png,
        from_pattern: false,
    };
    let setup = PageSetup {
        columns: 2,
        ..letter()
    };
    let path = write_items(&[DocItem::Image(img)], &setup, "image");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let cols = doc.first("w:sectPr").unwrap().first("w:cols").unwrap();
    assert_eq!(cols.attr("w:num"), Some("2"));
    // Columna: (612 − 144 − 36) / 2 = 216 pt → 2 743 200 EMU; alto proporcional.
    let ext = doc.first("wp:extent").unwrap();
    assert_eq!(ext.attr("cx"), Some("2743200"));
    let cy: u64 = ext.attr("cy").unwrap().parse().unwrap();
    assert!(
        (cy as f64 - 100.0 * 216.0 / 612.0 * 12_700.0).abs() < 2.0,
        "{cy}"
    );
    let jc = doc.first("w:jc").unwrap();
    assert_eq!(jc.attr("w:val"), Some("center"));
}

/// Tabla reglada de `cols` columnas y 2 filas con el texto `f{fila}c{columna}` en cada celda.
fn grid_table(cols: usize) -> DocItem {
    let col_edges: Vec<f32> = (0..=cols).map(|c| 72.0 + c as f32 * 6.0).collect();
    let cells = (0..2)
        .flat_map(|r| (0..cols).map(move |c| (r, c)))
        .map(|(row, col)| Cell {
            row,
            col,
            rowspan: 1,
            colspan: 1,
            text: format!("f{row}c{col}"),
            spans: Vec::new(),
            fill: None,
            align: Align::Left,
            value: CellValue::Text(format!("f{row}c{col}")),
        })
        .collect();
    let bbox = Rect {
        x0: 72.0,
        y0: 100.0,
        x1: col_edges[cols],
        y1: 130.0,
    };
    DocItem::Table(Table::new(
        TableKind::Ruled,
        bbox,
        col_edges,
        vec![100.0, 115.0, 130.0],
        cells,
    ))
}

#[test]
fn tables_wider_than_word_allows_become_tab_separated_paragraphs() {
    // Word no abre un documento con una tabla de más de 63 columnas.
    let path = write_items(&[grid_table(63)], &letter(), "tabla-63");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    assert_eq!(doc.all("w:tbl").len(), 1);

    let path = write_items(&[grid_table(64)], &letter(), "tabla-64");
    let xml = entry(&path, "word/document.xml").unwrap();
    let doc = parse(&xml);
    assert!(doc.all("w:tbl").is_empty());
    let rows: Vec<String> = body_paragraphs(&doc)
        .iter()
        .map(|p| p.para_text())
        .filter(|t| !t.trim().is_empty())
        .collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(xml.matches("<w:tab/>").count(), 2 * 63);
    for c in 0..64 {
        assert!(xml.contains(&format!(">f1c{c}<")), "f1c{c}");
    }
}

#[test]
fn tex_fonts_are_written_as_an_installed_family_with_their_style() {
    let items = vec![DocItem::Paragraph(block(vec![line(
        "Developer",
        72.0,
        100.0,
        "LMRoman10-Bold",
    )]))];
    let path = write_items(&items, &letter(), "fuente-tex");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert!(xml.contains(r#"w:ascii="Cambria""#), "{xml}");
    assert!(!xml.contains("LMRoman"), "{xml}");
    assert!(xml.contains("<w:b/>"), "{xml}");
    let styles = entry(&path, "word/styles.xml").unwrap();
    assert!(!styles.contains("LMRoman"), "{styles}");
}

#[test]
fn fonts_used_lists_each_written_family_once() {
    let items = vec![
        DocItem::Paragraph(block(vec![line("Hola", 72.0, 100.0, "LMRoman10-Bold")])),
        DocItem::Paragraph(block(vec![line("Adios", 72.0, 120.0, "LMRoman10-Regular")])),
        DocItem::Paragraph(block(vec![line("Otra", 72.0, 140.0, "Calibri")])),
    ];
    let used = sp_ooxml::fonts_used(&items);
    let names: Vec<(&str, bool)> = used
        .iter()
        .map(|f| (f.family.as_str(), f.substituted))
        .collect();
    assert_eq!(names, vec![("Calibri", false), ("Cambria", true)]);
}

#[test]
fn tabbed_rows_are_one_paragraph_each_with_a_right_tab() {
    let rows = vec![
        (
            line("Cargo", 72.0, 100.0, "Calibri-Bold"),
            line("Nov 2025", 480.0, 100.0, "Calibri"),
        ),
        (
            line("Empresa", 72.0, 114.0, "Calibri"),
            line("Bogota", 490.0, 114.0, "Calibri"),
        ),
    ];
    let items = vec![DocItem::Tabbed {
        rows,
        right_edge: 540.0,
    }];
    let path = write_items(&items, &letter(), "tabulada");
    let xml = entry(&path, "word/document.xml").unwrap();
    // 540 − 72 de margen = 468 pt = 9360 twips.
    assert_eq!(
        xml.matches(r#"<w:tab w:val="right" w:pos="9360"/>"#)
            .count(),
        2,
        "{xml}"
    );
    assert_eq!(xml.matches("<w:r><w:tab/></w:r>").count(), 2, "{xml}");
    let order = ["Cargo", "Nov", "Empresa", "Bogota"].map(|w| xml.find(w).unwrap());
    assert!(order.windows(2).all(|p| p[0] < p[1]), "{xml}");
}

fn rule_at(y: f32) -> DocItem {
    DocItem::Rule {
        x0: 72.0,
        x1: 540.0,
        y,
        width: 0.5,
        color: Rgba(0x33, 0x66, 0x99, 255),
    }
}

#[test]
fn a_rule_under_a_heading_is_its_bottom_border() {
    let items = vec![
        DocItem::Heading {
            level: 1,
            block: block(vec![line("Resumen", 72.0, 100.0, "Calibri-Bold")]),
        },
        rule_at(106.0),
        DocItem::Paragraph(block(vec![line("Texto", 72.0, 130.0, "Calibri")])),
    ];
    let path = write_items(&items, &letter(), "filete-titulo");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert_eq!(xml.matches("<w:pBdr>").count(), 1, "{xml}");
    // 0,5 pt = 4 octavos; color del trazo.
    assert!(
        xml.contains(r#"<w:bottom w:val="single" w:sz="4""#) && xml.contains(r#"w:color="336699""#),
        "{xml}"
    );
    let border = xml.find("<w:pBdr>").unwrap();
    assert!(
        xml.find("Resumen").unwrap() > border,
        "el borde va en el párrafo del título: {xml}"
    );
    assert!(xml.find("Texto").unwrap() > border);
    let doc = parse(&xml);
    assert_eq!(
        body_paragraphs(&doc).len(),
        2,
        "sin párrafo vacío para el filete: {xml}"
    );
}

#[test]
fn a_rule_after_an_image_or_far_from_text_is_its_own_paragraph() {
    let items = vec![
        DocItem::Paragraph(block(vec![line("Arriba", 72.0, 100.0, "Calibri")])),
        rule_at(200.0),
    ];
    let path = write_items(&items, &letter(), "filete-suelto");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert_eq!(xml.matches("<w:pBdr>").count(), 1, "{xml}");
    assert!(
        xml.find("Arriba").unwrap() < xml.find("<w:pBdr>").unwrap(),
        "{xml}"
    );
}

// ---------- alineación, listas y saltos (spec 2026-12-08 §6.7) ----------

#[test]
fn a_single_centered_line_is_centered() {
    // Área de texto 72–540 (centro 306); «Titulo» mide 30 pt.
    let items = vec![
        DocItem::Paragraph(block(vec![line("Titulo", 291.0, 100.0, "Calibri")])),
        DocItem::Paragraph(block(vec![line("Izquierda", 72.0, 120.0, "Calibri")])),
    ];
    let path = write_items(&items, &letter(), "centrada");
    let xml = entry(&path, "word/document.xml").unwrap();
    let jcs: Vec<&str> = xml
        .match_indices("<w:jc w:val=\"")
        .map(|(i, _)| &xml[i + 13..i + 19])
        .collect();
    assert_eq!(jcs, ["center", "left\"/"], "{xml}");
}

#[test]
fn a_centered_block_keeps_its_lines() {
    let mut b = block(vec![
        line("Uno dos", 271.0, 100.0, "Calibri"),
        line("Tres cuatro cinco", 246.0, 114.0, "Calibri"),
    ]);
    b.align = Align::Center;
    let path = write_items(&[DocItem::Paragraph(b)], &letter(), "centrada-2");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert_eq!(xml.matches("<w:br/>").count(), 1, "{xml}");
    assert!(xml.contains(r#"<w:jc w:val="center"/>"#), "{xml}");
}

#[test]
fn list_indent_comes_from_the_marker_and_text_positions() {
    let items = vec![DocItem::ListItem {
        ordered: false,
        level: 0,
        marker: None,
        marker_x: Some(75.0),
        block: block(vec![line("Texto", 86.0, 100.0, "Calibri")]),
    }];
    let path = write_items(&items, &letter(), "lista-sangria");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert!(
        xml.contains(r#"<w:ind w:left="280" w:hanging="220"/>"#),
        "{xml}"
    );
}

#[test]
fn a_page_break_is_page_break_before_on_the_next_paragraph() {
    let items = vec![
        DocItem::Paragraph(block(vec![line("Uno", 72.0, 100.0, "Calibri")])),
        DocItem::PageBreak,
        DocItem::Paragraph(block(vec![line("Dos", 72.0, 100.0, "Calibri")])),
    ];
    let path = write_items(&items, &letter(), "salto-antes");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert!(!xml.contains(r#"w:type="page""#), "{xml}");
    assert_eq!(xml.matches("<w:pageBreakBefore/>").count(), 1, "{xml}");
    assert!(xml.find("<w:pageBreakBefore/>").unwrap() < xml.find("Dos").unwrap());
    assert!(xml.find("<w:pageBreakBefore/>").unwrap() > xml.find("Uno").unwrap());
}

#[test]
fn top_margin_follows_kept_text_even_inside_the_header_band() {
    // Dos páginas cuyo primer texto (un título que no se repite, y por eso el análisis no
    // quita) está a 45 pt, dentro de la banda de cabecera (8 % de 792 = 63 pt).
    let page = |glyphs: Vec<Glyph>| sp_pdf::PageContent {
        width: 612.0,
        height: 792.0,
        glyphs,
        images: Vec::new(),
        paths: Vec::new(),
        unreadable_ratio: 0.0,
        skipped_images: 0,
    };
    let mut stats = PageStats::new();
    for _ in 0..2 {
        stats.push(&page(vec![
            glyph('T', 72.0, 53.0, 10.0, "Arial"),
            glyph('a', 72.0, 120.0, 10.0, "Arial"),
            glyph('z', 72.0, 700.0, 10.0, "Arial"),
        ]));
    }
    let items = vec![
        DocItem::Heading {
            level: 1,
            block: block(vec![line("T", 72.0, 53.0, "Arial")]),
        },
        DocItem::Paragraph(block(vec![line("a", 72.0, 120.0, "Arial")])),
        DocItem::PageBreak,
        DocItem::Heading {
            level: 1,
            block: block(vec![line("T", 72.0, 53.0, "Arial")]),
        },
        DocItem::Paragraph(block(vec![line("z", 72.0, 700.0, "Arial")])),
    ];
    let mut a = analysis(items, vec![ColumnLayout::Single; 2]);
    a.item_pages = vec![0, 0, 1, 1, 1];
    let setup = stats.setup(&a);
    // Caja del título: 45–55 pt; menos 0,2 em de holgura de Word = 43 pt.
    assert!((setup.margins.y0 - 43.0).abs() < 0.5, "{:?}", setup.margins);
    // Abajo: 792 − 702 (caja de «z») = 90 pt, menos media línea de holgura (5 pt) también con
    // varias páginas: un desfase de pocos puntos no manda la última línea a otra página.
    assert!((setup.margins.y1 - 85.0).abs() < 0.5, "{:?}", setup.margins);
}

#[test]
fn a_tight_step_keeps_at_least_so_glyphs_are_not_clipped() {
    // Paso de 10,5 pt con letra de 10 pt: «exact» podría cortar ascendentes de la fuente sustituta.
    let tight = DocItem::Paragraph(block(vec![
        line("primera linea", 72.0, 100.0, "Arial"),
        line("segunda linea", 72.0, 110.5, "Arial"),
    ]));
    let path = write_items(&[tight], &letter(), "spacing-justo");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert!(xml.contains(r#"w:lineRule="atLeast""#), "{xml}");
}

#[test]
fn space_before_comes_from_baselines_not_glyph_boxes() {
    // Igual que `space_before_comes_from_the_vertical_gap_on_the_same_page`, pero la primera
    // línea tiene una caja 3 pt más baja (descendentes largos): el hueco entre líneas base no
    // cambia y el espacio antes tampoco.
    let mut first = block(vec![line("texto", 72.0, 100.0, "Arial")]);
    first.lines[0].bbox.y1 += 3.0;
    first.bbox.y1 += 3.0;
    let items = vec![
        DocItem::Paragraph(first),
        DocItem::Paragraph(block(vec![line("texto", 72.0, 140.0, "Arial")])),
    ];
    let path = write_items(&items, &letter(), "gaps-base");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let before: Vec<&str> = doc
        .all("w:spacing")
        .iter()
        .map(|s| s.attr("w:before").unwrap())
        .collect();
    assert_eq!(before, ["0", "570"]);
}

#[test]
fn grid_tables_write_each_cell_side_and_exact_row_heights() {
    let cell = |col, text: &str| Cell {
        row: 0,
        col,
        rowspan: 1,
        colspan: 1,
        text: text.into(),
        spans: Vec::new(),
        fill: None,
        align: Align::Left,
        value: CellValue::Text(text.into()),
    };
    let mut t = Table::new(
        TableKind::Ruled,
        Rect {
            x0: 72.0,
            y0: 100.0,
            x1: 272.0,
            y1: 125.0,
        },
        vec![72.0, 172.0, 272.0],
        vec![100.0, 125.0],
        vec![cell(0, "uno\ndos"), cell(1, "tres")],
    );
    let black = Some((1.0, Rgba(0, 0, 0, 255)));
    t.borders = vec![
        CellBorders {
            top: black,
            right: None,
            bottom: Some((0.5, Rgba(0x80, 0, 0, 255))),
            left: black,
        },
        CellBorders::default(),
    ];
    t.exact_rows = true;
    let path = write_items(&[DocItem::Table(t)], &letter(), "rejilla-real");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert!(!xml.contains("<w:tblBorders>"), "{xml}");
    assert!(
        xml.contains(r#"<w:trHeight w:val="500" w:hRule="exact"/>"#),
        "{xml}"
    );
    // Primera celda: arriba e izquierda de 1 pt (8 octavos), abajo de 0,5 pt granate, sin derecha.
    assert!(
        xml.contains(concat!(
            r#"<w:tcBorders><w:top w:val="single" w:sz="8" w:space="0" w:color="000000"/>"#,
            r#"<w:left w:val="single" w:sz="8" w:space="0" w:color="000000"/>"#,
            r#"<w:bottom w:val="single" w:sz="4" w:space="0" w:color="800000"/>"#,
            r#"<w:right w:val="nil"/></w:tcBorders>"#
        )),
        "{xml}"
    );
    // Segunda: todos los lados sin borde.
    assert!(
        xml.contains(concat!(
            r#"<w:tcBorders><w:top w:val="nil"/><w:left w:val="nil"/>"#,
            r#"<w:bottom w:val="nil"/><w:right w:val="nil"/></w:tcBorders>"#
        )),
        "{xml}"
    );
    // En una fila de alto fijo, las líneas de la celda se conservan.
    assert!(
        xml.contains("uno</w:t><w:br/><w:t xml:space=\"preserve\">dos"),
        "{xml}"
    );
}

// ---------- páginas fijas (spec 2026-12-08 §6.7) ----------

fn fixed_table(x0: f32, y0: f32) -> Table {
    let cell = Cell {
        row: 0,
        col: 0,
        rowspan: 1,
        colspan: 1,
        text: "Fecha".into(),
        spans: Vec::new(),
        fill: None,
        align: Align::Left,
        value: CellValue::Text("Fecha".into()),
    };
    let mut t = Table::new(
        TableKind::Ruled,
        Rect {
            x0,
            y0,
            x1: x0 + 200.0,
            y1: y0 + 20.0,
        },
        vec![x0, x0 + 200.0],
        vec![y0, y0 + 20.0],
        vec![cell],
    );
    t.borders = vec![CellBorders::default()];
    t.exact_rows = true;
    t
}

fn write_fixed(
    items: &[DocItem],
    pages: &[usize],
    fixed: &[Option<(f32, f32)>],
    tag: &str,
) -> String {
    let path = out_dir().join(format!("{tag}.docx"));
    let _ = std::fs::remove_file(&path);
    write_docx_fixed(items, pages, &letter(), fixed, &path).unwrap();
    every_part_is_well_formed(&path);
    entry(&path, "word/document.xml").unwrap()
}

fn attr(xml: &str, after: &str, name: &str) -> f32 {
    let at = xml
        .find(after)
        .unwrap_or_else(|| panic!("falta {after}: {xml}"));
    let rest = &xml[at..];
    let key = format!(r#"{name}=""#);
    let v = &rest[rest.find(&key).unwrap() + key.len()..];
    v[..v.find('"').unwrap()].parse().unwrap()
}

#[test]
fn a_fixed_page_is_a_section_of_its_size_with_everything_in_place() {
    let items = vec![
        DocItem::Table(fixed_table(30.0, 40.0)),
        DocItem::Paragraph(block(vec![line("Yo", 100.0, 310.0, "Arial")])),
        DocItem::Shape(Shape {
            bbox: Rect {
                x0: 400.0,
                y0: 100.0,
                x1: 415.0,
                y1: 115.0,
            },
            kind: ShapeKind::RoundRect,
            fill: None,
            stroke: Some((0.5, Rgba(0, 0, 0, 255))),
        }),
        DocItem::Rule {
            x0: 130.0,
            x1: 250.0,
            y: 320.0,
            width: 0.5,
            color: Rgba(0, 0, 0, 255),
        },
    ];
    let xml = write_fixed(&items, &[0, 0, 0, 0], &[Some((720.0, 932.0))], "fija");
    // Una sola sección, la del cuerpo, del tamaño de la página y sin márgenes.
    assert_eq!(xml.matches("<w:sectPr>").count(), 1, "{xml}");
    assert!(
        xml.contains(r#"<w:pgSz w:w="14400" w:h="18640"/>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<w:pgMar w:top="0" w:right="0" w:bottom="0" w:left="0""#));
    // Tabla flotante en su sitio, sin escalar.
    assert_eq!(attr(&xml, "<w:tblpPr", "w:tblpX"), 600.0);
    assert_eq!(attr(&xml, "<w:tblpPr", "w:tblpY"), 800.0);
    assert!(xml.contains(r#"<w:gridCol w:w="4000"/>"#));
    // El texto, en un marco en x = 100 pt cuya primera línea base cae en 310 pt (± 1 pt).
    assert_eq!(attr(&xml, "<w:framePr", "w:x"), 2000.0);
    let y = attr(&xml, "<w:framePr", "w:y") / 20.0;
    let line = attr(&xml, "<w:framePr", "w:line") / 20.0;
    let base = y + line - 0.22 * 10.0;
    assert!((base - 310.0).abs() <= 1.0, "línea base en {base}");
    // La casilla y la raya, ancladas a la página.
    assert!(xml.contains(r#"prst="roundRect""#), "{xml}");
    assert!(xml.contains(r#"prst="line""#), "{xml}");
    assert!(
        xml.contains(r#"<wp:positionH relativeFrom="page"><wp:posOffset>5080000</wp:posOffset>"#)
    );
}

#[test]
fn a_fixed_page_between_flow_pages_is_its_own_section() {
    let p = |t: &str, y: f32| DocItem::Paragraph(block(vec![line(t, 72.0, y, "Arial")]));
    let items = vec![
        p("uno", 100.0),
        DocItem::PageBreak,
        p("dos", 100.0),
        DocItem::PageBreak,
        p("tres", 100.0),
    ];
    let xml = write_fixed(
        &items,
        &[0, 1, 1, 2, 2],
        &[None, Some((720.0, 932.0)), None],
        "fija-en-medio",
    );
    // Tres secciones: carta, la fija y carta otra vez; los saltos los ponen las secciones.
    assert_eq!(xml.matches("<w:sectPr>").count(), 3, "{xml}");
    assert!(!xml.contains("pageBreakBefore"), "{xml}");
    let order: Vec<usize> = ["uno", "dos", "tres"]
        .iter()
        .map(|t| xml.find(&format!(">{t}<")).unwrap())
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]));
    let sects: Vec<usize> = xml.match_indices("<w:sectPr>").map(|(i, _)| i).collect();
    assert!(order[0] < sects[0] && sects[0] < order[1] && order[1] < sects[1]);
    assert!(xml[sects[0]..].starts_with(r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>"#));
    assert!(xml[sects[1]..].starts_with(r#"<w:sectPr><w:pgSz w:w="14400" w:h="18640"/>"#));
}

#[test]
fn grid_cells_put_their_text_where_the_pdf_has_it() {
    // Celda de 200 × 50 pt con dos líneas a 6 pt del borde izquierdo, líneas base 115 y 127.
    let spans: Vec<_> = [("uno", 115.0), ("dos", 127.0)]
        .iter()
        .flat_map(|(t, y)| line(t, 78.0, *y, "Arial").words[0].spans.clone())
        .collect();
    let cell = Cell {
        row: 0,
        col: 0,
        rowspan: 1,
        colspan: 1,
        text: "uno\ndos".into(),
        spans,
        fill: None,
        align: Align::Left,
        value: CellValue::Text("uno dos".into()),
    };
    let mut t = Table::new(
        TableKind::Ruled,
        Rect {
            x0: 72.0,
            y0: 100.0,
            x1: 272.0,
            y1: 150.0,
        },
        vec![72.0, 272.0],
        vec![100.0, 150.0],
        vec![cell],
    );
    t.borders = vec![CellBorders::default()];
    t.exact_rows = true;
    let path = write_items(&[DocItem::Table(t)], &letter(), "celda-exacta");
    let xml = entry(&path, "word/document.xml").unwrap();
    // Sin márgenes de tabla; el de la celda, el del PDF (6 pt).
    assert!(
        xml.contains(
            r#"<w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/>"#
        ),
        "{xml}"
    );
    assert!(
        xml.contains(
            r#"<w:tcMar><w:left w:w="120" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tcMar>"#
        ),
        "{xml}"
    );
    assert!(xml.contains(r#"<w:vAlign w:val="top"/>"#), "{xml}");
    // Paso exacto de 12 pt y la primera línea base en 115 pt: 115 − 100 − 12 + 0,22 × 10 = 5,2 pt.
    assert!(
        xml.contains(r#"<w:spacing w:before="104" w:after="0" w:line="240" w:lineRule="exact"/>"#),
        "{xml}"
    );
}

#[test]
fn grid_cell_lines_far_apart_keep_their_baselines_and_left_edges() {
    // Una línea larga y otra corta, ambas desde x = 78: alineadas a la izquierda aunque la caja
    // del conjunto parezca centrada; la segunda, 40 pt más abajo.
    let spans: Vec<_> = [
        ("primera linea bastante larga de la celda", 115.0),
        ("fin", 155.0),
    ]
    .iter()
    .flat_map(|(t, y)| {
        line(t, 78.0, *y, "Arial")
            .words
            .iter()
            .flat_map(|w| w.spans.clone())
            .collect::<Vec<_>>()
    })
    .collect();
    let cell = Cell {
        row: 0,
        col: 0,
        rowspan: 1,
        colspan: 1,
        text: "primera linea bastante larga de la celda\nfin".into(),
        spans,
        fill: None,
        align: Align::Center,
        value: CellValue::Text(String::new()),
    };
    let mut t = Table::new(
        TableKind::Ruled,
        Rect {
            x0: 72.0,
            y0: 100.0,
            x1: 290.0,
            y1: 170.0,
        },
        vec![72.0, 290.0],
        vec![100.0, 170.0],
        vec![cell],
    );
    t.borders = vec![CellBorders::default()];
    t.exact_rows = true;
    let path = write_items(&[DocItem::Table(t)], &letter(), "celda-lineas-sueltas");
    let xml = entry(&path, "word/document.xml").unwrap();
    // Dos párrafos a la izquierda: el primero con su línea base en 115 (12 pt de línea por
    // defecto: 115 − 100 − 11,5 + 2,2 = 5,7 pt) y el segundo 40 − 11,5 = 28,5 pt después.
    assert!(xml.contains(r#"<w:spacing w:before="114" w:after="0" w:line="230" w:lineRule="exact"/><w:jc w:val="left"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:spacing w:before="570" w:after="0" w:line="230" w:lineRule="exact"/><w:jc w:val="left"/>"#), "{xml}");
    assert!(!xml.contains("<w:br/>"), "{xml}");
}

#[test]
fn the_first_heading_of_a_new_page_sits_where_the_pdf_has_it() {
    // Página 2: un título con su línea base a 130 pt; el margen superior es de 72 pt. Con
    // interlineado exacto de 11,5 pt, la línea base cae en 72 + antes + 11,5 − 0,22 × 10, así
    // que antes = 130 − 72 − 11,5 + 2,2 = 48,7 pt (no el espacio fijo de título, 12 pt).
    let items = vec![
        DocItem::Paragraph(block(vec![line("Uno", 72.0, 100.0, "Calibri")])),
        DocItem::PageBreak,
        DocItem::Heading {
            level: 1,
            block: block(vec![line("Dos", 72.0, 130.0, "Calibri")]),
        },
    ];
    let path = write_paged(&items, &[0, 1, 1], &letter(), "titulo-tras-salto");
    let xml = entry(&path, "word/document.xml").unwrap();
    let at = xml.find("<w:pageBreakBefore/>").unwrap();
    assert!(
        xml[at..]
            .contains(r#"<w:spacing w:before="974" w:after="0" w:line="230" w:lineRule="exact"/>"#),
        "{xml}"
    );
}

#[test]
fn a_grid_table_scaled_down_on_a_flow_page_lets_its_rows_grow() {
    // 600 pt de ancho en un área de 468 pt: la fila escalada no puede ser de alto exacto (el
    // texto no se escala y se cortaría) ni colocar el texto con medidas del PDF.
    let mut t = fixed_table(6.0, 100.0);
    t.bbox.x1 = 606.0;
    t.col_edges = vec![6.0, 606.0];
    t.cells[0].spans = line("Fecha", 10.0, 115.0, "Arial").words[0].spans.clone();
    let path = write_items(&[DocItem::Table(t)], &letter(), "rejilla-escalada");
    let xml = entry(&path, "word/document.xml").unwrap();
    assert!(xml.contains(r#"w:hRule="atLeast""#), "{xml}");
    assert!(!xml.contains("<w:tcMar>"), "{xml}");
}

#[test]
fn images_on_a_fixed_page_sit_behind_the_text_and_above_the_shapes() {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let img = sp_pdf::ImageObj {
        z: 0,
        bbox: Rect {
            x0: 10.0,
            y0: 10.0,
            x1: 110.0,
            y1: 60.0,
        },
        png,
        from_pattern: false,
    };
    let shape = Shape {
        bbox: Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 200.0,
            y1: 80.0,
        },
        kind: ShapeKind::Rect,
        fill: Some(Rgba(200, 200, 200, 255)),
        stroke: None,
    };
    let items = vec![DocItem::Shape(shape), DocItem::Image(img)];
    let xml = write_fixed(&items, &[0, 0], &[Some((720.0, 932.0))], "fija-imagen");
    let pic = &xml[..xml.find("<pic:pic>").unwrap()];
    let anchor = &pic[pic.rfind("<wp:anchor").unwrap()..];
    assert!(anchor.contains(r#"behindDoc="1""#), "{anchor}");
    let z = attr(anchor, "<wp:anchor", "relativeHeight");
    let shape_z =
        attr(&xml, "prst=", "relativeHeight").min(attr(&xml, "<wp:anchor", "relativeHeight"));
    assert!(z > shape_z, "{xml}");
}

#[test]
fn the_bottom_margin_leaves_room_for_the_lowest_flow_page() {
    // Diez páginas: nueve acaban en 702 pt y una en 720 pt. Cada página del PDF empieza una
    // página de Word, así que la más baja también debe caber: 792 − 722 − 5 = 65 pt.
    let page = |glyphs: Vec<Glyph>| sp_pdf::PageContent {
        width: 612.0,
        height: 792.0,
        glyphs,
        images: Vec::new(),
        paths: Vec::new(),
        unreadable_ratio: 0.0,
        skipped_images: 0,
    };
    let mut stats = PageStats::new();
    for i in 0..10 {
        let last = if i == 4 { 720.0 } else { 702.0 };
        stats.push(&page(vec![
            glyph('a', 72.0, 100.0, 10.0, "Arial"),
            glyph('a', 540.0, last, 10.0, "Arial"),
        ]));
    }
    let setup = stats.setup(&analysis(Vec::new(), vec![ColumnLayout::Single; 10]));
    assert!((setup.margins.y1 - 65.0).abs() < 0.5, "{:?}", setup.margins);
}
