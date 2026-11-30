//! Leer flujos de contenido: qué recursos nombran, qué texto llevan y qué operadores pintan.
//!
//! No se interpreta el contenido entero: solo los operandos y los operadores que hacen falta. Lo
//! que se lea de menos se nota al comparar la copia dibujada con el original.

/// Una pieza del flujo.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token {
    Name(Vec<u8>),
    /// Cadena literal o hexadecimal, ya descodificada.
    Str(Vec<u8>),
    Number(f64),
    /// `[`, `]`, `<<`, `>>`, `true`, `false` y `null`.
    Punct,
    Comment(Vec<u8>),
}

impl Token {
    pub fn name(&self) -> Option<&[u8]> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }
}

/// Un operador con sus operandos.
#[derive(Debug, Default)]
pub(crate) struct Operation {
    pub operator: Vec<u8>,
    pub operands: Vec<Token>,
    /// En `BI`: el espacio de color que nombra la imagen y sus datos.
    pub inline: Option<(Option<Vec<u8>>, Vec<u8>)>,
}

fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn hex(b: u8) -> Option<u8> {
    char::from(b)
        .to_digit(16)
        .and_then(|d| u8::try_from(d).ok())
}

struct Lexer<'a> {
    data: &'a [u8],
    at: usize,
}

impl Lexer<'_> {
    fn peek(&self) -> Option<u8> {
        self.data.get(self.at).copied()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.at += 1;
        Some(b)
    }

    /// La palabra que empieza aquí, hasta un espacio o un delimitador.
    fn word(&mut self) -> Vec<u8> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|b| !is_space(b) && !is_delimiter(b))
        {
            self.at += 1;
        }
        self.data[start..self.at].to_vec()
    }

    fn name(&mut self) -> Vec<u8> {
        let raw = self.word();
        let mut name = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let escaped = (raw[i] == b'#')
                .then(|| Some(hex(*raw.get(i + 1)?)? * 16 + hex(*raw.get(i + 2)?)?))
                .flatten();
            if let Some(byte) = escaped {
                name.push(byte);
                i += 3;
            } else {
                name.push(raw[i]);
                i += 1;
            }
        }
        name
    }

    fn literal(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut depth = 1_u32;
        while let Some(b) = self.next_byte() {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                b'\\' => {
                    self.escape(&mut out);
                    continue;
                }
                _ => {}
            }
            out.push(b);
        }
        out
    }

    /// Lo que sigue a una barra invertida dentro de una cadena.
    fn escape(&mut self, out: &mut Vec<u8>) {
        let Some(e) = self.next_byte() else { return };
        match e {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'0'..=b'7' => {
                let mut value = u32::from(e - b'0');
                for _ in 0..2 {
                    match self.peek() {
                        Some(d @ b'0'..=b'7') => {
                            value = value * 8 + u32::from(d - b'0');
                            self.at += 1;
                        }
                        _ => break,
                    }
                }
                out.push((value & 0xFF) as u8);
            }
            // Barra al final de línea: la cadena sigue.
            b'\r' => {
                if self.peek() == Some(b'\n') {
                    self.at += 1;
                }
            }
            b'\n' => {}
            other => out.push(other),
        }
    }

    fn hexadecimal(&mut self) -> Vec<u8> {
        let mut digits = Vec::new();
        while let Some(b) = self.next_byte() {
            if b == b'>' {
                break;
            }
            if let Some(d) = hex(b) {
                digits.push(d);
            }
        }
        digits
            .chunks(2)
            .map(|pair| pair[0] * 16 + pair.get(1).copied().unwrap_or(0))
            .collect()
    }

    /// La siguiente pieza; las palabras que no son valores (los operadores) salen como `Err`.
    fn token(&mut self) -> Option<Result<Token, Vec<u8>>> {
        while self.peek().is_some_and(is_space) {
            self.at += 1;
        }
        let b = self.next_byte()?;
        Some(match b {
            b'%' => {
                let start = self.at;
                while self.peek().is_some_and(|b| b != b'\r' && b != b'\n') {
                    self.at += 1;
                }
                Ok(Token::Comment(self.data[start..self.at].to_vec()))
            }
            b'/' => Ok(Token::Name(self.name())),
            b'(' => Ok(Token::Str(self.literal())),
            b'<' if self.peek() == Some(b'<') => {
                self.at += 1;
                Ok(Token::Punct)
            }
            b'<' => Ok(Token::Str(self.hexadecimal())),
            b'>' => {
                if self.peek() == Some(b'>') {
                    self.at += 1;
                }
                Ok(Token::Punct)
            }
            b'[' | b']' | b'{' | b'}' | b')' => Ok(Token::Punct),
            _ => {
                self.at -= 1;
                let word = self.word();
                let number = std::str::from_utf8(&word)
                    .ok()
                    .and_then(|w| w.parse::<f64>().ok());
                match number {
                    Some(n) => Ok(Token::Number(n)),
                    None if matches!(word.as_slice(), b"true" | b"false" | b"null") => {
                        Ok(Token::Punct)
                    }
                    None => Err(word),
                }
            }
        })
    }

    /// Lo que sigue a `BI`: el diccionario, `ID`, los datos y `EI`.
    fn inline_image(&mut self) -> (Option<Vec<u8>>, Vec<u8>) {
        let mut color = None;
        let mut key: Option<Vec<u8>> = None;
        while let Some(token) = self.token() {
            match token {
                Err(word) if word == b"ID" => break,
                Ok(Token::Name(name)) => match key.take() {
                    Some(k) if k == b"CS" || k == b"ColorSpace" => color = Some(name),
                    Some(_) => {}
                    None => key = Some(name),
                },
                _ => key = None,
            }
        }
        // Un espacio separa `ID` de los datos.
        if self.peek().is_some_and(is_space) {
            self.at += 1;
        }
        let start = self.at;
        let mut end = self.data.len();
        let mut i = start;
        while i + 1 < self.data.len() {
            if &self.data[i..i + 2] == b"EI"
                && (i == start || is_space(self.data[i - 1]))
                && self
                    .data
                    .get(i + 2)
                    .is_none_or(|&b| is_space(b) || is_delimiter(b))
            {
                end = i;
                break;
            }
            i += 1;
        }
        self.at = (end + 2).min(self.data.len());
        (color, self.data[start..end].to_vec())
    }
}

