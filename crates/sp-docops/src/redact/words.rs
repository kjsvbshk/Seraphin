//! Las palabras tachadas y cómo buscarlas: sin distinguir mayúsculas ni acentos.
//!
//! Se compara de más antes que de menos: también se mira el texto sin espacios, así que una palabra
//! con las letras separadas se encuentra.

use std::collections::BTreeSet;

/// Letras a partir de las cuales algo se busca.
const MIN_WORD: usize = 4;

/// En minúsculas y sin acentos ni otras marcas.
pub(super) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            // Marcas sueltas, guiones blandos y los controles de corte de PDFium.
            '\u{300}'..='\u{36f}' | '\u{ad}' | '\u{2}' => {}
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ď' | 'đ' => out.push('d'),
            'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'ğ' => out.push('g'),
            'í' | 'ì' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => out.push('i'),
            'ł' => out.push('l'),
            'ñ' | 'ń' | 'ň' => out.push('n'),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ő' => out.push('o'),
            'ř' => out.push('r'),
            'ś' | 'ş' | 'š' => out.push('s'),
            'ţ' | 'ť' => out.push('t'),
            'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            '\u{fb00}' => out.push_str("ff"),
            '\u{fb01}' => out.push_str("fi"),
            '\u{fb02}' => out.push_str("fl"),
            '\u{fb03}' => out.push_str("ffi"),
            '\u{fb04}' => out.push_str("ffl"),
            c if c.is_whitespace() || c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Las palabras de lo tachado.
#[derive(Default)]
pub(super) struct Words {
    words: BTreeSet<String>,
    /// Había alguna de menos de cuatro caracteres, que no se busca.
    pub short: bool,
}

impl Words {
    /// De los trozos de texto que había bajo las zonas: cada palabra entera (con lo que lleve por
    /// dentro, como un correo), cada parte suya de letras y cifras, y el trozo completo, con y sin
    /// espacios (un teléfono o un nombre de palabras cortas solo se reconocen enteros).
    pub fn new<'a>(runs: impl IntoIterator<Item = &'a str>) -> Self {
        let mut found = Self::default();
        for run in runs {
            let folded = fold(run);
            let whole: Vec<&str> = folded.split_whitespace().collect();
            let whole = whole.join(" ");
            let whole = whole.trim_matches(|c: char| !c.is_alphanumeric());
            let squeezed: String = whole.split(' ').collect();
            if squeezed.chars().count() >= MIN_WORD {
                found.words.insert(whole.to_owned());
                found.words.insert(squeezed);
            }
            for token in folded.split_whitespace() {
                let token = token.trim_matches(|c: char| !c.is_alphanumeric());
                if token.is_empty() {
                    continue;
                }
                let parts = token.split(|c: char| !c.is_alphanumeric());
                for part in parts.filter(|p| !p.is_empty()) {
                    if part.chars().count() >= MIN_WORD {
                        found.words.insert(part.to_owned());
                    } else {
                        found.short = true;
                    }
                }
                if token.chars().count() >= MIN_WORD {
                    found.words.insert(token.to_owned());
                }
            }
        }
        found
    }

    /// `true` si `text` lleva alguna.
    pub fn in_text(&self, text: &str) -> bool {
        if self.words.is_empty() {
            return false;
        }
        let folded = fold(text);
        let squeezed: String = folded.split_whitespace().collect();
        self.words
            .iter()
            .any(|w| folded.contains(w.as_str()) || squeezed.contains(w.as_str()))
    }

    /// `true` si los bytes de una cadena, un nombre o un flujo llevan alguna: en PDFDocEncoding
    /// o WinAnsi, UTF-8 o UTF-16, y tras deshacer los `%XX` de una dirección.
    pub fn in_bytes(&self, bytes: &[u8]) -> bool {
        if self.words.is_empty() {
            return false;
        }
        let decoded = percent_decoded(bytes);
        let forms = std::iter::once(bytes).chain(decoded.as_deref());
        forms.into_iter().any(|bytes| {
            // Como Latin-1 sin ceros (que así lee también el UTF-16 de letras latinas).
            let latin: String = bytes
                .iter()
                .filter(|&&b| b != 0)
                .map(|&b| char::from(b))
                .collect();
            self.in_text(&latin)
                || !bytes.is_ascii()
                    && (self.in_text(&String::from_utf8_lossy(bytes))
                        || self.in_text(&utf16(bytes)))
        })
    }
}

fn utf16(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_be_bytes(pair));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(' '))
        .collect()
}

/// `None` si no hay ningún `%XX`.
fn percent_decoded(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.contains(&b'%') {
        return None;
    }
    let digit = |i: usize| bytes.get(i).and_then(|&b| char::from(b).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut changed = false;
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| u8::try_from(digit(i + 1)? * 16 + digit(i + 2)?).ok())
            .flatten();
        if let Some(code) = code {
            out.push(code);
            changed = true;
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_folds_and_says_when_something_is_too_short() {
        let words = Words::new(["Nombre: Juan Pérez-Gil,", "ana@ex.com"]);

        assert!(words.short);
        for text in ["PEREZ", "pérez-gil", "J u a n", "ANA@EX.COM"] {
            assert!(words.in_text(text), "{text}");
        }
        assert!(!words.in_text("gil, ana y ex com"));
        assert!(!Words::new(["Juan Pérez"]).short);
    }

    #[test]
    fn short_pieces_are_searched_as_a_whole() {
        let words = Words::new(["600 123 456", "PIN 482"]);

        assert!(words.short);
        assert!(words.in_text("Tel. 600123456") && words.in_text("pin  482"));
        assert!(!words.in_text("600 y 482"));
        // Menos de cuatro letras entre todo: no se busca.
        assert!(!Words::new(["a b c"]).in_text("abc a b c"));
    }

    #[test]
    fn reads_bytes_in_every_form() {
        let words = Words::new(["Pérezgil"]);
        let wide: Vec<u8> = "PEREZGIL"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        for bytes in [
            &b"xx perezgil"[..],
            b"P\xe9rezgil",
            "PÉREZGIL".as_bytes(),
            &wide,
            b"mailto:a.%50erezgil@x",
            b"/P%C3%A9rezgil",
        ] {
            assert!(words.in_bytes(bytes), "{bytes:?}");
        }
        assert!(!words.in_bytes(b"perez gi"));
    }
}
