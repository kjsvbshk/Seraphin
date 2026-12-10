//! Glifos → palabras, separando solo por la distancia real entre glifos.

use sp_pdf::{Glyph, Rect, Rgba};

use crate::geom::{Item, group_rows, median, union_all};

/// Un hueco mayor que esta fracción del tamaño de letra siempre separa palabras.
const SPLIT_GAP: f32 = 0.25;
/// Un hueco menor que esta fracción nunca separa.
const JOIN_GAP: f32 = 0.12;
/// Entre ambos umbrales, separa si el hueco supera en esta fracción la mediana de los huecos
/// internos de la fila (los menores de [`JOIN_GAP`]).
const MEDIAN_MARGIN: f32 = 0.1;
/// Dos tamaños de letra que difieren menos que esta fracción son el mismo tramo.
const SAME_SIZE: f32 = 0.01;
/// Por debajo de este giro (en grados) el glifo se trata como horizontal.
const UPRIGHT_DEG: f32 = 1.0;
/// Texto con espaciado entre letras (tracking): en una fila sin ningún hueco interno claro
/// (< [`JOIN_GAP`]), el menor hueco `t` es el espaciado de letra si no pasa de esto (en em)…
const TRACK_MAX: f32 = 0.6;
/// …y además o bien es tan ancho que no es un espacio normal (≥ esto, en em)…
const TRACK_WIDE: f32 = 0.45;
/// …o bien hay huecos de palabra claramente mayores (≥ `t` + esto, en em: un espacio).
const TRACK_WORD_GAP: f32 = 0.2;
/// En una fila con tracking, un hueco ≤ `t` + esto (en em) es de letra y no separa.
const TRACK_JOIN_MARGIN: f32 = 0.1;

/// Tramo de estilo uniforme dentro de una palabra.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub bbox: Rect,
    /// Nombre de la fuente sin prefijo de subconjunto.
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: Rgba,
    /// `y` de la línea base del tramo (la de un superíndice queda por encima de la de su línea).
    pub baseline: f32,
}

/// Palabra: glifos contiguos de una misma fila, sin espacios.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub bbox: Rect,
    /// Al menos un tramo; en orden de lectura.
    pub spans: Vec<Span>,
    /// Extensión horizontal `(x0, x1)` de cada carácter de `text`, en orden. Permite repartir
    /// una palabra entre columnas glifo a glifo (tablas, ruling P10). Invariante: un elemento
    /// por carácter de `text`; solo lo construye este crate (quien lea vía [`Word::char_x`] debe
    /// tolerar que no cuadre y usar la caja de la palabra).
    pub(crate) char_x: Vec<(f32, f32)>,
    /// `false` si el texto va girado (sus extensiones horizontales no son avances).
    pub(crate) upright: bool,
}

impl Word {
    /// Extensión horizontal de cada carácter de `text` (ver el campo).
    #[must_use]
    pub fn char_x(&self) -> &[(f32, f32)] {
        &self.char_x
    }

    /// Tramo de letra más grande (el que define la línea base y el tamaño de la palabra).
    pub(crate) fn main_span(&self) -> Option<&Span> {
        self.spans.iter().max_by(|a, b| a.size.total_cmp(&b.size))
    }

    /// Tamaño de letra de la palabra (el de su tramo más grande).
    pub(crate) fn size(&self) -> f32 {
        self.main_span().map_or(0.0, |s| s.size)
    }

    /// Línea base de la palabra (la de su tramo más grande).
    pub(crate) fn baseline(&self) -> f32 {
        self.main_span().map_or(self.bbox.y1, |s| s.baseline)
    }

    /// Trozo con los caracteres `range` (índices de carácter, no de byte), con sus tramos
    /// recortados; `None` si el trozo queda vacío o si `char_x` no cuadra con el texto.
    pub(crate) fn slice(&self, range: std::ops::Range<usize>) -> Option<Word> {
        let chars: Vec<char> = self.text.chars().collect();
        if range.start >= range.end || range.end > chars.len() || self.char_x.len() != chars.len() {
            return None;
        }
        let xs = &self.char_x[range.clone()];
        let x_extent = |xs: &[(f32, f32)]| {
            xs.iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &(a, b)| {
                    (lo.min(a), hi.max(b))
                })
        };
        let mut spans = Vec::new();
        let mut offset = 0;
        for span in &self.spans {
            let n = span.text.chars().count();
            let (a, b) = (range.start.max(offset), range.end.min(offset + n));
            if a < b {
                let (x0, x1) = x_extent(&self.char_x[a..b]);
                spans.push(Span {
                    text: span.text.chars().skip(a - offset).take(b - a).collect(),
                    bbox: Rect {
                        x0,
                        x1,
                        ..span.bbox
                    },
                    ..span.clone()
                });
            }
            offset += n;
        }
        let (x0, x1) = x_extent(xs);
        let (y0, y1) = spans
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), s| {
                (lo.min(s.bbox.y0), hi.max(s.bbox.y1))
            });
        if spans.is_empty() {
            return None;
        }
        Some(Word {
            text: chars[range].iter().collect(),
            bbox: Rect { x0, y0, x1, y1 },
            spans,
            char_x: xs.to_vec(),
            upright: self.upright,
        })
    }
}

