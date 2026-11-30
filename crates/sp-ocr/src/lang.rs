use serde::{Deserialize, Serialize};
use serde_json::Value;
use sp_core::{ErrorCode, SpError, SpResult};

/// Idioma de OCR admitido. Se serializa con el código de Tesseract ([`Lang::code`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    Dan,
    Deu,
    Eng,
    Spa,
    Fra,
    Ita,
    Jpn,
    Kor,
    Nld,
    Pol,
    Por,
    Rus,
    Swe,
    Tur,
    Nor,
    ChiSim,
    ChiTra,
}

/// Idiomas cuyo modelo viaja en el paquete.
pub const BUNDLED: [Lang; 2] = [Lang::Spa, Lang::Eng];
/// Idiomas si la tarea no dice otra cosa.
pub const DEFAULT_LANGS: [Lang; 2] = [Lang::Spa, Lang::Eng];
/// Máximo de idiomas a la vez: más ralentizan y empeoran el resultado.
pub const MAX_LANGS: usize = 3;

impl Lang {
    pub const ALL: [Self; 17] = [
        Self::Dan,
        Self::Deu,
        Self::Eng,
        Self::Spa,
        Self::Fra,
        Self::Ita,
        Self::Jpn,
        Self::Kor,
        Self::Nld,
        Self::Pol,
        Self::Por,
        Self::Rus,
        Self::Swe,
        Self::Tur,
        Self::Nor,
        Self::ChiSim,
        Self::ChiTra,
    ];

    /// Código de Tesseract: nombre del `.traineddata`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Dan => "dan",
            Self::Deu => "deu",
            Self::Eng => "eng",
            Self::Spa => "spa",
            Self::Fra => "fra",
            Self::Ita => "ita",
            Self::Jpn => "jpn",
            Self::Kor => "kor",
            Self::Nld => "nld",
            Self::Pol => "pol",
            Self::Por => "por",
            Self::Rus => "rus",
            Self::Swe => "swe",
            Self::Tur => "tur",
            Self::Nor => "nor",
            Self::ChiSim => "chi_sim",
            Self::ChiTra => "chi_tra",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.code() == code)
    }

    /// Nombre para la interfaz.
    #[must_use]
    pub const fn name_es(self) -> &'static str {
        match self {
            Self::Dan => "Danés",
            Self::Deu => "Alemán",
            Self::Eng => "Inglés",
            Self::Spa => "Español",
            Self::Fra => "Francés",
            Self::Ita => "Italiano",
            Self::Jpn => "Japonés",
            Self::Kor => "Coreano",
            Self::Nld => "Neerlandés",
            Self::Pol => "Polaco",
            Self::Por => "Portugués",
            Self::Rus => "Ruso",
            Self::Swe => "Sueco",
            Self::Tur => "Turco",
            Self::Nor => "Noruego",
            Self::ChiSim => "Chino simplificado",
            Self::ChiTra => "Chino tradicional",
        }
    }
}

/// Idiomas pedidos en las opciones de una tarea: una lista de códigos. Ausente:
/// [`DEFAULT_LANGS`]. Los repetidos se descartan conservando el orden.
///
/// # Errors
/// `Unsupported` si no es una lista, está vacía, tiene un código desconocido o más de
/// [`MAX_LANGS`] idiomas distintos. El detalle es una frase para el usuario.
pub fn parse_langs(value: Option<&Value>) -> SpResult<Vec<Lang>> {
    let Some(value) = value else {
        return Ok(DEFAULT_LANGS.to_vec());
    };
    // El detalle no repite lo recibido: llega de fuera y acaba en el registro.
    let bad = |why: &str| SpError::with_user_detail(ErrorCode::Unsupported, why);
    let codes = value
        .as_array()
        .ok_or_else(|| bad("Los idiomas de OCR deben ser una lista."))?;
    let mut langs = Vec::new();
    for code in codes {
        let lang = code
            .as_str()
            .and_then(Lang::from_code)
            .ok_or_else(|| bad("Idioma de OCR desconocido."))?;
        if !langs.contains(&lang) {
            langs.push(lang);
        }
    }
    check_count(&langs)?;
    Ok(langs)
}

/// Entre 1 y [`MAX_LANGS`] idiomas.
pub(crate) fn check_count(langs: &[Lang]) -> SpResult<()> {
    if langs.is_empty() || langs.len() > MAX_LANGS {
        return Err(SpError::with_user_detail(
            ErrorCode::Unsupported,
            format!("Elige entre 1 y {MAX_LANGS} idiomas de OCR."),
        ));
    }
    Ok(())
}
