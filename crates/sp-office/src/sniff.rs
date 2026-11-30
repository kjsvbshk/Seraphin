//! Inspección superficial de la entrada para dar un error útil cuando LibreOffice falla sin
//! decir por qué (siempre «source file could not be loaded», código 1).

use sp_convert::Format;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const ZIP_MAGIC: [u8; 2] = *b"PK";
/// Tope de lectura al buscar `EncryptedPackage` (el directorio CFB suele estar al final).
const MAX_SCAN: u64 = 256 * 1024 * 1024;

fn is_ooxml(f: Format) -> bool {
    matches!(f, Format::Docx | Format::Xlsx | Format::Pptx)
}

fn is_odf(f: Format) -> bool {
    matches!(f, Format::Odt | Format::Ods | Format::Odp)
}

fn is_legacy(f: Format) -> bool {
    matches!(f, Format::Doc | Format::Xls | Format::Ppt)
}

fn header(path: &Path) -> Option<[u8; 8]> {
    let mut h = [0u8; 8];
    File::open(path).ok()?.read_exact(&mut h).ok()?;
    Some(h)
}

/// Bytes que se miran al principio (PDF linealizados) y al final de un PDF buscando `/Encrypt`.
const PDF_SCAN: u64 = 1 << 20;

/// ¿El PDF está cifrado (con contraseña de apertura o solo de permisos)? El diccionario de
/// trailer, o el del flujo de referencias cruzadas, van sin comprimir y llevan `/Encrypt`. Un
/// archivo ilegible cuenta como no cifrado (lo dirá el motor).
fn pdf_encrypted(path: &Path) -> bool {
    let read = |from: SeekFrom| -> std::io::Result<Vec<u8>> {
        let mut f = File::open(path)?;
        f.seek(from)?;
        let mut buf = Vec::new();
        f.take(PDF_SCAN).read_to_end(&mut buf)?;
        Ok(buf)
    };
    let len = std::fs::metadata(path).map_or(0, |m| m.len());
    let mut parts = vec![SeekFrom::Start(0)];
    if len > PDF_SCAN {
        parts.push(SeekFrom::Start(len - PDF_SCAN));
    }
    parts
        .into_iter()
        .any(|p| read(p).is_ok_and(|b| has_encrypt_entry(&b)))
}

/// `/Encrypt` seguido de un diccionario o de una referencia indirecta (`n g R`).
fn has_encrypt_entry(bytes: &[u8]) -> bool {
    const KEY: &[u8] = b"/Encrypt";
    bytes
        .windows(KEY.len())
        .enumerate()
        .filter(|(_, w)| *w == KEY)
        .any(|(i, _)| is_dict_or_reference(&bytes[i + KEY.len()..]))
}

fn is_dict_or_reference(rest: &[u8]) -> bool {
    let rest = rest.trim_ascii_start();
    if rest.starts_with(b"<<") {
        return true;
    }
    let number = |b: &[u8]| -> Option<usize> {
        let n = b.iter().take_while(|c| c.is_ascii_digit()).count();
        (n > 0 && b.get(n).is_some_and(u8::is_ascii_whitespace)).then_some(n)
    };
    let Some(n) = number(rest) else { return false };
    let rest = rest[n..].trim_ascii_start();
    number(rest).is_some_and(|n| rest[n..].trim_ascii_start().starts_with(b"R"))
}

/// ¿Está cifrado con contraseña de apertura? Cubre PDF (ver [`pdf_encrypted`]), OOXML cifrado (contenedor CFB con
/// `EncryptedPackage`), ODF cifrado (`manifest:encryption-data`) y los binarios antiguos:
/// `.doc` (`FibBase.fEncrypted`), `.xls` (registro `FILEPASS`) y `.ppt` (`EncryptedSummary`).
pub(crate) fn is_encrypted(path: &Path, format: Format) -> bool {
    if format == Format::Pdf {
        return pdf_encrypted(path);
    }
    if is_ooxml(format) {
        return header(path).is_some_and(|h| h == CFB_MAGIC) && cfb_has_encrypted_package(path);
    }
    if is_odf(format) {
        return odf_manifest(path).is_some_and(|m| m.contains("encryption-data"));
    }
    if is_legacy(format) {
        return header(path).is_some_and(|h| h == CFB_MAGIC) && legacy_encrypted(path);
    }
    false
}

