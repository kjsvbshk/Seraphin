//! Detección de tablas: regladas (rellenos y filetes) y por alineación de columnas.
//!
//! Dos estrategias, y se queda la que da más celdas con contenido:
//!
//! - **Reglada.** Los `FilledRect` y `Line` que se tocan forman una rejilla; sus bordes, agrupados
//!   a ±[`EDGE_TOL`] pt, son las aristas de columnas y filas (en el `_xls` las aristas de columna
//!   salen de los rectángulos de la cabecera, ruling P10). Las filas de texto que siguen debajo
//!   con las mismas columnas (filas sin relleno, el «Total») extienden la tabla.
//! - **Por alineación.** Columnas = huecos verticales (≥ 1 em entre palabras) comunes a ≥ 3 líneas
//!   consecutivas; filas = líneas base, uniendo a la fila anterior las líneas que no empiezan en
//!   la primera columna.
//!
//! En ambas, las filas de una tabla reglada las da la geometría, no las líneas base: el texto de
//! varias líneas dentro de una celda es una sola celda (líneas unidas con `'\n'`). Cada **glifo**
//! va a la columna donde cae su centro x: una palabra que desborda sobre la columna vecina se
//! parte en la arista.

use sp_pdf::{PathKind, PathObj, Rect, Rgba};

use crate::geom::union_all;
use crate::{Align, CellValue, Line, Span, Word, parse_cell_value};

/// Tolerancia (pt) para agrupar aristas y para decidir que dos trazos se tocan. Mayor que los
/// solapes de 0,22–0,75 pt entre celdas vecinas del corpus y menor que la celda más estrecha.
const EDGE_TOL: f32 = 1.5;
/// Un relleno que cubre más de esta fracción de la página es fondo, no celda.
const BACKGROUND_AREA: f32 = 0.5;
/// Un canal ≥ este valor en los tres colores es blanco. Solo se ignoran los **filetes** blancos:
/// separadores sobre papel blanco, que no aportan aristas (las dan los rellenos que separan) y en
/// blanco sobre blanco no se ven. Los rellenos blancos sí cuentan (celdas de Word).
const WHITE: u8 = 250;
/// Holgura (pt) para decidir que un relleno cubre a otro del mismo color (repintado).
const REPAINT_SLACK: f32 = 0.5;
/// Tope de trazos candidatos por página para la estrategia reglada; por encima (dibujos,
/// gráficos vectoriales densos) se omite y queda solo la alineación.
const MAX_RULED_ELEMS: usize = 5_000;
/// Rellenos de varias celdas que se miran como mucho al buscar celdas combinadas (cada uno se
/// compara con todos los trazos de la rejilla, sin poder cancelar a medias).
const MAX_MERGE_RECTS: usize = 500;
/// Una rejilla con más celdas que esto solo se acepta si además tiene ≥ [`MIN_FILLED_SHARE`] de
/// celdas con texto (papel milimetrado o tramas con unas pocas etiquetas no son tablas).
const MAX_GRID_CELLS: usize = 2_000;
/// Fracción mínima de celdas con texto de una tabla reglada.
const MIN_FILLED_SHARE: f32 = 0.1;
/// Solape vertical máximo (en alturas de línea) entre dos líneas consecutivas de una corrida
/// por alineación (líneas centradas en vertical dentro de su celda se solapan algo).
const MAX_ROW_OVERLAP_LINES: f32 = 0.5;
/// Líneas de continuación que se miran por delante al coser una línea de una pieza.
const STITCH_LOOKAHEAD: usize = 3;
/// Fracción de caracteres en letra monoespaciada a partir de la cual una corrida por alineación
/// es un listado de código, no una tabla.
const MONO_SHARE: f32 = 0.5;
/// Familias monoespaciadas (en minúsculas, por subcadena del nombre de fuente). «mono» va aparte
/// ([`is_mono_font`]): solo como palabra o sufijo de familia, para no confundir «Monotype».
const MONO_FONTS: [&str; 4] = ["courier", "consolas", "menlo", "inconsolata"];
/// Holgura de centrado de una celda: esta fracción del margen libre total (mínimo
/// [`ALIGN_TOL`]).
const CENTER_TOL_SHARE: f32 = 0.15;
/// Hueco mínimo entre palabras (en em) que separa columnas en la estrategia por alineación.
const COL_GAP_EM: f32 = 1.0;
/// Ancho mínimo (en em) del hueco común que sobrevive a todas las filas.
const MIN_COMMON_GAP_EM: f32 = 0.5;
/// Hueco vertical máximo entre filas por alineación, en alturas de línea.
const ROW_GAP_LINES: f32 = 1.5;
/// Filas mínimas de una tabla por alineación (huecos comunes a ≥ 3 líneas consecutivas).
const MIN_ALIGN_ROWS: usize = 3;
/// Hueco vertical máximo (en alturas de línea) entre una tabla reglada y la fila de texto que la
/// extiende hacia abajo.
const EXT_GAP_LINES: f32 = 1.0;
/// Hueco vertical máximo (en alturas de línea) de una línea de continuación en la extensión.
const CONT_GAP_LINES: f32 = 0.5;
/// Una tabla por alineación sin columna numérica solo vale si sus celdas tienen de media ≤ este
/// número de palabras: dos columnas de prosa no son una tabla. Etiquetas de tabla («Hallazgos
/// brutos detectados») rondan 1–4 palabras; media línea de prosa son ≥ 5.
const MAX_MEAN_WORDS: f32 = 3.0;
/// Fracción de celdas numéricas para que una columna cuente como numérica: la mayoría, para que
/// un número suelto en una columna de prosa no la convierta en tabla.
const NUMERIC_SHARE: f32 = 0.5;
/// Holgura mínima (pt) para decidir la alineación de una celda.
const ALIGN_TOL: f32 = 1.5;

/// Celda de una tabla. Una celda combinada aparece una sola vez, en su esquina superior
/// izquierda (`row`, `col`), con `rowspan`/`colspan` > 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
    pub rowspan: usize,
    pub colspan: usize,
    /// Texto: palabras de una línea separadas por un espacio, líneas unidas con `'\n'`.
    pub text: String,
    /// Tramos de las palabras de la celda en orden de lectura (sin los separadores).
    pub spans: Vec<Span>,
    /// Relleno que contiene el centro de la celda (el último pintado).
    pub fill: Option<Rgba>,
    pub align: Align,
    pub value: CellValue,
}

