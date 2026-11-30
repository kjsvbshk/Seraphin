//! Referencia de palabras independiente de `sp-reflow`: el texto de página de PDFium partido por
//! espacios y normalizado. Una palabra pegada («decontraseñas»), partida de más («contra señas»)
//! o partida en letras sueltas («0 1») en la salida, dentro de una línea del PDF, cuenta como
//! perdida.
//!
//! [`Coverage::strict`] cuenta solo las reglas estrictas: forma literal, guion U+2010 que PDFium
//! omite («scikitlearn» = «scikit-learn»; al revés no: quitar un guion de verdad es pérdida) y
//! guion de corte a final de línea («infor-» + «mación»). El texto de PDFium tiene además sus
//! propios defectos, que no deben contar contra la salida; estas otras formas se aceptan solo
//! cuando la literal no está, y cada token rescatado se cuenta por regla en [`Rescued`]:
//! - `identifier`: un trozo de identificador (ruta, `CON_GUION_BAJO`, acabado en guion) unido
//!   al token que le sigue en la misma línea, en la siguiente, o a otro que falta en una de las
//!   3 líneas siguientes (celdas de varias líneas que PDFium reparte entre filas de texto). Dos
//!   palabras normales a ambos lados de un salto de línea nunca se unen;
//! - `tracking`: una línea con tracking (≥ 3 tokens, al menos la mitad letras sueltas:
//!   «T A B L A D E …») repartida en cualquier secuencia de palabras de la salida. En esas
//!   líneas PDFium no deja ver dónde acaba cada palabra, así que una palabra pegada en la salida
//!   (p. ej. «NBAENSEMBLE») no se detecta;
//! - `letters`: una racha de ≥ 2 caracteres sueltos de una misma línea, unidos;
//! - `split`: un token de PDFium partido en 2–3 palabras de la salida solo por una frontera
//!   visible (puntuación, minúscula → mayúscula, fin de sigla, letra ↔ cifra: «usuario.Escapar»,
//!   «MESSAGEEl»); las piezas de un carácter solo valen si son palabras («a», «o», «y», «e»,
//!   «u»). Sin frontera («decontraseñas» de PDFium) no se rescata.

use std::collections::HashMap;

/// Token de la referencia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefTok {
    /// Tal como lo da PDFium.
    pub raw: String,
    /// Normalizado ([`normalize`]).
    pub key: String,
    /// Último token de su línea y hay otra línea detrás en la misma página.
    pub line_end: bool,
    /// Página (desde 0) y línea (numeración global) de donde sale.
    pub page: usize,
    pub line: usize,
    /// Puntuación suelta que lo sigue en la línea (no es token propio).
    pub tail: String,
}

/// Ligaduras que algunas fuentes devuelven como un solo carácter.
fn expand_ligatures(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            // Marca de guion de PDFium dentro de un token; el guion blando no se ve.
            '\u{2}' => out.push('-'),
            '\u{AD}' => {}
            other => out.push(other),
        }
    }
    out
}

/// Valor de un token numérico estricto (`163`, `4.2`, `4,2`, `22.2%`, `-3`): `%` divide por 100.
/// Un solo separador decimal; nada de miles, fechas ni códigos.
pub fn numeric_value(tok: &str) -> Option<f64> {
    let (body, pct) = match tok.strip_suffix('%') {
        Some(b) => (b, true),
        None => (tok, false),
    };
    let body = body.strip_prefix(['-', '+']).unwrap_or(body);
    let mut seps = 0;
    let mut digits = 0;
    for c in body.chars() {
        match c {
            '0'..='9' => digits += 1,
            '.' | ',' => seps += 1,
            _ => return None,
        }
    }
    if digits == 0 || seps > 1 || body.starts_with(['.', ',']) || body.ends_with(['.', ',']) {
        return None;
    }
    // Ceros a la izquierda («01», «007»): código, no cifra.
    if body.len() > 1
        && body.starts_with('0')
        && body[1..].starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let mut v: f64 = body.replace(',', ".").parse().ok()?;
    if tok.starts_with('-') {
        v = -v;
    }
    if pct {
        v /= 100.0;
    }
    Some(v)
}

