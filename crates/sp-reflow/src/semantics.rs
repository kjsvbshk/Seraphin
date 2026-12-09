//! Semántica de documento: cabeceras y pies, títulos, listas, código y párrafos que fluyen.
//!
//! [`DocumentAnalyzer`] recibe las páginas una a una (P24): de cada [`PageContent`] guarda solo
//! sus líneas, tablas e imágenes (las imágenes se mueven, no se copian; glifos y caminos se
//! sueltan). [`DocumentAnalyzer::finish`] hace lo que necesita ver todo el documento:
//!
//! 1. **Cabeceras y pies.** Las líneas del 8 % superior o inferior de la página quedan fuera de
//!    la detección de tablas. Una cuyo texto, con cada tirada de dígitos (o un número romano
//!    canónico entero) cambiada por `#`, aparece en ≥ 50 % de las páginas (y en al menos 2) se
//!    quita antes de formar bloques: así el número de página no se funde con el primer párrafo.
//! 2. **Tamaño del cuerpo** (el tamaño, al medio punto, con más caracteres fuera del código) y
//!    **compuestos con guion** del documento (para no quitar el guion de `scikit-` + `learn`).
//! 3. **Por página**: bloques → viñetas y números sueltos unidos a su texto → orden de lectura
//!    (XY-cut, con tablas e imágenes; una región lado a lado de menos del 60 % del alto se
//!    agrupa en [`DocItem::Columns`]) → cada bloque se parte en segmentos (cambio de tamaño,
//!    línea solo en negrita o centrada, viñeta o número al principio, sangría de primera línea,
//!    línea corta que cierra frase) → cada segmento se clasifica.
//! 4. **Entre páginas**: un párrafo (o elemento de lista) que no termina en `.:;?!…` sigue en el
//!    primer párrafo de la página siguiente si este empieza en minúscula. Si no, se emite
//!    [`DocItem::PageBreak`]: cada página del PDF empieza una página en Word (spec 2026-12-08).
//!
//! Clasificación de un segmento, con su marca todavía puesta y por este orden: código (≥ 50 %
//! de los caracteres del bloque en letra monoespaciada); título por tamaño (> 1,05 × cuerpo,
//! ≤ 4 líneas y ≤ 200 caracteres; niveles: ver `heading_levels`); elemento de lista (viñeta `•`,
//! `▪`, `◦`, `\u{F0B7}`…, guion `-`/`–` que abre línea, o numeración `1.`, `1)`, `a)`; un número
//! en negrita del cuerpo en línea propia es título); título en negrita del tamaño del cuerpo
//! (≤ 2 líneas y ≤ 150 caracteres); si no, párrafo. Solo un elemento de lista pierde su marca.
//!
//! Límites conocidos de los guiones de corte: solo se tratan `-` y U+00AD seguidos de minúscula.
//! Un corte ante mayúscula (`ROC-` / `AUC`) queda como `ROC- AUC`, y un U+2010 (guion
//! tipográfico) al final de línea nunca se une a la siguiente.

use std::collections::{HashMap, HashSet};

use sp_core::{ErrorCode, SpError, SpResult};
use sp_pdf::{ImageObj, PageContent, PathObj, Rect, Rgba};

use crate::blocks::detect_align;
use crate::geom::{median, union_all};
use crate::grid::grid_tables;
use crate::order::{OrderBox, XyOrder, xy_order};
use crate::rules::{RuleLine, detect_rules};
use crate::shapes::{Shape, shapes_of};
use crate::tabbed::{TabbedGroup, split_tabbed};
use crate::tables::{is_mono_font, is_white};
use crate::{Block, ColumnLayout, Line, Table, Word, blocks, detect_tables, lines, words};

/// Banda superior e inferior de la página donde se buscan cabeceras y pies (fracción del alto).
const RUNNING_BAND: f32 = 0.08;
/// Fracción mínima de páginas en las que se repite una cabecera o pie…
const RUNNING_SHARE: f32 = 0.5;
/// …y número mínimo de páginas (en un documento de una página nada se repite).
const RUNNING_MIN_PAGES: usize = 2;
/// Un segmento es título por tamaño si su letra supera esta fracción del cuerpo…
const HEADING_SIZE: f32 = 1.05;
/// …tiene como mucho estas líneas…
const HEADING_MAX_LINES: usize = 4;
/// …y estos caracteres.
const HEADING_MAX_CHARS: usize = 200;
/// Título en negrita del tamaño del cuerpo: líneas y caracteres máximos.
const BOLD_HEADING_MAX_LINES: usize = 2;
const BOLD_HEADING_MAX_CHARS: usize = 150;
/// Niveles de título por tamaño (los tamaños menores que el tercero también son nivel 3).
const MAX_HEADING_LEVEL: u8 = 3;
/// Cambio de tamaño entre dos líneas (fracción del mayor) que parte un bloque.
const SIZE_SPLIT: f32 = 0.05;
/// Fracción de caracteres monoespaciados a partir de la cual un bloque es código.
const CODE_SHARE: f32 = 0.5;
/// Sangría mínima de primera línea (em).
const INDENT_EM: f32 = 1.0;
/// Una línea «no llena» el ancho si acaba al menos estos em antes del borde derecho del bloque.
const SHORT_EM: f32 = 2.0;
/// Línea corta que cierra frase: acaba antes de `max(esta fracción del ancho, 3 em)` del borde.
const SHORT_LINE_SHARE: f32 = 0.15;
const SHORT_LINE_EM: f32 = 3.0;
/// Línea centrada: margen libre a cada lado ≥ esto (em)…
const CENTER_INSET_EM: f32 = 2.0;
/// …y diferencia entre ambos márgenes ≤ `max(1 em, esta fracción del ancho)`.
const CENTER_TOL_SHARE: f32 = 0.1;
/// Viñeta suelta → texto a su derecha: distancia máxima (em) y desfase de línea base (fracción
/// del tamaño).
const MARKER_REACH_EM: f32 = 4.0;
const MARKER_BASELINE: f32 = 0.5;
/// Numeración a media línea de bloque: hueco mínimo (em) tras el número si el bloque no empieza
/// por otro número (evita «2023. Sin embargo…» al principio de una línea partida).
const NUMBER_GAP_EM: f32 = 0.6;
/// Dos bloques de código seguidos se unen si el hueco entre ellos no pasa de estas alturas de
/// línea y empiezan a menos de 2 em en horizontal.
const CODE_JOIN_LINES: f32 = 3.0;
/// Tolerancia (pt) al agrupar las sangrías de las viñetas en niveles.
const LIST_LEVEL_TOL: f32 = 3.0;
/// Sangría máxima (pt) de una viñeta anidada respecto a la de su nivel padre: más lejos es otra
/// columna (p. ej. «Idiomas» junto a «Aptitudes» en un CV), no un subnivel.
const LIST_NEST_MAX: f32 = 72.0;
/// Paso mínimo entre líneas de código (fracción del tamaño) para medir el interlineado.
const MIN_CODE_PITCH: f32 = 0.8;
/// Líneas en blanco máximas recuperadas entre dos líneas de código.
const MAX_CODE_BLANKS: usize = 3;
/// Espacios de sangría máximos de una línea de código.
const MAX_CODE_INDENT: usize = 40;
/// Un tamaño de título es estructural si lo usan al menos estos títulos…
const STRUCTURAL_MIN_SEGMENTS: usize = 3;
/// …en al menos estas páginas distintas (sin contar la portada).
const STRUCTURAL_MIN_PAGES: usize = 2;
/// …y al menos esta fracción de todos los títulos por tamaño (fuera de la portada).
const STRUCTURAL_MIN_SHARE: f32 = 0.1;
/// Continuación de párrafo en la misma página: hueco vertical máximo, en alturas de línea (el
/// doble espacio APA deja ~1,5).
const CONTINUE_LINES: f32 = 2.5;
/// Modo de página: hueco (en líneas) que separa dos franjas.
const FIXED_BAND_GAP_LINES: f32 = 1.5;
/// Paso de línea típico respecto al tamaño de letra del cuerpo.
const LINE_STEP: f32 = 1.2;
/// Parte del texto de una franja en rejillas o campos lado a lado para que sea fija.
const FIXED_BAND_SHARE: f32 = 0.6;
/// Parte del alto del contenido en franjas fijas para que la página sea fija.
const FIXED_PAGE_SHARE: f32 = 0.5;
/// Líneas máximas de un bloque que cuenta como campo de formulario.
const FIXED_SHORT_LINES: usize = 4;
/// Hueco (em) que separa dos campos de una misma línea en una página fija.
const FIXED_GAP_EM: f32 = 3.0;
/// Solape vertical mínimo (pt) para que dos cajas de una página fija estén en la misma fila.
const ROW_OVERLAP: f32 = 1.0;
/// Solape vertical tolerado (pt) entre dos segmentos que se continúan.
const SAME_ROW_SLACK: f32 = 2.0;
/// Peso de una imagen en el orden de lectura (cuenta como elemento alto de una columna).
const IMAGE_WEIGHT: usize = crate::order::TALL_WEIGHT;
/// Una región en columnas más baja que esta fracción de la página es un [`DocItem::Columns`];
/// las más altas son maquetación de página (`ColumnLayout`, `w:cols` en Word).
const COLUMNS_ITEM_MAX: f32 = 0.6;

