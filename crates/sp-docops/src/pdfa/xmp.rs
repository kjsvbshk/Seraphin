//! Los metadatos XMP con la identificación PDF/A-2b, y el diccionario Info, que tiene que decir lo
//! mismo. Se rehacen los dos desde Info: el XMP del original puede traer propiedades de esquemas
//! que PDF/A obligaría a describir, y un XMP nuevo solo lleva propiedades de esquemas predefinidos.

use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

use lopdf::{Dictionary, Document, Object};

/// Un instante con su desfase respecto a UTC en minutos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
    offset: i16,
}

impl Stamp {
    /// Ahora, en UTC.
    pub fn now() -> Self {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self::from_unix(secs)
    }

    pub fn from_unix(secs: u64) -> Self {
        let days = i64::try_from(secs / 86_400).unwrap_or(0);
        let rest = secs % 86_400;
        // Días desde 1970 a fecha civil (Howard Hinnant).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        let small = |v: i64| u8::try_from(v).unwrap_or(0);
        let rest = i64::try_from(rest).unwrap_or(0);
        Self {
            year: u16::try_from(year).unwrap_or(1970),
            month: small(month),
            day: small(day),
            hour: small(rest / 3600),
            minute: small(rest / 60 % 60),
            second: small(rest % 60),
            offset: 0,
        }
    }

    /// La hora local de `secs` (UTC) con un desfase de `offset` minutos.
    pub fn local(secs: u64, offset: i16) -> Self {
        let shift = i64::from(offset) * 60;
        let local = i64::try_from(secs).unwrap_or(0).saturating_add(shift);
        let mut stamp = Self::from_unix(u64::try_from(local).unwrap_or(0));
        stamp.offset = offset;
        stamp
    }

    /// Para leerla: `29/11/2026 15:03 (UTC+01:00)`.
    pub fn shown(&self) -> String {
        let o = self.offset.unsigned_abs();
        let sign = if self.offset < 0 { '-' } else { '+' };
        format!(
            "{:02}/{:02}/{:04} {:02}:{:02} (UTC{sign}{:02}:{:02})",
            self.day,
            self.month,
            self.year,
            self.hour,
            self.minute,
            o / 60,
            o % 60
        )
    }

    /// Una fecha PDF (`D:AAAAMMDDHHmmSSOHH'mm'`, con las partes finales opcionales). Sin zona
    /// horaria se toma como UTC. `None` si no es una fecha válida.
    pub fn parse_pdf(text: &str) -> Option<Self> {
        let t = text.trim().strip_prefix("D:").unwrap_or(text.trim());
        let digits_len = t.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len % 2 != 0 || !(4..=14).contains(&digits_len) {
            return None;
        }
        let number = &t[..digits_len];
        let field = |range: std::ops::Range<usize>, default: u16| -> Option<u16> {
            number.get(range).map_or(Some(default), |s| s.parse().ok())
        };
        let year = field(0..4, 0)?;
        let month = field(4..6, 1)?;
        let day = field(6..8, 1)?;
        let hour = field(8..10, 0)?;
        let minute = field(10..12, 0)?;
        let second = field(12..14, 0)?;
        let zone = &t[digits_len..];
        let offset = match zone.as_bytes().first() {
            None | Some(b'Z') => {
                if zone.len() > 1 && !zone[1..].trim_matches(['0', '\'']).is_empty() {
                    return None;
                }
                0
            }
            Some(&sign @ (b'+' | b'-')) => {
                let parts: Vec<&str> = zone[1..].split('\'').filter(|p| !p.is_empty()).collect();
                let hours: i16 = parts.first()?.parse().ok()?;
                let minutes: i16 = match parts.get(1) {
                    Some(m) => m.parse().ok()?,
                    None => 0,
                };
                if parts.len() > 2 || hours > 23 || minutes > 59 {
                    return None;
                }
                let total = hours * 60 + minutes;
                if sign == b'-' { -total } else { total }
            }
            Some(_) => return None,
        };
        let stamp = Self {
            year,
            month: u8::try_from(month).ok()?,
            day: u8::try_from(day).ok()?,
            hour: u8::try_from(hour).ok()?,
            minute: u8::try_from(minute).ok()?,
            second: u8::try_from(second).ok()?,
            offset,
        };
        stamp.is_valid().then_some(stamp)
    }

