//! Conversión de unidades y nombres de fuente.

/// Puntos por unidad de ancho de columna de Excel (un carácter de la fuente por defecto).
const PT_PER_CHAR: f32 = 5.25;

/// Familia que se usa si el PDF no da nombre de fuente.
const DEFAULT_FAMILY: &str = "Calibri";

/// Sufijos PostScript que no forman parte del nombre de familia (en este orden).
const PS_SUFFIXES: [&str; 3] = ["PSMT", "MT", "PS"];

/// Longitud máxima de un nombre de fuente en Excel.
const MAX_FAMILY_CHARS: usize = 31;

/// Ancho de columna de Excel (en caracteres) para `pt` puntos: `pt / 5,25`.
#[must_use]
pub fn pt_to_char_width(pt: f32) -> f64 {
    f64::from(pt.max(0.0) / PT_PER_CHAR)
}

/// Familia de fuente para Office a partir del nombre PostScript del PDF (ya sin el prefijo de
/// subconjunto): se quita el estilo (`-Bold`, `,Italic`), los sufijos `PSMT`/`MT`/`PS` y se
/// separan las palabras en mayúscula (`TimesNewRomanPSMT` → `Times New Roman`,
/// `Carlito-Bold` → `Carlito`). Se descartan los caracteres de control y el resultado se limita a
/// 31 caracteres (tope de Excel). Sin nada útil: `Calibri`.
#[must_use]
pub fn font_family(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    let family = family_of(&clean);
    let capped: String = family.chars().take(MAX_FAMILY_CHARS).collect();
    let capped = capped.trim();
    if capped.is_empty() {
        DEFAULT_FAMILY.to_string()
    } else {
        capped.to_string()
    }
}

/// Fuente de Office para un nombre de fuente del PDF: familia, estilo y si es una sustitución.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontChoice {
    pub family: String,
    /// Negrita o cursiva que dice el **nombre** (se suman a las del glifo).
    pub bold: bool,
    pub italic: bool,
    /// La familia es una equivalente instalada, no la del PDF (fuentes de TeX, URW…).
    pub substituted: bool,
}

/// Familias de fuentes que no vienen con Windows ni con Office → equivalente instalada de métricas
/// parecidas (prefijo del nombre PostScript en minúsculas y sin espacios). El orden importa: los
/// prefijos más largos o más específicos van antes.
const EQUIVALENTS: [(&str, &str); 26] = [
    // Computer Modern / Latin Modern / CM Unicode / EC (Type 1 de TeX).
    ("cmtt", "Consolas"),
    ("cmutypewriter", "Consolas"),
    ("lmmono", "Consolas"),
    ("sftt", "Consolas"),
    ("cmss", "Calibri"),
    ("cmusans", "Calibri"),
    ("lmsans", "Calibri"),
    ("sfss", "Calibri"),
    ("cmuserif", "Cambria"),
    ("lmroman", "Cambria"),
    ("cmbx", "Cambria"),
    ("cmti", "Cambria"),
    ("cmsl", "Cambria"),
    ("cmb", "Cambria"),
    ("cmr", "Cambria"),
    ("sfrm", "Cambria"),
    ("sfbx", "Cambria"),
    ("sfti", "Cambria"),
    ("sfsl", "Cambria"),
    // URW / TeX Gyre (clones libres de las PostScript estándar).
    ("nimbusrom", "Times New Roman"),
    ("texgyretermes", "Times New Roman"),
    ("nimbussan", "Arial"),
    ("texgyreheros", "Arial"),
    ("nimbusmon", "Courier New"),
    ("texgyrecursor", "Courier New"),
    ("texgyrepagella", "Palatino Linotype"),
];

/// Estilo que dice un nombre de fuente de Computer Modern (`CMBX12` → negrita, `CMTI10` →
/// cursiva, `CMBXTI10` → ambas), o `None` si no es de esa familia.
fn cm_style(lower: &str) -> Option<(bool, bool)> {
    let rest = lower
        .strip_prefix("cm")
        .or_else(|| lower.strip_prefix("sf"))?;
    let letters: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
    let known = [
        "r", "bx", "b", "ti", "sl", "tt", "ss", "bxti", "bxsl", "ssbx", "ssi", "itt", "sltt",
        "ssdc",
    ];
    if !known.contains(&letters.as_str()) {
        return None;
    }
    let bold = matches!(letters.as_str(), "bx" | "b" | "bxti" | "bxsl" | "ssbx");
    let italic = matches!(
        letters.as_str(),
        "ti" | "sl" | "bxti" | "bxsl" | "ssi" | "itt" | "sltt"
    );
    Some((bold, italic))
}

