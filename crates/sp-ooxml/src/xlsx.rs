//! PDF → Excel: modelo de hoja (una por página) y escritor xlsx sobre `rust_xlsxwriter`.
//!
//! Disposición de una hoja:
//! - Filas: los elementos (tablas y líneas de texto) van en el orden vertical de la página; entre
//!   dos elementos separados más de 1,5 líneas se deja una fila vacía.
//! - Columnas: cada tabla empieza en la columna A con sus propias columnas; el ancho de una
//!   columna es el mayor ancho geométrico de las tablas que la usan (`pt / 5,25`).
//! - Texto fuera de tablas: cada línea se parte en fragmentos donde el hueco entre palabras supera
//!   1 em; el primero va en A y los siguientes en la columna de la tabla de referencia (la de más
//!   columnas) donde caen, o en la siguiente libre.
//! - Estilos de cada celda desde su tramo dominante (el de más caracteres): fuente, tamaño,
//!   negrita, cursiva y color; además relleno, alineación y ajuste de texto si la celda tenía
//!   varias líneas. Los números se escriben como números con su formato.

use std::path::Path;

use rust_xlsxwriter::{Color, Format, FormatAlign, Workbook, Worksheet, XlsxError};
use sp_core::{ErrorCode, SpError, SpResult};
use sp_pdf::{PageContent, Rect, Rgba};
use sp_reflow::{
    Align, Cell, CellValue, Line, Span, Table, detect_tables, lines, parse_cell_value, words,
};

use crate::units::{font_family, pt_to_char_width};

/// Elemento de una hoja, en el orden vertical de la página.
#[derive(Debug, Clone, PartialEq)]
pub enum SheetItem {
    Table(Table),
    TextLine(Line),
}

impl SheetItem {
    fn bbox(&self) -> Rect {
        match self {
            SheetItem::Table(t) => t.bbox,
            SheetItem::TextLine(l) => l.bbox,
        }
    }

    /// Altura de una línea de texto del elemento (para medir separaciones).
    fn line_height(&self) -> f32 {
        let size = match self {
            SheetItem::Table(t) => t
                .cells
                .iter()
                .find_map(|c| dominant(&c.spans))
                .map_or(DEFAULT_SIZE, |s| s.size),
            SheetItem::TextLine(l) => l
                .words
                .iter()
                .flat_map(|w| &w.spans)
                .map(|s| s.size)
                .fold(0.0, f32::max),
        };
        size.max(1.0) * LINE_HEIGHT_EM
    }
}

/// Resumen de la escritura: lo que hubo que adaptar a los límites de Excel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[must_use]
pub struct XlsxSummary {
    /// Celdas con más de 32 767 unidades UTF-16, recortadas a ese tope.
    pub truncated_cells: usize,
}

/// Una hoja: una página del PDF, con sus elementos ordenados de arriba abajo.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetModel {
    pub name: String,
    pub items: Vec<SheetItem>,
}

/// Tamaño de letra supuesto si un elemento no tiene texto.
const DEFAULT_SIZE: f32 = 11.0;
/// Altura de línea en em (para separaciones y alturas de fila de texto).
const LINE_HEIGHT_EM: f32 = 1.2;
/// Separación (en líneas) a partir de la cual se deja una fila vacía.
const BLANK_ROW_GAP_LINES: f32 = 1.5;
/// Hueco entre palabras (en em) que parte una línea de texto en celdas.
const FRAGMENT_GAP_EM: f32 = 1.0;
/// Altura de fila por defecto de Excel (pt); solo se fija una altura mayor.
const DEFAULT_ROW_PT: f64 = 15.0;
/// Altura mínima (pt) de una fila de tabla.
const MIN_TABLE_ROW_PT: f32 = 8.0;
/// Holgura (pt) para decidir en qué columna de referencia cae un fragmento.
const COL_TOL: f32 = 2.0;
/// Un relleno con los tres canales ≥ esto es blanco (como el papel): no se pinta.
const WHITE: u8 = 250;
/// Una línea de una sola palabra con aspecto de identificador que deja menos de esta holgura (en
/// em) hasta la línea más ancha de otra celda de su columna se partió por caracteres: se une a la
/// siguiente sin espacio.
const GLUE_SLACK_EM: f32 = 0.6;
/// Topes de Excel: alto de fila (pt), ancho de columna (caracteres) y tamaño de letra (pt).
const MAX_ROW_PT: f64 = 409.0;
const MAX_COL_CHARS: f64 = 255.0;
const MAX_FONT_PT: f64 = 409.0;
/// Longitud máxima de una celda de Excel, en unidades UTF-16.
pub(crate) const UTF16_MAX: usize = 32_767;
/// Dos tramos van en la misma línea si sus líneas base distan ≤ esto × tamaño.
const SAME_LINE_EM: f32 = 0.3;