/// Estrategia que dio la tabla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    /// Rejilla de rellenos y filetes (aristas exactas).
    Ruled,
    /// Columnas por alineación del texto, sin rejilla (más frágil: los consumidores pueden
    /// preferir tratarla como texto).
    Aligned,
}

/// Borde de un lado de una celda: grosor (pt) y color.
pub type Border = Option<(f32, Rgba)>;

/// Bordes de una celda tal como están trazados en el PDF (solo tablas de rejilla real).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CellBorders {
    pub top: Border,
    pub right: Border,
    pub bottom: Border,
    pub left: Border,
}

/// Tabla detectada en una página.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub bbox: Rect,
    pub kind: TableKind,
    /// `cols() + 1` aristas, de izquierda a derecha.
    pub col_edges: Vec<f32>,
    /// `rows() + 1` aristas, de arriba abajo.
    pub row_edges: Vec<f32>,
    /// Por filas; una por posición salvo las cubiertas por una celda combinada.
    pub cells: Vec<Cell>,
    /// Bordes de cada celda de `cells` (mismo orden) en las tablas de rejilla real de la ruta de
    /// Word (`grid_tables`); vacío en el resto (los escritores ponen sus bordes de siempre).
    pub borders: Vec<CellBorders>,
    /// Las alturas de fila son las del PDF y no deben crecer (formularios).
    pub exact_rows: bool,
    /// Índice en `cells` de la celda que cubre cada posición (`r * cols + c`). Si alguien edita
    /// `cells` a mano y deja de cuadrar, [`Table::cell`] busca linealmente.
    slots: Vec<Option<usize>>,
}

fn covers_pos(x: &Cell, r: usize, c: usize) -> bool {
    (x.row..x.row + x.rowspan).contains(&r) && (x.col..x.col + x.colspan).contains(&c)
}

impl Table {
    /// Construye la tabla y su índice de posiciones.
    #[must_use]
    pub fn new(
        kind: TableKind,
        bbox: Rect,
        col_edges: Vec<f32>,
        row_edges: Vec<f32>,
        cells: Vec<Cell>,
    ) -> Table {
        let cols = col_edges.len().saturating_sub(1);
        let rows = row_edges.len().saturating_sub(1);
        let mut slots = vec![None; rows * cols];
        for (i, x) in cells.iter().enumerate() {
            for r in x.row..(x.row + x.rowspan).min(rows) {
                for c in x.col..(x.col + x.colspan).min(cols) {
                    slots[r * cols + c] = Some(i);
                }
            }
        }
        Table {
            bbox,
            kind,
            col_edges,
            row_edges,
            cells,
            borders: Vec::new(),
            exact_rows: false,
            slots,
        }
    }

    #[must_use]
    pub fn rows(&self) -> usize {
        self.row_edges.len().saturating_sub(1)
    }

    #[must_use]
    pub fn cols(&self) -> usize {
        self.col_edges.len().saturating_sub(1)
    }

    /// Celda que cubre la posición (`r`, `c`): la propia o la combinada que la incluye.
    #[must_use]
    pub fn cell(&self, r: usize, c: usize) -> Option<&Cell> {
        if r >= self.rows() || c >= self.cols() {
            return None;
        }
        let indexed = self
            .slots
            .get(r * self.cols() + c)
            .copied()
            .flatten()
            .and_then(|i| self.cells.get(i))
            .filter(|x| covers_pos(x, r, c));
        indexed.or_else(|| self.cells.iter().find(|x| covers_pos(x, r, c)))
    }

    /// Caja de la celda según las aristas.
    fn cell_rect(&self, c: &Cell) -> Rect {
        let edge = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(0.0);
        Rect {
            x0: edge(&self.col_edges, c.col),
            y0: edge(&self.row_edges, c.row),
            x1: edge(&self.col_edges, c.col + c.colspan),
            y1: edge(&self.row_edges, c.row + c.rowspan),
        }
    }

    fn filled_cells(&self) -> usize {
        self.cells.iter().filter(|c| !c.text.is_empty()).count()
    }

    /// Hay texto en al menos 2 filas y 2 columnas (una banda decorativa con un título no es
    /// una tabla).
    fn is_substantive(&self) -> bool {
        let filled = || self.cells.iter().filter(|c| !c.text.is_empty());
        let distinct = |mut v: Vec<usize>| {
            v.sort_unstable();
            v.dedup();
            v.len()
        };
        distinct(filled().map(|c| c.row).collect()) >= 2
            && distinct(filled().map(|c| c.col).collect()) >= 2
    }
}

