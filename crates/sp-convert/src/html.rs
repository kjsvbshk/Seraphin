//! Detección de contenido HTML por los primeros bytes (independiente de la extensión).

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Lectura máxima al decidir si un contenido es HTML (LibreOffice mira ~4 KB).
const HTML_SNIFF_LEN: usize = 4096;

/// Primeros bytes del archivo para [`looks_like_html`].
pub fn html_head(path: &Path) -> Vec<u8> {
    let mut head = Vec::new();
    if let Ok(f) = File::open(path) {
        let _ = f.take(HTML_SNIFF_LEN as u64).read_to_end(&mut head);
    }
    head
}

/// ¿Importaría LibreOffice este contenido como HTML? Se omiten el BOM (UTF-8/UTF-16) y los
/// espacios; los contenedores binarios (ZIP, CFB, PDF) y RTF no cuentan. Es HTML si lo primero es
/// `<`, incluido `<?xml`: LibreOffice importa como HTML un `<?xml …?>` seguido de HTML/XHTML (con o
/// sin espacio de nombres o DOCTYPE) y descarga sus `<link rel=stylesheet>` remotos.
pub fn looks_like_html(head: &[u8]) -> bool {
    let head = &head[..head.len().min(HTML_SNIFF_LEN)];
    let text = if head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        let be = head[0] == 0xFE;
        let units: Vec<u16> = head[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if be {
                    u16::from_be_bytes(*c)
                } else {
                    u16::from_le_bytes(*c)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        let body = head.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(head);
        if body.starts_with(b"PK\x03\x04")
            || body.starts_with(&[0xD0, 0xCF, 0x11, 0xE0])
            || body.starts_with(b"%PDF")
        {
            return false;
        }
        String::from_utf8_lossy(body).into_owned()
    };
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if text.starts_with("{\\rtf") {
        return false;
    }
    text.starts_with('<')
}

#[cfg(test)]
mod html_tests {
    use super::looks_like_html;

    fn utf16(s: &str, bom: [u8; 2], be: bool) -> Vec<u8> {
        let mut v = bom.to_vec();
        for u in s.encode_utf16() {
            v.extend(if be { u.to_be_bytes() } else { u.to_le_bytes() });
        }
        v
    }

    #[test]
    fn detects_html_like_libreoffice() {
        assert!(looks_like_html(b"<html><body>x"));
        assert!(looks_like_html(
            b"<p>hola<link rel=stylesheet href=http://x/y.css>"
        ));
        assert!(looks_like_html(
            b"<link rel=stylesheet href=http://x/y.css>"
        ));
        assert!(looks_like_html(b"  \r\n\t <!DOCTYPE html>"));
        assert!(looks_like_html(b"\xEF\xBB\xBF\n<html>"));
        assert!(looks_like_html(b"<!-- nota --><html>"));
        let mut long = b"<!--".to_vec();
        long.extend(vec![b'a'; 1500]);
        long.extend(b"--><html>");
        assert!(looks_like_html(&long));
        assert!(looks_like_html(&utf16("<p>x", [0xFF, 0xFE], false)));
        assert!(looks_like_html(&utf16(" <p>x", [0xFE, 0xFF], true)));
        // `<?xml` no es una excepción: LibreOffice importa XHTML como HTML.
        assert!(looks_like_html(
            b"<?xml version=\"1.0\"?><office:document/>"
        ));
        assert!(looks_like_html(b"<?XML version=\"1.0\"?>"));
        assert!(looks_like_html(
            b"<?xml version=\"1.0\"?><html xmlns=\"http://www.w3.org/1999/xhtml\">"
        ));
        assert!(looks_like_html(
            b"<?xml?>
<p>x<link rel=stylesheet>"
        ));
        assert!(looks_like_html(&utf16("<?xml?><p>x", [0xFF, 0xFE], false)));
    }

    #[test]
    fn rejects_other_formats() {
        assert!(!looks_like_html(b"{\\rtf1\\ansi <p>x <link>}"));
        assert!(!looks_like_html(b"  {\\rtf1 hola}"));
        assert!(!looks_like_html(b"PK\x03\x04<html>"));
        assert!(!looks_like_html(&[
            0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, b'<'
        ]));
        assert!(!looks_like_html(b"%PDF-1.7 <html>"));
        assert!(!looks_like_html(b"texto normal <html>"));
        assert!(!looks_like_html(b""));
        assert!(!looks_like_html(&utf16("hola <p>", [0xFF, 0xFE], false)));
    }
}