/// Elemento del documento en orden de lectura.
///
/// La geometría de los bloques es orientativa: tras unir un párrafo que sigue en la página
/// siguiente, `bbox` es el de la primera página y las líneas añadidas llevan coordenadas de la
/// otra; una palabra unida por un guion de corte tiene la caja de sus dos mitades; las líneas en
/// blanco de un [`DocItem::Code`] son [`Line`] sin palabras. Úsese el texto, no las cajas.
#[derive(Debug, Clone, PartialEq)]
pub enum DocItem {
    /// Título; `level` 1..=3 (1 el mayor).
    Heading {
        level: u8,
        block: Block,
    },
    Paragraph(Block),
    /// Elemento de lista sin su viñeta o número (el escritor pone la numeración real); `level`
    /// desde 0 (como `w:ilvl`), por sangría de la viñeta dentro de la lista.
    ListItem {
        ordered: bool,
        level: u8,
        /// Marca original de una lista numerada («6.», «a)», «12)»); `None` en viñetas.
        marker: Option<String>,
        /// Borde izquierdo (pt) de la viñeta o número en el PDF, para la sangría francesa.
        marker_x: Option<f32>,
        block: Block,
    },
    /// Código: una línea del bloque por línea de código (ver [`DocItem::text`]).
    Code(Block),
    Table(Table),
    Image(ImageObj),
    PageBreak,
    /// Filas «izquierda … derecha» seguidas (p. ej. «Cargo … Nov 2025 – Sep 2026» en un CV):
    /// cada fila, su parte izquierda y su parte derecha; en Word, un párrafo por fila con una
    /// tabulación derecha en `right_edge` (pt, borde derecho del texto de la página).
    Tabbed {
        rows: Vec<(Line, Line)>,
        right_edge: f32,
    },
    /// Filete horizontal (raya bajo un título, separador) fuera de las tablas: de `x0` a `x1` en
    /// `y` (pt), con su grosor `width` (pt) y color.
    Rule {
        x0: f32,
        x1: f32,
        y: f32,
        width: f32,
        color: Rgba,
    },
    /// Forma suelta de una página fija (casilla, recuadro, raya); solo en [`PageMode::Fixed`].
    Shape(Shape),
    /// Región de columnas lado a lado más baja que el 60 % de la página (p. ej. «Aptitudes» |
    /// «Idiomas» en un CV): cada columna con sus elementos en orden de lectura (las listas no
    /// cruzan de una columna a otra). `widths` (pt), por columna: desde su borde izquierdo hasta
    /// el de la siguiente (canal incluido); la última, su propio ancho.
    Columns {
        cols: Vec<Vec<DocItem>>,
        widths: Vec<f32>,
    },
}

impl DocItem {
    /// Texto del elemento: líneas unidas con un espacio (con `'\n'` en el código); vacío para
    /// tablas, imágenes y saltos; en [`DocItem::Columns`], el de sus elementos columna a columna,
    /// unidos con `'\n'`.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            DocItem::Heading { block, .. }
            | DocItem::Paragraph(block)
            | DocItem::ListItem { block, .. } => block.text(),
            DocItem::Code(block) => join_lines(block, "\n"),
            DocItem::Columns { cols, .. } => cols
                .iter()
                .flatten()
                .map(DocItem::text)
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            DocItem::Tabbed { rows, .. } => rows
                .iter()
                .map(|(l, r)| format!("{} {}", l.text(), r.text()))
                .collect::<Vec<_>>()
                .join("\n"),
            DocItem::Table(_)
            | DocItem::Image(_)
            | DocItem::Rule { .. }
            | DocItem::Shape(_)
            | DocItem::PageBreak => String::new(),
        }
    }
}

impl Block {
    /// Texto del bloque: líneas unidas con un espacio.
    #[must_use]
    pub fn text(&self) -> String {
        join_lines(self, " ")
    }
}

fn join_lines(block: &Block, sep: &str) -> String {
    let mut out = String::new();
    for (i, line) in block.lines.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        out.push_str(&line.text());
    }
    out
}

/// Resultado del análisis.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentAnalysis {
    pub items: Vec<DocItem>,
    /// Página (desde 0) de cada elemento de `items`: donde empieza (un párrafo unido con la
    /// página siguiente cuenta en la primera; un `PageBreak`, en la página que abre).
    pub item_pages: Vec<usize>,
    /// Maquetación de cada página (en el orden en que llegaron): su región en columnas más alta.
    pub layouts: Vec<ColumnLayout>,
    /// Todas las regiones en columnas de cada página (cajas de sus columnas, de izquierda a
    /// derecha), de fuera adentro y de arriba abajo.
    pub regions: Vec<Vec<Vec<Rect>>>,
    /// Modo de cada página (en el orden en que llegaron).
    pub page_modes: Vec<PageMode>,
}

/// Cómo se escribe una página (spec 2026-12-08 §6.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageMode {
    /// El texto fluye (prosa, CV): columnas y orden por XY-cut.
    #[default]
    Flow,
    /// Formulario: cada elemento va en su posición; el orden es por filas de arriba abajo y,
    /// dentro de cada fila, de izquierda a derecha.
    Fixed,
}

/// Lo que se guarda de una página hasta el final del análisis.
#[derive(Debug)]
struct PageDraft {
    width: f32,
    height: f32,
    /// Líneas fuera de las tablas y de las bandas de cabecera y pie.
    lines: Vec<Line>,
    /// Líneas de las bandas de cabecera y pie (no entran en la detección de tablas; las que no
    /// se repiten vuelven a `lines` en `finish`).
    band: Vec<Line>,
    tables: Vec<Table>,
    /// Filas «izquierda … derecha» (separadas antes de buscar tablas).
    tabbed: Vec<TabbedGroup>,
    /// Filetes fuera de las tablas.
    rules: Vec<RuleLine>,
    images: Vec<ImageObj>,
    /// Para una página fija: rayas de escritura (todas las sueltas, también las cortas) y
    /// formas que no son rejilla.
    writing: Vec<RuleLine>,
    shapes: Vec<Shape>,
}

/// Datos de todo el documento que necesita el análisis de cada segmento.
#[derive(Debug)]
struct Ctx {
    /// Tamaño del cuerpo.
    body: f32,
    /// Palabras compuestas con guion que aparecen en el documento (normalizadas, ver
    /// [`norm_word`]): un corte de línea en su guion lo conserva.
    compounds: HashSet<String>,
}

/// Análisis de documento página a página (P24): `push_page` por cada página y `finish` al final.
/// Holgura (pt) alrededor de una tabla de rejilla para dar sus trazos por usados.
const GRID_MARGIN: f32 = 2.0;

fn grow(r: Rect, m: f32) -> Rect {
    Rect {
        x0: r.x0 - m,
        y0: r.y0 - m,
        x1: r.x1 + m,
        y1: r.y1 + m,
    }
}

fn inside(r: &Rect, outer: &Rect) -> bool {
    r.x0 >= outer.x0 && r.y0 >= outer.y0 && r.x1 <= outer.x1 && r.y1 <= outer.y1
}

#[derive(Debug, Default)]
pub struct DocumentAnalyzer {
    pages: Vec<PageDraft>,
    has_text: bool,
}

impl DocumentAnalyzer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade la página siguiente. Guarda sus líneas, tablas e imágenes (movidas, sin copiar
    /// los PNG); suelta glifos, caminos y `unreadable_ratio`: quien quiera avisar del texto
    /// ilegible (aviso del 5 %) debe leerlo **antes** de pasar la página.
    ///
    /// Primero, las tablas de rejilla real ([`grid_tables`]: formularios), que pueden tomar
    /// líneas de cualquier altura. Del resto, las del 8 % superior e inferior no entran en la
    /// detección de tablas por alineación (son candidatas a cabecera o pie, que se deciden en
    /// [`Self::finish`]).
    pub fn push_page(&mut self, page: PageContent) {
        let PageContent {
            width,
            height,
            glyphs,
            images,
            paths,
            ..
        } = page;
        self.has_text |= glyphs.iter().any(|g| !g.ch.is_whitespace());
        let rect = page_rect(width, height);
        let all = lines(words(&glyphs));
        let mut grid = grid_tables(&all, &paths, rect);
        let (band, body): (Vec<Line>, Vec<Line>) = std::mem::take(&mut grid.rest)
            .into_iter()
            .partition(|l| in_band(l, height));
        // Los trazos de las rejillas ya no cuentan para las demás detecciones, ni los rellenos
        // blancos (fondos invisibles sobre la página que no delimitan nada a la vista).
        let grid_boxes: Vec<Rect> = grid
            .tables
            .iter()
            .map(|t| grow(t.bbox, GRID_MARGIN))
            .collect();
        let free_paths: Vec<PathObj> = paths
            .iter()
            .filter(|p| !grid_boxes.iter().any(|b| inside(&p.bbox, b)))
            .filter(|p| !(p.stroke.is_none() && p.fill.is_some_and(is_white)))
            .cloned()
            .collect();
        let (tabbed, body) = split_tabbed(body, &free_paths);
        let (mut tables, rest) = detect_tables(&body, &free_paths, rect);
        tables.extend(grid.tables);
        let text: Vec<Rect> = rest
            .iter()
            .chain(&band)
            .map(|l| l.bbox)
            .chain(tabbed.iter().map(|t| t.bbox))
            .collect();
        let table_boxes: Vec<Rect> = tables.iter().map(|t| t.bbox).collect();
        let rules = detect_rules(&paths, width, &text, &table_boxes);
        self.pages.push(PageDraft {
            width,
            height,
            lines: rest,
            band,
            tables,
            tabbed,
            rules,
            images,
            writing: grid.rules,
            shapes: shapes_of(&grid.shapes),
        });
    }

    /// Termina el análisis.
    ///
    /// # Errors
    /// [`ErrorCode::NoText`] si ninguna página tiene texto (PDF escaneado: hace falta OCR).
    pub fn finish(self) -> SpResult<DocumentAnalysis> {
        self.finish_checked(|| Ok(()))
    }

    /// Como [`Self::finish`], llamando a `check` antes de analizar cada página y antes de montar
    /// el documento: si falla (cancelación, límite de tiempo) se abandona con su error.
    ///
    /// # Errors
    /// Los de [`Self::finish`] y los que devuelva `check`.
    pub fn finish_checked(
        mut self,
        mut check: impl FnMut() -> SpResult<()>,
    ) -> SpResult<DocumentAnalysis> {
        if !self.has_text {
            return Err(SpError::new(ErrorCode::NoText));
        }
        remove_running(&mut self.pages);
        let ctx = Ctx {
            body: body_size(&self.pages),
            compounds: compounds(&self.pages),
        };

        let mut pages: Vec<PageOut> = Vec::with_capacity(self.pages.len());
        let mut page_modes = Vec::with_capacity(self.pages.len());
        let mut layouts = Vec::with_capacity(self.pages.len());
        let mut regions = Vec::with_capacity(self.pages.len());
        for draft in self.pages {
            check()?;
            let (out, layout, rs) = page_items(draft, &ctx);
            page_modes.push(out.mode);
            pages.push(out);
            layouts.push(layout);
            regions.push(rs);
        }
        check()?;
        let levels = heading_levels(&pages);
        let (items, item_pages) = assemble(pages, &levels, &ctx);
        Ok(DocumentAnalysis {
            items,
            item_pages,
            layouts,
            regions,
            page_modes,
        })
    }
}

