//! Texto seleccionable de una página: sus líneas y, en cada una, cada palabra con su caja, para
//! pintarlo encima de la imagen de la página. Mismas unidades que [`sp_pdf::PageContent`].
//!
//! Lo que dice el documento no sale en `Debug`.

use std::fmt;

use serde::Serialize;
use sp_pdf::{Glyph, Rect};

use crate::{lines, words};

/// Palabras de una página que se pueden devolver de una vez.
pub const MAX_SELECTABLE_WORDS: usize = 20_000;

/// Una palabra y dónde está (esquina superior izquierda, ancho y alto).
#[derive(Clone, PartialEq, Serialize)]
pub struct SelectableWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A mano: nunca el texto.
impl fmt::Debug for SelectableWord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectableWord")
            .field("x", &self.x)
            .field("y", &self.y)
            .field("w", &self.w)
            .field("h", &self.h)
            .finish_non_exhaustive()
    }
}

/// El texto seleccionable de una página.
#[derive(Clone, PartialEq, Default, Serialize)]
pub struct SelectableText {
    /// De arriba abajo; en cada línea, de izquierda a derecha.
    pub lines: Vec<Vec<SelectableWord>>,
    /// Había más de [`MAX_SELECTABLE_WORDS`].
    pub truncated: bool,
}

/// A mano: solo cuánto hay.
impl fmt::Debug for SelectableText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectableText")
            .field("lines", &self.lines.len())
            .field("truncated", &self.truncated)
            .finish()
    }
}

/// ¿Un carácter que no se pudo leer (fuente sin mapa Unicode) o de control?
fn unreadable(ch: char) -> bool {
    matches!(ch, '\u{FFFD}' | '\u{FFFE}' | '\u{FFFF}') || ch.is_control()
}

/// Hacia dónde se lee la mayor parte del texto, en cuartos de vuelta antihorarios (0 = derecho):
/// una página con `/Rotate` tiene todo su texto girado.
fn dominant_turn(glyphs: &[Glyph]) -> u8 {
    let mut count = [0_usize; 4];
    for g in glyphs {
        let quarter = (g.rotation_deg / 90.0).round();
        if (g.rotation_deg - quarter * 90.0).abs() < 1.0 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let turn = (quarter.rem_euclid(4.0)) as usize;
            count[turn] += 1;
        }
    }
    let mut best = 0;
    for turn in 1..4 {
        if count[turn] > count[best] {
            best = turn;
        }
    }
    #[allow(clippy::cast_possible_truncation)]
    let best = best as u8;
    best
}

/// La caja como se vería con el texto de `turn` cuartos puesto derecho (`y` hacia abajo).
fn upright(b: Rect, turn: u8) -> Rect {
    match turn {
        1 => Rect {
            x0: -b.y1,
            y0: b.x0,
            x1: -b.y0,
            y1: b.x1,
        },
        2 => Rect {
            x0: -b.x1,
            y0: -b.y1,
            x1: -b.x0,
            y1: -b.y0,
        },
        3 => Rect {
            x0: b.y0,
            y0: -b.x1,
            x1: b.y1,
            y1: -b.x0,
        },
        _ => b,
    }
}

/// Lo contrario de [`upright`].
fn turned(b: Rect, turn: u8) -> Rect {
    upright(b, (4 - turn) % 4)
}

/// Las líneas de palabras de `glyphs` (los de [`sp_pdf::PageContent::glyphs`]). Las palabras con
/// algún carácter ilegible no salen: copiarlas daría basura.
///
/// Si casi todo el texto va girado un múltiplo de 90° (página con `/Rotate`), se agrupa con el
/// texto puesto derecho y las cajas vuelven después a su sitio: así las palabras, los renglones
/// y su orden son los que se leen.
#[must_use]
pub fn selectable_text(glyphs: &[Glyph]) -> SelectableText {
    let turn = dominant_turn(glyphs);
    let straightened: Vec<Glyph>;
    let glyphs = if turn == 0 {
        glyphs
    } else {
        straightened = glyphs
            .iter()
            .map(|g| {
                let bbox = upright(g.bbox, turn);
                let left = (g.rotation_deg - 90.0 * f32::from(turn)).rem_euclid(360.0);
                Glyph {
                    bbox,
                    // La caja holgada: 0,8 em sobre la base y 0,2 bajo ella.
                    baseline: bbox.y1 - 0.2 * bbox.height(),
                    rotation_deg: if !(1.0..=359.0).contains(&left) {
                        0.0
                    } else {
                        left
                    },
                    ..g.clone()
                }
            })
            .collect();
        &straightened
    };
    let mut found = lines(words(glyphs));
    found.sort_by(|a, b| {
        a.bbox
            .y0
            .total_cmp(&b.bbox.y0)
            .then(a.bbox.x0.total_cmp(&b.bbox.x0))
    });
    let mut out = SelectableText::default();
    let mut left = MAX_SELECTABLE_WORDS;
    for line in found {
        let mut kept = Vec::new();
        for word in line.words {
            if word.text.is_empty() || word.text.chars().any(unreadable) {
                continue;
            }
            if left == 0 {
                out.truncated = true;
                break;
            }
            left -= 1;
            let bbox = turned(word.bbox, turn);
            kept.push(SelectableWord {
                x: bbox.x0,
                y: bbox.y0,
                w: bbox.width(),
                h: bbox.height(),
                text: word.text,
            });
        }
        if !kept.is_empty() {
            out.lines.push(kept);
        }
        if out.truncated {
            break;
        }
    }
    out
}