/// Modelo de hoja de una página: tablas ([`detect_tables`]) y líneas de texto restantes,
/// ordenadas por `y` (y por `x` a igual `y`).
#[must_use]
pub fn sheet_model(name: &str, page: &PageContent) -> SheetModel {
    let ls = lines(words(&page.glyphs));
    let rect = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: page.width,
        y1: page.height,
    };
    let (tables, rest) = detect_tables(&ls, &page.paths, rect);
    let mut items: Vec<SheetItem> = tables
        .into_iter()
        .map(SheetItem::Table)
        .chain(rest.into_iter().map(SheetItem::TextLine))
        .collect();
    items.sort_by(|a, b| {
        let (ra, rb) = (a.bbox(), b.bbox());
        ra.y0.total_cmp(&rb.y0).then(ra.x0.total_cmp(&rb.x0))
    });
    SheetModel {
        name: name.to_string(),
        items,
    }
}

fn xlsx_err(e: XlsxError) -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, format!("xlsx: {e}"))
}

fn too_big() -> SpError {
    SpError::with_detail(
        ErrorCode::Unsupported,
        "la hoja supera los límites de Excel",
    )
}

/// Escribe el libro en `out` (una ruta de trabajo: quien llama la copia al destino final con
/// `create_output`). Sin hojas, el libro lleva una hoja vacía. Los valores que superan los
/// límites de Excel se adaptan: alto de fila ≤ 409 pt, ancho de columna ≤ 255, letra ≤ 409 pt y
/// texto de celda ≤ 32 767 unidades UTF-16 (recortado; se cuenta en el resumen).
///
/// # Errors
/// `EngineFailed` si el escritor falla (p. ej. un nombre de hoja no válido o un error de E/S);
/// `Unsupported` si una hoja supera las filas o columnas de Excel.
pub fn write_xlsx(sheets: &[SheetModel], out: &Path) -> SpResult<XlsxSummary> {
    let mut wb = Workbook::new();
    let mut summary = XlsxSummary::default();
    for sheet in sheets {
        let ws = wb.add_worksheet();
        ws.set_name(&sheet.name).map_err(xlsx_err)?;
        write_sheet(ws, sheet, &mut summary)?;
    }
    if sheets.is_empty() {
        wb.add_worksheet();
    }
    wb.save(out).map_err(xlsx_err)?;
    Ok(summary)
}

