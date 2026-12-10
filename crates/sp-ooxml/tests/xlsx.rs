//! PDF → Excel: modelo de hoja y escritor xlsx sobre el corpus `docs/examples` (páginas desde 0).
//!
//! La salida se lee con `calamine` (valores) y, para estilos y anchos, directamente del ZIP con
//! `quick-xml` (`xl/styles.xml`, `xl/worksheets/sheetN.xml`). Las idas y vueltas con LibreOffice
//! (xlsx → PDF, ≥ 99 % de palabras) van al arnés del corpus (Task 9, ruling P15).
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use calamine::{Data, Reader, Xlsx, open_workbook};
use quick_xml::Reader as XmlReader;
use quick_xml::events::{BytesStart, Event};
use sp_ooxml::{SheetItem, SheetModel, font_family, pt_to_char_width, sheet_model, write_xlsx};
use sp_pdf::{Rect, Rgba, test_service};
use sp_reflow::{Align, Cell, CellValue, Span, Table, TableKind};

const XLS: Role = Role::Spreadsheet;

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

fn models(name: Role) -> Vec<SheetModel> {
    let svc = test_service();
    let doc = svc.open(&example(name), None).unwrap();
    (0..doc.page_count())
        .map(|i| sheet_model(&format!("Página {}", i + 1), &doc.extract_page(i).unwrap()))
        .collect()
}