/// Analiza un documento ya extraído.
///
/// Copia cada página (también sus PNG); para no tener el documento dos veces en memoria, usa
/// [`DocumentAnalyzer`] y pásale las páginas según se extraen.
///
/// # Errors
/// [`ErrorCode::NoText`] si ninguna página tiene texto.
pub fn analyze_document(pages: &[PageContent]) -> SpResult<Vec<DocItem>> {
    let mut an = DocumentAnalyzer::new();
    for p in pages {
        an.push_page(p.clone());
    }
    Ok(an.finish()?.items)
}

fn page_rect(width: f32, height: f32) -> Rect {
    Rect {
        x0: 0.0,
        y0: 0.0,
        x1: width,
        y1: height,
    }
}

// ---------- cabeceras y pies ----------

/// Clave de una línea de cabecera o pie: tiradas de dígitos (y números romanos sueltos) → `#`.
fn running_key(text: &str) -> String {
    let t = text.trim();
    if is_roman(t) {
        return "#".into();
    }
    let mut out = String::with_capacity(t.len());
    let mut in_digits = false;
    for c in t.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            out.push(c);
            in_digits = false;
        }
    }
    out
}

fn in_band(line: &Line, height: f32) -> bool {
    line.bbox.y1 <= RUNNING_BAND * height || line.bbox.y0 >= (1.0 - RUNNING_BAND) * height
}

/// Quita las cabeceras y pies repetidos (ver el módulo).
fn remove_running(pages: &mut [PageDraft]) {
    let n = pages.len();
    let mut counts: HashMap<String, usize> = HashMap::new();
    if n >= RUNNING_MIN_PAGES {
        for p in pages.iter() {
            let keys: HashSet<String> = p
                .band
                .iter()
                .map(|l| running_key(&l.text()))
                .filter(|k| !k.is_empty())
                .collect();
            for k in keys {
                *counts.entry(k).or_default() += 1;
            }
        }
    }
    let need = RUNNING_MIN_PAGES.max((RUNNING_SHARE * n as f32).ceil() as usize);
    for p in pages.iter_mut() {
        let band = std::mem::take(&mut p.band);
        let kept = band.into_iter().filter(|l| {
            counts
                .get(&running_key(&l.text()))
                .is_none_or(|&c| c < need)
        });
        p.lines.extend(kept);
        // `blocks` espera las líneas de arriba abajo.
        p.lines.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    }
}

/// Número romano canónico (`iv`, `XII`; todo en minúsculas o todo en mayúsculas), como
/// `^(?i)m{0,3}(cm|cd|d?c{0,3})(xc|xl|l?x{0,3})(ix|iv|v?i{0,3})$` sin admitir la cadena vacía.
fn is_roman(t: &str) -> bool {
    let lower = t.chars().all(|c| "ivxlcdm".contains(c));
    let upper = t.chars().all(|c| "IVXLCDM".contains(c));
    if t.is_empty() || !(lower || upper) {
        return false;
    }
    let s = t.to_ascii_lowercase();
    let mut rest = s.as_str();
    // Millares, centenas, decenas y unidades: (uno, cinco, diez) de cada orden.
    rest = strip_repeat(rest, "m", 3);
    for (one, five, ten) in [("c", "d", "m"), ("x", "l", "c"), ("i", "v", "x")] {
        let nine = format!("{one}{ten}");
        let four = format!("{one}{five}");
        if let Some(r) = rest.strip_prefix(nine.as_str()) {
            rest = r;
        } else if let Some(r) = rest.strip_prefix(four.as_str()) {
            rest = r;
        } else {
            rest = rest.strip_prefix(five).unwrap_or(rest);
            rest = strip_repeat(rest, one, 3);
        }
    }
    rest.is_empty()
}

fn strip_repeat<'a>(mut s: &'a str, unit: &str, max: usize) -> &'a str {
    for _ in 0..max {
        match s.strip_prefix(unit) {
            Some(r) => s = r,
            None => break,
        }
    }
    s
}

// ---------- tamaños ----------

fn half_pt(v: f32) -> i32 {
    // Tamaños de letra: caben en i32; el redondeo al medio punto es la intención.
    (v * 2.0).round() as i32
}

fn is_mono(font: &str) -> bool {
    is_mono_font(&font.to_lowercase())
}

/// Tamaño del cuerpo: el tamaño (al medio punto) con más caracteres fuera del código.
fn body_size(pages: &[PageDraft]) -> f32 {
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for span in pages
        .iter()
        .flat_map(|p| &p.lines)
        .flat_map(|l| &l.words)
        .flat_map(|w| &w.spans)
        .filter(|s| !is_mono(&s.font))
    {
        *counts.entry(half_pt(span.size)).or_default() += span.text.chars().count();
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map_or(0.0, |(k, _)| k as f32 / 2.0)
}

// ---------- viñetas y numeración ----------

/// Cómo quitar la marca de lista de la primera línea de un segmento.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Strip {
    /// La primera palabra entera es la marca.
    Word,
    /// La marca son los primeros caracteres de la primera palabra (viñeta pegada al texto).
    Chars(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Marker {
    ordered: bool,
    strip: Strip,
}

fn is_bullet(c: char) -> bool {
    matches!(
        c,
        '•' | '▪'
            | '◦'
            | '\u{F0B7}'
            | '●'
            | '○'
            | '■'
            | '□'
            | '►'
            | '‣'
            | '⁃'
            | '∙'
            | '\u{F0A7}'
    )
}

fn is_dash(c: char) -> bool {
    matches!(c, '-' | '–')
}

/// `1.`, `12)`, `a)`.
fn is_number_marker(t: &str) -> bool {
    let chars: Vec<char> = t.chars().collect();
    let Some((&last, head)) = chars.split_last() else {
        return false;
    };
    match head {
        [c] if c.is_alphabetic() => last == ')',
        _ => {
            (1..=2).contains(&head.len())
                && head.iter().all(char::is_ascii_digit)
                && matches!(last, '.' | ')')
        }
    }
}

/// Marca de lista de una palabra que va sola (sin texto detrás en su línea).
fn lone_marker(w: &Word) -> Option<bool> {
    let mut cs = w.text.chars();
    match (cs.next(), cs.next()) {
        (Some(c), None) if is_bullet(c) || is_dash(c) => Some(false),
        _ if is_number_marker(&w.text) => Some(true),
        _ => None,
    }
}

/// Marca al principio de `line` (con texto detrás). `block_numbered`: la primera línea del
/// bloque empieza por un número. `first`: primera línea del bloque; `opens`: además, la anterior
/// cierra frase o no llena el ancho. Un guion solo es marca si `opens`, y un número si `first` o
/// `block_numbered`; ambos también si los sigue un hueco ≥ 0,6 em (tabulador).
fn inline_marker(line: &Line, first: bool, opens: bool, block_numbered: bool) -> Option<Marker> {
    let w0 = line.words.first()?;
    let w1 = line.words.get(1);
    let mut cs = w0.text.chars();
    let c0 = cs.next()?;
    let single = cs.next().is_none();
    let tab_after = w1.is_some_and(|w1| w1.bbox.x0 - w0.bbox.x1 >= NUMBER_GAP_EM * w0.size());
    if single && is_bullet(c0) && w1.is_some() {
        return Some(Marker {
            ordered: false,
            strip: Strip::Word,
        });
    }
    if single && is_dash(c0) && w1.is_some() && (opens || tab_after) {
        return Some(Marker {
            ordered: false,
            strip: Strip::Word,
        });
    }
    if !single && is_bullet(c0) {
        return Some(Marker {
            ordered: false,
            strip: Strip::Chars(1),
        });
    }
    if w1.is_some() && is_number_marker(&w0.text) && (first || block_numbered || tab_after) {
        return Some(Marker {
            ordered: true,
            strip: Strip::Word,
        });
    }
    None
}

/// Bloque con la marca de lista de cada línea.
#[derive(Debug)]
struct Marked {
    block: Block,
    marks: Vec<Option<Marker>>,
}

fn make_block(lines: Vec<Line>) -> Option<Block> {
    let bbox = union_all(lines.iter().map(|l| l.bbox))?;
    let align = detect_align(&lines);
    Some(Block { bbox, lines, align })
}

/// Número de sección suelto: `1.1`, `3.4.2.`, `A.1`, `2.`.
fn is_section_number(t: &str) -> bool {
    let body = t.strip_suffix('.').unwrap_or(t);
    let mut parts = body.split('.');
    let Some(first) = parts.next() else {
        return false;
    };
    let first_ok = (first.len() == 1 && first.chars().all(|c| c.is_ascii_uppercase()))
        || (1..=2).contains(&first.len()) && first.chars().all(|c| c.is_ascii_digit());
    let rest: Vec<&str> = parts.collect();
    first_ok
        && (rest.len() <= 3)
        && (!rest.is_empty() || first.chars().all(|c| c.is_ascii_digit()))
        && rest
            .iter()
            .all(|p| (1..=2).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit()))
}

/// Palabra que va sola en su línea y pertenece al texto de su derecha: viñeta o número.
fn is_lone_prefix(line: &Line) -> bool {
    match line.words.as_slice() {
        [w] => lone_marker(w).is_some() || is_section_number(&w.text),
        _ => false,
    }
}

/// Une cada viñeta o número suelto (línea de una sola palabra, que `blocks` separa de su texto
/// si el hueco pasa de 1 em) al principio de la línea que tiene a la derecha en la misma línea
/// base, y marca las líneas que empiezan por viñeta o número.
fn attach_markers(mut bs: Vec<Block>) -> Vec<Marked> {
    // destino (bloque, línea) → origen (bloque, línea).
    let mut moves: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    for (bi, b) in bs.iter().enumerate() {
        for (li, m) in b.lines.iter().enumerate() {
            if !is_lone_prefix(m) {
                continue;
            }
            let size = m.size();
            let mut best: Option<((usize, usize), f32)> = None;
            for (bj, t) in bs.iter().enumerate() {
                for (lj, l) in t.lines.iter().enumerate() {
                    if bj == bi || is_lone_prefix(l) || moves.contains_key(&(bj, lj)) {
                        continue;
                    }
                    let dist = l.bbox.x0 - m.bbox.x1;
                    let same_base =
                        (l.baseline - m.baseline).abs() <= MARKER_BASELINE * size.max(l.size());
                    if same_base
                        && dist >= -0.5
                        && dist <= MARKER_REACH_EM * size
                        && best.is_none_or(|(_, d)| dist < d)
                    {
                        best = Some(((bj, lj), dist));
                    }
                }
            }
            if let Some((target, _)) = best {
                moves.insert(target, (bi, li));
            }
        }
    }
    // Saca las palabras que se mueven (sus líneas se quedan vacías y desaparecen).
    let mut moved: HashMap<(usize, usize), Word> = HashMap::new();
    for &(bi, li) in moves.values() {
        if let Some(w) = bs[bi].lines[li].words.pop() {
            moved.insert((bi, li), w);
        }
    }

    let mut out = Vec::with_capacity(bs.len());
    for (bi, b) in bs.into_iter().enumerate() {
        let mut kept = Vec::with_capacity(b.lines.len());
        for (li, mut l) in b.lines.into_iter().enumerate() {
            if let Some(w) = moves.get(&(bi, li)).and_then(|src| moved.remove(src)) {
                l.bbox = l.bbox.union(&w.bbox);
                l.words.insert(0, w);
            }
            if !l.words.is_empty() {
                kept.push(l);
            }
        }
        let numbered = kept
            .first()
            .and_then(|l| l.words.first())
            .is_some_and(|w| is_number_marker(&w.text));
        let right = kept
            .iter()
            .map(|l| l.bbox.x1)
            .fold(f32::NEG_INFINITY, f32::max);
        let marks: Vec<Option<Marker>> = kept
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let opens = i.checked_sub(1).and_then(|p| kept.get(p)).is_none_or(|p| {
                    ends_sentence(&p.text()) || p.bbox.x1 < right - SHORT_EM * p.size()
                });
                inline_marker(l, i == 0, opens, numbered)
            })
            .collect();
        if let Some(block) = make_block(kept) {
            out.push(Marked { block, marks });
        }
    }
    out
}

