//! Detección de tablas: casos sintéticos + corpus `docs/examples` (páginas desde 0, ruling P8).
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::path::PathBuf;

use sp_pdf::{Glyph, PageContent, PathKind, PathObj, Rect, Rgba, test_service};
use sp_reflow::{Align, CellValue, Line, Table, TableKind, detect_tables, lines, words};

// ---------- utilidades ----------

const BLACK: Rgba = Rgba(0, 0, 0, 255);
const NAVY: Rgba = Rgba(30, 39, 97, 255);
const PAGE: Rect = Rect {
    x0: 0.0,
    y0: 0.0,
    x1: 595.0,
    y1: 842.0,
};

fn num(value: f64, format: &str) -> CellValue {
    CellValue::Number {
        value,
        format: format.into(),
    }
}

/// Glifos de `text` desde `x0`, de ancho `w` cada uno y sin hueco (los espacios son huecos de
/// 0,4 × size).
fn text_at(text: &str, x0: f32, baseline: f32, size: f32) -> Vec<Glyph> {
    let w = 0.5 * size;
    let mut x = x0;
    let mut out = Vec::new();
    for ch in text.chars() {
        if ch == ' ' {
            x += 0.4 * size;
            continue;
        }
        out.push(Glyph {
            ch,
            bbox: Rect {
                x0: x,
                y0: baseline - 0.8 * size,
                x1: x + w,
                y1: baseline + 0.2 * size,
            },
            baseline,
            font: "Carlito".into(),
            size,
            bold: false,
            italic: false,
            color: BLACK,
            rotation_deg: 0.0,
        });
        x += w;
    }
    out
}

fn filled(x0: f32, y0: f32, x1: f32, y1: f32, color: Rgba) -> PathObj {
    PathObj {
        z: 0,
        bbox: Rect { x0, y0, x1, y1 },
        kind: PathKind::FilledRect,
        fill: Some(color),
        stroke: None,
        stroke_width: 0.0,
        segments: Vec::new(),
    }
}

fn rule(x0: f32, y0: f32, x1: f32, y1: f32) -> PathObj {
    PathObj {
        z: 0,
        bbox: Rect { x0, y0, x1, y1 },
        kind: PathKind::Line,
        fill: None,
        stroke: Some(BLACK),
        stroke_width: 0.5,
        segments: Vec::new(),
    }
}

fn detect(glyphs: &[Glyph], paths: &[PathObj]) -> (Vec<Table>, Vec<Line>) {
    let ls = lines(words(glyphs));
    detect_tables(&ls, paths, PAGE)
}

fn text(t: &Table, r: usize, c: usize) -> String {
    t.cell(r, c).map(|c| c.text.clone()).unwrap_or_default()
}

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

const XLS: Role = Role::Spreadsheet;

fn page(name: Role, index: usize) -> PageContent {
    let svc = test_service();
    let doc = svc.open(&example(name), None).unwrap();
    doc.extract_page(index).unwrap()
}

/// Tablas de la página, de arriba abajo, y las líneas que quedan fuera.
fn xls_tables(index: usize) -> (Vec<Table>, Vec<Line>) {
    let pc = page(XLS, index);
    let rect = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: pc.width,
        y1: pc.height,
    };
    let ls = lines(words(&pc.glyphs));
    let (mut tables, rest) = detect_tables(&ls, &pc.paths, rect);
    tables.sort_by(|a, b| a.bbox.y0.total_cmp(&b.bbox.y0));
    (tables, rest)
}

// ---------- sintéticos ----------