/// Las operaciones de un flujo. Los comentarios van entre los operandos.
pub(crate) fn operations(data: &[u8]) -> Vec<Operation> {
    let mut lexer = Lexer { data, at: 0 };
    let mut all = Vec::new();
    let mut operands = Vec::new();
    while let Some(token) = lexer.token() {
        match token {
            Ok(token) => operands.push(token),
            Err(operator) => {
                let inline = (operator == b"BI").then(|| lexer.inline_image());
                all.push(Operation {
                    operator,
                    operands: std::mem::take(&mut operands),
                    inline,
                });
            }
        }
    }
    if !operands.is_empty() {
        all.push(Operation {
            operands,
            ..Operation::default()
        });
    }
    all
}

/// Las categorías de recursos que un contenido puede nombrar.
pub(crate) const CATEGORIES: [&[u8]; 7] = [
    b"XObject",
    b"Font",
    b"Pattern",
    b"Shading",
    b"ExtGState",
    b"ColorSpace",
    b"Properties",
];

impl Operation {
    /// El recurso que nombra esta operación: categoría y nombre.
    pub fn resource(&self) -> Option<(&'static [u8], &[u8])> {
        let operands: Vec<&Token> = self
            .operands
            .iter()
            .filter(|t| !matches!(t, Token::Comment(_)))
            .collect();
        let first = || operands.first().copied().and_then(Token::name);
        let last = || operands.last().copied().and_then(Token::name);
        Some(match self.operator.as_slice() {
            b"Do" => (b"XObject", last()?),
            b"Tf" => (b"Font", first()?),
            b"scn" | b"SCN" => (b"Pattern", last()?),
            b"cs" | b"CS" => (b"ColorSpace", last()?),
            b"sh" => (b"Shading", last()?),
            b"gs" => (b"ExtGState", last()?),
            // `/Etiqueta /Propiedades BDC`.
            b"BDC" | b"DP" if operands.len() == 2 => (b"Properties", last()?),
            b"BI" => (b"ColorSpace", self.inline.as_ref()?.0.as_deref()?),
            _ => return None,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_names_strings_comments_and_inline_images() {
        let data = b"q /A#20b Do (a\\(b\\)\\101) Tj % nota\n[<4142> -3 (c)] TJ /Span <</ActualText (z)>> BDC BI /W 1 /CS /Cs1 ID xxEIyy\nEI Q /F1 12 Tf";

        let ops = operations(data);

        let names: Vec<_> = ops.iter().map(|o| o.operator.clone()).collect();
        assert_eq!(
            names,
            [&b"q"[..], b"Do", b"Tj", b"TJ", b"BDC", b"BI", b"Q", b"Tf"]
        );
        assert_eq!(ops[1].resource(), Some((&b"XObject"[..], &b"A b"[..])));
        assert!(ops[2].operands.contains(&Token::Str(b"a(b)A".to_vec())));
        assert!(ops[3].operands.contains(&Token::Comment(b" nota".to_vec())));
        assert!(ops[3].operands.contains(&Token::Str(b"AB".to_vec())));
        // El diccionario directo de `BDC` no nombra ningún recurso.
        assert_eq!(ops[4].resource(), None);
        assert_eq!(ops[5].inline.as_ref().unwrap().1, b"xxEIyy\n");
        assert_eq!(ops[5].resource(), Some((&b"ColorSpace"[..], &b"Cs1"[..])));
        assert_eq!(ops[7].resource(), Some((&b"Font"[..], &b"F1"[..])));
    }
}
