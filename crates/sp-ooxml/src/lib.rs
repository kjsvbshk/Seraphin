//! Escritores OOXML de Seraphin PDF (xlsx, pptx y docx) y los constructores de modelo que pasan
//! del contenido de página ([`sp_pdf::PageContent`]) a hojas y diapositivas; el docx se escribe
//! desde el análisis de documento de `sp-reflow`.

mod docx;
mod pptx;
mod units;
mod xlsx;

pub use docx::{PageSetup, PageStats, fonts_used, write_docx, write_docx_fixed};
pub use pptx::{PptxWriter, SlideModel, slide_model, write_pptx};
pub use units::{FontChoice, font_family, office_font, pt_to_char_width};
pub use xlsx::{SheetItem, SheetModel, XlsxSummary, sheet_model, write_xlsx};
