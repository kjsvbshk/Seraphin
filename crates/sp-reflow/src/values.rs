//! Tipos de valor de celda: decide si un texto del PDF es número, texto o vacío.
//!
//! Reglas explícitas, sin heurísticas del locale del sistema:
//! - Se admite signo (`+`, `-`, `−`), un prefijo de moneda (`S/`, `$`, `€`, `£`, `US$`) y un
//!   sufijo `%` (no ambos).
//! - Separadores admitidos: `.`, `,` y NBSP / NBSP estrecho.
//! - Un `+` inicial con cualquier espacio interno es un teléfono: texto (`+51 987 654 321`).
//! - Solo NBSP (U+00A0) y NBSP estrecho (U+202F) agrupan miles; un espacio ASCII interno o
//!   cualquier otro blanco lo deja en texto (teléfonos: `987 654 321`).
//! - Si `.` y `,` aparecen juntos, el último es el decimal
//!   (y aparece una sola vez) y el otro agrupa miles. Si solo aparece una clase, repetida
//!   agrupa miles (`1.247.500`); una sola vez es decimal, también con 3 dígitos tras ella
//!   (`1.247` → 1,247; ruling P9).
//! - La agrupación de miles exige bloques de 3 dígitos (el primero de 1 a 3).
//! - Un entero con ceros a la izquierda (`007`) es un código: queda como texto.
//! - Negativos entre paréntesis (`(3,5)`) no se interpretan: quedan como texto.
//! - Más de 15 dígitos significativos, o un resultado no finito: texto.
//! - Un año suelto (`2021`) es un número con formato `0`: es lo esperado, no un código.
//! - Una forma de IPv4 (`192.168.100.100`, 4 grupos de 1–3 dígitos con puntos): texto, salvo
//!   que algún grupo tras el primero sea `000` (`1.000.000.000`, `1.247.500.000`: miles).
//! - La moneda detrás de la cifra (`100 €`) tampoco: texto.

/// Valor tipado de una celda.
#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    /// Número con su formato de Excel (`0`, `0.0`, `#,##0.0`, `0.0%`, moneda…).
    Number { value: f64, format: String },
    /// Texto literal (recortado).
    Text(String),
    /// Celda sin contenido.
    Empty,
}

const CURRENCIES: [&str; 5] = ["US$", "S/", "$", "€", "£"];

/// Interpreta el texto de una celda.
#[must_use]
pub fn parse_cell_value(text: &str) -> CellValue {
    let t = text.trim();
    if t.is_empty() {
        return CellValue::Empty;
    }
    match parse_number(t) {
        Some((value, format)) => CellValue::Number { value, format },
        None => CellValue::Text(t.to_string()),
    }
}

/// Devuelve (es negativo, había signo, resto).
fn split_sign(s: &str) -> (bool, bool, &str) {
    let mut chars = s.chars();
    match chars.next() {
        Some(c @ ('-' | '\u{2212}')) => (true, true, &s[c.len_utf8()..]),
        Some('+') => (false, true, &s[1..]),
        _ => (false, false, s),
    }
}

fn parse_number(t: &str) -> Option<(f64, String)> {
    let (mut neg, signed, mut rest) = split_sign(t);

    let mut currency = None;
    for sym in CURRENCIES {
        if let Some(after) = rest.strip_prefix(sym) {
            let trimmed = after.trim_start();
            currency = Some((sym, trimmed.len() != after.len()));
            rest = trimmed;
            break;
        }
    }
    if currency.is_some() && !signed {
        let (n, _, r) = split_sign(rest);
        neg = n;
        rest = r;
    }

    let mut percent = false;
    if let Some(body) = rest.strip_suffix('%') {
        if currency.is_some() {
            return None;
        }
        percent = true;
        rest = body.trim_end();
    }

    if t.starts_with('+') && rest.chars().any(is_group_space) {
        return None;
    }
    let core = parse_core(rest)?;
    let mut literal = core.int_digits.clone();
    if !core.frac.is_empty() {
        literal.push('.');
        literal.push_str(&core.frac);
    }
    if percent {
        // Desplazar el exponente evita el error de redondeo de dividir entre 100.
        literal.push_str("e-2");
    }
    let magnitude: f64 = literal.parse().ok()?;
    if !magnitude.is_finite() {
        return None;
    }
    let value = if neg { -magnitude } else { magnitude };

    let mut format = String::new();
    if let Some((sym, spaced)) = currency {
        format.push('"');
        format.push_str(sym);
        format.push('"');
        if spaced {
            format.push(' ');
        }
    }
    format.push_str(if core.grouped || currency.is_some() {
        "#,##0"
    } else {
        "0"
    });
    if !core.frac.is_empty() {
        format.push('.');
        format.push_str(&"0".repeat(core.frac.len()));
    }
    if percent {
        format.push('%');
    }
    Some((value, format))
}