fn write_sheet(ws: &mut Worksheet, sheet: &SheetModel, summary: &mut XlsxSummary) -> SpResult<()> {
    // Anchos: el mayor de cada índice de columna entre las tablas.
    let mut widths: Vec<f32> = Vec::new();
    for t in tables(sheet) {
        for (c, pair) in t.col_edges.windows(2).enumerate() {
            let w = pair[1] - pair[0];
            match widths.get_mut(c) {
                Some(cur) => *cur = cur.max(w),
                None => widths.push(w),
            }
        }
    }
    for (c, w) in widths.iter().enumerate() {
        ws.set_column_width(col_num(c)?, pt_to_char_width(*w).min(MAX_COL_CHARS))
            .map_err(xlsx_err)?;
    }
    // Tabla de referencia para colocar los fragmentos de texto: la de más columnas.
    let reference = tables(sheet).max_by_key(|t| t.cols());

    let mut row = 0usize;
    let mut prev_bottom: Option<f32> = None;
    for item in &sheet.items {
        let bbox = item.bbox();
        if let Some(bottom) = prev_bottom
            && bbox.y0 - bottom > BLANK_ROW_GAP_LINES * item.line_height()
        {
            row += 1;
        }
        match item {
            SheetItem::Table(t) => {
                write_table(ws, t, row, summary)?;
                row += t.rows();
            }
            SheetItem::TextLine(l) => {
                write_text_line(ws, l, row, reference, summary)?;
                row += 1;
            }
        }
        prev_bottom = Some(prev_bottom.map_or(bbox.y1, |b| b.max(bbox.y1)));
    }
    Ok(())
}

fn tables(sheet: &SheetModel) -> impl Iterator<Item = &Table> {
    sheet.items.iter().filter_map(|i| match i {
        SheetItem::Table(t) => Some(t),
        SheetItem::TextLine(_) => None,
    })
}

fn row_num(r: usize) -> SpResult<u32> {
    u32::try_from(r)
        .ok()
        .filter(|r| *r < 1_048_576)
        .ok_or_else(too_big)
}

fn col_num(c: usize) -> SpResult<u16> {
    u16::try_from(c)
        .ok()
        .filter(|c| *c < 16_384)
        .ok_or_else(too_big)
}

fn write_table(
    ws: &mut Worksheet,
    t: &Table,
    row0: usize,
    summary: &mut XlsxSummary,
) -> SpResult<()> {
    for (r, pair) in t.row_edges.windows(2).enumerate() {
        let h = f64::from((pair[1] - pair[0]).max(MIN_TABLE_ROW_PT)).min(MAX_ROW_PT);
        ws.set_row_height(row_num(row0 + r)?, h).map_err(xlsx_err)?;
    }
    // Referencia de cada línea: la línea más ancha de **otra** posición de su columna (hasta ahí
    // llega el texto); una celda combinada es su propio grupo.
    let metrics: Vec<Option<Vec<(f32, f32)>>> = t.cells.iter().map(line_metrics).collect();
    let mut flat: Vec<(usize, f32)> = Vec::new();
    for (ci, (cell, m)) in t.cells.iter().zip(&metrics).enumerate() {
        let group = if cell.colspan == 1 {
            cell.col
        } else {
            t.cols() + ci
        };
        flat.extend(m.iter().flatten().map(|(w, _)| (group, *w)));
    }
    let mut refs = other_widest(&flat).into_iter();
    for (cell, m) in t.cells.iter().zip(&metrics) {
        let measures: Option<Vec<LineMeasure>> = m.as_ref().map(|m| {
            m.iter()
                .map(|&(width, size)| LineMeasure {
                    width,
                    size,
                    reference: refs.next().flatten(),
                })
                .collect()
        });
        let lines = cell_lines(&cell.text);
        let text = joined_text(&lines, measures.as_deref());
        write_cell(ws, cell, row0, &text, summary)?;
    }
    Ok(())
}

/// Medidas de una línea de celda.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LineMeasure {
    width: f32,
    size: f32,
    /// Ancho de la línea más ancha de otra posición del mismo grupo (columna), si la hay.
    reference: Option<f32>,
}