/// Quita la marca de la primera línea de `lines` (la línea desaparece si se queda vacía).
fn strip_marker(lines: &mut Vec<Line>, strip: Strip) {
    let Some(first) = lines.first_mut() else {
        return;
    };
    match strip {
        Strip::Word => {
            if !first.words.is_empty() {
                first.words.remove(0);
            }
        }
        Strip::Chars(n) => {
            if let Some(w) = first.words.first_mut() {
                let len = w.text.chars().count();
                match w.slice(n..len) {
                    Some(rest) => *w = rest,
                    None => {
                        first.words.remove(0);
                    }
                }
            }
        }
    }
    if let Some(bbox) = union_all(first.words.iter().map(|w| w.bbox)) {
        first.bbox = bbox;
    } else {
        lines.remove(0);
    }
}

// ---------- guiones de corte ----------

/// Palabra normalizada para comparar compuestos: sin signos al principio ni al final, en
/// minúsculas.
fn norm_word(t: &str) -> String {
    t.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// Compuestos con guion interior (`scikit-learn`, `end-to-end`) de todo el documento.
fn compounds(pages: &[PageDraft]) -> HashSet<String> {
    pages
        .iter()
        .flat_map(|p| &p.lines)
        .flat_map(|l| &l.words)
        .map(|w| norm_word(&w.text))
        .filter(|w| w.contains('-'))
        .collect()
}

/// Qué hacer con un corte de línea tras `last` (última palabra de una línea).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Hyphen {
    /// Guion de corte: se quita y las dos mitades se unen.
    Strip,
    /// Guion de la palabra (compuesto, URL…): se conserva y se une sin espacio.
    Keep,
}

/// Decide el corte entre `last` y `next` (primera palabra de la línea siguiente).
///
/// Solo `-` y el guion blando U+00AD (que siempre se quita); U+2010 nunca se toca. Con `-`,
/// `next` debe empezar en minúscula y la letra anterior al guion ser una letra. Se conserva el
/// guion si la palabra cortada tiene `/ : . @ _ =`, cifras u otro guion (URL, rutas,
/// `end-to-`), o si el compuesto entero aparece en otro sitio del documento.
pub(crate) fn hyphen_kind(last: &str, next: &str, compounds: &HashSet<String>) -> Option<Hyphen> {
    let next_lower = next.chars().next().is_some_and(char::is_lowercase);
    if let Some(stem) = last.strip_suffix('\u{AD}') {
        return (next_lower && stem.chars().last().is_some_and(char::is_alphabetic))
            .then_some(Hyphen::Strip);
    }
    let stem = last.strip_suffix('-')?;
    if !next_lower || !stem.chars().last().is_some_and(char::is_alphabetic) {
        return None;
    }
    let technical = stem
        .chars()
        .any(|c| "/:.@_=-".contains(c) || c.is_ascii_digit());
    let compound = norm_word(&format!("{stem}-{next}"));
    if technical || compounds.contains(&compound) {
        Some(Hyphen::Keep)
    } else {
        Some(Hyphen::Strip)
    }
}

/// Une la primera palabra de `b` a la última de `a` si el corte lo pide ([`hyphen_kind`]); la
/// palabra unida conserva los tramos y cajas de ambas líneas. Devuelve `true` si `b` se ha
/// quedado sin palabras.
fn join_hyphenated(a: &mut Line, b: &mut Line, compounds: &HashSet<String>) -> bool {
    let (Some(last), Some(first)) = (a.words.last_mut(), b.words.first()) else {
        return false;
    };
    let Some(kind) = hyphen_kind(&last.text, &first.text, compounds) else {
        return false;
    };
    let next = b.words.remove(0);
    if kind == Hyphen::Strip {
        last.text.pop();
        last.char_x.pop();
        if let Some(span) = last.spans.last_mut() {
            span.text.pop();
            if span.text.is_empty() {
                last.spans.pop();
            }
        }
    }
    last.text.push_str(&next.text);
    last.char_x.extend(next.char_x);
    last.spans.extend(next.spans);
    last.bbox = last.bbox.union(&next.bbox);
    match union_all(b.words.iter().map(|w| w.bbox)) {
        Some(bbox) => {
            b.bbox = bbox;
            false
        }
        None => true,
    }
}

/// Resuelve los cortes con guion entre las líneas de `lines`.
fn dehyphenate(lines: &mut Vec<Line>, compounds: &HashSet<String>) {
    let mut i = 1;
    while i < lines.len() {
        let (head, tail) = lines.split_at_mut(i);
        if let (Some(a), Some(b)) = (head.last_mut(), tail.first_mut())
            && join_hyphenated(a, b, compounds)
        {
            lines.remove(i);
            continue;
        }
        i += 1;
    }
}

// ---------- segmentos ----------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Code,
    /// Título por tamaño (clave de medio punto).
    SizeHeading(i32, bool),
    BoldHeading,
    /// `x0` de la primera línea (para el nivel).
    List {
        ordered: bool,
        x0: f32,
    },
}

#[derive(Debug)]
struct Seg {
    block: Block,
    kind: Kind,
    /// Marca original de un elemento de lista numerada («6.», «a)»).
    marker: Option<String>,
}

/// Palabras de contenido de una línea (sin la marca de lista si es una palabra entera).
fn content_words(line: &Line, mark: Option<Marker>) -> &[Word] {
    match mark {
        Some(Marker {
            strip: Strip::Word, ..
        }) if line.words.len() > 1 => &line.words[1..],
        _ => &line.words,
    }
}

fn content_size(line: &Line, mark: Option<Marker>) -> f32 {
    content_words(line, mark)
        .iter()
        .map(Word::size)
        .fold(0.0, f32::max)
}

fn bold_only(line: &Line, mark: Option<Marker>) -> bool {
    let ws = content_words(line, mark);
    !ws.is_empty() && ws.iter().flat_map(|w| &w.spans).all(|s| s.bold)
}

/// Termina en puntuación de cierre de frase (ignorando comillas y paréntesis de cierre).
fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['”', '’', '"', '»', ')', ']', ' '])
        .ends_with(['.', ':', ';', '?', '!', '…'])
}

fn starts_lower(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_lowercase)
}

fn is_code(block: &Block) -> bool {
    let (mono, total) = block
        .lines
        .iter()
        .flat_map(|l| &l.words)
        .flat_map(|w| &w.spans)
        .fold((0usize, 0usize), |(m, t), s| {
            let n = s.text.chars().count();
            (m + if is_mono(&s.font) { n } else { 0 }, t + n)
        });
    total > 0 && mono as f32 >= CODE_SHARE * total as f32
}