/// Clave canónica de un número (redondeo a 6 decimales).
pub fn number_key(v: f64) -> String {
    let r = (v * 1e6).round() / 1e6;
    format!("#{r}")
}

/// Normaliza un token: ligaduras, bordes sin letras ni dígitos fuera (salvo el `%` de una
/// cifra), minúsculas; los números pasan a su clave canónica. `None` si no queda nada (viñetas,
/// guiones sueltos…).
pub fn normalize(tok: &str) -> Option<String> {
    let tok = expand_ligatures(tok);
    let start = tok.find(|c: char| c.is_alphanumeric() || c == '-' || c == '+')?;
    let mut t = &tok[start..];
    // `-` / `+` iniciales solo cuentan como signo de un número.
    if t.starts_with(['-', '+']) && !t[1..].starts_with(|c: char| c.is_ascii_digit()) {
        t = t.trim_start_matches(|c: char| !c.is_alphanumeric());
    }
    let end = t
        .char_indices()
        .rev()
        .find(|(i, c)| {
            c.is_alphanumeric() || (*c == '%' && t[..*i].ends_with(|d: char| d.is_ascii_digit()))
        })
        .map(|(i, c)| i + c.len_utf8())?;
    let t = &t[..end];
    if t.is_empty() {
        return None;
    }
    if let Some(v) = numeric_value(t) {
        return Some(number_key(v));
    }
    Some(t.to_lowercase())
}

/// Tokens normalizados de un texto cualquiera (salida de Office).
pub fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split_whitespace().filter_map(normalize)
}

/// Líneas de una página de PDFium.
pub fn lines(page: &str) -> impl Iterator<Item = &str> {
    page.split(['\r', '\n']).filter(|l| !l.trim().is_empty())
}