/// Detecta las tablas de una página y devuelve también las líneas que quedan fuera.
///
/// `lines` en orden de arriba abajo (como las da [`crate::lines`]); `paths` en orden de pintado;
/// `page` = caja de la página (para descartar rellenos de fondo). Una línea que solo en parte
/// cae en una tabla (otra columna de texto a la misma altura) vuelve con las palabras de fuera.
#[must_use]
pub fn detect_tables(lines: &[Line], paths: &[PathObj], page: Rect) -> (Vec<Table>, Vec<Line>) {
    let original: Vec<Option<Line>> = lines.iter().cloned().map(Some).collect();
    let all: Vec<usize> = (0..lines.len()).collect();
    let mut ruled: Vec<(Spec, usize)> = ruled_specs(lines, paths, page)
        .into_iter()
        .filter_map(|s| {
            let t = assemble(&s, &original, paths, page).0;
            let filled = t.filled_cells();
            let dense = filled as f32 >= MIN_FILLED_SHARE * t.cells.len() as f32;
            (t.is_substantive() && dense).then_some((s, filled))
        })
        .collect();
    let mut kept_aligned: Vec<Spec> = Vec::new();
    for spec in aligned_specs(&original, &all) {
        let table = assemble(&spec, &original, paths, page).0;
        let bbox = spec.bbox();
        let rivals: Vec<usize> = (0..ruled.len())
            .filter(|&i| ruled[i].0.bbox().intersects(&bbox))
            .collect();
        let rival_score: usize = rivals.iter().map(|&i| ruled[i].1).sum();
        // Celdas coherentes por alineación: con texto y fuera de toda rejilla rival (dentro de
        // una, una fila por línea base parte las celdas de varias líneas que la rejilla une).
        let score = table
            .cells
            .iter()
            .filter(|c| !c.text.is_empty())
            .filter(|c| {
                let (cx, cy) = centre(&table.cell_rect(c));
                !rivals.iter().any(|&i| contains(&ruled[i].0.bbox(), cx, cy))
            })
            .count();
        // A igualdad gana la reglada (sus aristas son exactas y lleva rellenos).
        if rivals.is_empty() || score > rival_score {
            for i in rivals.into_iter().rev() {
                ruled.remove(i);
            }
            kept_aligned.push(spec);
        }
    }

    let mut current = original;
    let mut tables: Vec<Table> = Vec::new();
    for spec in ruled.into_iter().map(|(s, _)| s).chain(kept_aligned) {
        tables.push(commit(&spec, &mut current, paths, page));
    }
    // Segunda pasada por alineación con lo que queda fuera de las tablas ya aceptadas (p. ej.
    // una corrida descartada por solaparse con una reglada que tenía más filas debajo).
    let rest: Vec<usize> = (0..current.len())
        .filter(|&i| {
            current[i].as_ref().is_some_and(|l| {
                let (cx, cy) = centre(&l.bbox);
                !tables.iter().any(|t| contains(&t.bbox, cx, cy))
            })
        })
        .collect();
    for spec in aligned_specs(&current, &rest) {
        tables.push(commit(&spec, &mut current, paths, page));
    }

    tables.sort_by(|a, b| {
        a.bbox
            .y0
            .total_cmp(&b.bbox.y0)
            .then(a.bbox.x0.total_cmp(&b.bbox.x0))
    });
    (tables, current.into_iter().flatten().collect())
}

// ---------- especificación de una tabla ----------

/// Celda combinada: filas `r0..r1`, columnas `c0..c1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Merge {
    r0: usize,
    r1: usize,
    c0: usize,
    c1: usize,
}

/// Aristas + qué línea va a qué fila, antes de repartir glifos.
#[derive(Debug, Clone)]
struct Spec {
    kind: TableKind,
    col_edges: Vec<f32>,
    row_edges: Vec<f32>,
    merges: Vec<Merge>,
    /// (fila, índice de línea).
    rows: Vec<(usize, usize)>,
}

impl Spec {
    fn bbox(&self) -> Rect {
        Rect {
            x0: self.col_edges.first().copied().unwrap_or(0.0),
            y0: self.row_edges.first().copied().unwrap_or(0.0),
            x1: self.col_edges.last().copied().unwrap_or(0.0),
            y1: self.row_edges.last().copied().unwrap_or(0.0),
        }
    }
}

fn centre(r: &Rect) -> (f32, f32) {
    ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
}

fn contains(r: &Rect, x: f32, y: f32) -> bool {
    r.x0 <= x && x <= r.x1 && r.y0 <= y && y <= r.y1
}

/// Columna de `x` entre las aristas (con [`EDGE_TOL`] de holgura en los extremos).
fn slot_of(edges: &[f32], x: f32) -> Option<usize> {
    let (first, last) = (*edges.first()?, *edges.last()?);
    let n = edges.len().checked_sub(1).filter(|&n| n > 0)?;
    if x < first - EDGE_TOL || x > last + EDGE_TOL {
        return None;
    }
    let i = edges.partition_point(|&e| e <= x);
    Some(i.saturating_sub(1).min(n - 1))
}

/// Agrupa valores a menos de [`EDGE_TOL`] del anterior; cada grupo da su media.
fn cluster(mut values: Vec<f32>) -> Vec<f32> {
    values.sort_by(f32::total_cmp);
    let mut out: Vec<(f32, usize, f32)> = Vec::new(); // (suma, n, último)
    for v in values {
        match out.last_mut() {
            Some((sum, n, last)) if v - *last <= EDGE_TOL => {
                *sum += v;
                *n += 1;
                *last = v;
            }
            _ => out.push((v, 1, v)),
        }
    }
    out.into_iter().map(|(s, n, _)| s / n as f32).collect()
}

fn nearest(edges: &[f32], v: f32) -> usize {
    let mut best = 0;
    for (i, e) in edges.iter().enumerate() {
        if (e - v).abs() < (edges[best] - v).abs() {
            best = i;
        }
    }
    best
}

// ---------- estrategia reglada ----------

pub(crate) fn is_white(c: Rgba) -> bool {
    c.0 >= WHITE && c.1 >= WHITE && c.2 >= WHITE
}

fn is_vertical(r: &Rect) -> bool {
    r.height() > r.width()
}

/// `inner` cabe en el interior de `outer` (con margen) en ambos ejes: un fondo, no un vecino.
fn inside(outer: &Rect, inner: &Rect) -> bool {
    inner.x0 >= outer.x0 + EDGE_TOL
        && inner.x1 <= outer.x1 - EDGE_TOL
        && inner.y0 >= outer.y0 + EDGE_TOL
        && inner.y1 <= outer.y1 - EDGE_TOL
}

/// `outer` cubre a `inner` (con [`REPAINT_SLACK`] de holgura).
fn covers(outer: &Rect, inner: &Rect) -> bool {
    inner.x0 >= outer.x0 - REPAINT_SLACK
        && inner.x1 <= outer.x1 + REPAINT_SLACK
        && inner.y0 >= outer.y0 - REPAINT_SLACK
        && inner.y1 <= outer.y1 + REPAINT_SLACK
}

/// `inner` ocupa toda la altura de `outer` y es más estrecho: una celda pintada sobre una banda
/// del mismo color, que sí marca aristas de columna (no un repintado del área de texto).
fn is_column_subdivision(outer: &Rect, inner: &Rect) -> bool {
    (inner.y0 - outer.y0).abs() <= REPAINT_SLACK
        && (inner.y1 - outer.y1).abs() <= REPAINT_SLACK
        && inner.width() < outer.width() - EDGE_TOL
}

