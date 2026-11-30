//! La actualización incremental: el original tal cual y, detrás, los objetos nuevos o cambiados
//! con su propia sección de referencias (tabla clásica o flujo, como la última del original) y
//! un `/Prev` a la anterior.
//!
//! Los objetos que se reescriben se leen de `qpdf --json` (números tal como están en el archivo,
//! nombres y cadenas ya descodificados) y se vuelven a escribir en sintaxis PDF; los de la
//! apariencia se construyen con lopdf en un documento aparte y se renumeran.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use lopdf::{Document, Object, ObjectId};
use serde_json::Value;
use sp_core::{ErrorCode, SpError, SpResult};

/// Cómo termina el original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum XrefKind {
    /// `xref` … `trailer` (también los híbridos, con `/XRefStm`).
    Table,
    /// Un flujo `/Type /XRef`.
    Stream,
}

/// Cuántos bytes del final se miran buscando `startxref`.
const TAIL: usize = 2048;

pub(crate) fn damaged() -> SpError {
    SpError::with_user_detail(
        ErrorCode::Unsupported,
        "El PDF tiene errores de estructura (está dañado): firmarlo así dejaría una firma que no se puede comprobar. Guárdalo de nuevo (por ejemplo con Comprimir u Organizar) y firma la copia.",
    )
}

/// La posición de la última sección de referencias y su clase.
///
/// # Errors
/// `Unsupported` ([`damaged`]) si el final no lleva un `startxref` que apunte a una sección.
pub(crate) fn last_section(bytes: &[u8]) -> SpResult<(usize, XrefKind)> {
    let tail_start = bytes.len().saturating_sub(TAIL);
    let tail = &bytes[tail_start..];
    let key = b"startxref";
    let at = tail
        .windows(key.len())
        .rposition(|w| w == key)
        .ok_or_else(damaged)?;
    let rest = &tail[at + key.len()..];
    let digits: Vec<u8> = rest
        .iter()
        .copied()
        .skip_while(u8::is_ascii_whitespace)
        .take_while(u8::is_ascii_digit)
        .collect();
    let offset: usize = std::str::from_utf8(&digits)
        .ok()
        .and_then(|d| d.parse().ok())
        .filter(|&o| o < bytes.len())
        .ok_or_else(damaged)?;
    let section = &bytes[offset..];
    let section = &section[section
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(0)..];
    if section.starts_with(b"xref") {
        return Ok((offset, XrefKind::Table));
    }
    // `N G obj` y, en su diccionario, `/Type /XRef`.
    let head = &section[..section.len().min(512)];
    let text = String::from_utf8_lossy(head);
    let mut words = text.split_ascii_whitespace();
    let is_object = words
        .next()
        .is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit()))
        && words
            .next()
            .is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit()))
        && words.next().is_some_and(|w| w.starts_with("obj"));
    let compact: String = text.split_ascii_whitespace().collect();
    if is_object && compact.contains("/Type/XRef") {
        Ok((offset, XrefKind::Stream))
    } else {
        Err(damaged())
    }
}

// --- Sintaxis PDF ------------------------------------------------------------------------------

fn unreadable_value() -> SpError {
    SpError::with_user_detail(
        ErrorCode::InvalidOutput,
        "No se pudo revisar la estructura del PDF: no se generó ninguna copia.",
    )
}

/// Un nombre PDF (`/…`) con los bytes que no son normales escritos `#xx`.
pub(crate) fn name(out: &mut Vec<u8>, raw: &[u8]) {
    out.push(b'/');
    for &b in raw {
        if (0x21..=0x7e).contains(&b) && !b"()<>[]{}/%#".contains(&b) {
            out.push(b);
        } else {
            out.extend_from_slice(format!("#{b:02X}").as_bytes());
        }
    }
}

/// Una cadena de texto: literal si es ASCII imprimible; si no, UTF-16BE con marca.
pub(crate) fn text_string(out: &mut Vec<u8>, text: &str) {
    if text.chars().all(|c| (' '..='~').contains(&c)) {
        out.push(b'(');
        for b in text.bytes() {
            if matches!(b, b'(' | b')' | b'\\') {
                out.push(b'\\');
            }
            out.push(b);
        }
        out.push(b')');
    } else {
        let mut hex = String::from("<FEFF");
        for unit in text.encode_utf16() {
            let _ = write!(hex, "{unit:04X}");
        }
        hex.push('>');
        out.extend_from_slice(hex.as_bytes());
    }
}

