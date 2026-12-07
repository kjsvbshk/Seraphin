//! Texto seleccionable: de glifos a líneas de palabras con su caja.
#![allow(clippy::unwrap_used)]

use sp_pdf::{Glyph, Rect, Rgba};
use sp_reflow::{MAX_SELECTABLE_WORDS, SelectableWord, selectable_text};

/// Glifos de `text` desde `x0` (ancho 0,5 × size por glifo; espacio = hueco de 0,3 × size).
fn text_at(text: &str, x0: f32, baseline: f32, size: f32, rotation_deg: f32) -> Vec<Glyph> {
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
            rotation_deg,
        });
        x += w;
    }
    out
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn texts(line: &[SelectableWord]) -> Vec<&str> {
    line.iter().map(|w| w.text.as_str()).collect()
}

#[test]
fn words_keep_text_and_box() {
    let found = selectable_text(&text_at("Hola mundo", 100.0, 200.0, 10.0, 0.0));
    assert_eq!(found.lines.len(), 1);
    assert_eq!(texts(&found.lines[0]), ["Hola", "mundo"]);
    let hola = &found.lines[0][0];
    // 4 glifos de 5 pt desde x = 100; de 0,8 em sobre la base a 0,2 em bajo ella.
    assert!(
        close(hola.x, 100.0) && close(hola.w, 20.0),
        "{} {}",
        hola.x,
        hola.w
    );
    assert!(
        close(hola.y, 192.0) && close(hola.h, 10.0),
        "{} {}",
        hola.y,
        hola.h
    );
    let mundo = &found.lines[0][1];
    assert!(
        close(mundo.x, 123.0) && close(mundo.w, 25.0),
        "{} {}",
        mundo.x,
        mundo.w
    );
    assert!(!found.truncated);
}

#[test]
fn two_lines_top_to_bottom() {
    // La de abajo llega primero en el flujo del PDF.
    let mut glyphs = text_at("Abajo", 100.0, 300.0, 10.0, 0.0);
    glyphs.extend(text_at("Arriba", 100.0, 200.0, 10.0, 0.0));
    let found = selectable_text(&glyphs);
    assert_eq!(found.lines.len(), 2);
    assert_eq!(texts(&found.lines[0]), ["Arriba"]);
    assert_eq!(texts(&found.lines[1]), ["Abajo"]);
}

#[test]
fn unreadable_words_dropped() {
    let found = selectable_text(&text_at("Hola m\u{FFFD}ndo fin", 100.0, 200.0, 10.0, 0.0));
    assert_eq!(texts(&found.lines[0]), ["Hola", "fin"]);
}

#[test]
fn line_of_only_unreadable_words_is_dropped() {
    let found = selectable_text(&text_at("\u{FFFD}\u{FFFD}", 100.0, 200.0, 10.0, 0.0));
    assert!(found.lines.is_empty());
}

#[test]
fn rotated_text_keeps_its_box() {
    let glyphs = text_at("Giro", 100.0, 200.0, 10.0, 90.0);
    let found = selectable_text(&glyphs);
    let all: Vec<&SelectableWord> = found.lines.iter().flatten().collect();
    assert_eq!(
        all.iter().map(|w| w.text.as_str()).collect::<String>(),
        "Giro"
    );
    let (x0, x1) = (
        all.iter().map(|w| w.x).fold(f32::MAX, f32::min),
        all.iter().map(|w| w.x + w.w).fold(f32::MIN, f32::max),
    );
    assert!(close(x0, 100.0) && close(x1, 120.0), "{x0} {x1}");
}

#[test]
fn truncates_at_limit() {
    let mut glyphs = Vec::new();
    let total = MAX_SELECTABLE_WORDS + 5;
    // 50 palabras de una letra por línea.
    for n in 0..total {
        #[allow(clippy::cast_precision_loss)]
        let (col, row) = ((n % 50) as f32, (n / 50) as f32);
        glyphs.extend(text_at(
            "ab",
            10.0 + col * 30.0,
            20.0 + row * 14.0,
            10.0,
            0.0,
        ));
    }
    let found = selectable_text(&glyphs);
    assert!(found.truncated);
    assert_eq!(
        found.lines.iter().map(Vec::len).sum::<usize>(),
        MAX_SELECTABLE_WORDS
    );
}

#[test]
fn empty_page() {
    let found = selectable_text(&[]);
    assert!(found.lines.is_empty());
    assert!(!found.truncated);
}

#[test]
fn debug_never_prints_text() {
    let found = selectable_text(&text_at("Secreto", 100.0, 200.0, 10.0, 0.0));
    assert!(!format!("{:?}", found.lines[0][0]).contains("Secreto"));
    assert!(!format!("{found:?}").contains("Secreto"));
}

/// Dos renglones de dos palabras, como se ven en una página girada: cada caja derecha pasa a
/// la que tendría con el texto leyéndose en `deg` grados (antihorario, `y` hacia abajo).
fn turned(deg: f32) -> (Vec<Glyph>, Vec<Glyph>) {
    let mut upright = text_at("Uno dos", 100.0, 200.0, 10.0, 0.0);
    upright.extend(text_at("Tres cuatro", 100.0, 214.0, 10.0, 0.0));
    let rotated = upright
        .iter()
        .map(|g| {
            let b = g.bbox;
            #[allow(clippy::float_cmp)]
            let bbox = if deg == 270.0 {
                Rect {
                    x0: -b.y1,
                    y0: b.x0,
                    x1: -b.y0,
                    y1: b.x1,
                }
            } else if deg == 90.0 {
                Rect {
                    x0: b.y0,
                    y0: -b.x1,
                    x1: b.y1,
                    y1: -b.x0,
                }
            } else {
                Rect {
                    x0: -b.x1,
                    y0: -b.y1,
                    x1: -b.x0,
                    y1: -b.y0,
                }
            };
            Glyph {
                bbox,
                rotation_deg: deg,
                baseline: bbox.y1,
                ..g.clone()
            }
        })
        .collect();
    (upright, rotated)
}

#[test]
fn turned_pages_keep_words_lines_and_order() {
    for deg in [90.0, 180.0, 270.0] {
        let (_, rotated) = turned(deg);
        let found = selectable_text(&rotated);
        let said: Vec<Vec<&str>> = found.lines.iter().map(|l| texts(l)).collect();
        assert_eq!(
            said,
            [vec!["Uno", "dos"], vec!["Tres", "cuatro"]],
            "giro {deg}"
        );
    }
}

#[test]
fn turned_pages_keep_each_word_over_its_glyphs() {
    for deg in [90.0, 180.0, 270.0] {
        let (_, rotated) = turned(deg);
        let found = selectable_text(&rotated);
        // «Uno»: los tres primeros glifos.
        let x0 = rotated[..3]
            .iter()
            .map(|g| g.bbox.x0)
            .fold(f32::MAX, f32::min);
        let y0 = rotated[..3]
            .iter()
            .map(|g| g.bbox.y0)
            .fold(f32::MAX, f32::min);
        let x1 = rotated[..3]
            .iter()
            .map(|g| g.bbox.x1)
            .fold(f32::MIN, f32::max);
        let y1 = rotated[..3]
            .iter()
            .map(|g| g.bbox.y1)
            .fold(f32::MIN, f32::max);
        let uno = &found.lines[0][0];
        assert!(
            close(uno.x, x0)
                && close(uno.y, y0)
                && close(uno.x + uno.w, x1)
                && close(uno.y + uno.h, y1),
            "giro {deg}: {uno:?} frente a {x0} {y0} {x1} {y1}"
        );
    }
}
