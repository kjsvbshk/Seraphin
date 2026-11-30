//! DER mínimo: codificar los elementos del CMS y leer los campos del certificado que hacen falta.
//! Solo etiquetas de un byte (bastan para X.509 y CMS).

pub(crate) const SEQUENCE: u8 = 0x30;
pub(crate) const SET: u8 = 0x31;
pub(crate) const INTEGER: u8 = 0x02;
pub(crate) const BIT_STRING: u8 = 0x03;
pub(crate) const OCTET_STRING: u8 = 0x04;
pub(crate) const NULL: u8 = 0x05;
pub(crate) const OID: u8 = 0x06;
pub(crate) const BOOLEAN: u8 = 0x01;

/// Etiqueta contextual construida `[n]`.
pub(crate) const fn ctx(n: u8) -> u8 {
    0xA0 | n
}

/// `tag || longitud || contenido`.
pub(crate) fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let len = content.len();
    let mut out = Vec::with_capacity(content.len() + 6);
    out.push(tag);
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes = len.to_be_bytes();
        let skip = bytes.iter().take_while(|b| **b == 0).count();
        out.push(0x80 | (bytes.len() - skip) as u8);
        out.extend_from_slice(&bytes[skip..]);
    }
    out.extend_from_slice(content);
    out
}

/// Elemento construido a partir de sus hijos ya codificados.
pub(crate) fn cons(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    tlv(tag, &parts.concat())
}

/// `SET OF` en DER: los elementos ordenados por sus bytes codificados.
pub(crate) fn set_of(mut items: Vec<Vec<u8>>) -> Vec<u8> {
    items.sort();
    tlv(SET, &items.concat())
}

/// OID a partir de sus arcos (el primero 0–2, el segundo < 40).
pub(crate) fn oid(arcs: &[u64]) -> Vec<u8> {
    let mut body = Vec::with_capacity(arcs.len() * 2);
    let mut push = |v: u64| {
        let mut tmp = [0u8; 10];
        let mut i = tmp.len();
        let mut v = v;
        loop {
            i -= 1;
            tmp[i] = (v & 0x7f) as u8 | if i == tmp.len() - 1 { 0 } else { 0x80 };
            v >>= 7;
            if v == 0 {
                break;
            }
        }
        body.extend_from_slice(&tmp[i..]);
    };
    match arcs {
        [a, b, rest @ ..] => {
            push(a * 40 + b);
            for &r in rest {
                push(r);
            }
        }
        _ => debug_assert!(false, "OID con menos de dos arcos"),
    }
    tlv(OID, &body)
}

/// INTEGER a partir de un entero sin signo en big-endian.
pub(crate) fn uint(be: &[u8]) -> Vec<u8> {
    let skip = be.iter().take_while(|b| **b == 0).count();
    let trimmed = &be[skip.min(be.len().saturating_sub(1))..];
    if trimmed.first().is_some_and(|b| b & 0x80 != 0) {
        let mut c = Vec::with_capacity(trimmed.len() + 1);
        c.push(0);
        c.extend_from_slice(trimmed);
        tlv(INTEGER, &c)
    } else {
        tlv(INTEGER, trimmed)
    }
}

/// `AlgorithmIdentifier` sin parámetros o con `NULL`.
pub(crate) fn alg_id(arcs: &[u64], null_params: bool) -> Vec<u8> {
    if null_params {
        cons(SEQUENCE, &[&oid(arcs), &[NULL, 0]])
    } else {
        cons(SEQUENCE, &[&oid(arcs)])
    }
}

/// Un elemento leído.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tlv<'a> {
    pub tag: u8,
    pub content: &'a [u8],
    pub raw: &'a [u8],
}

/// Lee un elemento del principio de `input`; `None` si está mal formado o truncado.
pub(crate) fn read(input: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let tag = *input.first()?;
    let first = *input.get(1)? as usize;
    let (len, hdr) = if first < 0x80 {
        (first, 2usize)
    } else {
        let n = first & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for b in input.get(2..2 + n)? {
            len = (len << 8) | usize::from(*b);
        }
        (len, 2 + n)
    };
    let end = hdr.checked_add(len)?;
    let raw = input.get(..end)?;
    Some((
        Tlv {
            tag,
            content: &raw[hdr..],
            raw,
        },
        &input[end..],
    ))
}

/// Hijos de un elemento construido; `None` si alguno está mal formado.
pub(crate) fn children(content: &[u8]) -> Option<Vec<Tlv<'_>>> {
    let mut out = Vec::new();
    let mut rest = content;
    while !rest.is_empty() {
        let (t, r) = read(rest)?;
        out.push(t);
        rest = r;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oid_encodes_known_values() {
        // sha256 = 2.16.840.1.101.3.4.2.1
        assert_eq!(
            oid(&[2, 16, 840, 1, 101, 3, 4, 2, 1]),
            [
                0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01
            ]
        );
        // rsaEncryption = 1.2.840.113549.1.1.1
        assert_eq!(
            oid(&[1, 2, 840, 113549, 1, 1, 1]),
            [
                0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01
            ]
        );
    }

    #[test]
    fn long_lengths_and_roundtrip() {
        let big = vec![7u8; 300];
        let enc = tlv(OCTET_STRING, &big);
        assert_eq!(&enc[..4], &[0x04, 0x82, 0x01, 0x2C]);
        let (t, rest) = read(&enc).unwrap_or_else(|| panic!("lee"));
        assert!(rest.is_empty());
        assert_eq!(t.content, big.as_slice());
        assert!(read(&enc[..enc.len() - 1]).is_none(), "truncado");
    }

    #[test]
    fn uint_is_minimal_and_positive() {
        assert_eq!(uint(&[0, 0, 0x7f]), [0x02, 0x01, 0x7f]);
        assert_eq!(uint(&[0x80]), [0x02, 0x02, 0x00, 0x80]);
        assert_eq!(uint(&[0, 0]), [0x02, 0x01, 0x00]);
    }

    #[test]
    fn set_of_sorts() {
        let s = set_of(vec![vec![0x04, 0x01, 0x02], vec![0x04, 0x01, 0x01]]);
        assert_eq!(s, [0x31, 0x06, 0x04, 0x01, 0x01, 0x04, 0x01, 0x02]);
    }
}