/// Índices ordenados por `x0` (para los barridos).
fn by_x0(elems: &[&PathObj]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..elems.len()).collect();
    order.sort_by(|&a, &b| elems[a].bbox.x0.total_cmp(&elems[b].bbox.x0));
    order
}

/// Quita los repintados: rellenos cubiertos por otro del mismo color (Word rellena la celda y
/// luego, con el mismo color, el área de texto y las franjas de margen). Se conservan las celdas
/// a toda altura sobre una banda ([`is_column_subdivision`]). Barrido por `x0`: solo se comparan
/// los rellenos cuyo `x0` cae dentro del que cubre.
fn drop_repaints<'a>(elems: &[&'a PathObj]) -> Vec<&'a PathObj> {
    let order = by_x0(elems);
    let mut dropped = vec![false; elems.len()];
    for &i in &order {
        let q = elems[i];
        if q.kind != PathKind::FilledRect {
            continue;
        }
        let from = order.partition_point(|&j| elems[j].bbox.x0 < q.bbox.x0 - REPAINT_SLACK);
        for &j in &order[from..] {
            let p = elems[j];
            if p.bbox.x0 > q.bbox.x1 + REPAINT_SLACK {
                break;
            }
            let repaint = j != i
                && p.kind == PathKind::FilledRect
                && p.fill == q.fill
                && covers(&q.bbox, &p.bbox)
                && (q.bbox != p.bbox || i < j)
                && !is_column_subdivision(&q.bbox, &p.bbox);
            if repaint {
                dropped[j] = true;
            }
        }
    }
    elems
        .iter()
        .zip(dropped)
        .filter(|(_, d)| !d)
        .map(|(p, _)| *p)
        .collect()
}

