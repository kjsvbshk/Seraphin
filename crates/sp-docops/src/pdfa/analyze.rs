//! Lo que se puede saber de un PDF sin veraPDF, regla a regla de PDF/A-2b (ISO 19005-2 y el
//! perfil `PDFA-2B.xml` de veraPDF), en **mundo cerrado**: lo que no se puede comprobar aquí
//! (programas Type 1/CFF, CMaps incrustadas, claves desconocidas donde las reglas miran…) cuenta como
//! incumplido y se rechaza; nunca se da por bueno.
//!
//! Se usa dos veces: sobre el documento antes de arreglarlo (para rechazar lo que no tiene arreglo
//! y saber qué caracteres usa cada fuente) y sobre la copia ya escrita, que no se entrega si falla
//! algo ([`audit`]). Ante la duda se rechaza: por ejemplo, un nombre `/DeviceCMYK` en cualquier
//! objeto cuenta como color CMYK aunque nada lo use.

use std::collections::{BTreeMap, BTreeSet};

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::{fonts, icc, xmp};

/// Lo más que se descomprime de un flujo para revisarlo.
const MAX_STREAM: usize = 256 << 20;

/// El espacio de color del perfil de salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Space {
    Rgb,
    Cmyk,
    Gray,
}

impl Space {
    pub fn from_profile(profile: &[u8]) -> Option<Self> {
        match &icc::color_space(profile)? {
            b"RGB " => Some(Self::Rgb),
            b"CMYK" => Some(Self::Cmyk),
            b"GRAY" => Some(Self::Gray),
            _ => None,
        }
    }

    pub fn components(self) -> i64 {
        match self {
            Self::Rgb => 3,
            Self::Cmyk => 4,
            Self::Gray => 1,
        }
    }

    fn allows_rgb(self) -> bool {
        self == Self::Rgb
    }

    fn allows_cmyk(self) -> bool {
        self == Self::Cmyk
    }
}

/// Los operadores de ISO 32000-1 (anexo A). Cualquier otro, aunque vaya entre `BX`/`EX`, está
/// prohibido en PDF/A-2 (6.2.2-1).
const OPERATORS: &[&str] = &[
    "b", "B", "b*", "B*", "BDC", "BI", "BMC", "BT", "BX", "c", "cm", "CS", "cs", "d", "d0", "d1",
    "Do", "DP", "EI", "EMC", "ET", "EX", "f", "F", "f*", "G", "g", "gs", "h", "i", "ID", "j", "J",
    "K", "k", "l", "m", "M", "MP", "n", "q", "Q", "re", "RG", "rg", "ri", "s", "S", "SC", "sc",
    "SCN", "scn", "sh", "T*", "Tc", "Td", "TD", "Tf", "TJ", "Tj", "TL", "Tm", "Tr", "Ts", "Tw",
    "Tz", "v", "w", "W", "W*", "y", "'", "\"",
];

pub(crate) const INTENTS: &[&[u8]] = &[
    b"RelativeColorimetric",
    b"AbsoluteColorimetric",
    b"Perceptual",
    b"Saturation",
];

/// Filtros de flujo admitidos (6.1.7.2-1; JPEG 2000 se rechaza aparte).
const FILTERS: &[&[u8]] = &[
    b"ASCIIHexDecode",
    b"ASCII85Decode",
    b"FlateDecode",
    b"RunLengthDecode",
    b"CCITTFaxDecode",
    b"JBIG2Decode",
    b"DCTDecode",
];

/// Los de una imagen en línea, también abreviados (6.1.10-1).
const INLINE_FILTERS: &[&[u8]] = &[
    b"ASCIIHexDecode",
    b"ASCII85Decode",
    b"FlateDecode",
    b"RunLengthDecode",
    b"CCITTFaxDecode",
    b"DCTDecode",
    b"AHx",
    b"A85",
    b"Fl",
    b"RL",
    b"CCF",
    b"DCT",
];

/// Lo que se descubre al recorrer lo que se dibuja.
#[derive(Debug, Default)]
pub(crate) struct Scan {
    /// Códigos que muestra cada fuente: de un byte en las simples, de dos en las Type 0.
    pub used: BTreeMap<ObjectId, BTreeSet<u16>>,
    /// Las fuentes de los recursos de lo que se dibuja.
    pub fonts: BTreeSet<ObjectId>,
    /// Lo que impide convertir, ya dicho para el usuario (sin repetir).
    pub blockers: Vec<String>,
}

impl Scan {
    fn block(&mut self, reason: &str) {
        if !self.blockers.iter().any(|b| b == reason) {
            self.blockers.push(reason.to_owned());
        }
    }
}

pub(crate) const CMYK: &str = "El documento usa color CMYK sin un perfil que lo describa: no se puede convertir a PDF/A con seguridad.";
pub(crate) const RGB: &str = "El documento usa color RGB y su perfil de salida no es RGB: no se puede convertir a PDF/A con seguridad.";
const JPX: &str =
    "El documento tiene imágenes JPEG 2000, que aquí no se pueden comprobar para PDF/A.";
const POSTSCRIPT: &str = "El documento tiene código PostScript, que PDF/A no admite.";
const OPERATOR: &str =
    "El contenido de una página usa instrucciones que PDF/A no admite: no se puede convertir.";
pub(crate) const UNREADABLE: &str =
    "No se pudo revisar todo el contenido del documento: no se generó ninguna copia.";
const LIMITS: &str = "El documento supera los límites de PDF/A (nombres, textos, números o anidamiento demasiado grandes).";
const ICC: &str = "El documento tiene un perfil de color que PDF/A no admite.";
const PAGE_SIZE: &str = "Una página es más pequeña o más grande de lo que admite PDF/A.";
const INLINE: &str = "Una imagen del contenido de una página no se puede llevar a PDF/A (interpolada, con una compresión no admitida o con un intento de color no válido).";
const IMAGE: &str = "Una imagen del documento tiene una profundidad de color que PDF/A no admite.";
const UTF8: &str =
    "Un nombre de fuente, de tinta o de estructura no es UTF-8 válido, como exige PDF/A.";
const INKS: &str = "Las tintas planas del documento (Separation/DeviceN) no son coherentes entre sí, como exige PDF/A.";
const FILTER: &str = "El documento tiene datos con una compresión que PDF/A no admite.";
pub(crate) const FONTLESS: &str =
    "Hay texto cuya fuente no se puede determinar: no se puede comprobar para PDF/A.";
pub(crate) const INHERITED: &str = "Parte del contenido usa recursos de otra página o de otro objeto (no los declara): no se puede convertir a PDF/A con seguridad.";
const MISSING: &str =
    "El contenido usa un recurso que no existe: no se puede comprobar para PDF/A.";

/// Límites de ISO 19005-2, 6.1.13.
const MAX_NAME: usize = 127;
const MAX_STRING: usize = 32_767;
const MAX_DEPTH: usize = 28;
const MAX_INK: usize = 32;
const MIN_REAL: f32 = 1.175e-38;
const MAX_OBJECTS: usize = 8_388_607;

/// Sigue referencias.
pub(crate) fn resolve<'a>(doc: &'a Document, object: &'a Object) -> &'a Object {
    doc.dereference(object).map_or(object, |(_, o)| o)
}

pub(crate) fn dict<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a Dictionary> {
    match resolve(doc, object) {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

pub(crate) fn get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| resolve(doc, o))
}

pub(crate) fn name<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    get(doc, d, key).and_then(|o| o.as_name().ok())
}

/// El contenido descomprimido de un flujo.
pub(crate) fn decoded(stream: &Stream) -> Option<Vec<u8>> {
    stream.decompressed_content_with_limit(MAX_STREAM).ok()
}

