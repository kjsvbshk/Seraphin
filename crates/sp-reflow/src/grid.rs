//! Tablas de rejilla real desde los trazos, solo para la ruta de Word (spec 2026-12-08 §6.5).
//!
//! Cinco pasos, cada uno en su función:
//! 1. [`segments`]: trazos, rellenos finos y polilíneas → segmentos horizontales y verticales,
//!    con los duplicados (trazo + relleno fino) y las interrupciones pequeñas cosidos.
//! 2. [`classify`]: un segmento que toca o cruza otro perpendicular es borde de celda; uno
//!    horizontal aislado es una línea de escritura.
//! 3. [`regions`]: componentes conexas de bordes.
//! 4. [`cells`]: rejilla de todas las posiciones de la región; dos posiciones vecinas sin línea
//!    entre ellas son la misma celda (combinada). Cada palabra va a la celda de su centro; una
//!    línea de texto nunca se parte entre celdas sin un borde entre sus palabras.
//! 5. [`validate`]: ninguna palabra cruza un borde ni sale de la región, ≥ 10 % de celdas con
//!    texto y ninguna celda de menos de 2 pt de lado. Si no, no es tabla: sus trazos son formas y
//!    su texto queda para el resto del análisis.
//!
//! La tabla de una región es una sola tabla de Word con celdas combinadas (así representa Word
//! un formulario), con los bordes de cada lado de cada celda tal como están en el PDF y las
//! alturas de fila exactas.

use sp_pdf::{PathKind, PathObj, Rect, Rgba};

use crate::rules::RuleLine;
use crate::tables::{Border, CellBorders, Table, TableKind, make_cell};
use crate::{Line, Word};

/// Distancia (pt) a la que dos segmentos colineales se cosen y a la que un segmento toca a otro
/// perpendicular.
const TOUCH: f32 = 2.0;
/// Dos segmentos paralelos a menos de esto (pt) están en la misma línea.
const SAME_LINE: f32 = 1.0;
/// Posiciones de la rejilla a menos de esto (pt) se funden (bordes dobles).
const CLUSTER: f32 = 2.5;
/// Lado mínimo de una celda (pt).
const MIN_CELL: f32 = 2.0;
/// Proporción mínima de celdas con texto.
const MIN_TEXT_SHARE: f32 = 0.1;
/// Grueso máximo (pt) de un relleno para tratarlo como línea.
const MAX_RULE_THICK: f32 = 3.0;
/// Columnas que admite una tabla de Word.
const MAX_GRID_COLS: usize = 63;
/// Alto máximo (parte de la página) de un recuadro de una celda que cuenta como tabla.
const MAX_SINGLE_CELL_SHARE: f32 = 0.5;
/// Longitud mínima (pt) de un segmento.
const MIN_LEN: f32 = 2.0;
/// Fracción del lado de una posición que un segmento debe cubrir para ser su borde.
const COVER: f32 = 0.5;
/// Tolerancia (pt) para que un tramo de polilínea sea horizontal o vertical.
const AXIS_TOL: f32 = 0.5;
/// Una palabra cruza un borde si este pasa a más de esto (pt) de sus dos lados.
const CROSS_MARGIN: f32 = 1.0;

/// Resultado de [`grid_tables`].
#[derive(Debug, Clone, Default)]
pub struct GridResult {
    /// Tablas de rejilla real (con `borders` y `exact_rows`).
    pub tables: Vec<Table>,
    /// Líneas de escritura fuera de las tablas.
    pub rules: Vec<RuleLine>,
    /// Caminos que no son rejilla: casillas y otras formas, y los trazos de las regiones que no
    /// pasaron la validación.
    pub shapes: Vec<PathObj>,
    /// Las líneas que quedan fuera de las tablas, en su orden: enteras o, si parte de sus
    /// palabras ha ido a una tabla, con el resto.
    pub rest: Vec<Line>,
}

