//! Texto en Helvetica sin incrustar (una de las 14 fuentes que todo visor trae) con la
//! codificación `WinAnsi`: qué se puede escribir y cuánto ocupa.

use std::fmt::Write as _;

use lopdf::{Dictionary, Object, dictionary};
use serde::Deserialize;

/// Los caracteres de 0x80 a 0x9F; `\0` = código sin carácter.
const HIGH: [char; 32] = [
    '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', //
    '\0', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
];

/// Anchos de Helvetica (AFM), en milésimas del tamaño, de los códigos 0x20 a 0xFF.
#[rustfmt::skip]
const WIDTHS: [u16; 224] = [
    // 0x20
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    // 0x30
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    // 0x40
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    // 0x50
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    // 0x60
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    // 0x70
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0,
    // 0x80
    556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    // 0x90
    0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667,
    // 0xA0
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333,
    // 0xB0
    400, 584, 333, 333, 333, 556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611,
    // 0xC0
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    // 0xD0
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    // 0xE0
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278,
    // 0xF0
    556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];

// Anchos de las demás caras, con los mismos códigos sin carácter que la de arriba. Salen de las
// fuentes Liberation, que miden como Helvetica y Times.
#[rustfmt::skip]
const SANS_BOLD: [u16; 224] = [
    // 0x20
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278,
    // 0x30
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611,
    // 0x40
    975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778,
    // 0x50
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556,
    // 0x60
    333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611,
    // 0x70
    611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, 0,
    // 0x80
    556, 0, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    // 0x90
    0, 278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 0, 500, 667,
    // 0xA0
    278, 333, 556, 556, 556, 556, 280, 556, 333, 737, 370, 556, 584, 333, 737, 552,
    // 0xB0
    400, 549, 333, 333, 333, 576, 556, 333, 333, 333, 365, 556, 834, 834, 834, 611,
    // 0xC0
    722, 722, 722, 722, 722, 722, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    // 0xD0
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    // 0xE0
    556, 556, 556, 556, 556, 556, 889, 556, 556, 556, 556, 556, 278, 278, 278, 278,
    // 0xF0
    611, 611, 611, 611, 611, 611, 611, 549, 611, 611, 611, 611, 611, 556, 611, 556,
];

#[rustfmt::skip]
const SERIF: [u16; 224] = [
    // 0x20
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278,
    // 0x30
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444,
    // 0x40
    921, 722, 667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722,
    // 0x50
    556, 722, 667, 556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500,
    // 0x60
    333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500,
    // 0x70
    500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541, 0,
    // 0x80
    500, 0, 333, 500, 444, 1000, 500, 500, 333, 1000, 556, 333, 889, 0, 611, 0,
    // 0x90
    0, 333, 333, 444, 444, 350, 500, 1000, 333, 980, 389, 333, 722, 0, 444, 722,
    // 0xA0
    250, 333, 500, 500, 500, 500, 200, 500, 333, 760, 276, 500, 564, 333, 760, 500,
    // 0xB0
    400, 549, 300, 300, 333, 576, 453, 333, 333, 300, 310, 500, 750, 750, 750, 444,
    // 0xC0
    722, 722, 722, 722, 722, 722, 889, 667, 611, 611, 611, 611, 333, 333, 333, 333,
    // 0xD0
    722, 722, 722, 722, 722, 722, 722, 564, 722, 722, 722, 722, 722, 722, 556, 500,
    // 0xE0
    444, 444, 444, 444, 444, 444, 667, 444, 444, 444, 444, 444, 278, 278, 278, 278,
    // 0xF0
    500, 500, 500, 500, 500, 500, 500, 549, 500, 500, 500, 500, 500, 500, 500, 500,
];