/// Para cada `(grupo, ancho)`, el mayor ancho de las **demás** entradas de su grupo: así la línea
/// más ancha no se mide contra sí misma.
fn other_widest(lines: &[(usize, f32)]) -> Vec<Option<f32>> {
    use std::collections::HashMap;
    // Las dos mayores de cada grupo, con su índice.
    let mut top: HashMap<usize, [Option<(f32, usize)>; 2]> = HashMap::new();
    for (i, &(g, w)) in lines.iter().enumerate() {
        let slot = top.entry(g).or_default();
        match slot {
            [Some(a), _] if w <= a.0 => {
                if slot[1].is_none_or(|b| w > b.0) {
                    slot[1] = Some((w, i));
                }
            }
            _ => {
                slot[1] = slot[0];
                slot[0] = Some((w, i));
            }
        }
    }
    lines
        .iter()
        .enumerate()
        .map(|(i, (g, _))| {
            top.get(g)?
                .iter()
                .flatten()
                .find(|(_, j)| *j != i)
                .map(|(w, _)| *w)
        })
        .collect()
}

/// Líneas de una celda, recortadas y sin las vacías: la misma normalización para el texto y para
/// las medidas.
fn cell_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

/// `true` si `tok` parece un identificador (ruta, nombre de archivo, `UPPER_SNAKE`, `camelCase`,
/// letras y cifras mezcladas): solo esos se parten por caracteres sin guion.
fn looks_like_identifier(tok: &str) -> bool {
    if tok.contains(['/', '\\', '.', '_']) {
        return true;
    }
    let chars: Vec<char> = tok.chars().collect();
    let camel = chars
        .windows(2)
        .any(|w| w[0].is_lowercase() && w[1].is_uppercase());
    let digits = chars.iter().any(char::is_ascii_digit);
    let letters = chars.iter().any(|c| c.is_alphabetic());
    camel || (digits && letters)
}

/// `true` si `line` acaba en un guion pegado a la palabra anterior (`CWE-`), no en uno suelto.
fn ends_with_attached_hyphen(line: &str) -> bool {
    line.strip_suffix('-')
        .and_then(|p| p.chars().last())
        .is_some_and(|c| !c.is_whitespace())
}