fn touches(a: &Rect, b: &Rect) -> bool {
    let near = a.x0 - EDGE_TOL <= b.x1
        && b.x0 - EDGE_TOL <= a.x1
        && a.y0 - EDGE_TOL <= b.y1
        && b.y0 - EDGE_TOL <= a.y1;
    near && !inside(a, b) && !inside(b, a)
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Rejillas de rellenos y filetes que se tocan (sin fondos ni blancos), con ≥ 2 columnas.
fn ruled_specs(lines: &[Line], paths: &[PathObj], page: Rect) -> Vec<Spec> {
    let page_area = page.width() * page.height();
    let elems: Vec<&PathObj> = paths
        .iter()
        .filter(|p| {
            let visible = match p.kind {
                PathKind::FilledRect => p.fill.is_some(),
                PathKind::Line => p.fill.or(p.stroke).is_some_and(|c| !is_white(c)),
                PathKind::RoundedRect | PathKind::Polyline | PathKind::Other => false,
            };
            visible && p.bbox.width() * p.bbox.height() <= BACKGROUND_AREA * page_area
        })
        .collect();
    if elems.len() > MAX_RULED_ELEMS {
        tracing::debug!(
            elems = elems.len(),
            max = MAX_RULED_ELEMS,
            "demasiados trazos: se omite la detección de tablas regladas"
        );
        return Vec::new();
    }
    let elems = drop_repaints(&elems);

    // Componentes por contacto, con barrido por x0: tras ordenar, un elemento solo puede tocar
    // a los siguientes mientras su x0 no pase del x1 del actual (+ tolerancia).
    let order = by_x0(&elems);
    let mut parent: Vec<usize> = (0..elems.len()).collect();
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            if elems[j].bbox.x0 - EDGE_TOL > elems[i].bbox.x1 {
                break;
            }
            if touches(&elems[i].bbox, &elems[j].bbox) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut groups: Vec<Vec<&PathObj>> = Vec::new();
    let mut root_slot: Vec<Option<usize>> = vec![None; elems.len()];
    for (i, &elem) in elems.iter().enumerate() {
        let r = find(&mut parent, i);
        let slot = *root_slot[r].get_or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[slot].push(elem);
    }

    groups
        .into_iter()
        .filter(|g| g.len() >= 2)
        .filter_map(|g| grid_spec(&g, lines))
        .collect()
}

fn grid_spec(group: &[&PathObj], lines: &[Line]) -> Option<Spec> {
    // Un filete vertical solo da una arista de columna y uno horizontal solo una de fila: sus
    // extremos no son aristas (Word parte los bordes en tramos a la altura de los márgenes de
    // celda). Los extremos de la rejilla salen de los filetes perpendiculares o de los rellenos.
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut extent: Option<Rect> = None;
    for p in group {
        let b = p.bbox;
        extent = Some(extent.map_or(b, |e| e.union(&b)));
        match p.kind {
            PathKind::Line if is_vertical(&b) => xs.push((b.x0 + b.x1) / 2.0),
            PathKind::Line => ys.push((b.y0 + b.y1) / 2.0),
            _ => {
                xs.extend([b.x0, b.x1]);
                ys.extend([b.y0, b.y1]);
            }
        }
    }
    let extent = extent?;
    xs.extend([extent.x0, extent.x1]);
    ys.extend([extent.y0, extent.y1]);
    let col_edges = cluster(xs);
    let row_edges = cluster(ys);
    if col_edges.len() < 3 || row_edges.len() < 2 {
        return None;
    }
    let mut spec = Spec {
        kind: TableKind::Ruled,
        col_edges,
        row_edges,
        merges: Vec::new(),
        rows: Vec::new(),
    };

    // Filas regladas: cada línea con texto dentro va a la fila de su centro vertical.
    let (top, bottom) = (spec.row_edges[0], *spec.row_edges.last()?);
    for (i, line) in lines.iter().enumerate() {
        let (_, cy) = centre(&line.bbox);
        if cy <= top || cy >= bottom || !has_glyph_inside(line, &spec.col_edges) {
            continue;
        }
        if let Some(r) = slot_of(&spec.row_edges, cy) {
            spec.rows.push((r, i));
        }
    }
    // Una rejilla enorme solo es tabla si está llena: papel milimetrado o tramas con unas pocas
    // etiquetas no. La densidad se estima antes de repartir glifos (y de buscar combinadas).
    let cells = (spec.col_edges.len() - 1) * (spec.row_edges.len() - 1);
    if cells > MAX_GRID_CELLS
        && (occupied_cells(&spec, lines) as f32) < MIN_FILLED_SHARE * cells as f32
    {
        return None;
    }
    spec.merges = merges(group, &spec.col_edges, &spec.row_edges)
        .into_iter()
        .filter(|m| !text_splits_merge(m, &spec, lines))
        .collect();
    extend_down(&mut spec, lines);
    Some(spec)
}

/// Posiciones (fila, columna) distintas con algún glifo de las líneas asignadas a la rejilla.
fn occupied_cells(spec: &Spec, lines: &[Line]) -> usize {
    let mut seen: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    for &(r, li) in &spec.rows {
        let Some(line) = lines.get(li) else { continue };
        for x in line.words.iter().flat_map(glyph_centres) {
            if let Some(c) = slot_of(&spec.col_edges, x) {
                seen.insert((r, c));
            }
        }
    }
    seen.len()
}

/// Dentro de una banda que abarca varias columnas, el texto de alguna línea salta de columna con
/// un hueco de columna (> [`COL_GAP_EM`]) justo donde está la arista: son cabeceras distintas
/// sobre un fondo común, no una celda combinada.
fn text_splits_merge(m: &Merge, spec: &Spec, lines: &[Line]) -> bool {
    if m.c1 - m.c0 < 2 {
        return false;
    }
    let (x0, x1) = (spec.col_edges[m.c0], spec.col_edges[m.c1]);
    spec.rows
        .iter()
        .filter(|(r, _)| (m.r0..m.r1).contains(r))
        .filter_map(|&(_, li)| lines.get(li))
        .any(|line| {
            let ws: Vec<&Word> = line
                .words
                .iter()
                .filter(|w| (x0..=x1).contains(&centre(&w.bbox).0))
                .collect();
            ws.windows(2).any(|p| {
                let col = |w: &Word| slot_of(&spec.col_edges, centre(&w.bbox).0);
                col(p[0]) != col(p[1])
                    && p[1].bbox.x0 - p[0].bbox.x1 > COL_GAP_EM * p[0].size().max(p[1].size())
            })
        })
}

/// Centros x de los glifos de la palabra; si no hay datos por glifo coherentes, el de la caja.
fn glyph_centres(word: &Word) -> Vec<f32> {
    let xs = word.char_x();
    if xs.len() == word.text.chars().count() && !xs.is_empty() {
        xs.iter().map(|&(a, b)| (a + b) / 2.0).collect()
    } else {
        vec![centre(&word.bbox).0]
    }
}

fn has_glyph_inside(line: &Line, edges: &[f32]) -> bool {
    line.words
        .iter()
        .flat_map(glyph_centres)
        .any(|x| slot_of(edges, x).is_some())
}

/// Rellenos que abarcan varias columnas o filas sin una arista propia por dentro → combinadas.
fn merges(group: &[&PathObj], cols: &[f32], rows: &[f32]) -> Vec<Merge> {
    let mut out: Vec<Merge> = Vec::new();
    let spanning = group
        .iter()
        .filter(|p| p.kind == PathKind::FilledRect)
        .filter_map(|p| {
            let b = p.bbox;
            let m = Merge {
                r0: nearest(rows, b.y0),
                r1: nearest(rows, b.y1),
                c0: nearest(cols, b.x0),
                c1: nearest(cols, b.x1),
            };
            let several = m.r1 > m.r0 && m.c1 > m.c0 && (m.r1 - m.r0 > 1 || m.c1 - m.c0 > 1);
            several.then_some((p, m))
        });
    for (p, m) in spanning.take(MAX_MERGE_RECTS) {
        // Una arista interior que otro trazo marca dentro del relleno lo divide: no es combinada
        // (p. ej. una banda de fila cebra cruzada por los filetes verticales).
        let split_x = (m.c0 + 1..m.c1).any(|c| edge_backed(group, p, cols[c], true));
        let split_y = (m.r0 + 1..m.r1).any(|r| edge_backed(group, p, rows[r], false));
        let overlaps = out
            .iter()
            .any(|o| o.r0 < m.r1 && m.r0 < o.r1 && o.c0 < m.c1 && m.c0 < o.c1);
        if !split_x && !split_y && !overlaps {
            out.push(m);
        }
    }
    out
}

/// Algún otro trazo del grupo tiene un borde en `e` (vertical si `vertical`) que se solapa por
/// dentro con el relleno `cell`.
fn edge_backed(group: &[&PathObj], cell: &PathObj, e: f32, vertical: bool) -> bool {
    let c = cell.bbox;
    group.iter().any(|p| {
        if std::ptr::eq(*p, cell) {
            return false;
        }
        let b = p.bbox;
        if vertical {
            let at = (b.x0 - e).abs() <= EDGE_TOL
                || (b.x1 - e).abs() <= EDGE_TOL
                || ((b.x0 + b.x1) / 2.0 - e).abs() <= EDGE_TOL;
            at && b.y1.min(c.y1) - b.y0.max(c.y0) > EDGE_TOL
        } else {
            let at = (b.y0 - e).abs() <= EDGE_TOL
                || (b.y1 - e).abs() <= EDGE_TOL
                || ((b.y0 + b.y1) / 2.0 - e).abs() <= EDGE_TOL;
            at && b.x1.min(c.x1) - b.x0.max(c.x0) > EDGE_TOL
        }
    })
}

/// Extiende la rejilla hacia abajo con las filas de texto que siguen justo debajo usando sus
/// columnas: texto en la primera columna y en al menos otra, ninguna palabra cruzando una arista
/// interior. Una línea con la primera columna vacía y pegada a la fila anterior de la extensión
/// es su continuación.
fn extend_down(spec: &mut Spec, lines: &[Line]) {
    let Some(&bottom) = spec.row_edges.last() else {
        return;
    };
    let (x0, x1) = (spec.col_edges[0], spec.col_edges[spec.col_edges.len() - 1]);
    let inner = &spec.col_edges[1..spec.col_edges.len() - 1];
    let mut last_bottom = bottom;
    let mut ext: Vec<(f32, f32, Vec<usize>)> = Vec::new(); // (arriba, abajo, líneas)
    for (i, line) in lines.iter().enumerate() {
        let (_, cy) = centre(&line.bbox);
        if cy <= bottom {
            continue;
        }
        let inside: Vec<&Word> = line
            .words
            .iter()
            .filter(|w| {
                let (cx, _) = centre(&w.bbox);
                cx >= x0 - EDGE_TOL && cx <= x1 + EDGE_TOL
            })
            .collect();
        if inside.is_empty() {
            break;
        }
        let h = line.bbox.height();
        let gap = line.bbox.y0 - last_bottom;
        let straddles = inside.iter().any(|w| {
            inner
                .iter()
                .any(|&e| w.bbox.x0 < e - EDGE_TOL && w.bbox.x1 > e + EDGE_TOL)
        });
        if gap > EXT_GAP_LINES * h || straddles {
            break;
        }
        let mut cols: Vec<usize> = inside
            .iter()
            .filter_map(|w| slot_of(&spec.col_edges, centre(&w.bbox).0))
            .collect();
        cols.sort_unstable();
        cols.dedup();
        if cols.len() >= 2 && cols[0] == 0 {
            ext.push((line.bbox.y0, line.bbox.y1, vec![i]));
        } else if cols.first().is_some_and(|&c| c > 0)
            && gap <= CONT_GAP_LINES * h
            && let Some(row) = ext.last_mut()
        {
            row.1 = row.1.max(line.bbox.y1);
            row.2.push(i);
        } else {
            break;
        }
        last_bottom = line.bbox.y1.max(last_bottom);
    }
    let base = spec.row_edges.len() - 1;
    for k in 0..ext.len() {
        if k + 1 < ext.len() {
            spec.row_edges.push((ext[k].1 + ext[k + 1].0) / 2.0);
        } else {
            spec.row_edges.push(ext[k].1.max(bottom));
        }
        for &l in &ext[k].2 {
            spec.rows.push((base + k, l));
        }
    }
}

// ---------- estrategia por alineación ----------

/// Intervalos libres de la línea (complemento de sus palabras), de izquierda a derecha.
fn whitespace(line: &Line) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut from = f32::NEG_INFINITY;
    for w in &line.words {
        if w.bbox.x0 > from {
            out.push((from, w.bbox.x0));
        }
        from = from.max(w.bbox.x1);
    }
    out.push((from, f32::INFINITY));
    out
}

