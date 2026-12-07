//! Análisis de maquetación: glifos → palabras → líneas → bloques → orden de lectura y semántica.
//!
//! Todo en puntos PDF, origen arriba-izquierda (como [`sp_pdf::PageContent`]). Los espacios
//! entre palabras salen solo de la geometría de los glifos, nunca del flujo de texto del PDF.

mod blocks;
mod editable;
mod geom;
mod lines;
mod order;
mod selection;
mod semantics;
mod tables;
mod values;
mod words;

pub use blocks::{Align, Block, blocks};
pub use editable::{EditableBlock, EditableText, MAX_EDITABLE_BLOCKS, editable_text};
pub use lines::{Line, lines};
pub use order::{ColumnLayout, reading_order};
pub use selection::{MAX_SELECTABLE_WORDS, SelectableText, SelectableWord, selectable_text};
pub use semantics::{DocItem, DocumentAnalysis, DocumentAnalyzer, analyze_document};
pub use tables::{Cell, Table, TableKind, detect_tables};
pub use values::{CellValue, parse_cell_value};
pub use words::{Span, Word, words};
