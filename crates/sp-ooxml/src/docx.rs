//! Escritor docx propio (sobre `zip` y XML escrito a mano, como el de pptx): párrafos que
//! fluyen a partir del análisis de documento de `sp-reflow`.
//!
//! - **Página**: una sección con el tamaño y los márgenes del PDF ([`PageSetup`], que
//!   [`PageStats`] calcula página a página) y `w:cols w:num="2"` si la mayoría de las páginas
//!   tiene dos columnas que cubren más del 60 % de su alto.
//! - **Estilos**: `Normal` con la fuente y el tamaño del cuerpo; `Heading1..3` con los de los
//!   títulos de cada nivel (lo más frecuente por caracteres). Cada tramo lleva además su fuente,
//!   tamaño, negrita, cursiva y color explícitos (`w:rFonts`, `w:sz`, `w:b`, `w:i`, `w:color`).
//! - **Párrafos**: alineación del bloque; interlineado `w:lineRule="exact"` (o `atLeast` si el
//!   paso deja menos de 1,15 em a la letra más grande del párrafo) con `w:line` =
//!   paso de línea base mediano del bloque (en bloques de una línea, la mediana del documento
//!   para ese tamaño de letra); sangría de primera línea si la primera línea empieza más a la
//!   derecha que la segunda; espacio antes = hueco vertical del PDF respecto al elemento anterior
//!   de la misma página (menos lo que el paso de línea ya pone sobre el texto), sin espacio
//!   después.
//! - **Listas**: numeración real (`w:numPr` + `word/numbering.xml`); las numeradas empiezan en
//!   el número de su marca original (`6.` → `w:start` 6) con su formato (`decimal`,
//!   `lowerLetter`, `upperRoman`…) y su puntuación (`%1.`, `%1)`, `(%1)`).
//! - **Código**: un párrafo en `Courier New` con `w:br` entre líneas (las líneas en blanco del
//!   bloque son saltos sin texto; la sangría va como espacios conservados).
//! - **Tablas**: `w:tbl` con la rejilla de la tabla (`gridSpan` / `vMerge` para las celdas
//!   combinadas), el relleno de cada celda y bordes solo en las regladas.
//! - **Imágenes**: en línea, a su tamaño (reducidas solo si no caben en la columna).
//! - **Regiones lado a lado** ([`DocItem::Columns`]): una tabla de una fila sin bordes ni
//!   márgenes de celda, una celda por columna con sus títulos, listas y párrafos (las listas se
//!   cierran en cada borde de columna).
//!
//! Todo el texto se escapa y se quitan los caracteres que XML 1.0 no admite.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use sp_core::SpResult;
use sp_pdf::{ImageObj, PageContent, Rect, Rgba};
use sp_reflow::{
    Align, Block, Border, Cell, CellBorders, ColumnLayout, DocItem, DocumentAnalysis, Line,
    PageMode, Span, Table, TableKind,
};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::pptx::{xml_escape, zip_err};
use crate::units::{FontChoice, office_font};

mod fixed;

/// Twips (1/20 pt) por punto.
const TWIPS_PER_PT: f32 = 20.0;
/// EMU por punto.
const EMU_PER_PT: f32 = 12_700.0;
/// Tamaño de página admitido por Word, en twips (0,5" … 22").
const MIN_PAGE_TWIPS: u32 = 720;
const MAX_PAGE_TWIPS: u32 = 31_680;
/// Margen por defecto (pt) si no hay texto del que medirlo.
const DEFAULT_MARGIN: f32 = 72.0;
/// Margen mínimo (pt) y máximo (fracción de la dimensión) que se acepta del PDF.
const MIN_MARGIN: f32 = 18.0;
const MAX_MARGIN_SHARE: f32 = 0.3;
/// Percentil de los márgenes de las páginas que se toma en documentos de varias páginas.
const MARGIN_PERCENTILE: f32 = 0.15;
/// Hueco que Word deja sobre la primera línea de una página además de la caja del glifo del PDF
/// (em del glifo más alto); se descuenta del margen superior.
const TOP_LEADING_EM: f32 = 0.2;
/// Holgura inferior, en líneas del glifo más bajo: un desfase vertical de pocos puntos respecto
/// al PDF (fuente sustituta, primera línea más alta que su hueco) no manda la última línea de la
/// página a la siguiente.
const BOTTOM_SLACK_LINES: f32 = 0.5;
/// Tablas e imágenes más anchas que esta fracción de la página (fondos) no cuentan para los
/// márgenes.
const FULL_WIDTH_SHARE: f32 = 0.9;
/// Banda superior e inferior (fracción del alto) cuyo texto no cuenta para los márgenes
/// verticales: ahí están las cabeceras y pies, que el análisis quita.
const RUNNING_BAND: f32 = 0.08;
/// Dos columnas cuentan si cubren más de esta fracción del alto de la página…
const COLUMNS_MIN_HEIGHT: f32 = 0.6;
/// Separación entre columnas (twips, 0,5").
const COLUMN_SPACE: u32 = 720;
/// Fuente y tamaño (medios puntos) si el documento no tiene cuerpo.
const DEFAULT_FONT: &str = "Calibri";
const DEFAULT_HALF_PTS: u32 = 22;
/// Fuente de los bloques de código.
const CODE_FONT: &str = "Courier New";
/// Paso de línea base (em) si el documento no tiene ninguno medido.
const DEFAULT_STEP_EM: f32 = 1.15;
/// Límites del interlineado mínimo (`w:line` en twips con `atLeast`).
const MIN_LINE: u32 = 60;
const MAX_LINE: u32 = 2_000;
/// Pasos de línea base aceptados para medir el interlineado (en em): fuera de ahí es un salto
/// entre páginas o entre columnas.
const MIN_STEP_EM: f32 = 0.8;
const MAX_STEP_EM: f32 = 3.5;
/// Sangría de primera línea mínima (em) y máxima (pt).
const MIN_FIRST_INDENT_EM: f32 = 0.5;
const MAX_FIRST_INDENT_PT: f32 = 72.0;
/// Espacio antes de un elemento: el hueco vertical del PDF respecto al anterior, menos el que ya
/// da el interlineado, como mucho esto (pt). Un hueco negativo (otra página u otra columna) o
/// mayor que [`MAX_GAP_SHARE`] del alto de la página no se mide.
const MAX_BEFORE_PT: f32 = 36.0;
const MAX_GAP_SHARE: f32 = 0.5;
/// Espacio antes de un título cuyo hueco con el anterior no se pudo medir en la misma página
/// (twips).
const HEADING_BEFORE: u32 = 240;
/// Columnas que Word admite en una tabla; con más, no abre el documento.
const MAX_TABLE_COLS: usize = 63;
/// Párrafo vacío de 1 pt: separa dos tablas, cierra una celda o el cuerpo tras una tabla sin
/// ocupar una línea entera (que podría empujar la tabla a la página siguiente).
const SPACER_P: &str = concat!(
    r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/>"#,
    r#"<w:rPr><w:sz w:val="2"/><w:szCs w:val="2"/></w:rPr></w:pPr></w:p>"#
);
/// Niveles de lista de Word.
const LIST_LEVELS: usize = 9;
/// Una imagen se centra si su centro dista menos de esta fracción del ancho de la página del
/// centro de la página.
const CENTER_TOL: f32 = 0.05;

/// Página de la sección: tamaño, márgenes y columnas, en puntos.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSetup {
    pub width_pt: f32,
    pub height_pt: f32,
    /// Márgenes como distancias: `x0` izquierdo, `y0` superior, `x1` derecho, `y1` inferior.
    pub margins: Rect,
    /// 1 o 2.
    pub columns: u8,
}

/// Tamaño y caja de texto de una página.
#[derive(Debug, Clone, Copy)]
struct PageBox {
    width: f32,
    height: f32,
    /// Extensión horizontal de todo el texto.
    text_x: Option<(f32, f32)>,
    /// Extensión vertical de todo el texto…
    text_y: Option<(f32, f32)>,
    /// …y del texto fuera de las bandas de cabecera y pie.
    body_y: Option<(f32, f32)>,
    /// Tamaño de letra del glifo más bajo.
    bottom_size: f32,
    /// Tamaño de letra del glifo más alto: de todo el texto y fuera de las bandas.
    top_size: f32,
    body_top_size: f32,
}

/// Medidas de página para [`PageSetup`]: se le pasa cada página (antes de soltarla) y al final
/// el análisis (maquetación de columnas, tablas e imágenes).
#[derive(Debug, Default)]
pub struct PageStats {
    pages: Vec<PageBox>,
}

fn extend(acc: Option<(f32, f32)>, lo: f32, hi: f32) -> Option<(f32, f32)> {
    Some(acc.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))))
}

/// Mediana (con un número par de valores, la media de los dos centrales).
fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    let n = v.len();
    Some(if n.is_multiple_of(2) {
        f32::midpoint(v[n / 2 - 1], v[n / 2])
    } else {
        v[n / 2]
    })
}

/// Percentil bajo (`share` ∈ 0..1) de `v`: el valor en la posición `⌊share·(n−1)⌋` ordenada.
fn low_percentile(v: &mut [f32], share: f32) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    // Índice pequeño: el redondeo hacia abajo es la intención.
    let i = (share * (v.len() - 1) as f32).floor() as usize;
    v.get(i).copied()
}

impl PageStats {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Mide la página siguiente (tamaño y extensión del texto no girado).
    pub fn push(&mut self, page: &PageContent) {
        let (mut text_x, mut text_y, mut body_y) = (None, None, None);
        let mut bottom = (f32::NEG_INFINITY, 0.0_f32);
        let mut first = (f32::INFINITY, 0.0_f32);
        let mut body_first = (f32::INFINITY, 0.0_f32);
        let (top, low) = (
            RUNNING_BAND * page.height,
            (1.0 - RUNNING_BAND) * page.height,
        );
        for g in &page.glyphs {
            if g.ch.is_whitespace() || g.rotation_deg.abs() > 1.0 {
                continue;
            }
            text_x = extend(text_x, g.bbox.x0, g.bbox.x1);
            text_y = extend(text_y, g.bbox.y0, g.bbox.y1);
            if g.bbox.y1 > bottom.0 {
                bottom = (g.bbox.y1, g.size);
            }
            if g.bbox.y0 < first.0 {
                first = (g.bbox.y0, g.size);
            }
            if g.bbox.y0 >= top && g.bbox.y1 <= low {
                body_y = extend(body_y, g.bbox.y0, g.bbox.y1);
                if g.bbox.y0 < body_first.0 {
                    body_first = (g.bbox.y0, g.size);
                }
            }
        }
        self.pages.push(PageBox {
            width: page.width,
            height: page.height,
            text_x,
            text_y,
            body_y,
            bottom_size: bottom.1,
            top_size: first.1,
            body_top_size: body_first.1,
        });
    }

    /// Página de la sección.
    ///
    /// - Tamaño: el de la primera página.
    /// - Márgenes, medidos en cada página (y, en horizontal, también sobre las tablas e imágenes
    ///   del análisis que no ocupan casi toda la página), con media línea de holgura abajo. En una
    ///   sola página, sobre todo el texto. En varias, el percentil 15 de cada lado (lo que más se
    ///   acerca al borde sin que mande una sola página rara); en horizontal sobre el texto y en
    ///   vertical sobre los elementos que se escriben en cada página (sin las cabeceras y pies
    ///   que el análisis quitó, con lo que conservó aunque caiga en sus bandas). Siempre entre
    ///   18 pt y el 30 % de la dimensión; si el inferior llega al 30 % (todas las páginas acaban
    ///   pronto), se usa el superior.
    /// - Dos columnas si en más de la mitad de las páginas hay exactamente dos que cubren > 60 %
    ///   del alto.
    #[must_use]
    pub fn setup(&self, analysis: &DocumentAnalysis) -> PageSetup {
        self.setup_flow(analysis)
    }