/// Huecos de columna de la línea: entre palabras separadas por más de [`COL_GAP_EM`].
fn column_gaps(line: &Line) -> Vec<(f32, f32)> {
    line.words
        .windows(2)
        .filter(|w| w[1].bbox.x0 - w[0].bbox.x1 > COL_GAP_EM * w[0].size().max(w[1].size()))
        .map(|w| (w[0].bbox.x1, w[1].bbox.x0))
        .collect()
}

fn intersect(a: &[(f32, f32)], b: &[(f32, f32)], min_width: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for &(a0, a1) in a {
        for &(b0, b1) in b {
            let (lo, hi) = (a0.max(b0), a1.min(b1));
            if hi - lo >= min_width {
                out.push((lo, hi));
            }
        }
    }
    out
}

/// Tablas por alineación entre las líneas `candidates` (índices en `lines`, de arriba abajo).
fn aligned_specs(lines: &[Option<Line>], candidates: &[usize]) -> Vec<Spec> {
    let mut out = Vec::new();
    let mut k = 0;
    while k < candidates.len() {
        let Some((spec, used)) = aligned_run(lines, &candidates[k..]) else {
            k += 1;
            continue;
        };
        match accept_aligned(&spec, lines) {
            Verdict::Table => {
                out.push(spec);
                k += used;
            }
            // Un listado de código se descarta entero: reintentar desde cada una de sus líneas
            // cuesta el cuadrado de su largo y podía sacar como tabla su cola.
            Verdict::Listing => k += used,
            Verdict::Reject => k += 1,
        }
    }
    out
}

/// Corrida que empieza en `cands[0]`: devuelve la especificación y cuántas líneas usa.
fn aligned_run(lines: &[Option<Line>], cands: &[usize]) -> Option<(Spec, usize)> {
    let line_at = |i: usize| lines.get(i).and_then(Option::as_ref);
    let first = line_at(*cands.first()?)?;
    let mut common = column_gaps(first);
    if common.is_empty() {
        return None;
    }
    let min_width = MIN_COMMON_GAP_EM * first.size();
    let mut rows: Vec<Vec<usize>> = vec![vec![cands[0]]];
    let mut prev = first;
    let mut used = 1;
    for (k, &j) in cands.iter().enumerate().skip(1) {
        let Some(line) = line_at(j) else { break };
        if !follows(prev, line) {
            break;
        }
        let next = intersect(&common, &whitespace(line), min_width);
        if next.is_empty() {
            break;
        }
        let starts_col0 = line.bbox.x0 < common[0].0;
        if !starts_col0 {
            // Sin texto en la primera columna: sigue la fila anterior (celdas de varias líneas).
            match rows.last_mut() {
                Some(row) => row.push(j),
                None => break,
            }
        } else if column_gaps(line).is_empty() {
            // Una sola pieza en la primera columna: un título o una etiqueta suelta corta la
            // corrida… salvo que la tabla siga justo debajo con las mismas columnas: entonces es
            // la segunda línea de la celda de la primera columna y se cose a la fila anterior.
            let same_cols = next.len() == common.len() && line.bbox.x1 <= common[0].0;
            if !(same_cols && table_resumes(lines, line, &cands[k + 1..], &next, min_width)) {
                break;
            }
            match rows.last_mut() {
                Some(row) => row.push(j),
                None => break,
            }
        } else {
            rows.push(vec![j]);
        }
        common = next;
        prev = line;
        used += 1;
    }
    if rows.len() < MIN_ALIGN_ROWS {
        return None;
    }

    let members = rows
        .iter()
        .flatten()
        .filter_map(|&i| line_at(i))
        .map(|l| l.bbox);
    let bbox = union_all(members)?;
    let mut col_edges = vec![bbox.x0];
    col_edges.extend(common.iter().map(|&(a, b)| (a + b) / 2.0));
    col_edges.push(bbox.x1);

    let span = |row: &[usize]| {
        row.iter()
            .filter_map(|&i| line_at(i))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(t, b), l| {
                (t.min(l.bbox.y0), b.max(l.bbox.y1))
            })
    };
    let spans: Vec<(f32, f32)> = rows.iter().map(|r| span(r)).collect();
    let mut row_edges = vec![spans[0].0];
    for w in spans.windows(2) {
        row_edges.push((w[0].1 + w[1].0) / 2.0);
    }
    row_edges.push(spans[spans.len() - 1].1);

    let assign = rows
        .iter()
        .enumerate()
        .flat_map(|(r, ls)| ls.iter().map(move |&l| (r, l)))
        .collect();
    Some((
        Spec {
            kind: TableKind::Aligned,
            col_edges,
            row_edges,
            merges: Vec::new(),
            rows: assign,
        },
        used,
    ))
}