pub(crate) fn hex_string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'<');
    for b in bytes {
        out.extend_from_slice(format!("{b:02X}").as_bytes());
    }
    out.push(b'>');
}

/// Un real sin exponente y con punto (sigue siendo real al releerlo).
fn real(out: &mut Vec<u8>, value: f64) -> SpResult<()> {
    if !value.is_finite() {
        return Err(unreadable_value());
    }
    let mut text = format!("{value}");
    if !text.contains('.') {
        text.push_str(".0");
    }
    out.extend_from_slice(text.as_bytes());
    Ok(())
}

/// `«12 0 R»` → (12, 0).
pub(crate) fn reference(text: &str) -> Option<(u32, u16)> {
    let mut parts = text.split(' ');
    let number = parts.next()?.parse().ok()?;
    let generation = parts.next()?.parse().ok()?;
    (parts.next() == Some("R") && parts.next().is_none()).then_some((number, generation))
}

/// Un valor de `qpdf --json` (versión 2) en sintaxis PDF.
///
/// # Errors
/// `InvalidOutput` con lo que no se sabe escribir tal cual (nombres binarios, números raros).
pub(crate) fn json_value(out: &mut Vec<u8>, value: &Value) -> SpResult<()> {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.extend_from_slice(i.to_string().as_bytes());
            } else if let Some(u) = n.as_u64() {
                out.extend_from_slice(u.to_string().as_bytes());
            } else {
                real(out, n.as_f64().ok_or_else(unreadable_value)?)?;
            }
        }
        Value::String(s) => {
            if let Some((number, generation)) = reference(s) {
                out.extend_from_slice(format!("{number} {generation} R").as_bytes());
            } else if let Some(raw) = s.strip_prefix('/') {
                name(out, raw.as_bytes());
            } else if let Some(text) = s.strip_prefix("u:") {
                text_string(out, text);
            } else if let Some(hex) = s.strip_prefix("b:") {
                let bytes = (0..hex.len() / 2)
                    .map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2).unwrap_or("zz"), 16))
                    .collect::<Result<Vec<u8>, _>>()
                    .map_err(|_| unreadable_value())?;
                if hex.len() % 2 != 0 {
                    return Err(unreadable_value());
                }
                hex_string(out, &bytes);
            } else {
                return Err(unreadable_value());
            }
        }
        Value::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                json_value(out, item)?;
            }
            out.push(b']');
        }
        Value::Object(map) => {
            out.extend_from_slice(b"<<");
            for (key, item) in map {
                let raw = key.strip_prefix('/').ok_or_else(unreadable_value)?;
                out.push(b' ');
                name(out, raw.as_bytes());
                out.push(b' ');
                json_value(out, item)?;
            }
            out.extend_from_slice(b" >>");
        }
    }
    Ok(())
}

/// Un objeto de lopdf, con sus referencias renumeradas por `number`.
pub(crate) fn lopdf_value(
    out: &mut Vec<u8>,
    value: &Object,
    number: &dyn Fn(ObjectId) -> SpResult<u32>,
) -> SpResult<()> {
    match value {
        Object::Null => out.extend_from_slice(b"null"),
        Object::Boolean(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Object::Integer(i) => out.extend_from_slice(i.to_string().as_bytes()),
        Object::Real(r) => real(out, f64::from(*r))?,
        Object::Name(raw) => name(out, raw),
        Object::String(bytes, _) => hex_string(out, bytes),
        Object::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                lopdf_value(out, item, number)?;
            }
            out.push(b']');
        }
        Object::Dictionary(dict) => {
            out.extend_from_slice(b"<<");
            for (key, item) in dict {
                out.push(b' ');
                name(out, key);
                out.push(b' ');
                lopdf_value(out, item, number)?;
            }
            out.extend_from_slice(b" >>");
        }
        Object::Reference(id) => {
            out.extend_from_slice(format!("{} 0 R", number(*id)?).as_bytes());
        }
        Object::Stream(_) => return Err(unreadable_value()),
    }
    Ok(())
}