    fn is_valid(&self) -> bool {
        (1..=12).contains(&self.month)
            && (1..=31).contains(&self.day)
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
            && self.year >= 1000
    }

    /// `D:20240102030405+01'00'` (o `Z`).
    pub fn pdf(&self) -> String {
        let mut s = format!(
            "D:{:04}{:02}{:02}{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        );
        match self.offset {
            0 => s.push('Z'),
            o => {
                let sign = if o < 0 { '-' } else { '+' };
                let o = o.unsigned_abs();
                let _ = write!(s, "{sign}{:02}'{:02}'", o / 60, o % 60);
            }
        }
        s
    }

    /// `2024-01-02T03:04:05+01:00` (o `Z`).
    pub fn xmp(&self) -> String {
        let mut s = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        );
        match self.offset {
            0 => s.push('Z'),
            o => {
                let sign = if o < 0 { '-' } else { '+' };
                let o = o.unsigned_abs();
                let _ = write!(s, "{sign}{:02}:{:02}", o / 60, o % 60);
            }
        }
        s
    }
}

/// Lo que se conserva del diccionario Info, ya sin los caracteres que XML no admite.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct DocInfo {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub created: Option<Stamp>,
    pub modified: Option<Stamp>,
}

/// Lo que XML 1.0 admite (y nada de U+FFFE/U+FFFF).
fn xml_safe(text: &str) -> String {
    text.chars()
        .filter(|&c| {
            matches!(c, '\t' | '\n' | '\r')
                || (c >= ' ' && !matches!(c, '\u{FFFE}' | '\u{FFFF}' | '\u{7F}'..='\u{9F}'))
        })
        .collect()
}

/// Lo más largo que se conserva de cada propiedad de Info.
const MAX_CHARS: usize = 8000;

/// El diccionario Info del documento, si lo hay.
pub(crate) fn info_dict(doc: &Document) -> Option<&Dictionary> {
    let info = doc.trailer.get(b"Info").ok()?;
    doc.dereference(info).ok()?.1.as_dict().ok()
}

/// Lee el Info de `doc`. Lo que no se puede leer como texto o fecha se pierde.
pub(crate) fn read_info(doc: &Document) -> DocInfo {
    let Some(info) = info_dict(doc) else {
        return DocInfo::default();
    };
    let text = |key: &[u8]| {
        let value = info.get(key).ok()?;
        let value = doc.dereference(value).ok()?.1;
        let mut text = xml_safe(&lopdf::decode_text_string(value).ok()?);
        // Una cadena de PDF/A no pasa de 32 767 bytes (6.1.13-3): en UTF-16, 16 383 caracteres.
        if text.chars().count() > MAX_CHARS {
            text = text.chars().take(MAX_CHARS).collect();
        }
        (!text.trim().is_empty()).then_some(text)
    };
    let date = |key: &[u8]| text(key).and_then(|t| Stamp::parse_pdf(&t));
    DocInfo {
        title: text(b"Title"),
        author: text(b"Author"),
        subject: text(b"Subject"),
        keywords: text(b"Keywords"),
        creator: text(b"Creator"),
        producer: text(b"Producer"),
        created: date(b"CreationDate"),
        modified: date(b"ModDate"),
    }
}

/// El Info que corresponde a `info` (solo sus claves estándar).
pub(crate) fn to_info_dict(info: &DocInfo) -> Dictionary {
    let mut d = Dictionary::new();
    for (key, value) in [
        ("Title", &info.title),
        ("Author", &info.author),
        ("Subject", &info.subject),
        ("Keywords", &info.keywords),
        ("Creator", &info.creator),
        ("Producer", &info.producer),
    ] {
        if let Some(v) = value {
            d.set(key, lopdf::text_string(v));
        }
    }
    for (key, value) in [("CreationDate", info.created), ("ModDate", info.modified)] {
        if let Some(v) = value {
            d.set(key, Object::string_literal(v.pdf()));
        }
    }
    d
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    out
}