/// Libro del `_xls` escrito en un temporal (se conserva el directorio mientras viva).
struct Book {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn xls_book() -> Book {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("salida.xlsx");
    let _ = write_xlsx(&models(XLS), &path).unwrap();
    Book { _dir: dir, path }
}

fn range(book: &Book, sheet: &str) -> calamine::Range<Data> {
    let mut wb: Xlsx<_> = open_workbook(&book.path).unwrap();
    wb.worksheet_range(sheet).unwrap()
}

/// Celdas no vacías con su posición absoluta (fila, columna) desde 0.
fn cells(r: &calamine::Range<Data>) -> Vec<(usize, usize, Data)> {
    let (r0, c0) = r.start().unwrap_or((0, 0));
    r.used_cells()
        .map(|(row, col, d)| (row + r0 as usize, col + c0 as usize, d.clone()))
        .collect()
}

fn find(cs: &[(usize, usize, Data)], text: &str) -> (usize, usize) {
    cs.iter()
        .find(|(_, _, d)| matches!(d, Data::String(s) if s == text))
        .map(|(r, c, _)| (*r, *c))
        .unwrap_or_else(|| panic!("no hay celda «{text}»"))
}

fn at(cs: &[(usize, usize, Data)], row: usize, col: usize) -> Option<&Data> {
    cs.iter()
        .find(|(r, c, _)| *r == row && *c == col)
        .map(|(_, _, d)| d)
}

fn cell_ref(row: usize, col: usize) -> String {
    let mut c = col + 1;
    let mut letters = Vec::new();
    while c > 0 {
        let rem = (c - 1) % 26;
        letters.push(char::from(b'A' + rem as u8));
        c = (c - 1) / 26;
    }
    letters.iter().rev().collect::<String>() + &(row + 1).to_string()
}

// ---------- lectura de estilos ----------

fn zip_text(path: &Path, entry: &str) -> String {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut s = String::new();
    z.by_name(entry).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn attrs(e: &BytesStart<'_>) -> HashMap<String, String> {
    e.attributes()
        .map(|a| {
            let a = a.unwrap();
            (a.key.as_ref().to_string(), a.value.to_string())
        })
        .collect()
}

/// Eventos de apertura (Start y Empty) y cierre, como (nombre, atributos, es_cierre).
fn events(xml: &str) -> Vec<(String, HashMap<String, String>, bool)> {
    let mut rd = XmlReader::from_str(xml);
    let mut out = Vec::new();
    loop {
        match rd.read_event().unwrap() {
            Event::Start(e) => {
                out.push((e.name().as_ref().to_string(), attrs(&e), false));
            }
            Event::Empty(e) => {
                let name: String = e.name().as_ref().to_string();
                out.push((name.clone(), attrs(&e), false));
                out.push((name, HashMap::new(), true));
            }
            Event::End(e) => {
                out.push((e.name().as_ref().to_string(), HashMap::new(), true));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

#[derive(Debug, Default, Clone)]
struct Font {
    bold: bool,
    size: f32,
    name: String,
}

#[derive(Debug, Default, Clone)]
struct Xf {
    num_fmt: String,
    font: Font,
    fill_rgb: Option<String>,
    wrap: bool,
}

/// Estilo (cellXfs resuelto) de cada celda de la hoja `sheet_no` (1-based), por referencia.
fn styles(path: &Path, sheet_no: usize) -> HashMap<String, Xf> {
    let st = events(&zip_text(path, "xl/styles.xml"));
    let mut fmts: HashMap<String, String> = [
        ("0", "General"),
        ("1", "0"),
        ("2", "0.00"),
        ("9", "0%"),
        ("10", "0.00%"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    let (mut fonts, mut fills, mut xfs) = (Vec::new(), Vec::new(), Vec::<Xf>::new());
    let mut section = String::new();
    let mut font = Font::default();
    let mut fill: Option<String> = None;
    for (name, a, close) in st {
        match (name.as_str(), close) {
            ("fonts" | "fills" | "cellXfs" | "cellStyleXfs", false) => section = name.clone(),
            ("fonts" | "fills" | "cellXfs" | "cellStyleXfs", true) => section.clear(),
            ("numFmt", false) => {
                fmts.insert(a["numFmtId"].clone(), a["formatCode"].clone());
            }
            ("font", false) if section == "fonts" => font = Font::default(),
            ("font", true) if section == "fonts" => fonts.push(font.clone()),
            ("b", false) if section == "fonts" => font.bold = true,
            ("sz", false) if section == "fonts" => font.size = a["val"].parse().unwrap(),
            ("name", false) if section == "fonts" => font.name = a["val"].clone(),
            ("fill", false) if section == "fills" => fill = None,
            ("fill", true) if section == "fills" => fills.push(fill.clone()),
            ("fgColor", false) if section == "fills" => fill = a.get("rgb").cloned(),
            ("xf", false) if section == "cellXfs" => xfs.push(Xf {
                num_fmt: fmts.get(&a["numFmtId"]).cloned().unwrap_or_default(),
                font: fonts[a["fontId"].parse::<usize>().unwrap()].clone(),
                fill_rgb: fills[a["fillId"].parse::<usize>().unwrap()].clone(),
                wrap: false,
            }),
            ("alignment", false)
                if section == "cellXfs" && a.get("wrapText").is_some_and(|v| v == "1") =>
            {
                xfs.last_mut().unwrap().wrap = true;
            }
            _ => {}
        }
    }
    let sheet = events(&zip_text(
        path,
        &format!("xl/worksheets/sheet{sheet_no}.xml"),
    ));
    sheet
        .into_iter()
        .filter(|(n, a, close)| n == "c" && !close && a.contains_key("r"))
        .map(|(_, a, _)| {
            let s: usize = a.get("s").map_or(0, |v| v.parse().unwrap());
            (a["r"].clone(), xfs[s].clone())
        })
        .collect()
}

/// Ancho de cada columna (1-based) declarado en `<cols>`.
fn col_widths(path: &Path, sheet_no: usize) -> HashMap<usize, f64> {
    let sheet = events(&zip_text(
        path,
        &format!("xl/worksheets/sheet{sheet_no}.xml"),
    ));
    let mut out = HashMap::new();
    for (n, a, close) in sheet {
        if n == "col" && !close {
            let (min, max): (usize, usize) = (a["min"].parse().unwrap(), a["max"].parse().unwrap());
            let w: f64 = a["width"].parse().unwrap();
            for c in min..=max {
                out.insert(c, w);
            }
        }
    }
    out
}

// ---------- unidades ----------

#[test]
fn width_conversion_is_points_over_5_25() {
    assert!((pt_to_char_width(105.0) - 20.0).abs() < 1e-6);
    assert!((pt_to_char_width(0.0)).abs() < 1e-6);
}

#[test]
fn font_family_drops_style_suffix_and_postscript_markers() {
    assert_eq!(font_family("Carlito-Bold"), "Carlito");
    assert_eq!(font_family("Carlito"), "Carlito");
    assert_eq!(font_family("ArialMT"), "Arial");
    assert_eq!(font_family("Arial-BoldMT"), "Arial");
    assert_eq!(font_family("TimesNewRomanPSMT"), "Times New Roman");
    assert_eq!(
        font_family("TimesNewRomanPS-BoldItalicMT"),
        "Times New Roman"
    );
    assert_eq!(font_family("CourierNewPSMT"), "Courier New");
    assert_eq!(font_family("Calibri,Bold"), "Calibri");
    assert_eq!(font_family(""), "Calibri");
    // Caracteres no imprimibles fuera; tope de 31 caracteres; sin nada imprimible, Calibri.
    assert_eq!(font_family("Ari\u{1}al\u{7f}MT"), "Arial");
    assert_eq!(font_family(&"Abcdefghij".repeat(5)).chars().count(), 31);
    assert_eq!(font_family("\u{1}\u{2}"), "Calibri");
}

// ---------- modelo ----------

#[test]
fn model_items_are_sorted_top_to_bottom_with_tables() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let ms = models(XLS);
    assert_eq!(ms.len(), 3);
    for m in &ms {
        let ys: Vec<f32> = m
            .items
            .iter()
            .map(|it| match it {
                SheetItem::Table(t) => t.bbox.y0,
                SheetItem::TextLine(l) => l.bbox.y0,
            })
            .collect();
        assert!(ys.windows(2).all(|w| w[0] <= w[1]), "{}: {ys:?}", m.name);
    }
    let tables = |m: &SheetModel| {
        m.items
            .iter()
            .filter(|i| matches!(i, SheetItem::Table(_)))
            .count()
    };
    assert_eq!(tables(&ms[0]), 2, "métricas + severidad");
    assert_eq!(tables(&ms[1]), 1);
}

// ---------- libro ----------

#[test]
fn xls_book_has_one_sheet_per_page() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let book = xls_book();
    let wb: Xlsx<_> = open_workbook(&book.path).unwrap();
    assert_eq!(wb.sheet_names(), vec!["Página 1", "Página 2", "Página 3"]);
}

#[test]
fn sheet1_severity_table_has_numeric_counts_and_percentages() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let book = xls_book();
    let cs = cells(&range(&book, "Página 1"));
    find(&cs, "Severidad");
    let (r, c) = find(&cs, "Crítica");
    assert_eq!(at(&cs, r, c + 1), Some(&Data::Float(4.0)));
    match at(&cs, r, c + 2) {
        Some(Data::Float(v)) => assert!((v - 0.222).abs() < 1e-9, "{v}"),
        other => panic!("porcentaje no numérico: {other:?}"),
    }
    let st = styles(&book.path, 1);
    assert_eq!(st[&cell_ref(r, c + 2)].num_fmt, "0.0%");
}

#[test]
fn sheet1_key_metrics_are_numbers() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let book = xls_book();
    let cs = cells(&range(&book, "Página 1"));
    for v in [163.0, 127.0, 36.0, 1247.0, 4.2, 18.0] {
        assert!(
            cs.iter()
                .any(|(_, _, d)| matches!(d, Data::Float(x) if (x - v).abs() < 1e-9)),
            "falta el número {v}"
        );
    }
    assert!(
        !cs.iter()
            .any(|(_, _, d)| matches!(d, Data::String(s) if s == "1247" || s == "4.2")),
        "métricas como texto"
    );
}

#[test]
fn sheet1_title_is_bold_and_large_and_critical_is_red() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let book = xls_book();
    let cs = cells(&range(&book, "Página 1"));
    let st = styles(&book.path, 1);
    let (tr, tc, _) = cs.iter().min_by_key(|(r, c, _)| (*r, *c)).unwrap();
    let title = &st[&cell_ref(*tr, *tc)];
    assert!(title.font.bold && title.font.size > 14.0, "{title:?}");
    assert_eq!(title.font.name, "Carlito");

    let (r, c) = find(&cs, "Crítica");
    let rgb = st[&cell_ref(r, c)].fill_rgb.clone().expect("relleno");
    // ARGB: FFRRGGBB.
    let red = u8::from_str_radix(&rgb[2..4], 16).unwrap();
    let green = u8::from_str_radix(&rgb[4..6], 16).unwrap();
    assert!(red > 150 && green < 80, "relleno {rgb}");
}

#[test]
fn sheet2_findings_table_has_19_rows_and_wrapped_descriptions() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let book = xls_book();
    let cs = cells(&range(&book, "Página 2"));
    let (h, archivo) = find(&cs, "Archivo");
    for r in h + 1..=h + 18 {
        assert!(at(&cs, r, archivo).is_some(), "fila {r} sin archivo");
    }
    assert!(at(&cs, h + 19, archivo).is_none(), "más de 19 filas");
    let (fsb, _) = find(&cs, "FSB-01");
    assert_eq!(fsb, h + 1);
    let st = styles(&book.path, 2);
    let (dr, dc, _) = cs
        .iter()
        .find(|(r, _, d)| *r == fsb && matches!(d, Data::String(s) if s.contains("executeQuery()")))
        .expect("descripción de FSB-01 con executeQuery()");
    assert!(st[&cell_ref(*dr, *dc)].wrap, "sin wrap_text");
}

#[test]
fn sheet2_column_widths_follow_geometry() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let book = xls_book();
    let cs = cells(&range(&book, "Página 2"));
    let (_, archivo) = find(&cs, "Archivo");
    let (_, linea) = find(&cs, "Línea");
    let w = col_widths(&book.path, 2);
    assert!(
        w[&(archivo + 1)] > w[&(linea + 1)],
        "Archivo {:?} vs Línea {:?}",
        w.get(&(archivo + 1)),
        w.get(&(linea + 1))
    );
}

#[test]
fn every_corpus_pdf_gives_a_readable_workbook() {
    sp_examples::skip_unless!(
        Role::Spreadsheet,
        Role::Presentation,
        Role::Thesis,
        Role::Manual,
        Role::Cv1,
        Role::Cv2
    );
    for name in [
        XLS,
        Role::Presentation,
        Role::Thesis,
        Role::Manual,
        Role::Cv1,
        Role::Cv2,
    ] {
        let ms = models(name);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("salida.xlsx");
        let _ = write_xlsx(&ms, &path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut wb: Xlsx<_> = open_workbook(&path).unwrap();
        assert_eq!(wb.sheet_names().len(), ms.len(), "{name}");
        let first = wb.worksheet_range("Página 1").unwrap();
        assert!(first.used_cells().count() > 0, "{name}: hoja 1 vacía");
    }
}

#[test]
fn sheet2_words_broken_by_characters_are_glued_and_hyphens_kept() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let book = xls_book();
    let cs = cells(&range(&book, "Página 2"));
    let has = |t: &str| {
        cs.iter()
            .any(|(_, _, d)| matches!(d, Data::String(s) if s == t))
    };
    let contains = |t: &str| {
        cs.iter()
            .any(|(_, _, d)| matches!(d, Data::String(s) if s.contains(t)))
    };
    for t in [
        "org/owasp/webgoat/lessons/sqlinjection/advanced/SqlInjectionLesson6a.java",
        "org/owasp/webgoat/lessons/cryptography/HashingAssignment.java",
        "org/owasp/webgoat/lessons/deserialization/InsecureDeserializationTask.java",
        "org/owasp/webgoat/lessons/cryptography/EncodingAssignment.java",
        "XSS_REQUEST_PARAMETER_TO_SERVLET_WRITER",
        "INFORMATION_EXPOSURE_ERROR_MESSAGE",
    ] {
        assert!(has(t), "falta «{t}»");
    }
    for t in [
        "aplicar Content-Security-Policy estricta.",
        "disallow-doctype-decl",
        "Construcción dinámica de SQL concatenando parámetros de la request directamente en executeQuery().",
    ] {
        assert!(contains(t), "falta «{t}»");
    }
}

fn span(text: &str, size: f32) -> Span {
    Span {
        text: text.into(),
        bbox: Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 10.0,
            y1: size,
        },
        font: "Carlito".into(),
        size,
        bold: false,
        italic: false,
        color: Rgba(0, 0, 0, 255),
        baseline: size,
    }
}