/// Tabla reglada 3 × 2 con cabecera rellena y una celda cuyo texto ocupa dos líneas.
fn ruled_glyphs() -> (Vec<Glyph>, Vec<PathObj>) {
    let mut g = Vec::new();
    // Cabecera (fila 0: y 100–115).
    g.extend(text_at("Nombre", 52.0, 111.0, 10.0));
    g.extend(text_at("Valor", 152.0, 111.0, 10.0));
    // Fila 1 (y 115–145): descripción en dos líneas; valor en la línea central.
    g.extend(text_at("texto largo", 52.0, 125.0, 10.0));
    g.extend(text_at("12", 152.0, 131.0, 10.0));
    g.extend(text_at("que sigue", 52.0, 137.0, 10.0));
    // Fila 2 (y 145–160).
    g.extend(text_at("otro", 52.0, 156.0, 10.0));
    g.extend(text_at("7.5", 152.0, 156.0, 10.0));
    let paths = vec![
        filled(50.0, 100.0, 150.0, 115.0, NAVY),
        filled(150.0, 100.0, 250.0, 115.0, NAVY),
        rule(50.0, 145.0, 250.0, 145.0),
        rule(50.0, 160.0, 250.0, 160.0),
        rule(50.0, 115.0, 250.0, 115.0),
        rule(50.0, 100.0, 50.0, 160.0),
        rule(150.0, 100.0, 150.0, 160.0),
        rule(250.0, 100.0, 250.0, 160.0),
    ];
    (g, paths)
}

#[test]
fn ruled_table_joins_multiline_cell_text_with_newline() {
    let (g, paths) = ruled_glyphs();
    let (tables, rest) = detect(&g, &paths);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (3, 2));
    assert_eq!(text(t, 0, 0), "Nombre");
    assert_eq!(text(t, 1, 0), "texto largo\nque sigue");
    assert_eq!(t.cell(1, 1).unwrap().value, num(12.0, "0"));
    assert_eq!(t.cell(2, 1).unwrap().value, num(7.5, "0.0"));
    assert_eq!(t.cell(0, 0).unwrap().fill, Some(NAVY));
    assert_eq!(t.cell(1, 0).unwrap().fill, None);
    assert!(rest.is_empty(), "todo el texto está en la tabla: {rest:?}");
}

#[test]
fn glyph_goes_to_the_column_under_its_centre_splitting_overflowing_words() {
    // «Archivo.java88»: el nombre desborda hasta la arista x = 150 sin hueco con el número.
    let mut g = Vec::new();
    g.extend(text_at("Archivo", 52.0, 111.0, 10.0));
    g.extend(text_at("Linea", 152.0, 111.0, 10.0));
    // 20 glifos de 5 pt desde 50 → «…java» acaba en 150; «88» empieza en 150.
    g.extend(text_at("ruta/larga/Base.java88", 50.0, 126.0, 10.0));
    let paths = vec![
        filled(30.0, 100.0, 150.0, 115.0, NAVY),
        filled(150.0, 100.0, 250.0, 115.0, NAVY),
        // Celda rellena de la fila 1 (como la columna Severidad del corpus).
        filled(150.0, 115.0, 250.0, 130.0, Rgba(220, 38, 38, 255)),
    ];
    let ls = lines(words(&g));
    assert!(
        ls[1]
            .words
            .iter()
            .any(|w| w.text == "ruta/larga/Base.java88"),
        "precondición: la palabra cruza la arista"
    );
    let (tables, _) = detect_tables(&ls, &paths, PAGE);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!(text(t, 1, 0), "ruta/larga/Base.java");
    assert_eq!(t.cell(1, 1).unwrap().value, num(88.0, "0"));
    let spans: String = t
        .cell(1, 1)
        .unwrap()
        .spans
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    assert_eq!(spans, "88");
}

#[test]
fn filled_rect_spanning_two_columns_is_a_merged_cell() {
    let mut g = Vec::new();
    g.extend(text_at("Titulo comun", 120.5, 111.0, 10.0));
    g.extend(text_at("A", 52.0, 126.0, 10.0));
    g.extend(text_at("B", 152.0, 126.0, 10.0));
    g.extend(text_at("1", 52.0, 141.0, 10.0));
    g.extend(text_at("2", 152.0, 141.0, 10.0));
    let paths = vec![
        filled(50.0, 100.0, 250.0, 115.0, NAVY),
        filled(50.0, 115.0, 150.0, 130.0, Rgba(200, 200, 200, 255)),
        filled(150.0, 115.0, 250.0, 130.0, Rgba(200, 200, 200, 255)),
    ];
    let (tables, _) = detect(&g, &paths);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (3, 2));
    let head = t.cell(0, 0).unwrap();
    assert_eq!((head.colspan, head.rowspan), (2, 1));
    assert_eq!(head.text, "Titulo comun");
    assert_eq!(head.align, Align::Center);
    // La posición cubierta devuelve la misma celda combinada.
    assert_eq!(t.cell(0, 1).unwrap().text, "Titulo comun");
    assert_eq!(text(t, 2, 1), "2");
}