const PACKET_ID: &str = "W5M0MpCehiHzreSzNTczkc9d";
const NS_X: &str = "adobe:ns:meta/";
const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NS_PDFAID: &str = "http://www.aiim.org/pdfa/ns/id/";
const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
const NS_XMP: &str = "http://ns.adobe.com/xap/1.0/";
const NS_PDF: &str = "http://ns.adobe.com/pdf/1.3/";

/// El paquete XMP de `info`, con `metadata_date` como fecha de los metadatos.
pub(crate) fn packet(info: &DocInfo, metadata_date: Stamp) -> String {
    let mut body = String::new();
    let mut line = |s: String| {
        body.push_str("   ");
        body.push_str(&s);
        body.push('\n');
    };
    line("<pdfaid:part>2</pdfaid:part>".to_owned());
    line("<pdfaid:conformance>B</pdfaid:conformance>".to_owned());
    line("<dc:format>application/pdf</dc:format>".to_owned());
    if let Some(t) = &info.title {
        line(format!(
            "<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>",
            escape(t)
        ));
    }
    if let Some(a) = &info.author {
        line(format!(
            "<dc:creator><rdf:Seq><rdf:li>{}</rdf:li></rdf:Seq></dc:creator>",
            escape(a)
        ));
    }
    if let Some(s) = &info.subject {
        line(format!(
            "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:description>",
            escape(s)
        ));
    }
    if let Some(k) = &info.keywords {
        line(format!("<pdf:Keywords>{}</pdf:Keywords>", escape(k)));
    }
    if let Some(p) = &info.producer {
        line(format!("<pdf:Producer>{}</pdf:Producer>", escape(p)));
    }
    if let Some(c) = &info.creator {
        line(format!("<xmp:CreatorTool>{}</xmp:CreatorTool>", escape(c)));
    }
    if let Some(d) = info.created {
        line(format!("<xmp:CreateDate>{}</xmp:CreateDate>", d.xmp()));
    }
    if let Some(d) = info.modified {
        line(format!("<xmp:ModifyDate>{}</xmp:ModifyDate>", d.xmp()));
    }
    line(format!(
        "<xmp:MetadataDate>{}</xmp:MetadataDate>",
        metadata_date.xmp()
    ));
    let mut xmp = format!(
        "<?xpacket begin=\"\u{FEFF}\" id=\"{PACKET_ID}\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n \
         <rdf:RDF xmlns:rdf=\"{NS_RDF}\">\n  \
         <rdf:Description rdf:about=\"\" xmlns:pdfaid=\"{NS_PDFAID}\" xmlns:dc=\"{NS_DC}\" \
         xmlns:xmp=\"{NS_XMP}\" xmlns:pdf=\"{NS_PDF}\">\n{body}  </rdf:Description>\n \
         </rdf:RDF>\n</x:xmpmeta>\n"
    );
    // Relleno para que otro programa pueda editarlo en el sitio.
    for _ in 0..20 {
        xmp.push_str(&" ".repeat(99));
        xmp.push('\n');
    }
    xmp.push_str("<?xpacket end=\"w\"?>");
    xmp
}

