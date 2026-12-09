//! Capa de conversión de Seraphin PDF: formatos, motores, registro, validador y runner.

mod archives;
mod engine;
mod engines;
mod extract;
mod format;
mod html;
mod registry;
mod runner;
mod validate;

pub use archives::pages_preview;
pub use engine::{Availability, ConversionEngine, ConvertRequest, EngineId, EngineMode};
pub use engines::image::ImageEngine;
pub use engines::ocr::OcrEngine;
pub use engines::reflow::{FontCheck, ReflowEngine};
pub use engines::webview::{
    HtmlPrinter, WebViewEngine, epub_to_html, epub_to_html_ctx, epub_to_html_limited,
};
pub use format::Format;
pub use html::{html_head, looks_like_html};
pub use registry::{Capabilities, EngineStatus, PairCapability, Registry};
pub use runner::ConvertRunner;
pub use validate::{Expect, PdfInspector, validate_output};