/// `FibBase` (12 primeros bytes de `WordDocument`): bit `fEncrypted` del campo de 16 bits en el
/// desplazamiento 0x0A ([MS-DOC] 2.5.2).
const FIB_ENCRYPTED: u16 = 0x0100;
/// Registro BIFF `FILEPASS` ([MS-XLS] 2.4.117) y fin de la subcorriente de libro (`EOF`).
const BIFF_FILEPASS: u16 = 0x002F;
const BIFF_EOF: u16 = 0x000A;
/// Cuántos registros BIFF se miran como mucho (`FILEPASS` va justo tras `BOF`).
const MAX_BIFF_RECORDS: usize = 4096;

/// `CurrentUserAtom.headerToken` ([MS-PPT] 2.3.2): u32 LE en el desplazamiento 12 del flujo
/// `Current User`; `0xF3D1C4DF` indica documento cifrado y `0xE391C05F` no cifrado.
const PPT_TOKEN_ENCRYPTED: u32 = 0xF3D1_C4DF;
const PPT_TOKEN_PLAIN: u32 = 0xE391_C05F;

/// `.doc`/`.xls`/`.ppt` (CFB) cifrados. Un contenedor ilegible cuenta como no cifrado (lo dirá
/// el motor). También reconoce un OOXML cifrado con extensión antigua (`EncryptionInfo`).
fn legacy_encrypted(path: &Path) -> bool {
    let Ok(mut cf) = cfb::open(path) else {
        return false;
    };
    if cf.exists("/EncryptionInfo") || cf.exists("/EncryptedPackage") {
        return true;
    }
    // Señal primaria de PowerPoint 97-2003: `headerToken` del `CurrentUserAtom`.
    if cf.exists("/Current User") {
        let mut head = [0u8; 16];
        if cf
            .open_stream("/Current User")
            .and_then(|mut s| s.read_exact(&mut head))
            .is_ok()
        {
            let token = u32::from_le_bytes([head[12], head[13], head[14], head[15]]);
            if token == PPT_TOKEN_ENCRYPTED {
                return true;
            }
            if token == PPT_TOKEN_PLAIN {
                return false;
            }
        }
    }
    // Segunda señal: PowerPoint cifrado guarda el resumen en este flujo ([MS-PPT] 2.3.6).
    if cf.exists("/EncryptedSummary") {
        return true;
    }
    if cf.exists("/WordDocument") {
        let mut fib = [0u8; 12];
        return cf
            .open_stream("/WordDocument")
            .and_then(|mut s| s.read_exact(&mut fib))
            .is_ok()
            && u16::from_le_bytes([fib[10], fib[11]]) & FIB_ENCRYPTED != 0;
    }
    for name in ["/Workbook", "/Book"] {
        if cf.exists(name) {
            return cf.open_stream(name).is_ok_and(biff_has_filepass);
        }
    }
    false
}

/// Recorre los registros de la subcorriente global del libro buscando `FILEPASS`.
fn biff_has_filepass(mut stream: impl Read) -> bool {
    let mut head = [0u8; 4];
    for _ in 0..MAX_BIFF_RECORDS {
        if stream.read_exact(&mut head).is_err() {
            return false;
        }
        let kind = u16::from_le_bytes([head[0], head[1]]);
        let len = u64::from(u16::from_le_bytes([head[2], head[3]]));
        match kind {
            BIFF_FILEPASS => return true,
            BIFF_EOF => return false,
            _ => {
                if std::io::copy(&mut stream.by_ref().take(len), &mut std::io::sink()).ok()
                    != Some(len)
                {
                    return false;
                }
            }
        }
    }
    false
}

/// ¿El contenedor está claramente roto (no es ZIP legible ni CFB)? Solo OOXML y ODF.
pub(crate) fn is_corrupt(path: &Path, format: Format) -> bool {
    if !is_ooxml(format) && !is_odf(format) {
        return false;
    }
    let Some(h) = header(path) else { return true };
    if h == CFB_MAGIC {
        return false;
    }
    if h[..2] != ZIP_MAGIC {
        return true;
    }
    File::open(path)
        .ok()
        .and_then(|f| zip::ZipArchive::new(f).ok())
        .is_none()
}

/// Busca «EncryptedPackage» en UTF-16LE (nombre del stream en el directorio CFB).
fn cfb_has_encrypted_package(path: &Path) -> bool {
    let needle: Vec<u8> = "EncryptedPackage"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut tail: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let Ok(n) = f.read(&mut buf) else {
            return false;
        };
        if n == 0 {
            return false;
        }
        total += n as u64;
        let mut window = std::mem::take(&mut tail);
        window.extend_from_slice(&buf[..n]);
        if window.windows(needle.len()).any(|w| w == needle) {
            return true;
        }
        if total > MAX_SCAN {
            return false;
        }
        let keep = needle.len() - 1;
        tail = window[window.len().saturating_sub(keep)..].to_vec();
    }
}