/// Clave de una línea para detectar cabeceras/pies repetidos: espacios colapsados y dígitos → `#`.
fn band_key(line: &str) -> String {
    let mut out = String::new();
    for c in line
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
    {
        // Cada número, tenga las cifras que tenga, es un solo `#` («9», «10» y «100» igual).
        if c.is_ascii_digit() {
            if !out.ends_with('#') {
                out.push('#');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Marca de lista ordenada al principio de una línea (`1.`, `12)`, `a)`, `iv.`).
fn is_list_marker(tok: &str) -> bool {
    let Some(body) = tok.strip_suffix(['.', ')']) else {
        return false;
    };
    let n = body.chars().count();
    (1..=3).contains(&n) && body.chars().all(|c| c.is_ascii_digit())
        || n == 1 && body.chars().all(|c| c.is_ascii_alphabetic())
        || (1..=5).contains(&n) && body.chars().all(|c| "ivxlc".contains(c))
}

/// Guiones de corte de final de línea que PDFium puede devolver.
const BREAK_HYPHENS: [char; 3] = ['-', '\u{AD}', '\u{2}'];

/// Cómo se construye la referencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefOptions {
    /// Quita las líneas que se repiten (dígitos aparte) en ≥ 50 % de las páginas (≥ 2 páginas):
    /// cabeceras, pies y números de página, que el docx quita a propósito.
    pub drop_bands: bool,
    /// Quita las marcas de lista ordenada al principio de línea (pasan a `w:numPr`).
    pub drop_list_markers: bool,
}

/// Tokens esperados de un documento (una cadena por página) y cuántos se descartaron.
pub fn reference(pages: &[String], opts: RefOptions) -> (Vec<RefTok>, usize) {
    let mut band_pages: HashMap<String, usize> = HashMap::new();
    if opts.drop_bands {
        for p in pages {
            let mut seen: Vec<String> = lines(p).map(band_key).collect();
            seen.sort();
            seen.dedup();
            for k in seen {
                *band_pages.entry(k).or_default() += 1;
            }
        }
    }
    let min_pages = pages.len().div_ceil(2).max(2);
    let is_band = |line: &str| {
        opts.drop_bands
            && pages.len() >= 2
            && band_pages.get(&band_key(line)).copied().unwrap_or(0) >= min_pages
    };

    let mut out = Vec::new();
    let mut dropped = 0;
    let mut line_no = 0;
    for (page_no, p) in pages.iter().enumerate() {
        let mut kept: Vec<Vec<RefTok>> = Vec::new();
        for l in lines(p) {
            if is_band(l) {
                dropped += words(l).count();
                continue;
            }
            let mut toks: Vec<&str> = l.split_whitespace().collect();
            if opts.drop_list_markers && toks.first().is_some_and(|t| is_list_marker(t)) {
                toks.remove(0);
                dropped += 1;
            }
            let mut line: Vec<RefTok> = Vec::new();
            for t in toks {
                match normalize(t) {
                    Some(key) => line.push(RefTok {
                        raw: t.to_owned(),
                        key,
                        line_end: false,
                        page: page_no,
                        line: 0,
                        tail: String::new(),
                    }),
                    // Puntuación suelta («.», «—»): no es palabra, pero cuenta al unir una
                    // línea con tracking («v 2 . 2 . 0» = «v2.2.0»).
                    None => {
                        if let Some(prev) = line.last_mut() {
                            prev.tail.push_str(t);
                        }
                    }
                }
            }
            if !line.is_empty() {
                kept.push(line);
            }
        }
        let n = kept.len();
        for (i, mut line) in kept.into_iter().enumerate() {
            if i + 1 < n
                && let Some(last) = line.last_mut()
            {
                last.line_end = true;
            }
            for t in &mut line {
                t.line = line_no;
            }
            line_no += 1;
            out.extend(line);
        }
    }
    (out, dropped)
}

/// Tokens rescatados por cada regla de tolerancia (no cuentan como hallazgo estricto).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rescued {
    /// Trozos de identificador unidos (misma fila, salto de línea o filas siguientes).
    pub identifier: usize,
    /// Líneas con tracking repartidas en palabras de la salida.
    pub tracking: usize,
    /// Rachas de caracteres sueltos unidas en una palabra.
    pub letters: usize,
    /// Tokens de PDFium partidos en 2–3 palabras por una frontera visible.
    pub split: usize,
}

impl Rescued {
    pub fn total(&self) -> usize {
        self.identifier + self.tracking + self.letters + self.split
    }
}

/// Resultado de comparar la referencia con la salida.
#[derive(Debug, Clone, Default)]
pub struct Coverage {
    pub expected: usize,
    /// Encontrados con cualquier regla (`strict` + `rescued`).
    pub found: usize,
    /// Encontrados solo con las reglas estrictas: forma literal, guion que PDFium omite y guion
    /// de corte a final de línea.
    pub strict: usize,
    pub rescued: Rescued,
    /// Primeras palabras que faltan (solo para depurar; nunca van al informe).
    pub missing: Vec<String>,
}

impl Coverage {
    pub fn percent(&self) -> f64 {
        Self::ratio(self.found, self.expected)
    }

    /// Porcentaje con solo las reglas estrictas.
    pub fn strict_percent(&self) -> f64 {
        Self::ratio(self.strict, self.expected)
    }

    fn ratio(n: usize, d: usize) -> f64 {
        if d == 0 {
            100.0
        } else {
            100.0 * n as f64 / d as f64
        }
    }

    fn miss(&mut self, key: &str) {
        if self.missing.len() < 80 {
            self.missing.push(key.to_owned());
        }
    }

    fn hit(&mut self, n: usize, how: How) {
        self.found += n;
        match how {
            How::Strict => self.strict += n,
            How::Identifier => self.rescued.identifier += n,
            How::Tracking => self.rescued.tracking += n,
            How::Letters => self.rescued.letters += n,
            How::Split => self.rescued.split += n,
        }
    }
}

/// Regla con la que se encontró un token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Strict,
    Identifier,
    Tracking,
    Letters,
    Split,
}

fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{2010}' | '\u{2011}')
}

