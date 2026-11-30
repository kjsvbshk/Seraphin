//! Las codificaciones de las fuentes simples (`StandardEncoding`, `WinAnsiEncoding`,
//! `MacRomanEncoding`, ISO 32000-1 anexo D) y los nombres de glifo que usan, con su carácter
//! (todos están en la Adobe Glyph List).

/// Nombre de glifo y carácter. Solo los nombres de las tres codificaciones: lo demás se lee de
/// `uniXXXX`.
const NAMES: &[(&str, char)] = &[
    ("space", ' '),
    ("exclam", '!'),
    ("quotedbl", '"'),
    ("numbersign", '#'),
    ("dollar", '$'),
    ("percent", '%'),
    ("ampersand", '&'),
    ("quotesingle", '\''),
    ("quoteright", '\u{2019}'),
    ("parenleft", '('),
    ("parenright", ')'),
    ("asterisk", '*'),
    ("plus", '+'),
    ("comma", ','),
    ("hyphen", '-'),
    ("period", '.'),
    ("slash", '/'),
    ("zero", '0'),
    ("one", '1'),
    ("two", '2'),
    ("three", '3'),
    ("four", '4'),
    ("five", '5'),
    ("six", '6'),
    ("seven", '7'),
    ("eight", '8'),
    ("nine", '9'),
    ("colon", ':'),
    ("semicolon", ';'),
    ("less", '<'),
    ("equal", '='),
    ("greater", '>'),
    ("question", '?'),
    ("at", '@'),
    ("bracketleft", '['),
    ("backslash", '\\'),
    ("bracketright", ']'),
    ("asciicircum", '^'),
    ("underscore", '_'),
    ("grave", '`'),
    ("quoteleft", '\u{2018}'),
    ("braceleft", '{'),
    ("bar", '|'),
    ("braceright", '}'),
    ("asciitilde", '~'),
    ("exclamdown", '¡'),
    ("cent", '¢'),
    ("sterling", '£'),
    ("fraction", '\u{2044}'),
    ("yen", '¥'),
    ("florin", 'ƒ'),
    ("section", '§'),
    ("currency", '¤'),
    ("quotedblleft", '\u{201C}'),
    ("guillemotleft", '«'),
    ("guilsinglleft", '‹'),
    ("guilsinglright", '›'),
    ("fi", '\u{FB01}'),
    ("fl", '\u{FB02}'),
    ("endash", '–'),
    ("dagger", '†'),
    ("daggerdbl", '‡'),
    ("periodcentered", '·'),
    ("paragraph", '¶'),
    ("bullet", '•'),
    ("quotesinglbase", '‚'),
    ("quotedblbase", '„'),
    ("quotedblright", '\u{201D}'),
    ("guillemotright", '»'),
    ("ellipsis", '…'),
    ("perthousand", '‰'),
    ("questiondown", '¿'),
    ("acute", '´'),
    ("circumflex", 'ˆ'),
    ("tilde", '˜'),
    ("macron", '¯'),
    ("breve", '˘'),
    ("dotaccent", '˙'),
    ("dieresis", '¨'),
    ("ring", '˚'),
    ("cedilla", '¸'),
    ("hungarumlaut", '˝'),
    ("ogonek", '˛'),
    ("caron", 'ˇ'),
    ("emdash", '—'),
    ("AE", 'Æ'),
    ("ordfeminine", 'ª'),
    ("Lslash", 'Ł'),
    ("Oslash", 'Ø'),
    ("OE", 'Œ'),
    ("ordmasculine", 'º'),
    ("ae", 'æ'),
    ("dotlessi", 'ı'),
    ("lslash", 'ł'),
    ("oslash", 'ø'),
    ("oe", 'œ'),
    ("germandbls", 'ß'),
    ("Euro", '€'),
    ("Scaron", 'Š'),
    ("trademark", '™'),
    ("scaron", 'š'),
    ("Zcaron", 'Ž'),
    ("zcaron", 'ž'),
    ("Ydieresis", 'Ÿ'),
    ("brokenbar", '¦'),
    ("copyright", '©'),
    ("logicalnot", '¬'),
    ("registered", '®'),
    ("degree", '°'),
    ("plusminus", '±'),
    ("twosuperior", '²'),
    ("threesuperior", '³'),
    ("mu", 'µ'),
    ("onesuperior", '¹'),
    ("onequarter", '¼'),
    ("onehalf", '½'),
    ("threequarters", '¾'),
    ("Agrave", 'À'),
    ("Aacute", 'Á'),
    ("Acircumflex", 'Â'),
    ("Atilde", 'Ã'),
    ("Adieresis", 'Ä'),
    ("Aring", 'Å'),
    ("Ccedilla", 'Ç'),
    ("Egrave", 'È'),
    ("Eacute", 'É'),
    ("Ecircumflex", 'Ê'),
    ("Edieresis", 'Ë'),
    ("Igrave", 'Ì'),
    ("Iacute", 'Í'),
    ("Icircumflex", 'Î'),
    ("Idieresis", 'Ï'),
    ("Eth", 'Ð'),
    ("Ntilde", 'Ñ'),
    ("Ograve", 'Ò'),
    ("Oacute", 'Ó'),
    ("Ocircumflex", 'Ô'),
    ("Otilde", 'Õ'),
    ("Odieresis", 'Ö'),
    ("multiply", '×'),
    ("Ugrave", 'Ù'),
    ("Uacute", 'Ú'),
    ("Ucircumflex", 'Û'),
    ("Udieresis", 'Ü'),
    ("Yacute", 'Ý'),
    ("Thorn", 'Þ'),
    ("agrave", 'à'),
    ("aacute", 'á'),
    ("acircumflex", 'â'),
    ("atilde", 'ã'),
    ("adieresis", 'ä'),
    ("aring", 'å'),
    ("ccedilla", 'ç'),
    ("egrave", 'è'),
    ("eacute", 'é'),
    ("ecircumflex", 'ê'),
    ("edieresis", 'ë'),
    ("igrave", 'ì'),
    ("iacute", 'í'),
    ("icircumflex", 'î'),
    ("idieresis", 'ï'),
    ("eth", 'ð'),
    ("ntilde", 'ñ'),
    ("ograve", 'ò'),
    ("oacute", 'ó'),
    ("ocircumflex", 'ô'),
    ("otilde", 'õ'),
    ("odieresis", 'ö'),
    ("divide", '÷'),
    ("ugrave", 'ù'),
    ("uacute", 'ú'),
    ("ucircumflex", 'û'),
    ("udieresis", 'ü'),
    ("yacute", 'ý'),
    ("thorn", 'þ'),
    ("ydieresis", 'ÿ'),
];