    /// Tamaño (ancho, alto en pt) de cada página fija del análisis; `None` en las que fluyen.
    /// Para [`write_docx_fixed`].
    #[must_use]
    pub fn fixed_pages(&self, analysis: &DocumentAnalysis) -> Vec<Option<(f32, f32)>> {
        self.pages
            .iter()
            .zip(&analysis.page_modes)
            .map(|(p, m)| (*m == PageMode::Fixed).then_some((p.width, p.height)))
            .collect()
    }

    fn setup_flow(&self, analysis: &DocumentAnalysis) -> PageSetup {
        let (width, height) = self
            .pages
            .first()
            .map_or((612.0, 792.0), |p| (p.width, p.height));
        let mut extents: Vec<Option<(f32, f32)>> = self.pages.iter().map(|p| p.text_x).collect();
        // Extensión vertical de lo que se escribe en cada página (sin cabeceras ni pies que el
        // análisis quitó, pero con lo que conservó aunque caiga en sus bandas).
        let mut kept_y: Vec<Option<(f32, f32)>> = vec![None; self.pages.len()];
        for (it, &page) in analysis.items.iter().zip(&analysis.item_pages) {
            if let (Some(b), Some(slot)) = (item_bbox(it), kept_y.get_mut(page)) {
                *slot = extend(*slot, b.y0, b.y1);
            }
        }
        for (it, &page) in analysis.items.iter().zip(&analysis.item_pages) {
            let (Some(p), Some(slot)) = (self.pages.get(page), extents.get_mut(page)) else {
                continue;
            };
            let bbox = match it {
                DocItem::Table(t) => t.bbox,
                DocItem::Image(im) => im.bbox,
                _ => continue,
            };
            if bbox.width() <= FULL_WIDTH_SHARE * p.width && bbox.x0 >= 0.0 && bbox.x1 <= p.width {
                *slot = extend(*slot, bbox.x0, bbox.x1);
            }
        }
        let mut sides: [Vec<f32>; 4] = Default::default();
        let multi = self.pages.len() > 1;
        for ((p, ext), kept) in self.pages.iter().zip(&extents).zip(&kept_y) {
            if let Some((x0, x1)) = ext {
                sides[0].push(*x0);
                sides[2].push(p.width - x1);
            }
            let (vertical, top_size) = match (multi, kept) {
                (false, _) => (p.text_y, p.top_size),
                (true, Some((y0, y1))) => {
                    let size = if *y0 < RUNNING_BAND * p.height {
                        p.top_size
                    } else {
                        p.body_top_size
                    };
                    (Some((*y0, *y1)), size)
                }
                (true, None) => (p.body_y, p.body_top_size),
            };
            if let Some((y0, y1)) = vertical {
                // Word deja sobre la primera línea más hueco que la caja del glifo del PDF
                // (~0,2 em): sin descontarlo, todo el texto baja y la última línea no cabe.
                sides[1].push(y0 - TOP_LEADING_EM * top_size);
                sides[3].push(p.height - y1 - BOTTOM_SLACK_LINES * p.bottom_size);
            }
        }
        let pick = |v: &mut Vec<f32>, dim: f32| {
            low_percentile(v, MARGIN_PERCENTILE)
                .unwrap_or(DEFAULT_MARGIN)
                .clamp(MIN_MARGIN, (MAX_MARGIN_SHARE * dim).max(MIN_MARGIN))
        };
        let [mut l, mut t, mut r, mut b] = sides;
        let top = pick(&mut t, height);
        // Si todas las páginas acaban pronto, el margen inferior medido llega al tope del 30 %:
        // no es un margen sino espacio vacío; se usa el superior (o el de por defecto).
        let max_margin = (MAX_MARGIN_SHARE * height).max(MIN_MARGIN);
        // Cada página del PDF empieza una página de Word: el margen inferior deja sitio a la
        // página que más baja (con un percentil, las páginas por debajo se desbordarían a una
        // página casi vacía).
        let bottom = match low_percentile(&mut b, 0.0) {
            Some(v) if v >= max_margin => {
                if top < max_margin {
                    top
                } else {
                    DEFAULT_MARGIN
                }
            }
            Some(v) => v.clamp(MIN_MARGIN, max_margin),
            None => DEFAULT_MARGIN,
        };
        let margins = Rect {
            x0: pick(&mut l, width),
            y0: top,
            x1: pick(&mut r, width),
            y1: bottom,
        };
        let two = analysis
            .layouts
            .iter()
            .zip(&self.pages)
            .filter(|(l, p)| two_tall_columns(l, p.height))
            .count();
        let columns = if two * 2 > self.pages.len().max(1) {
            2
        } else {
            1
        };
        PageSetup {
            width_pt: width,
            height_pt: height,
            margins,
            columns,
        }
    }
}

fn two_tall_columns(layout: &ColumnLayout, height: f32) -> bool {
    let ColumnLayout::Columns(cols) = layout else {
        return false;
    };
    if cols.len() != 2 || height <= 0.0 {
        return false;
    }
    let y0 = cols.iter().map(|c| c.y0).fold(f32::INFINITY, f32::min);
    let y1 = cols.iter().map(|c| c.y1).fold(f32::NEG_INFINITY, f32::max);
    (y1 - y0) / height > COLUMNS_MIN_HEIGHT
}

// ---------- unidades ----------

/// Puntos → twips (redondeo y saturación a `u32` son la intención).
fn twips(pt: f32) -> u32 {
    (pt.max(0.0) * TWIPS_PER_PT).round() as u32
}

fn emu(pt: f32) -> u64 {
    (pt.max(0.0) * EMU_PER_PT).round() as u64
}

/// Puntos → medios puntos (`w:sz`), entre 1 y 1 638 pt.
fn half_points(pt: f32) -> u32 {
    ((pt * 2.0).round() as u32).clamp(2, 3_276)
}

// ---------- estilos de texto ----------

/// Estilo de un trozo de texto (lo que va en `w:rPr`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RunStyle {
    font: String,
    half_pts: u32,
    bold: bool,
    italic: bool,
    color: (u8, u8, u8),
}

impl RunStyle {
    fn of(s: &Span) -> Self {
        let Rgba(r, g, b, _) = s.color;
        let f = office_font(&s.font);
        Self {
            font: f.family,
            half_pts: half_points(s.size),
            bold: s.bold || f.bold,
            italic: s.italic || f.italic,
            color: (r, g, b),
        }
    }

    fn rpr(&self, out: &mut String) {
        let face = xml_escape(&self.font);
        let _ = write!(
            out,
            r#"<w:rPr><w:rFonts w:ascii="{face}" w:hAnsi="{face}" w:cs="{face}" w:eastAsia="{face}"/>"#
        );
        if self.bold {
            out.push_str("<w:b/><w:bCs/>");
        }
        if self.italic {
            out.push_str("<w:i/><w:iCs/>");
        }
        if self.color != (0, 0, 0) {
            let (r, g, b) = self.color;
            let _ = write!(out, r#"<w:color w:val="{r:02X}{g:02X}{b:02X}"/>"#);
        }
        let _ = write!(
            out,
            r#"<w:sz w:val="{0}"/><w:szCs w:val="{0}"/></w:rPr>"#,
            self.half_pts
        );
    }
}

/// Trozos de texto con su estilo; contiguos del mismo estilo unidos.
#[derive(Debug, Default)]
struct Runs(Vec<(RunStyle, String)>);

impl Runs {
    fn push(&mut self, style: &RunStyle, text: &str) {
        match self.0.last_mut() {
            Some((s, t)) if s == style => t.push_str(text),
            _ => self.0.push((style.clone(), text.to_string())),
        }
    }

    /// Añade las palabras de la línea (un espacio entre palabras, con el estilo de la palabra
    /// siguiente). `over` fuerza fuente y tamaño (código).
    fn line(&mut self, l: &Line, over: Option<&RunStyleOverride>) {
        for (i, w) in l.words.iter().enumerate() {
            for (j, span) in w.spans.iter().enumerate() {
                let mut style = RunStyle::of(span);
                if let Some(o) = over {
                    o.apply(&mut style);
                }
                if i > 0 && j == 0 {
                    self.push(&style, " ");
                }
                self.push(&style, &span.text);
            }
        }
    }

    /// Espacio entre dos líneas de un párrafo (con el estilo del último trozo).
    fn space(&mut self) {
        if let Some((_, t)) = self.0.last_mut()
            && !t.ends_with(' ')
        {
            t.push(' ');
        }
    }

    /// Salto de línea (`w:br`) entre dos líneas de un párrafo que no refluye.
    fn br(&mut self) {
        if let Some((_, t)) = self.0.last_mut() {
            let trimmed = t.trim_end_matches(' ').len();
            t.truncate(trimmed);
            t.push('\n');
        }
    }

    fn write(&self, out: &mut String) {
        for (style, text) in &self.0 {
            if text.is_empty() {
                continue;
            }
            out.push_str("<w:r>");
            style.rpr(out);
            for (k, part) in text.split('\n').enumerate() {
                if k > 0 {
                    out.push_str("<w:br/>");
                }
                if !part.is_empty() {
                    let _ = write!(
                        out,
                        r#"<w:t xml:space="preserve">{}</w:t>"#,
                        xml_escape(part)
                    );
                }
            }
            out.push_str("</w:r>");
        }
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(|(_, t)| t.trim().is_empty())
    }

    /// Los trozos de cada línea (separadas por `'\n'`).
    fn split_lines(&self) -> Vec<Runs> {
        let mut out = vec![Runs::default()];
        for (style, text) in &self.0 {
            for (k, part) in text.split('\n').enumerate() {
                if k > 0 {
                    out.push(Runs::default());
                }
                if let Some(r) = out.last_mut() {
                    r.push(style, part);
                }
            }
        }
        out
    }
}

/// Fuente y tamaño forzados (bloques de código).
#[derive(Debug)]
struct RunStyleOverride {
    font: &'static str,
    half_pts: u32,
}

impl RunStyleOverride {
    fn apply(&self, s: &mut RunStyle) {
        self.font.clone_into(&mut s.font);
        s.half_pts = self.half_pts;
    }
}

fn line_size(l: &Line) -> f32 {
    l.words
        .iter()
        .flat_map(|w| &w.spans)
        .map(|s| s.size)
        .fold(0.0, f32::max)
}

/// Tamaño de letra mediano de las líneas con texto del bloque (las líneas en blanco del código
/// no tienen palabras ni tamaño).
fn block_size(b: &Block) -> Option<f32> {
    let mut sizes: Vec<f32> = b
        .lines
        .iter()
        .filter(|l| !l.words.is_empty())
        .map(line_size)
        .filter(|s| *s > 0.0)
        .collect();
    median(&mut sizes)
}

/// Interlineado del bloque como fracción del tamaño (paso de línea base mediano entre líneas
/// con texto consecutivas), o `None` si no hay pasos fiables.
fn spacing_ratio(b: &Block) -> Option<f32> {
    let size = block_size(b)?;
    let mut ratios: Vec<f32> = b
        .lines
        .windows(2)
        .filter(|w| !w[0].words.is_empty() && !w[1].words.is_empty())
        .map(|w| (w[1].baseline - w[0].baseline) / size)
        .filter(|r| (MIN_STEP_EM..=MAX_STEP_EM).contains(r))
        .collect();
    median(&mut ratios)
}

fn jc(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Right => "right",
        Align::Center => "center",
        Align::Justify => "both",
    }
}