/// Bolsa de palabras de la salida (multiconjunto de claves).
#[derive(Debug, Default)]
pub struct Bag {
    counts: HashMap<String, usize>,
    /// Clave sin guiones → claves con guion que la producen.
    dehyphened: HashMap<String, Vec<String>>,
}

impl Bag {
    pub fn add(&mut self, key: String) {
        if key.contains(is_hyphen) {
            let loose: String = key.chars().filter(|c| !is_hyphen(*c)).collect();
            let list = self.dehyphened.entry(loose).or_default();
            if !list.contains(&key) {
                list.push(key.clone());
            }
        }
        *self.counts.entry(key).or_default() += 1;
    }

    pub fn add_text(&mut self, text: &str) {
        for w in words(text) {
            self.add(w);
        }
    }

    pub fn take(&mut self, key: &str) -> bool {
        match self.counts.get_mut(key) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        }
    }

    fn give_back(&mut self, key: &str) {
        *self.counts.entry(key.to_owned()).or_default() += 1;
    }

    /// Toma todas las claves o ninguna.
    fn take_all(&mut self, keys: &[String]) -> bool {
        for (i, k) in keys.iter().enumerate() {
            if !self.take(k) {
                for back in &keys[..i] {
                    self.give_back(back);
                }
                return false;
            }
        }
        true
    }

    /// Una clave sin guion que en la salida aparece con guion(es).
    fn take_hyphened(&mut self, key: &str) -> bool {
        let hyphens = |k: &str| k.chars().filter(|c| is_hyphen(*c)).count();
        let loose: String = key.chars().filter(|c| !is_hyphen(*c)).collect();
        let Some(list) = self.dehyphened.get(&loose).cloned() else {
            return false;
        };
        let own = hyphens(key);
        list.iter().any(|k| hyphens(k) > own && self.take(k))
    }

    /// `true` si la clave está y le quedan apariciones (sin tomarla).
    fn has(&self, key: &str) -> bool {
        self.counts.get(key).is_some_and(|n| *n > 0)
    }
}

/// Palabras de una letra que sí existen (español): las únicas piezas de un carácter aceptadas.
const ONE_LETTER_WORDS: [&str; 5] = ["a", "o", "y", "e", "u"];

/// Pieza válida de un token partido: ≥ 2 caracteres, o una palabra real de una letra.
fn piece(s: &str) -> Option<String> {
    let k = normalize(s)?;
    let n = s.chars().filter(|c| c.is_alphanumeric()).count();
    (n >= 2 || ONE_LETTER_WORDS.contains(&k.as_str())).then_some(k)
}

/// Fronteras visibles dentro de un token de PDFium (índices de byte de `raw`): signo de
/// puntuación, minúscula → mayúscula («messageEl» no, «MESSAGEEl» sí: fin de sigla), o letra ↔
/// cifra. Un token sin ninguna («contraseñas», «FREDYALBERTO») no se parte: así una palabra
/// partida de más en la salida («contra señas») cuenta como perdida.
fn boundaries(raw: &str) -> Vec<usize> {
    let cs: Vec<(usize, char)> = raw.char_indices().collect();
    let mut out = Vec::new();
    for k in 1..cs.len() {
        let (p, c) = (cs[k - 1].1, cs[k].1);
        let next = cs.get(k + 1).map(|x| x.1);
        let punct = !p.is_alphanumeric() || !c.is_alphanumeric();
        let camel = p.is_lowercase() && c.is_uppercase();
        let acronym_end =
            p.is_uppercase() && c.is_uppercase() && next.is_some_and(char::is_lowercase);
        let digit =
            p.is_ascii_digit() != c.is_ascii_digit() && p.is_alphanumeric() && c.is_alphanumeric();
        if punct || camel || acronym_end || digit {
            out.push(cs[k].0);
        }
    }
    out
}

/// Máximo de fronteras con las que se prueba a partir en tres.
const MAX_SPLIT3_CUTS: usize = 12;

