//! La comprobación de la copia que conserva texto: que ningún objeto lleve una palabra tachada.
//!
//! Se miran las cadenas y los nombres de todos los diccionarios y los datos de los flujos, salvo
//! los que no son texto (imágenes, fuentes, perfiles de color y tablas de caracteres). Lo escrito
//! con números de glifo no se ve aquí: para eso está el texto que lee PDFium.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::rebuild::{dict_of, name_of, plain, resolve};
use super::scan::{Token, operations};
use super::words::Words;

/// Nombres del propio formato: están en cualquier PDF y no dicen nada del usuario.
const STANDARD: &str = "Type Subtype Page Pages Parent Kids Count Catalog Contents Resources \
    MediaBox CropBox BleedBox TrimBox ArtBox Rotate UserUnit Group Annots XObject Font Pattern \
    Shading ExtGState ColorSpace Properties ProcSet Filter Length Width Height Image Form FormType \
    BBox Matrix Transparency DeviceRGB DeviceGray DeviceCMYK CalGray CalRGB ICCBased Indexed \
    Separation DeviceN Alternate Range Domain Function FunctionType ShadingType PatternType \
    PaintType TilingType XStep YStep Coords Extend Bounds Encode Decode Size BitsPerSample Order \
    BitsPerComponent BitsPerCoordinate BitsPerFlag Background AntiAlias WhitePoint BlackPoint \
    Gamma ImageMask Mask SMask SMaskInData Interpolate Intent Matte DecodeParms Predictor Colors \
    Columns Rows BlackIs1 EncodedByteAlign EndOfLine EndOfBlock ColorTransform EarlyChange \
    JBIG2Globals FlateDecode DCTDecode CCITTFaxDecode JBIG2Decode JPXDecode LZWDecode \
    ASCII85Decode ASCIIHexDecode RunLengthDecode Perceptual RelativeColorimetric \
    AbsoluteColorimetric Saturation Type0 Type1 Type3 Type1C TrueType MMType1 CIDFontType0 \
    CIDFontType2 CIDFontType0C OpenType BaseFont Encoding ToUnicode FirstChar LastChar Widths \
    FontDescriptor DescendantFonts CIDToGIDMap CIDSystemInfo Registry Ordering Supplement \
    CharProcs FontBBox FontMatrix FontName FontFamily FontStretch FontWeight Flags ItalicAngle \
    Ascent Descent Leading CapHeight XHeight StemV StemH AvgWidth MaxWidth MissingWidth FontFile \
    FontFile2 FontFile3 Style Length1 Length2 Length3 Identity Identity-H Identity-V \
    WinAnsiEncoding MacRomanEncoding MacExpertEncoding StandardEncoding BaseEncoding Differences \
    CMapName CMap UseCMap WMode Normal Compatible Multiply Screen Overlay Darken Lighten \
    ColorDodge ColorBurn HardLight SoftLight Difference Exclusion None Alpha Luminosity Default \
    DefaultRGB DefaultGray DefaultCMYK Annot Link Rect Border QuadPoints Dest Action XYZ Fit \
    FitH FitV FitR FitB FitBH FitBV Name MCID ActualText Span Artifact Figure Link Document Sect \
    Part Caption Table TBody THead TFoot Note Reference Quote Code Formula Text PDF ImageB ImageC \
    ImageI Root Info Lang UseBlackPtComp HalftoneType Frequency Angle SpotFunction Round";

/// Las palabras tachadas, con lo que hace falta para buscarlas en un documento.
pub(super) struct Search<'a> {
    words: &'a Words,
    standard: HashSet<&'static [u8]>,
}

impl<'a> Search<'a> {
    pub fn new(words: &'a Words) -> Self {
        Self {
            words,
            standard: STANDARD.split_whitespace().map(str::as_bytes).collect(),
        }
    }

    fn name(&self, name: &[u8]) -> bool {
        !self.standard.contains(name) && self.words.in_bytes(name)
    }

    /// Lo que hay en `value` sin seguir referencias.
    fn direct(&self, value: &Object) -> bool {
        match value {
            Object::String(bytes, _) => self.words.in_bytes(bytes),
            Object::Name(name) => self.name(name),
            Object::Array(items) => items.iter().any(|v| self.direct(v)),
            Object::Dictionary(dict) => self.dictionary(dict),
            _ => false,
        }
    }

    fn dictionary(&self, dict: &Dictionary) -> bool {
        dict.iter().any(|(key, value)| {
            self.name(key)
                // Nombres de colecciones de caracteres («Adobe»).
                || key.as_slice() != b"CIDSystemInfo" && self.direct(value)
        })
    }