#[test]
fn grid_of_stroked_lines_is_a_ruled_table() {
    let mut g = Vec::new();
    for (r, y) in [111.0, 126.0, 141.0].into_iter().enumerate() {
        g.extend(text_at(&format!("f{r}"), 52.0, y, 10.0));
        g.extend(text_at(&format!("{}", r * 10), 152.0, y, 10.0));
        g.extend(text_at("x", 252.0, y, 10.0));
    }
    let mut paths = Vec::new();
    for y in [100.0, 115.0, 130.0, 145.0] {
        paths.push(rule(50.0, y - 0.25, 300.0, y + 0.25));
    }
    for x in [50.0, 150.0, 250.0, 300.0] {
        paths.push(rule(x - 0.25, 100.0, x + 0.25, 145.0));
    }
    let (tables, rest) = detect(&g, &paths);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (3, 3));
    assert_eq!(t.cell(2, 1).unwrap().value, num(20.0, "0"));
    assert!(rest.is_empty());
}

#[test]
fn aligned_label_value_rows_without_borders_are_a_table() {
    let mut g = Vec::new();
    g.extend(text_at("Resumen", 50.0, 80.0, 12.0));
    for (i, (label, value)) in [("Uno dos", "10"), ("Tres", "200"), ("Cuatro cinco", "3.5")]
        .into_iter()
        .enumerate()
    {
        let y = 100.0 + 14.0 * i as f32;
        g.extend(text_at(label, 50.0, y, 10.0));
        // Cifras alineadas a la derecha en x = 300.
        g.extend(text_at(
            value,
            300.0 - 5.0 * value.chars().count() as f32,
            y,
            10.0,
        ));
    }
    let (tables, rest) = detect(&g, &[]);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (3, 2));
    assert_eq!(text(t, 1, 0), "Tres");
    assert_eq!(t.cell(2, 1).unwrap().value, num(3.5, "0.0"));
    assert_eq!(t.cell(0, 1).unwrap().align, Align::Right);
    assert_eq!(rest.iter().map(Line::text).collect::<Vec<_>>(), ["Resumen"]);
}

#[test]
fn aligned_table_joins_continuation_line_into_the_previous_row() {
    let mut g = Vec::new();
    let rows = [
        ("A", "uno", 100.0),
        ("B", "dos", 114.0),
        ("C", "tres", 135.0),
    ];
    for (k, v, y) in rows {
        g.extend(text_at(k, 50.0, y, 10.0));
        g.extend(text_at(v, 150.0, y, 10.0));
    }
    // Segunda línea de la celda (1,1): no empieza en la primera columna.
    g.extend(text_at("y medio", 150.0, 124.0, 10.0));
    let (tables, _) = detect(&g, &[]);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (3, 2));
    assert_eq!(text(t, 1, 1), "dos\ny medio");
    assert_eq!(text(t, 2, 0), "C");
}

#[test]
fn two_column_prose_is_not_a_table() {
    let mut g = Vec::new();
    for i in 0..6 {
        let y = 100.0 + 12.0 * i as f32;
        g.extend(text_at(
            "palabras de la columna izquierda aqui",
            50.0,
            y,
            10.0,
        ));
        g.extend(text_at("y otras palabras de la derecha", 300.0, y, 10.0));
    }
    let (tables, rest) = detect(&g, &[]);
    assert!(tables.is_empty(), "{} tablas", tables.len());
    assert_eq!(rest.len(), 6);
}

#[test]
fn lone_filled_rect_with_text_is_not_a_table() {
    let mut g = Vec::new();
    g.extend(text_at("Banda de titulo", 60.0, 111.0, 10.0));
    let paths = vec![filled(50.0, 100.0, 400.0, 115.0, NAVY)];
    let (tables, rest) = detect(&g, &paths);
    assert!(tables.is_empty());
    assert_eq!(rest.len(), 1);
}