#[rustfmt::skip]
const SERIF_BOLD: [u16; 224] = [
    // 0x20
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278,
    // 0x30
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500,
    // 0x40
    930, 722, 667, 722, 722, 667, 611, 778, 778, 389, 500, 778, 667, 944, 722, 778,
    // 0x50
    611, 778, 722, 556, 667, 722, 722, 1000, 722, 722, 667, 333, 278, 333, 581, 500,
    // 0x60
    333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556, 278, 833, 556, 500,
    // 0x70
    556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520, 0,
    // 0x80
    500, 0, 333, 500, 500, 1000, 500, 500, 333, 1000, 556, 333, 1000, 0, 667, 0,
    // 0x90
    0, 333, 333, 500, 500, 350, 500, 1000, 333, 1000, 389, 333, 722, 0, 444, 722,
    // 0xA0
    250, 333, 500, 500, 500, 500, 220, 500, 333, 747, 300, 500, 570, 333, 747, 500,
    // 0xB0
    400, 549, 300, 300, 333, 576, 540, 333, 333, 300, 330, 500, 750, 750, 750, 500,
    // 0xC0
    722, 722, 722, 722, 722, 722, 1000, 722, 667, 667, 667, 667, 389, 389, 389, 389,
    // 0xD0
    722, 722, 778, 778, 778, 778, 778, 570, 778, 722, 722, 722, 722, 722, 611, 556,
    // 0xE0
    500, 500, 500, 500, 500, 500, 722, 444, 444, 444, 444, 444, 278, 278, 278, 278,
    // 0xF0
    500, 556, 500, 500, 500, 500, 500, 549, 500, 556, 556, 556, 556, 500, 556, 500,
];

#[rustfmt::skip]
const SERIF_ITALIC: [u16; 224] = [
    // 0x20
    250, 333, 420, 500, 500, 833, 778, 214, 333, 333, 500, 675, 250, 333, 250, 278,
    // 0x30
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 675, 675, 675, 500,
    // 0x40
    920, 611, 611, 667, 722, 611, 611, 722, 722, 333, 444, 667, 556, 833, 667, 722,
    // 0x50
    611, 722, 611, 500, 556, 722, 611, 833, 611, 556, 556, 389, 278, 389, 422, 500,
    // 0x60
    333, 500, 500, 444, 500, 444, 278, 500, 500, 278, 278, 444, 278, 722, 500, 500,
    // 0x70
    500, 500, 389, 389, 278, 500, 444, 667, 444, 444, 389, 400, 275, 400, 541, 0,
    // 0x80
    500, 0, 333, 500, 556, 889, 500, 500, 333, 1000, 500, 333, 944, 0, 556, 0,
    // 0x90
    0, 333, 333, 556, 556, 350, 500, 889, 333, 980, 389, 333, 667, 0, 389, 556,
    // 0xA0
    250, 389, 500, 500, 500, 500, 275, 500, 333, 760, 276, 500, 675, 333, 760, 500,
    // 0xB0
    400, 549, 300, 300, 333, 576, 523, 250, 333, 300, 310, 500, 750, 750, 750, 500,
    // 0xC0
    611, 611, 611, 611, 611, 611, 889, 667, 611, 611, 611, 611, 333, 333, 333, 333,
    // 0xD0
    722, 667, 722, 722, 722, 722, 722, 675, 722, 722, 722, 722, 722, 556, 611, 500,
    // 0xE0
    500, 500, 500, 500, 500, 500, 667, 444, 444, 444, 444, 444, 278, 278, 278, 278,
    // 0xF0
    500, 500, 500, 500, 500, 500, 500, 549, 500, 500, 500, 500, 500, 444, 500, 444,
];