/// Los recursos de una página, heredados del árbol de páginas si no los tiene.
pub(crate) fn page_resources(doc: &Document, page: ObjectId) -> Option<&Dictionary> {
    let mut node = doc.get_dictionary(page).ok()?;
    for _ in 0..64 {
        if let Some(r) = get(doc, node, b"Resources").and_then(|r| r.as_dict().ok()) {
            return Some(r);
        }
        node = dict(doc, node.get(b"Parent").ok()?)?;
    }
    None
}

/// Real fuera de los límites (6.1.13-2 y -5).
pub(crate) fn bad_real(r: f32) -> bool {
    // Un f32 finito nunca pasa de ±3,403·10^38.
    !r.is_finite() || (r != 0.0 && r.abs() < MIN_REAL)
}

/// Un número, cadena o nombre fuera de los límites de 6.1.13, o un nombre que no es UTF-8.
fn bad_scalar(object: &Object) -> Option<&'static str> {
    match object {
        Object::Integer(i) if !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(i) => {
            Some(LIMITS)
        }
        Object::Real(r) if bad_real(*r) => Some(LIMITS),
        Object::String(s, _) if s.len() > MAX_STRING => Some(LIMITS),
        Object::Name(n) if n.len() > MAX_NAME => Some(LIMITS),
        Object::Name(n) if std::str::from_utf8(n).is_err() => Some(UTF8),
        _ => None,
    }
}

/// Algo que se dibuja: dónde está su contenido y con qué recursos se lee.
enum Source<'a> {
    Page(ObjectId),
    Stream {
        stream: &'a Stream,
        resources: Option<&'a Dictionary>,
    },
}