// ---------- corpus _xls ----------

#[test]
fn xls_page0_severity_table_is_7_by_3_with_fills() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (tables, _) = xls_tables(0);
    assert_eq!(tables.len(), 2, "métricas + severidad");
    let t = &tables[1];
    assert_eq!((t.rows(), t.cols()), (7, 3));
    assert_eq!(t.kind, TableKind::Ruled);
    assert_eq!(text(t, 0, 0), "Severidad");
    let crit = t.cell(1, 0).unwrap();
    assert_eq!(crit.text, "Crítica");
    let fill = crit.fill.unwrap();
    assert!(fill.0 > 150 && fill.1 < 80, "relleno rojo: {fill:?}");
    assert_eq!(t.cell(1, 1).unwrap().value, num(4.0, "0"));
    assert_eq!(t.cell(1, 2).unwrap().value, num(0.222, "0.0%"));
    assert_eq!(text(t, 6, 0), "Total");
}

#[test]
fn xls_page0_key_metrics_is_a_6_by_2_table_by_alignment() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (tables, _) = xls_tables(0);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (6, 2));
    assert_eq!(t.kind, TableKind::Aligned);
    assert_eq!(text(t, 0, 0), "Hallazgos brutos detectados");
    assert_eq!(t.cell(0, 1).unwrap().value, num(163.0, "0"));
    assert_eq!(t.cell(3, 1).unwrap().value, num(1247.0, "0"));
    assert_eq!(t.cell(4, 1).unwrap().value, num(4.2, "0.0"));
}

#[test]
fn xls_page0_title_and_tool_lines_stay_outside_tables() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (_, rest) = xls_tables(0);
    let texts: Vec<String> = rest.iter().map(Line::text).collect();
    assert!(
        texts
            .iter()
            .any(|t| t == "Anexo de Hallazgos — Análisis SAST"),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.starts_with("Herramienta:")),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t == "Métricas clave"), "{texts:?}");
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Hallazgos por severidad")),
        "{texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("Crítica") || t.contains("163"))
    );
}

#[test]
fn xls_page1_findings_table_is_19_by_12() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (tables, rest) = xls_tables(1);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (19, 12));
    assert_eq!(t.kind, TableKind::Ruled);
    let header: Vec<String> = (0..12).map(|c| text(t, 0, c)).collect();
    assert_eq!(
        header,
        [
            "ID",
            "Vulnerabilidad",
            "CWE",
            "OWASP Top 10",
            "Severidad",
            "Confianza",
            "CVSS v3.1",
            "Archivo",
            "Línea",
            "Categoría Find Security Bugs",
            "Descripción",
            "Mitigación recomendada",
        ]
    );
    assert_eq!(text(t, 1, 0), "FSB-01");
    assert_eq!(t.cell(1, 6).unwrap().value, num(9.8, "0.0"));
    assert!(
        rest.is_empty(),
        "{:?}",
        rest.iter().map(Line::text).collect::<Vec<_>>()
    );
}

#[test]
fn xls_page1_multiline_description_is_one_cell() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    // Review Focus 1: la descripción de FSB-01 ocupa 2 líneas en el PDF.
    let (tables, _) = xls_tables(1);
    let t = &tables[0];
    let desc = text(t, 1, 10);
    assert!(desc.contains("Construcción dinámica de SQL"), "{desc:?}");
    assert!(desc.contains("executeQuery()"), "{desc:?}");
    assert_eq!(desc.lines().count(), 2, "{desc:?}");
    // La mitigación (3 líneas) también es una sola celda, y la fila siguiente es FSB-02.
    let mitig = text(t, 1, 11);
    assert!(mitig.starts_with("Usar PreparedStatement"), "{mitig:?}");
    assert!(mitig.ends_with("mínimos."), "{mitig:?}");
    assert_eq!(text(t, 2, 0), "FSB-02");
    // Archivo partido en dos líneas: una celda.
    assert_eq!(
        text(t, 1, 7),
        "org/owasp/webgoat/lessons/sqlinjection/advanced/SqlInjectionLe\nsson6a.java"
    );
}