/// Índices de línea antes de los que se parte el bloque (ver el módulo).
fn split_points(m: &Marked) -> Vec<usize> {
    let ls = &m.block.lines;
    let n = ls.len();
    let right = m.block.bbox.x1;
    let width = m.block.bbox.width();
    let size = |i: usize| content_size(&ls[i], m.marks[i]).max(1.0);
    let short = |i: usize, em: f32| ls[i].bbox.x1 < right - em * size(i);
    let mut cuts: Vec<bool> = vec![false; n + 1];

    // Dentro de un elemento de lista solo parte otra marca o un cambio de tamaño: sus líneas de
    // continuación pueden empezar frase nueva sin ser otro párrafo.
    let mut in_list = m.marks.first().copied().flatten().is_some();
    for i in 1..n {
        let (a, b) = (&ls[i - 1], &ls[i]);
        let (sa, sb) = (size(i - 1), size(i));
        let a_text = a.text();
        // Viñeta o número al principio.
        cuts[i] |= m.marks[i].is_some();
        // Cambio de tamaño.
        cuts[i] |= (sa - sb).abs() > SIZE_SPLIT * sa.max(sb);
        // Sangría de primera línea.
        let indented = b.bbox.x0 >= a.bbox.x0 + INDENT_EM * sb
            && ls
                .get(i + 1)
                .is_none_or(|c| b.bbox.x0 >= c.bbox.x0 + INDENT_EM * sb);
        let a_closes = ends_sentence(&a_text);
        cuts[i] |= !in_list && indented && (a_closes || (i + 1 < n && short(i - 1, SHORT_EM)));
        // Línea corta que cierra frase, seguida de una que empieza en mayúscula o cifra.
        let very_short = a.bbox.x1 < right - (SHORT_LINE_SHARE * width).max(SHORT_LINE_EM * sa);
        let b_starts_new = b
            .text()
            .chars()
            .next()
            .is_some_and(|c| c.is_uppercase() || c.is_ascii_digit());
        let ragged = matches!(m.block.align, crate::Align::Left | crate::Align::Justify);
        cuts[i] |= !in_list && ragged && a_closes && very_short && b_starts_new;
        if cuts[i] {
            in_list = m.marks[i].is_some();
        }
    }

    // Tiradas de líneas solo en negrita con aspecto de título: empiezan el bloque o siguen a una
    // línea que cierra frase o no llena el ancho, y su última línea no llena el ancho.
    let mut i = 0;
    while i < n {
        if !bold_only(&ls[i], m.marks[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && bold_only(&ls[i], m.marks[i]) {
            i += 1;
        }
        let end = i; // exclusivo
        let starts_ok = start == 0 || {
            let prev = &ls[start - 1];
            ends_sentence(&prev.text()) || short(start - 1, SHORT_EM)
        };
        let ends_ok = end == n || short(end - 1, SHORT_EM);
        if starts_ok && ends_ok {
            cuts[start] = true;
            cuts[end] = true;
        }
    }

    // Tiradas de líneas centradas (en un bloque que no está todo centrado).
    if m.block.align != crate::Align::Center {
        let centered = |i: usize| is_centred(&ls[i], m.block.bbox.x0, right, size(i));
        let flags: Vec<bool> = (0..n).map(centered).collect();
        for (i, w) in flags.windows(2).enumerate() {
            cuts[i + 1] |= w[0] != w[1];
        }
    }

    (1..n).filter(|&i| cuts[i]).collect()
}

/// Parte un bloque en segmentos y los clasifica (sin niveles de título todavía).
fn segments(m: Marked, ctx: &Ctx) -> Vec<Seg> {
    if is_code(&m.block) {
        return vec![Seg {
            block: m.block,
            kind: Kind::Code,
            marker: None,
        }];
    }
    let cuts = split_points(&m);
    let Marked { block, marks } = m;
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut lines_iter = block.lines.into_iter();
    let mut bounds = cuts;
    bounds.push(marks.len());
    let mut start = 0;
    for end in bounds {
        let chunk: Vec<Line> = lines_iter.by_ref().take(end - start).collect();
        let chunk_marks = &marks[start..end];
        start = end;
        if let Some(seg) = classify(chunk, chunk_marks, ctx) {
            out.push(seg);
        }
    }
    out
}

/// Clasifica un segmento con su marca todavía puesta; la marca solo se quita si acaba siendo un
/// elemento de lista (un título numerado conserva su número).
fn classify(mut chunk: Vec<Line>, marks: &[Option<Marker>], ctx: &Ctx) -> Option<Seg> {
    let body = ctx.body;
    let first_mark = marks.first().copied().flatten();
    let size = chunk
        .iter()
        .zip(marks)
        .map(|(l, &mk)| content_size(l, mk))
        .fold(0.0, f32::max);
    let all_bold = chunk.iter().zip(marks).all(|(l, &mk)| bold_only(l, mk));
    let x0 = chunk.first().map_or(0.0, |l| l.bbox.x0);
    let n = chunk.len();
    let text = chunk.iter().map(Line::text).collect::<Vec<_>>().join(" ");
    let chars = text.chars().count();
    let body_bold_heading = all_bold
        && size <= HEADING_SIZE * body
        && n <= BOLD_HEADING_MAX_LINES
        && chars <= BOLD_HEADING_MAX_CHARS;
    let kind = if body > 0.0
        && size > HEADING_SIZE * body
        && n <= HEADING_MAX_LINES
        && chars <= HEADING_MAX_CHARS
    {
        Kind::SizeHeading(half_pt(size), all_bold)
    } else if let Some(mk) = first_mark {
        // «1. Introducción» en negrita del cuerpo, en línea propia y sin cerrar frase: título.
        if mk.ordered && body_bold_heading && n == 1 && !ends_sentence(&text) {
            Kind::BoldHeading
        } else {
            Kind::List {
                ordered: mk.ordered,
                x0,
            }
        }
    } else if body_bold_heading {
        Kind::BoldHeading
    } else {
        Kind::Text
    };
    let mut marker = None;
    if let (Kind::List { ordered, .. }, Some(mk)) = (kind, first_mark) {
        if ordered && mk.strip == Strip::Word {
            marker = chunk
                .first()
                .and_then(|l| l.words.first())
                .map(|w| w.text.clone());
        }
        strip_marker(&mut chunk, mk.strip);
    }
    dehyphenate(&mut chunk, &ctx.compounds);
    let block = make_block(chunk)?;
    Some(Seg {
        block,
        kind,
        marker,
    })
}

// ---------- página ----------

#[derive(Debug)]
enum PageItem {
    Seg(Seg),
    Table(Table),
    Image(ImageObj),
    Tabbed(TabbedGroup),
    Rule(RuleLine),
    Shape(Shape),
    /// Región lado a lado (ver [`DocItem::Columns`]).
    Columns {
        cols: Vec<Vec<PageItem>>,
        widths: Vec<f32>,
        bbox: Rect,
    },
}

/// Pone el filete `r` en `items` (en orden de lectura): dentro de la región lado a lado que lo
/// contiene, en la columna que más solapa con él; si no, delante del primer elemento de su
/// franja horizontal que empieza por debajo de él (o del primero por debajo, o al final).
fn place_rule(items: &mut Vec<PageItem>, r: RuleLine) {
    let overlap = |b: Rect| (b.x1.min(r.x1) - b.x0.max(r.x0)).max(0.0);
    let region = items.iter().position(|it| match it {
        PageItem::Columns { bbox, .. } => {
            (bbox.y0..=bbox.y1).contains(&r.y) && overlap(*bbox) > 0.0
        }
        _ => false,
    });
    if let Some(PageItem::Columns { cols, .. }) = region.and_then(|k| items.get_mut(k)) {
        let extent = |c: &Vec<PageItem>| {
            c.iter()
                .map(PageItem::bbox)
                .map(overlap)
                .fold(0.0_f32, f32::max)
        };
        let best = cols
            .iter()
            .enumerate()
            .max_by(|a, b| extent(a.1).total_cmp(&extent(b.1)))
            .map(|(k, _)| k);
        if let Some(col) = best.and_then(|k| cols.get_mut(k)) {
            place_rule(col, r);
            return;
        }
    }
    let below = |it: &PageItem| it.bbox().y0 > r.y;
    let at = items
        .iter()
        .position(|it| below(it) && overlap(it.bbox()) > 0.0)
        .or_else(|| items.iter().position(below))
        .unwrap_or(items.len());
    items.insert(at, PageItem::Rule(r));
}

impl PageItem {
    fn bbox(&self) -> Rect {
        match self {
            PageItem::Seg(s) => s.block.bbox,
            PageItem::Table(t) => t.bbox,
            PageItem::Image(i) => i.bbox,
            PageItem::Tabbed(t) => t.bbox,
            PageItem::Rule(r) => r.bbox(),
            PageItem::Shape(sh) => sh.bbox,
            PageItem::Columns { bbox, .. } => *bbox,
        }
    }
}

/// Segmentos de la página, también los de dentro de las regiones lado a lado.
fn page_segs(items: &[PageItem]) -> Vec<&Seg> {
    let mut out = Vec::new();
    for it in items {
        match it {
            PageItem::Seg(s) => out.push(s),
            PageItem::Columns { cols, .. } => {
                for c in cols {
                    out.extend(page_segs(c));
                }
            }
            PageItem::Table(_)
            | PageItem::Image(_)
            | PageItem::Tabbed(_)
            | PageItem::Rule(_)
            | PageItem::Shape(_) => {}
        }
    }
    out
}

/// Anchos de las columnas de una región (ver [`DocItem::Columns`]).
fn column_widths(rects: &[Rect]) -> Vec<f32> {
    rects
        .iter()
        .enumerate()
        .map(|(i, r)| {
            rects
                .get(i + 1)
                .map_or(r.width(), |n| (n.x0 - r.x0).max(r.width()))
        })
        .collect()
}

#[derive(Debug)]
struct PageOut {
    items: Vec<PageItem>,
    mode: PageMode,
}

/// Lo que cuenta de cada elemento para decidir el modo de página.
struct Piece {
    bbox: Rect,
    /// Caracteres de texto.
    chars: usize,
    /// Tabla de rejilla real.
    grid: bool,
    /// Bloque de pocas líneas (etiqueta o campo de formulario).
    short_block: bool,
    is_image: bool,
}

/// Grupos de índices de `boxes` por franjas verticales: una caja entra en la franja abierta si
/// empieza antes de `gap` pt por debajo de su borde inferior (`gap` < 0 exige solaparse).
fn bands(boxes: &[Rect], gap: f32) -> Vec<Vec<usize>> {
    let mut idx: Vec<usize> = (0..boxes.len()).collect();
    idx.sort_by(|&a, &b| boxes[a].y0.total_cmp(&boxes[b].y0));
    let mut out: Vec<(f32, Vec<usize>)> = Vec::new();
    for i in idx {
        match out.last_mut() {
            Some((bottom, members)) if boxes[i].y0 < *bottom + gap => {
                *bottom = bottom.max(boxes[i].y1);
                members.push(i);
            }
            _ => out.push((boxes[i].y1, vec![i])),
        }
    }
    out.into_iter().map(|(_, m)| m).collect()
}

/// Modo de la página: `Fixed` si tiene alguna tabla de rejilla real y ≥ 50 % del alto de su
/// contenido está en franjas fijas; una franja (separada de las demás por ≥ 1,5 líneas) es fija
/// si ≥ 60 % de su texto está en rejillas reales o en bloques cortos lado a lado con otro
/// elemento de texto. En duda, `Flow`.
fn page_mode(pieces: &[Piece], body: f32) -> PageMode {
    if !pieces.iter().any(|p| p.grid) {
        return PageMode::Flow;
    }
    let boxes: Vec<Rect> = pieces.iter().map(|p| p.bbox).collect();
    let (mut fixed_h, mut total_h) = (0.0, 0.0);
    for band in bands(&boxes, FIXED_BAND_GAP_LINES * LINE_STEP * body) {
        let top = band.iter().map(|&i| boxes[i].y0).fold(f32::MAX, f32::min);
        let bottom = band.iter().map(|&i| boxes[i].y1).fold(f32::MIN, f32::max);
        let h = (bottom - top).max(0.0);
        total_h += h;
        let side_by_side = |i: usize| {
            band.iter().any(|&j| {
                j != i
                    && !pieces[j].is_image
                    && pieces[j].chars > 0
                    && boxes[i].y0 < boxes[j].y1
                    && boxes[j].y0 < boxes[i].y1
                    && (boxes[i].x1 <= boxes[j].x0 || boxes[j].x1 <= boxes[i].x0)
            })
        };
        let text: usize = band.iter().map(|&i| pieces[i].chars).sum();
        let fixed: usize = band
            .iter()
            .filter(|&&i| pieces[i].grid || (pieces[i].short_block && side_by_side(i)))
            .map(|&i| pieces[i].chars)
            .sum();
        if text > 0 && fixed as f32 >= FIXED_BAND_SHARE * text as f32 {
            fixed_h += h;
        }
    }
    if total_h > 0.0 && fixed_h >= FIXED_PAGE_SHARE * total_h {
        PageMode::Fixed
    } else {
        PageMode::Flow
    }
}

fn block_chars(b: &Block) -> usize {
    b.lines
        .iter()
        .flat_map(|l| &l.words)
        .map(|w| w.text.chars().count())
        .sum()
}

fn page_items(draft: PageDraft, ctx: &Ctx) -> (PageOut, ColumnLayout, Vec<Vec<Rect>>) {
    let PageDraft {
        width,
        height,
        lines,
        tables,
        tabbed,
        rules,
        images,
        writing,
        shapes,
        ..
    } = draft;
    let marked = attach_markers(blocks(lines));

    let pieces: Vec<Piece> = marked
        .iter()
        .map(|m| Piece {
            bbox: m.block.bbox,
            chars: block_chars(&m.block),
            grid: false,
            short_block: m.block.lines.len() <= FIXED_SHORT_LINES,
            is_image: false,
        })
        .chain(tables.iter().map(|t| Piece {
            bbox: t.bbox,
            chars: t.cells.iter().map(|c| c.text.chars().count()).sum(),
            grid: t.exact_rows,
            short_block: false,
            is_image: false,
        }))
        .chain(tabbed.iter().map(|t| {
            Piece {
                bbox: t.bbox,
                chars: t
                    .rows
                    .iter()
                    .flat_map(|(a, b)| a.words.iter().chain(&b.words))
                    .map(|w| w.text.chars().count())
                    .sum(),
                grid: false,
                short_block: false,
                is_image: false,
            }
        }))
        .chain(images.iter().map(|im| Piece {
            bbox: im.bbox,
            chars: 0,
            grid: false,
            short_block: false,
            is_image: true,
        }))
        .collect();
    if page_mode(&pieces, ctx.body) == PageMode::Fixed {
        // En una página fija, las partes de una fila «izquierda … derecha» son dos campos, cada
        // uno en su sitio (no una tabulación a la derecha).
        let mut marked = marked;
        for t in tabbed {
            for (a, b) in t.rows {
                marked.extend([a, b].into_iter().filter_map(|l| {
                    make_block(vec![l]).map(|block| Marked {
                        block,
                        marks: vec![None],
                    })
                }));
            }
        }
        let others: Vec<Rect> = tables.iter().map(|t| t.bbox).collect();
        let marked = split_fixed(marked, &others);
        return (
            fixed_items(marked, tables, images, writing, shapes, ctx),
            ColumnLayout::Single,
            Vec::new(),
        );
    }

    // Imágenes bajo el texto (fondos, marcas de agua) no entran en el XY-cut (impedirían todo
    // corte); se colocan después por su `y0`.
    let (floating, placed): (Vec<ImageObj>, Vec<ImageObj>) = images
        .into_iter()
        .partition(|im| marked.iter().any(|m| m.block.bbox.intersects(&im.bbox)));

    let mut boxes: Vec<OrderBox> = Vec::new();
    boxes.extend(
        marked
            .iter()
            .map(|m| OrderBox::of_block(&m.block, ctx.body)),
    );
    boxes.extend(tables.iter().map(|t| OrderBox::other(t.bbox, t.rows())));
    boxes.extend(tabbed.iter().map(|t| OrderBox::other(t.bbox, t.rows.len())));
    boxes.extend(
        placed
            .iter()
            .map(|im| OrderBox::other(im.bbox, IMAGE_WEIGHT)),
    );
    let XyOrder {
        order,
        layout,
        regions,
    } = xy_order(&boxes, page_rect(width, height));
    // Cada caja pertenece a la región más exterior que la contiene; solo las regiones bajas
    // (lado a lado) agrupan sus elementos.
    let mut claim: Vec<Option<(usize, usize)>> = vec![None; boxes.len()];
    for (r, reg) in regions.iter().enumerate() {
        for (c, col) in reg.cols.iter().enumerate() {
            for &i in col {
                if let Some(slot) = claim.get_mut(i)
                    && slot.is_none()
                {
                    *slot = Some((r, c));
                }
            }
        }
    }
    let short: Vec<bool> = regions
        .iter()
        .map(|r| {
            r.bbox()
                .is_some_and(|b| b.height() < COLUMNS_ITEM_MAX * height)
        })
        .collect();

    enum Src {
        Block(Marked),
        Table(Table),
        Tabbed(TabbedGroup),
        Image(ImageObj),
    }
    // Mismo orden que `boxes`.
    let mut slots: Vec<Option<Src>> = marked
        .into_iter()
        .map(Src::Block)
        .chain(tables.into_iter().map(Src::Table))
        .chain(tabbed.into_iter().map(Src::Tabbed))
        .chain(placed.into_iter().map(Src::Image))
        .map(Some)
        .collect();
    let mut items: Vec<PageItem> = Vec::with_capacity(slots.len());
    // Región lado a lado que se está llenando: (región, columnas).
    let mut open: Option<(usize, Vec<Vec<PageItem>>)> = None;
    let close = |open: &mut Option<(usize, Vec<Vec<PageItem>>)>, items: &mut Vec<PageItem>| {
        if let Some((r, mut cols)) = open.take() {
            cols.retain(|c| !c.is_empty());
            for c in &mut cols {
                join_continuations(c, &ctx.compounds);
            }
            let rects = &regions[r].rects;
            match cols.len() {
                0 => {}
                1 => items.extend(cols.into_iter().flatten()),
                _ => items.push(PageItem::Columns {
                    cols,
                    widths: column_widths(rects),
                    bbox: regions[r].bbox().unwrap_or_default(),
                }),
            }
        }
    };
    for i in order {
        let Some(src) = slots.get_mut(i).and_then(Option::take) else {
            continue;
        };
        let target: &mut Vec<PageItem> = match claim.get(i).copied().flatten() {
            Some((r, c)) if short[r] => {
                if open.as_ref().is_none_or(|(o, _)| *o != r) {
                    close(&mut open, &mut items);
                    open = Some((r, (0..regions[r].cols.len()).map(|_| Vec::new()).collect()));
                }
                match open.as_mut().and_then(|(_, cols)| cols.get_mut(c)) {
                    Some(col) => col,
                    None => &mut items,
                }
            }
            _ => {
                close(&mut open, &mut items);
                &mut items
            }
        };
        match src {
            Src::Block(m) => push_segments(target, segments(m, ctx)),
            Src::Table(t) => target.push(PageItem::Table(t)),
            Src::Tabbed(t) => target.push(PageItem::Tabbed(t)),
            Src::Image(im) => target.push(PageItem::Image(im)),
        }
    }
    close(&mut open, &mut items);
    join_continuations(&mut items, &ctx.compounds);
    for im in floating {
        let at = items
            .iter()
            .position(|it| it.bbox().y0 > im.bbox.y0)
            .unwrap_or(items.len());
        items.insert(at, PageItem::Image(im));
    }
    // Los filetes no entran en el XY-cut (no deben cambiar columnas ni cortes): cada uno va
    // delante del primer elemento de su franja horizontal que empieza por debajo de él (con
    // columnas, el de su columna); si no lo hay, delante del primero por debajo.
    for r in rules {
        place_rule(&mut items, r);
    }
    let rects = regions.into_iter().map(|r| r.rects).collect();
    (
        PageOut {
            items,
            mode: PageMode::Flow,
        },
        layout,
        rects,
    )
}

/// Trozos de una línea separados por huecos de ≥ [`FIXED_GAP_EM`] em (campos de formulario).
fn split_gaps(l: Line) -> Vec<Line> {
    let mut groups: Vec<Vec<Word>> = Vec::new();
    let mut last: Option<f32> = None;
    for w in l.words {
        let em = w.spans.first().map_or(w.bbox.height(), |s| s.size);
        match (last, groups.last_mut()) {
            (Some(x1), Some(g)) if w.bbox.x0 - x1 < FIXED_GAP_EM * em => {
                last = Some(w.bbox.x1);
                g.push(w);
            }
            _ => {
                last = Some(w.bbox.x1);
                groups.push(vec![w]);
            }
        }
    }
    groups
        .into_iter()
        .filter_map(|ws| Line::from_words(ws, l.baseline))
        .collect()
}

/// En una página fija, un bloque con huecos de campo en sus líneas o al lado de otro texto se
/// lee línea a línea (cada trozo, su propio bloque; la marca de lista va con el primero).
fn split_fixed(marked: Vec<Marked>, others: &[Rect]) -> Vec<Marked> {
    let boxes: Vec<Rect> = marked.iter().map(|m| m.block.bbox).collect();
    let beside = |i: usize, b: &Rect| {
        boxes
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, o)| o)
            .chain(others)
            .any(|o| b.y0 < o.y1 && o.y0 < b.y1 && (b.x1 <= o.x0 || o.x1 <= b.x0))
    };
    let mut out = Vec::with_capacity(marked.len());
    for (i, m) in marked.into_iter().enumerate() {
        let pieces: Vec<Vec<Line>> = m.block.lines.iter().cloned().map(split_gaps).collect();
        let split = pieces.iter().any(|p| p.len() > 1);
        if !split && (m.block.lines.len() == 1 || !beside(i, &m.block.bbox)) {
            out.push(m);
            continue;
        }
        for (li, parts) in pieces.into_iter().enumerate() {
            for (k, part) in parts.into_iter().enumerate() {
                let mark = if k == 0 {
                    m.marks.get(li).copied().flatten()
                } else {
                    None
                };
                if let Some(block) = make_block(vec![part]) {
                    out.push(Marked {
                        block,
                        marks: vec![mark],
                    });
                }
            }
        }
    }
    out
}

