//! Párrafos editables: de glifos a bloques con su texto, su caja y su letra.
#![allow(clippy::unwrap_used)]

use sp_pdf::{Glyph, Rect, Rgba};
use sp_reflow::editable_text;

/// Glifos de `text` desde `x0` (ancho 0,5 × size por glifo; espacio = hueco de 0,3 × size).
fn text_at(text: &str, x0: f32, baseline: f32, size: f32, font: &str, bold: bool) -> Vec<Glyph> {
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
            font: font.into(),
            size,
            bold,
            italic: false,
            color: Rgba(0x72, 0x2f, 0x38, 255),
            rotation_deg: 0.0,
        });
        x += w;
    }
    out
}

#[test]
fn a_paragraph_comes_with_its_text_box_and_letter() {
    let mut glyphs = text_at(
        "Entre las partes se acuerda",
        50.0,
        100.0,
        10.0,
        "TimesNewRomanPSMT",
        false,
    );
    glyphs.extend(text_at(
        "que durara treinta dias.",
        50.0,
        113.0,
        10.0,
        "TimesNewRomanPSMT",
        false,
    ));
    // Lejos: otro párrafo, en negrita y de otro cuerpo.
    glyphs.extend(text_at("TITULO", 50.0, 40.0, 18.0, "Arial-BoldMT", true));

    let found = editable_text(&glyphs);

    assert!(!found.rotated && !found.truncated);
    assert_eq!(found.blocks.len(), 2);
    let title = &found.blocks[0];
    assert_eq!(title.text, "TITULO");
    assert_eq!((title.family, title.bold, title.size), ("sans", true, 18.0));
    let body = &found.blocks[1];
    assert_eq!(
        body.text,
        "Entre las partes se acuerda que durara treinta dias."
    );
    assert_eq!((body.family, body.bold, body.size), ("serif", false, 10.0));
    assert_eq!(body.color, "#722f38");
    assert_eq!(body.align, "left");
    // La caja: de 0,8 em sobre la primera línea base a 0,2 em bajo la última.
    assert!(
        (body.x - 50.0).abs() < 0.01 && (body.y - 92.0).abs() < 0.01,
        "{} {}",
        body.x,
        body.y
    );
    assert!((body.h - 23.0).abs() < 0.01, "{}", body.h);
    assert!(
        (body.line_height - 13.0).abs() < 0.01,
        "{}",
        body.line_height
    );
    assert!((body.baseline - 8.0).abs() < 0.01, "{}", body.baseline);
    // Una sola línea: el paso es el de siempre.
    assert!(
        (title.line_height - 21.6).abs() < 0.01,
        "{}",
        title.line_height
    );
}

#[test]
fn what_cannot_be_read_or_is_turned_is_not_offered() {
    let mut glyphs = text_at("legible", 50.0, 100.0, 10.0, "Courier", false);
    let mut broken = text_at("roto", 50.0, 300.0, 10.0, "Courier", false);
    broken[1].ch = '\u{FFFD}';
    glyphs.extend(broken);
    let found = editable_text(&glyphs);
    assert_eq!(found.blocks.len(), 1);
    assert_eq!(
        (found.blocks[0].text.as_str(), found.blocks[0].family),
        ("legible", "mono")
    );

    // Página girada: no se ofrece nada, y se dice.
    let turned: Vec<Glyph> = text_at("girado", 50.0, 100.0, 10.0, "Courier", false)
        .into_iter()
        .map(|g| Glyph {
            rotation_deg: 90.0,
            ..g
        })
        .collect();
    let found = editable_text(&turned);
    assert!(found.rotated);
    assert!(found.blocks.is_empty());
    // El texto no sale en `Debug`.
    assert!(
        !format!(
            "{:?}",
            editable_text(&text_at("secreto", 50.0, 100.0, 10.0, "Courier", false))
        )
        .contains("secreto")
    );
}

#[test]
fn a_word_cut_at_the_end_of_a_line_comes_back_whole() {
    let mut glyphs = text_at("un docu-", 50.0, 100.0, 10.0, "Courier", false);
    glyphs.extend(text_at("mento largo", 50.0, 113.0, 10.0, "Courier", false));
    let mut soft = text_at("otra pala\u{AD}", 50.0, 300.0, 10.0, "Courier", false);
    soft.extend(text_at("bra mas", 50.0, 313.0, 10.0, "Courier", false));
    glyphs.extend(soft);

    let found = editable_text(&glyphs);

    assert_eq!(found.blocks.len(), 2);
    assert_eq!(found.blocks[0].text, "un documento largo");
    assert_eq!(found.blocks[1].text, "otra palabra mas");
    // Las letras que hay en la página, con su guion.
    assert_eq!(found.blocks[0].glyphs, 17);
    assert_eq!(found.blocks[1].glyphs, 15);
    // Un guion que no es de corte se queda, con su espacio.
    let mut kept = text_at("precio 10-", 50.0, 100.0, 10.0, "Courier", false);
    kept.extend(text_at("veinte", 50.0, 113.0, 10.0, "Courier", false));
    assert_eq!(editable_text(&kept).blocks[0].text, "precio 10- veinte");
}

#[test]
fn a_paragraph_that_mixes_letters_says_so() {
    let mut glyphs = text_at("todo normal y", 50.0, 100.0, 10.0, "Arial", false);
    let plain = editable_text(&glyphs);
    assert!(!plain.blocks[0].mixed);
    assert_eq!(plain.blocks[0].glyphs, 11);

    glyphs.extend(text_at("negrita", 114.0, 100.0, 10.0, "Arial-Bold", true));
    let found = editable_text(&glyphs);
    assert_eq!(found.blocks.len(), 1);
    assert!(found.blocks[0].mixed);
    assert!(!found.blocks[0].bold);
}

#[test]
fn a_letter_too_small_to_write_is_not_offered() {
    let glyphs = text_at("diminuto", 50.0, 100.0, 0.6, "Arial", false);
    assert!(editable_text(&glyphs).blocks.is_empty());
}