#[test]
fn xls_page1_fsb05_line_number_is_its_own_cell() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    // Ruling P10: «ProfileUploadBase.java» desborda sobre la columna Línea.
    let (tables, _) = xls_tables(1);
    let t = &tables[0];
    assert_eq!(text(t, 5, 0), "FSB-05");
    assert_eq!(t.cell(5, 8).unwrap().value, num(88.0, "0"));
    assert!(text(t, 5, 7).ends_with("ProfileUploadBase.java"));
    assert_eq!(t.cell(6, 8).unwrap().value, num(55.0, "0"));
}

#[test]
fn xls_page1_severity_column_carries_row_fill() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (tables, _) = xls_tables(1);
    let t = &tables[0];
    assert_eq!(t.cell(0, 4).unwrap().fill, Some(NAVY));
    assert_eq!(t.cell(1, 4).unwrap().fill, Some(Rgba(185, 28, 28, 255)));
    assert_eq!(t.cell(1, 5).unwrap().fill, None);
}

#[test]
fn xls_page2_owasp_table_is_11_by_3() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let (tables, rest) = xls_tables(2);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (11, 3));
    assert_eq!(t.kind, TableKind::Ruled);
    assert_eq!(text(t, 2, 0), "A02:2021 Crypto Failures");
    assert_eq!(t.cell(2, 1).unwrap().value, num(5.0, "0"));
    assert_eq!(text(t, 10, 0), "Total");
    assert_eq!(
        rest.iter().map(Line::text).collect::<Vec<_>>(),
        ["Distribución por categoría OWASP"]
    );
}

// ---------- otros documentos del corpus (falsos positivos y tablas de Word) ----------

fn tables_of(name: Role, index: usize) -> Vec<Table> {
    let pc = page(name, index);
    let rect = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: pc.width,
        y1: pc.height,
    };
    detect_tables(&lines(words(&pc.glyphs)), &pc.paths, rect).0
}

#[test]
fn tesis_word_table_ignores_padding_rects_and_split_borders() {
    sp_examples::skip_unless!(Role::Thesis);
    // idx 57: tabla de Word con rellenos repintados (área de texto, márgenes) y bordes partidos
    // en tramos; cada fila real es una sola fila aunque su texto ocupe dos líneas.
    let tables = tables_of(Role::Thesis, 57);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (5, 3));
    assert_eq!(text(t, 0, 0), "Schema");
    assert_eq!(text(t, 0, 2), "Contenido principal");
    assert_eq!(text(t, 1, 0), "espn");
    assert_eq!(
        text(t, 1, 2),
        "Partidos, estadísticas de equipos y jugadores, standings,\nlesiones, cuotas de mercado"
    );
    assert_eq!(t.cell(0, 0).unwrap().fill, Some(Rgba(26, 26, 26, 255)));
}

#[test]
fn tesis_ruled_table_beats_baseline_rows_of_the_alignment_strategy() {
    sp_examples::skip_unless!(Role::Thesis);
    // idx 70: «Autenticación (token, user,⏎role)» es una celda; por alineación «role)» abriría
    // una fila nueva (empieza en la primera columna).
    let tables = tables_of(Role::Thesis, 70);
    let t = tables.iter().find(|t| text(t, 0, 0) == "Estado").unwrap();
    assert_eq!((t.rows(), t.cols()), (3, 4));
    assert_eq!(text(t, 1, 0), "Autenticación (token, user,\nrole)");
}

#[test]
fn ppt_title_band_is_not_a_table() {
    sp_examples::skip_unless!(Role::Presentation);
    // idx 3: banda de rellenos con el título «CONTEXTO» en una sola celda.
    assert!(tables_of(Role::Presentation, 3).is_empty());
}

#[test]
fn cv_bullet_columns_are_not_a_table() {
    sp_examples::skip_unless!(Role::Cv1);
    // Dos columnas de viñetas «•» + texto: listas, no una tabla.
    assert!(tables_of(Role::Cv1, 0).is_empty());
}

