//! Filas «izquierda … derecha» (spec 2026-12-08 §6.7): un texto pegado al borde izquierdo del
//! texto de la página y otro pegado al derecho en la misma línea base, como
//! «Cargo … Nov 2025 – Sep 2026» en un CV. En Word van en un párrafo con tabulación derecha; si
//! se dejaran a `blocks`, el trozo derecho sería un bloque aparte que el orden de lectura puede
//! poner antes que el izquierdo.

use sp_pdf::{PathKind, PathObj, Rect};

use crate::Line;
use crate::geom::union_all;

/// Hueco mínimo entre la parte izquierda y la derecha (em).
const MIN_GAP_EM: f32 = 3.0;
/// Cualquier otro hueco de la fila debe ser menor que esto (em): con más, es una fila de tabla.
const OTHER_GAP_EM: f32 = 1.0;
/// Distancia máxima (em) de cada parte a su borde del texto de la página.
const EDGE_EM: f32 = 1.0;
/// Palabras máximas de cada parte (con más es prosa).
const MAX_WORDS: usize = 8;
/// Filas máximas de un grupo: más filas seguidas son columnas de texto, no fechas al margen.
const MAX_ROWS: usize = 4;
/// Paso de línea base máximo (em) entre dos filas del mismo grupo.
const MAX_STEP_EM: f32 = 2.5;
/// En un grupo de varias filas, las partes derechas deben empezar en sitios distintos (alineadas
/// a la derecha, no una columna alineada a la izquierda): dispersión mínima de su `x0` (pt).
const MIN_RIGHT_SPREAD: f32 = 2.0;

/// Grupo de filas seguidas.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TabbedGroup {
    pub rows: Vec<(Line, Line)>,
    /// Borde derecho del texto de la página (pt): la posición de la tabulación.
    pub right_edge: f32,
    pub bbox: Rect,
}

/// Índice de la palabra que abre la parte derecha de `l`, si la línea es una fila.
fn split_at(l: &Line, left: f32, right: f32, paths: &[PathObj]) -> Option<usize> {
    let size = l.size();
    if l.words.len() < 2 || size <= 0.0 {
        return None;
    }
    let gaps: Vec<f32> = l
        .words
        .windows(2)
        .map(|w| w[1].bbox.x0 - w[0].bbox.x1)
        .collect();
    let (k, gap) = gaps
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if gap < MIN_GAP_EM * size
        || gaps
            .iter()
            .enumerate()
            .any(|(i, g)| i != k && *g >= OTHER_GAP_EM * size)
    {
        return None;
    }
    let (lw, rw) = l.words.split_at(k + 1);
    if lw.len() > MAX_WORDS || rw.len() > MAX_WORDS {
        return None;
    }
    let (lx0, rx1) = (lw[0].bbox.x0, rw[rw.len() - 1].bbox.x1);
    if lx0 - left > EDGE_EM * size || right - rx1 > EDGE_EM * size {
        return None;
    }
    // Un trazo en el hueco (línea para escribir, borde de celda) hace de la fila un formulario.
    let hole = Rect {
        x0: lw[lw.len() - 1].bbox.x1,
        y0: l.bbox.y0 - 0.5 * size,
        x1: rw[0].bbox.x0,
        y1: l.bbox.y1 + 0.5 * size,
    };
    if paths.iter().any(|p| {
        matches!(p.kind, PathKind::Line | PathKind::FilledRect) && p.bbox.intersects(&hole)
    }) {
        return None;
    }
    Some(k + 1)
}

/// Separa de `lines` (de arriba abajo) los grupos de filas «izquierda … derecha»; devuelve los
/// grupos y las líneas que quedan, en su orden.
pub(crate) fn split_tabbed(lines: Vec<Line>, paths: &[PathObj]) -> (Vec<TabbedGroup>, Vec<Line>) {
    let Some(text) = union_all(lines.iter().filter(|l| !l.words.is_empty()).map(|l| l.bbox)) else {
        return (Vec::new(), lines);
    };
    let splits: Vec<Option<usize>> = lines
        .iter()
        .map(|l| split_at(l, text.x0, text.x1, paths))
        .collect();
    // Corridas de filas seguidas.
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for (i, s) in splits.iter().enumerate() {
        if s.is_none() {
            continue;
        }
        let joins = runs.last().and_then(|r| r.last()).is_some_and(|&p| {
            p + 1 == i
                && lines[i].baseline - lines[p].baseline <= MAX_STEP_EM * lines[i].size().max(1.0)
        });
        if joins {
            if let Some(r) = runs.last_mut() {
                r.push(i);
            }
        } else {
            runs.push(vec![i]);
        }
    }
    let accepted: Vec<Vec<usize>> = runs
        .into_iter()
        .filter(|r| {
            if r.len() > MAX_ROWS {
                return false;
            }
            let x0s: Vec<f32> = r
                .iter()
                .filter_map(|&i| splits[i].and_then(|k| lines[i].words.get(k)))
                .map(|w| w.bbox.x0)
                .collect();
            let spread = x0s.iter().copied().fold(f32::NEG_INFINITY, f32::max)
                - x0s.iter().copied().fold(f32::INFINITY, f32::min);
            r.len() == 1 || spread > MIN_RIGHT_SPREAD
        })
        .collect();
    let mut in_group = vec![false; lines.len()];
    for r in &accepted {
        for &i in r {
            in_group[i] = true;
        }
    }
    let mut slots: Vec<Option<Line>> = lines.into_iter().map(Some).collect();
    let mut groups = Vec::new();
    for r in accepted {
        let rows: Vec<(Line, Line)> = r
            .iter()
            .filter_map(|&i| {
                let l = slots[i].take()?;
                let k = splits[i]?;
                let baseline = l.baseline;
                let mut words = l.words;
                let right = words.split_off(k);
                Some((
                    Line::from_words(words, baseline)?,
                    Line::from_words(right, baseline)?,
                ))
            })
            .collect();
        let Some(bbox) = union_all(rows.iter().flat_map(|(a, b)| [a.bbox, b.bbox])) else {
            continue;
        };
        groups.push(TabbedGroup {
            rows,
            right_edge: text.x1,
            bbox,
        });
    }
    let rest = slots
        .into_iter()
        .zip(in_group)
        .filter_map(|(l, taken)| if taken { None } else { l })
        .collect();
    (groups, rest)
}