/// Comprueba que `xmp` identifica PDF/A-2b y dice lo mismo que `info`. `Err` dice qué falla.
pub(crate) fn check(xmp: &[u8], info: &DocInfo) -> Result<(), String> {
    let text = std::str::from_utf8(xmp).map_err(|_| "el XMP no es UTF-8")?;
    // roxmltree no admite instrucciones de procesamiento fuera del elemento raíz: se recorta.
    let start = text.find("<x:xmpmeta").ok_or("el XMP no tiene x:xmpmeta")?;
    let end = text
        .rfind("</x:xmpmeta>")
        .ok_or("el XMP no tiene x:xmpmeta")?;
    let doc = roxmltree::Document::parse(&text[start..end + "</x:xmpmeta>".len()])
        .map_err(|_| "el XMP no es XML válido")?;
    if !text.starts_with("<?xpacket begin=") || !text.trim_end().ends_with("<?xpacket end=\"w\"?>")
    {
        return Err("el XMP no está en un paquete".to_owned());
    }
    // Mundo cerrado: solo los esquemas que se escriben aquí, sin atributos en el paquete.
    let header = &text[..text.find("?>").unwrap_or(0)];
    if header.contains("bytes=") || header.contains("encoding=") {
        return Err("cabecera del paquete XMP".to_owned());
    }
    for node in doc.descendants().filter(roxmltree::Node::is_element) {
        let known = [NS_X, NS_RDF, NS_PDFAID, NS_DC, NS_XMP, NS_PDF];
        if !node
            .tag_name()
            .namespace()
            .is_some_and(|n| known.contains(&n))
        {
            return Err("el XMP tiene propiedades de otros esquemas".to_owned());
        }
        for attr in node.attributes() {
            let ns = attr.namespace();
            let ok = (ns == Some(NS_RDF) && attr.name() == "about")
                || (ns == Some("http://www.w3.org/XML/1998/namespace") && attr.name() == "lang");
            if !ok {
                return Err("el XMP tiene atributos que no se comprueban".to_owned());
            }
        }
    }
    let one = |ns: &str, name: &str| -> Result<Option<String>, String> {
        let mut found = doc
            .descendants()
            .filter(|n| n.tag_name().namespace() == Some(ns) && n.tag_name().name() == name);
        let first = found.next();
        if found.next().is_some() {
            return Err(format!("el XMP repite {name}"));
        }
        Ok(first.map(|n| {
            // Texto directo o el del primer `rdf:li`.
            n.descendants()
                .find(|d| d.tag_name().namespace() == Some(NS_RDF) && d.tag_name().name() == "li")
                .unwrap_or(n)
                .text()
                .unwrap_or("")
                .to_owned()
        }))
    };
    if one(NS_PDFAID, "part")?.as_deref() != Some("2")
        || one(NS_PDFAID, "conformance")?.as_deref() != Some("B")
    {
        return Err("el XMP no identifica PDF/A-2b".to_owned());
    }
    let pairs = [
        (NS_DC, "title", info.title.clone()),
        (NS_DC, "creator", info.author.clone()),
        (NS_DC, "description", info.subject.clone()),
        (NS_PDF, "Keywords", info.keywords.clone()),
        (NS_PDF, "Producer", info.producer.clone()),
        (NS_XMP, "CreatorTool", info.creator.clone()),
        (NS_XMP, "CreateDate", info.created.map(|d| d.xmp())),
        (NS_XMP, "ModifyDate", info.modified.map(|d| d.xmp())),
    ];
    for (ns, name, expected) in pairs {
        if one(ns, name)? != expected {
            return Err(format!("{name} del XMP no coincide con Info"));
        }
    }
    Ok(())
}

fn parse_packet(xmp: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(xmp).ok()?;
    let start = text.find("<x:xmpmeta").or_else(|| text.find("<rdf:RDF"))?;
    let end_tag = if text[start..].starts_with("<x:xmpmeta") {
        "</x:xmpmeta>"
    } else {
        "</rdf:RDF>"
    };
    let end = text.rfind(end_tag)? + end_tag.len();
    Some(text.get(start..end)?.to_owned())
}

/// La parte y el nivel de PDF/A que dice cumplir un XMP (`pdfaid:part`, `pdfaid:conformance`,
/// como elemento o atributo).
pub(crate) fn claim(xmp: &[u8]) -> Option<(String, String)> {
    let text = parse_packet(xmp)?;
    let doc = roxmltree::Document::parse(&text).ok()?;
    let value = |name: &str| -> Option<String> {
        doc.descendants().find_map(|n| {
            if n.tag_name().namespace() == Some(NS_PDFAID) && n.tag_name().name() == name {
                return n.text().map(|t| t.trim().to_owned());
            }
            n.attributes()
                .find(|a| a.namespace() == Some(NS_PDFAID) && a.name() == name)
                .map(|a| a.value().trim().to_owned())
        })
    };
    Some((
        value("part")?,
        value("conformance").unwrap_or_default().to_uppercase(),
    ))
}

