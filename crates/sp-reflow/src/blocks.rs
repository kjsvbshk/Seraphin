//! Líneas → bloques (grupos de líneas contiguas con la misma letra) y su alineación.

use std::collections::HashMap;

use sp_pdf::Rect;

use crate::geom::{SAME_BASELINE, median, union_all};
use crate::{Line, Word};

/// Un hueco entre palabras mayor que 1 em parte la línea en fragmentos (columnas, etiqueta y
/// valor) que pueden ir a bloques distintos. Solo en líneas con aspecto de prosa (al menos
/// [`PROSE_MIN_GAPS`] huecos) el umbral sube a `clamp(3 × mediana de huecos, 1 em, 3 em)`, para
/// no partir las justificadas con espacios anchos; con pocos huecos la mediana sería el propio
/// hueco de columna.
const FRAGMENT_GAP_MIN: f32 = 1.0;
const FRAGMENT_GAP_MAX: f32 = 3.0;
const FRAGMENT_GAP_MEDIANS: f32 = 3.0;
const PROSE_MIN_GAPS: usize = 4;
/// Hueco vertical máximo entre dos líneas de un bloque, en fracción de la altura de su caja.
const MAX_LINE_GAP: f32 = 1.2;
/// Además, una línea sigue en el bloque si su paso de línea base no pasa de esta fracción del
/// paso típico de la página para su tamaño de letra (texto a doble espacio, p. ej. APA).
const TYPICAL_STEP_SLACK: f32 = 1.15;
/// El paso típico solo cuenta si no pasa de este múltiplo del tamaño (más es una portada o una
/// lista espaciada, no interlineado)…
const TYPICAL_STEP_MAX_EM: f32 = 3.0;
/// …y si sale de al menos este número de pares de líneas.
const TYPICAL_STEP_MIN_PAIRS: usize = 2;
/// Cambio de tamaño de letra máximo dentro de un bloque.
const MAX_SIZE_CHANGE: f32 = 0.15;
/// Tolerancia de los bordes para la alineación, en fracción del tamaño (mínimo 1 pt).
const EDGE_TOL: f32 = 0.3;

/// Alineación horizontal de un bloque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Right,
    Center,
    Justify,
}

/// Bloque: líneas (o fragmentos de línea) contiguas, de arriba abajo.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub bbox: Rect,
    pub lines: Vec<Line>,
    pub align: Align,
}

/// Agrupa líneas en bloques, en el orden en que empieza cada uno (arriba abajo, izquierda a
/// derecha).
///
/// Cada línea se parte primero en fragmentos donde el hueco entre palabras supera 1 em (en líneas
/// de prosa, con ≥ 4 huecos, `clamp(3 × mediana, 1 em, 3 em)`). Un fragmento continúa el bloque cuya última línea está justo
/// encima, se solapa con él en horizontal, no cambia el tamaño de letra más de un 15 % y, o bien
/// deja un hueco vertical entre cajas ≤ 1,2 × su altura, o bien su paso de línea base no supera
/// 1,15 × el paso típico de la página para ese tamaño (la moda de los pasos entre líneas
/// consecutivas del mismo tamaño que se solapan en horizontal; solo si es ≤ 3 em y sale de ≥ 2
/// pares). Si no, abre un bloque nuevo.
pub fn blocks(lines: Vec<Line>) -> Vec<Block> {
    let steps = typical_steps(&lines);
    let mut open: Vec<Vec<Line>> = Vec::new();
    for frag in lines.into_iter().flat_map(fragments) {
        match best_block(&open, &frag, &steps) {
            Some(i) => open[i].push(frag),
            None => open.push(vec![frag]),
        }
    }
    open.into_iter()
        .filter_map(|lines| {
            let bbox = union_all(lines.iter().map(|l| l.bbox))?;
            let align = detect_align(&lines);
            Some(Block { bbox, lines, align })
        })
        .collect()
}

/// Clave de medio punto para agrupar tamaños y pasos.
///
/// Casos límite de la búsqueda por tamaño: dos tamaños a ambos lados de un medio punto (p. ej.
/// 11,24 y 11,26) caen en claves distintas y no comparten paso típico; una línea cuyo tamaño
/// (el de su palabra más grande) cambia por un superíndice grande o una palabra en otro tamaño
/// busca en otra clave y puede quedarse sin paso típico. En ambos casos solo se pierde la ayuda
/// del paso típico; sigue valiendo la regla del hueco ≤ 1,2 × altura.
fn half_pt(v: f32) -> i32 {
    // Tamaños y pasos de página caben de sobra en i32: el redondeo es la intención.
    (v * 2.0).round() as i32
}

