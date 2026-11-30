use crate::Format;
use serde::{Deserialize, Serialize};
use sp_core::{JobCtx, OutputTarget, SpResult};
use std::path::PathBuf;

/// Identificador de motor; se serializa en `snake_case` (p. ej. `libre_office`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineId {
    LibreOffice,
    MsOffice,
    Reflow,
    Image,
    WebView,
    Tesseract,
}

impl EngineId {
    /// Nombre estable en `snake_case`, el mismo que usa serde.
    pub fn as_str(&self) -> &'static str {
        match self {
            EngineId::LibreOffice => "libre_office",
            EngineId::MsOffice => "ms_office",
            EngineId::Reflow => "reflow",
            EngineId::Image => "image",
            EngineId::WebView => "web_view",
            EngineId::Tesseract => "tesseract",
        }
    }
}

/// Estado de un motor tras sondearlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Ready,
    Missing(String),
    Unlicensed,
    Failed(String),
}

/// Motor elegido por el usuario; `Auto` deja decidir al registro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineMode {
    #[default]
    Auto,
    LibreOffice,
    MsOffice,
}

/// Una conversión de un archivo de entrada.
#[derive(Debug, Clone)]
pub struct ConvertRequest {
    pub input: PathBuf,
    pub from: Format,
    pub to: Format,
    pub options: serde_json::Value,
    pub output: OutputTarget,
}

/// Motor capaz de convertir entre formatos.
pub trait ConversionEngine: Send + Sync {
    fn id(&self) -> EngineId;
    fn supports(&self, from: Format, to: Format) -> bool;
    fn probe(&self) -> Availability;
    /// Disponibilidad para un par concreto (p. ej. HEIC → PDF exige libheif aunque el motor
    /// funcione). Por defecto, la del motor.
    fn probe_pair(&self, _from: Format, _to: Format) -> Availability {
        self.probe()
    }
    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>>;
    /// Como [`convert`](Self::convert), y además avisos para el usuario (en español) que el
    /// runner añade a `JobOutcome::notices` (p. ej. texto ilegible que pide OCR). Por defecto,
    /// sin avisos.
    fn convert_with_notices(
        &self,
        req: &ConvertRequest,
        ctx: &JobCtx,
    ) -> SpResult<(Vec<PathBuf>, Vec<String>)> {
        Ok((self.convert(req, ctx)?, Vec::new()))
    }
}