fn text_cell(col: usize, text: &str, size: f32) -> Cell {
    Cell {
        row: 0,
        col,
        rowspan: 1,
        colspan: 1,
        text: text.into(),
        spans: vec![span(text, size)],
        fill: None,
        align: Align::Left,
        value: CellValue::Text(text.into()),
    }
}

/// Hoja «Hoja» de una fila con las celdas dadas; columnas de `col_w` pt y fila de `row_h` pt.
fn one_row_book(
    texts: &[&str],
    size: f32,
    col_w: f32,
    row_h: f32,
) -> (Book, sp_ooxml::XlsxSummary) {
    let n = texts.len();
    let cells: Vec<Cell> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| text_cell(i, t, size))
        .collect();
    let edges: Vec<f32> = (0..=n).map(|i| i as f32 * col_w).collect();
    let bbox = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: n as f32 * col_w,
        y1: row_h,
    };
    let table = Table::new(TableKind::Ruled, bbox, edges, vec![0.0, row_h], cells);
    let model = SheetModel {
        name: "Hoja".into(),
        items: vec![SheetItem::Table(table)],
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("salida.xlsx");
    let summary = write_xlsx(&[model], &path).unwrap();
    (Book { _dir: dir, path }, summary)
}

/// Todo el XML del libro se lee sin error.
fn assert_well_formed(path: &Path) {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        if !name.ends_with(".xml") && !name.ends_with(".rels") {
            continue;
        }
        let mut s = String::new();
        f.read_to_string(&mut s).unwrap();
        let mut rd = XmlReader::from_str(&s);
        loop {
            match rd.read_event() {
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(e) => panic!("{name}: XML mal formado: {e}"),
            }
        }
    }
}