/// Texto de la celda en una sola pieza: las líneas se unen con un espacio, salvo:
/// - tras un guion pegado a una palabra (`CWE-`/`89`);
/// - cuando la línea es una sola palabra con aspecto de identificador que llega a la línea más
///   ancha de otra celda de la columna (holgura < 0,6 em): el PDF la partió por caracteres
///   (`…SqlInjectionLe`/`sson6a.java`).
///
/// `metrics` = medidas de cada línea, si se conocen (ver [`LineMeasure`]): la holgura se mide
/// contra la línea más ancha de otra posición de la columna, nunca contra la propia línea.
fn joined_text(lines: &[&str], metrics: Option<&[LineMeasure]>) -> String {
    let mut out = String::new();
    for (i, part) in lines.iter().enumerate() {
        let glued = i > 0 && {
            let prev = lines[i - 1];
            let at_edge = metrics.and_then(|m| m.get(i - 1)).is_some_and(|m| {
                m.reference
                    .is_some_and(|r| r - m.width < GLUE_SLACK_EM * m.size)
            });
            ends_with_attached_hyphen(prev)
                || (at_edge && !prev.contains(char::is_whitespace) && looks_like_identifier(prev))
        };
        if !out.is_empty() && !glued {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

/// (Ancho, tamaño de letra) de cada línea de la celda, agrupando sus tramos por línea base;
/// `None` si no cuadra con [`cell_lines`].
fn line_metrics(cell: &Cell) -> Option<Vec<(f32, f32)>> {
    let mut groups: Vec<(f32, f32, f32, f32)> = Vec::new(); // (línea base, tamaño, x0, x1)
    for s in cell.spans.iter().filter(|s| !s.text.trim().is_empty()) {
        match groups.last_mut() {
            Some(g) if (s.baseline - g.0).abs() <= SAME_LINE_EM * g.1.max(s.size) => {
                g.1 = g.1.max(s.size);
                g.2 = g.2.min(s.bbox.x0);
                g.3 = g.3.max(s.bbox.x1);
            }
            _ => groups.push((s.baseline, s.size, s.bbox.x0, s.bbox.x1)),
        }
    }
    (groups.len() == cell_lines(&cell.text).len())
        .then(|| groups.iter().map(|g| (g.3 - g.2, g.1)).collect())
}

/// Recorta `s` a [`UTF16_MAX`] unidades UTF-16 sin partir un carácter; `true` si recortó.
fn clamp_utf16(s: &str) -> (&str, bool) {
    let mut units = 0usize;
    for (i, ch) in s.char_indices() {
        units += ch.len_utf16();
        if units > UTF16_MAX {
            return (&s[..i], true);
        }
    }
    (s, false)
}

fn write_cell(
    ws: &mut Worksheet,
    cell: &Cell,
    row0: usize,
    text: &str,
    summary: &mut XlsxSummary,
) -> SpResult<()> {
    let r = row_num(row0 + cell.row)?;
    let c = col_num(cell.col)?;
    let wrap = cell_lines(&cell.text).len() > 1;
    let mut fmt =
        span_format(dominant(&cell.spans), cell.align, wrap).set_align(FormatAlign::VerticalCenter);
    if let Some(fill) = cell.fill.filter(|f| f.3 > 0 && !is_white(*f)) {
        fmt = fmt.set_background_color(color(fill));
    }
    if let CellValue::Number { format, .. } = &cell.value {
        fmt = fmt.set_num_format(format.as_str());
    }
    if cell.rowspan > 1 || cell.colspan > 1 {
        let r1 = row_num(row0 + cell.row + cell.rowspan - 1)?;
        let c1 = col_num(cell.col + cell.colspan - 1)?;
        ws.merge_range(r, c, r1, c1, "", &fmt).map_err(xlsx_err)?;
    }
    write_value(ws, r, c, &cell.value, text, &fmt, summary)
}

fn write_value(
    ws: &mut Worksheet,
    r: u32,
    c: u16,
    value: &CellValue,
    text: &str,
    fmt: &Format,
    summary: &mut XlsxSummary,
) -> SpResult<()> {
    match value {
        CellValue::Number { value, .. } => ws.write_number_with_format(r, c, *value, fmt),
        CellValue::Text(_) => {
            let (text, cut) = clamp_utf16(text);
            if cut {
                summary.truncated_cells += 1;
            }
            ws.write_string_with_format(r, c, text, fmt)
        }
        CellValue::Empty => ws.write_blank(r, c, fmt),
    }
    .map_err(xlsx_err)?;
    Ok(())
}

fn write_text_line(
    ws: &mut Worksheet,
    line: &Line,
    row: usize,
    reference: Option<&Table>,
    summary: &mut XlsxSummary,
) -> SpResult<()> {
    let r = row_num(row)?;
    let size = line
        .words
        .iter()
        .flat_map(|w| &w.spans)
        .map(|s| s.size)
        .fold(0.0, f32::max);
    let h = f64::from(size * LINE_HEIGHT_EM * 1.1)
        .ceil()
        .min(MAX_ROW_PT);
    if h > DEFAULT_ROW_PT {
        ws.set_row_height(r, h).map_err(xlsx_err)?;
    }
    let mut next_col = 0usize;
    for frag in fragments(line) {
        let x0 = frag.first().map_or(0.0, |w| w.bbox.x0);
        let col = reference.map_or(0, |t| reference_col(t, x0)).max(next_col);
        let text = frag
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let spans: Vec<Span> = frag.iter().flat_map(|w| w.spans.iter().cloned()).collect();
        let fmt = span_format(dominant(&spans), Align::Left, false);
        let value = parse_cell_value(&text);
        let fmt = match &value {
            CellValue::Number { format, .. } => fmt.set_num_format(format.as_str()),
            _ => fmt,
        };
        write_value(ws, r, col_num(col)?, &value, &text, &fmt, summary)?;
        next_col = col + 1;
    }
    Ok(())
}

/// Columna de la tabla de referencia (desplazada a la columna A) donde empieza `x0`.
fn reference_col(t: &Table, x0: f32) -> usize {
    t.col_edges
        .iter()
        .take(t.cols())
        .rposition(|e| *e <= x0 + COL_TOL)
        .unwrap_or(0)
}

/// Palabras de la línea partidas donde el hueco supera 1 em.
fn fragments(line: &Line) -> Vec<Vec<&sp_reflow::Word>> {
    let mut out: Vec<Vec<&sp_reflow::Word>> = Vec::new();
    let mut prev: Option<&sp_reflow::Word> = None;
    for w in &line.words {
        let size = w.spans.first().map_or(DEFAULT_SIZE, |s| s.size);
        let split = prev.is_some_and(|p| w.bbox.x0 - p.bbox.x1 > FRAGMENT_GAP_EM * size);
        match out.last_mut() {
            Some(cur) if !split => cur.push(w),
            _ => out.push(vec![w]),
        }
        prev = Some(w);
    }
    out
}

/// Tramo con más caracteres.
fn dominant(spans: &[Span]) -> Option<&Span> {
    spans
        .iter()
        .filter(|s| !s.text.trim().is_empty())
        .max_by_key(|s| s.text.chars().count())
}

fn is_white(c: Rgba) -> bool {
    c.0 >= WHITE && c.1 >= WHITE && c.2 >= WHITE
}

fn color(c: Rgba) -> Color {
    Color::RGB((u32::from(c.0) << 16) | (u32::from(c.1) << 8) | u32::from(c.2))
}

/// Formato de fuente y alineación horizontal desde el tramo dominante.
fn span_format(span: Option<&Span>, align: Align, wrap: bool) -> Format {
    let mut fmt = Format::new().set_align(match align {
        Align::Left => FormatAlign::Left,
        Align::Right => FormatAlign::Right,
        Align::Center => FormatAlign::Center,
        Align::Justify => FormatAlign::Justify,
    });
    if wrap {
        fmt = fmt.set_text_wrap();
    }
    let Some(s) = span else {
        return fmt;
    };
    // Medio punto: Excel no guarda más precisión útil.
    let size = (f64::from(s.size) * 2.0).round() / 2.0;
    fmt = fmt
        .set_font_name(font_family(&s.font))
        .set_font_size(size.clamp(1.0, MAX_FONT_PT))
        .set_font_color(color(s.color));
    if s.bold {
        fmt = fmt.set_bold();
    }
    if s.italic {
        fmt = fmt.set_italic();
    }
    fmt
}

#[cfg(test)]
mod tests {
    use super::{
        LineMeasure, UTF16_MAX, cell_lines, clamp_utf16, joined_text, looks_like_identifier,
        other_widest,
    };

    /// Une con la línea más ancha **de otras celdas** de la columna a `inner` pt.
    fn join(text: &str, metrics: Option<&[(f32, f32)]>, inner: f32) -> String {
        let m: Option<Vec<LineMeasure>> = metrics.map(|m| {
            m.iter()
                .map(|&(width, size)| LineMeasure {
                    width,
                    size,
                    reference: Some(inner),
                })
                .collect()
        });
        joined_text(&cell_lines(text), m.as_deref())
    }

    #[test]
    fn reference_is_the_widest_other_line_of_the_group() {
        let lines = [(0, 100.0), (0, 98.0), (0, 50.0), (1, 60.0)];
        assert_eq!(
            other_widest(&lines),
            vec![Some(98.0), Some(100.0), Some(100.0), None]
        );
    }

    #[test]
    fn the_widest_line_does_not_measure_against_itself() {
        // «A03:2021» es la línea más ancha de su columna y no hay otra igual: sin referencia, no
        // se sabe si llegó al borde, así que conserva el espacio.
        let m = [
            LineMeasure {
                width: 60.0,
                size: 8.0,
                reference: None,
            },
            LineMeasure {
                width: 40.0,
                size: 8.0,
                reference: None,
            },
        ];
        assert_eq!(
            joined_text(&cell_lines("A03:2021\nInjection"), Some(&m)),
            "A03:2021 Injection"
        );
        // Con otra línea mucho más ancha en la columna, tampoco.
        assert_eq!(
            join(
                "A03:2021\nInjection",
                Some(&[(60.0, 8.0), (40.0, 8.0)]),
                100.0
            ),
            "A03:2021 Injection"
        );
    }

    #[test]
    fn cell_lines_join_with_spaces_but_not_after_an_attached_hyphen() {
        assert_eq!(
            join("Uso de\nexecuteQuery()\n", None, 100.0),
            "Uso de executeQuery()"
        );
        assert_eq!(join("CWE-\n89", None, 100.0), "CWE-89");
        // Guion suelto (raya de enumeración): no pega.
        assert_eq!(join("a -\nb", None, 100.0), "a - b");
        assert_eq!(join(" sola ", None, 100.0), "sola");
    }

    #[test]
    fn lines_are_normalised_the_same_way_everywhere() {
        assert_eq!(cell_lines("\n x \n\n y \n"), vec!["x", "y"]);
        assert_eq!(join("\n x \n\n y \n", None, 100.0), "x y");
    }

    #[test]
    fn identifier_broken_by_characters_is_glued_back() {
        // Holgura 1 pt < 0,6 em de 8 pt: la línea llegó al borde de la columna.
        let m = [(99.0, 8.0), (30.0, 8.0)];
        assert_eq!(
            join("a/b/SqlInjectionLe\nsson6a.java", Some(&m), 100.0),
            "a/b/SqlInjectionLesson6a.java"
        );
        assert_eq!(
            join("XSS_REQUEST_TO_SER\nVLET", Some(&m), 100.0),
            "XSS_REQUEST_TO_SERVLET"
        );
    }

    #[test]
    fn ordinary_words_keep_their_space_even_when_filling_the_line() {
        // ~93 % del ancho: holgura 7 pt > 0,6 em.
        let m = [(93.0, 8.0), (40.0, 8.0)];
        assert_eq!(
            join("Configuración\nsegura", Some(&m), 100.0),
            "Configuración segura"
        );
        // Aunque llegue al borde: no parece un identificador.
        let m = [(99.5, 8.0), (40.0, 8.0)];
        assert_eq!(
            join("Configuración\nsegura", Some(&m), 100.0),
            "Configuración segura"
        );
        let m = [(30.0, 8.0), (60.0, 8.0)];
        assert_eq!(join("Alta\nprioridad", Some(&m), 100.0), "Alta prioridad");
        let m = [(99.0, 8.0), (40.0, 8.0)];
        assert_eq!(
            join("uso de la\nconsulta", Some(&m), 100.0),
            "uso de la consulta"
        );
    }

    #[test]
    fn identifier_shapes() {
        for yes in [
            "a/b",
            "x.java",
            "UPPER_SNAKE",
            "camelCase",
            "Sha256sum",
            "A03",
        ] {
            assert!(looks_like_identifier(yes), "{yes}");
        }
        for no in ["Configuración", "segura", "ALTA", "Crítica", "2021"] {
            assert!(!looks_like_identifier(no), "{no}");
        }
    }

    #[test]
    fn long_text_is_cut_at_the_utf16_limit_on_a_char_boundary() {
        let short = "abc";
        assert_eq!(clamp_utf16(short), (short, false));
        let long = "é".repeat(UTF16_MAX + 10);
        let (cut, was_cut) = clamp_utf16(&long);
        assert!(was_cut);
        assert_eq!(cut.encode_utf16().count(), UTF16_MAX);
        // Un carácter fuera del BMP (2 unidades) no se parte.
        let astral = format!("{}{}", "a".repeat(UTF16_MAX - 1), "😀");
        let (cut, was_cut) = clamp_utf16(&astral);
        assert!(was_cut);
        assert_eq!(cut.encode_utf16().count(), UTF16_MAX - 1);
    }
}