// ---------- listas ----------

/// Formato de un nivel de lista.
#[derive(Debug, Clone, PartialEq)]
struct LevelDef {
    fmt: &'static str,
    start: u32,
    text: String,
}

/// Marca ordenada leída: formato, valor y `w:lvlText` (`%N` = el número del nivel). `prefer` es
/// el formato que ya tiene ese nivel en la lista abierta: una letra sola que también es romana
/// («i)», «v)») sigue siendo letra dentro de una lista `a)`, `b)`…
fn parse_marker(marker: &str, level: usize, prefer: Option<&str>) -> (LevelDef, Option<u32>) {
    let m = marker.trim();
    let (open, rest) = match m.strip_prefix('(') {
        Some(r) => ("(", r),
        None => ("", m),
    };
    let core_end = rest
        .char_indices()
        .find(|(_, c)| !c.is_alphanumeric())
        .map_or(rest.len(), |(i, _)| i);
    let (core, close) = rest.split_at(core_end);
    // Solo la puntuación de numeración pasa a `w:lvlText`.
    let close: String = close
        .chars()
        .take(1)
        .filter(|c| matches!(c, '.' | ')' | ':' | '-'))
        .collect();
    let text = format!("{open}%{}{close}", level + 1);
    let letter = match core.as_bytes() {
        [c] if c.is_ascii_alphabetic() => Some(char::from(*c)),
        _ => None,
    };
    let letter_def = |c: char| {
        let n = u32::from(c.to_ascii_lowercase()) - u32::from('a') + 1;
        let fmt = if c.is_ascii_uppercase() {
            "upperLetter"
        } else {
            "lowerLetter"
        };
        (fmt, Some(n))
    };
    let prefers_letter = matches!(prefer, Some("lowerLetter" | "upperLetter"));
    let (fmt, value) = if let Ok(n) = core.parse::<u32>() {
        ("decimal", Some(n))
    } else if let Some(c) = letter.filter(|_| prefers_letter) {
        letter_def(c)
    } else if let Some(n) = roman(core) {
        let upper = core.chars().all(|c| c.is_ascii_uppercase());
        (if upper { "upperRoman" } else { "lowerRoman" }, Some(n))
    } else if let Some(c) = letter {
        letter_def(c)
    } else {
        // Sin número ni letra reconocibles («1a)», un símbolo): decimal desde 1.
        ("decimal", None)
    };
    (
        LevelDef {
            fmt,
            start: value.unwrap_or(1),
            text,
        },
        value,
    )
}

/// Valor de un número romano (solo `i`, `v`, `x`, `l`, `c`; una letra sola distinta de `i`
/// se lee como letra).
fn roman(s: &str) -> Option<u32> {
    if s.is_empty() || !s.chars().all(|c| "ivxlcIVXLC".contains(c)) {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if lower.len() == 1 && lower != "i" {
        return None;
    }
    let val = |c: char| match c {
        'i' => 1,
        'v' => 5,
        'x' => 10,
        'l' => 50,
        _ => 100,
    };
    let digits: Vec<i64> = lower.chars().map(val).collect();
    let mut total = 0i64;
    for (i, &d) in digits.iter().enumerate() {
        if digits.get(i + 1).is_some_and(|&n| n > d) {
            total -= d;
        } else {
            total += d;
        }
    }
    u32::try_from(total).ok().filter(|&t| t > 0)
}

fn bullet_def(level: usize) -> LevelDef {
    let text = ["•", "◦", "▪"][level % 3];
    LevelDef {
        fmt: "bullet",
        start: 1,
        text: text.into(),
    }
}

fn decimal_def(level: usize) -> LevelDef {
    LevelDef {
        fmt: "decimal",
        start: 1,
        text: format!("%{}.", level + 1),
    }
}

/// Una lista: un `w:num` con su `w:abstractNum`.
#[derive(Debug)]
struct ListDef {
    ordered: bool,
    levels: [Option<LevelDef>; LIST_LEVELS],
    /// Número que toca en cada nivel ordenado.
    next: [Option<u32>; LIST_LEVELS],
}

/// Listas del documento.
#[derive(Debug, Default)]
struct Lists {
    defs: Vec<ListDef>,
    /// La lista actual sigue abierta (el elemento anterior era de lista).
    open: bool,
}

impl Lists {
    /// `numId` y nivel del elemento de lista.
    fn item(&mut self, ordered: bool, level: u8, marker: Option<&str>) -> (usize, usize) {
        let level = usize::from(level).min(LIST_LEVELS - 1);
        let prefer = self
            .defs
            .last()
            .filter(|_| self.open)
            .and_then(|d| d.levels[level].as_ref())
            .map(|d| d.fmt);
        let (def, value) = match (ordered, marker) {
            (true, Some(m)) => parse_marker(m, level, prefer),
            (true, None) => (decimal_def(level), None),
            (false, _) => (bullet_def(level), None),
        };
        let continues = self.open
            && self.defs.last().is_some_and(|cur| {
                level > 0
                    || (cur.ordered == ordered
                        && match (value, cur.next[0]) {
                            (Some(v), Some(n)) => v == n,
                            _ => true,
                        })
            });
        if !continues {
            self.defs.push(ListDef {
                ordered,
                levels: Default::default(),
                next: [None; LIST_LEVELS],
            });
        }
        self.open = true;
        let idx = self.defs.len() - 1;
        let cur = &mut self.defs[idx];
        let slot = &mut cur.levels[level];
        if slot.is_none() {
            *slot = Some(def.clone());
        }
        if def.fmt != "bullet" {
            let defined = cur.levels[level].as_ref().map_or(def.start, |d| d.start);
            let this = value.or(cur.next[level]).unwrap_or(defined);
            cur.next[level] = Some(this + 1);
        }
        // Word reinicia los niveles más profundos tras un elemento de este nivel.
        for n in cur.next.iter_mut().skip(level + 1) {
            *n = None;
        }
        (idx + 1, level)
    }

    fn close(&mut self) {
        self.open = false;
    }

    fn xml(&self) -> String {
        let mut out = String::from(concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#
        ));
        for (i, d) in self.defs.iter().enumerate() {
            let _ = write!(
                out,
                r#"<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="hybridMultilevel"/>"#
            );
            for (l, lvl) in d.levels.iter().enumerate() {
                let def = lvl.clone().unwrap_or_else(|| {
                    if d.ordered {
                        decimal_def(l)
                    } else {
                        bullet_def(l)
                    }
                });
                let left = 720 * (l + 1);
                let _ = write!(
                    out,
                    concat!(
                        r#"<w:lvl w:ilvl="{l}"><w:start w:val="{start}"/><w:numFmt w:val="{fmt}"/>"#,
                        r#"<w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/>"#,
                        r#"<w:pPr><w:ind w:left="{left}" w:hanging="360"/></w:pPr></w:lvl>"#
                    ),
                    l = l,
                    start = def.start,
                    fmt = def.fmt,
                    text = xml_escape(&def.text),
                    left = left,
                );
            }
            out.push_str("</w:abstractNum>");
        }
        for i in 0..self.defs.len() {
            let _ = write!(
                out,
                r#"<w:num w:numId="{}"><w:abstractNumId w:val="{i}"/></w:num>"#,
                i + 1
            );
        }
        out.push_str("</w:numbering>");
        out
    }
}

// ---------- estilos del documento ----------

/// Fuente, tamaño y negrita más frecuentes (por caracteres).
#[derive(Debug, Default)]
struct StyleVotes(HashMap<(String, u32, bool), usize>);

impl StyleVotes {
    fn add_block(&mut self, b: &Block) {
        for s in b.lines.iter().flat_map(|l| &l.words).flat_map(|w| &w.spans) {
            let f = office_font(&s.font);
            let key = (f.family, half_points(s.size), s.bold || f.bold);
            *self.0.entry(key).or_insert(0) += s.text.chars().count();
        }
    }

    fn winner(&self) -> Option<(String, u32, bool)> {
        self.0
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(k, _)| k.clone())
    }
}

fn styles_xml(items: &[DocItem]) -> String {
    let mut body = StyleVotes::default();
    let mut heads: [StyleVotes; 3] = Default::default();
    fn vote(items: &[DocItem], body: &mut StyleVotes, heads: &mut [StyleVotes; 3]) {
        for it in items {
            match it {
                DocItem::Paragraph(b) | DocItem::ListItem { block: b, .. } => body.add_block(b),
                DocItem::Heading { level, block } => {
                    let i = usize::from((*level).clamp(1, 3) - 1);
                    heads[i].add_block(block);
                }
                DocItem::Columns { cols, .. } => {
                    for c in cols {
                        vote(c, body, heads);
                    }
                }
                _ => {}
            }
        }
    }
    vote(items, &mut body, &mut heads);
    let (font, half, _) = body
        .winner()
        .unwrap_or((DEFAULT_FONT.into(), DEFAULT_HALF_PTS, false));
    let face = xml_escape(&font);
    let mut out = String::new();
    let _ = write!(
        out,
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
            r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{face}" w:hAnsi="{face}" w:cs="{face}" w:eastAsia="{face}"/>"#,
            r#"<w:sz w:val="{half}"/><w:szCs w:val="{half}"/></w:rPr></w:rPrDefault>"#,
            r#"<w:pPrDefault><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#,
            r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#,
            r#"<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style>"#,
            r#"<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/>"#,
            r#"<w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>"#,
            r#"<w:style w:type="numbering" w:default="1" w:styleId="NoList"><w:name w:val="No List"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/></w:style>"#,
        ),
        face = face,
        half = half,
    );
    // Tamaños por defecto de los títulos sin muestras: escala sobre el cuerpo.
    let fallback = [1.45_f32, 1.2, 1.1];
    for (i, votes) in heads.iter().enumerate() {
        let level = i + 1;
        let (hfont, hhalf, hbold) = votes.winner().unwrap_or_else(|| {
            let h = ((half as f32) * fallback[i]).round() as u32;
            (font.clone(), h, true)
        });
        let hface = xml_escape(&hfont);
        let bold = if hbold { "<w:b/><w:bCs/>" } else { "" };
        let _ = write!(
            out,
            concat!(
                r#"<w:style w:type="paragraph" w:styleId="Heading{level}"><w:name w:val="heading {level}"/>"#,
                r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/>"#,
                r#"<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="120"/><w:outlineLvl w:val="{outline}"/></w:pPr>"#,
                r#"<w:rPr><w:rFonts w:ascii="{hface}" w:hAnsi="{hface}" w:cs="{hface}" w:eastAsia="{hface}"/>{bold}"#,
                r#"<w:sz w:val="{hhalf}"/><w:szCs w:val="{hhalf}"/></w:rPr></w:style>"#,
            ),
            level = level,
            outline = level - 1,
            hface = hface,
            bold = bold,
            hhalf = hhalf,
        );
    }
    out.push_str("</w:styles>");
    out
}

// ---------- fuentes ----------

