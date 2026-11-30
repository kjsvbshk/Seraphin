//! Orden de lectura por XY-cut recursivo y detección de maquetación en columnas.
//!
//! En cada nivel, los elementos se parten primero en **franjas** por los huecos horizontales
//! (ninguna caja cruza la línea de corte). Las franjas consecutivas que comparten un canal vertical
//! libre forman una **región en columnas** si cada columna tiene al menos un elemento alto
//! (≥ [`TALL_WEIGHT`] líneas): así dos columnas cuyos párrafos acaban a la misma altura no se
//! intercalan, y un formulario de etiqueta/valor de una línea se sigue leyendo fila a fila. Una
//! franja sin cortes horizontales se parte por sus huecos verticales (izquierda → derecha); sin
//! ningún corte, se ordena por `(y0, x0)`.
//!
//! **Región lado a lado** (Task 8, ronda 1): si el único requisito que falla es el del elemento
//! alto, las franjas también forman región cuando cada columna tiene ≥ 2 líneas, ninguna es
//! sobre todo monoespaciada, cada columna empieza por un bloque con aspecto de título **o** las
//! cimas están alineadas (≤ 1 em) sin que los bloques formen una rejilla fila a fila (eso es un
//! formulario de etiqueta/valor), y la región está acotada arriba y abajo por el borde o por
//! contenido que cruza el canal (o que ocupa ≥ 40 % de su ancho). Así dos secciones de un CV
//! («Aptitudes» | «Idiomas») se leen columna a columna.

use sp_pdf::Rect;

use crate::geom::{median, union_all};
use crate::tables::is_mono_font;
use crate::{Block, Line, Span};

/// Holgura (pt) para aceptar un corte horizontal entre cajas que casi se tocan.
const H_CUT_SLACK: f32 = 0.5;
/// Ancho mínimo (pt) de un canal vertical entre columnas.
const MIN_GUTTER: f32 = 4.0;
/// Un elemento con al menos este peso (líneas de un bloque, filas de una tabla) es «alto»: cada
/// columna de una región en columnas necesita uno.
pub(crate) const TALL_WEIGHT: usize = 3;
/// Ancho mínimo de cada columna, en fracción del ancho de página (una columna de viñetas o de
/// fechas no es maquetación en columnas).
const MIN_COLUMN_SHARE: f32 = 0.15;
/// Región lado a lado: líneas mínimas por columna.
const SIDE_MIN_LINES: usize = 2;
/// Cimas de las columnas alineadas: diferencia máxima, en em.
const SIDE_TOP_EM: f32 = 1.0;
/// Rejilla fila a fila: dos bloques de columnas distintas son de la misma fila si sus cimas
/// distan ≤ esto (em)…
const ROW_ALIGN_EM: f32 = 0.5;
/// …y es una rejilla si en **todas** las columnas al menos esta fracción de los bloques tiene
/// pareja en otra columna.
const ROW_GRID_SHARE: f32 = 0.6;
/// Contenido que acota una región lado a lado sin cruzar el canal: ancho mínimo frente al de la
/// región.
const BOUND_WIDTH_SHARE: f32 = 0.4;
/// Título para el orden de lectura: ≤ 2 líneas y todo en negrita, o letra ≥ esto × la
/// referencia.
const HEADING_SIZE: f32 = 1.15;
const HEADING_MAX_LINES: usize = 2;

/// Maquetación de la página.
#[derive(Debug, Clone, PartialEq)]
pub enum ColumnLayout {
    /// Una sola columna de texto.
    Single,
    /// Columnas de la región en columnas más alta de la página, de izquierda a derecha (caja de
    /// lo que contiene cada una). Quien la use decide si cubre lo bastante de la página (p. ej.
    /// Task 8 solo escribe `w:cols` si cubren > 60 % de la altura).
    Columns(Vec<Rect>),
}