#[rustfmt::skip]
const SERIF_BOLD_ITALIC: [u16; 224] = [
    // 0x20
    250, 389, 555, 500, 500, 833, 778, 278, 333, 333, 500, 570, 250, 333, 250, 278,
    // 0x30
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500,
    // 0x40
    832, 667, 667, 667, 722, 667, 667, 722, 778, 389, 500, 667, 611, 889, 722, 722,
    // 0x50
    611, 722, 667, 556, 611, 722, 667, 889, 667, 611, 611, 333, 278, 333, 570, 500,
    // 0x60
    333, 500, 500, 444, 500, 444, 333, 500, 556, 278, 278, 500, 278, 778, 556, 500,
    // 0x70
    500, 500, 389, 389, 278, 556, 444, 667, 500, 444, 389, 348, 220, 348, 570, 0,
    // 0x80
    500, 0, 333, 500, 500, 1000, 500, 500, 333, 1000, 556, 333, 944, 0, 611, 0,
    // 0x90
    0, 333, 333, 500, 500, 350, 500, 1000, 333, 1000, 389, 333, 722, 0, 389, 611,
    // 0xA0
    250, 389, 500, 500, 500, 500, 220, 500, 333, 747, 266, 500, 606, 333, 747, 500,
    // 0xB0
    400, 549, 300, 300, 333, 576, 500, 250, 333, 300, 300, 500, 750, 750, 750, 500,
    // 0xC0
    667, 667, 667, 667, 667, 667, 944, 667, 667, 667, 667, 667, 389, 389, 389, 389,
    // 0xD0
    722, 722, 722, 722, 722, 722, 722, 570, 722, 722, 722, 722, 722, 611, 611, 500,
    // 0xE0
    500, 500, 500, 500, 500, 500, 722, 444, 444, 444, 444, 444, 278, 278, 278, 278,
    // 0xF0
    500, 556, 500, 500, 500, 500, 500, 549, 500, 556, 556, 556, 556, 444, 500, 444,
];

/// Ancho de cualquier carácter de Courier, en milésimas del tamaño.
const MONO_WIDTH: u16 = 600;

/// Familia de letra de un texto: las de las 14 fuentes que todo visor trae.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// Helvetica.
    #[default]
    Sans,
    /// Times.
    Serif,
    /// Courier.
    Mono,
}

/// Una fuente concreta: familia y si es negrita o cursiva.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct Face {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

impl Face {
    /// Número de la cara, de 0 a 11; 0 es Helvetica normal. Nombra su recurso (`/F0`).
    pub(crate) fn index(self) -> u8 {
        let family = match self.family {
            Family::Sans => 0,
            Family::Serif => 4,
            Family::Mono => 8,
        };
        family + u8::from(self.bold) + 2 * u8::from(self.italic)
    }

    fn base_font(self) -> &'static str {
        match (self.family, self.bold, self.italic) {
            (Family::Sans, false, false) => "Helvetica",
            (Family::Sans, true, false) => "Helvetica-Bold",
            (Family::Sans, false, true) => "Helvetica-Oblique",
            (Family::Sans, true, true) => "Helvetica-BoldOblique",
            (Family::Serif, false, false) => "Times-Roman",
            (Family::Serif, true, false) => "Times-Bold",
            (Family::Serif, false, true) => "Times-Italic",
            (Family::Serif, true, true) => "Times-BoldItalic",
            (Family::Mono, false, false) => "Courier",
            (Family::Mono, true, false) => "Courier-Bold",
            (Family::Mono, false, true) => "Courier-Oblique",
            (Family::Mono, true, true) => "Courier-BoldOblique",
        }
    }

    /// Ancho en milésimas del código `0x20 + offset`; 0 si no tiene carácter.
    fn thousandths(self, offset: usize) -> u16 {
        let table = match (self.family, self.bold, self.italic) {
            // La inclinada de Helvetica mide como la derecha.
            (Family::Sans, false, _) => &WIDTHS,
            (Family::Sans, true, _) => &SANS_BOLD,
            (Family::Serif, false, false) => &SERIF,
            (Family::Serif, true, false) => &SERIF_BOLD,
            (Family::Serif, false, true) => &SERIF_ITALIC,
            (Family::Serif, true, true) => &SERIF_BOLD_ITALIC,
            (Family::Mono, _, _) => {
                return if WIDTHS.get(offset).is_some_and(|&w| w > 0) {
                    MONO_WIDTH
                } else {
                    0
                };
            }
        };
        table.get(offset).copied().unwrap_or(0)
    }
}

