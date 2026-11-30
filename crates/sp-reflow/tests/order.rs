//! Orden de lectura (XY-cut): casos sintéticos.
#![allow(clippy::unwrap_used)]

use sp_pdf::{Glyph, Rect, Rgba};
use sp_reflow::{Block, ColumnLayout, blocks, lines, reading_order, words};

const PAGE: Rect = Rect {
    x0: 0.0,
    y0: 0.0,
    x1: 595.0,
    y1: 842.0,
};

/// Glifos de `text` desde `x0` (ancho 0,5 × size por glifo; espacio = hueco de 0,3 × size).
fn text_at(text: &str, x0: f32, baseline: f32, size: f32) -> Vec<Glyph> {
    let w = 0.5 * size;
    let mut x = x0;
    let mut out = Vec::new();
    for ch in text.chars() {
        if ch == ' ' {
            x += 0.3 * size;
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
            color: Rgba(0, 0, 0, 255),
            rotation_deg: 0.0,
        });
        x += w;
    }
    out
}

/// Párrafo de `n` líneas con la etiqueta `tag` al principio de cada una, como un único bloque.
fn paragraph(tag: &str, x0: f32, top: f32, n: usize, words_per_line: usize) -> Block {
    let mut glyphs = Vec::new();
    for i in 0..n {
        let mut line = String::from(tag);
        for _ in 1..words_per_line {
            line.push_str(" lorem");
        }
        glyphs.extend(text_at(&line, x0, top + 12.0 + 14.0 * i as f32, 10.0));
    }
    let mut bs = blocks(lines(words(&glyphs)));
    assert_eq!(bs.len(), 1, "el párrafo {tag} debe ser un solo bloque");
    bs.remove(0)
}

fn first_word(b: &Block) -> String {
    b.lines[0].words[0].text.clone()
}

#[test]
fn two_columns_read_left_column_then_right_with_full_width_title_first() {
    // Título a todo el ancho; debajo dos columnas de 3 párrafos cuyos huecos coinciden en
    // altura (el caso que un corte horizontal ingenuo intercalaría).
    let title = paragraph("TITULO", 50.0, 40.0, 1, 17);
    let mut input = vec![title];
    for (col, x0) in [("L", 50.0), ("R", 310.0)] {
        for p in 0..3 {
            let top = 100.0 + 90.0 * p as f32;
            input.push(paragraph(&format!("{col}{p}"), x0, top, 4, 8));
        }
    }
    // Entrada desordenada a propósito.
    input.reverse();
    let (ordered, layout) = reading_order(input, PAGE);
    let tags: Vec<String> = ordered.iter().map(first_word).collect();
    assert_eq!(tags, ["TITULO", "L0", "L1", "L2", "R0", "R1", "R2"]);
    match layout {
        ColumnLayout::Columns(cols) => {
            assert_eq!(cols.len(), 2);
            assert!(cols[0].x1 < cols[1].x0, "columnas de izquierda a derecha");
        }
        ColumnLayout::Single => panic!("se esperaban dos columnas"),
    }
}

#[test]
fn single_column_reads_top_to_bottom() {
    let input = vec![
        paragraph("C", 50.0, 300.0, 3, 10),
        paragraph("A", 50.0, 60.0, 3, 10),
        paragraph("B", 50.0, 180.0, 3, 10),
    ];
    let (ordered, layout) = reading_order(input, PAGE);
    let tags: Vec<String> = ordered.iter().map(first_word).collect();
    assert_eq!(tags, ["A", "B", "C"]);
    assert_eq!(layout, ColumnLayout::Single);
}

#[test]
fn label_value_rows_read_row_by_row_not_as_columns() {
    // Formulario: etiqueta a la izquierda y valor a la derecha, una línea cada uno. No hay
    // ningún bloque de ≥ 3 líneas: no es maquetación en columnas.
    let mut input = Vec::new();
    for r in 0..4 {
        let top = 80.0 + 30.0 * r as f32;
        input.push(paragraph(&format!("K{r}"), 50.0, top, 1, 2));
        input.push(paragraph(&format!("V{r}"), 300.0, top, 1, 3));
    }
    input.reverse();
    let (ordered, layout) = reading_order(input, PAGE);
    let tags: Vec<String> = ordered.iter().map(first_word).collect();
    assert_eq!(tags, ["K0", "V0", "K1", "V1", "K2", "V2", "K3", "V3"]);
    assert_eq!(layout, ColumnLayout::Single);
}

#[test]
fn empty_input_is_single_column() {
    let (ordered, layout) = reading_order(Vec::new(), PAGE);
    assert!(ordered.is_empty());
    assert_eq!(layout, ColumnLayout::Single);
}

/// Un bloque de una línea de `words_per_line` palabras con letra de `size` pt.
fn one_line(tag: &str, x0: f32, top: f32, size: f32, words_per_line: usize) -> Block {
    let mut line = String::from(tag);
    for _ in 1..words_per_line {
        line.push_str(" lorem");
    }
    let mut bs = blocks(lines(words(&text_at(&line, x0, top + size, size))));
    assert_eq!(bs.len(), 1);
    bs.remove(0)
}

#[test]
fn side_by_side_band_with_headings_reads_column_by_column() {
    // Banda baja de dos columnas (como «Aptitudes» / «Idiomas» de un CV): ningún bloque alto,
    // pero cada columna empieza por un título y la banda está entre contenido a todo el ancho.
    let mut input = vec![
        paragraph("TOP", 50.0, 60.0, 3, 17),
        one_line("LH", 50.0, 300.0, 14.0, 3),
        one_line("RH", 310.0, 300.0, 14.0, 3),
    ];
    for (i, top) in [330.0, 350.0, 370.0].into_iter().enumerate() {
        input.push(one_line(&format!("L{i}"), 50.0, top, 10.0, 8));
    }
    for (i, top) in [330.0, 350.0].into_iter().enumerate() {
        input.push(one_line(&format!("R{i}"), 310.0, top, 10.0, 8));
    }
    input.push(paragraph("BOT", 50.0, 420.0, 2, 17));
    input.reverse();
    let (ordered, layout) = reading_order(input, PAGE);
    let tags: Vec<String> = ordered.iter().map(first_word).collect();
    assert_eq!(
        tags,
        ["TOP", "LH", "L0", "L1", "L2", "RH", "R0", "R1", "BOT"]
    );
    match layout {
        ColumnLayout::Columns(cols) => assert_eq!(cols.len(), 2),
        ColumnLayout::Single => panic!("se esperaba la región lado a lado"),
    }
}

#[test]
fn wide_label_value_rows_still_read_row_by_row() {
    // Formulario con etiquetas y valores anchos (≥ 15 % de la página) y alineados fila a fila:
    // no es una región lado a lado aunque cada «columna» tenga ≥ 2 líneas y cimas alineadas.
    let mut input = Vec::new();
    for r in 0..4 {
        let top = 80.0 + 30.0 * r as f32;
        input.push(one_line(&format!("K{r}"), 50.0, top, 10.0, 8));
        input.push(one_line(&format!("V{r}"), 310.0, top, 10.0, 8));
    }
    input.reverse();
    let (ordered, layout) = reading_order(input, PAGE);
    let tags: Vec<String> = ordered.iter().map(first_word).collect();
    assert_eq!(tags, ["K0", "V0", "K1", "V1", "K2", "V2", "K3", "V3"]);
    assert_eq!(layout, ColumnLayout::Single);
}