/// Ordena los bloques en orden de lectura (XY-cut) y devuelve la maquetación detectada.
///
/// Columnas: toda la columna izquierda y luego la derecha; lo que cruza a todo el ancho (un
/// título encima) va antes o después según su altura. `page` da la escala para el ancho mínimo de
/// columna ([`MIN_COLUMN_SHARE`] del ancho).
#[must_use]
pub fn reading_order(blocks: Vec<Block>, page: Rect) -> (Vec<Block>, ColumnLayout) {
    let mut sizes: Vec<f32> = blocks
        .iter()
        .flat_map(|b| &b.lines)
        .map(Line::size)
        .collect();
    let body = median(&mut sizes).unwrap_or(0.0);
    let items: Vec<OrderBox> = blocks.iter().map(|b| OrderBox::of_block(b, body)).collect();
    let XyOrder { order, layout, .. } = xy_order(&items, page);
    let mut slots: Vec<Option<Block>> = blocks.into_iter().map(Some).collect();
    let ordered = order.into_iter().filter_map(|i| slots[i].take()).collect();
    (ordered, layout)
}

/// Caja que ordena el XY-cut, con lo que necesita la regla de regiones lado a lado.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OrderBox {
    pub rect: Rect,
    /// Líneas de un bloque, filas de una tabla.
    pub weight: usize,
    /// Tamaño de letra (0 si no es texto).
    pub em: f32,
    /// Parece un título.
    pub heading: bool,
    /// Sobre todo en letra monoespaciada.
    pub mono: bool,
}

impl OrderBox {
    /// Caja de un elemento que no es texto (tabla, imagen).
    pub(crate) fn other(rect: Rect, weight: usize) -> Self {
        Self {
            rect,
            weight,
            em: 0.0,
            heading: false,
            mono: false,
        }
    }

    /// Caja de un bloque; `body` es el tamaño de letra de referencia (cuerpo o mediana).
    pub(crate) fn of_block(b: &Block, body: f32) -> Self {
        let mut sizes: Vec<f32> = b.lines.iter().map(Line::size).collect();
        let em = median(&mut sizes).unwrap_or(0.0);
        let spans: Vec<&Span> = b
            .lines
            .iter()
            .flat_map(|l| &l.words)
            .flat_map(|w| &w.spans)
            .collect();
        let chars = |f: &dyn Fn(&Span) -> bool| -> usize {
            spans
                .iter()
                .filter(|s| f(s))
                .map(|s| s.text.chars().count())
                .sum()
        };
        let total = chars(&|_| true);
        let bold = total > 0 && chars(&|s| s.bold) == total;
        let mono = total > 0 && 2 * chars(&|s| is_mono_font(&s.font)) >= total;
        let heading = b.lines.len() <= HEADING_MAX_LINES
            && (bold || (body > 0.0 && em >= HEADING_SIZE * body));
        Self {
            rect: b.bbox,
            weight: b.lines.len(),
            em,
            heading,
            mono,
        }
    }
}

/// Región en columnas registrada: índices de cada columna (en orden de arriba abajo) y sus
/// cajas.
#[derive(Debug, Clone)]
pub(crate) struct Region {
    pub cols: Vec<Vec<usize>>,
    pub rects: Vec<Rect>,
}

impl Region {
    pub(crate) fn bbox(&self) -> Option<Rect> {
        union_all(self.rects.iter().copied())
    }
}

/// Resultado de [`xy_order`].
pub(crate) struct XyOrder {
    pub order: Vec<usize>,
    /// La región más alta (o `Single`).
    pub layout: ColumnLayout,
    /// Todas las regiones, de fuera adentro y de arriba abajo.
    pub regions: Vec<Region>,
}