/// Familias que el documento escribe (una vez cada una, por orden alfabético), con su
/// [`FontChoice::substituted`]: para avisar si alguna no está instalada o se sustituyó.
#[must_use]
pub fn fonts_used(items: &[DocItem]) -> Vec<FontChoice> {
    fn spans<'a>(items: &'a [DocItem], out: &mut Vec<&'a Span>) {
        for it in items {
            match it {
                DocItem::Heading { block, .. }
                | DocItem::Paragraph(block)
                | DocItem::ListItem { block, .. } => {
                    out.extend(
                        block
                            .lines
                            .iter()
                            .flat_map(|l| &l.words)
                            .flat_map(|w| &w.spans),
                    );
                }
                DocItem::Table(t) => out.extend(t.cells.iter().flat_map(|c| &c.spans)),
                DocItem::Tabbed { rows, .. } => out.extend(
                    rows.iter()
                        .flat_map(|(l, r)| [l, r])
                        .flat_map(|l| &l.words)
                        .flat_map(|w| &w.spans),
                ),
                DocItem::Columns { cols, .. } => {
                    for c in cols {
                        spans(c, out);
                    }
                }
                // El código se escribe siempre en Courier New.
                DocItem::Code(_)
                | DocItem::Image(_)
                | DocItem::Rule { .. }
                | DocItem::Shape(_)
                | DocItem::PageBreak => {}
            }
        }
    }
    let mut all = Vec::new();
    spans(items, &mut all);
    let mut seen: std::collections::BTreeMap<String, bool> = std::collections::BTreeMap::new();
    for s in all {
        let f = office_font(&s.font);
        *seen.entry(f.family).or_insert(false) |= f.substituted;
    }
    seen.into_iter()
        .map(|(family, substituted)| FontChoice {
            family,
            bold: false,
            italic: false,
            substituted,
        })
        .collect()
}

// ---------- documento ----------

/// Escribe el documento en `out` (ruta de trabajo; quien llama la copia al destino con
/// `create_output`). `pages` es la página de cada elemento
/// ([`DocumentAnalysis::item_pages`]): al cambiar de página no se mide el hueco con el elemento
/// anterior. Puede ir vacío (o ser más corto) si no se sabe.
///
/// # Errors
/// `Io`/`EngineFailed` si falla la escritura del zip.
pub fn write_docx(
    items: &[DocItem],
    pages: &[usize],
    page: &PageSetup,
    out: &Path,
) -> SpResult<()> {
    write_docx_fixed(items, pages, page, &[], out)
}

/// Como [`write_docx`], con páginas fijas: `fixed[p]` es el tamaño (ancho, alto en pt) de la
/// página `p` si es fija (formulario) o `None` si su texto fluye. Cada página fija es su propia
/// sección con todo en su posición (ver el módulo `fixed`); las de texto que fluye usan `page`.
///
/// # Errors
/// Los de [`write_docx`].
pub fn write_docx_fixed(
    items: &[DocItem],
    pages: &[usize],
    page: &PageSetup,
    fixed: &[Option<(f32, f32)>],
    out: &Path,
) -> SpResult<()> {
    let file = File::create(out)?;
    let mut w = DocxWriter::new(BufWriter::new(file), page, items);
    let size_of = |p: Option<usize>| p.and_then(|p| fixed.get(p).copied().flatten());
    let mut last_page = None;
    for (i, it) in items.iter().enumerate() {
        let p = pages.get(i).copied();
        let changed = p.is_some() && last_page.is_some() && p != last_page;
        if changed {
            w.prev = Prev::Unknown;
            if w.fixed.is_some() {
                w.end_fixed(false);
            }
        }
        let size = size_of(p);
        if let Some(size) = size
            && w.fixed.is_none()
        {
            w.begin_fixed(size);
        }
        // El salto entre una página fija y otra cualquiera lo pone la sección.
        let after_fixed = changed && size_of(last_page).is_some();
        last_page = p.or(last_page);
        if size.is_some() {
            w.fixed_item(it)?;
        } else if !(after_fixed && matches!(it, DocItem::PageBreak)) {
            w.item(it)?;
        }
    }
    w.end_fixed(true);
    w.finish(items)
}

/// Caja de un elemento (para medir huecos); `None` en saltos.
fn item_bbox(it: &DocItem) -> Option<Rect> {
    match it {
        DocItem::Heading { block, .. }
        | DocItem::Paragraph(block)
        | DocItem::ListItem { block, .. }
        | DocItem::Code(block) => Some(block.bbox),
        DocItem::Table(t) => Some(t.bbox),
        DocItem::Image(im) => Some(im.bbox),
        DocItem::Tabbed { rows, .. } => rows
            .iter()
            .map(|(l, r)| l.bbox.union(&r.bbox))
            .reduce(|a, b| a.union(&b)),
        DocItem::Columns { cols, .. } => cols
            .iter()
            .flatten()
            .filter_map(item_bbox)
            .reduce(|a, b| a.union(&b)),
        DocItem::Rule {
            x0, x1, y, width, ..
        } => Some(Rect {
            x0: *x0,
            y0: y - width / 2.0,
            x1: *x1,
            y1: y + width / 2.0,
        }),
        DocItem::Shape(s) => Some(s.bbox),
        DocItem::PageBreak => None,
    }
}

/// Párrafo recién escrito al que un filete justo debajo puede ponerle borde inferior.
#[derive(Debug, Clone, Copy)]
struct LastPara {
    /// Posición en el cuerpo donde va `w:pBdr` (tras `w:pStyle`/`w:numPr`).
    pbdr_at: usize,
    /// Borde inferior del texto (pt) y tamaño de letra.
    bottom: f32,
    size: f32,
}

/// Paso mínimo (en tamaños de la letra más grande del párrafo) para escribir el interlineado
/// como `exact`: con menos, la fuente sustituta podría salirse de la línea y se usa `atLeast`.
/// Con `atLeast`, Word y LibreOffice agrandan cada línea a la altura natural de la fuente
/// sustituta o de la viñeta, y el texto baja poco a poco respecto al PDF.
const EXACT_MIN_EM: f32 = 1.15;

/// `exact` o `atLeast` para un paso `line` (twips) en un párrafo cuya letra más grande mide
/// `max_size` (pt). Ver [`EXACT_MIN_EM`].
fn line_rule(line: u32, max_size: f32) -> &'static str {
    if max_size > 0.0 && line as f32 / TWIPS_PER_PT >= EXACT_MIN_EM * max_size {
        "exact"
    } else {
        "atLeast"
    }
}

/// Hueco mínimo (em) a cada lado de una línea suelta para tratarla como centrada.
const CENTER_SIDE_EM: f32 = 2.0;
/// Sangría francesa de un elemento de lista sin posición de viñeta (twips).
const DEFAULT_HANGING: u32 = 360;
/// Distancia máxima (em) entre el texto de un párrafo y el filete que pasa a ser su borde.
const RULE_NEAR_EM: f32 = 1.5;
/// Espacio máximo entre texto y borde que admite Word (`w:space`, pt).
const MAX_BORDER_SPACE: f32 = 31.0;

/// Lo que hay encima del elemento que se va a escribir.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Prev {
    /// Principio del documento o de una celda: sin espacio antes.
    Start,
    /// Otra página sin salto (párrafo que sigue) o una celda: el hueco no se puede medir.
    Unknown,
    /// Principio de una página tras un salto: el hueco se mide desde el margen superior.
    PageTop,
    /// Borde inferior (pt) del elemento anterior en la misma página.
    Bottom(f32),
}

struct DocxWriter<'a, W: Write + std::io::Seek> {
    zip: ZipWriter<W>,
    page: &'a PageSetup,
    body: String,
    /// Relaciones de imagen (`rId3`…).
    rels: Vec<String>,
    media: usize,
    lists: Lists,
    /// Paso de línea base mediano (pt) de los bloques de varias líneas, por tamaño de letra en
    /// medios puntos: el interlineado de los bloques de una línea.
    steps: HashMap<u32, f32>,
    /// Paso de línea base (em) para tamaños sin muestras.
    default_step_em: f32,
    /// El último elemento escrito en el cuerpo es una tabla.
    after_table: bool,
    /// Qué hay encima del elemento siguiente, para medir el hueco vertical.
    prev: Prev,
    /// Ancho útil (pt) de la celda de [`DocItem::Columns`] que se está escribiendo.
    cell_width: Option<f32>,
    /// El último elemento escrito es un párrafo de texto (ver [`DocxWriter::rule`]).
    last_para: Option<LastPara>,
    /// Hay un salto de página pendiente: el siguiente párrafo lleva `w:pageBreakBefore`.
    page_break: bool,
    /// Línea base (pt) de la última línea del párrafo anterior de la misma página, desplazada por
    /// lo que Word añade debajo (borde inferior): el espacio antes del párrafo siguiente sale del
    /// paso entre líneas base, que no depende de ascendentes ni descendentes.
    prev_baseline: Option<f32>,
    /// Página fija que se está escribiendo (ancho y alto en pt); ver [`fixed`].
    fixed: Option<(f32, f32)>,
    /// Anclas (`w:r` con `wp:anchor`) de la página fija, y dónde van en el cuerpo.
    anchors: String,
    anchor_at: usize,
    /// Formas escritas (para sus `docPr`).
    shapes: usize,
    /// Principio en el cuerpo de la sección en curso.
    section_start: usize,
    /// `w:sectPr` del cuerpo si la última sección no es la de texto que fluye.
    final_sect: Option<String>,
}

/// Ancho y alto útiles de una columna de texto (pt).
fn text_area(p: &PageSetup) -> (f32, f32) {
    let w = (p.width_pt - p.margins.x0 - p.margins.x1).max(36.0);
    let w = if p.columns == 2 {
        ((w - COLUMN_SPACE as f32 / TWIPS_PER_PT) / 2.0).max(18.0)
    } else {
        w
    };
    let h = (p.height_pt - p.margins.y0 - p.margins.y1).max(36.0);
    (w, h)
}

impl<'a, W: Write + std::io::Seek> DocxWriter<'a, W> {
    fn new(inner: W, page: &'a PageSetup, items: &[DocItem]) -> Self {
        let mut by_size: HashMap<u32, Vec<f32>> = HashMap::new();
        let mut ratios: Vec<f32> = Vec::new();
        let mut collect = |b: &Block| {
            if let (Some(r), Some(size)) = (spacing_ratio(b), block_size(b)) {
                by_size.entry(half_points(size)).or_default().push(r * size);
                ratios.push(r);
            }
        };
        fn walk(items: &[DocItem], f: &mut dyn FnMut(&Block)) {
            for it in items {
                match it {
                    DocItem::Paragraph(b) | DocItem::ListItem { block: b, .. } => f(b),
                    DocItem::Columns { cols, .. } => {
                        for c in cols {
                            walk(c, f);
                        }
                    }
                    _ => {}
                }
            }
        }
        walk(items, &mut collect);
        let steps = by_size
            .into_iter()
            .filter_map(|(k, mut v)| median(&mut v).map(|m| (k, m)))
            .collect();
        Self {
            zip: ZipWriter::new(inner),
            page,
            body: String::new(),
            rels: Vec::new(),
            media: 0,
            lists: Lists::default(),
            steps,
            default_step_em: median(&mut ratios).unwrap_or(DEFAULT_STEP_EM),
            after_table: false,
            prev: Prev::Start,
            cell_width: None,
            last_para: None,
            page_break: false,
            prev_baseline: None,
            fixed: None,
            anchors: String::new(),
            anchor_at: 0,
            shapes: 0,
            section_start: 0,
            final_sect: None,
        }
    }

