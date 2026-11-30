//! Texto en Helvetica sin incrustar (una de las 14 fuentes que todo visor trae) con la
//! codificación `WinAnsi`: qué se puede escribir y cuánto ocupa.

use std::fmt::Write as _;

use lopdf::{Dictionary, Object, dictionary};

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
