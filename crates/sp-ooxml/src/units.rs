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