fn cells_of(book: &Book) -> Vec<(usize, usize, Data)> {
    cells(&range(book, "Hoja"))
}

#[test]
fn formula_like_and_control_text_stays_a_string() {
    let texts = ["=HYPERLINK(\"x\")", "+1", "@a", "a\u{1}b"];
    let (book, summary) = one_row_book(&texts, 11.0, 80.0, 15.0);
    assert_eq!(summary.truncated_cells, 0);
    assert_well_formed(&book.path);
    let sheet = events(&zip_text(&book.path, "xl/worksheets/sheet1.xml"));
    let cs: Vec<_> = sheet
        .iter()
        .filter(|(n, a, close)| n == "c" && !close && a.contains_key("r"))
        .collect();
    assert_eq!(cs.len(), 4);
    for (_, a, _) in &cs {
        assert_eq!(a.get("t").map(String::as_str), Some("s"), "{a:?}");
    }
    assert!(!sheet.iter().any(|(n, _, _)| n == "f"), "ninguna fórmula");
    let values = cells_of(&book);
    for (i, t) in texts.iter().take(3).enumerate() {
        assert_eq!(at(&values, 0, i), Some(&Data::String((*t).to_string())));
    }
}

#[test]
fn excel_limits_are_clamped_and_overlong_text_is_cut() {
    let long = "x".repeat(40_000);
    let (book, summary) = one_row_book(&["ok", &long], 900.0, 5_000.0, 2_000.0);
    assert_eq!(summary.truncated_cells, 1);
    assert_well_formed(&book.path);
    let values = cells_of(&book);
    match at(&values, 0, 1) {
        Some(Data::String(s)) => assert_eq!(s.encode_utf16().count(), 32_767),
        other => panic!("{other:?}"),
    }
    // 255 caracteres; el XML guarda el ancho con el relleno de píxeles (255,71).
    let w = col_widths(&book.path, 1);
    assert!(!w.is_empty() && w.values().all(|w| *w < 256.0), "{w:?}");
    let st = styles(&book.path, 1);
    assert!(
        st.values().all(|x| x.font.size <= 409.0),
        "tamaño de letra sin tope"
    );
    let sheet = events(&zip_text(&book.path, "xl/worksheets/sheet1.xml"));
    let heights: Vec<f64> = sheet
        .iter()
        .filter(|(n, _, close)| n == "row" && !close)
        .filter_map(|(_, a, _)| a.get("ht").map(|h| h.parse().unwrap()))
        .collect();
    assert!(
        !heights.is_empty() && heights.iter().all(|h| *h <= 409.0),
        "{heights:?}"
    );
}