/// Estilo que dice la parte de estilo de un nombre PostScript (`-BoldItalic`, `,Bold`, `-Medi`).
fn named_style(lower: &str) -> (bool, bool) {
    let style = lower.split_once(['-', ',']).map_or("", |(_, s)| s);
    let bold = ["bold", "black", "heavy", "semibold", "demi", "medi"]
        .iter()
        .any(|k| style.contains(k))
        && !style.contains("medium");
    let italic = ["italic", "ital", "oblique", "obli", "slant"]
        .iter()
        .any(|k| style.contains(k));
    (bold, italic)
}

/// Fuente de Office para el nombre de fuente del PDF (ya sin prefijo de subconjunto).
///
/// Las familias de [`EQUIVALENTS`] (TeX, URW) se cambian por una instalada parecida y el estilo
/// sale del nombre (Word no tiene `CMBX12` ni `LMRoman10-Bold`, y la sustitución que hace por su
/// cuenta es arbitraria: en LibreOffice, una fuente de rótulo). El resto conserva su familia
/// ([`font_family`]) y el estilo de su nombre.
#[must_use]
pub fn office_font(name: &str) -> FontChoice {
    let lower: String = name
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .flat_map(char::to_lowercase)
        .collect();
    let (bold, italic) = match cm_style(&lower) {
        Some(s) => s,
        None => named_style(&lower),
    };
    match EQUIVALENTS.iter().find(|(p, _)| lower.starts_with(p)) {
        Some((_, family)) => FontChoice {
            family: (*family).to_string(),
            bold,
            italic,
            substituted: true,
        },
        None => FontChoice {
            family: font_family(name),
            bold,
            italic,
            substituted: false,
        },
    }
}

fn family_of(name: &str) -> String {
    let base = name.split([',', '-']).next().unwrap_or_default().trim();
    let mut base = base;
    for suffix in PS_SUFFIXES {
        if let Some(stripped) = base.strip_suffix(suffix)
            && !stripped.is_empty()
        {
            base = stripped;
            break;
        }
    }
    if base.is_empty() {
        return DEFAULT_FAMILY.to_string();
    }
    let mut out = String::with_capacity(base.len() + 4);
    let mut prev: Option<char> = None;
    for ch in base.chars() {
        if ch.is_uppercase() && prev.is_some_and(char::is_lowercase) {
            out.push(' ');
        }
        out.push(ch);
        prev = Some(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{FontChoice, office_font};

    fn pick(name: &str) -> (String, bool, bool, bool) {
        let FontChoice {
            family,
            bold,
            italic,
            substituted,
        } = office_font(name);
        (family, bold, italic, substituted)
    }

    #[test]
    fn tex_fonts_map_to_installed_families_with_style_from_the_name() {
        assert_eq!(pick("CMBX12"), ("Cambria".into(), true, false, true));
        assert_eq!(pick("CMTI10"), ("Cambria".into(), false, true, true));
        assert_eq!(pick("CMR10"), ("Cambria".into(), false, false, true));
        assert_eq!(
            pick("LMRoman10-Bold"),
            ("Cambria".into(), true, false, true)
        );
        assert_eq!(
            pick("LMRoman10-Italic"),
            ("Cambria".into(), false, true, true)
        );
        assert_eq!(
            pick("LMRoman12-BoldItalic"),
            ("Cambria".into(), true, true, true)
        );
        assert_eq!(pick("CMTT10"), ("Consolas".into(), false, false, true));
        assert_eq!(
            pick("LMSans10-Regular"),
            ("Calibri".into(), false, false, true)
        );
        assert_eq!(
            pick("NimbusRomNo9L-Medi"),
            ("Times New Roman".into(), true, false, true)
        );
        assert_eq!(
            pick("TeXGyreHeros-Bold"),
            ("Arial".into(), true, false, true)
        );
    }

    #[test]
    fn office_fonts_are_kept_as_they_are() {
        assert_eq!(pick("Calibri-Bold"), ("Calibri".into(), true, false, false));
        assert_eq!(pick("ArialMT"), ("Arial".into(), false, false, false));
        assert_eq!(
            pick("TimesNewRomanPS-ItalicMT"),
            ("Times New Roman".into(), false, true, false)
        );
        assert_eq!(pick("Carlito"), ("Carlito".into(), false, false, false));
    }
}
