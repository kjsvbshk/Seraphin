//! OCR de Seraphin PDF: idiomas, modelos, ejecución supervisada de `tesseract.exe`,
//! reconocimiento de páginas y su paso a `PageContent` para las conversiones.
//!
//! Tesseract usa rutas ANSI y admite un solo `--tessdata-dir`: cada tarea trabaja en una
//! carpeta temporal con [`TessData::stage`] y nombres de archivo relativos. Solo se le dan
//! imágenes PNG (o TIFF sin comprimir): su libtiff es mínima.
//!
//! Nunca se registra el texto reconocido ni ninguna ruta.

mod hocr;
mod lang;
mod recognize;
mod render;
mod run;
mod synth;
mod tessdata;

pub use hocr::{OcrLine, OcrWord, PxRect, parse_hocr};
pub use lang::{BUNDLED, DEFAULT_LANGS, Lang, MAX_LANGS, parse_langs};
pub use recognize::{RecognizeOptions, Recognized, Recognizer};
pub use render::{OCR_DPI, OCR_MAX_PIXELS, PageImage, ocr_size, render_for_ocr};
pub use run::{RunOutput, Tesseract};
pub use synth::{MIN_WORD_CONF, SCAN_COVERAGE, erase_words, synthetic_page};
pub use tessdata::{LangSource, LangStatus, TessData};