// ---------- ronda de correcciones 1 ----------

#[test]
fn monospace_listings_are_not_tables() {
    sp_examples::skip_unless!(Role::Thesis, Role::Manual);
    // Listados de rutas en un bloque de código (CourierNewPSMT): «/home → HomePage».
    for (name, idx) in [(Role::Thesis, 71), (Role::Manual, 23)] {
        let tables = tables_of(name, idx);
        assert!(
            !tables
                .iter()
                .any(|t| t.cells.iter().any(|c| c.text.contains("HomePage"))),
            "{name} idx {idx}: el listado salió como tabla"
        );
    }
}

#[test]
fn tesis_borderless_notation_table_is_not_fragmented() {
    sp_examples::skip_unless!(Role::Thesis);
    // idx 10–11: «Lista de Símbolos» sin bordes, con celdas de varias líneas centradas en
    // vertical. Antes salían trozos de 3 filas; ahora se cosen y, como la corrida cosida no
    // pasa el filtro de prosa, la página queda como texto: ninguna tabla de ≤ 3 filas.
    for idx in [10, 11] {
        let tables = tables_of(Role::Thesis, idx);
        let shapes: Vec<(usize, usize)> = tables.iter().map(|t| (t.rows(), t.cols())).collect();
        assert!(tables.iter().all(|t| t.rows() > 3), "idx {idx}: {shapes:?}");
    }
}

#[test]
fn huge_rule_grid_is_bounded_and_rejected() {
    // 301 filetes verticales + 301 horizontales (90 000 celdas) y 3 etiquetas.
    let mut paths = Vec::new();
    for i in 0..=300 {
        let v = 50.0 + i as f32 * 2.0;
        paths.push(rule(v - 0.1, 50.0, v + 0.1, 650.0));
        paths.push(rule(50.0, v - 0.1, 650.0, v + 0.1));
    }
    let mut g = Vec::new();
    for (i, t) in ["uno", "dos", "tres"].into_iter().enumerate() {
        g.extend(text_at(t, 60.0 + 100.0 * i as f32, 100.0, 1.0));
    }
    let start = std::time::Instant::now();
    let (tables, _) = detect(&g, &paths);
    let took = start.elapsed();
    assert!(tables.is_empty());
    assert!(took.as_secs_f32() < 1.0, "{took:?}");
}

#[test]
fn empty_page_has_no_tables() {
    let (tables, rest) = detect_tables(&[], &[], PAGE);
    assert!(tables.is_empty() && rest.is_empty());
}

#[test]
fn extension_stops_at_paragraph_and_centred_heading() {
    let mut g = Vec::new();
    g.extend(text_at("Clave", 52.0, 111.0, 10.0));
    g.extend(text_at("Valor", 152.0, 111.0, 10.0));
    g.extend(text_at("a", 52.0, 126.0, 10.0));
    g.extend(text_at("1", 152.0, 126.0, 10.0));
    // Título centrado (sin texto en la primera columna) y párrafo que cruza la arista.
    g.extend(text_at("Seccion siguiente", 120.0, 141.0, 10.0));
    g.extend(text_at(
        "un parrafo largo que cruza la arista",
        52.0,
        156.0,
        10.0,
    ));
    let paths = vec![
        filled(50.0, 100.0, 150.0, 115.0, NAVY),
        filled(150.0, 100.0, 250.0, 115.0, NAVY),
    ];
    let (tables, rest) = detect(&g, &paths);
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].rows(), tables[0].cols()), (2, 2));
    assert_eq!(
        rest.iter().map(Line::text).collect::<Vec<_>>(),
        ["Seccion siguiente", "un parrafo largo que cruza la arista"]
    );
}