    fn content(&self, data: &[u8]) -> bool {
        // Todo el texto seguido: una palabra puede ir repartida entre varias órdenes.
        let mut joined = Vec::new();
        for operation in operations(data) {
            for token in &operation.operands {
                match token {
                    Token::Str(text) => {
                        if self.words.in_bytes(text) {
                            return true;
                        }
                        joined.extend_from_slice(text);
                    }
                    Token::Name(name) if self.name(name) => return true,
                    Token::Comment(text) if self.words.in_bytes(text) => return true,
                    _ => {}
                }
            }
        }
        self.words.in_bytes(&joined)
    }

    fn object(&self, id: ObjectId, object: &Object, kinds: &Kinds, doc: &Document) -> bool {
        let Object::Stream(stream) = object else {
            return self.direct(object);
        };
        if self.dictionary(&stream.dict) {
            return true;
        }
        let subtype = name_of(doc, &stream.dict, b"Subtype");
        let kind = name_of(doc, &stream.dict, b"Type");
        if subtype == b"Image" || kind == b"CMap" || kinds.binary.contains(&id) {
            return false;
        }
        let data = plain(stream);
        if kinds.content.contains(&id) || subtype == b"Form" || stream.dict.has(b"PatternType") {
            self.content(&data)
        } else {
            self.words.in_bytes(&data)
        }
    }

    /// `true` si algún objeto de lo que cuelga de la página `page` (sin subir al árbol ni pasar a
    /// otras páginas) lleva alguna palabra.
    pub fn in_page(&self, doc: &Document, kinds: &Kinds, page: ObjectId) -> bool {
        let mut pending = vec![page];
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Ok(object) = doc.get_object(id) else {
                continue;
            };
            let is_page = object
                .as_dict()
                .is_ok_and(|d| d.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"Page"));
            if is_page && id != page {
                continue;
            }
            if self.object(id, object, kinds, doc) {
                return true;
            }
            references(object, is_page, &mut pending);
        }
        false
    }

    /// `true` si algún objeto de `doc` lleva alguna.
    pub fn anywhere(&self, doc: &Document) -> bool {
        let kinds = kinds(doc);
        // Sin `/ID`, que son bytes al azar.
        doc.trailer
            .iter()
            .any(|(key, value)| key.as_slice() != b"ID" && self.direct(value))
            || doc
                .objects
                .iter()
                .any(|(&id, object)| self.object(id, object, &kinds, doc))
    }
}

/// Las referencias de `object`; de una página, sin `/Parent`.
fn references(object: &Object, is_page: bool, into: &mut Vec<ObjectId>) {
    match object {
        Object::Reference(id) => into.push(*id),
        Object::Array(items) => items.iter().for_each(|v| references(v, false, into)),
        Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) => {
            for (key, value) in dict.iter() {
                if !(is_page && key.as_slice() == b"Parent") {
                    references(value, false, into);
                }
            }
        }
        _ => {}
    }
}

/// Los flujos de un documento, según lo que llevan.
#[derive(Default)]
pub(super) struct Kinds {
    /// Operadores de dibujo: se buscan sus cadenas, nombres y comentarios.
    content: HashSet<ObjectId>,
    /// No son texto.
    binary: HashSet<ObjectId>,
}

pub(super) fn kinds(doc: &Document) -> Kinds {
    let mut kinds = Kinds::default();
    let mark = |set: &mut HashSet<ObjectId>, value: &Object| match value {
        Object::Reference(id) => {
            set.insert(*id);
        }
        Object::Array(items) => set.extend(items.iter().filter_map(|v| v.as_reference().ok())),
        _ => {}
    };
    for object in doc.objects.values() {
        match object {
            // `[/ICCBased 5 0 R]`.
            Object::Array(items) => mark_profile(items, &mut kinds.binary),
            Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) => {
                if let Ok(contents) = dict.get(b"Contents") {
                    mark(&mut kinds.content, contents);
                    mark(&mut kinds.content, resolve(doc, contents));
                }
                if let Some(procs) = dict.get(b"CharProcs").ok().and_then(|p| dict_of(doc, p)) {
                    for (_, glyph) in procs.iter() {
                        mark(&mut kinds.content, glyph);
                    }
                }
                for key in [
                    &b"FontFile"[..],
                    b"FontFile2",
                    b"FontFile3",
                    b"ToUnicode",
                    b"CIDToGIDMap",
                    b"Encoding",
                    b"JBIG2Globals",
                ] {
                    if let Ok(value) = dict.get(key) {
                        mark(&mut kinds.binary, value);
                    }
                }
                // Los perfiles escritos dentro de un diccionario.
                for (_, value) in dict.iter() {
                    if let Object::Array(items) = value {
                        mark_profile(items, &mut kinds.binary);
                    }
                }
            }
            _ => {}
        }
    }
    kinds
}

fn mark_profile(items: &[Object], binary: &mut HashSet<ObjectId>) {
    if let [Object::Name(kind), Object::Reference(id)] = items
        && kind == b"ICCBased"
    {
        binary.insert(*id);
    }
}