/// Un token de la referencia que la salida trae partido en 2 o 3 palabras por fronteras
/// visibles del texto de PDFium.
fn take_split(bag: &mut Bag, raw: &str) -> bool {
    let cuts = boundaries(raw);
    for &a in &cuts {
        if let (Some(x), Some(y)) = (piece(&raw[..a]), piece(&raw[a..]))
            && bag.take_all(&[x, y])
        {
            return true;
        }
    }
    if cuts.len() > MAX_SPLIT3_CUTS {
        return false;
    }
    for (ia, &a) in cuts.iter().enumerate() {
        for &b in &cuts[ia + 1..] {
            if let (Some(x), Some(y), Some(z)) =
                (piece(&raw[..a]), piece(&raw[a..b]), piece(&raw[b..]))
                && bag.take_all(&[x, y, z])
            {
                return true;
            }
        }
    }
    false
}

/// Un token (en bruto): literal o con el guion que PDFium omite (estricto), o partido.
fn take_raw(bag: &mut Bag, raw: &str) -> Option<How> {
    let key = normalize(raw)?;
    if bag.take(&key) || bag.take_hyphened(&key) {
        Some(How::Strict)
    } else if take_split(bag, raw) {
        Some(How::Split)
    } else {
        None
    }
}

/// Formas unidas (en bruto) de dos tokens a ambos lados de un salto de línea.
fn joined_forms(a: &str, b: &str) -> Vec<String> {
    let stem = a.trim_end_matches(BREAK_HYPHENS);
    let mut v = vec![
        format!("{stem}{b}"),
        format!("{a}{b}"),
        format!("{stem}-{b}"),
    ];
    v.dedup();
    v
}

/// La primera forma unida que esté en la bolsa.
fn take_joined(bag: &mut Bag, a: &str, b: &str) -> Option<How> {
    joined_forms(a, b).iter().find_map(|s| take_raw(bag, s))
}

/// Guion de corte a final de línea («infor-» + «mación»).
fn is_break(raw: &str) -> bool {
    raw.ends_with(BREAK_HYPHENS) && raw.chars().filter(|c| c.is_alphabetic()).count() >= 2
}
/// Parte `s` en palabras de la bolsa (sin tomarlas); los trozos sin letras ni cifras se ignoran.
/// Prefiere los trozos más largos.
fn segment(bag: &Bag, s: &str) -> Option<Vec<String>> {
    let cuts: Vec<usize> = s
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(s.len()))
        .collect();
    let n = cuts.len();
    // best[k]: partición de s[cuts[k]..].
    let mut best: Vec<Option<Vec<String>>> = vec![None; n];
    best[n - 1] = Some(Vec::new());
    for a in (0..n - 1).rev() {
        for b in (a + 1..n).rev() {
            let Some(rest) = &best[b] else {
                continue;
            };
            let seg = &s[cuts[a]..cuts[b]];
            if !seg.chars().any(char::is_alphanumeric) {
                best[a] = Some(rest.clone());
                break;
            }
            if let Some(k) = normalize(seg)
                && bag.has(&k)
            {
                let mut v = vec![k];
                v.extend(rest.iter().cloned());
                best[a] = Some(v);
                break;
            }
        }
    }
    best.into_iter().next().flatten()
}

/// Trozo de identificador (ruta, `NOMBRE_CON_GUIONES`, o acabado en guion).
fn is_identifier_fragment(raw: &str) -> bool {
    raw.contains(['/', '_', '\\']) || raw.ends_with(BREAK_HYPHENS)
}

/// Línea con tracking: ≥ 3 tokens y al menos la mitad son caracteres sueltos.
const TRACKED_MIN_TOKENS: usize = 3;

fn is_single(t: &RefTok) -> bool {
    t.raw.chars().filter(|c| c.is_alphanumeric()).count() == 1
}

/// Líneas de la referencia más allá de la de un fragmento en las que se busca su continuación
/// (una celda partida en varias líneas aparece en filas de texto distintas de PDFium).
const CONTINUATION_LINES: usize = 3;