/// Segmento horizontal (`c` = y; `a..b` en x) o vertical (`c` = x; `a..b` en y).
#[derive(Debug, Clone, PartialEq)]
struct Seg {
    horiz: bool,
    c: f32,
    a: f32,
    b: f32,
    width: f32,
    color: Rgba,
    /// Caminos de los que sale.
    src: Vec<usize>,
}

impl Seg {
    fn touches(&self, o: &Seg) -> bool {
        if self.horiz == o.horiz {
            return false;
        }
        (o.a - TOUCH..=o.b + TOUCH).contains(&self.c)
            && (self.a - TOUCH..=self.b + TOUCH).contains(&o.c)
    }

    fn border(&self) -> Border {
        Some((self.width, self.color))
    }
}

fn is_white(c: Rgba) -> bool {
    c.0 >= 250 && c.1 >= 250 && c.2 >= 250
}

/// Paso 1: segmentos de los caminos, cosidos.
fn segments(paths: &[PathObj]) -> Vec<Seg> {
    let mut out = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let b = p.bbox;
        let thin = b.width().min(b.height()) <= MAX_RULE_THICK;
        let color = match p.kind {
            PathKind::Line => p.stroke.or(p.fill),
            PathKind::FilledRect if thin => p.fill,
            PathKind::Polyline => p.stroke,
            _ => None,
        };
        let Some(color) = color.filter(|c| c.3 > 0 && !is_white(*c)) else {
            continue;
        };
        let width = if p.stroke.is_some() && p.stroke_width > 0.0 {
            p.stroke_width
        } else {
            b.width().min(b.height())
        };
        if p.kind == PathKind::Polyline {
            for &(x0, y0, x1, y1) in &p.segments {
                let (horiz, c, a, z) = if (y1 - y0).abs() <= AXIS_TOL {
                    (true, (y0 + y1) / 2.0, x0.min(x1), x0.max(x1))
                } else if (x1 - x0).abs() <= AXIS_TOL {
                    (false, (x0 + x1) / 2.0, y0.min(y1), y0.max(y1))
                } else {
                    continue;
                };
                if z - a >= MIN_LEN {
                    out.push(Seg {
                        horiz,
                        c,
                        a,
                        b: z,
                        width,
                        color,
                        src: vec![i],
                    });
                }
            }
            continue;
        }
        let horiz = b.width() >= b.height();
        let seg = if horiz {
            Seg {
                horiz,
                c: (b.y0 + b.y1) / 2.0,
                a: b.x0,
                b: b.x1,
                width,
                color,
                src: vec![i],
            }
        } else {
            Seg {
                horiz,
                c: (b.x0 + b.x1) / 2.0,
                a: b.y0,
                b: b.y1,
                width,
                color,
                src: vec![i],
            }
        };
        if seg.b - seg.a >= MIN_LEN {
            out.push(seg);
        }
    }
    stitch(out)
}

