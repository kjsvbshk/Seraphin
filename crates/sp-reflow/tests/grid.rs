//! Rejilla real desde los trazos (spec 2026-12-08 §6.5), con caminos y glifos sintéticos.
#![allow(clippy::unwrap_used)]

use sp_pdf::{Glyph, PathKind, PathObj, Rect, Rgba};
use sp_reflow::{GridResult, Line, grid_tables, lines, words};

const BLACK: Rgba = Rgba(0, 0, 0, 255);
const PAGE: Rect = Rect {
    x0: 0.0,
    y0: 0.0,
    x1: 612.0,
    y1: 792.0,
};

/// Glifos de `text` desde `x0` (ancho 5 pt; espacio = hueco de 3 pt), letra de 10 pt.
fn text_at(text: &str, x0: f32, baseline: f32) -> Vec<Glyph> {
    let mut x = x0;
    let mut out = Vec::new();
    for ch in text.chars() {
        if ch == ' ' {
            x += 3.0;
            continue;
        }
        out.push(Glyph {
            ch,
            bbox: Rect {
                x0: x,
                y0: baseline - 8.0,
                x1: x + 5.0,
                y1: baseline + 2.0,
            },
            baseline,
            font: "Arial".into(),
            size: 10.0,
            bold: false,
            italic: false,
            color: BLACK,
            rotation_deg: 0.0,
        });
        x += 5.0;
    }
    out
}