/// Fuente monoespaciada: una familia de [`MONO_FONTS`] o «mono» como palabra o sufijo de familia
/// («RobotoMono», «DejaVuSansMono-Bold», «Mono-Regular»), pero no «Monotype» ni «monospace».
/// `font` en minúsculas.
pub(crate) fn is_mono_font(font: &str) -> bool {
    MONO_FONTS.iter().any(|f| font.contains(f))
        || font.match_indices("mono").any(|(i, m)| {
            !font[i + m.len()..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric)
        })
}

/// `line` sigue a `prev` en vertical: ni demasiado lejos ni montada encima.
fn follows(prev: &Line, line: &Line) -> bool {
    let h = prev.bbox.height().max(line.bbox.height());
    let gap = line.bbox.y0 - prev.bbox.y1;
    gap <= ROW_GAP_LINES * h && gap >= -MAX_ROW_OVERLAP_LINES * h
}

/// Tras `from`, y saltando a lo sumo [`STITCH_LOOKAHEAD`] líneas de continuación, viene una fila
/// nueva (texto en la primera columna y huecos de columna) que conserva todas las columnas de
/// `common`: la corrida se cortó por una celda de varias líneas, no porque acabe la tabla.
///
/// Límites del cosido: solo une una línea de una pieza que cabe entera en la primera columna
/// (`x1 ≤` inicio del primer hueco común; lo comprueba quien llama) y que no quita ninguna
/// columna; mira como mucho [`STITCH_LOOKAHEAD`] continuaciones por delante y exige que la fila
/// siguiente llegue con el paso vertical de la corrida. No reordena líneas intercaladas (celdas
/// centradas en vertical, tesis idx 10) ni cose a través de un salto de página.
fn table_resumes(
    lines: &[Option<Line>],
    from: &Line,
    rest: &[usize],
    common: &[(f32, f32)],
    min_width: f32,
) -> bool {
    let mut prev = from;
    let mut common = common.to_vec();
    for &j in rest.iter().take(STITCH_LOOKAHEAD + 1) {
        let Some(line) = lines.get(j).and_then(Option::as_ref) else {
            return false;
        };
        let next = intersect(&common, &whitespace(line), min_width);
        if !follows(prev, line) || next.len() != common.len() {
            return false;
        }
        if line.bbox.x0 < common[0].0 {
            return !column_gaps(line).is_empty();
        }
        common = next;
        prev = line;
    }
    false
}

/// Qué es una corrida por alineación.
enum Verdict {
    Table,
    /// Listado en letra monoespaciada.
    Listing,
    /// Otra cosa (prosa en columnas, viñetas…).
    Reject,
}

/// Una columna numérica (aparte de la primera) o celdas cortas: si no, es prosa en columnas.
fn accept_aligned(spec: &Spec, lines: &[Option<Line>]) -> Verdict {
    let (table, _) = assemble(spec, lines, &[], Rect::default());
    let filled: Vec<&Cell> = table.cells.iter().filter(|c| !c.text.is_empty()).collect();
    if !table.is_substantive() {
        return Verdict::Reject;
    }
    // Letra monoespaciada en la mayoría del texto: un listado de código o de rutas alineado con
    // espacios (`/home → HomePage`), no una tabla.
    let (mono, total) =
        filled
            .iter()
            .flat_map(|c| c.spans.iter())
            .fold((0usize, 0usize), |(m, t), s| {
                let n = s.text.chars().count();
                let font = s.font.to_lowercase();
                let is_mono = is_mono_font(&font);
                (m + if is_mono { n } else { 0 }, t + n)
            });
    if total > 0 && mono as f32 >= MONO_SHARE * total as f32 {
        return Verdict::Listing;
    }
    // Cada columna con alguna letra o cifra: una columna de viñetas («•») o de trazos de árbol
    // («│ ├──») es una lista o un listado de código, no una tabla.
    let wordy = (0..table.cols()).all(|c| {
        filled
            .iter()
            .any(|x| x.col == c && x.text.chars().any(char::is_alphanumeric))
    });
    if !wordy {
        return Verdict::Reject;
    }
    let numeric = (1..table.cols()).any(|c| {
        let col: Vec<&&Cell> = filled.iter().filter(|x| x.col == c).collect();
        let nums = col
            .iter()
            .filter(|x| matches!(x.value, CellValue::Number { .. }))
            .count();
        !col.is_empty() && nums as f32 >= NUMERIC_SHARE * col.len() as f32
    });
    let words: usize = filled
        .iter()
        .map(|c| c.text.split_whitespace().count())
        .sum();
    if numeric || words as f32 / filled.len() as f32 <= MAX_MEAN_WORDS {
        Verdict::Table
    } else {
        Verdict::Reject
    }
}

// ---------- construcción ----------

/// Construye la tabla y sustituye en `current` cada línea usada por lo que queda fuera de ella.
fn commit(spec: &Spec, current: &mut [Option<Line>], paths: &[PathObj], page: Rect) -> Table {
    let (table, residual) = assemble(spec, current, paths, page);
    for (i, rest) in residual {
        current[i] = rest;
    }
    table
}