// --- La sección --------------------------------------------------------------------------------

/// El archivo de salida mientras se escribe: el original y lo que se le añade.
pub(crate) struct Update {
    pub bytes: Vec<u8>,
    /// Número, generación y posición de cada objeto escrito.
    entries: Vec<(u32, u16, usize)>,
}

impl Update {
    /// Empieza con `original` tal cual (más un salto de línea si no acaba en uno).
    pub fn new(original: Vec<u8>) -> Self {
        let mut bytes = original;
        if !matches!(bytes.last(), Some(b'\n' | b'\r')) {
            bytes.push(b'\n');
        }
        Self {
            bytes,
            entries: Vec::new(),
        }
    }

    /// Escribe `N G obj body endobj` y devuelve dónde empieza `body`.
    pub fn object(&mut self, number: u32, generation: u16, body: &[u8]) -> usize {
        self.entries.push((number, generation, self.bytes.len()));
        self.bytes
            .extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
        let start = self.bytes.len();
        self.bytes.extend_from_slice(body);
        self.bytes.extend_from_slice(b"\nendobj\n");
        start
    }

    /// Un flujo: `dict` sin `/Length` ni `>>` final (empieza por `<<`).
    pub fn stream(&mut self, number: u32, dict: &[u8], data: &[u8]) {
        let mut body = dict.to_vec();
        body.extend_from_slice(format!(" /Length {} >>\nstream\n", data.len()).as_bytes());
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.object(number, 0, &body);
    }

    /// Los objetos de `doc` (la apariencia) con los números de `numbers`.
    pub fn lopdf_objects(
        &mut self,
        doc: &Document,
        numbers: &BTreeMap<ObjectId, u32>,
    ) -> SpResult<()> {
        let number = |id: ObjectId| numbers.get(&id).copied().ok_or_else(unreadable_value);
        for (id, object) in &doc.objects {
            let n = number(*id)?;
            match object {
                Object::Stream(stream) => {
                    let mut dict = Vec::new();
                    let mut plain = stream.dict.clone();
                    plain.remove(b"Length");
                    lopdf_value(&mut dict, &Object::Dictionary(plain), &number)?;
                    // Sin el `>>` final: lo pone `stream` tras `/Length`.
                    dict.truncate(dict.len().saturating_sub(3));
                    self.stream(n, &dict, &stream.content);
                }
                other => {
                    let mut body = Vec::new();
                    lopdf_value(&mut body, other, &number)?;
                    self.object(n, 0, &body);
                }
            }
        }
        Ok(())
    }