/// Página fija: los elementos por filas (cajas que se solapan en vertical), de arriba abajo, y
/// dentro de cada fila de izquierda a derecha; sin regiones en columnas ni uniones de párrafos.
fn fixed_items(
    marked: Vec<Marked>,
    tables: Vec<Table>,
    images: Vec<ImageObj>,
    rules: Vec<RuleLine>,
    shapes: Vec<Shape>,
    ctx: &Ctx,
) -> PageOut {
    let mut all: Vec<(Rect, Vec<PageItem>)> = Vec::new();
    for m in marked {
        let bbox = m.block.bbox;
        let mut items = Vec::new();
        push_segments(&mut items, segments(m, ctx));
        all.push((bbox, items));
    }
    all.extend(
        tables
            .into_iter()
            .map(|t| (t.bbox, vec![PageItem::Table(t)])),
    );
    all.extend(
        images
            .into_iter()
            .map(|im| (im.bbox, vec![PageItem::Image(im)])),
    );
    all.extend(
        rules
            .into_iter()
            .map(|r| (r.bbox(), vec![PageItem::Rule(r)])),
    );
    all.extend(
        shapes
            .into_iter()
            .map(|sh| (sh.bbox, vec![PageItem::Shape(sh)])),
    );
    let boxes: Vec<Rect> = all.iter().map(|(b, _)| *b).collect();
    let mut slots: Vec<Option<Vec<PageItem>>> = all.into_iter().map(|(_, it)| Some(it)).collect();
    let mut items = Vec::new();
    for mut row in bands(&boxes, -ROW_OVERLAP) {
        row.sort_by(|&a, &b| boxes[a].x0.total_cmp(&boxes[b].x0));
        for i in row {
            items.extend(slots[i].take().unwrap_or_default());
        }
    }
    PageOut {
        items,
        mode: PageMode::Fixed,
    }
}