/// `true` si el XMP tiene propiedades que la copia no conserva: de otros esquemas, de extensión
/// o que no se pueden leer.
pub(crate) fn has_extra(xmp: &[u8]) -> bool {
    let Some(text) = parse_packet(xmp) else {
        return true;
    };
    let Ok(doc) = roxmltree::Document::parse(&text) else {
        return true;
    };
    let known = [NS_X, NS_RDF, NS_PDFAID, NS_DC, NS_XMP, NS_PDF];
    doc.descendants()
        .filter(roxmltree::Node::is_element)
        .any(|n| {
            let element = !n
                .tag_name()
                .namespace()
                .is_some_and(|ns| known.contains(&ns));
            let attribute = n.attributes().any(|a| {
                a.namespace().is_some_and(|ns| {
                    !known.contains(&ns) && ns != "http://www.w3.org/XML/1998/namespace"
                })
            });
            element || attribute
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_writes_dates() {
        let d = Stamp::parse_pdf("D:20240102030405+01'00'").unwrap();
        assert_eq!(d.pdf(), "D:20240102030405+01'00'");
        assert_eq!(d.xmp(), "2024-01-02T03:04:05+01:00");
        assert_eq!(
            Stamp::parse_pdf("D:2024").unwrap().pdf(),
            "D:20240101000000Z"
        );
        assert_eq!(
            Stamp::parse_pdf("D:20240102-05'30").unwrap().xmp(),
            "2024-01-02T00:00:00-05:30"
        );
        assert_eq!(
            Stamp::parse_pdf("D:20240102030405Z00'00'").unwrap().offset,
            0
        );
        for bad in ["", "D:", "D:20241302", "hola", "D:2024010", "D:20240102x"] {
            assert!(Stamp::parse_pdf(bad).is_none(), "{bad}");
        }
        assert_eq!(Stamp::from_unix(0).xmp(), "1970-01-01T00:00:00Z");
        assert_eq!(
            Stamp::from_unix(1_709_210_096).xmp(),
            "2024-02-29T12:34:56Z"
        );
    }

    #[test]
    fn packet_matches_info() {
        let info = DocInfo {
            title: Some("A & <b> «c»".to_owned()),
            author: Some("Ana".to_owned()),
            created: Stamp::parse_pdf("D:20240102"),
            ..DocInfo::default()
        };
        let xmp = packet(&info, Stamp::now());
        assert!(xmp.contains("A &amp; &lt;b&gt; «c»"));
        check(xmp.as_bytes(), &info).unwrap();
        let other = DocInfo {
            title: Some("otro".to_owned()),
            ..info.clone()
        };
        assert!(check(xmp.as_bytes(), &other).is_err());
        let no_author = DocInfo {
            author: None,
            ..info
        };
        assert!(check(xmp.as_bytes(), &no_author).is_err());
        assert!(check(b"<x:xmpmeta/>", &DocInfo::default()).is_err());
    }

    #[test]
    fn reads_claims_and_extras() {
        let xmp = |body: &str| {
            format!(
                "<?xpacket begin=\"\" id=\"x\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{NS_RDF}\"><rdf:Description rdf:about=\"\" xmlns:pdfaid=\"{NS_PDFAID}\" xmlns:my=\"http://example.invalid/\" {body}</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
            )
        };
        let elements =
            xmp("><pdfaid:part>2</pdfaid:part><pdfaid:conformance>u</pdfaid:conformance>");
        assert_eq!(
            claim(elements.as_bytes()),
            Some(("2".to_owned(), "U".to_owned()))
        );
        assert!(!has_extra(elements.as_bytes()));
        let attributes = xmp("pdfaid:part=\"1\" pdfaid:conformance=\"B\">");
        assert_eq!(
            claim(attributes.as_bytes()),
            Some(("1".to_owned(), "B".to_owned()))
        );
        assert!(has_extra(xmp("><my:Cosa>x</my:Cosa>").as_bytes()));
        assert!(has_extra(b"no es xml"));
        // La comprobación de la copia tampoco los admite.
        let info = DocInfo::default();
        let ours = packet(&info, Stamp::now());
        assert!(check(ours.as_bytes(), &info).is_ok());
        let foreign = ours
            .replace(
                "xmlns:pdf=",
                "xmlns:my=\"http://example.invalid/\" xmlns:pdf=",
            )
            .replace("<pdfaid:part>", "<my:Cosa>x</my:Cosa><pdfaid:part>");
        assert!(check(foreign.as_bytes(), &info).is_err());
    }

    #[test]
    fn drops_what_xml_cannot_hold() {
        assert_eq!(xml_safe("a\u{1}b\u{85}c\td"), "abc\td");
    }
}
