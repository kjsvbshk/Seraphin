//! Análisis de maquetación: glifos → palabras → líneas → bloques → orden de lectura y semántica.
//!
//! Todo en puntos PDF, origen arriba-izquierda (como [`sp_pdf::PageContent`]). Los espacios
//! entre palabras salen solo de la geometría de los glifos, nunca del flujo de texto del PDF.

mod blocks;
mod editable;
mod geom;
mod grid;
mod lines;
mod order;
mod rules;
mod selection;
mod semantics;
mod shapes;
mod tabbed;
mod tables;
mod values;
mod words;

pub use blocks::{Align, Block, blocks};
pub use editable::{EditableBlock, EditableText, MAX_EDITABLE_BLOCKS, editable_text};
pub use grid::{GridResult, grid_tables};
pub use lines::{Line, lines};
pub use order::{ColumnLayout, reading_order};
pub use rules::RuleLine;
pub use selection::{MAX_SELECTABLE_WORDS, SelectableText, SelectableWord, selectable_text};
pub use semantics::{DocItem, DocumentAnalysis, DocumentAnalyzer, PageMode, analyze_document};
pub use shapes::{Shape, ShapeKind};
pub use tables::{Border, Cell, CellBorders, Table, TableKind, detect_tables};
pub use values::{CellValue, parse_cell_value};
pub use words::{Span, Word, words};
