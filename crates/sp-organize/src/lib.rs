//! Organizar PDF en Seraphin PDF (unir, dividir, extraer, borrar, rotar y ordenar páginas) con
//! `qpdf.exe`, incluido en la app y lanzado como proceso supervisado.
//!
//! Nunca se registran rutas, contraseñas ni la salida de qpdf.

mod blank;
mod exec;
mod pdfa;
mod plan;
mod qpdf;
mod ranges;

pub use exec::{AcroForm, Input, REPAIRED, SIGNED, deliver, path_text, run};
pub use pdfa::{NO_LONGER_PDFA, declared_part, pdfa_part, strip_pdfa_claim, without_claim};
pub use plan::{ItemSpec, MAX_ITEMS, Operation, OutputPlan, PageItem, Rotation, SplitMode, plan};
pub use qpdf::{BAD_JSON, Qpdf, QpdfRun};
pub use ranges::parse_ranges;