    /// Ancho y alto útiles donde se escribe ahora (la celda de una región lado a lado o la
    /// columna de texto de la página).
    fn area(&self) -> (f32, f32) {
        let (w, h) = text_area(self.page);
        (self.cell_width.unwrap_or(w), h)
    }

    /// Hueco vertical (pt) del PDF entre el elemento anterior de la misma página y `bbox`, si se
    /// puede medir (ver [`Self::before`]).
    fn gap_above(&self, bbox: Rect) -> Option<f32> {
        let Prev::Bottom(prev) = self.prev else {
            return None;
        };
        let gap = bbox.y0 - prev;
        (0.0..=MAX_GAP_SHARE * self.page.height_pt)
            .contains(&gap)
            .then_some(gap)
    }

    /// Espacio antes (twips) de un elemento con caja `bbox`: el hueco vertical del PDF respecto
    /// al elemento anterior menos `leading` (pt, el que ya pone el interlineado de Word), entre 0
    /// y [`MAX_BEFORE_PT`]. Primer elemento del documento o de una celda: 0. Hueco que no se
    /// puede medir (otra página; negativo: otra columna; o de más de media página): `unknown`.
    fn before(&mut self, bbox: Rect, leading: f32, unknown: u32) -> u32 {
        self.prev_baseline = None;
        let prev = std::mem::replace(&mut self.prev, Prev::Bottom(bbox.y1));
        let prev = match prev {
            Prev::Start => return 0,
            Prev::Unknown => return unknown,
            Prev::PageTop => {
                let gap = bbox.y0 - self.page.margins.y0 - leading;
                return twips(gap.clamp(0.0, MAX_GAP_SHARE * self.page.height_pt));
            }
            Prev::Bottom(y) => y,
        };
        let gap = bbox.y0 - prev;
        if !(0.0..=MAX_GAP_SHARE * self.page.height_pt).contains(&gap) {
            return unknown;
        }
        twips((gap - leading).clamp(0.0, MAX_BEFORE_PT))
    }

    /// Como [`Self::before`] para texto con líneas base `first` y `last` (pt) e interlineado
    /// `line` (twips): con la línea base anterior en la misma página, el paso entre líneas base
    /// menos `line` (así lo coloca Word: espacio antes + una línea); si no, el hueco entre cajas.
    fn before_text(
        &mut self,
        bbox: Rect,
        (first, last): (f32, f32),
        line: u32,
        leading: f32,
        unknown: u32,
    ) -> u32 {
        // Arriba de una página: la línea base cae en margen + antes + línea − descendente.
        if self.prev == Prev::PageTop {
            self.prev = Prev::Bottom(bbox.y1);
            self.prev_baseline = Some(last);
            let line_pt = line as f32 / TWIPS_PER_PT;
            let size = (line_pt - leading).max(0.0);
            let gap = first - self.page.margins.y0 - line_pt + fixed::FIXED_DESCENT_EM * size;
            return twips(gap.clamp(0.0, MAX_GAP_SHARE * self.page.height_pt));
        }
        let prev_base = self.prev_baseline;
        let measurable = matches!(self.prev, Prev::Bottom(_));
        let by_box = self.before(bbox, leading, unknown);
        self.prev_baseline = Some(last);
        match prev_base {
            Some(pb) if measurable => {
                let step = first - pb;
                if (0.0..=MAX_GAP_SHARE * self.page.height_pt).contains(&step) {
                    twips((step - line as f32 / TWIPS_PER_PT).clamp(0.0, MAX_BEFORE_PT))
                } else {
                    by_box
                }
            }
            _ => by_box,
        }
    }

    fn put(&mut self, name: &str, data: &[u8], compress: bool) -> SpResult<()> {
        let method = if compress {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        let opts = SimpleFileOptions::default().compression_method(method);
        self.zip.start_file(name, opts).map_err(zip_err)?;
        self.zip.write_all(data)?;
        Ok(())
    }

    fn item(&mut self, it: &DocItem) -> SpResult<()> {
        if !matches!(it, DocItem::ListItem { .. }) {
            self.lists.close();
        }
        let last_para = self.last_para.take();
        if matches!(
            it,
            DocItem::Code(_) | DocItem::Table(_) | DocItem::Image(_) | DocItem::Columns { .. }
        ) {
            self.flush_page_break();
        }
        match it {
            DocItem::Heading { level, block } => {
                let style = format!("Heading{}", (*level).clamp(1, 3));
                self.paragraph(block, Some(&style), None, None);
            }
            DocItem::Paragraph(b) => self.paragraph(b, None, None, None),
            DocItem::ListItem {
                ordered,
                level,
                marker,
                marker_x,
                block,
            } => {
                let num = self.lists.item(*ordered, *level, marker.as_deref());
                let indent = self.list_indent(block, *marker_x);
                self.paragraph(block, None, Some(num), indent);
            }
            DocItem::Code(b) => self.code(b),
            DocItem::Tabbed { rows, right_edge } => self.tabbed(rows, *right_edge),
            DocItem::Rule {
                x0,
                x1,
                y,
                width,
                color,
            } => self.rule(last_para, (*x0, *x1, *y), *width, *color),
            DocItem::Table(t) => self.table(t),
            DocItem::Image(img) => self.image(img)?,
            DocItem::Columns { cols, widths } => self.columns(it, cols, widths)?,
            // Solo en páginas fijas (`fixed_item`).
            DocItem::Shape(_) => {}
            // Lo escribe el párrafo siguiente (`w:pageBreakBefore`); ver `flush_page_break`.
            DocItem::PageBreak => {
                self.page_break = true;
                self.prev = Prev::PageTop;
            }
        }
        Ok(())
    }

    /// Interlineado mínimo (`w:line` en twips, `atLeast`): el paso de línea base medido del
    /// bloque; en bloques de una línea, la mediana del documento para su tamaño de letra (o, sin
    /// muestras de ese tamaño, la proporción mediana del documento).
    fn line_spacing(&self, b: &Block) -> u32 {
        let size = block_size(b).unwrap_or(DEFAULT_HALF_PTS as f32 / 2.0);
        let step = spacing_ratio(b)
            .map(|r| r * size)
            .or_else(|| self.steps.get(&half_points(size)).copied())
            .unwrap_or(self.default_step_em * size);
        twips(step).clamp(MIN_LINE, MAX_LINE)
    }

    /// Hueco (pt) que el paso de línea `line` (twips) deja sobre el texto de letra `size`: el paso
    /// menos la caja del texto en el PDF (≈ 1 em).
    fn leading(line: u32, size: f32) -> f32 {
        (line as f32 / TWIPS_PER_PT - size).max(0.0)
    }

    /// Sangría de primera línea (twips) si la primera línea empieza a la derecha de la segunda.
    fn first_indent(b: &Block) -> Option<u32> {
        let (a, c) = (b.lines.first()?, b.lines.get(1)?);
        if a.words.is_empty() || c.words.is_empty() {
            return None;
        }
        let size = block_size(b)?;
        let d = a.bbox.x0 - c.bbox.x0;
        (d >= MIN_FIRST_INDENT_EM * size && d <= MAX_FIRST_INDENT_PT).then(|| twips(d))
    }

    /// Salto pendiente delante de algo que no es un párrafo de texto (una tabla no admite
    /// `w:pageBreakBefore`): párrafo vacío con un salto de página.
    fn flush_page_break(&mut self) {
        if std::mem::take(&mut self.page_break) {
            self.body
                .push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
            self.after_table = false;
        }
    }

    /// `<w:pageBreakBefore/>` si hay un salto pendiente (y lo consume).
    fn take_page_break(&mut self) -> &'static str {
        if std::mem::take(&mut self.page_break) {
            "<w:pageBreakBefore/>"
        } else {
            ""
        }
    }

    /// Alineación que se escribe: la del bloque, salvo una sola línea centrada en el área de
    /// texto (≤ 1 em del centro y ≥ 2 em libres a cada lado), que `blocks` no puede detectar.
    fn align_of(&self, b: &Block) -> Align {
        let lines: Vec<&Line> = b.lines.iter().filter(|l| !l.words.is_empty()).collect();
        if b.align != Align::Left || lines.len() != 1 || self.cell_width.is_some() {
            return b.align;
        }
        let size = line_size(lines[0]);
        let (area_w, _) = self.area();
        let (left, right) = (self.page.margins.x0, self.page.margins.x0 + area_w);
        let center = (left + right) / 2.0;
        let bb = lines[0].bbox;
        let centered = size > 0.0
            && ((bb.x0 + bb.x1) / 2.0 - center).abs() <= size
            && bb.x0 - left >= CENTER_SIDE_EM * size
            && right - bb.x1 >= CENTER_SIDE_EM * size;
        if centered { Align::Center } else { b.align }
    }

    /// Sangría de un elemento de lista (twips, `left` y `hanging`) desde las posiciones del PDF:
    /// texto respecto al margen y viñeta respecto al texto. Dentro de una región lado a lado,
    /// la de la numeración.
    fn list_indent(&self, b: &Block, marker_x: Option<f32>) -> Option<(u32, u32)> {
        if self.cell_width.is_some() {
            return None;
        }
        let text_x = b
            .lines
            .iter()
            .find(|l| !l.words.is_empty())
            .map_or(b.bbox.x0, |l| l.bbox.x0);
        let left = twips((text_x - self.page.margins.x0).max(0.0));
        let hanging = marker_x.map_or(DEFAULT_HANGING, |m| twips((text_x - m).max(0.0)));
        Some((left, hanging.min(left)))
    }

