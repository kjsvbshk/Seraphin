//! Escritores OOXML de Seraphin PDF (xlsx, pptx y docx) y los constructores de modelo que pasan
//! del contenido de página ([`sp_pdf::PageContent`]) a hojas y diapositivas; el docx se escribe
//! desde el análisis de documento de `sp-reflow`.

mod docx;
mod pptx;
mod units;
mod xlsx;

pub use docx::{PageSetup, PageStats, write_docx};
pub use pptx::{PptxWriter, SlideModel, slide_model, write_pptx};
pub use units::{font_family, pt_to_char_width};
pub use xlsx::{SheetItem, SheetModel, XlsxSummary, sheet_model, write_xlsx};
