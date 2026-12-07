//! PDFium para Seraphin PDF: abrir documentos, contar páginas y renderizar.
//!
//! # Hilos
//! PDFium no es reentrante por documento y sus tipos de `pdfium-render` no deben cruzar hilos
//! como si fueran datos de dominio. [`PdfService`] y [`PdfDoc`] se crean, usan y destruyen en un
//! único hilo dedicado (la Tarea 7 los envuelve). No hay estado global propio en este crate;
//! `pdfium-render` guarda internamente un único enlace a la DLL por proceso, por lo que la
//! primera DLL cargada es la que usan todos los [`PdfService`] posteriores.

mod content;
mod create;
mod edit;
mod extract;
mod forms;
mod render;
mod service;
mod text;
mod text_layer;
mod text_status;

pub use content::{BackgroundRemove, Glyph, ImageObj, PageContent, PathKind, PathObj, Rect, Rgba};
pub use create::{ImageToPdfOptions, Margin, Orientation, PageSize};
pub use edit::TextZone;
pub use extract::ImageFormat;
pub use forms::{AnnotationText, PageGlyph};
pub use render::MAX_RENDER_PIXELS;
pub use service::{PdfDoc, PdfService};
pub use text::TextChar;
pub use text_layer::{
    LayeredPdf, OCR_PROTECTED, TextLayer, add_text_layers, check_layer_input_size, layer_matrix,
};
pub use text_status::{PageTextInfo, union_coverage};

#[cfg(any(test, feature = "test-util"))]
pub use service::test_service;