fn code(c: char) -> Option<u8> {
    match c {
        ' '..='~' | '\u{A0}'..='\u{FF}' => u8::try_from(c).ok(),
        '\0' => None,
        _ => HIGH
            .iter()
            .position(|&high| high == c)
            .and_then(|i| u8::try_from(0x80 + i).ok()),
    }
}

/// Caracteres distintos que fallan que se apuntan, como mucho: más no caben en un aviso y
/// buscar repetidos sin tope es cuadrático.
const MAX_MISSING: usize = 101;

/// Los bytes de `text`; si algo no se puede escribir, los caracteres que fallan (sin repetir y no
/// más de [`MAX_MISSING`]).
pub(crate) fn encode(text: &str) -> Result<Vec<u8>, Vec<char>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut missing = Vec::new();
    for c in text.chars() {
        match code(c) {
            Some(byte) => bytes.push(byte),
            None if missing.len() < MAX_MISSING && !missing.contains(&c) => missing.push(c),
            None => {}
        }
    }
    if missing.is_empty() {
        Ok(bytes)
    } else {
        Err(missing)
    }
}

/// Los caracteres que no se pueden escribir, para decírselo al usuario.
pub(crate) fn describe(bad: &[char]) -> String {
    let shown: Vec<String> = bad
        .iter()
        .map(|c| {
            if c.is_control() {
                "(salto o carácter de control)".to_owned()
            } else {
                c.to_string()
            }
        })
        .collect();
    shown.join(" ")
}

/// Lo que ocupa a `size` puntos un texto ya codificado.
pub(crate) fn width(encoded: &[u8], size: f32) -> f32 {
    let thousandths: u32 = encoded
        .iter()
        .filter_map(|&byte| WIDTHS.get(usize::from(byte.checked_sub(0x20)?)))
        .map(|&w| u32::from(w))
        .sum();
    thousandths as f32 * size / 1000.0
}

/// Lo que ocupa a `size` puntos un texto ya codificado, escrito con `face`.
pub(crate) fn width_in(face: Face, encoded: &[u8], size: f32) -> f32 {
    let thousandths: u32 = encoded
        .iter()
        .filter_map(|&byte| byte.checked_sub(0x20))
        .map(|offset| u32::from(face.thousandths(usize::from(offset))))
        .sum();
    thousandths as f32 * size / 1000.0
}

/// El diccionario de la fuente de `face`, con sus anchos declarados como [`font`].
pub(crate) fn font_of(face: Face) -> Dictionary {
    if face == Face::default() {
        return font();
    }
    let widths: Vec<Object> = (0..WIDTHS.len())
        .map(|offset| i64::from(face.thousandths(offset)).into())
        .collect();
    let serif = face.family == Family::Serif;
    // Bits de `Flags`: 1 ancho fijo, 2 con remates, 32 no simbólica, 64 cursiva.
    let flags = 32
        + i64::from(face.family == Family::Mono)
        + 2 * i64::from(serif)
        + 64 * i64::from(face.italic);
    let name = face.base_font();
    dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => name,
        "Encoding" => "WinAnsiEncoding",
        "FirstChar" => 32,
        "LastChar" => 255,
        "Widths" => widths,
        "FontDescriptor" => dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => name,
            "Flags" => flags,
            "FontBBox" => vec![(-200).into(), (-250).into(), 1100.into(), 950.into()],
            "ItalicAngle" => if face.italic { -12 } else { 0 },
            "Ascent" => if serif { 683 } else { 718 },
            "Descent" => if serif { -217 } else { -207 },
            "CapHeight" => if serif { 662 } else { 718 },
            "StemV" => if face.bold { 140 } else { 88 },
        },
    }
}

/// El texto codificado como cadena hexadecimal de un flujo de contenido (`<41>`).
pub(crate) fn hex_string(encoded: &[u8]) -> String {
    let mut out = String::with_capacity(encoded.len() * 2 + 2);
    out.push('<');
    for byte in encoded {
        // Escribir en un `String` no falla.
        let _ = write!(out, "{byte:02X}");
    }
    out.push('>');
    out
}