fn odf_manifest(path: &Path) -> Option<String> {
    let mut zip = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut entry = zip.by_name("META-INF/manifest.xml").ok()?;
    let mut s = String::new();
    // Un manifiesto legítimo es pequeño; se limita por seguridad.
    entry.by_ref().take(4 << 20).read_to_string(&mut s).ok()?;
    Some(s)
}

/// Juego de caracteres para el filtro «Text (encoded)» de LibreOffice: UTF-16 con BOM
/// (`UNICODE`), UTF-8 (`UTF8`) o, si no es UTF-8 válido, Windows-1252 (`MS_1252`).
pub(crate) fn text_charset(path: &Path) -> &'static str {
    let mut buf = Vec::new();
    if let Ok(f) = File::open(path) {
        let _ = f.take(64 * 1024).read_to_end(&mut buf);
    }
    if buf.starts_with(&[0xFF, 0xFE]) || buf.starts_with(&[0xFE, 0xFF]) {
        return "UNICODE";
    }
    match std::str::from_utf8(&buf) {
        Ok(_) => "UTF8",
        Err(e) if e.error_len().is_none() => "UTF8",
        Err(_) => "MS_1252",
    }
}

/// Separador y juego de caracteres de un CSV a partir de sus primeros 64 KiB / 5 líneas.
/// Separador: el más frecuente entre `,` `;` y tabulador fuera de comillas (por defecto `,`).
/// Juego de caracteres: UTF-8 (76) si es UTF-8 válido; si no, Windows-1252 (1), que es lo que
/// guarda Excel en español.
pub(crate) fn csv_params(path: &Path) -> (u8, u8) {
    let mut buf = Vec::new();
    if let Ok(f) = File::open(path) {
        let _ = f.take(64 * 1024).read_to_end(&mut buf);
    }
    let utf8 = match std::str::from_utf8(&buf) {
        Ok(_) => true,
        // Un carácter multibyte cortado por el límite de lectura no cuenta como inválido.
        Err(e) => e.error_len().is_none(),
    };
    let charset = if utf8 { 76 } else { 1 };
    let (mut comma, mut semi, mut tab) = (0usize, 0usize, 0usize);
    let (mut in_quotes, mut lines) = (false, 0);
    for &b in &buf {
        match b {
            b'"' => in_quotes = !in_quotes,
            b'\n' if !in_quotes => {
                lines += 1;
                if lines >= 5 {
                    break;
                }
            }
            b',' if !in_quotes => comma += 1,
            b';' if !in_quotes => semi += 1,
            b'\t' if !in_quotes => tab += 1,
            _ => {}
        }
    }
    let sep = if semi > comma && semi >= tab {
        b';'
    } else if tab > comma && tab > semi {
        b'\t'
    } else {
        b','
    };
    (sep, charset)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;

    fn cfb_with(path: &Path, streams: &[(&str, &[u8])]) {
        let mut cf = cfb::create(path).unwrap();
        for (name, data) in streams {
            cf.create_stream(name).unwrap().write_all(data).unwrap();
        }
        cf.flush().unwrap();
    }

    fn fib(encrypted: bool) -> Vec<u8> {
        let mut v = vec![0u8; 4096];
        v[0..2].copy_from_slice(&0xA5ECu16.to_le_bytes());
        let flags: u16 = if encrypted { FIB_ENCRYPTED } else { 0 };
        v[10..12].copy_from_slice(&flags.to_le_bytes());
        v
    }

    fn biff(records: &[(u16, &[u8])]) -> Vec<u8> {
        let mut v = Vec::new();
        for (kind, data) in records {
            v.extend(kind.to_le_bytes());
            v.extend(u16::try_from(data.len()).unwrap().to_le_bytes());
            v.extend_from_slice(data);
        }
        v.resize(v.len().max(4096), 0);
        v
    }

    const BOF: u16 = 0x0809;

    #[test]
    fn legacy_doc_xls_ppt_encryption_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().join("cifrado.doc");
        cfb_with(&doc, &[("/WordDocument", &fib(true))]);
        assert!(is_encrypted(&doc, Format::Doc));
        let plain_doc = dir.path().join("normal.doc");
        cfb_with(&plain_doc, &[("/WordDocument", &fib(false))]);
        assert!(!is_encrypted(&plain_doc, Format::Doc));

        let xls = dir.path().join("cifrado.xls");
        let wb = biff(&[
            (BOF, &[0u8; 16]),
            (0x00E1, &[0u8; 2]),
            (BIFF_FILEPASS, &[0u8; 54]),
        ]);
        cfb_with(&xls, &[("/Workbook", &wb)]);
        assert!(is_encrypted(&xls, Format::Xls));
        let plain_xls = dir.path().join("normal.xls");
        let wb = biff(&[
            (BOF, &[0u8; 16]),
            (BIFF_EOF, &[]),
            (BIFF_FILEPASS, &[0u8; 4]),
        ]);
        cfb_with(&plain_xls, &[("/Workbook", &wb)]);
        assert!(
            !is_encrypted(&plain_xls, Format::Xls),
            "FILEPASS tras EOF no cuenta"
        );

        let ppt = dir.path().join("cifrado.ppt");
        cfb_with(
            &ppt,
            &[
                ("/PowerPoint Document", &[0u8; 64]),
                ("/EncryptedSummary", &[0u8; 64]),
            ],
        );
        assert!(is_encrypted(&ppt, Format::Ppt));

        // OOXML cifrado renombrado a .doc.
        let renamed = dir.path().join("ooxml.doc");
        cfb_with(
            &renamed,
            &[
                ("/EncryptionInfo", &[0u8; 64]),
                ("/EncryptedPackage", &[0u8; 64]),
            ],
        );
        assert!(is_encrypted(&renamed, Format::Doc));
    }

    fn current_user(token: u32) -> Vec<u8> {
        let mut v = vec![0u8; 64];
        v[8..12].copy_from_slice(&20u32.to_le_bytes());
        v[12..16].copy_from_slice(&token.to_le_bytes());
        v
    }

    #[test]
    fn ppt_current_user_header_token_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let enc = dir.path().join("enc.ppt");
        cfb_with(
            &enc,
            &[
                ("/PowerPoint Document", &[0u8; 64]),
                ("/Current User", &current_user(PPT_TOKEN_ENCRYPTED)),
            ],
        );
        assert!(is_encrypted(&enc, Format::Ppt));
        let plain = dir.path().join("plain.ppt");
        cfb_with(
            &plain,
            &[
                ("/PowerPoint Document", &[0u8; 64]),
                ("/Current User", &current_user(PPT_TOKEN_PLAIN)),
            ],
        );
        assert!(!is_encrypted(&plain, Format::Ppt));
    }

    #[test]
    fn real_legacy_fixtures_are_not_encrypted() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/office");
        for (name, f) in [
            ("muestra.doc", Format::Doc),
            ("muestra.xls", Format::Xls),
            ("muestra.ppt", Format::Ppt),
        ] {
            assert!(!is_encrypted(&fixtures.join(name), f), "{name}");
        }
    }

    #[test]
    fn pdf_encryption_is_read_from_the_trailer() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        assert!(is_encrypted(
            &fixtures.join("protegido-123.pdf"),
            Format::Pdf
        ));
        assert!(!is_encrypted(&fixtures.join("escaneado.pdf"), Format::Pdf));

        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, body: &[u8]| {
            let p = dir.path().join(name);
            std::fs::write(&p, body).unwrap();
            p
        };
        // Trailer al final de un archivo grande, y diccionario directo.
        let mut big = b"%PDF-1.7
"
        .to_vec();
        big.resize(3 << 20, b' ');
        big.extend_from_slice(
            b"trailer
<</Size 9/Encrypt 7 0 R>>
%%EOF",
        );
        assert!(is_encrypted(&file("final.pdf", &big), Format::Pdf));
        let direct = b"%PDF-1.4
trailer << /Encrypt << /Filter /Standard >> >>";
        assert!(is_encrypted(&file("directo.pdf", direct), Format::Pdf));
        // Ni `/EncryptMetadata` ni la palabra en un texto cuentan.
        let plain = b"%PDF-1.4
<< /EncryptMetadata false >> (usa /Encrypt para cifrar)";
        assert!(!is_encrypted(&file("normal.pdf", plain), Format::Pdf));
    }

    #[test]
    fn garbage_is_not_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.doc");
        let mut bytes = CFB_MAGIC.to_vec();
        bytes.extend([0u8; 600]);
        std::fs::write(&p, bytes).unwrap();
        assert!(!is_encrypted(&p, Format::Doc));
        let wb = biff(&[(BOF, &[0u8; 16]), (0x1234, &[0u8; 2000])]);
        assert!(!biff_has_filepass(&wb[..100]), "registro truncado");
    }
}