/// Agrupa glifos en palabras: filas por línea base, de arriba abajo, y de izquierda a derecha.
///
/// Los espacios del flujo de texto no son glifos de ninguna palabra; dos glifos de una fila van
/// en palabras distintas si el hueco entre ellos supera 0,25 × tamaño, nunca si es menor de
/// 0,12 × tamaño, y en medio si supera en 0,1 × tamaño la mediana de los huecos internos de la
/// fila (los menores de 0,12 × tamaño; 0 si no hay).
///
/// El hueco es el que hay entre sus cajas, salvo que el flujo traiga solo espacios entre ambos
/// glifos y esos espacios caigan entre ellos: entonces vale al menos la anchura de esos espacios
/// (una «f» cursiva cuya caja sobresale sobre el espacio no lo anula). Así, un espacio del flujo
/// separa solo si tiene anchura real (≥ 0,12 em, o ≥ 0,25 em para separar siempre); sin espacio
/// en el flujo, manda solo la geometría.
///
/// Excepción, texto con espaciado entre letras (tracking): en una fila sin huecos < 0,12 ×
/// tamaño, el menor hueco `t` (≤ 0,6 em) es el espaciado de letra si es ancho (≥ 0,45 em, más que
/// un espacio) o si hay huecos de palabra ≥ `t` + 0,2 em; entonces los huecos ≤ `t` + 0,1 em entre
/// glifos seguidos en el flujo (sin espacio real entre ellos) no separan.
/// El texto girado se agrupa en el orden del flujo y se parte por sus espacios.
pub fn words(glyphs: &[Glyph]) -> Vec<Word> {
    // Con su posición en el flujo: dos glifos seguidos en el flujo no tienen un espacio real
    // entre ellos.
    let upright: Vec<(usize, &Glyph)> = glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.ch.is_whitespace() && is_upright(g))
        .collect();
    let items: Vec<Item> = upright
        .iter()
        .map(|(_, g)| Item {
            baseline: g.baseline,
            size: g.size,
            x0: g.bbox.x0,
            x1: g.bbox.x1,
        })
        .collect();

    let mut out = Vec::new();
    for row in group_rows(&items) {
        let row: Vec<(usize, &Glyph)> = row.members.iter().map(|&i| upright[i]).collect();
        split_row(&row, glyphs, &mut out);
    }
    rotated_words(glyphs, &mut out);
    out
}

fn is_upright(g: &Glyph) -> bool {
    let r = g.rotation_deg.rem_euclid(360.0);
    !(UPRIGHT_DEG..=360.0 - UPRIGHT_DEG).contains(&r)
}

/// Hueco entre dos glifos consecutivos, en fracción del mayor de sus tamaños.
fn rel_gap(a: &Glyph, b: &Glyph) -> f32 {
    let size = a.size.max(b.size);
    if size > 0.0 {
        (b.bbox.x0 - a.bbox.x1) / size
    } else {
        0.0
    }
}

/// Hueco que marca un espacio real del flujo entre `a` y `b` (en fracción del tamaño): si entre
/// ambos glifos el flujo solo trae espacios, la anchura de esos espacios. Así un glifo cursivo
/// cuya caja sobresale sobre el espacio (la «f» de «Not feeling» o de «of mispricing») no se
/// come el espacio que tiene al lado. Sin espacio en el flujo, 0 (la geometría manda, como
/// siempre); un espacio sin anchura real tampoco separa.
fn stream_space_gap(all: &[Glyph], (ia, a): (usize, &Glyph), (ib, b): (usize, &Glyph)) -> f32 {
    let size = a.size.max(b.size);
    if ib <= ia + 1 || size <= 0.0 {
        return 0.0;
    }
    let between = &all[ia + 1..ib.min(all.len())];
    if between.is_empty() || !between.iter().all(|g| g.ch.is_whitespace()) {
        return 0.0;
    }
    let start = between.iter().map(|g| g.bbox.x0).fold(f32::MAX, f32::min);
    // El espacio tiene que caer entre los dos glifos (no en otra fila ni detrás de `b`).
    if start < a.bbox.x0 || b.bbox.x0 < start {
        return 0.0;
    }
    let width: f32 = between
        .iter()
        .map(|g| (g.bbox.x1 - g.bbox.x0).max(0.0))
        .sum();
    width / size
}