/// El diccionario de la fuente. Declara los anchos: así todos los visores colocan el texto como se
/// ha calculado (PDFium, por su cuenta, da otros a `¯ ± µ · ÷`).
pub(crate) fn font() -> Dictionary {
    let widths: Vec<Object> = WIDTHS.iter().map(|&w| i64::from(w).into()).collect();
    dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
        "FirstChar" => 32,
        "LastChar" => 255,
        "Widths" => widths,
        // Con anchos propios, la fuente tiene que describirse.
        "FontDescriptor" => dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => "Helvetica",
            // No simbólica.
            "Flags" => 32,
            "FontBBox" => vec![(-166).into(), (-225).into(), 1000.into(), 931.into()],
            "ItalicAngle" => 0,
            "Ascent" => 718,
            "Descent" => -207,
            "CapHeight" => 718,
            "StemV" => 88,
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lopdf::{Document, Stream};
    use pdfium_render::prelude::Pdfium;

    use super::*;

    #[test]
    fn encodes_accents_and_names_what_it_cannot() {
        assert_eq!(encode("Año €…").unwrap(), b"A\xF1o \x80\x85");
        assert_eq!(encode("a漢b字漢\n").unwrap_err(), ['漢', '字', '\n']);
        assert_eq!(encode("\u{81}\0").unwrap_err(), ['\u{81}', '\0']);
        assert_eq!(hex_string(b"A\xF1"), "<41F1>");
        let many: String = (0x4E00..0x4F00).filter_map(char::from_u32).collect();
        assert_eq!(encode(&many).unwrap_err().len(), MAX_MISSING);
        assert!((width(b"10 de", 10.0) - 25.02).abs() < 0.001);
    }

    /// Lo que dibuja PDFium: entre dos «H» con un carácter en medio tiene que haber lo que dice la
    /// tabla.
    #[test]
    fn widths_match_pdfium() {
        let _service = sp_pdf::test_service();
        let codes: Vec<u8> = (0x20..=0xFF)
            .filter(|&b| WIDTHS[usize::from(b) - 0x20] > 0)
            .collect();
        assert_eq!(codes.len(), 218);

        let mut d = Document::with_version("1.7");
        let tree = d.new_object_id();
        let font = d.add_object(font());
        let resources = dictionary! { "Font" => dictionary! { "F0" => font } };
        let kids: Vec<Object> = codes
            .iter()
            .map(|&byte| {
                let text = hex_string(&[b'H', byte, b'H']);
                let content = format!("BT /F0 100 Tf 10 100 Td {text} Tj ET").into_bytes();
                let content = d.add_object(Stream::new(Dictionary::new(), content));
                let page = dictionary! {
                    "Type" => "Page", "Parent" => tree, "Contents" => content,
                    "MediaBox" => vec![0.into(), 0.into(), 600.into(), 300.into()],
                    "Resources" => resources.clone(),
                };
                d.add_object(page).into()
            })
            .collect();
        let count = i64::try_from(codes.len()).unwrap();
        d.objects.insert(
            tree,
            dictionary! { "Type" => "Pages", "Count" => count, "Kids" => kids }.into(),
        );
        let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        d.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        d.save_to(&mut bytes).unwrap();

        let library = Pdfium::default();
        let doc = library.load_pdf_from_byte_slice(&bytes, None).unwrap();
        let mut wrong = Vec::new();
        for (page, &byte) in doc.pages().iter().zip(&codes) {
            let text = page.text().unwrap();
            let marks: Vec<f32> = text
                .chars()
                .iter()
                .filter(|c| c.unicode_char() == Some('H'))
                .map(|c| c.origin_x().unwrap().value)
                .collect();
            let expected = width(&[b'H', byte], 100.0);
            let found = marks.last().unwrap() - marks[0];
            if (found - expected).abs() > 0.2 {
                wrong.push((byte, found - width(b"H", 100.0), width(&[byte], 100.0)));
            }
        }
        assert!(wrong.is_empty(), "código, PDFium, tabla: {wrong:?}");
    }
}
