use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};
use strum::EnumIter;

/// Código estable de error, serializado en `snake_case` hacia el frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, EnumIter)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Password,
    CorruptPdf,
    NoPages,
    NoText,
    NoTextFound,
    NothingToExtract,
    TooLarge,
    Unsupported,
    EngineUnavailable,
    EngineFailed,
    Timeout,
    Cancelled,
    InvalidOutput,
    Io,
}

/// Error de dominio: un código más detalle opcional. El detalle es técnico (no se muestra al
/// usuario) salvo que se cree con [`SpError::with_user_detail`]: entonces es una frase en
/// español pensada para la interfaz (`user_detail: true`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, thiserror::Error)]
#[error("{code:?}{}", detail.as_deref().map(|d| format!(": {d}")).unwrap_or_default())]
pub struct SpError {
    pub code: ErrorCode,
    pub detail: Option<String>,
    /// Motor que falló (`snake_case`), si el error viene de un motor de conversión.
    #[serde(default)]
    pub engine: Option<String>,
    /// `detail` es texto para el usuario (en español, sin datos técnicos ni rutas).
    #[serde(default)]
    pub user_detail: bool,
}

pub type SpResult<T> = Result<T, SpError>;

impl SpError {
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            detail: None,
            engine: None,
            user_detail: false,
        }
    }

    pub fn with_detail(code: ErrorCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
            engine: None,
            user_detail: false,
        }
    }

    /// Como [`with_detail`](Self::with_detail), pero el detalle es una frase para el usuario
    /// (la interfaz la muestra bajo el mensaje). Nunca incluyas rutas ni salidas de procesos.
    pub fn with_user_detail(code: ErrorCode, detail: impl Into<String>) -> Self {
        Self {
            user_detail: true,
            ..Self::with_detail(code, detail)
        }
    }

    /// Indica qué motor produjo el error.
    pub fn with_engine(mut self, engine: impl Into<String>) -> Self {
        self.engine = Some(engine.into());
        self
    }

    /// Mensaje para el usuario, en español.
    pub fn message_es(&self) -> &'static str {
        match self.code {
            ErrorCode::Password => "El archivo está protegido con contraseña.",
            ErrorCode::CorruptPdf => "El archivo está dañado o no es válido.",
            ErrorCode::NoPages => "El PDF no tiene páginas.",
            ErrorCode::NoText => "El PDF no tiene texto seleccionable; prueba con OCR.",
            ErrorCode::NoTextFound => "El OCR no encontró texto legible en el documento.",
            ErrorCode::NothingToExtract => "Este PDF no tiene imágenes incrustadas.",
            ErrorCode::TooLarge => "El archivo es demasiado grande.",
            ErrorCode::Unsupported => "Este formato no está soportado.",
            ErrorCode::EngineUnavailable => "El motor de conversión no está disponible.",
            ErrorCode::EngineFailed => "La conversión falló.",
            ErrorCode::Timeout => "La conversión tardó demasiado y se detuvo.",
            ErrorCode::Cancelled => "Cancelado.",
            ErrorCode::InvalidOutput => "El resultado no es válido; no se ha guardado.",
            ErrorCode::Io => "No se pudo leer o escribir el archivo.",
        }
    }
}

impl From<std::io::Error> for SpError {
    fn from(e: std::io::Error) -> Self {
        Self::with_detail(ErrorCode::Io, e.to_string())
    }
}

/// Forma hacia el frontend: `{ code, message, detail, user_detail, engine? }` (`message` en
/// español).
impl Serialize for SpError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s =
            serializer.serialize_struct("SpError", 4 + usize::from(self.engine.is_some()))?;
        s.serialize_field("code", &self.code)?;
        s.serialize_field("message", self.message_es())?;
        s.serialize_field("detail", &self.detail)?;
        s.serialize_field("user_detail", &self.user_detail)?;
        if let Some(engine) = &self.engine {
            s.serialize_field("engine", engine)?;
        }
        s.end()
    }
}