/// Une en la página un párrafo (o elemento de lista) que no cierra frase con el párrafo que lo
/// sigue justo debajo si este empieza en minúscula: `blocks` corta a veces un párrafo a doble
/// espacio cuando la página tiene pocas líneas de ese tamaño para fijar el paso típico.
fn join_continuations(items: &mut Vec<PageItem>, compounds: &HashSet<String>) {
    let mut i = 1;
    while i < items.len() {
        let joins = match (&items[i - 1], &items[i]) {
            (PageItem::Seg(a), PageItem::Seg(b)) => {
                matches!(a.kind, Kind::Text | Kind::List { .. })
                    && b.kind == Kind::Text
                    && !ends_sentence(&a.block.text())
                    && starts_lower(&b.block.text())
                    && !ends_centred(&a.block, &b.block)
                    && below(&a.block, &b.block)
            }
            _ => false,
        };
        if joins
            && let PageItem::Seg(b) = items.remove(i)
            && let Some(PageItem::Seg(a)) = items.get_mut(i - 1)
        {
            let mut lines = std::mem::take(&mut a.block.lines);
            lines.extend(b.block.lines);
            dehyphenate(&mut lines, compounds);
            if let Some(block) = make_block(lines) {
                a.block = block;
            }
            continue;
        }
        i += 1;
    }
}

/// Línea centrada entre `left` y `right`: margen libre a cada lado ≥ 2 em y ambos márgenes
/// parecidos (≤ `max(1 em, 10 % del ancho)`).
fn is_centred(l: &Line, left: f32, right: f32, em: f32) -> bool {
    let (li, ri) = (l.bbox.x0 - left, right - l.bbox.x1);
    li >= CENTER_INSET_EM * em
        && ri >= CENTER_INSET_EM * em
        && (li - ri).abs() <= em.max(CENTER_TOL_SHARE * (right - left))
}

/// La última línea de `a` está centrada en la caja común de `a` y `b` (un título centrado no
/// continúa en el párrafo de debajo).
fn ends_centred(a: &Block, b: &Block) -> bool {
    let (left, right) = (a.bbox.x0.min(b.bbox.x0), a.bbox.x1.max(b.bbox.x1));
    a.lines
        .last()
        .is_some_and(|l| is_centred(l, left, right, l.size().max(1.0)))
}

/// `b` está justo debajo de `a`: se solapan en horizontal y el hueco no pasa de
/// [`CONTINUE_LINES`] alturas de línea.
fn below(a: &Block, b: &Block) -> bool {
    let line_h = a.lines.last().map_or(0.0, |l| l.bbox.height()).max(1.0);
    let gap = b.bbox.y0 - a.bbox.y1;
    let overlap = a.bbox.x1.min(b.bbox.x1) - a.bbox.x0.max(b.bbox.x0);
    overlap > 0.0 && gap >= -SAME_ROW_SLACK && gap <= CONTINUE_LINES * line_h
}

/// Añade los segmentos, uniendo bloques de código seguidos (las líneas en blanco del código
/// separan bloques).
fn push_segments(items: &mut Vec<PageItem>, segs: Vec<Seg>) {
    for seg in segs {
        if seg.kind == Kind::Code
            && let Some(PageItem::Seg(prev)) = items.last_mut()
            && prev.kind == Kind::Code
        {
            let line_h = prev
                .block
                .lines
                .last()
                .map_or(0.0, |l| l.bbox.height())
                .max(1.0);
            let gap = seg.block.bbox.y0 - prev.block.bbox.y1;
            let em = seg.block.lines.first().map_or(1.0, Line::size);
            let aligned = (seg.block.bbox.x0 - prev.block.bbox.x0).abs() <= 2.0 * em;
            if gap >= 0.0 && gap <= CODE_JOIN_LINES * line_h && aligned {
                let mut lines = std::mem::take(&mut prev.block.lines);
                lines.extend(seg.block.lines);
                if let Some(b) = make_block(lines) {
                    prev.block = b;
                }
                continue;
            }
        }
        items.push(PageItem::Seg(seg));
    }
}

/// Recupera en un bloque de código las líneas en blanco (por el paso de línea base: el menor
/// paso ≥ 0,8 × tamaño es una línea; cada paso entero de más es una línea en blanco, como mucho
/// [`MAX_CODE_BLANKS`]) y la sangría (espacios = desplazamiento desde el borde izquierdo del
/// bloque ÷ mediana del avance de los caracteres, como mucho [`MAX_CODE_INDENT`]). Las líneas
/// en blanco son [`Line`] sin palabras.
fn code_layout(mut block: Block) -> Block {
    let mut advances: Vec<f32> = block
        .lines
        .iter()
        .flat_map(|l| &l.words)
        .flat_map(|w| w.char_x.iter())
        .map(|&(a, b)| b - a)
        .filter(|&w| w > 0.0)
        .collect();
    let advance = median(&mut advances).unwrap_or(0.0);
    let mut sizes: Vec<f32> = block.lines.iter().map(Line::size).collect();
    let size = median(&mut sizes).unwrap_or(0.0);
    let x_ref = block.bbox.x0;
    let steps: Vec<f32> = block
        .lines
        .windows(2)
        .map(|w| w[1].baseline - w[0].baseline)
        .collect();
    let pitch = steps
        .iter()
        .copied()
        .filter(|&s| s >= MIN_CODE_PITCH * size && s > 0.0)
        .fold(f32::INFINITY, f32::min);
    let mut out = Vec::with_capacity(block.lines.len());
    for (i, mut line) in std::mem::take(&mut block.lines).into_iter().enumerate() {
        if let (Some(&step), Some(prev)) = (i.checked_sub(1).and_then(|p| steps.get(p)), out.last())
            && pitch.is_finite()
        {
            let prev: &Line = prev;
            let base = prev.baseline;
            // Pasos de línea: unos pocos; el redondeo es la intención.
            let blanks = ((step / pitch).round() as usize)
                .saturating_sub(1)
                .min(MAX_CODE_BLANKS);
            for k in 1..=blanks {
                let y = base + pitch * k as f32;
                out.push(Line {
                    bbox: Rect {
                        x0: x_ref,
                        y0: y,
                        x1: x_ref,
                        y1: y,
                    },
                    baseline: y,
                    words: Vec::new(),
                });
            }
        }
        if advance > 0.0 {
            // Columnas de sangría: pocas; el redondeo es la intención.
            let n =
                (((line.bbox.x0 - x_ref) / advance).round().max(0.0) as usize).min(MAX_CODE_INDENT);
            if let Some(w) = line.words.first_mut()
                && n > 0
            {
                indent_word(w, n);
            }
        }
        out.push(line);
    }
    block.lines = out;
    block
}

