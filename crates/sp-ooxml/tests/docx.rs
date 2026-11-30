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
use sp_ooxml::{PageSetup, PageStats, write_docx};
use sp_pdf::{Glyph, Rect, Rgba, test_service};
use sp_reflow::{
    Align, Block, Cell, CellValue, ColumnLayout, DocItem, DocumentAnalysis, DocumentAnalyzer, Line,
    Table, TableKind, lines, words,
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
    z.file_names().map(str::to_string).collect()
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
    let items = vec![para(100.0), para(140.0), DocItem::PageBreak, para(300.0)];
    let path = write_items(&items, &letter(), "gaps");
    let doc = parse(&entry(&path, "word/document.xml").unwrap());
    let before: Vec<&str> = doc
        .all("w:spacing")
        .iter()
        .map(|s| s.attr("w:before").unwrap())
        .collect();
    assert_eq!(before, ["0", "570", "0"]);
}

#[test]
fn line_spacing_is_at_least_the_measured_baseline_step() {
    // Paso de línea base 27,6 pt (doble espacio de 12 pt) → w:line 552 «atLeast»; un párrafo de
    // una línea del mismo tamaño usa la mediana del documento para ese tamaño.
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
            ("552".to_string(), "atLeast".to_string()),
            ("552".to_string(), "atLeast".to_string())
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