/// XY-cut sobre cajas con peso; devuelve los índices en orden de lectura y las regiones.
pub(crate) fn xy_order(items: &[OrderBox], page: Rect) -> XyOrder {
    let mut cut = Cutter {
        items,
        min_col_width: MIN_COLUMN_SHARE * page.width(),
        out: Vec::with_capacity(items.len()),
        regions: Vec::new(),
    };
    cut.order((0..items.len()).collect());
    let layout = cut
        .regions
        .iter()
        .max_by(|a, b| region_height(a).total_cmp(&region_height(b)))
        .map_or(ColumnLayout::Single, |r| {
            ColumnLayout::Columns(r.rects.clone())
        });
    XyOrder {
        order: cut.out,
        layout,
        regions: cut.regions,
    }
}

fn region_height(r: &Region) -> f32 {
    r.bbox().map_or(0.0, |b| b.height())
}

struct Cutter<'a> {
    items: &'a [OrderBox],
    min_col_width: f32,
    out: Vec<usize>,
    /// Regiones en columnas aceptadas.
    regions: Vec<Region>,
}

impl Cutter<'_> {
    fn rect(&self, i: usize) -> Rect {
        self.items[i].rect
    }

    fn order(&mut self, set: Vec<usize>) {
        if set.len() <= 1 {
            self.out.extend(set);
            return;
        }
        let bands = self.split_h(set);
        if bands.len() == 1 {
            let Some(band) = bands.into_iter().next() else {
                return;
            };
            self.order_band(band);
            return;
        }
        for group in self.group_bands(bands) {
            match group {
                Group::Columns(cols) => {
                    for col in cols {
                        self.order(col);
                    }
                }
                Group::Band(band) => self.order(band),
            }
        }
    }

    /// Franja sin cortes horizontales: por columnas si hay huecos verticales; si no, por posición.
    fn order_band(&mut self, mut band: Vec<usize>) {
        let gutters = self.gutters(&band);
        if gutters.is_empty() {
            band.sort_by(|&a, &b| {
                let (ra, rb) = (self.rect(a), self.rect(b));
                ra.y0.total_cmp(&rb.y0).then(ra.x0.total_cmp(&rb.x0))
            });
            self.out.extend(band);
            return;
        }
        let mut cols = self.split_v(&band, &gutters);
        for c in &mut cols {
            self.sort_reading(c);
        }
        if self.columns_ok(&cols) || self.side_by_side_ok(&cols, &gutters, None, None) {
            self.record(&cols);
        }
        for col in cols {
            self.order(col);
        }
    }

    /// Franjas de arriba abajo separadas por huecos horizontales.
    fn split_h(&self, mut set: Vec<usize>) -> Vec<Vec<usize>> {
        set.sort_by(|&a, &b| self.rect(a).y0.total_cmp(&self.rect(b).y0));
        let mut bands: Vec<Vec<usize>> = Vec::new();
        let mut bottom = f32::NEG_INFINITY;
        for i in set {
            let r = self.rect(i);
            match bands.last_mut() {
                Some(band) if r.y0 < bottom - H_CUT_SLACK => band.push(i),
                _ => bands.push(vec![i]),
            }
            bottom = bottom.max(r.y1);
        }
        bands
    }

    /// Canales verticales libres entre las cajas del conjunto, de izquierda a derecha.
    fn gutters(&self, set: &[usize]) -> Vec<(f32, f32)> {
        let mut xs: Vec<(f32, f32)> = set
            .iter()
            .map(|&i| (self.rect(i).x0, self.rect(i).x1))
            .collect();
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        let mut right = f32::NEG_INFINITY;
        for (x0, x1) in xs {
            if right.is_finite() && x0 - right >= MIN_GUTTER {
                out.push((right, x0));
            }
            right = right.max(x1);
        }
        out
    }

    /// Reparte el conjunto entre los canales (ninguna caja los cruza).
    fn split_v(&self, set: &[usize], gutters: &[(f32, f32)]) -> Vec<Vec<usize>> {
        let mut cols: Vec<Vec<usize>> = vec![Vec::new(); gutters.len() + 1];
        for &i in set {
            let r = self.rect(i);
            let c = gutters.iter().take_while(|g| r.x0 >= g.1).count();
            cols[c].push(i);
        }
        cols.retain(|c| !c.is_empty());
        cols
    }

    /// Cada columna tiene un elemento alto y un ancho mínimo.
    fn columns_ok(&self, cols: &[Vec<usize>]) -> bool {
        cols.len() >= 2
            && cols.iter().all(|c| {
                let tall = c.iter().any(|&i| self.items[i].weight >= TALL_WEIGHT);
                tall && self.wide(c)
            })
    }

    fn wide(&self, col: &[usize]) -> bool {
        union_all(col.iter().map(|&i| self.rect(i)))
            .is_some_and(|r| r.width() >= self.min_col_width)
    }

    /// Orden de arriba abajo (y de izquierda a derecha) dentro de una columna.
    fn sort_reading(&self, col: &mut [usize]) {
        col.sort_by(|&a, &b| {
            let (ra, rb) = (self.rect(a), self.rect(b));
            ra.y0.total_cmp(&rb.y0).then(ra.x0.total_cmp(&rb.x0))
        });
    }

    /// Región lado a lado sin elementos altos (ver la doc del módulo). `cols` de arriba abajo
    /// dentro de cada columna; `above`/`below`, la caja de lo que hay justo encima y debajo en
    /// este nivel (`None`: borde).
    fn side_by_side_ok(
        &self,
        cols: &[Vec<usize>],
        gutters: &[(f32, f32)],
        above: Option<Rect>,
        below: Option<Rect>,
    ) -> bool {
        if cols.len() < 2 || cols.iter().any(Vec::is_empty) {
            return false;
        }
        let shape_ok = cols.iter().all(|c| {
            let lines: usize = c.iter().map(|&i| self.items[i].weight).sum();
            let text = c.iter().filter(|&&i| self.items[i].em > 0.0).count();
            let mono = c.iter().filter(|&&i| self.items[i].mono).count();
            self.wide(c) && lines >= SIDE_MIN_LINES && 2 * mono < text.max(1)
        });
        if !shape_ok {
            return false;
        }
        let firsts: Vec<&OrderBox> = cols.iter().map(|c| &self.items[c[0]]).collect();
        let headed = firsts.iter().all(|b| b.heading);
        let em = firsts.iter().map(|b| b.em).fold(1.0, f32::max);
        let (lo, hi) = firsts
            .iter()
            .map(|b| b.rect.y0)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), y| {
                (a.min(y), b.max(y))
            });
        let aligned = hi - lo <= SIDE_TOP_EM * em;
        if !(headed || (aligned && !self.row_grid(cols))) {
            return false;
        }
        let Some(region) = union_all(cols.iter().flatten().map(|&i| self.rect(i))) else {
            return false;
        };
        let bounds = |r: Option<Rect>| {
            r.is_none_or(|r| {
                gutters.iter().any(|g| r.x0 < g.1 && r.x1 > g.0)
                    || r.width() >= BOUND_WIDTH_SHARE * region.width()
            })
        };
        bounds(above) && bounds(below)
    }

    /// Los bloques forman una rejilla fila a fila (formulario de etiqueta/valor): en todas las
    /// columnas la mayoría tiene un bloque de otra columna con la cima a la misma altura.
    fn row_grid(&self, cols: &[Vec<usize>]) -> bool {
        cols.iter().enumerate().all(|(ci, c)| {
            let paired = c
                .iter()
                .filter(|&&i| {
                    let a = &self.items[i];
                    let tol = ROW_ALIGN_EM * a.em.max(1.0);
                    cols.iter().enumerate().any(|(cj, other)| {
                        cj != ci
                            && other
                                .iter()
                                .any(|&j| (self.items[j].rect.y0 - a.rect.y0).abs() <= tol)
                    })
                })
                .count();
            paired as f32 >= ROW_GRID_SHARE * c.len() as f32
        })
    }

    /// Canales de `common` que ninguna caja de `band` cruza.
    fn not_crossed(&self, common: &[(f32, f32)], band: &[usize]) -> Vec<(f32, f32)> {
        common
            .iter()
            .copied()
            .filter(|g| {
                band.iter().all(|&i| {
                    let r = self.rect(i);
                    !(r.x0 < g.1 && r.x1 > g.0)
                })
            })
            .collect()
    }

    fn record(&mut self, cols: &[Vec<usize>]) {
        let rects: Vec<Rect> = cols
            .iter()
            .filter_map(|c| union_all(c.iter().map(|&i| self.rect(i))))
            .collect();
        self.regions.push(Region {
            cols: cols.to_vec(),
            rects,
        });
    }

    /// Agrupa franjas consecutivas con un canal vertical común en regiones en columnas.
    fn group_bands(&mut self, bands: Vec<Vec<usize>>) -> Vec<Group> {
        // Tiradas de franjas con un canal común.
        let mut runs: Vec<(Vec<Vec<usize>>, Gutters)> = Vec::new();
        let mut run: Vec<Vec<usize>> = Vec::new();
        let mut common: Vec<(f32, f32)> = Vec::new();
        for band in bands {
            let g = self.gutters(&band);
            // Una franja sin canal propio (lo que sigue en una sola columna, p. ej. la columna
            // más larga) continúa la tirada si no cruza el canal común.
            let shared = if g.is_empty() {
                self.not_crossed(&common, &band)
            } else {
                intersect(&common, &g)
            };
            if !run.is_empty() && !shared.is_empty() {
                common = shared;
                run.push(band);
            } else {
                if !run.is_empty() {
                    runs.push((std::mem::take(&mut run), std::mem::take(&mut common)));
                }
                common = g;
                run.push(band);
            }
        }
        if !run.is_empty() {
            runs.push((run, common));
        }
        let band_box = |b: &[usize]| union_all(b.iter().map(|&i| self.rect(i)));
        let edges: Vec<(Option<Rect>, Option<Rect>)> = runs
            .iter()
            .map(|(r, _)| {
                let first = r.first().and_then(|b| band_box(b));
                let last = r.last().and_then(|b| band_box(b));
                (first, last)
            })
            .collect();
        let mut out = Vec::new();
        for (k, (run, common)) in runs.into_iter().enumerate() {
            let above = k.checked_sub(1).and_then(|p| edges[p].1);
            let below = edges.get(k + 1).and_then(|e| e.0);
            self.close_run(run, &common, above, below, &mut out);
        }
        out
    }

    fn close_run(
        &mut self,
        run: Vec<Vec<usize>>,
        common: &[(f32, f32)],
        above: Option<Rect>,
        below: Option<Rect>,
        out: &mut Vec<Group>,
    ) {
        if run.len() >= 2 {
            let all: Vec<usize> = run.iter().flatten().copied().collect();
            let mut cols = self.split_v(&all, common);
            for c in &mut cols {
                self.sort_reading(c);
            }
            if self.columns_ok(&cols) || self.side_by_side_ok(&cols, common, above, below) {
                self.record(&cols);
                out.push(Group::Columns(cols));
                return;
            }
        }
        out.extend(run.into_iter().map(Group::Band));
    }
}

/// Canales verticales `(x0, x1)`, de izquierda a derecha.
type Gutters = Vec<(f32, f32)>;

enum Group {
    Columns(Vec<Vec<usize>>),
    Band(Vec<usize>),
}

/// Intersección de dos listas ordenadas de intervalos (solo los de ancho ≥ [`MIN_GUTTER`]).
fn intersect(a: &[(f32, f32)], b: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for &(a0, a1) in a {
        for &(b0, b1) in b {
            let (lo, hi) = (a0.max(b0), a1.min(b1));
            if hi - lo >= MIN_GUTTER {
                out.push((lo, hi));
            }
        }
    }
    out
}