/// Espaciado de letra de una fila con tracking (ver [`TRACK_MAX`]), si lo tiene.
fn tracking(gaps: &[f32]) -> Option<f32> {
    if gaps.iter().any(|&g| g < JOIN_GAP) {
        return None;
    }
    let t = gaps.iter().copied().fold(f32::INFINITY, f32::min);
    let words_apart = gaps.iter().any(|&g| g >= t + TRACK_WORD_GAP);
    (t.is_finite() && t <= TRACK_MAX && (t >= TRACK_WIDE || words_apart)).then_some(t)
}

/// `row`: glifos de la fila, de izquierda a derecha, con su posición en el flujo.
fn split_row(row: &[(usize, &Glyph)], all: &[Glyph], out: &mut Vec<Word>) {
    let gaps: Vec<f32> = row
        .windows(2)
        .map(|w| rel_gap(w[0].1, w[1].1).max(stream_space_gap(all, w[0], w[1])))
        .collect();
    // Referencia: la mediana de los huecos claramente internos (< JOIN_GAP); sin ninguno
    // (fila de palabras de una letra), 0.
    let mut inner: Vec<f32> = gaps.iter().copied().filter(|&g| g < JOIN_GAP).collect();
    let med = median(&mut inner).unwrap_or(0.0);
    // Fila con tracking: se unen los huecos del tamaño del espaciado de letra entre glifos
    // seguidos en el flujo (sin espacio real entre ellos); los de palabra siguen separando.
    let track = tracking(&gaps);
    let glyphs: Vec<&Glyph> = row.iter().map(|(_, g)| *g).collect();
    let mut start = 0;
    for (i, &gap) in gaps.iter().enumerate() {
        let tracked =
            track.is_some_and(|t| gap <= t + TRACK_JOIN_MARGIN) && row[i + 1].0 == row[i].0 + 1;
        let split = !tracked && (gap > SPLIT_GAP || (gap >= JOIN_GAP && gap - med > MEDIAN_MARGIN));
        if split {
            out.extend(build_word(&glyphs[start..=i]));
            start = i + 1;
        }
    }
    out.extend(build_word(&glyphs[start..]));
}

/// Texto girado: tiradas de glifos consecutivos en el flujo con el mismo giro, partidas por espacios.
fn rotated_words(glyphs: &[Glyph], out: &mut Vec<Word>) {
    let mut run: Vec<&Glyph> = Vec::new();
    for g in glyphs {
        let continues = !g.ch.is_whitespace()
            && !is_upright(g)
            && run
                .last()
                .is_none_or(|p| (p.rotation_deg - g.rotation_deg).abs() < UPRIGHT_DEG);
        if !continues {
            out.extend(build_word(&run));
            run.clear();
        }
        if !g.ch.is_whitespace() && !is_upright(g) {
            run.push(g);
        }
    }
    out.extend(build_word(&run));
}

fn same_style(span: &Span, g: &Glyph) -> bool {
    span.font == g.font
        && span.bold == g.bold
        && span.italic == g.italic
        && span.color == g.color
        && (span.size - g.size).abs() <= SAME_SIZE * span.size.max(g.size)
        && (span.baseline - g.baseline).abs() <= SAME_SIZE * span.size.max(g.size)
}

fn build_word(glyphs: &[&Glyph]) -> Option<Word> {
    let bbox = union_all(glyphs.iter().map(|g| g.bbox))?;
    let mut spans: Vec<Span> = Vec::new();
    for g in glyphs {
        match spans.last_mut() {
            Some(span) if same_style(span, g) => {
                span.text.push(g.ch);
                span.bbox = span.bbox.union(&g.bbox);
            }
            _ => spans.push(Span {
                text: g.ch.to_string(),
                bbox: g.bbox,
                font: g.font.clone(),
                size: g.size,
                bold: g.bold,
                italic: g.italic,
                color: g.color,
                baseline: g.baseline,
            }),
        }
    }
    Some(Word {
        text: glyphs.iter().map(|g| g.ch).collect(),
        bbox,
        spans,
        char_x: glyphs.iter().map(|g| (g.bbox.x0, g.bbox.x1)).collect(),
        upright: glyphs.iter().all(|g| is_upright(g)),
    })
}