/// Paso típico (moda, al medio punto; a igualdad, el menor) entre líneas consecutivas del mismo
/// tamaño que se solapan en horizontal, por tamaño de letra.
fn typical_steps(lines: &[Line]) -> HashMap<i32, f32> {
    let mut counts: HashMap<(i32, i32), usize> = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        let below = lines[i + 1..]
            .iter()
            .find(|n| n.bbox.x0 < line.bbox.x1 && line.bbox.x0 < n.bbox.x1);
        let Some(next) = below else { continue };
        let (k0, k1) = (half_pt(line.size()), half_pt(next.size()));
        let dy = next.baseline - line.baseline;
        if k0 == k1 && k0 > 0 && dy > 0.0 {
            *counts.entry((k0, half_pt(dy))).or_default() += 1;
        }
    }
    let mut best: HashMap<i32, (usize, i32)> = HashMap::new();
    for ((size, step), n) in counts {
        let e = best.entry(size).or_insert((n, step));
        if n > e.0 || (n == e.0 && step < e.1) {
            *e = (n, step);
        }
    }
    best.into_iter()
        .filter(|&(size, (n, step))| {
            n >= TYPICAL_STEP_MIN_PAIRS && step as f32 <= TYPICAL_STEP_MAX_EM * size as f32
        })
        .map(|(size, (_, step))| (size, step as f32 / 2.0))
        .collect()
}

/// Parte una línea donde el hueco entre dos palabras supera el umbral de fragmento.
fn fragments(line: Line) -> Vec<Line> {
    let baseline = line.baseline;
    let mut gaps: Vec<f32> = line
        .words
        .windows(2)
        .map(|w| w[1].bbox.x0 - w[0].bbox.x1)
        .collect();
    let prose = gaps.len() >= PROSE_MIN_GAPS;
    let med = median(&mut gaps).unwrap_or(0.0);
    let mut out = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    for w in line.words {
        if let Some(prev) = current.last() {
            let em = prev.size().max(w.size());
            let limit = if prose {
                // `max`/`min` y no `clamp`: un tamaño negativo o NaN no puede entrar en pánico.
                (FRAGMENT_GAP_MEDIANS * med)
                    .max(FRAGMENT_GAP_MIN * em)
                    .min(FRAGMENT_GAP_MAX * em)
            } else {
                FRAGMENT_GAP_MIN * em
            };
            if w.bbox.x0 - prev.bbox.x1 > limit {
                out.extend(Line::from_words(std::mem::take(&mut current), baseline));
            }
        }
        current.push(w);
    }
    out.extend(Line::from_words(current, baseline));
    out
}

/// Bloque que continúa `frag`: el más cercano por arriba que cumple las condiciones; a igual
/// distancia, el que más se solapa en horizontal.
fn best_block(open: &[Vec<Line>], frag: &Line, steps: &HashMap<i32, f32>) -> Option<usize> {
    let mut best: Option<(usize, f32, f32)> = None;
    for (i, block) in open.iter().enumerate() {
        let Some(last) = block.last() else { continue };
        let (s0, s1) = (last.size(), frag.size());
        let size = s0.max(s1);
        if size <= 0.0 {
            continue;
        }
        let dy = frag.baseline - last.baseline;
        let height = last.bbox.height().max(frag.bbox.height());
        let gap = frag.bbox.y0 - last.bbox.y1;
        let typical = steps
            .get(&half_pt(s1))
            .is_some_and(|&t| dy <= TYPICAL_STEP_SLACK * t);
        let overlap = last.bbox.x1.min(frag.bbox.x1) - last.bbox.x0.max(frag.bbox.x0);
        let fits = dy > SAME_BASELINE * size
            && (gap <= MAX_LINE_GAP * height || typical)
            && overlap > 0.0
            && (s0 - s1).abs() <= MAX_SIZE_CHANGE * size;
        if !fits {
            continue;
        }
        let better = best.is_none_or(|(_, bdy, bov)| dy < bdy || (dy == bdy && overlap > bov));
        if better {
            best = Some((i, dy, overlap));
        }
    }
    best.map(|(i, _, _)| i)
}

fn spread(values: impl Iterator<Item = f32>) -> f32 {
    let (lo, hi) = values.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    });
    if lo.is_finite() { hi - lo } else { 0.0 }
}

/// Alineación por los bordes de las líneas: justificado si todas salvo la última (≥ 2, con
/// varias palabras) llenan el mismo ancho; si no, el borde que coincide (izquierdo, derecho o
/// centro, por ese orden). Una columna de líneas del mismo ancho alinea a la vez izquierda y
/// derecha y se desempata a `Left`.
pub(crate) fn detect_align(lines: &[Line]) -> Align {
    if lines.len() < 2 {
        return Align::Left;
    }
    let size = lines.iter().map(Line::size).fold(0.0, f32::max);
    let tol = (EDGE_TOL * size).max(1.0);
    let left = spread(lines.iter().map(|l| l.bbox.x0)) <= tol;
    let right = spread(lines.iter().map(|l| l.bbox.x1)) <= tol;
    let center = spread(lines.iter().map(|l| (l.bbox.x0 + l.bbox.x1) / 2.0)) <= tol;

    let body = &lines[..lines.len() - 1];
    let justified = body.len() >= 2
        && left
        && spread(body.iter().map(|l| l.bbox.x1)) <= tol
        && body.iter().all(|l| l.words.len() > 1);
    if justified {
        Align::Justify
    } else if left {
        Align::Left
    } else if right {
        Align::Right
    } else if center {
        Align::Center
    } else {
        Align::Left
    }
}