/// Antepone `n` espacios a la palabra (con su tramo y su extensión por carácter).
fn indent_word(w: &mut Word, n: usize) {
    let pad = " ".repeat(n);
    w.text.insert_str(0, &pad);
    if let Some(span) = w.spans.first_mut() {
        span.text.insert_str(0, &pad);
    }
    let x0 = w.bbox.x0;
    w.char_x.splice(0..0, std::iter::repeat_n((x0, x0), n));
}

// ---------- documento ----------

/// Clave de estilo de un título por tamaño: (medio punto, todo en negrita).
type StyleKey = (i32, bool);

/// Niveles de título del documento.
#[derive(Debug)]
struct Levels {
    /// Clave de estilo → nivel de los títulos por tamaño.
    by_size: HashMap<StyleKey, u8>,
    /// Nivel de los títulos en negrita del tamaño del cuerpo.
    bold: u8,
}

fn clamp_level(n: usize) -> u8 {
    u8::try_from(n.clamp(1, usize::from(MAX_HEADING_LEVEL))).unwrap_or(MAX_HEADING_LEVEL)
}

/// Niveles de los títulos.
///
/// La clave de estilo es `(medio punto, todo en negrita)`. Una clave es **estructural** si la
/// usan al menos [`STRUCTURAL_MIN_SEGMENTS`] títulos en al menos [`STRUCTURAL_MIN_PAGES`]
/// páginas distintas y al menos [`STRUCTURAL_MIN_SHARE`] de los títulos por tamaño, sin contar la
/// página 0 (portada). Las estructurales, de mayor a menor tamaño y a igual tamaño la negrita
/// antes, son los niveles 1..3; una que no lo es toma `1 + (estructurales por encima de ella)`;
/// sin ninguna estructural, se ordenan todas. El título en negrita del cuerpo va debajo:
/// `min(tamaños distintos ordenados + 1, 3)`.
fn heading_levels(pages: &[PageOut]) -> Levels {
    let mut uses: HashMap<StyleKey, (usize, HashSet<usize>)> = HashMap::new();
    for (p, page) in pages.iter().enumerate() {
        for seg in page_segs(&page.items) {
            if let Seg {
                kind: Kind::SizeHeading(k, bold),
                ..
            } = seg
            {
                let e = uses.entry((*k, *bold)).or_default();
                if p > 0 {
                    e.0 += 1;
                    e.1.insert(p);
                }
            }
        }
    }
    let total: usize = uses.values().map(|(n, _)| n).sum();
    // Por encima = mayor tamaño, o igual tamaño y negrita frente a regular.
    let rank = |a: &StyleKey, b: &StyleKey| b.0.cmp(&a.0).then(b.1.cmp(&a.1));
    let mut all: Vec<StyleKey> = uses.keys().copied().collect();
    all.sort_unstable_by(rank);
    let structural: Vec<StyleKey> = all
        .iter()
        .copied()
        .filter(|k| {
            uses.get(k).is_some_and(|(n, ps)| {
                *n >= STRUCTURAL_MIN_SEGMENTS
                    && ps.len() >= STRUCTURAL_MIN_PAGES
                    && *n as f32 >= STRUCTURAL_MIN_SHARE * total as f32
            })
        })
        .collect();
    let ranked: &[StyleKey] = if structural.is_empty() {
        &all
    } else {
        &structural
    };
    let by_size = all
        .iter()
        .map(|k| {
            let level = match ranked.iter().position(|r| r == k) {
                Some(i) => clamp_level(i + 1),
                None => clamp_level(
                    1 + ranked
                        .iter()
                        .filter(|r| rank(r, k) == std::cmp::Ordering::Less)
                        .count(),
                ),
            };
            (*k, level)
        })
        .collect();
    let mut sizes: Vec<i32> = ranked.iter().map(|k| k.0).collect();
    sizes.dedup();
    Levels {
        by_size,
        bold: clamp_level(sizes.len() + 1),
    }
}

/// Niveles de lista de una página: por tiradas de elementos seguidos, cada sangría distinta
/// (a ±3 pt) es un nivel, de izquierda a derecha.
fn list_levels(items: &[PageItem]) -> Vec<u8> {
    let mut levels = vec![0u8; items.len()];
    let mut i = 0;
    while i < items.len() {
        let x0_of = |it: &PageItem| match it {
            PageItem::Seg(Seg {
                kind: Kind::List { x0, .. },
                ..
            }) => Some(*x0),
            _ => None,
        };
        if x0_of(&items[i]).is_none() {
            i += 1;
            continue;
        }
        let start = i;
        while i < items.len() && x0_of(&items[i]).is_some() {
            i += 1;
        }
        let mut xs: Vec<f32> = items[start..i].iter().filter_map(x0_of).collect();
        xs.sort_by(f32::total_cmp);
        let mut clusters: Vec<f32> = Vec::new();
        for x in xs {
            if clusters.last().is_none_or(|&c| x - c > LIST_LEVEL_TOL) {
                clusters.push(x);
            }
        }
        for (j, it) in items[start..i].iter().enumerate() {
            if let Some(x) = x0_of(it) {
                let lvl = clusters
                    .iter()
                    .filter(|&&c| x - c > LIST_LEVEL_TOL && x - c <= LIST_NEST_MAX)
                    .count();
                levels[start + j] = u8::try_from(lvl).unwrap_or(u8::MAX);
            }
        }
    }
    levels
}

/// Elementos de una página o de una columna, con sus niveles de lista.
fn to_doc_items(items: Vec<PageItem>, levels: &Levels) -> Vec<DocItem> {
    let list = list_levels(&items);
    items
        .into_iter()
        .zip(list)
        .map(|(it, lvl)| to_doc_item(it, lvl, levels))
        .collect()
}

fn to_doc_item(it: PageItem, list_level: u8, levels: &Levels) -> DocItem {
    match it {
        PageItem::Table(t) => DocItem::Table(t),
        PageItem::Image(im) => DocItem::Image(im),
        PageItem::Tabbed(t) => DocItem::Tabbed {
            rows: t.rows,
            right_edge: t.right_edge,
        },
        PageItem::Shape(sh) => DocItem::Shape(sh),
        PageItem::Rule(r) => DocItem::Rule {
            x0: r.x0,
            x1: r.x1,
            y: r.y,
            width: r.width,
            color: r.color,
        },
        PageItem::Columns { cols, widths, .. } => DocItem::Columns {
            cols: cols.into_iter().map(|c| to_doc_items(c, levels)).collect(),
            widths,
        },
        PageItem::Seg(Seg {
            block,
            kind,
            marker,
        }) => match kind {
            Kind::Text => DocItem::Paragraph(block),
            Kind::Code => DocItem::Code(code_layout(block)),
            Kind::BoldHeading => DocItem::Heading {
                level: levels.bold,
                block,
            },
            Kind::SizeHeading(k, bold) => DocItem::Heading {
                level: levels
                    .by_size
                    .get(&(k, bold))
                    .copied()
                    .unwrap_or(MAX_HEADING_LEVEL),
                block,
            },
            Kind::List { ordered, x0 } => DocItem::ListItem {
                ordered,
                level: list_level,
                marker,
                marker_x: Some(x0),
                block,
            },
        },
    }
}

/// `next` continúa a `prev` (párrafo o elemento de lista sin cerrar → párrafo en minúscula).
fn continues(prev: Option<&DocItem>, next: &DocItem) -> bool {
    let prev_block = match prev {
        Some(DocItem::Paragraph(b) | DocItem::ListItem { block: b, .. }) => b,
        _ => return false,
    };
    let DocItem::Paragraph(next_block) = next else {
        return false;
    };
    !ends_sentence(&prev_block.text()) && starts_lower(&next_block.text())
}

/// Añade las líneas de `next` al bloque de `prev`, resolviendo el guion de corte entre ambas
/// (la caja sigue siendo la de la primera página: las coordenadas de dos páginas no se mezclan).
fn merge_into(prev: &mut DocItem, next: Block, compounds: &HashSet<String>) {
    if let DocItem::Paragraph(b) | DocItem::ListItem { block: b, .. } = prev {
        let mut lines = std::mem::take(&mut b.lines);
        let joined_at = lines.len();
        lines.extend(next.lines);
        if joined_at > 0 && joined_at < lines.len() {
            let (head, tail) = lines.split_at_mut(joined_at);
            if let (Some(a), Some(c)) = (head.last_mut(), tail.first_mut())
                && join_hyphenated(a, c, compounds)
            {
                lines.remove(joined_at);
            }
        }
        b.lines = lines;
    }
}

/// Elementos del documento y la página de cada uno.
fn assemble(pages: Vec<PageOut>, levels: &Levels, ctx: &Ctx) -> (Vec<DocItem>, Vec<usize>) {
    let mut out: Vec<DocItem> = Vec::new();
    let mut at: Vec<usize> = Vec::new();
    let mut prev_mode = PageMode::Flow;
    for (p, page) in pages.into_iter().enumerate() {
        if page.items.is_empty() {
            continue;
        }
        // Un párrafo no sigue de una página fija a otra ni entra o sale de una.
        let may_continue = page.mode == PageMode::Flow && prev_mode == PageMode::Flow;
        prev_mode = page.mode;
        let mut first = true;
        for item in to_doc_items(page.items, levels) {
            if first && !out.is_empty() {
                if may_continue && continues(out.last(), &item) {
                    if let (Some(prev), DocItem::Paragraph(b)) = (out.last_mut(), item) {
                        merge_into(prev, b, &ctx.compounds);
                    }
                    first = false;
                    continue;
                }
                out.push(DocItem::PageBreak);
                at.push(p);
            }
            first = false;
            out.push(item);
            at.push(p);
        }
    }
    (out, at)
}