#[test]
fn white_cell_fills_define_rows() {
    // Cuerpo de celdas con relleno blanco (Word): la fila la da el relleno, así que las dos
    // líneas de la celda (1,0) son una celda aunque la segunda empiece en la primera columna.
    let mut g = Vec::new();
    g.extend(text_at("Nombre", 52.0, 111.0, 10.0));
    g.extend(text_at("Valor", 152.0, 111.0, 10.0));
    g.extend(text_at("linea uno", 52.0, 126.0, 10.0));
    g.extend(text_at("linea dos", 52.0, 138.0, 10.0));
    g.extend(text_at("5", 152.0, 132.0, 10.0));
    let white = Rgba(255, 255, 255, 255);
    let paths = vec![
        filled(50.0, 100.0, 150.0, 115.0, NAVY),
        filled(150.0, 100.0, 250.0, 115.0, NAVY),
        filled(50.0, 115.0, 150.0, 145.0, white),
        filled(150.0, 115.0, 250.0, 145.0, white),
    ];
    let (tables, _) = detect(&g, &paths);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!((t.rows(), t.cols()), (2, 2));
    assert_eq!(text(t, 1, 0), "linea uno\nlinea dos");
}

#[test]
fn same_colour_cells_over_a_band_keep_their_column_edges() {
    // Banda azul y, encima, dos celdas del mismo azul a toda su altura: dan la arista x = 150.
    let mut g = Vec::new();
    g.extend(text_at("A", 52.0, 111.0, 10.0));
    g.extend(text_at("B", 152.0, 111.0, 10.0));
    g.extend(text_at("x", 52.0, 126.0, 10.0));
    g.extend(text_at("1", 152.0, 126.0, 10.0));
    g.extend(text_at("y", 52.0, 141.0, 10.0));
    g.extend(text_at("2", 152.0, 141.0, 10.0));
    let paths = vec![
        filled(50.0, 100.0, 250.0, 115.0, NAVY),
        filled(50.0, 100.0, 150.0, 115.0, NAVY),
        filled(150.0, 100.0, 250.0, 115.0, NAVY),
    ];
    let (tables, _) = detect(&g, &paths);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!(t.kind, TableKind::Ruled);
    assert_eq!((t.rows(), t.cols()), (3, 2));
    assert_eq!(text(t, 0, 0), "A");
    assert_eq!(text(t, 0, 1), "B");
    assert_eq!(t.cell(2, 1).unwrap().value, num(2.0, "0"));
}

#[test]
fn band_over_separate_header_texts_is_not_a_merged_cell() {
    // Banda a dos columnas sin subdivisión, pero las cabeceras están separadas por un hueco de
    // columna justo en la arista interior: dos celdas, no una combinada.
    let mut g = Vec::new();
    g.extend(text_at("Uno", 52.0, 111.0, 10.0));
    g.extend(text_at("Dos", 152.0, 111.0, 10.0));
    g.extend(text_at("a", 52.0, 126.0, 10.0));
    g.extend(text_at("b", 152.0, 126.0, 10.0));
    let gray = Rgba(200, 200, 200, 255);
    let paths = vec![
        filled(50.0, 100.0, 250.0, 115.0, NAVY),
        filled(50.0, 115.0, 150.0, 130.0, gray),
        filled(150.0, 115.0, 250.0, 130.0, gray),
    ];
    let (tables, _) = detect(&g, &paths);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!(t.cell(0, 0).unwrap().colspan, 1);
    assert_eq!(text(t, 0, 0), "Uno");
    assert_eq!(text(t, 0, 1), "Dos");
}

// ---------- minors tras la aprobación ----------

/// Glifos de `text` en letra `font`.
fn text_in_font(text: &str, x0: f32, baseline: f32, size: f32, font: &str) -> Vec<Glyph> {
    let mut g = text_at(text, x0, baseline, size);
    for x in &mut g {
        x.font = font.into();
    }
    g
}