fn stroke(x0: f32, y0: f32, x1: f32, y1: f32) -> PathObj {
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

fn hline(x0: f32, x1: f32, y: f32) -> PathObj {
    stroke(x0, y - 0.25, x1, y + 0.25)
}

fn vline(x: f32, y0: f32, y1: f32) -> PathObj {
    stroke(x - 0.25, y0, x + 0.25, y1)
}

/// Rejilla completa con líneas en `xs` × `ys`.
fn grid(xs: &[f32], ys: &[f32]) -> Vec<PathObj> {
    let (x0, x1) = (xs[0], xs[xs.len() - 1]);
    let (y0, y1) = (ys[0], ys[ys.len() - 1]);
    let mut p: Vec<PathObj> = ys.iter().map(|&y| hline(x0, x1, y)).collect();
    p.extend(xs.iter().map(|&x| vline(x, y0, y1)));
    p
}

fn run(glyphs: &[Glyph], paths: &[PathObj]) -> (GridResult, Vec<Line>) {
    let ls = lines(words(glyphs));
    (grid_tables(&ls, paths, PAGE), ls)
}

#[test]
fn a_three_by_two_grid_has_six_cells_with_four_borders() {
    let xs = [100.0, 200.0, 300.0];
    let ys = [100.0, 120.0, 140.0, 160.0];
    let mut g = Vec::new();
    for (r, y) in ys[..3].iter().enumerate() {
        for (c, x) in xs[..2].iter().enumerate() {
            g.extend(text_at(&format!("r{r}c{c}"), x + 4.0, y + 14.0));
        }
    }
    let (res, ls) = run(&g, &grid(&xs, &ys));
    assert_eq!(res.tables.len(), 1);
    let t = &res.tables[0];
    assert_eq!((t.rows(), t.cols(), t.cells.len()), (3, 2, 6));
    assert!(t.exact_rows);
    assert_eq!(t.borders.len(), 6);
    for b in &t.borders {
        assert!(b.top.is_some() && b.right.is_some() && b.bottom.is_some() && b.left.is_some());
    }
    assert_eq!(t.cell(2, 1).unwrap().text, "r2c1");
    assert_eq!(ls.len(), 3);
    assert!(res.rest.is_empty(), "{:?}", res.rest);
}

#[test]
fn a_missing_vertical_merges_the_cells_of_that_row() {
    let ys = [100.0, 120.0, 140.0];
    let mut p = vec![
        hline(100.0, 400.0, 100.0),
        hline(100.0, 400.0, 120.0),
        hline(100.0, 400.0, 140.0),
        vline(100.0, 100.0, 140.0),
        vline(400.0, 100.0, 140.0),
        vline(300.0, 100.0, 140.0),
    ];
    // La de x = 200 solo en la segunda fila.
    p.push(vline(200.0, 120.0, 140.0));
    let mut g = text_at("fusion de dos columnas", 104.0, ys[0] + 14.0);
    g.extend(text_at("a", 104.0, ys[1] + 14.0));
    g.extend(text_at("b", 204.0, ys[1] + 14.0));
    let (res, _) = run(&g, &p);
    assert_eq!(res.tables.len(), 1);
    let t = &res.tables[0];
    assert_eq!((t.rows(), t.cols()), (2, 3));
    let merged = t.cell(0, 0).unwrap();
    assert_eq!(
        (merged.colspan, merged.text.as_str()),
        (2, "fusion de dos columnas")
    );
    assert_eq!(t.cell(1, 1).unwrap().text, "b");
    // Bajo la celda combinada hay línea; entre sus dos posiciones, no.
    let i = t
        .cells
        .iter()
        .position(|c| c.row == 0 && c.col == 0)
        .unwrap();
    assert!(t.borders[i].bottom.is_some() && t.borders[i].right.is_some());
}

#[test]
fn a_phrase_across_narrow_columns_without_lines_stays_whole() {
    // Columnas angostas (20 pt) que solo tienen línea en la fila de abajo.
    let xs = [100.0, 120.0, 140.0, 160.0, 400.0];
    let mut p = vec![
        hline(100.0, 400.0, 100.0),
        hline(100.0, 400.0, 120.0),
        hline(100.0, 400.0, 140.0),
        vline(100.0, 100.0, 140.0),
        vline(400.0, 100.0, 140.0),
    ];
    for &x in &xs[1..4] {
        p.push(vline(x, 120.0, 140.0));
    }
    let g = text_at("una frase bastante larga que cruza", 104.0, 114.0);
    let (res, _) = run(&g, &p);
    assert_eq!(res.tables.len(), 1);
    let c = res.tables[0].cell(0, 0).unwrap();
    assert_eq!(c.text, "una frase bastante larga que cruza");
    assert_eq!(c.colspan, 4);
    assert!(
        !res.tables[0]
            .cells
            .iter()
            .any(|c| c.text.chars().count() == 1),
        "ninguna celda de una letra"
    );
}

#[test]
fn an_isolated_writing_line_is_a_rule_outside_tables_and_not_a_grid_line_inside() {
    // Fuera: «Nombre:» y una raya debajo, sin nada que la cierre.
    let mut g = text_at("Nombre:", 100.0, 300.0);
    let mut p = vec![hline(150.0, 300.0, 302.0)];
    // Dentro: un recuadro de una fila con una raya de escritura que no toca sus lados.
    p.extend(grid(&[100.0, 400.0], &[100.0, 140.0]));
    p.push(hline(160.0, 300.0, 130.0));
    g.extend(text_at("Firma:", 104.0, 128.0));
    let (res, _) = run(&g, &p);
    assert_eq!(res.rules.len(), 1, "{:?}", res.rules);
    let r = res.rules[0];
    assert!((r.x0 - 150.0).abs() < 0.5 && (r.x1 - 300.0).abs() < 0.5 && (r.y - 302.0).abs() < 0.5);
    assert_eq!(res.tables.len(), 1);
    assert_eq!(
        res.tables[0].rows(),
        1,
        "la raya interior no parte la celda"
    );
}

#[test]
fn a_box_whose_border_crosses_text_is_not_a_table() {
    let p = grid(&[100.0, 200.0], &[100.0, 140.0]);
    let g = text_at("texto que sale del recuadro por los dos lados", 80.0, 124.0);
    let (res, _) = run(&g, &p);
    assert!(res.tables.is_empty());
    assert_eq!(res.rest.len(), 1);
    // Sus trazos quedan como formas.
    assert!(!res.shapes.is_empty());
}

#[test]
fn rounded_checkboxes_are_shapes() {
    let mut p = grid(&[100.0, 300.0], &[100.0, 140.0]);
    p.push(PathObj {
        kind: PathKind::RoundedRect,
        ..stroke(400.0, 100.0, 415.0, 115.0)
    });
    let g = text_at("Celda", 104.0, 124.0);
    let (res, _) = run(&g, &p);
    assert_eq!(res.tables.len(), 1);
    assert!(res.shapes.iter().any(|s| s.kind == PathKind::RoundedRect));
}

#[test]
fn a_line_shared_with_text_outside_the_box_is_split_at_the_box() {
    let p = grid(&[100.0, 200.0], &[100.0, 140.0]);
    let mut g = text_at("Fecha", 104.0, 124.0);
    g.extend(text_at("Formulario de ingreso", 300.0, 124.0));
    let (res, ls) = run(&g, &p);
    assert_eq!(ls.len(), 1, "una sola línea de texto");
    assert_eq!(res.tables.len(), 1);
    assert_eq!(res.tables[0].cell(0, 0).unwrap().text, "Fecha");
    let rest: Vec<String> = res.rest.iter().map(Line::text).collect();
    assert_eq!(rest, vec!["Formulario de ingreso"]);
}

/// Rectángulo trazado (`re S`): una polilínea cerrada de cuatro lados.
fn stroked_box(x0: f32, y0: f32, x1: f32, y1: f32) -> PathObj {
    PathObj {
        kind: PathKind::Polyline,
        segments: vec![
            (x0, y0, x1, y0),
            (x1, y0, x1, y1),
            (x1, y1, x0, y1),
            (x0, y1, x0, y0),
        ],
        ..stroke(x0, y0, x1, y1)
    }
}

#[test]
fn a_page_frame_box_is_a_shape_not_a_one_cell_table() {
    // Marco de página (`re S`): su texto sigue siendo texto.
    let mut g = text_at("Nota importante", 80.0, 120.0);
    g.extend(text_at("segunda linea", 80.0, 734.0));
    let (r, _) = run(&g, &[stroked_box(30.0, 30.0, 582.0, 760.0)]);
    assert!(r.tables.is_empty());
    assert_eq!(r.rest.len(), 2);
    assert_eq!(r.shapes.len(), 1);
}

#[test]
fn a_grid_with_more_columns_than_word_allows_stays_text() {
    // 70 columnas de 8 pt (Word admite 63): fuera de tabla, con sus trazos como formas.
    let xs: Vec<f32> = (0..71).map(|i| 20.0 + 8.0 * i as f32).collect();
    let mut g = Vec::new();
    for x in &xs[..70] {
        g.extend(text_at("a", x + 1.5, 115.0));
    }
    let paths = grid(&xs, &[100.0, 120.0]);
    let (r, _) = run(&g, &paths);
    assert!(r.tables.is_empty());
    assert!(!r.rest.is_empty());
    assert_eq!(r.shapes.len(), paths.len());
}

#[test]
fn a_thick_filled_band_is_a_shape() {
    // Franja de 20 pt (no es un filete): se dibuja en una página fija.
    let band = PathObj {
        kind: PathKind::FilledRect,
        fill: Some(Rgba(40, 40, 120, 255)),
        stroke: None,
        ..stroke(20.0, 100.0, 590.0, 120.0)
    };
    let (r, _) = run(&text_at("Titulo", 30.0, 115.0), &[band]);
    assert_eq!(r.shapes.len(), 1);
}
