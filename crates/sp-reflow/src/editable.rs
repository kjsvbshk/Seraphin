//! Párrafos editables de una página: cada bloque de texto con su caja, su texto y la letra con la
//! que está escrito, para «Editar texto». Mismas unidades que [`sp_pdf::PageContent`].
//!
//! Lo que dice el documento no sale en `Debug`.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde::Serialize;
use sp_pdf::Glyph;

use crate::blocks::{Align, Block, blocks};
use crate::semantics::{Hyphen, hyphen_kind};
use crate::{lines, words};

/// Párrafos de una página que se devuelven de una vez.
pub const MAX_EDITABLE_BLOCKS: usize = 2000;
/// Interlineado que se supone a un párrafo de una sola línea, en veces el tamaño de letra.
const SINGLE_LEADING: f32 = 1.2;

/// Un párrafo que se puede editar.
#[derive(Clone, PartialEq, Serialize)]
pub struct EditableBlock {
    /// La caja (esquina superior izquierda, ancho y alto).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Las líneas, unidas por un espacio.
    pub text: String,
    /// Tamaño de letra más usado, en puntos.
    pub size: f32,
    /// La familia estándar más parecida: `sans`, `serif` o `mono`.
    pub family: &'static str,
    pub bold: bool,
    pub italic: bool,
    /// `#rrggbb`.
    pub color: String,
    /// `left`, `center`, `right` o `justify`.
    pub align: &'static str,
    /// Paso entre líneas base, en puntos.
    pub line_height: f32,
    /// De `y` a la primera línea base, en puntos.
    pub baseline: f32,
    /// Letras (sin contar espacios) que tiene el párrafo en la página: quien lo quite comprueba
    /// que en su caja hay exactamente esas.
    pub glyphs: u32,
    /// Mezcla tamaños, negrita, cursiva o colores: reescrito, todo sale con una sola letra.
    pub mixed: bool,
}

/// A mano: nunca el texto.
impl fmt::Debug for EditableBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditableBlock")
            .field("x", &self.x)
            .field("y", &self.y)
            .field("w", &self.w)
            .field("h", &self.h)
            .finish_non_exhaustive()
    }
}

/// Los párrafos editables de una página.
#[derive(Clone, PartialEq, Default, Serialize)]
pub struct EditableText {
    /// En el orden en que empieza cada uno (arriba abajo, izquierda a derecha).
    pub blocks: Vec<EditableBlock>,
    /// Había más de [`MAX_EDITABLE_BLOCKS`].
    pub truncated: bool,
    /// El texto de la página va girado: no se ofrece ninguno.
    pub rotated: bool,
}

/// A mano: solo cuánto hay.
impl fmt::Debug for EditableText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditableText")
            .field("blocks", &self.blocks.len())
            .field("truncated", &self.truncated)
            .field("rotated", &self.rotated)
            .finish()
    }
}

fn unreadable(ch: char) -> bool {
    matches!(ch, '\u{FFFD}' | '\u{FFFE}' | '\u{FFFF}') || ch.is_control()
}

/// La familia estándar que más se parece a una fuente, por su nombre.
fn family_of(font: &str) -> &'static str {
    let name = font.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["courier", "mono", "consol", "typewriter", "menlo"]) {
        "mono"
    } else if !has(&["sans"])
        && has(&[
            "times",
            "serif",
            "georgia",
            "garamond",
            "cambria",
            "roman",
            "minion",
            "book",
            "palatino",
            "baskerville",
            "caslon",
            "didot",
            "bodoni",
            "century",
            "liberationserif",
            "tinos",
            "charter",
            "utopia",
        ])
    {
        "serif"
    } else {
        "sans"
    }
}

/// El valor que más letras llevan.
fn most<K: std::hash::Hash + Eq + Clone>(votes: impl Iterator<Item = (K, usize)>) -> Option<K> {
    let mut count: HashMap<K, usize> = HashMap::new();
    let mut order: Vec<K> = Vec::new();
    for (key, weight) in votes {
        if !count.contains_key(&key) {
            order.push(key.clone());
        }
        *count.entry(key).or_default() += weight;
    }
    // Con empate, el primero que apareció.
    let mut best: Option<(K, usize)> = None;
    for key in order {
        let n = count[&key];
        if best.as_ref().is_none_or(|(_, top)| n > *top) {
            best = Some((key, n));
        }
    }
    best.map(|(key, _)| key)
}