struct Core {
    int_digits: String,
    frac: String,
    grouped: bool,
}

fn parse_core(s: &str) -> Option<Core> {
    if !s.starts_with(|c: char| c.is_ascii_digit()) || !s.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == ',' || is_group_space(c))
    {
        return None;
    }
    let parts: Vec<&str> = s.split(|c: char| !c.is_ascii_digit()).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let seps: Vec<char> = s.chars().filter(|c| !c.is_ascii_digit()).collect();
    let dots = seps.iter().filter(|&&c| c == '.').count();
    if is_ipv4_shape(&parts, &seps) {
        return None;
    }
    let commas = seps.iter().filter(|&&c| c == ',').count();

    // El decimal, si existe, es el último separador y de clase `.` o `,`.
    let decimal = if dots > 0 && commas > 0 {
        let last = *seps.last()?;
        let count = match last {
            '.' => dots,
            ',' => commas,
            _ => return None,
        };
        if count != 1 {
            return None;
        }
        Some(last)
    } else if dots == 1 {
        Some('.')
    } else if commas == 1 {
        Some(',')
    } else {
        None
    };
    if let Some(d) = decimal
        && *seps.last()? != d
    {
        return None;
    }

    let thousands = if decimal.is_some() {
        &seps[..seps.len() - 1]
    } else {
        &seps[..]
    };
    let class = |c: char| if is_group_space(c) { ' ' } else { c };
    if let Some(&first) = thousands.first()
        && thousands.iter().any(|&c| class(c) != class(first))
    {
        return None;
    }

    let int_parts = if decimal.is_some() {
        &parts[..parts.len() - 1]
    } else {
        &parts[..]
    };
    if int_parts.len() > 1
        && (int_parts[0].len() > 3 || int_parts[1..].iter().any(|p| p.len() != 3))
    {
        return None;
    }
    let int_digits: String = int_parts.concat();
    let frac_len = if decimal.is_some() {
        parts.last()?.len()
    } else {
        0
    };
    if int_digits.trim_start_matches('0').len() + frac_len > 15 {
        return None;
    }
    if int_digits.len() > 1 && int_digits.starts_with('0') {
        return None;
    }
    let frac = if decimal.is_some() {
        (*parts.last()?).to_string()
    } else {
        String::new()
    };
    Some(Core {
        int_digits,
        frac,
        grouped: int_parts.len() > 1,
    })
}

/// Solo el NBSP y el NBSP estrecho agrupan miles; un espacio ASCII u otro blanco no.
fn is_group_space(c: char) -> bool {
    matches!(c, '\u{a0}' | '\u{202f}')
}

/// Forma de IPv4 (`192.168.100.100`): 4 grupos de 1–3 dígitos unidos por puntos.
/// Si algún grupo tras el primero es `000` se trata como miles (`1.000.000.000`).
fn is_ipv4_shape(parts: &[&str], seps: &[char]) -> bool {
    parts.len() == 4
        && seps.iter().all(|&c| c == '.')
        && parts.iter().all(|p| p.len() <= 3)
        && !parts[1..].contains(&"000")
}