/// Funde segmentos paralelos en la misma línea que se solapan o se quedan a ≤ [`TOUCH`].
fn stitch(mut segs: Vec<Seg>) -> Vec<Seg> {
    segs.sort_by(|p, q| {
        (p.horiz, p.c, p.a)
            .partial_cmp(&(q.horiz, q.c, q.a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out: Vec<Seg> = Vec::with_capacity(segs.len());
    for s in segs {
        let hit = out.iter_mut().rev().take(64).find(|o| {
            o.horiz == s.horiz
                && (o.c - s.c).abs() <= SAME_LINE
                && s.a <= o.b + TOUCH
                && o.a <= s.b + TOUCH
        });
        match hit {
            Some(o) => {
                o.a = o.a.min(s.a);
                o.b = o.b.max(s.b);
                o.width = o.width.max(s.width);
                o.src.extend(s.src);
            }
            None => out.push(s),
        }
    }
    out
}

/// Paso 2: `true` en los bordes de celda (tocan o cruzan un perpendicular).
fn classify(segs: &[Seg]) -> Vec<bool> {
    segs.iter()
        .map(|s| segs.iter().any(|o| s.touches(o)))
        .collect()
}

/// Paso 3: grupos de índices de bordes conectados.
fn regions(segs: &[Seg], border: &[bool]) -> Vec<Vec<usize>> {
    let n = segs.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for i in 0..n {
        if !border[i] {
            continue;
        }
        for j in i + 1..n {
            if border[j] && segs[i].touches(&segs[j]) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for i in (0..n).filter(|&i| border[i]) {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    groups.into_values().collect()
}

/// Posiciones agrupadas (media de cada grupo de valores a ≤ [`CLUSTER`]).
fn cluster(mut v: Vec<f32>) -> Vec<f32> {
    v.sort_by(f32::total_cmp);
    let mut out: Vec<(f32, usize)> = Vec::new();
    for x in v {
        match out.last_mut() {
            Some((sum, n)) if x - *sum / *n as f32 <= CLUSTER => {
                *sum += x;
                *n += 1;
            }
            _ => out.push((x, 1)),
        }
    }
    out.into_iter().map(|(s, n)| s / n as f32).collect()
}

/// Rejilla de una región: posiciones, celdas combinadas y su texto.
struct Grid<'a> {
    segs: Vec<&'a Seg>,
    xs: Vec<f32>,
    ys: Vec<f32>,
}

impl Grid<'_> {
    fn rows(&self) -> usize {
        self.ys.len() - 1
    }

    fn cols(&self) -> usize {
        self.xs.len() - 1
    }

    fn rect(&self) -> Rect {
        Rect {
            x0: self.xs[0],
            y0: self.ys[0],
            x1: self.xs[self.cols()],
            y1: self.ys[self.rows()],
        }
    }

    /// Segmento que cubre el lado entre `lo` y `hi` de la línea `at` (horizontal o vertical).
    fn cover(&self, horiz: bool, at: f32, lo: f32, hi: f32) -> Option<&Seg> {
        let need = COVER * (hi - lo);
        self.segs.iter().copied().find(|s| {
            s.horiz == horiz && (s.c - at).abs() <= CLUSTER && s.b.min(hi) - s.a.max(lo) >= need
        })
    }

    /// Borde vertical en `xs[c]` a la altura de la fila `r`.
    fn v_edge(&self, c: usize, r: usize) -> Option<&Seg> {
        self.cover(false, self.xs[c], self.ys[r], self.ys[r + 1])
    }

    /// Borde horizontal en `ys[r]` a lo ancho de la columna `c`.
    fn h_edge(&self, r: usize, c: usize) -> Option<&Seg> {
        self.cover(true, self.ys[r], self.xs[c], self.xs[c + 1])
    }

    fn col_of(&self, x: f32) -> Option<usize> {
        (0..self.cols()).find(|&c| x >= self.xs[c] && x < self.xs[c + 1])
    }

    fn row_of(&self, y: f32) -> Option<usize> {
        (0..self.rows()).find(|&r| y >= self.ys[r] && y < self.ys[r + 1])
    }
}

/// Palabras de una celda con el índice de su línea.
type CellWords = Vec<(usize, Word)>;

/// Palabras por celda y las tomadas, como (línea, palabra).
type Assigned = (Vec<CellWords>, Vec<(usize, usize)>);

/// Celda combinada: filas `r0..=r1`, columnas `c0..=c1`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span4 {
    r0: usize,
    c0: usize,
    r1: usize,
    c1: usize,
}

/// Paso 4: celdas combinadas (posiciones vecinas sin línea entre ellas), cada una rectangular;
/// una componente que no lo es se parte por filas.
fn cells(g: &Grid<'_>) -> Vec<Span4> {
    let (rows, cols) = (g.rows(), g.cols());
    let n = rows * cols;
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let join = |p: &mut Vec<usize>, a: usize, b: usize| {
        let (x, y) = (find(p, a), find(p, b));
        p[x] = y;
    };
    for r in 0..rows {
        for c in 1..cols {
            if g.v_edge(c, r).is_none() {
                join(&mut parent, r * cols + c - 1, r * cols + c);
            }
        }
    }
    for r in 1..rows {
        for c in 0..cols {
            if g.h_edge(r, c).is_none() {
                join(&mut parent, (r - 1) * cols + c, r * cols + c);
            }
        }
    }
    let mut comps: std::collections::BTreeMap<usize, Vec<(usize, usize)>> = Default::default();
    for r in 0..rows {
        for c in 0..cols {
            let root = find(&mut parent, r * cols + c);
            comps.entry(root).or_default().push((r, c));
        }
    }
    let mut out = Vec::new();
    for members in comps.into_values() {
        let r0 = members.iter().map(|m| m.0).min().unwrap_or(0);
        let r1 = members.iter().map(|m| m.0).max().unwrap_or(0);
        let c0 = members.iter().map(|m| m.1).min().unwrap_or(0);
        let c1 = members.iter().map(|m| m.1).max().unwrap_or(0);
        if members.len() == (r1 - r0 + 1) * (c1 - c0 + 1) {
            out.push(Span4 { r0, c0, r1, c1 });
            continue;
        }
        // No rectangular: tramos seguidos de cada fila.
        let mut by_row: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
        for (r, c) in members {
            by_row.entry(r).or_default().push(c);
        }
        for (r, mut cs) in by_row {
            cs.sort_unstable();
            let mut start = cs[0];
            for w in cs.windows(2) {
                if w[1] != w[0] + 1 {
                    out.push(Span4 {
                        r0: r,
                        c0: start,
                        r1: r,
                        c1: w[0],
                    });
                    start = w[1];
                }
            }
            out.push(Span4 {
                r0: r,
                c0: start,
                r1: r,
                c1: cs[cs.len() - 1],
            });
        }
    }
    out.sort_by_key(|s| (s.r0, s.c0));
    out
}

/// Palabras de la región por celda y las tomadas (línea, palabra), o `None` si alguna palabra
/// cruza un borde, de dentro o del contorno (paso 5, la parte del texto). Las palabras de fuera
/// de la región se quedan en su línea.
fn assign_words(g: &Grid<'_>, spans: &[Span4], lines: &[Line]) -> Option<Assigned> {
    let area = g.rect();
    let mut owner = vec![usize::MAX; g.rows() * g.cols()];
    for (k, s) in spans.iter().enumerate() {
        for r in s.r0..=s.r1 {
            for c in s.c0..=s.c1 {
                owner[r * g.cols() + c] = k;
            }
        }
    }
    let mut per_cell: Vec<CellWords> = vec![Vec::new(); spans.len()];
    let mut used = Vec::new();
    for (li, l) in lines.iter().enumerate() {
        if !l.bbox.intersects(&area) {
            continue;
        }
        for (wi, w) in l.words.iter().enumerate() {
            let (cx, cy) = ((w.bbox.x0 + w.bbox.x1) / 2.0, (w.bbox.y0 + w.bbox.y1) / 2.0);
            let Some(r) = g.row_of(cy) else {
                continue;
            };
            // Un borde vertical (también los del contorno) que atraviesa la palabra.
            let crosses = (0..=g.cols()).any(|k| {
                let x = g.xs[k];
                x > w.bbox.x0 + CROSS_MARGIN
                    && x < w.bbox.x1 - CROSS_MARGIN
                    && g.v_edge(k, r).is_some()
            });
            if crosses {
                return None;
            }
            let Some(c) = g.col_of(cx) else {
                continue;
            };
            let k = owner[r * g.cols() + c];
            per_cell.get_mut(k)?.push((li, w.clone()));
            used.push((li, wi));
        }
    }
    for words in &mut per_cell {
        words.sort_by(|(la, a), (lb, b)| {
            (lines[*la].baseline, a.bbox.x0)
                .partial_cmp(&(lines[*lb].baseline, b.bbox.x0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    Some((per_cell, used))
}

/// Paso 5, la parte de la forma: columnas que Word admite, ningún recuadro suelto de más de
/// media página (un marco de página es una forma, no una tabla que se trague el texto), celdas
/// con lado ≥ [`MIN_CELL`] y ≥ 10 % con texto.
fn validate(g: &Grid<'_>, spans: &[Span4], per_cell: &[CellWords], page: Rect) -> bool {
    let frame =
        spans.len() < 2 && g.ys[g.ys.len() - 1] - g.ys[0] > MAX_SINGLE_CELL_SHARE * page.height();
    if frame || g.xs.len().saturating_sub(1) > MAX_GRID_COLS {
        return false;
    }
    let degenerate = spans
        .iter()
        .any(|s| g.xs[s.c1 + 1] - g.xs[s.c0] < MIN_CELL || g.ys[s.r1 + 1] - g.ys[s.r0] < MIN_CELL);
    let with_text = per_cell.iter().filter(|w| !w.is_empty()).count();
    !degenerate && with_text as f32 >= MIN_TEXT_SHARE * spans.len() as f32
}

/// Borde de un lado: el del segmento que cubre la mayoría de sus tramos.
fn side(edges: impl Iterator<Item = Border>) -> Border {
    let all: Vec<Border> = edges.collect();
    let hits: Vec<(f32, Rgba)> = all.iter().filter_map(|b| *b).collect();
    (hits.len() * 2 > all.len()).then(|| hits[0])
}

/// Tablas de rejilla real de una página (ver el módulo).
#[must_use]
pub fn grid_tables(lines: &[Line], paths: &[PathObj], page: Rect) -> GridResult {
    let segs = segments(paths);
    let border = classify(&segs);
    let fills: Vec<&PathObj> = paths
        .iter()
        .filter(|p| {
            p.kind == PathKind::FilledRect
                && p.fill.is_some()
                && p.bbox.width().min(p.bbox.height()) > MAX_RULE_THICK
                && p.bbox.width() * p.bbox.height() < 0.9 * page.width() * page.height()
        })
        .collect();
    let mut res = GridResult::default();
    let mut rejected: Vec<usize> = Vec::new();
    let mut taken: Vec<Vec<bool>> = lines.iter().map(|l| vec![false; l.words.len()]).collect();
    for group in regions(&segs, &border) {
        let members: Vec<&Seg> = group.iter().map(|&i| &segs[i]).collect();
        let xs = cluster(members.iter().filter(|s| !s.horiz).map(|s| s.c).collect());
        let ys = cluster(members.iter().filter(|s| s.horiz).map(|s| s.c).collect());
        let src = || members.iter().flat_map(|s| s.src.iter().copied());
        if xs.len() < 2 || ys.len() < 2 {
            rejected.extend(src());
            continue;
        }
        let g = Grid {
            segs: members.clone(),
            xs,
            ys,
        };
        let spans = cells(&g);
        let Some((per_cell, used)) = assign_words(&g, &spans, lines) else {
            rejected.extend(src());
            continue;
        };
        if !validate(&g, &spans, &per_cell, page) || used.iter().any(|&(l, w)| taken[l][w]) {
            rejected.extend(src());
            continue;
        }
        let mut borders: Vec<CellBorders> = spans
            .iter()
            .map(|s| CellBorders {
                top: side((s.c0..=s.c1).map(|c| g.h_edge(s.r0, c).and_then(Seg::border))),
                bottom: side((s.c0..=s.c1).map(|c| g.h_edge(s.r1 + 1, c).and_then(Seg::border))),
                left: side((s.r0..=s.r1).map(|r| g.v_edge(s.c0, r).and_then(Seg::border))),
                right: side((s.r0..=s.r1).map(|r| g.v_edge(s.c1 + 1, r).and_then(Seg::border))),
            })
            .collect();
        let rect = g.rect();
        // Líneas de escritura dentro de la región: borde inferior de su celda.
        for (s, _) in segs.iter().zip(&border).filter(|(s, b)| !**b && s.horiz) {
            let mid = (s.a + s.b) / 2.0;
            if let (Some(r), Some(c)) = (g.row_of(s.c), g.col_of(mid))
                && let Some(k) = spans
                    .iter()
                    .position(|p| (p.r0..=p.r1).contains(&r) && (p.c0..=p.c1).contains(&c))
                && let Some(b) = borders.get_mut(k)
                && b.bottom.is_none()
            {
                b.bottom = s.border();
            }
        }
        let cells_out = spans
            .iter()
            .zip(&per_cell)
            .map(|(s, words)| {
                let r = Rect {
                    x0: g.xs[s.c0],
                    y0: g.ys[s.r0],
                    x1: g.xs[s.c1 + 1],
                    y1: g.ys[s.r1 + 1],
                };
                make_cell(
                    s.r0,
                    s.c0,
                    s.r1 - s.r0 + 1,
                    s.c1 - s.c0 + 1,
                    r,
                    words,
                    &fills,
                )
            })
            .collect();
        let mut t = Table::new(
            TableKind::Ruled,
            rect,
            g.xs.clone(),
            g.ys.clone(),
            cells_out,
        );
        t.borders = std::mem::take(&mut borders);
        t.exact_rows = true;
        for &(l, w) in &used {
            taken[l][w] = true;
        }
        res.tables.push(t);
    }
    res.rest = lines
        .iter()
        .zip(&taken)
        .filter_map(|(l, t)| {
            if !t.contains(&true) {
                return Some(l.clone());
            }
            let words: Vec<Word> = l
                .words
                .iter()
                .zip(t)
                .filter(|(_, t)| !**t)
                .map(|(w, _)| w.clone())
                .collect();
            Line::from_words(words, l.baseline)
        })
        .collect();
    // Líneas de escritura fuera de las tablas.
    for (s, _) in segs.iter().zip(&border).filter(|(s, b)| !**b && s.horiz) {
        let mid = (s.a + s.b) / 2.0;
        let inside = res
            .tables
            .iter()
            .any(|t| mid >= t.bbox.x0 && mid <= t.bbox.x1 && s.c >= t.bbox.y0 && s.c <= t.bbox.y1);
        if !inside {
            res.rules.push(RuleLine {
                x0: s.a,
                x1: s.b,
                y: s.c,
                width: s.width,
                color: s.color,
            });
        }
    }
    rejected.sort_unstable();
    rejected.dedup();
    res.shapes = paths
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            let thick = p.bbox.width().min(p.bbox.height()) > MAX_RULE_THICK;
            matches!(p.kind, PathKind::RoundedRect | PathKind::Other)
                || (p.kind == PathKind::FilledRect && thick)
                || rejected.binary_search(i).is_ok()
        })
        .map(|(_, p)| p.clone())
        .collect();
    res
}

#[cfg(test)]
mod tests {
    use super::{CLUSTER, Seg, cluster, stitch};
    use sp_pdf::Rgba;

    fn h(c: f32, a: f32, b: f32) -> Seg {
        Seg {
            horiz: true,
            c,
            a,
            b,
            width: 0.5,
            color: Rgba(0, 0, 0, 255),
            src: vec![0],
        }
    }

    #[test]
    fn stitch_joins_duplicates_and_small_gaps_only() {
        let out = stitch(vec![
            h(10.0, 0.0, 50.0),
            h(10.3, 0.0, 50.0),
            h(10.0, 51.5, 80.0),
            h(10.0, 90.0, 100.0),
        ]);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!((out[0].a, out[0].b), (0.0, 80.0));
    }

    #[test]
    fn cluster_merges_double_borders() {
        assert_eq!(cluster(vec![10.0, 11.0, 50.0]).len(), 2);
        assert_eq!(cluster(vec![10.0, 10.0 + CLUSTER + 0.5]).len(), 2);
    }
}
