//! Contrato del reconocimiento de una página: lo que usan los motores de conversión, para
//! poder probarlos sin Tesseract.

use std::fmt;
use std::time::Duration;

use sp_core::{JobCtx, SpResult};

use crate::{Lang, OcrLine, OcrWord, PageImage};

/// Qué reconocer y con cuánto plazo.
#[derive(Debug, Clone)]
pub struct RecognizeOptions {
    /// Entre 1 y [`MAX_LANGS`](crate::MAX_LANGS).
    pub langs: Vec<Lang>,
    /// Devolver además un PDF con solo la capa de texto invisible.
    pub text_pdf: bool,
    /// Plazo de la página entera; manda el de la tarea si es menor.
    pub timeout: Duration,
}

/// Resultado de una página. Su `Debug` no muestra nada del texto reconocido.
#[derive(Clone)]
pub struct Recognized {
    /// Giro horario aplicado a la imagen para ponerla derecha: 0, 90, 180 o 270.
    pub rotation: u16,
    /// Tamaño de la imagen ya derecha; las cajas de `lines` son de esa imagen.
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: u32,
    pub lines: Vec<OcrLine>,
    /// PDF de una página, del tamaño de la imagen derecha, con el texto invisible.
    pub text_pdf: Option<Vec<u8>>,
}

impl fmt::Debug for Recognized {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recognized")
            .field("rotation", &self.rotation)
            .field("width_px", &self.width_px)
            .field("height_px", &self.height_px)
            .field("dpi", &self.dpi)
            .field("lines", &self.lines)
            // El PDF lleva el texto dentro: solo su tamaño.
            .field("text_pdf_bytes", &self.text_pdf.as_ref().map(Vec::len))
            .finish()
    }
}

impl Recognized {
    pub fn words(&self) -> impl Iterator<Item = &OcrWord> {
        self.lines.iter().flat_map(|line| &line.words)
    }

    /// Confianza media de las palabras (0 a 100); `None` si no se reconoció ninguna.
    #[must_use]
    pub fn mean_confidence(&self) -> Option<f32> {
        let (sum, count) = self
            .words()
            .fold((0.0_f32, 0_u32), |(sum, n), word| (sum + word.conf, n + 1));
        (count > 0).then(|| sum / count as f32)
    }
}

/// Reconocedor de texto de imágenes de página.
pub trait Recognizer: Send + Sync {
    /// Si está todo lo necesario para reconocer.
    fn available(&self) -> bool;

    /// Reconoce `image`. Una página en blanco no es un error: `lines` queda vacío.
    ///
    /// # Errors
    /// `Cancelled`, `Timeout`, `Unsupported` (idiomas), `EngineUnavailable` (falta algo),
    /// `EngineFailed` o `Io`.
    fn recognize(
        &self,
        image: &PageImage,
        opts: &RecognizeOptions,
        ctx: &JobCtx,
    ) -> SpResult<Recognized>;
}