/// El texto del párrafo: sus líneas seguidas, con las palabras cortadas a final de línea otra vez
/// enteras (el guion de corte no es del texto; al reescribir, las líneas se parten de nuevo).
fn joined(block: &Block) -> String {
    let none = HashSet::new();
    let mut out = String::new();
    for line in block.lines.iter().map(crate::Line::text) {
        if line.is_empty() {
            continue;
        }
        let last = out.rsplit(' ').next().unwrap_or_default();
        let first = line.split(' ').next().unwrap_or_default();
        match hyphen_kind(last, first, &none) {
            Some(Hyphen::Strip) => {
                out.pop();
            }
            Some(Hyphen::Keep) => {}
            None if out.is_empty() => {}
            None => out.push(' '),
        }
        out.push_str(&line);
    }
    out
}

fn describe(block: &Block) -> Option<EditableBlock> {
    let words = || block.lines.iter().flat_map(|l| l.words.iter());
    if words().any(|w| !w.upright || w.text.is_empty() || w.text.chars().any(unreadable)) {
        return None;
    }
    let spans = || {
        words()
            .flat_map(|w| w.spans.iter())
            .map(|s| (s, s.text.chars().count()))
    };
    // En décimas de punto, para poder contarlo.
    #[allow(clippy::cast_possible_truncation)]
    let tenths = most(spans().map(|(s, n)| ((s.size * 10.0).round() as i32, n)))?;
    let size = tenths as f32 / 10.0;
    let font = most(spans().map(|(s, n)| (s.font.as_str(), n)))?;
    let bold = most(spans().map(|(s, n)| (s.bold, n)))?;
    let italic = most(spans().map(|(s, n)| (s.italic, n)))?;
    let color = most(spans().map(|(s, n)| ((s.color.0, s.color.1, s.color.2), n)))?;
    let text = joined(block);
    // Por debajo de un punto no se puede volver a escribir.
    if text.is_empty() || tenths < 10 {
        return None;
    }
    let letters = |t: &str| t.chars().filter(|c| !c.is_whitespace()).count();
    let glyphs = u32::try_from(words().map(|w| letters(&w.text)).sum::<usize>()).ok()?;
    #[allow(clippy::cast_possible_truncation)]
    let looks: HashSet<_> = spans()
        .filter(|(s, _)| letters(&s.text) > 0)
        .map(|(s, _)| {
            (
                (s.size * 10.0).round() as i32,
                s.bold,
                s.italic,
                (s.color.0, s.color.1, s.color.2),
            )
        })
        .collect();
    let mut steps: Vec<f32> = block
        .lines
        .windows(2)
        .map(|pair| pair[1].baseline - pair[0].baseline)
        .filter(|step| *step > 0.0)
        .collect();
    steps.sort_by(f32::total_cmp);
    let line_height = steps
        .get(steps.len() / 2)
        .copied()
        .unwrap_or(SINGLE_LEADING * size);
    let first = block.lines.first()?;
    Some(EditableBlock {
        x: block.bbox.x0,
        y: block.bbox.y0,
        w: block.bbox.width(),
        h: block.bbox.height(),
        text,
        size,
        family: family_of(font),
        bold,
        italic,
        color: format!("#{:02x}{:02x}{:02x}", color.0, color.1, color.2),
        align: match block.align {
            Align::Left => "left",
            Align::Right => "right",
            Align::Center => "center",
            Align::Justify => "justify",
        },
        line_height,
        baseline: (first.baseline - block.bbox.y0).max(0.0),
        glyphs,
        mixed: looks.len() > 1,
    })
}

/// Los párrafos editables de `glyphs` (los de [`sp_pdf::PageContent::glyphs`]). No salen los que
/// tienen algún carácter ilegible ni los que van girados; si casi toda la página va girada,
/// ninguno.
#[must_use]
pub fn editable_text(glyphs: &[Glyph]) -> EditableText {
    let turned = glyphs
        .iter()
        .filter(|g| {
            g.rotation_deg.rem_euclid(360.0) > 1.0 && g.rotation_deg.rem_euclid(360.0) < 359.0
        })
        .count();
    if turned * 2 > glyphs.len() {
        return EditableText {
            rotated: true,
            ..EditableText::default()
        };
    }
    let mut out = EditableText::default();
    for block in blocks(lines(words(glyphs))) {
        let Some(found) = describe(&block) else {
            continue;
        };
        if out.blocks.len() == MAX_EDITABLE_BLOCKS {
            out.truncated = true;
            break;
        }
        out.blocks.push(found);
    }
    out
}