/// Las letras y cifras ASCII se llaman como son.
fn ascii_name(c: char) -> bool {
    c.is_ascii_alphabetic()
}

/// El carácter de un nombre de glifo: los de la tabla, una letra ASCII, `uniXXXX` o `uXXXX[XX]`.
pub(crate) fn char_of(name: &str) -> Option<char> {
    if name.len() == 1 {
        return name.chars().next().filter(|&c| ascii_name(c));
    }
    if let Some(&(_, c)) = NAMES.iter().find(|(n, _)| *n == name) {
        return Some(c);
    }
    let hex = name
        .strip_prefix("uni")
        .filter(|h| h.len() == 4)
        .or_else(|| {
            name.strip_prefix('u')
                .filter(|h| (4..=6).contains(&h.len()))
        })?;
    if !hex
        .bytes()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
    {
        return None;
    }
    // `from_u32` ya rechaza los sustitutos.
    char::from_u32(u32::from_str_radix(hex, 16).ok()?)
}

/// El nombre de la Adobe Glyph List de `c`, si es uno de los de las tres codificaciones.
pub(crate) fn name_of(c: char) -> Option<String> {
    if ascii_name(c) {
        return Some(c.to_string());
    }
    NAMES
        .iter()
        .find(|&&(_, ch)| ch == c)
        .map(|(n, _)| (*n).to_owned())
}

/// Una codificación base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Base {
    Standard,
    WinAnsi,
    MacRoman,
}

impl Base {
    pub fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"StandardEncoding" => Some(Self::Standard),
            b"WinAnsiEncoding" => Some(Self::WinAnsi),
            b"MacRomanEncoding" => Some(Self::MacRoman),
            _ => None,
        }
    }

    /// El carácter del código `code`.
    pub fn char_of(self, code: u8) -> Option<char> {
        match self {
            Self::WinAnsi => win_ansi(code),
            Self::Standard => standard(code).and_then(char_of),
            Self::MacRoman => mac_roman(code),
        }
    }
}

fn win_ansi(code: u8) -> Option<char> {
    const HIGH: [char; 32] = [
        '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', //
        '\0', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
    ];
    match code {
        0x20..=0x7E | 0xA1..=0xFF => Some(char::from(code)),
        // En WinAnsi, 0xA0 es el espacio y 0xAD el guion.
        0xA0 => Some(' '),
        0x80..=0x9F => Some(HIGH[usize::from(code - 0x80)]).filter(|&c| c != '\0'),
        _ => None,
    }
    .map(|c| if code == 0xAD { '-' } else { c })
}