    /// Cierra con la sección de referencias (`kind`), su `/Prev` y `trailer` (las claves que se
    /// repiten: `/Root`, `/Info`, `/ID`, ya escritas). `next` es el primer número libre (el del
    /// flujo de referencias, si lo hay).
    pub fn finish(mut self, kind: XrefKind, prev: usize, next: u32, trailer: &[u8]) -> Vec<u8> {
        let size;
        let start = self.bytes.len();
        match kind {
            XrefKind::Table => {
                self.entries.sort_unstable();
                size = self
                    .entries
                    .iter()
                    .map(|e| e.0 + 1)
                    .max()
                    .unwrap_or(0)
                    .max(next);
                // Con la entrada libre del objeto 0, como cualquier tabla.
                self.bytes
                    .extend_from_slice(b"xref\n0 1\n0000000000 65535 f \n");
                for run in runs(&self.entries) {
                    self.bytes
                        .extend_from_slice(format!("{} {}\n", run[0].0, run.len()).as_bytes());
                    for (_, generation, at) in run {
                        self.bytes
                            .extend_from_slice(format!("{at:010} {generation:05} n \n").as_bytes());
                    }
                }
                self.bytes
                    .extend_from_slice(format!("trailer\n<< /Size {size} /Prev {prev}").as_bytes());
                self.bytes.extend_from_slice(trailer);
                self.bytes.extend_from_slice(b" >>\n");
            }
            XrefKind::Stream => {
                self.entries.push((next, 0, start));
                self.entries.sort_unstable();
                size = self
                    .entries
                    .iter()
                    .map(|e| e.0 + 1)
                    .max()
                    .unwrap_or(0)
                    .max(next + 1);
                let mut index = String::new();
                let mut data = Vec::new();
                for run in runs(&self.entries) {
                    let _ = write!(index, "{} {} ", run[0].0, run.len());
                    for (_, generation, at) in run {
                        data.push(1);
                        // Las salidas no pasan de 4 GiB (el original se lee con un tope).
                        data.extend_from_slice(
                            &u32::try_from(*at).unwrap_or(u32::MAX).to_be_bytes(),
                        );
                        data.extend_from_slice(&generation.to_be_bytes());
                    }
                }
                let mut dict = format!(
                    "<< /Type /XRef /Size {size} /W [1 4 2] /Index [{}] /Prev {prev}",
                    index.trim_end()
                )
                .into_bytes();
                dict.extend_from_slice(trailer);
                let mut body = dict;
                body.extend_from_slice(format!(" /Length {} >>\nstream\n", data.len()).as_bytes());
                body.extend_from_slice(&data);
                body.extend_from_slice(b"\nendstream");
                self.bytes
                    .extend_from_slice(format!("{next} 0 obj\n").as_bytes());
                self.bytes.extend_from_slice(&body);
                self.bytes.extend_from_slice(b"\nendobj\n");
            }
        }
        self.bytes
            .extend_from_slice(format!("startxref\n{start}\n%%EOF\n").as_bytes());
        self.bytes
    }
}

/// Las entradas (ordenadas) en tramos de números seguidos.
fn runs(entries: &[(u32, u16, usize)]) -> Vec<&[(u32, u16, usize)]> {
    let mut found = Vec::new();
    let mut begin = 0;
    for i in 1..=entries.len() {
        if i == entries.len() || entries[i].0 != entries[i - 1].0 + 1 {
            found.push(&entries[begin..i]);
            begin = i;
        }
    }
    found
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    fn pdf(value: &Value) -> String {
        let mut out = Vec::new();
        json_value(&mut out, value).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn writes_qpdf_json_back_as_pdf() {
        assert_eq!(
            pdf(
                &json!({"/A": "/x y#", "/B": [1, 2.5, 1.0, -0.5], "/C": "3 0 R", "/D": "u:a(b)\\"})
            ),
            r"<< /A /x#20y#23 /B [1 2.5 1.0 -0.5] /C 3 0 R /D (a\(b\)\\) >>"
        );
        assert_eq!(pdf(&json!("u:é")), "<FEFF00E9>");
        assert_eq!(pdf(&json!("b:00ff")), "<00FF>");
        assert_eq!(pdf(&json!(595.27559)), "595.27559");
        assert!(json_value(&mut Vec::new(), &json!("n:/x")).is_err());
        assert!(json_value(&mut Vec::new(), &json!("b:0")).is_err());
    }

    #[test]
    fn finds_the_last_section() {
        let table = b"%PDF-1.4\nxref\n0 1\n0000000000 65535 f \ntrailer<<>>\nstartxref\n9\n%%EOF\n";
        assert_eq!(last_section(table).unwrap(), (9, XrefKind::Table));
        let stream = b"%PDF-1.5\n7 0 obj\n<< /Type /XRef /Size 8 >>\nstream\nendstream\nendobj\nstartxref\n9\n%%EOF";
        assert_eq!(last_section(stream).unwrap(), (9, XrefKind::Stream));
        for bad in [
            &b"%PDF-1.4\nstartxref\n999\n%%EOF"[..],
            b"%PDF-1.4\nstartxref\n2\n%%EOF",
            b"%PDF-1.4 nada",
        ] {
            assert!(last_section(bad).is_err());
        }
    }

    #[test]
    fn groups_consecutive_numbers() {
        let entries = [(3, 0, 0), (4, 0, 0), (7, 0, 0), (8, 0, 0), (10, 0, 0)];
        let lengths: Vec<usize> = runs(&entries).iter().map(|r| r.len()).collect();
        assert_eq!(lengths, [2, 2, 1]);
    }
}