#[test]
fn dense_large_ruled_table_is_kept() {
    // 60 × 40 = 2 400 celdas (> tope de 2 000) pero con texto en casi todas: es una tabla.
    let (cols, rows, w, h) = (60usize, 40usize, 9.0f32, 12.0f32);
    let (x0, y0) = (20.0f32, 60.0f32);
    let mut paths = Vec::new();
    for c in 0..=cols {
        let x = x0 + c as f32 * w;
        paths.push(rule(x - 0.1, y0, x + 0.1, y0 + rows as f32 * h));
    }
    for r in 0..=rows {
        let y = y0 + r as f32 * h;
        paths.push(rule(x0, y - 0.1, x0 + cols as f32 * w, y + 0.1));
    }
    let mut g = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            if (r + c) % 10 != 0 {
                let bl = y0 + r as f32 * h + 8.0;
                g.extend(text_at("7", x0 + c as f32 * w + 2.0, bl, 4.0));
            }
        }
    }
    let (tables, _) = detect(&g, &paths);
    assert_eq!(tables.len(), 1);
    let t = &tables[0];
    assert_eq!(t.kind, TableKind::Ruled);
    assert_eq!((t.rows(), t.cols()), (rows, cols));
    assert_eq!(t.cell(0, 1).unwrap().value, num(7.0, "0"));
}

#[test]
fn too_many_rules_skip_the_ruled_strategy() {
    // Rejilla 3 × 3 válida + 5 001 filetes cortos en una franja estrecha: por encima del tope de
    // 5 000 trazos se omite la estrategia reglada (la tabla, si sale, es por alineación).
    let mut g = Vec::new();
    for (r, y) in [111.0, 126.0, 141.0].into_iter().enumerate() {
        g.extend(text_at(&format!("f{r}"), 52.0, y, 10.0));
        g.extend(text_at(&format!("{}", r * 10), 152.0, y, 10.0));
        g.extend(text_at("x", 252.0, y, 10.0));
    }
    let mut paths = Vec::new();
    for y in [100.0, 115.0, 130.0, 145.0] {
        paths.push(rule(50.0, y - 0.25, 300.0, y + 0.25));
    }
    for x in [50.0, 150.0, 250.0, 300.0] {
        paths.push(rule(x - 0.25, 100.0, x + 0.25, 145.0));
    }
    for i in 0..5_001 {
        let x = 20.0 + (i % 500) as f32 * 1.1;
        let y = 700.0 + (i / 500) as f32 * 3.0;
        paths.push(rule(x, y, x + 0.5, y));
    }
    let start = std::time::Instant::now();
    let (tables, _) = detect(&g, &paths);
    assert!(start.elapsed().as_secs_f32() < 1.0);
    assert!(
        tables.iter().all(|t| t.kind == TableKind::Aligned),
        "{tables:?}"
    );
    // Sin el ruido, la misma rejilla sí es reglada.
    let (tables, _) = detect(&g, &paths[..8]);
    assert_eq!(tables[0].kind, TableKind::Ruled);
}

#[test]
fn monospace_detection_uses_family_tokens() {
    // «…Mono» / «…SansMono-Bold» son monoespaciadas; «Monotype Corsiva» no.
    let rows = |font: &str| {
        let mut g = Vec::new();
        for (i, (k, v)) in [
            ("/home", "Inicio"),
            ("/bets", "Apuestas"),
            ("/user", "Perfil"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 100.0 + 14.0 * i as f32;
            g.extend(text_in_font(k, 50.0, y, 10.0, font));
            g.extend(text_in_font(v, 150.0, y, 10.0, font));
        }
        g
    };
    for font in ["RobotoMono", "DejaVuSansMono-Bold", "CourierNewPSMT"] {
        assert!(detect(&rows(font), &[]).0.is_empty(), "{font}");
    }
    for font in ["MonotypeCorsiva", "Carlito"] {
        assert_eq!(detect(&rows(font), &[]).0.len(), 1, "{font}");
    }
}

#[test]
fn a_rejected_monospace_run_is_skipped_whole() {
    // 4 filas en Courier y 2 en Carlito: la corrida es un listado. Antes se reintentaba desde
    // cada línea y la cola (1 de código + 2 normales) salía como tabla.
    let mut g = Vec::new();
    for i in 0..6 {
        let font = if i < 4 { "CourierNewPSMT" } else { "Carlito" };
        let y = 100.0 + 14.0 * i as f32;
        g.extend(text_in_font("/home", 50.0, y, 10.0, font));
        g.extend(text_in_font("Inicio", 150.0, y, 10.0, font));
    }
    let (tables, rest) = detect(&g, &[]);
    assert!(tables.is_empty(), "{}", tables[0].rows());
    assert_eq!(rest.len(), 6);
}