/// Tokens de la referencia presentes en la bolsa (ver el módulo para las formas aceptadas).
pub fn coverage(reference: &[RefTok], bag: &mut Bag) -> Coverage {
    let mut c = Coverage {
        expected: reference.len(),
        ..Coverage::default()
    };
    let mut failed: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < reference.len() {
        let t = &reference[i];
        // Línea con tracking (empieza aquí): cualquier partición en palabras de la salida.
        if i == 0 || reference[i - 1].line != t.line {
            let end = reference[i..]
                .iter()
                .position(|u| u.line != t.line)
                .map_or(reference.len(), |p| i + p);
            let line = &reference[i..end];
            let singles = line.iter().filter(|u| is_single(u)).count();
            if line.len() >= TRACKED_MIN_TOKENS && singles * 2 >= line.len() {
                let all: Vec<String> = line.iter().map(|u| u.key.clone()).collect();
                let joined: String = line
                    .iter()
                    .map(|u| format!("{}{}", u.raw, u.tail))
                    .collect();
                if bag.take_all(&all) {
                    c.hit(line.len(), How::Strict);
                    i = end;
                    continue;
                }
                if segment(bag, &joined).is_some_and(|segs| bag.take_all(&segs)) {
                    c.hit(line.len(), How::Tracking);
                    i = end;
                    continue;
                }
            }
        }
        // Racha de caracteres sueltos en la misma línea.
        let mut j = i;
        while j < reference.len() && is_single(&reference[j]) && reference[j].line == t.line {
            j += 1;
        }
        if j - i >= 2 {
            let run = &reference[i..j];
            let keys: Vec<String> = run.iter().map(|t| t.key.clone()).collect();
            let joined = normalize(&run.iter().map(|t| t.raw.as_str()).collect::<String>());
            if bag.take_all(&keys) {
                c.hit(run.len(), How::Strict);
            } else if joined.is_some_and(|k| bag.take(&k)) {
                c.hit(run.len(), How::Letters);
            } else {
                for (k, t) in run.iter().enumerate() {
                    if bag.take(&t.key) {
                        c.hit(1, How::Strict);
                    } else {
                        failed.push(i + k);
                    }
                }
            }
            i = j;
            continue;
        }
        // Salto de línea: los dos tokens sueltos, o unidos si el primero acaba en guion de
        // corte (estricto) o es un trozo de identificador (rescate). Dos palabras normales a
        // ambos lados de un salto nunca se unen.
        if t.line_end
            && let Some(next) = reference.get(i + 1)
        {
            if bag.take_all(&[t.key.clone(), next.key.clone()]) {
                c.hit(2, How::Strict);
                i += 2;
                continue;
            }
            if is_break(&t.raw)
                && let Some(how) = take_joined(bag, &t.raw, &next.raw)
            {
                c.hit(2, how);
                i += 2;
                continue;
            }
            if is_identifier_fragment(&t.raw) && take_joined(bag, &t.raw, &next.raw).is_some() {
                c.hit(2, How::Identifier);
                i += 2;
                continue;
            }
        }
        // Identificador partido por PDFium dentro de una fila (celda de varias líneas): una ruta,
        // un nombre con «_» o un token que acaba en guion, unido al siguiente de la misma línea.
        // Nunca para palabras normales: «de contraseñas» pegadas en la salida sigue siendo error.
        if !bag.has(&t.key)
            && is_identifier_fragment(&t.raw)
            && let Some(next) = reference.get(i + 1).filter(|n| n.line == t.line)
            && take_joined(bag, &t.raw, &next.raw).is_some()
        {
            c.hit(2, How::Identifier);
            i += 2;
            continue;
        }
        match take_raw(bag, &t.raw) {
            Some(how) => c.hit(1, how),
            None => failed.push(i),
        }
        i += 1;
    }
    // Trozos de identificador de una celda partida en filas de texto distintas: un trozo que
    // falta unido a otro que falta, de la misma página y de una de las líneas siguientes.
    let mut used = vec![false; failed.len()];
    for a in 0..failed.len() {
        let ta = &reference[failed[a]];
        if used[a] || !is_identifier_fragment(&ta.raw) {
            continue;
        }
        for b in a + 1..failed.len() {
            let tb = &reference[failed[b]];
            if used[b] || tb.page != ta.page || tb.line <= ta.line {
                continue;
            }
            if tb.line > ta.line + CONTINUATION_LINES {
                break;
            }
            if take_joined(bag, &ta.raw, &tb.raw).is_some() {
                used[a] = true;
                used[b] = true;
                c.hit(2, How::Identifier);
                break;
            }
        }
    }
    for (k, idx) in failed.iter().enumerate() {
        if !used[k] {
            c.miss(&reference[*idx].key);
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: RefOptions = RefOptions {
        drop_bands: true,
        drop_list_markers: true,
    };

    fn found(reference_text: &str, output: &str) -> (usize, usize) {
        let (r, _) = reference(&[reference_text.to_string()], ALL);
        let mut bag = Bag::default();
        bag.add_text(output);
        let c = coverage(&r, &mut bag);
        (c.found, c.expected)
    }

    #[test]
    fn numbers_get_a_canonical_key_whatever_the_separator() {
        assert_eq!(normalize("22.2%"), Some("#0.222".into()));
        assert_eq!(normalize("22,2%"), Some("#0.222".into()));
        assert_eq!(normalize("4,2;"), Some("#4.2".into()));
        assert_eq!(normalize("(1247)"), Some("#1247".into()));
        assert_eq!(normalize("01"), Some("01".into()));
        assert_eq!(normalize("CWE-89"), Some("cwe-89".into()));
        assert_eq!(normalize("12/05/2026"), Some("12/05/2026".into()));
        assert_eq!(normalize("1.247,5"), Some("1.247,5".into()));
        assert_eq!(normalize("•"), None);
        assert_eq!(normalize("\u{F0B7}"), None);
        assert_eq!(normalize("—"), None);
        assert_eq!(normalize("«Hola»,"), Some("hola".into()));
        assert_eq!(normalize("e\u{FB01}caz"), Some("eficaz".into()));
    }

    #[test]
    fn glued_and_split_words_inside_a_line_are_lost() {
        assert_eq!(found("de contraseñas 01", "decontraseñas 0 1"), (0, 3));
        // Quitar un guion de verdad también es una pérdida.
        assert_eq!(found("end-to-end", "endtoend"), (0, 1));
    }

    #[test]
    fn pdfium_artifacts_do_not_count_against_the_output() {
        // Tracking: PDFium separa las letras.
        assert_eq!(found("T Í T U L O de 0 1", "TÍTULO de 01"), (9, 9));
        // PDFium pega palabras sin espacio en el PDF: se parten solo por una frontera visible
        // (puntuación, minúscula → mayúscula, fin de sigla, letra ↔ cifra)…
        assert_eq!(
            found(
                "usuario.Escapar MESSAGEEl resultados.....25",
                "usuario. Escapar MESSAGE El resultados 25"
            ),
            (3, 3)
        );
        // …y sin frontera, no («ocategoríasde» cuenta como perdida).
        assert_eq!(found("ocategoríasde", "o categorías de"), (0, 1));
        // Celda que parte una ruta entre líneas.
        assert_eq!(
            found(
                "lessons/sqlinjectionle\r\nsson6a.java x",
                "lessons/sqlinjectionlesson6a.java x"
            ),
            (3, 3)
        );
        // PDFium omite el guion U+2010.
        assert_eq!(found("scikitlearn", "scikit-learn"), (1, 1));
        assert_eq!(
            found("ContentSecurity-Policy", "Content-Security-Policy"),
            (1, 1)
        );
        // Línea entera con tracking que PDFium agrupa a su manera.
        assert_eq!(
            found("TA B L A D E C O N T E N I D O", "TABLA DE CONTENIDO"),
            (15, 15)
        );
        // Celda partida en dos filas de texto de PDFium (con otras celdas en medio).
        assert_eq!(
            found(
                "XSS_REQUEST_TO_SER Alta 4\r\nVLET_WRITER Media",
                "XSS_REQUEST_TO_SERVLET_WRITER Alta 4 Media"
            ),
            (5, 5)
        );
    }

    #[test]
    fn identifier_fragments_on_one_pdfium_line_are_joined_but_words_are_not() {
        assert_eq!(
            found(
                "a/InsecureDeserializati onTask.java 67 ERROR_ MESSAGEEl stack",
                "a/InsecureDeserializationTask.java 67 ERROR_MESSAGE El stack"
            ),
            (6, 6)
        );
        assert_eq!(
            found("features/disallow- doctype", "features/disallow-doctype"),
            (2, 2)
        );
        assert_eq!(
            found("Content\u{2}Security-Policy", "Content-Security-Policy"),
            (1, 1)
        );
        assert_eq!(found("v 2 . 2 . 0 x", "v2.2.0 x"), (5, 5));
        assert_eq!(
            found("hashing de contraseñas", "hashing decontraseñas"),
            (1, 3)
        );
    }

    #[test]
    fn over_split_output_words_are_lost() {
        assert_eq!(found("contraseñas", "contra señas"), (0, 1));
        assert_eq!(found("feeling", "f eeling"), (0, 1));
        // Una pieza de una letra solo vale si es palabra («o», «y»…), nunca «f».
        assert_eq!(found("Usuario.fEscapar", "Usuario. f Escapar"), (0, 1));
        // Dos palabras normales a ambos lados de un salto de línea no se unen.
        assert_eq!(
            found(
                "de
contraseñas",
                "decontraseñas"
            ),
            (0, 2)
        );
    }

    #[test]
    fn strict_coverage_and_rescues_are_counted_apart() {
        let (r, _) = reference(
            &["la infor-
mación T Í T U L O usuario.Escapar a/b_
c.java"
                .to_string()],
            ALL,
        );
        let mut bag = Bag::default();
        bag.add_text("la información TÍTULO usuario. Escapar a/b_c.java");
        let c = coverage(&r, &mut bag);
        assert_eq!((c.found, c.expected), (12, 12));
        // «la» + «infor-»/«mación» (guion de corte): estrictos.
        assert_eq!(c.strict, 3);
        assert_eq!(
            c.rescued,
            Rescued {
                identifier: 2,
                tracking: 0,
                letters: 6,
                split: 1,
            }
        );
        assert!((c.strict_percent() - 25.0).abs() < 1e-9);
    }

    #[test]
    fn page_numbers_of_any_width_share_a_band_key() {
        assert_eq!(band_key("Título  9"), band_key("Título 100"));
        assert_eq!(band_key("12/05/2026"), "#/#/#");
    }

    #[test]
    fn repeated_bands_and_page_numbers_are_dropped_but_only_when_asked() {
        let pages: Vec<String> = ["uno", "dos", "tres", "cuatro"]
            .iter()
            .enumerate()
            .map(|(i, w)| format!("MANUAL TÉCNICO\r\nCuerpo {w}\r\n{}", i + 1))
            .collect();
        let (r, dropped) = reference(&pages, ALL);
        assert_eq!(r.len(), 4 * 2, "{r:?}");
        assert_eq!(dropped, 4 * 3);
        let (all, none) = reference(
            &pages,
            RefOptions {
                drop_bands: false,
                drop_list_markers: false,
            },
        );
        assert_eq!((all.len(), none), (4 * 5, 0));
    }

    #[test]
    fn hyphen_at_line_end_accepts_joined_or_hyphened_forms() {
        assert_eq!(
            found(
                "la infor-\r\nmación y end-\r\nto-end",
                "la información y end-to-end"
            ),
            (6, 6)
        );
    }

    #[test]
    fn leading_list_markers_are_dropped() {
        let (r, d) = reference(&["1. Uno\r\na) Dos\r\niv. Tres 2.".to_string()], ALL);
        assert_eq!(r.len(), 4);
        assert_eq!(d, 3);
    }
}