/// Reparte los glifos de las líneas asignadas entre las celdas. Devuelve la tabla y, por cada
/// línea usada, lo que queda de ella fuera de la tabla.
fn assemble(
    spec: &Spec,
    current: &[Option<Line>],
    paths: &[PathObj],
    page: Rect,
) -> (Table, Vec<(usize, Option<Line>)>) {
    let rows = spec.row_edges.len().saturating_sub(1);
    let cols = spec.col_edges.len().saturating_sub(1);
    let anchor = |r: usize, c: usize| {
        spec.merges
            .iter()
            .find(|m| (m.r0..m.r1).contains(&r) && (m.c0..m.c1).contains(&c))
            .map_or((r, c), |m| (m.r0, m.c0))
    };

    // Trozos por celda ancla: (índice de línea, palabra).
    let mut pieces: Vec<Vec<(usize, Word)>> = vec![Vec::new(); rows * cols];
    let mut residual = Vec::new();
    for &(r, li) in &spec.rows {
        let Some(line) = current.get(li).and_then(Option::as_ref) else {
            continue;
        };
        let mut outside: Vec<Word> = Vec::new();
        for word in &line.words {
            for (slot, piece) in split_by_column(word, &spec.col_edges) {
                match slot {
                    Some(c) if r < rows => {
                        let (ar, ac) = anchor(r, c);
                        pieces[ar * cols + ac].push((li, piece));
                    }
                    _ => outside.push(piece),
                }
            }
        }
        let rest = if outside.is_empty() {
            None
        } else {
            Line::from_words(outside, line.baseline)
        };
        residual.push((li, rest));
    }

    let bbox = spec.bbox();
    let page_area = page.width() * page.height();
    let fills: Vec<&PathObj> = paths
        .iter()
        .filter(|p| p.kind == PathKind::FilledRect && p.fill.is_some())
        .filter(|p| {
            // Un fondo de página o de toda la tabla no es relleno de celda.
            let b = p.bbox;
            let covers_table =
                b.x0 <= bbox.x0 && b.y0 <= bbox.y0 && b.x1 >= bbox.x1 && b.y1 >= bbox.y1;
            !covers_table && b.width() * b.height() <= BACKGROUND_AREA * page_area
        })
        .collect();

    let mut cells = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            if anchor(r, c) != (r, c) {
                continue;
            }
            let (rowspan, colspan) = spec
                .merges
                .iter()
                .find(|m| m.r0 == r && m.c0 == c)
                .map_or((1, 1), |m| (m.r1 - m.r0, m.c1 - m.c0));
            let rect = Rect {
                x0: spec.col_edges[c],
                y0: spec.row_edges[r],
                x1: spec.col_edges[c + colspan],
                y1: spec.row_edges[r + rowspan],
            };
            let mut ps = std::mem::take(&mut pieces[r * cols + c]);
            ps.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.bbox.x0.total_cmp(&b.1.bbox.x0)));
            cells.push(make_cell(r, c, rowspan, colspan, rect, &ps, &fills));
        }
    }
    (
        Table::new(
            spec.kind,
            bbox,
            spec.col_edges.clone(),
            spec.row_edges.clone(),
            cells,
        ),
        residual,
    )
}

/// Parte la palabra donde cambia la columna bajo el centro de sus glifos.
fn split_by_column(word: &Word, edges: &[f32]) -> Vec<(Option<usize>, Word)> {
    let xs = word.char_x();
    if xs.len() != word.text.chars().count() || xs.is_empty() {
        // Sin datos por glifo coherentes: la palabra entera, por el centro de su caja.
        return vec![(slot_of(edges, centre(&word.bbox).0), word.clone())];
    }
    let slots: Vec<Option<usize>> = xs
        .iter()
        .map(|&(a, b)| slot_of(edges, (a + b) / 2.0))
        .collect();
    if slots.windows(2).all(|w| w[0] == w[1]) {
        return vec![(slots[0], word.clone())];
    }
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..=slots.len() {
        if i == slots.len() || slots[i] != slots[start] {
            if let Some(piece) = word.slice(start..i) {
                out.push((slots[start], piece));
            }
            start = i;
        }
    }
    out
}

pub(crate) fn make_cell(
    row: usize,
    col: usize,
    rowspan: usize,
    colspan: usize,
    rect: Rect,
    pieces: &[(usize, Word)],
    fills: &[&PathObj],
) -> Cell {
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut last_line = None;
    for (li, w) in pieces {
        match last_line {
            Some(l) if l == *li => text.push(' '),
            Some(_) => text.push('\n'),
            None => {}
        }
        last_line = Some(*li);
        text.push_str(&w.text);
        spans.extend(w.spans.iter().cloned());
    }
    let content = union_all(pieces.iter().map(|(_, w)| w.bbox));
    let align = content.map_or(Align::Left, |b| cell_align(&rect, &b));
    let (cx, cy) = centre(&rect);
    let fill = fills
        .iter()
        .rev()
        .find(|p| contains(&p.bbox, cx, cy))
        .and_then(|p| p.fill);
    let value = parse_cell_value(&text);
    Cell {
        row,
        col,
        rowspan,
        colspan,
        text,
        spans,
        fill,
        align,
        value,
    }
}

/// Izquierda, derecha o centro según los márgenes del contenido dentro de la celda.
fn cell_align(cell: &Rect, content: &Rect) -> Align {
    let left = (content.x0 - cell.x0).max(0.0);
    let right = (cell.x1 - content.x1).max(0.0);
    let tol = ALIGN_TOL.max(CENTER_TOL_SHARE * (left + right));
    if left > ALIGN_TOL && (left - right).abs() <= tol {
        Align::Center
    } else if left <= right {
        Align::Left
    } else {
        Align::Right
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_considers_a_bounded_number_of_rects() {
        // 600 rellenos de 2 columnas, cada uno en su fila: sin tope, 600 combinadas (y el coste
        // crece con el cuadrado).
        let rows: Vec<f32> = (0..=600).map(|i| 10.0 * i as f32).collect();
        let cols = [0.0, 10.0, 20.0];
        let rects: Vec<PathObj> = (0..600)
            .map(|i| PathObj {
                z: 0,
                bbox: Rect {
                    x0: 0.0,
                    y0: rows[i],
                    x1: 20.0,
                    y1: rows[i + 1],
                },
                kind: PathKind::FilledRect,
                fill: Some(Rgba(200, 200, 200, 255)),
                stroke: None,
                stroke_width: 0.0,
                segments: Vec::new(),
            })
            .collect();
        let group: Vec<&PathObj> = rects.iter().collect();
        assert_eq!(merges(&group, &cols, &rows).len(), 500);
        assert_eq!(merges(&group[..20], &cols, &rows).len(), 20);
    }
}