/// Todo lo que se dibuja: páginas, formularios (también las apariencias), patrones de mosaico y
/// glifos de las fuentes Type 3. Solo se dice dónde está: se descomprime de uno en uno.
fn sources(doc: &Document) -> Vec<Source<'_>> {
    let mut found: Vec<Source<'_>> = doc.get_pages().values().map(|&p| Source::Page(p)).collect();
    let mut seen = BTreeSet::new();
    for (id, object) in &doc.objects {
        match object {
            Object::Stream(s)
                if name(doc, &s.dict, b"Subtype") == Some(b"Form")
                    || get(doc, &s.dict, b"PatternType").and_then(|t| t.as_i64().ok())
                        == Some(1) =>
            {
                seen.insert(*id);
                found.push(Source::Stream {
                    stream: s,
                    resources: get(doc, &s.dict, b"Resources").and_then(|r| r.as_dict().ok()),
                });
            }
            Object::Dictionary(d) if name(doc, d, b"Subtype") == Some(b"Type3") => {
                let resources = get(doc, d, b"Resources").and_then(|r| r.as_dict().ok());
                if let Some(procs) = get(doc, d, b"CharProcs").and_then(|p| p.as_dict().ok()) {
                    for (_, glyph) in procs.iter() {
                        if let Ok(stream) = resolve(doc, glyph).as_stream() {
                            found.push(Source::Stream { stream, resources });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Apariencias sin `/Subtype /Form`.
    for &page in doc.get_pages().values() {
        for annot in doc.get_page_annotations(page).unwrap_or_default() {
            let Some(ap) = get(doc, annot, b"AP").and_then(|a| a.as_dict().ok()) else {
                continue;
            };
            for (_, state) in ap.iter() {
                let streams: Vec<(Option<ObjectId>, &Stream)> = match state {
                    Object::Reference(id) => doc
                        .get_object(*id)
                        .ok()
                        .and_then(|o| o.as_stream().ok())
                        .map(|s| vec![(Some(*id), s)])
                        .unwrap_or_else(|| {
                            dict(doc, state)
                                .map(|d| {
                                    d.iter()
                                        .filter_map(|(_, s)| {
                                            let id = s.as_reference().ok();
                                            resolve(doc, s).as_stream().ok().map(|s| (id, s))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default()
                        }),
                    Object::Stream(s) => vec![(None, s)],
                    Object::Dictionary(d) => d
                        .iter()
                        .filter_map(|(_, s)| {
                            let id = s.as_reference().ok();
                            resolve(doc, s).as_stream().ok().map(|s| (id, s))
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                for (id, stream) in streams {
                    if id.is_some_and(|id| seen.contains(&id)) {
                        continue;
                    }
                    found.push(Source::Stream {
                        stream,
                        resources: get(doc, &stream.dict, b"Resources")
                            .and_then(|r| r.as_dict().ok()),
                    });
                }
            }
        }
    }
    found
}

fn content_of(doc: &Document, source: &Source<'_>, scan: &mut Scan) -> Option<Vec<u8>> {
    match source {
        Source::Page(page) => {
            let mut content = Vec::new();
            for id in doc.get_page_contents(*page) {
                let bytes = doc
                    .get_object(id)
                    .ok()
                    .and_then(|o| o.as_stream().ok())
                    .and_then(decoded);
                let Some(bytes) = bytes else {
                    scan.block(UNREADABLE);
                    return None;
                };
                content.extend(bytes);
                content.push(b'\n');
            }
            Some(content)
        }
        Source::Stream { stream, .. } => {
            let bytes = decoded(stream);
            if bytes.is_none() {
                scan.block(UNREADABLE);
            }
            bytes
        }
    }
}

fn device_space(space: &[u8], intent: Space, scan: &mut Scan) {
    match space {
        b"DeviceCMYK" | b"CMYK" if !intent.allows_cmyk() => scan.block(CMYK),
        b"DeviceRGB" | b"RGB" if !intent.allows_rgb() => scan.block(RGB),
        _ => {}
    }
}

/// Un operando y lo que lleva dentro (arrays y diccionarios de las imágenes en línea).
fn check_operand(object: &Object, scan: &mut Scan, depth: usize) {
    if let Some(reason) = bad_scalar(object) {
        scan.block(reason);
    }
    if depth > 8 {
        return;
    }
    match object {
        Object::Array(items) => {
            for i in items {
                check_operand(i, scan, depth + 1);
            }
        }
        Object::Dictionary(d) => {
            for (_, v) in d.iter() {
                check_operand(v, scan, depth + 1);
            }
        }
        _ => {}
    }
}

/// `true` si el operador usa un recurso con nombre.
fn uses_resource(operator: &str, operands: &[Object]) -> bool {
    match operator {
        "Tf" | "Do" | "gs" | "sh" => true,
        "cs" | "CS" => operands
            .first()
            .and_then(|n| n.as_name().ok())
            .is_some_and(|n| {
                !matches!(n, b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Pattern")
            }),
        "scn" | "SCN" => operands.last().is_some_and(|o| o.as_name().is_ok()),
        "BDC" | "DP" => operands.get(1).is_some_and(|o| o.as_name().is_ok()),
        _ => false,
    }
}

/// Las operaciones de un contenido que usan recursos con nombre: para saber si un formulario sin
/// `/Resources` los necesita.
pub(crate) fn content_uses_resources(content: &[u8]) -> Option<bool> {
    let content = Content::decode(content).ok()?;
    Some(content.operations.iter().any(|op| {
        uses_resource(&op.operator, &op.operands)
            || (op.operator == "BI"
                && matches!(op.operands.first(), Some(Object::Stream(s))
                    if [&b"CS"[..], b"ColorSpace"].iter().any(|k| {
                        s.dict.get(k).and_then(Object::as_name).is_ok_and(|n| {
                            !matches!(n, b"G" | b"RGB" | b"CMYK" | b"I" | b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Indexed")
                        })
                    })))
    }))
}

/// Recorre el contenido de una fuente de dibujo: fuentes y códigos, color de dispositivo,
/// operadores, límites y recursos.
fn walk(
    doc: &Document,
    content: &[u8],
    resources: Option<&Dictionary>,
    intent: Space,
    scan: &mut Scan,
) {
    let Ok(content) = Content::decode(content) else {
        scan.block(UNREADABLE);
        return;
    };
    let fonts = resources
        .and_then(|r| get(doc, r, b"Font"))
        .and_then(|f| f.as_dict().ok());
    if let Some(fonts) = fonts {
        for (_, font) in fonts.iter() {
            match font {
                Object::Reference(id) => {
                    scan.fonts.insert(*id);
                }
                _ => scan.block(UNREADABLE),
            }
        }
    }
    let lookup = |kind: &[u8], key: &[u8]| -> bool {
        resources
            .and_then(|r| get(doc, r, kind))
            .and_then(|d| d.as_dict().ok())
            .is_some_and(|d| d.has(key))
    };
    // Fuente actual y si es de dos bytes.
    let mut current: Option<(ObjectId, bool)> = None;
    let mut stack: Vec<Option<(ObjectId, bool)>> = Vec::new();
    for op in &content.operations {
        let operator = op.operator.as_str();
        if !OPERATORS.contains(&operator) {
            scan.block(if operator == "PS" {
                POSTSCRIPT
            } else {
                OPERATOR
            });
            continue;
        }
        for operand in &op.operands {
            check_operand(operand, scan, 0);
        }
        if uses_resource(operator, &op.operands) && resources.is_none() {
            scan.block(INHERITED);
        }
        match operator {
            "q" => {
                stack.push(current);
                if stack.len() > MAX_DEPTH {
                    scan.block(LIMITS);
                }
            }
            "Q" => current = stack.pop().unwrap_or(current),
            "Tf" => {
                current = op
                    .operands
                    .first()
                    .and_then(|n| n.as_name().ok())
                    .and_then(|n| fonts?.get(n).ok())
                    .and_then(|f| f.as_reference().ok())
                    .map(|id| {
                        let wide = doc
                            .get_dictionary(id)
                            .ok()
                            .is_some_and(|f| name(doc, f, b"Subtype") == Some(b"Type0"));
                        (id, wide)
                    });
                if current.is_none() {
                    scan.block(MISSING);
                }
            }
            "Tj" | "'" | "\"" | "TJ" => {
                let Some((font, wide)) = current else {
                    scan.block(FONTLESS);
                    continue;
                };
                let used = scan.used.entry(font).or_default();
                let mut add = |bytes: &[u8]| -> bool {
                    if wide {
                        let (pairs, rest) = bytes.as_chunks::<2>();
                        used.extend(pairs.iter().map(|p| u16::from_be_bytes(*p)));
                        rest.is_empty()
                    } else {
                        used.extend(bytes.iter().map(|&b| u16::from(b)));
                        true
                    }
                };
                let mut whole = true;
                for operand in &op.operands {
                    match operand {
                        Object::String(bytes, _) => whole &= add(bytes),
                        Object::Array(items) => {
                            for item in items {
                                if let Object::String(bytes, _) = item {
                                    whole &= add(bytes);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if !whole {
                    scan.block(FONTLESS);
                }
            }
            "Do" | "gs" | "sh" => {
                let kind: &[u8] = match operator {
                    "Do" => b"XObject",
                    "gs" => b"ExtGState",
                    _ => b"Shading",
                };
                let found = op
                    .operands
                    .first()
                    .and_then(|n| n.as_name().ok())
                    .is_some_and(|n| lookup(kind, n));
                if !found {
                    scan.block(MISSING);
                }
            }
            "k" | "K" if !intent.allows_cmyk() => scan.block(CMYK),
            "rg" | "RG" if !intent.allows_rgb() => scan.block(RGB),
            "cs" | "CS" => {
                if let Some(n) = op.operands.first().and_then(|n| n.as_name().ok()) {
                    device_space(n, intent, scan);
                }
            }
            "ri" => {
                let valid = op
                    .operands
                    .first()
                    .and_then(|n| n.as_name().ok())
                    .is_some_and(|n| INTENTS.contains(&n));
                if !valid {
                    scan.block(INLINE);
                }
            }
            "BI" => inline_image(op.operands.first(), intent, scan),
            _ => {}
        }
    }
}

fn inline_image(image: Option<&Object>, intent: Space, scan: &mut Scan) {
    // lopdf no da el diccionario de las imágenes en línea con filtros que no sabe leer: lo que
    // no se puede mirar no se da por bueno.
    let Some(Object::Stream(image)) = image else {
        scan.block(INLINE);
        return;
    };
    let d = &image.dict;
    for key in [&b"CS"[..], b"ColorSpace"] {
        match d.get(key) {
            Ok(Object::Name(n)) => device_space(n, intent, scan),
            Ok(Object::Array(a)) => {
                for item in a {
                    if let Object::Name(n) = item {
                        device_space(n, intent, scan);
                    }
                }
            }
            _ => {}
        }
    }
    for key in [&b"I"[..], b"Interpolate"] {
        if matches!(d.get(key), Ok(Object::Boolean(true))) {
            scan.block(INLINE);
        }
    }
    for key in [&b"F"[..], b"Filter"] {
        match d.get(key) {
            Ok(Object::Name(n)) if INLINE_FILTERS.contains(&n.as_slice()) => {}
            Err(_) => {}
            // Un array, LZW, Crypt o uno que no está en la tabla 6.
            _ => scan.block(INLINE),
        }
    }
    if let Ok(Object::Name(n)) = d.get(b"Intent")
        && !INTENTS.contains(&n.as_slice())
    {
        scan.block(INLINE);
    }
    let mask = [&b"IM"[..], b"ImageMask"]
        .iter()
        .any(|k| matches!(d.get(k), Ok(Object::Boolean(true))));
    for key in [&b"BPC"[..], b"BitsPerComponent"] {
        if let Ok(b) = d.get(key).and_then(Object::as_i64)
            && !(if mask {
                b == 1
            } else {
                matches!(b, 1 | 2 | 4 | 8 | 16)
            })
        {
            scan.block(IMAGE);
        }
    }
}

/// Lo que se mira en cada objeto: color de dispositivo, JPEG 2000, PostScript, límites, nombres,
/// filtros, profundidad de las imágenes y perfiles ICC.
fn object_checks(doc: &Document, object: &Object, intent: Space, scan: &mut Scan, depth: usize) {
    if depth > 64 {
        return;
    }
    if let Some(reason) = bad_scalar(object) {
        scan.block(reason);
    }
    let dict_check = |d: &Dictionary, scan: &mut Scan| {
        if matches!(d.get(b"Subtype"), Ok(Object::Name(n)) if n == b"PS")
            || matches!(d.get(b"Subtype2"), Ok(Object::Name(n)) if n == b"PS")
        {
            scan.block(POSTSCRIPT);
        }
        if matches!(d.get(b"Subtype"), Ok(Object::Name(n)) if n == b"Image") {
            let mask = matches!(d.get(b"ImageMask"), Ok(Object::Boolean(true)));
            if let Ok(b) = d.get(b"BitsPerComponent").and_then(Object::as_i64)
                && !(if mask {
                    b == 1
                } else {
                    matches!(b, 1 | 2 | 4 | 8 | 16)
                })
            {
                scan.block(IMAGE);
            }
        }
    };
    match object {
        Object::Name(n) => match n.as_slice() {
            b"DeviceCMYK" if !intent.allows_cmyk() => scan.block(CMYK),
            b"DeviceRGB" if !intent.allows_rgb() => scan.block(RGB),
            b"JPXDecode" => scan.block(JPX),
            _ => {}
        },
        Object::Array(items) => {
            icc_based(doc, items, scan);
            ink_count(items, scan);
            for item in items {
                object_checks(doc, item, intent, scan, depth + 1);
            }
        }
        Object::Dictionary(d) => {
            dict_check(d, scan);
            for (k, v) in d.iter() {
                if let Some(reason) = bad_scalar(&Object::Name(k.clone())) {
                    scan.block(reason);
                }
                object_checks(doc, v, intent, scan, depth + 1);
            }
        }
        Object::Stream(s) => {
            dict_check(&s.dict, scan);
            let filters: Vec<&[u8]> = match get(doc, &s.dict, b"Filter") {
                Some(Object::Name(n)) => vec![n],
                Some(Object::Array(a)) => a.iter().filter_map(|n| n.as_name().ok()).collect(),
                None => Vec::new(),
                Some(_) => vec![&b""[..]],
            };
            for f in filters {
                if f == b"JPXDecode" {
                    scan.block(JPX);
                } else if !FILTERS.contains(&f) {
                    scan.block(FILTER);
                }
            }
            // La alternativa de un perfil ICCBased no se usa si el perfil vale.
            let icc_profile = s.dict.has(b"N") && s.dict.has(b"Alternate");
            for (k, v) in s.dict.iter() {
                if icc_profile && k == b"Alternate" {
                    continue;
                }
                if let Some(reason) = bad_scalar(&Object::Name(k.clone())) {
                    scan.block(reason);
                }
                object_checks(doc, v, intent, scan, depth + 1);
            }
        }
        _ => {}
    }
}

/// Un espacio `[/ICCBased perfil]` (6.2.4.2-1): clase, espacio de color y versión válidos y
/// `/N` coherente.
fn icc_based(doc: &Document, space: &[Object], scan: &mut Scan) {
    if space.len() != 2 || space[0].as_name().ok() != Some(b"ICCBased") {
        return;
    }
    let Some(stream) = resolve(doc, &space[1]).as_stream().ok() else {
        scan.block(ICC);
        return;
    };
    let n = get(doc, &stream.dict, b"N").and_then(|n| n.as_i64().ok());
    let Some(profile) = decoded(stream) else {
        scan.block(ICC);
        return;
    };
    let class = profile.get(12..16);
    let components = match icc::color_space(&profile).as_ref().map(<[u8; 4]>::as_slice) {
        Some(b"GRAY") => 1,
        Some(b"RGB " | b"Lab ") => 3,
        Some(b"CMYK") => 4,
        _ => 0,
    };
    let version = profile.get(8).copied().unwrap_or(0xFF);
    let class_ok = matches!(class, Some(b"prtr" | b"mntr" | b"scnr" | b"spac"));
    if n != Some(components) || version >= 5 || !class_ok {
        scan.block(ICC);
    }
}

/// DeviceN de más de 32 tintas (6.1.13-9).
fn ink_count(space: &[Object], scan: &mut Scan) {
    if space.first().and_then(|n| n.as_name().ok()) == Some(b"DeviceN")
        && let Some(Object::Array(names)) = space.get(1)
        && names.len() > MAX_INK
    {
        scan.block(LIMITS);
    }
}

/// Separation con el mismo nombre y DeviceN con tintas planas (6.2.4.4).
fn inks(doc: &Document, scan: &mut Scan) {
    let mut separations: BTreeMap<Vec<u8>, String> = BTreeMap::new();
    let mut check_separation = |space: &[Object], scan: &mut Scan| {
        if space.len() != 4 {
            scan.block(INKS);
            return;
        }
        let Ok(name) = space[1].as_name() else {
            scan.block(INKS);
            return;
        };
        // Alternativa y función, comparadas por lo que son (siguiendo referencias).
        let key = format!(
            "{:?}|{:?}",
            resolve(doc, &space[2]),
            function_key(doc, &space[3])
        );
        match separations.get(name) {
            Some(other) if *other != key => scan.block(INKS),
            Some(_) => {}
            None => {
                separations.insert(name.to_vec(), key);
            }
        }
    };
    let mut visit: Vec<&Object> = doc.objects.values().collect();
    let mut steps = 0;
    while let Some(object) = visit.pop() {
        steps += 1;
        if steps > 2_000_000 {
            scan.block(UNREADABLE);
            return;
        }
        match object {
            Object::Array(items) => {
                match items.first().and_then(|n| n.as_name().ok()) {
                    Some(b"Separation") => check_separation(items, scan),
                    Some(b"DeviceN") => {
                        let names: Vec<&[u8]> = items
                            .get(1)
                            .map(|n| resolve(doc, n))
                            .and_then(|n| n.as_array().ok())
                            .map(|n| n.iter().filter_map(|x| x.as_name().ok()).collect())
                            .unwrap_or_default();
                        let colorants = items
                            .get(4)
                            .and_then(|a| dict(doc, a))
                            .and_then(|a| get(doc, a, b"Colorants"))
                            .and_then(|c| c.as_dict().ok());
                        for n in names {
                            if matches!(n, b"Cyan" | b"Magenta" | b"Yellow" | b"Black" | b"None") {
                                continue;
                            }
                            if !colorants.is_some_and(|c| c.has(n)) {
                                scan.block(INKS);
                            }
                        }
                    }
                    _ => {}
                }
                visit.extend(items.iter());
            }
            Object::Dictionary(d) => visit.extend(d.iter().map(|(_, v)| v)),
            Object::Stream(s) => visit.extend(s.dict.iter().map(|(_, v)| v)),
            _ => {}
        }
    }
}

fn function_key(doc: &Document, f: &Object) -> String {
    match resolve(doc, f) {
        Object::Stream(s) => format!("{:?}|{:?}", s.dict, decoded(s)),
        other => format!("{other:?}"),
    }
}

/// Las cajas de una página: entre 3 y 14 400 unidades por lado (6.1.13-11).
pub(crate) const BOXES: &[&[u8]] = &[b"MediaBox", b"CropBox", b"BleedBox", b"TrimBox", b"ArtBox"];

pub(crate) fn box_ok(doc: &Document, value: &Object) -> bool {
    let Object::Array(b) = resolve(doc, value) else {
        return false;
    };
    let v: Vec<f32> = b
        .iter()
        .filter_map(|x| resolve(doc, x).as_float().ok())
        .collect();
    if v.len() != 4 {
        return false;
    }
    let (w, h) = ((v[2] - v[0]).abs(), (v[3] - v[1]).abs());
    (3.0..=14_400.0).contains(&w) && (3.0..=14_400.0).contains(&h)
}

fn page_boxes_ok(doc: &Document, page: ObjectId) -> bool {
    let mut node = doc.get_dictionary(page).ok();
    let mut seen = BTreeSet::new();
    for _ in 0..64 {
        let Some(n) = node else { break };
        for key in BOXES {
            if seen.insert(*key)
                && let Ok(value) = n.get(key)
                && !box_ok(doc, value)
            {
                return false;
            }
        }
        node = n.get(b"Parent").ok().and_then(|p| dict(doc, p));
    }
    true
}

/// Recorre todo el documento con el perfil de salida `intent`.
pub(crate) fn scan(doc: &Document, intent: Space) -> Scan {
    let mut scan = Scan::default();
    if doc.objects.len() > MAX_OBJECTS {
        scan.block(LIMITS);
    }
    for object in doc.objects.values() {
        object_checks(doc, object, intent, &mut scan, 0);
    }
    inks(doc, &mut scan);
    for source in sources(doc) {
        let Some(content) = content_of(doc, &source, &mut scan) else {
            continue;
        };
        match source {
            Source::Page(page) => {
                // Solo los que declara la página (6.2.2-2): los heredados se copian antes.
                let own = doc
                    .get_dictionary(page)
                    .ok()
                    .and_then(|p| get(doc, p, b"Resources"))
                    .and_then(|r| r.as_dict().ok());
                walk(doc, &content, own, intent, &mut scan);
            }
            Source::Stream { resources, .. } => {
                walk(doc, &content, resources, intent, &mut scan);
            }
        }
    }
    for &page in doc.get_pages().values() {
        if !page_boxes_ok(doc, page) {
            scan.block(PAGE_SIZE);
        }
    }
    scan
}

// --- Comprobación de la copia ------------------------------------------------------------------

/// Acciones que PDF/A-2 admite (6.5.1-1). `GoToE` también, pero lleva a adjuntos: se quita.
pub(crate) const ALLOWED_ACTIONS: &[&[u8]] = &[
    b"GoTo",
    b"GoToR",
    b"Thread",
    b"URI",
    b"Named",
    b"SubmitForm",
];

pub(crate) const NAMED_ALLOWED: &[&[u8]] = &[b"NextPage", b"PrevPage", b"FirstPage", b"LastPage"];

/// Anotaciones que PDF/A-2 admite (6.3.1-1). `FileAttachment` solo con un adjunto PDF/A (aparte).
pub(crate) const ANNOTATIONS: &[&[u8]] = &[
    b"Text",
    b"Link",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Highlight",
    b"Underline",
    b"Squiggly",
    b"StrikeOut",
    b"Stamp",
    b"Caret",
    b"Ink",
    b"Popup",
    b"FileAttachment",
    b"Widget",
    b"PrinterMark",
    b"Watermark",
    b"Redact",
];

pub(crate) const BLEND_MODES: &[&[u8]] = &[
    b"Normal",
    b"Compatible",
    b"Multiply",
    b"Screen",
    b"Overlay",
    b"Darken",
    b"Lighten",
    b"ColorDodge",
    b"ColorBurn",
    b"HardLight",
    b"SoftLight",
    b"Difference",
    b"Exclusion",
    b"Hue",
    b"Saturation",
    b"Color",
    b"Luminosity",
];

/// Claves que se conservan (ISO 32000-1, tablas 28, 30 y 164–190): las demás se quitan al
/// convertir y no pueden quedar en la copia.
pub(crate) const CATALOG_KEYS: &[&[u8]] = &[
    b"Type",
    b"Version",
    b"Extensions",
    b"Pages",
    b"PageLabels",
    b"Names",
    b"Dests",
    b"ViewerPreferences",
    b"PageLayout",
    b"PageMode",
    b"Outlines",
    b"Threads",
    b"OpenAction",
    b"URI",
    b"AcroForm",
    b"Metadata",
    b"StructTreeRoot",
    b"MarkInfo",
    b"Lang",
    b"OutputIntents",
    b"OCProperties",
    b"Legal",
];

pub(crate) const PAGE_KEYS: &[&[u8]] = &[
    b"Type",
    b"Parent",
    b"LastModified",
    b"Resources",
    b"MediaBox",
    b"CropBox",
    b"BleedBox",
    b"TrimBox",
    b"ArtBox",
    b"BoxColorInfo",
    b"Contents",
    b"Rotate",
    b"Group",
    b"Thumb",
    b"B",
    b"Dur",
    b"Trans",
    b"Annots",
    b"StructParents",
    b"ID",
    b"PZ",
    b"SeparationInfo",
    b"Tabs",
    b"TemplateInstantiated",
    b"UserUnit",
    b"VP",
];

pub(crate) const ANNOTATION_KEYS: &[&[u8]] = &[
    // Comunes.
    b"Type",
    b"Subtype",
    b"Rect",
    b"Contents",
    b"P",
    b"NM",
    b"M",
    b"F",
    b"AP",
    b"AS",
    b"Border",
    b"C",
    b"StructParent",
    b"OC",
    // De marcado.
    b"T",
    b"Popup",
    b"CA",
    b"RC",
    b"CreationDate",
    b"IRT",
    b"Subj",
    b"RT",
    b"IT",
    b"ExData",
    // Por tipo.
    b"Open",
    b"Name",
    b"State",
    b"StateModel",
    b"A",
    b"Dest",
    b"H",
    b"PA",
    b"QuadPoints",
    b"BS",
    b"DA",
    b"Q",
    b"DS",
    b"CL",
    b"BE",
    b"RD",
    b"LE",
    b"L",
    b"IC",
    b"LL",
    b"LLE",
    b"Cap",
    b"LLO",
    b"CP",
    b"Measure",
    b"CO",
    b"Vertices",
    b"Sy",
    b"InkList",
    b"Parent",
    b"FS",
    b"MK",
    b"MN",
    b"FixedPrint",
    b"RO",
    b"OverlayText",
    b"Repeat",
    // De campo (un widget suele ser también su campo).
    b"FT",
    b"Kids",
    b"TU",
    b"TM",
    b"Ff",
    b"V",
    b"DV",
    b"MaxLen",
    b"Opt",
    b"TI",
    b"I",
    b"Lock",
    b"SV",
];

/// Banderas de anotación.
pub(crate) const F_INVISIBLE: i64 = 1;
pub(crate) const F_HIDDEN: i64 = 2;
pub(crate) const F_PRINT: i64 = 4;
pub(crate) const F_NO_VIEW: i64 = 32;
pub(crate) const F_TOGGLE_NO_VIEW: i64 = 256;

/// `true` si la acción `action` (o su cadena `/Next`) no está entre las admitidas.
pub(crate) fn forbidden_action(doc: &Document, action: &Object, depth: usize) -> bool {
    if depth > 32 {
        return true;
    }
    let Some(a) = dict(doc, action) else {
        // Un array de acciones (`/Next`).
        return match resolve(doc, action) {
            Object::Array(items) => items.iter().any(|i| forbidden_action(doc, i, depth + 1)),
            _ => true,
        };
    };
    let kind = name(doc, a, b"S").unwrap_or(b"");
    if !ALLOWED_ACTIONS.contains(&kind)
        || (kind == b"Named" && !name(doc, a, b"N").is_some_and(|n| NAMED_ALLOWED.contains(&n)))
    {
        return true;
    }
    a.get(b"Next")
        .is_ok_and(|next| forbidden_action(doc, next, depth + 1))
}

/// El tipo de campo de un widget, heredado.
pub(crate) fn field_type<'a>(doc: &'a Document, annot: &'a Dictionary) -> Option<&'a [u8]> {
    let mut node = annot;
    for _ in 0..32 {
        if let Some(t) = name(doc, node, b"FT") {
            return Some(t);
        }
        node = dict(doc, node.get(b"Parent").ok()?)?;
    }
    None
}

/// `true` si el rectángulo tiene área.
pub(crate) fn has_area(doc: &Document, annot: &Dictionary) -> bool {
    let Some(Object::Array(r)) = get(doc, annot, b"Rect") else {
        return false;
    };
    let v: Vec<f32> = r
        .iter()
        .filter_map(|x| resolve(doc, x).as_float().ok())
        .collect();
    v.len() == 4 && (v[2] - v[0]).abs() > 0.0 && (v[3] - v[1]).abs() > 0.0
}

/// Lo que falla de una anotación; `None` si cumple.
pub(crate) fn annotation_problem(doc: &Document, annot: &Dictionary) -> Option<&'static str> {
    let subtype = name(doc, annot, b"Subtype").unwrap_or(b"");
    if !ANNOTATIONS.contains(&subtype) {
        return Some("tipo de anotación no admitido");
    }
    if annot
        .iter()
        .any(|(k, _)| !ANNOTATION_KEYS.contains(&k.as_slice()))
    {
        return Some("anotación con claves desconocidas");
    }
    let flags = get(doc, annot, b"F").and_then(|f| f.as_i64().ok());
    match flags {
        None if subtype != b"Popup" => return Some("anotación sin banderas"),
        Some(f)
            if f & F_PRINT == 0
                || f & (F_INVISIBLE | F_HIDDEN | F_NO_VIEW | F_TOGGLE_NO_VIEW) != 0 =>
        {
            return Some("anotación oculta o que no se imprime");
        }
        _ => {}
    }
    if annot.has(b"AA") {
        return Some("anotación con acciones automáticas");
    }
    if subtype == b"Widget" && annot.has(b"A") {
        return Some("widget con acción");
    }
    if annot
        .get(b"A")
        .is_ok_and(|a| dict(doc, a).is_some_and(|x| x.has(b"S")) && forbidden_action(doc, a, 0))
    {
        return Some("anotación con una acción prohibida");
    }
    let ap = get(doc, annot, b"AP").and_then(|a| a.as_dict().ok());
    match ap {
        None if subtype != b"Popup" && subtype != b"Link" && has_area(doc, annot) => {
            Some("anotación sin apariencia")
        }
        None => None,
        Some(ap) => {
            if ap.len() != 1 || !ap.has(b"N") {
                return Some("apariencia con más que /N");
            }
            let normal = ap.get(b"N").map(|n| resolve(doc, n));
            let button = subtype == b"Widget" && field_type(doc, annot) == Some(b"Btn");
            match normal {
                Ok(Object::Dictionary(states)) if button && !states.is_empty() => None,
                Ok(Object::Stream(_)) if !button => None,
                _ => Some("apariencia /N del tipo que no toca"),
            }
        }
    }
}

/// `true` si un perfil vale como perfil de salida (6.2.3-1).
pub(crate) fn output_profile_ok(profile: &[u8]) -> bool {
    matches!(profile.get(12..16), Some(b"prtr" | b"mntr"))
        && Space::from_profile(profile).is_some()
        && profile.get(8).is_some_and(|&v| v < 5)
}

/// El perfil de salida PDF/A del documento: su espacio de color y el objeto del perfil. `None`
/// si no hay ninguno `GTS_PDFA1` con perfil; `Err` si hay perfiles distintos, alguno no vale o
/// no se puede leer.
pub(crate) fn output_intent(doc: &Document) -> Result<Option<(Space, ObjectId)>, String> {
    let Some(intents) = doc
        .catalog()
        .ok()
        .and_then(|c| get(doc, c, b"OutputIntents"))
        .and_then(|i| i.as_array().ok())
    else {
        return Ok(None);
    };
    let mut profile_id: Option<ObjectId> = None;
    let mut pdfa = None;
    for intent in intents {
        let d = dict(doc, intent).ok_or("OutputIntent ilegible")?;
        if d.has(b"DestOutputProfileRef") {
            return Err("OutputIntent con DestOutputProfileRef".to_owned());
        }
        let Ok(Object::Reference(id)) = d.get(b"DestOutputProfile") else {
            continue;
        };
        // 6.2.3-2: el mismo objeto, no solo los mismos bytes.
        if profile_id.is_some_and(|p| p != *id) {
            return Err("perfiles de salida distintos".to_owned());
        }
        profile_id = Some(*id);
        let stream = doc
            .get_object(*id)
            .ok()
            .and_then(|p| p.as_stream().ok())
            .ok_or("perfil de salida ilegible")?;
        let profile = decoded(stream).ok_or("perfil de salida ilegible")?;
        if !output_profile_ok(&profile) {
            return Err("perfil de salida no válido".to_owned());
        }
        let space = Space::from_profile(&profile).ok_or("perfil de salida no válido")?;
        if get(doc, &stream.dict, b"N").and_then(|n| n.as_i64().ok()) != Some(space.components()) {
            return Err("perfil de salida con /N incorrecto".to_owned());
        }
        if name(doc, d, b"S") == Some(b"GTS_PDFA1") && pdfa.is_none() {
            pdfa = Some((space, *id));
        }
    }
    Ok(pdfa)
}

/// Todas las comprobaciones de la copia. `Err` dice la primera que falla (sin contenido del
/// documento).
pub(crate) fn audit(doc: &Document) -> Result<(), String> {
    audit_level(doc, 0)
}

fn audit_level(doc: &Document, depth: usize) -> Result<(), String> {
    if doc.trailer.has(b"Encrypt") {
        return Err("cifrado".to_owned());
    }
    match doc.trailer.get(b"ID") {
        Ok(Object::Array(id)) if id.len() == 2 => {}
        _ => return Err("sin /ID".to_owned()),
    }
    if !matches!(doc.version.as_str(), "1.4" | "1.5" | "1.6" | "1.7") {
        return Err("versión de PDF".to_owned());
    }
    let catalog = doc.catalog().map_err(|_| "sin catálogo")?;
    if let Some((k, _)) = catalog
        .iter()
        .find(|(k, _)| !CATALOG_KEYS.contains(&k.as_slice()))
    {
        return Err(format!("catálogo con /{}", String::from_utf8_lossy(k)));
    }

    // Metadatos.
    let metadata = get(doc, catalog, b"Metadata")
        .and_then(|m| m.as_stream().ok())
        .ok_or("sin metadatos XMP")?;
    if metadata.dict.has(b"Filter")
        || name(doc, &metadata.dict, b"Type") != Some(b"Metadata")
        || name(doc, &metadata.dict, b"Subtype") != Some(b"XML")
    {
        return Err("flujo de metadatos".to_owned());
    }
    xmp::check(&metadata.content, &xmp::read_info(doc))?;

    let (intent, _) = output_intent(doc)?.ok_or("sin OutputIntent")?;

    if catalog
        .get(b"OpenAction")
        .is_ok_and(|a| dict(doc, a).is_some_and(|x| x.has(b"S")) && forbidden_action(doc, a, 0))
    {
        return Err("acción de apertura prohibida".to_owned());
    }
    if let Some(names) = get(doc, catalog, b"Names").and_then(|n| n.as_dict().ok())
        && (names.has(b"JavaScript") || names.has(b"AlternatePresentations"))
    {
        return Err("JavaScript o presentaciones alternativas".to_owned());
    }
    if let Some(form) = get(doc, catalog, b"AcroForm").and_then(|f| f.as_dict().ok())
        && (form.has(b"XFA")
            || matches!(
                get(doc, form, b"NeedAppearances"),
                Some(Object::Boolean(true))
            ))
    {
        return Err("formulario con XFA o NeedAppearances".to_owned());
    }
    audit_layers(doc, catalog)?;

    // Páginas y anotaciones.
    for &page in doc.get_pages().values() {
        let p = doc.get_dictionary(page).map_err(|_| "página ilegible")?;
        if let Some((k, _)) = p.iter().find(|(k, _)| !PAGE_KEYS.contains(&k.as_slice())) {
            return Err(format!("página con /{}", String::from_utf8_lossy(k)));
        }
        for annot in doc.get_page_annotations(page).unwrap_or_default() {
            if let Some(problem) = annotation_problem(doc, annot) {
                return Err(problem.to_owned());
            }
        }
    }

    // Cada objeto.
    for object in doc.objects.values() {
        let d = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => {
                for key in [&b"F"[..], b"FFilter", b"FDecodeParms"] {
                    if s.dict.has(key) {
                        return Err("flujo con datos externos".to_owned());
                    }
                }
                &s.dict
            }
            _ => continue,
        };
        audit_dict(doc, d, catalog, depth)?;
    }

    // Lo que se dibuja.
    let scanned = scan(doc, intent);
    if let Some(b) = scanned.blockers.first() {
        return Err(b.clone());
    }
    for &id in &scanned.fonts {
        let font = doc.get_dictionary(id).map_err(|_| "fuente ilegible")?;
        let used = scanned.used.get(&id).cloned().unwrap_or_default();
        audit_font(doc, font, &used)?;
    }
    Ok(())
}

/// Capas (6.9): cada configuración con nombre único y sin `/AS`, y `/Order` con todas.
fn audit_layers(doc: &Document, catalog: &Dictionary) -> Result<(), String> {
    let Some(oc) = get(doc, catalog, b"OCProperties").and_then(|o| o.as_dict().ok()) else {
        return Ok(());
    };
    let all: BTreeSet<ObjectId> = get(doc, oc, b"OCGs")
        .and_then(|g| g.as_array().ok())
        .map(|g| g.iter().filter_map(|x| x.as_reference().ok()).collect())
        .unwrap_or_default();
    let mut configs: Vec<&Object> = oc.get(b"D").into_iter().collect();
    if let Some(Object::Array(list)) = get(doc, oc, b"Configs") {
        configs.extend(list);
    }
    let mut names = BTreeSet::new();
    for c in configs {
        let c = dict(doc, c).ok_or("configuración de capas ilegible")?;
        let name = get(doc, c, b"Name")
            .and_then(|n| n.as_str().ok())
            .filter(|n| !n.is_empty())
            .ok_or("configuración de capas sin nombre")?;
        if !names.insert(name.to_vec()) || c.has(b"AS") {
            return Err("configuración de capas".to_owned());
        }
        if let Some(Object::Array(order)) = get(doc, c, b"Order") {
            let mut listed = BTreeSet::new();
            let mut stack: Vec<&Object> = order.iter().collect();
            while let Some(item) = stack.pop() {
                match item {
                    Object::Reference(id) => {
                        if let Ok(Object::Array(inner)) = doc.get_object(*id) {
                            stack.extend(inner.iter());
                        } else {
                            listed.insert(*id);
                        }
                    }
                    Object::Array(inner) => stack.extend(inner.iter()),
                    _ => {}
                }
            }
            if !all.is_subset(&listed) {
                return Err("Order sin todas las capas".to_owned());
            }
        }
    }
    Ok(())
}

fn audit_dict(
    doc: &Document,
    d: &Dictionary,
    catalog: &Dictionary,
    depth: usize,
) -> Result<(), String> {
    if d.has(b"Metadata") && !std::ptr::eq(d, catalog) && name(doc, d, b"Type") != Some(b"Catalog")
    {
        return Err("metadatos en un objeto".to_owned());
    }
    if d.has(b"EF") {
        audit_attachment(doc, d, depth)?;
    }
    if d.has(b"S") && name(doc, d, b"Type").is_none_or(|t| t == b"Action") && is_action(doc, d) {
        let kind = name(doc, d, b"S").unwrap_or(b"");
        if !ALLOWED_ACTIONS.contains(&kind) {
            return Err("acción prohibida".to_owned());
        }
    }
    // `/A` también son los atributos de un elemento de estructura: solo cuenta si es una acción.
    for key in [&b"A"[..], b"OpenAction"] {
        if d.get(key)
            .is_ok_and(|a| dict(doc, a).is_some_and(|x| x.has(b"S")) && forbidden_action(doc, a, 0))
        {
            return Err("acción prohibida".to_owned());
        }
    }
    if d.has(b"AA") || d.has(b"PieceInfo") || d.has(b"AF") || d.has(b"PresSteps") {
        return Err("acciones automáticas o datos privados".to_owned());
    }
    match name(doc, d, b"Subtype") {
        Some(b"Image") => {
            if d.has(b"Alternates")
                || d.has(b"OPI")
                || matches!(get(doc, d, b"Interpolate"), Some(Object::Boolean(true)))
                || name(doc, d, b"Intent").is_some_and(|i| !INTENTS.contains(&i))
            {
                return Err("imagen".to_owned());
            }
        }
        Some(b"Form") if d.has(b"OPI") || d.has(b"Ref") || d.has(b"PS") => {
            return Err("formulario con OPI, Ref o PS".to_owned());
        }
        _ => {}
    }
    if d.has(b"TR")
        || d.has(b"HTP")
        || d.has(b"HT")
        || d.get(b"TR2")
            .is_ok_and(|t| resolve(doc, t).as_name().ok() != Some(b"Default"))
        || name(doc, d, b"RI").is_some_and(|i| !INTENTS.contains(&i))
        || get(doc, d, b"OPM").and_then(|o| o.as_i64().ok()) == Some(1)
    {
        return Err("estado gráfico".to_owned());
    }
    if let Some(bm) = get(doc, d, b"BM") {
        let modes: Vec<&[u8]> = match bm {
            Object::Name(n) => vec![n],
            Object::Array(a) => a.iter().filter_map(|n| n.as_name().ok()).collect(),
            _ => vec![&b""[..]],
        };
        if modes.iter().any(|m| !BLEND_MODES.contains(m)) {
            return Err("modo de fusión".to_owned());
        }
    }
    if name(doc, d, b"Type") == Some(b"FontDescriptor")
        && (d.has(b"CharSet") || d.has(b"CIDSet") || d.has(b"FontFile") || d.has(b"FontFile3"))
    {
        return Err("descriptor de fuente que no se puede comprobar".to_owned());
    }
    if d.has(b"Requirements") || d.has(b"Perms") || d.has(b"Collection") {
        return Err("Requirements, Perms o Collection".to_owned());
    }
    for key in [
        &b"BleedBox"[..],
        b"TrimBox",
        b"ArtBox",
        b"MediaBox",
        b"CropBox",
    ] {
        if (name(doc, d, b"Type") == Some(b"Page") || name(doc, d, b"Type") == Some(b"Pages"))
            && let Ok(b) = d.get(key)
            && !box_ok(doc, b)
        {
            return Err("caja de página".to_owned());
        }
    }
    Ok(())
}

/// Un diccionario con `/S` que es una acción (no un grupo de transparencia, una etiqueta de
/// página, un elemento de estructura…).
pub(crate) fn is_action(doc: &Document, d: &Dictionary) -> bool {
    name(doc, d, b"Type") == Some(b"Action")
        || d.has(b"Next")
        || d.has(b"URI")
        || d.has(b"JS")
        || matches!(
            name(doc, d, b"S"),
            Some(
                b"Launch"
                    | b"Sound"
                    | b"Movie"
                    | b"ResetForm"
                    | b"ImportData"
                    | b"JavaScript"
                    | b"Hide"
                    | b"SetOCGState"
                    | b"Rendition"
                    | b"GoTo3DView"
                    | b"GoToE"
                    | b"RichMediaExecute"
                    | b"GoTo"
                    | b"GoToR"
                    | b"Thread"
                    | b"URI"
                    | b"Named"
                    | b"SubmitForm"
            )
        )
}

/// Un adjunto (6.8): con `/F` y `/UF`, y un PDF que cumple PDF/A-2b (sin adjuntos a su vez).
fn audit_attachment(doc: &Document, spec: &Dictionary, depth: usize) -> Result<(), String> {
    if depth > 0 {
        return Err("adjunto dentro de un adjunto".to_owned());
    }
    if !spec.has(b"F") || !spec.has(b"UF") {
        return Err("adjunto sin /F o /UF".to_owned());
    }
    let ef = get(doc, spec, b"EF")
        .and_then(|e| e.as_dict().ok())
        .ok_or("adjunto ilegible")?;
    for (_, file) in ef.iter() {
        let bytes = resolve(doc, file)
            .as_stream()
            .ok()
            .and_then(decoded)
            .ok_or("adjunto ilegible")?;
        let inner = Document::load_mem(&bytes).map_err(|_| "adjunto que no es PDF")?;
        audit_level(&inner, depth + 1).map_err(|e| format!("adjunto que no es PDF/A ({e})"))?;
    }
    Ok(())
}

fn program<'a>(doc: &'a Document, descriptor: &'a Dictionary) -> Option<Vec<u8>> {
    get(doc, descriptor, b"FontFile2")
        .and_then(|f| f.as_stream().ok())
        .and_then(decoded)
}

/// El nombre de una fuente, para los mensajes.
pub(crate) fn font_name(doc: &Document, font: &Dictionary) -> String {
    let base = name(doc, font, b"BaseFont").unwrap_or(b"(sin nombre)");
    let base = String::from_utf8_lossy(base);
    base.split_once('+').map_or(&*base, |(_, n)| n).to_owned()
}

/// La fuente cumple PDF/A-2b en todo lo que se puede comprobar aquí, y no tiene nada que no se
/// pueda comprobar: Type 3 con sus glifos; TrueType simples y CID TrueType (Identity) incrustadas
/// con codificación, `cmap`, glifos y anchos coherentes. Type 1, CFF, CMaps incrustadas o con
/// nombre: no se pueden comprobar.
pub(crate) fn audit_font(
    doc: &Document,
    font: &Dictionary,
    used: &BTreeSet<u16>,
) -> Result<(), String> {
    if name(doc, font, b"Type") != Some(b"Font") {
        return Err("fuente sin /Type /Font".to_owned());
    }
    match name(doc, font, b"Subtype") {
        Some(b"Type3") => audit_type3(doc, font, used),
        Some(b"TrueType") => {
            if name(doc, font, b"BaseFont").is_none() {
                return Err("sin /BaseFont".to_owned());
            }
            let descriptor = get(doc, font, b"FontDescriptor")
                .and_then(|d| d.as_dict().ok())
                .ok_or("sin descriptor")?;
            let program = program(doc, descriptor).ok_or("TrueType sin incrustar")?;
            fonts::verify_simple(doc, font, &program, used)
        }
        Some(b"Type0") => {
            if name(doc, font, b"BaseFont").is_none() {
                return Err("sin /BaseFont".to_owned());
            }
            match get(doc, font, b"Encoding") {
                Some(Object::Name(n)) if n == b"Identity-H" || n == b"Identity-V" => {}
                _ => return Err("CMap que no se puede comprobar".to_owned()),
            }
            let cid = get(doc, font, b"DescendantFonts")
                .and_then(|d| d.as_array().ok())
                .and_then(|d| d.first())
                .and_then(|d| dict(doc, d))
                .ok_or("fuente CID sin descendiente")?;
            if name(doc, cid, b"Subtype") != Some(b"CIDFontType2") {
                return Err("fuente CID que no es TrueType".to_owned());
            }
            if name(doc, cid, b"BaseFont").is_none() || !cid.has(b"CIDToGIDMap") {
                return Err("fuente CID incompleta".to_owned());
            }
            let descriptor = get(doc, cid, b"FontDescriptor")
                .and_then(|d| d.as_dict().ok())
                .ok_or("sin descriptor")?;
            let program = program(doc, descriptor).ok_or("CID sin incrustar")?;
            fonts::verify_cid(doc, cid, &program, used)
        }
        Some(b"Type1" | b"MMType1") => {
            Err("Type 1 sin incrustar o que no se puede comprobar".to_owned())
        }
        _ => Err("tipo de fuente no admitido".to_owned()),
    }
}

/// Type 3: codificación con `Differences`, anchos completos y cada código usado con su glifo (y
/// no `.notdef`).
fn audit_type3(doc: &Document, font: &Dictionary, used: &BTreeSet<u16>) -> Result<(), String> {
    let first = get(doc, font, b"FirstChar")
        .and_then(|f| f.as_i64().ok())
        .ok_or("sin FirstChar")?;
    let last = get(doc, font, b"LastChar")
        .and_then(|f| f.as_i64().ok())
        .ok_or("sin LastChar")?;
    let widths = get(doc, font, b"Widths")
        .and_then(|w| w.as_array().ok())
        .ok_or("sin Widths")?;
    if i64::try_from(widths.len()).ok() != Some(last - first + 1) {
        return Err("Widths no cuadra con FirstChar y LastChar".to_owned());
    }
    let procs = get(doc, font, b"CharProcs")
        .and_then(|p| p.as_dict().ok())
        .ok_or("sin CharProcs")?;
    let encoding = get(doc, font, b"Encoding")
        .and_then(|e| e.as_dict().ok())
        .ok_or("Type 3 sin codificación")?;
    let mut names: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
    if let Some(Object::Array(diff)) = get(doc, encoding, b"Differences") {
        let mut code: Option<u16> = None;
        for item in diff {
            match item {
                Object::Integer(i) => code = u16::try_from(*i).ok(),
                Object::Name(n) => {
                    let c = code.ok_or("Differences ilegible")?;
                    names.insert(c, n.clone());
                    code = c.checked_add(1);
                }
                _ => return Err("Differences ilegible".to_owned()),
            }
        }
    }
    for code in used {
        let name = names.get(code).ok_or("código de Type 3 sin glifo")?;
        if name == b".notdef" || !procs.has(name) {
            return Err("código de Type 3 sin glifo".to_owned());
        }
        if i64::from(*code) < first || i64::from(*code) > last {
            return Err("código de Type 3 fuera de FirstChar y LastChar".to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lopdf::{Stream, dictionary};

    use super::*;

    fn doc_with(content: &str) -> Document {
        let mut d = Document::with_version("1.7");
        let tree = d.new_object_id();
        let font = d.add_object(
            dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
        );
        let c = d.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let page = d.add_object(dictionary! {
            "Type" => "Page", "Parent" => tree, "Contents" => c,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        });
        d.objects.insert(
            tree,
            dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
        );
        let cat = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        d.trailer.set("Root", cat);
        d
    }

    #[test]
    fn collects_codes_and_blocks_cmyk_and_unknown_operators() {
        let d = doc_with("BT /F1 12 Tf (ab) Tj [(c) 10 (d)] TJ ET q 1 0 0 rg Q");
        let s = scan(&d, Space::Rgb);
        assert!(s.blockers.is_empty(), "{:?}", s.blockers);
        assert_eq!(s.fonts.len(), 1);
        let used = s.used.values().next().unwrap();
        assert_eq!(
            used.iter()
                .map(|&c| u8::try_from(c).unwrap())
                .collect::<Vec<u8>>(),
            b"abcd"
        );

        assert_eq!(scan(&d, Space::Cmyk).blockers, [RGB]);
        assert_eq!(scan(&doc_with("0 0 0 1 k"), Space::Rgb).blockers, [CMYK]);
        assert_eq!(
            scan(&doc_with("/DeviceCMYK cs"), Space::Rgb).blockers,
            [CMYK]
        );
        assert_eq!(
            scan(&doc_with("1 0 0 1 0 0 PS"), Space::Rgb).blockers,
            [POSTSCRIPT]
        );
        assert_eq!(
            scan(&doc_with("BX 1 raro EX"), Space::Rgb).blockers,
            [OPERATOR]
        );
        assert_eq!(
            scan(
                &doc_with("BI /W 1 /H 1 /CS /CMYK /BPC 8 ID \x00\x00\x00\x00 EI"),
                Space::Rgb
            )
            .blockers,
            [CMYK]
        );
        assert_eq!(
            scan(&doc_with("BT (a) Tj ET"), Space::Rgb).blockers,
            [FONTLESS]
        );
        assert_eq!(
            scan(
                &doc_with("BI /W 1 /H 1 /CS /G /BPC 8 /F /LZW ID ab EI"),
                Space::Rgb
            )
            .blockers,
            [INLINE]
        );
    }

    #[test]
    fn blocks_what_exceeds_the_limits() {
        let deep = format!("{} {}", "q ".repeat(29), "Q ".repeat(29));
        assert_eq!(scan(&doc_with(&deep), Space::Rgb).blockers, [LIMITS]);
        let mut d = doc_with("");
        d.add_object(Object::Name(vec![b'a'; 128]));
        assert_eq!(scan(&d, Space::Rgb).blockers, [LIMITS]);
        let mut d = doc_with("");
        d.add_object(Object::Integer(1 << 40));
        assert_eq!(scan(&d, Space::Rgb).blockers, [LIMITS]);
        let mut d = doc_with("");
        d.add_object(Object::Name(b"a\xE9".to_vec()));
        assert_eq!(scan(&d, Space::Rgb).blockers, [UTF8]);
        assert!(audit(&doc_with("")).is_err());
    }

    #[test]
    fn annotation_rules() {
        let d = Document::with_version("1.7");
        let ok = lopdf::dictionary! {
            "Subtype" => "Square", "F" => 4,
            "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "AP" => lopdf::dictionary! { "N" => Stream::new(Dictionary::new(), Vec::new()) },
        };
        assert_eq!(annotation_problem(&d, &ok), None);
        let mut hidden = ok.clone();
        hidden.set("F", 6);
        assert!(annotation_problem(&d, &hidden).is_some());
        let mut bare = ok.clone();
        bare.remove(b"AP");
        assert!(annotation_problem(&d, &bare).is_some());
        let mut link = bare.clone();
        link.set("Subtype", "Link");
        assert_eq!(annotation_problem(&d, &link), None);
        let mut odd = ok.clone();
        odd.set("Privada", 1);
        assert!(annotation_problem(&d, &odd).is_some());
        let mut movie = ok;
        movie.set("Subtype", "Movie");
        assert!(annotation_problem(&d, &movie).is_some());
    }
}