fn standard(code: u8) -> Option<&'static str> {
    const HIGH: &[(u8, &str)] = &[
        (0xA1, "exclamdown"),
        (0xA2, "cent"),
        (0xA3, "sterling"),
        (0xA4, "fraction"),
        (0xA5, "yen"),
        (0xA6, "florin"),
        (0xA7, "section"),
        (0xA8, "currency"),
        (0xA9, "quotesingle"),
        (0xAA, "quotedblleft"),
        (0xAB, "guillemotleft"),
        (0xAC, "guilsinglleft"),
        (0xAD, "guilsinglright"),
        (0xAE, "fi"),
        (0xAF, "fl"),
        (0xB1, "endash"),
        (0xB2, "dagger"),
        (0xB3, "daggerdbl"),
        (0xB4, "periodcentered"),
        (0xB6, "paragraph"),
        (0xB7, "bullet"),
        (0xB8, "quotesinglbase"),
        (0xB9, "quotedblbase"),
        (0xBA, "quotedblright"),
        (0xBB, "guillemotright"),
        (0xBC, "ellipsis"),
        (0xBD, "perthousand"),
        (0xBF, "questiondown"),
        (0xC1, "grave"),
        (0xC2, "acute"),
        (0xC3, "circumflex"),
        (0xC4, "tilde"),
        (0xC5, "macron"),
        (0xC6, "breve"),
        (0xC7, "dotaccent"),
        (0xC8, "dieresis"),
        (0xCA, "ring"),
        (0xCB, "cedilla"),
        (0xCD, "hungarumlaut"),
        (0xCE, "ogonek"),
        (0xCF, "caron"),
        (0xD0, "emdash"),
        (0xE1, "AE"),
        (0xE3, "ordfeminine"),
        (0xE8, "Lslash"),
        (0xE9, "Oslash"),
        (0xEA, "OE"),
        (0xEB, "ordmasculine"),
        (0xF1, "ae"),
        (0xF5, "dotlessi"),
        (0xF8, "lslash"),
        (0xF9, "oslash"),
        (0xFA, "oe"),
        (0xFB, "germandbls"),
    ];
    match code {
        0x27 => Some("quoteright"),
        0x60 => Some("quoteleft"),
        0x20..=0x7E => win_ascii_name(code),
        0xA1..=0xFB => HIGH.iter().find(|(c, _)| *c == code).map(|(_, n)| *n),
        _ => None,
    }
}

/// Nombre de un código ASCII imprimible (igual en las tres codificaciones salvo 0x27 y 0x60).
fn win_ascii_name(code: u8) -> Option<&'static str> {
    let c = char::from(code);
    if c.is_ascii_alphabetic() {
        // Las letras se buscan por sí mismas en `char_of`; aquí basta con un nombre estático.
        const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let i = LETTERS.find(c)?;
        return LETTERS.get(i..=i);
    }
    NAMES.iter().find(|&&(_, ch)| ch == c).map(|(n, _)| *n)
}

fn mac_roman(code: u8) -> Option<char> {
    const HIGH: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨\0ÆØ\0±\0\0¥µ\0\0\0\0\0ªº\0æø¿¡¬\0ƒ\0\0«»… ÀÃÕŒœ–—“”‘’÷\0ÿŸ⁄¤‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\0ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
    match code {
        0x20..=0x7E => Some(char::from(code)),
        0x80..=0xFF => HIGH
            .chars()
            .nth(usize::from(code - 0x80))
            .filter(|&c| c != '\0'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_agree() {
        assert_eq!(Base::WinAnsi.char_of(0x80), Some('€'));
        assert_eq!(Base::WinAnsi.char_of(0x81), None);
        assert_eq!(Base::WinAnsi.char_of(b'\''), Some('\''));
        assert_eq!(Base::WinAnsi.char_of(0xE9), Some('é'));
        assert_eq!(Base::Standard.char_of(b'\''), Some('\u{2019}'));
        assert_eq!(Base::Standard.char_of(0xE9), Some('Ø'));
        assert_eq!(Base::Standard.char_of(b'a'), Some('a'));
        assert_eq!(Base::Standard.char_of(0xC0), None);
        assert_eq!(Base::MacRoman.char_of(0x8E), Some('é'));
        assert_eq!(Base::MacRoman.char_of(0xDE), Some('\u{FB01}'));
        assert_eq!(Base::MacRoman.char_of(0xFF), Some('ˇ'));
        assert_eq!(Base::MacRoman.char_of(0xF0), None);
        assert_eq!(char_of("uni20AC"), Some('€'));
        assert_eq!(char_of("u1F600"), Some('😀'));
        assert_eq!(char_of("uni20ac"), None);
        assert_eq!(char_of("nada"), None);
        assert_eq!(name_of('é').as_deref(), Some("eacute"));
        assert_eq!(name_of('\'').as_deref(), Some("quotesingle"));
        assert_eq!(name_of('Q').as_deref(), Some("Q"));
        assert_eq!(name_of('3').as_deref(), Some("three"));
        // Cada carácter de las tres codificaciones tiene nombre.
        for base in [Base::Standard, Base::WinAnsi, Base::MacRoman] {
            for code in 0..=255u8 {
                if let Some(c) = base.char_of(code) {
                    let name = name_of(c).unwrap_or_default();
                    assert_eq!(char_of(&name), Some(c), "{base:?} {code:#x}");
                }
            }
        }
    }
}