    fn paragraph(
        &mut self,
        b: &Block,
        style: Option<&str>,
        num: Option<(usize, usize)>,
        indent: Option<(u32, u32)>,
    ) {
        let align = self.align_of(b);
        // Centrado o a la derecha de varias líneas: cada línea en su sitio (no refluye).
        let keep_lines = matches!(align, Align::Center | Align::Right);
        let mut runs = Runs::default();
        for (i, l) in b.lines.iter().enumerate() {
            if i > 0 {
                if keep_lines {
                    runs.br();
                } else {
                    runs.space();
                }
            }
            runs.line(l, None);
        }
        if runs.is_empty() && num.is_none() {
            return;
        }
        let mut line = self.line_spacing(b);
        let size = block_size(b).unwrap_or(DEFAULT_HALF_PTS as f32 / 2.0);
        // Una sola línea: su paso es una estimación. Si el hueco medido sobre ella es menor que
        // lo que esa estimación pondría encima del texto, manda el hueco; sin hueco medible
        // (principio de página o de celda), interlineado sencillo. Si no, el elemento quedaría
        // más separado que en el PDF (p. ej. un título de capítulo arriba de la página).
        if spacing_ratio(b).is_none() {
            let cap = self
                .gap_above(b.bbox)
                .map_or(DEFAULT_STEP_EM * size, |gap| size + gap);
            line = line
                .min(twips(cap))
                .max(twips(size))
                .clamp(MIN_LINE, MAX_LINE);
        }
        let unknown = if style.is_some() { HEADING_BEFORE } else { 0 };
        let mut bases = b
            .lines
            .iter()
            .filter(|l| !l.words.is_empty())
            .map(|l| l.baseline);
        let first = bases.next();
        let last = bases.next_back().or(first);
        let before = match (first, last) {
            (Some(f), Some(l)) => {
                self.before_text(b.bbox, (f, l), line, Self::leading(line, size), unknown)
            }
            _ => self.before(b.bbox, Self::leading(line, size), unknown),
        };
        let rule = line_rule(line, b.lines.iter().map(line_size).fold(0.0, f32::max));
        let page_break = self.take_page_break();
        let body = &mut self.body;
        body.push_str("<w:p><w:pPr>");
        if let Some(s) = style {
            let _ = write!(body, r#"<w:pStyle w:val="{s}"/>"#);
        }
        body.push_str(page_break);
        if let Some((id, lvl)) = num {
            let _ = write!(
                body,
                r#"<w:numPr><w:ilvl w:val="{lvl}"/><w:numId w:val="{id}"/></w:numPr>"#
            );
        }
        let pbdr_at = body.len();
        let _ = write!(
            body,
            r#"<w:spacing w:before="{before}" w:after="0" w:line="{line}" w:lineRule="{rule}"/>"#
        );
        if let Some((left, hanging)) = indent {
            let _ = write!(body, r#"<w:ind w:left="{left}" w:hanging="{hanging}"/>"#);
        } else if num.is_none()
            && let Some(ind) = Self::first_indent(b)
        {
            let _ = write!(body, r#"<w:ind w:firstLine="{ind}"/>"#);
        }
        let _ = write!(body, r#"<w:jc w:val="{}"/></w:pPr>"#, jc(align));
        runs.write(body);
        body.push_str("</w:p>");
        self.after_table = false;
        self.last_para = Some(LastPara {
            pbdr_at,
            bottom: b.bbox.y1,
            size,
        });
    }

    /// Filete horizontal de `x0` a `x1` en `y` (pt). Si el párrafo anterior acaba justo encima
    /// (≤ 1,5 em), es su borde inferior; si no, un párrafo vacío de 1 pt con ese borde.
    fn rule(
        &mut self,
        last: Option<LastPara>,
        (x0, x1, y): (f32, f32, f32),
        width: f32,
        color: Rgba,
    ) {
        let sz = ((width * 8.0).round() as u32).clamp(2, 96);
        let Rgba(r, g, b, _) = color;
        let border = |space: f32| {
            format!(
                r#"<w:pBdr><w:bottom w:val="single" w:sz="{sz}" w:space="{}" w:color="{r:02X}{g:02X}{b:02X}"/></w:pBdr>"#,
                space.round().clamp(0.0, MAX_BORDER_SPACE) as u32
            )
        };
        let bottom = y + width / 2.0;
        if let Some(lp) = last
            && y >= lp.bottom - 1.0
            && y - lp.bottom <= RULE_NEAR_EM * lp.size
            && lp.pbdr_at <= self.body.len()
        {
            let space = (y - lp.bottom).round().clamp(0.0, MAX_BORDER_SPACE);
            self.body.insert_str(lp.pbdr_at, &border(y - lp.bottom));
            if matches!(self.prev, Prev::Bottom(_)) {
                self.prev = Prev::Bottom(bottom);
            }
            // Word pone el borde (hueco + grosor) debajo de la última línea: lo que sigue baja
            // eso, y ya está en el paso entre líneas base del PDF.
            if let Some(b) = self.prev_baseline.as_mut() {
                *b += space + sz as f32 / 8.0;
            }
            return;
        }
        let bbox = Rect {
            x0,
            y0: y - width / 2.0,
            x1,
            y1: bottom,
        };
        let before = self.before(bbox, 0.0, 0);
        let page_break = self.take_page_break();
        let (left, right) = if self.cell_width.is_some() {
            (0, 0)
        } else {
            let m = &self.page.margins;
            (
                twips((x0 - m.x0).max(0.0)),
                twips((self.page.width_pt - m.x1 - x1).max(0.0)),
            )
        };
        let _ = write!(
            self.body,
            concat!(
                r#"<w:p><w:pPr>{}{}<w:spacing w:before="{}" w:after="0" w:line="20" w:lineRule="exact"/>"#,
                r#"<w:ind w:left="{}" w:right="{}"/></w:pPr></w:p>"#
            ),
            page_break,
            border(0.0),
            before,
            left,
            right
        );
        self.after_table = false;
    }

    /// Filas «izquierda … derecha»: un párrafo por fila, la parte derecha tras una tabulación
    /// derecha en `right_edge` (medida desde el margen izquierdo, o el ancho de la celda dentro de
    /// una región lado a lado).
    fn tabbed(&mut self, rows: &[(Line, Line)], right_edge: f32) {
        let (area_w, _) = self.area();
        let pos = if self.cell_width.is_some() {
            area_w
        } else {
            (right_edge - self.page.margins.x0).clamp(1.0, area_w)
        };
        let pos = twips(pos);
        for (left, right) in rows {
            let size = line_size(left).max(line_size(right));
            let size = if size > 0.0 {
                size
            } else {
                DEFAULT_HALF_PTS as f32 / 2.0
            };
            let step = self
                .steps
                .get(&half_points(size))
                .copied()
                .unwrap_or(self.default_step_em * size);
            let line = twips(step).clamp(MIN_LINE, MAX_LINE);
            let before = self.before_text(
                left.bbox.union(&right.bbox),
                (left.baseline, left.baseline),
                line,
                Self::leading(line, size),
                0,
            );
            let page_break = self.take_page_break();
            let _ = write!(self.body, "<w:p><w:pPr>{page_break}");
            self.last_para = Some(LastPara {
                pbdr_at: self.body.len(),
                bottom: left.bbox.y1.max(right.bbox.y1),
                size,
            });
            let body = &mut self.body;
            let _ = write!(
                body,
                concat!(
                    r#"<w:tabs><w:tab w:val="right" w:pos="{pos}"/></w:tabs>"#,
                    r#"<w:spacing w:before="{before}" w:after="0" w:line="{line}" w:lineRule="{rule}"/>"#,
                    r#"<w:jc w:val="left"/></w:pPr>"#
                ),
                rule = line_rule(line, size),
                pos = pos,
                before = before,
                line = line,
            );
            let mut runs = Runs::default();
            runs.line(left, None);
            runs.write(body);
            body.push_str("<w:r><w:tab/></w:r>");
            let mut runs = Runs::default();
            runs.line(right, None);
            runs.write(body);
            body.push_str("</w:p>");
        }
        self.after_table = false;
    }

    /// Bloque de código: un párrafo, `w:br` entre líneas (las vacías solo dejan su salto).
    fn code(&mut self, b: &Block) {
        let over = RunStyleOverride {
            font: CODE_FONT,
            half_pts: half_points(block_size(b).unwrap_or(DEFAULT_HALF_PTS as f32 / 2.0)),
        };
        let size = over.half_pts as f32 / 2.0;
        let line = self.line_spacing(b);
        let before = self.before(b.bbox, Self::leading(line, size), 0);
        let body = &mut self.body;
        let _ = write!(
            body,
            r#"<w:p><w:pPr><w:spacing w:before="{before}" w:after="0" w:line="{line}" w:lineRule="atLeast"/><w:jc w:val="left"/></w:pPr>"#
        );
        for (i, l) in b.lines.iter().enumerate() {
            if i > 0 {
                body.push_str("<w:r><w:br/></w:r>");
            }
            let mut runs = Runs::default();
            runs.line(l, Some(&over));
            runs.write(body);
        }
        body.push_str("</w:p>");
        self.after_table = false;
    }

    /// Guarda un PNG en `word/media` con su relación: (número, nombre, `rId`).
    fn add_png(&mut self, png: &[u8]) -> SpResult<(usize, String, String)> {
        self.media += 1;
        let n = self.media;
        let name = format!("image{n}.png");
        self.put(&format!("word/media/{name}"), png, false)?;
        let rid = format!("rId{}", n + 2);
        self.rels.push(format!(
            r#"<Relationship Id="{rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{name}"/>"#
        ));
        Ok((n, name, rid))
    }

    fn image(&mut self, img: &ImageObj) -> SpResult<()> {
        if img.png.is_empty() {
            return Ok(());
        }
        let (max_w, max_h) = self.area();
        let (w, h) = (img.bbox.width().max(1.0), img.bbox.height().max(1.0));
        let scale = (max_w / w).min(max_h / h).min(1.0);
        let (cx, cy) = (emu(w * scale), emu(h * scale));
        let (n, name, rid) = self.add_png(&img.png)?;
        let before = self.before(img.bbox, 0.0, 0);
        let page_w = self.page.width_pt;
        let centre = (img.bbox.x0 + img.bbox.x1) / 2.0;
        let align =
            if self.cell_width.is_none() && (centre - page_w / 2.0).abs() < CENTER_TOL * page_w {
                "center"
            } else {
                "left"
            };
        let _ = write!(
            self.body,
            concat!(
                r#"<w:p><w:pPr><w:spacing w:before="{before}" w:after="0"/><w:jc w:val="{align}"/></w:pPr><w:r><w:drawing>"#,
                r#"<wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/>"#,
                r#"<wp:docPr id="{n}" name="Imagen {n}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr>"#,
                r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
                r#"<pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="{name}"/><pic:cNvPicPr/></pic:nvPicPr>"#,
                r#"<pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
                r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>"#,
                r#"</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#,
            ),
            before = before,
            align = align,
            cx = cx,
            cy = cy,
            n = n,
            name = name,
            rid = rid,
        );
        self.after_table = false;
        Ok(())
    }

    fn table(&mut self, t: &Table) {
        let (rows, cols) = (t.rows(), t.cols());
        if rows == 0 || cols == 0 {
            return;
        }
        if cols > MAX_TABLE_COLS {
            self.table_as_paragraphs(t);
            return;
        }
        // Una tabla justo detrás de otra se fundiría con ella en Word.
        if self.after_table {
            self.body.push_str(SPACER_P);
        }
        let _ = self.before(t.bbox, 0.0, 0);
        let (max_w, _) = self.area();
        let widths: Vec<f32> = t
            .col_edges
            .windows(2)
            .map(|e| (e[1] - e[0]).max(1.0))
            .collect();
        let total: f32 = widths.iter().sum();
        // En una página fija, la tabla flota en su sitio y con su tamaño.
        let scale = if self.fixed.is_some() {
            1.0
        } else {
            (max_w / total).min(1.0)
        };
        let grid: Vec<u32> = widths.iter().map(|w| twips(w * scale).max(20)).collect();
        let floating = self.fixed.is_some();
        // Filas de alto exacto y texto colocado como en el PDF solo a tamaño real: escalada, la
        // fila encoge pero la letra no, y se cortaría.
        let exact = t.exact_rows && scale >= FULL_SCALE;
        let body = &mut self.body;
        body.push_str("<w:tbl><w:tblPr>");
        if floating {
            let _ = write!(
                body,
                concat!(
                    r#"<w:tblpPr w:leftFromText="0" w:rightFromText="0" w:topFromText="0" w:bottomFromText="0" "#,
                    r#"w:vertAnchor="page" w:horzAnchor="page" w:tblpX="{}" w:tblpY="{}"/><w:tblOverlap w:val="overlap"/>"#
                ),
                twips(t.bbox.x0.max(0.0)),
                twips(t.bbox.y0.max(0.0))
            );
        }
        let _ = write!(
            body,
            r#"<w:tblW w:w="{}" w:type="dxa"/>"#,
            grid.iter().sum::<u32>()
        );
        // Rejilla real (formulario): cada celda lleva sus bordes; sin bordes de tabla.
        let grid_borders = !t.borders.is_empty();
        if t.kind == TableKind::Ruled && !grid_borders {
            body.push_str("<w:tblBorders>");
            for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                let _ = write!(
                    body,
                    r#"<w:{side} w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#
                );
            }
            body.push_str("</w:tblBorders>");
        }
        body.push_str(r#"<w:tblLayout w:type="fixed"/>"#);
        if grid_borders {
            // Sin márgenes de tabla: cada celda lleva los suyos, los del PDF (`cell_fix`).
            body.push_str(concat!(
                r#"<w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/>"#,
                r#"<w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar>"#
            ));
        }
        body.push_str(r#"<w:tblLook w:val="0000" w:firstRow="0" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="1" w:noVBand="1"/></w:tblPr><w:tblGrid>"#);
        for g in &grid {
            let _ = write!(body, r#"<w:gridCol w:w="{g}"/>"#);
        }
        body.push_str("</w:tblGrid>");
        for r in 0..rows {
            let h = t
                .row_edges
                .get(r + 1)
                .zip(t.row_edges.get(r))
                .map_or(0.0, |(b, a)| (b - a) * scale);
            let _ = write!(
                body,
                r#"<w:tr><w:trPr><w:trHeight w:val="{}" w:hRule="{}"/></w:trPr>"#,
                twips(h),
                if exact { "exact" } else { "atLeast" }
            );
            let mut c = 0;
            while c < cols {
                let cell = t.cell(r, c);
                let (span, kind) = match cell {
                    Some(x) if x.col == c && x.row == r => {
                        (x.colspan.clamp(1, cols - c), CellKind::Origin(x))
                    }
                    Some(x) if x.col == c && x.row < r => {
                        (x.colspan.clamp(1, cols - c), CellKind::Continue(x))
                    }
                    _ => (1, CellKind::Empty),
                };
                let width: u32 = grid[c..c + span].iter().sum();
                let borders = grid_borders.then(|| {
                    cell.and_then(|x| t.cells.iter().position(|y| std::ptr::eq(x, y)))
                        .and_then(|i| t.borders.get(i))
                        .copied()
                        .unwrap_or_default()
                });
                // Rejilla real: el texto de la celda donde está en el PDF.
                let fix = match (&kind, grid_borders) {
                    (CellKind::Origin(x), true) if exact => {
                        let edge = |v: &[f32], i: usize| v.get(i).copied();
                        match (
                            edge(&t.col_edges, x.col),
                            edge(&t.col_edges, x.col + x.colspan),
                            edge(&t.row_edges, x.row),
                            edge(&t.row_edges, x.row + x.rowspan),
                        ) {
                            (Some(x0), Some(x1), Some(y0), Some(y1)) => {
                                cell_fix(x, Rect { x0, y0, x1, y1 }, scale)
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                write_cell(
                    body,
                    width,
                    span,
                    &kind,
                    CellOpts {
                        borders: borders.as_ref(),
                        keep_lines: exact,
                        fix,
                    },
                );
                c += span;
            }
            body.push_str("</w:tr>");
        }
        body.push_str("</w:tbl>");
        self.after_table = true;
    }

    /// Tabla más ancha de lo que Word admite ([`MAX_TABLE_COLS`]): un párrafo por fila con texto,
    /// con las celdas separadas por tabuladores (una celda combinada, en su primera posición).
    fn table_as_paragraphs(&mut self, t: &Table) {
        let mut before = self.before(t.bbox, 0.0, 0);
        for r in 0..t.rows() {
            let cells: Vec<Option<&Cell>> = (0..t.cols())
                .map(|c| {
                    t.cell(r, c)
                        .filter(|x| x.row == r && x.col == c && !x.text.trim().is_empty())
                })
                .collect();
            if cells.iter().all(Option::is_none) {
                continue;
            }
            let _ = write!(
                self.body,
                r#"<w:p><w:pPr><w:spacing w:before="{before}" w:after="0"/></w:pPr>"#
            );
            for (c, cell) in cells.into_iter().enumerate() {
                if c > 0 {
                    self.body.push_str("<w:r><w:tab/></w:r>");
                }
                if let Some(cell) = cell {
                    cell_runs(cell, false).write(&mut self.body);
                }
            }
            self.body.push_str("</w:p>");
            before = 0;
        }
        self.after_table = false;
    }

    /// Región lado a lado: tabla de una fila sin bordes ni márgenes de celda; cada celda, los
    /// elementos de su columna (listas cerradas en cada borde).
    fn columns(&mut self, it: &DocItem, cols: &[Vec<DocItem>], widths: &[f32]) -> SpResult<()> {
        if cols.is_empty() {
            return Ok(());
        }
        if self.after_table {
            self.body.push_str(SPACER_P);
        }
        let bbox = item_bbox(it);
        // El hueco medido sobre la región lo hereda el primer elemento de cada celda: su
        // «anterior» queda a esa distancia por encima de la cima de la región. Si la región abre
        // una página nueva (hueco no medible), sus celdas empiezan como cualquier elemento que
        // abre página (`Unknown`), no como el principio del documento.
        let cell_prev = match (self.prev, bbox, bbox.and_then(|b| self.gap_above(b))) {
            (_, Some(b), Some(gap)) => Prev::Bottom(b.y0 - gap),
            (Prev::Unknown, _, _) => Prev::Unknown,
            (Prev::PageTop, _, _) => Prev::PageTop,
            _ => Prev::Start,
        };
        let (max_w, _) = self.area();
        let widths: Vec<f32> = (0..cols.len())
            .map(|i| {
                widths
                    .get(i)
                    .copied()
                    .unwrap_or(max_w / cols.len() as f32)
                    .max(1.0)
            })
            .collect();
        let total: f32 = widths.iter().sum();
        let scale = (max_w / total).min(1.0);
        let mut grid: Vec<u32> = widths.iter().map(|w| twips(w * scale).max(20)).collect();
        // La última columna llega hasta el borde del área disponible.
        let used: u32 = grid.iter().rev().skip(1).sum();
        if let Some(last) = grid.last_mut() {
            *last = (*last).max(twips(max_w).saturating_sub(used));
        }
        let _ = write!(
            self.body,
            r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/><w:tblBorders>"#,
            grid.iter().sum::<u32>()
        );
        for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            let _ = write!(self.body, r#"<w:{side} w:val="nil"/>"#);
        }
        self.body.push_str(concat!(
            r#"</w:tblBorders><w:tblLayout w:type="fixed"/><w:tblCellMar>"#,
            r#"<w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/>"#,
            r#"<w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar>"#,
            r#"<w:tblLook w:val="0000" w:firstRow="0" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="1" w:noVBand="1"/></w:tblPr><w:tblGrid>"#
        ));
        for g in &grid {
            let _ = write!(self.body, r#"<w:gridCol w:w="{g}"/>"#);
        }
        self.body.push_str("</w:tblGrid><w:tr>");
        let outer = self.cell_width;
        for (col, g) in cols.iter().zip(&grid) {
            let _ = write!(
                self.body,
                r#"<w:tc><w:tcPr><w:tcW w:w="{g}" w:type="dxa"/></w:tcPr>"#
            );
            self.cell_width = Some(*g as f32 / TWIPS_PER_PT);
            self.prev = cell_prev;
            self.prev_baseline = None;
            self.after_table = false;
            self.lists.close();
            let start = self.body.len();
            for nested in col {
                self.item(nested)?;
            }
            self.lists.close();
            if self.after_table || self.body.len() == start {
                self.body.push_str(SPACER_P);
            }
            self.body.push_str("</w:tc>");
        }
        self.cell_width = outer;
        self.body.push_str("</w:tr></w:tbl>");
        self.after_table = true;
        // Un filete tras la región no es borde de un párrafo de dentro de una celda.
        self.last_para = None;
        self.prev_baseline = None;
        self.prev = bbox.map_or(Prev::Unknown, |b| Prev::Bottom(b.y1));
        Ok(())
    }

    /// `w:sectPr` de la sección de texto que fluye (la página de [`PageSetup`]).
    fn flow_sect(&self) -> String {
        let p = self.page;
        let page_twips = |pt: f32| twips(pt).clamp(MIN_PAGE_TWIPS, MAX_PAGE_TWIPS);
        let (pw, ph) = (page_twips(p.width_pt), page_twips(p.height_pt));
        let orient = if pw > ph {
            r#" w:orient="landscape""#
        } else {
            ""
        };
        let m = &p.margins;
        let (top, bottom) = (twips(m.y0), twips(m.y1));
        let cols = if p.columns == 2 {
            format!(r#"<w:cols w:num="2" w:space="{COLUMN_SPACE}"/>"#)
        } else {
            format!(r#"<w:cols w:space="{COLUMN_SPACE}"/>"#)
        };
        format!(
            concat!(
                r#"<w:sectPr><w:pgSz w:w="{pw}" w:h="{ph}"{orient}/>"#,
                r#"<w:pgMar w:top="{top}" w:right="{right}" w:bottom="{bottom}" w:left="{left}" w:header="{header}" w:footer="{footer}" w:gutter="0"/>"#,
                r#"{cols}</w:sectPr>"#
            ),
            pw = pw,
            ph = ph,
            orient = orient,
            top = top,
            right = twips(m.x1),
            bottom = bottom,
            left = twips(m.x0),
            header = top / 2,
            footer = bottom / 2,
            cols = cols,
        )
    }

    fn finish(mut self, items: &[DocItem]) -> SpResult<()> {
        let sect = match self.final_sect.take() {
            Some(s) => s,
            None => {
                if self.body.len() == self.section_start || self.after_table {
                    self.body.push_str(SPACER_P);
                }
                self.flow_sect()
            }
        };
        let mut doc = String::with_capacity(self.body.len() + 2048);
        doc.push_str(concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
            r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
            r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
            r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
            r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" "#,
            r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><w:body>"#
        ));
        doc.push_str(&self.body);
        doc.push_str(&sect);
        doc.push_str("</w:body></w:document>");
        self.put("word/document.xml", doc.as_bytes(), true)?;
        self.put("word/styles.xml", styles_xml(items).as_bytes(), true)?;
        let numbering = self.lists.xml();
        self.put("word/numbering.xml", numbering.as_bytes(), true)?;
        let mut rels = String::from(concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
            r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
            r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>"#,
        ));
        for r in &self.rels {
            rels.push_str(r);
        }
        rels.push_str("</Relationships>");
        self.put("word/_rels/document.xml.rels", rels.as_bytes(), true)?;
        self.put("_rels/.rels", TPL_ROOT_RELS.as_bytes(), true)?;
        self.put("[Content_Types].xml", TPL_CONTENT_TYPES.as_bytes(), true)?;
        let inner = self.zip.finish().map_err(zip_err)?;
        drop(inner);
        Ok(())
    }
}

const TPL_ROOT_RELS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
    r#"</Relationships>"#
);

const TPL_CONTENT_TYPES: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
    r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
    r#"<Default Extension="xml" ContentType="application/xml"/>"#,
    r#"<Default Extension="png" ContentType="image/png"/>"#,
    r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
    r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
    r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#,
    r#"</Types>"#
);

/// Qué va en una posición de la rejilla.
enum CellKind<'a> {
    /// Esquina superior izquierda de una celda (con su contenido).
    Origin(&'a Cell),
    /// Continuación vertical de una celda combinada de una fila anterior.
    Continue(&'a Cell),
    Empty,
}

/// Un lado de `w:tcBorders`: el trazo del PDF o `nil`.
fn border_side(body: &mut String, side: &str, b: Border) {
    match b {
        Some((w, Rgba(r, g, bl, _))) => {
            let sz = ((w * 8.0).round() as u32).clamp(2, 96);
            let _ = write!(
                body,
                r#"<w:{side} w:val="single" w:sz="{sz}" w:space="0" w:color="{r:02X}{g:02X}{bl:02X}"/>"#
            );
        }
        None => {
            let _ = write!(body, r#"<w:{side} w:val="nil"/>"#);
        }
    }
}

/// Celda de tabla. `borders`: los de cada lado (tablas de rejilla real). `keep_lines`: las
/// líneas de la celda se separan con `w:br` (filas de alto fijo) en lugar de fluir.
/// Texto de una celda de rejilla real colocado como en el PDF (twips): márgenes izquierdo y
/// derecho, espacio antes de la primera línea (celda alineada arriba) e interlineado exacto.
#[derive(Debug, Clone, PartialEq)]
struct CellFix {
    left: u32,
    right: u32,
    /// Alineación de sus líneas (por sus bordes; la de la caja del conjunto engaña con una línea
    /// larga y otra corta).
    align: Align,
    /// Interlineado exacto.
    line: u32,
    /// Espacio antes de cada línea: la primera desde el borde superior de la celda; las demás,
    /// desde la anterior.
    befores: Vec<u32>,
}

/// [`CellFix`] de la celda `c` con caja `rect` (pt del PDF; la tabla se escribe a `scale`), o
/// `None` si no tiene tramos.
fn cell_fix(c: &Cell, rect: Rect, scale: f32) -> Option<CellFix> {
    let first = c.spans.first()?;
    let mut size = first.size;
    // Líneas (en orden de aparición): línea base y extensión horizontal.
    let mut lines: Vec<(f32, f32, f32)> = Vec::new();
    for s in &c.spans {
        size = size.max(s.size);
        match lines
            .iter_mut()
            .find(|(b, _, _)| (b - s.baseline).abs() < SAME_BASELINE)
        {
            Some((_, x0, x1)) => {
                *x0 = x0.min(s.bbox.x0);
                *x1 = x1.max(s.bbox.x1);
            }
            None => lines.push((s.baseline, s.bbox.x0, s.bbox.x1)),
        }
    }
    let x0 = lines.iter().map(|l| l.1).fold(f32::MAX, f32::min);
    let x1 = lines.iter().map(|l| l.2).fold(f32::MIN, f32::max);
    // Pasos de línea normales (los saltos grandes son huecos, no interlineado).
    let mut steps: Vec<f32> = lines
        .windows(2)
        .map(|w| w[1].0 - w[0].0)
        .filter(|d| (0.0..=CELL_STEP_MAX_EM * size).contains(d))
        .collect();
    let step = median(&mut steps)
        .unwrap_or(DEFAULT_STEP_EM * size)
        .max(size);
    let mut befores = Vec::with_capacity(lines.len());
    let mut prev = None;
    for &(b, _, _) in &lines {
        let gap = match prev {
            None => b - rect.y0 - step + fixed::FIXED_DESCENT_EM * size,
            Some(p) => b - p - step,
        };
        befores.push(twips((gap * scale).max(0.0)));
        prev = Some(b);
    }
    let align = if lines.len() < 2 {
        c.align
    } else {
        let spread = |f: &dyn Fn(&(f32, f32, f32)) -> f32| {
            let v: Vec<f32> = lines.iter().map(f).collect();
            v.iter().copied().fold(f32::MIN, f32::max) - v.iter().copied().fold(f32::MAX, f32::min)
        };
        let (l, m, r) = (
            spread(&|l| l.1),
            spread(&|l| (l.1 + l.2) / 2.0),
            spread(&|l| l.2),
        );
        if l <= m && l <= r {
            Align::Left
        } else if m <= r {
            Align::Center
        } else {
            Align::Right
        }
    };
    let (left, right) = match align {
        Align::Center => (0.0, 0.0),
        Align::Right => (0.0, rect.x1 - x1),
        _ => (x0 - rect.x0, 0.0),
    };
    let tw = |pt: f32| twips((pt * scale).max(0.0));
    Some(CellFix {
        left: tw(left),
        right: tw(right),
        align,
        line: twips(step).clamp(MIN_LINE, MAX_LINE),
        befores,
    })
}

/// Cómo se escribe una celda: bordes por lado (tablas de rejilla real), líneas separadas con
/// `w:br` (filas de alto fijo) en lugar de fluir, y texto colocado como en el PDF.
struct CellOpts<'a> {
    borders: Option<&'a CellBorders>,
    keep_lines: bool,
    fix: Option<CellFix>,
}

/// Escala a partir de la cual una tabla se escribe a tamaño real.
const FULL_SCALE: f32 = 0.999;

/// Dos tramos a menos de esto (pt) en vertical están en la misma línea.
const SAME_BASELINE: f32 = 1.0;
/// Paso máximo (em) entre dos líneas de una celda que cuenta como interlineado.
const CELL_STEP_MAX_EM: f32 = 2.0;

fn write_cell(body: &mut String, width: u32, span: usize, kind: &CellKind<'_>, opts: CellOpts<'_>) {
    let CellOpts {
        borders,
        keep_lines,
        fix,
    } = opts;
    let _ = write!(body, r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>"#);
    if span > 1 {
        let _ = write!(body, r#"<w:gridSpan w:val="{span}"/>"#);
    }
    let cell = match kind {
        CellKind::Origin(c) => {
            if c.rowspan > 1 {
                body.push_str(r#"<w:vMerge w:val="restart"/>"#);
            }
            Some(*c)
        }
        CellKind::Continue(_) => {
            body.push_str("<w:vMerge/>");
            None
        }
        CellKind::Empty => None,
    };
    if let Some(b) = borders {
        body.push_str("<w:tcBorders>");
        border_side(body, "top", b.top);
        border_side(body, "left", b.left);
        border_side(body, "bottom", b.bottom);
        border_side(body, "right", b.right);
        body.push_str("</w:tcBorders>");
    }
    let fill = match kind {
        CellKind::Origin(c) | CellKind::Continue(c) => c.fill,
        CellKind::Empty => None,
    };
    if let Some(Rgba(r, g, b, _)) = fill {
        let _ = write!(
            body,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="{r:02X}{g:02X}{b:02X}"/>"#
        );
    }
    if let (Some(f), Some(c)) = (fix, cell) {
        let _ = write!(
            body,
            concat!(
                r#"<w:tcMar><w:left w:w="{}" w:type="dxa"/><w:right w:w="{}" w:type="dxa"/></w:tcMar>"#,
                r#"<w:vAlign w:val="top"/></w:tcPr>"#
            ),
            f.left, f.right
        );
        // Un párrafo por línea, cada una con su línea base (si las líneas del texto cuadran con
        // las de los tramos); si no, un párrafo con las líneas separadas por `w:br`.
        let runs = cell_runs(c, true);
        let lines = if f.befores.len() == c.text.split('\n').count() {
            runs.split_lines()
        } else {
            vec![runs]
        };
        for (k, r) in lines.iter().enumerate() {
            let before = f.befores.get(k).copied().unwrap_or(0);
            let _ = write!(
                body,
                concat!(
                    r#"<w:p><w:pPr><w:spacing w:before="{}" w:after="0" w:line="{}" w:lineRule="exact"/>"#,
                    r#"<w:jc w:val="{}"/></w:pPr>"#
                ),
                before,
                f.line,
                jc(f.align)
            );
            r.write(body);
            body.push_str("</w:p>");
        }
        body.push_str("</w:tc>");
        return;
    }
    body.push_str(
        r#"<w:vAlign w:val="center"/></w:tcPr><w:p><w:pPr><w:spacing w:before="0" w:after="0"/>"#,
    );
    let align = cell.map_or(Align::Left, |c| c.align);
    let _ = write!(body, r#"<w:jc w:val="{}"/></w:pPr>"#, jc(align));
    if let Some(c) = cell {
        cell_runs(c, keep_lines).write(body);
    }
    body.push_str("</w:p></w:tc>");
}

/// Trozos de una celda: los tramos en orden con los separadores del texto (las líneas de la
/// celda fluyen: `'\n'` pasa a espacio, salvo con `keep_lines`, que las separa con `w:br`). Si
/// los tramos no cuadran con el texto, el texto entero con el estilo del primer tramo.
fn cell_runs(c: &Cell, keep_lines: bool) -> Runs {
    let text = if keep_lines {
        c.text.clone()
    } else {
        c.text.replace('\n', " ")
    };
    let mut runs = Runs::default();
    let Some(first) = c.spans.first() else {
        if !text.is_empty() {
            runs.0.push((
                RunStyle {
                    font: DEFAULT_FONT.into(),
                    half_pts: DEFAULT_HALF_PTS,
                    bold: false,
                    italic: false,
                    color: (0, 0, 0),
                },
                text,
            ));
        }
        return runs;
    };
    let mut style = RunStyle::of(first);
    let mut cursor = 0;
    for s in &c.spans {
        let Some(pos) = text[cursor..].find(&s.text) else {
            let mut whole = Runs::default();
            whole.push(&RunStyle::of(first), &text);
            return whole;
        };
        let next = RunStyle::of(s);
        runs.push(&style, &text[cursor..cursor + pos]);
        runs.push(&next, &s.text);
        style = next;
        cursor += pos + s.text.len();
    }
    runs.push(&style, &text[cursor..]);
    runs
}

#[cfg(test)]
mod tests {
    use super::parse_marker;

    fn parsed(m: &str, level: usize, prefer: Option<&str>) -> (&'static str, Option<u32>, String) {
        let (d, v) = parse_marker(m, level, prefer);
        (d.fmt, v, d.text)
    }

    #[test]
    fn markers_give_format_value_and_punctuation() {
        assert_eq!(parsed("6.", 0, None), ("decimal", Some(6), "%1.".into()));
        assert_eq!(parsed("12)", 1, None), ("decimal", Some(12), "%2)".into()));
        assert_eq!(
            parsed("a)", 0, None),
            ("lowerLetter", Some(1), "%1)".into())
        );
        assert_eq!(
            parsed("B.", 0, None),
            ("upperLetter", Some(2), "%1.".into())
        );
        assert_eq!(
            parsed("(iv)", 0, None),
            ("lowerRoman", Some(4), "(%1)".into())
        );
        assert_eq!(
            parsed("IX.", 0, None),
            ("upperRoman", Some(9), "%1.".into())
        );
        assert_eq!(
            parsed("c)", 0, None),
            ("lowerLetter", Some(3), "%1)".into())
        );
        // La marca acaba en el primer signo: «1.2.» se lee como «1.».
        assert_eq!(parsed("1.2.", 0, None), ("decimal", Some(1), "%1.".into()));
        assert_eq!(parsed("1a)", 0, None), ("decimal", None, "%1)".into()));
        assert_eq!(parsed("•", 0, None), ("decimal", None, "%1".into()));
    }

    #[test]
    fn a_letter_that_is_also_roman_follows_the_open_list() {
        // Sola, «i)» es romano; dentro de a)…h) es la novena letra.
        assert_eq!(parsed("i)", 0, None).0, "lowerRoman");
        assert_eq!(
            parsed("i)", 0, Some("lowerLetter")),
            ("lowerLetter", Some(9), "%1)".into())
        );
        assert_eq!(parsed("V.", 0, Some("upperLetter")).1, Some(22));
        // Un número no cambia por el formato preferido.
        assert_eq!(parsed("3.", 0, Some("lowerLetter")).0, "decimal");
    }
}
