//! Armar la copia **desde cero**: un documento nuevo al que solo entra lo que se nombra aquí.
//!
//! No se parte del original ni de `qpdf --empty --pages`: comprobado con qpdf 12.4.2 que este
//! arrastra desde las páginas que no se eligen las notas alcanzables por respuestas, los patrones
//! de recursos comunes y los hilos de artículo. Aquí, de cada página que se conserva, se copian su
//! contenido, los recursos que ese contenido nombra (con sus claves conocidas) y sus enlaces
//! rehechos; de las demás, una imagen. Ni catálogo, ni anotaciones, ni formularios, ni nada que
//! no cuelgue de eso.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::SpResult;

use super::raster::{Picture, Shape};
use super::scan::{CATEGORIES, operations};
use crate::objects::unreviewable;

/// Formularios dentro de formularios que se siguen.
const MAX_DEPTH: usize = 32;

/// Claves que nunca se copian: guardan datos que no se ven.
const NEVER: [&[u8]; 15] = [
    b"Metadata",
    b"PieceInfo",
    b"AF",
    b"LastModified",
    b"OPI",
    b"StructParent",
    b"StructParents",
    b"Ref",
    b"Alternates",
    b"PtData",
    b"AA",
    b"A",
    b"OC",
    b"Parent",
    b"Thumb",
];
/// Diccionarios que no son un recurso: si algo los señala, se queda sin ellos.
const FOREIGN: [&[u8]; 11] = [
    b"Page",
    b"Pages",
    b"Catalog",
    b"Annot",
    b"Filespec",
    b"EmbeddedFile",
    b"Outlines",
    b"StructTreeRoot",
    b"StructElem",
    b"Metadata",
    b"Sig",
];
const IMAGE: [&[u8]; 17] = [
    b"Type",
    b"Subtype",
    b"Width",
    b"Height",
    b"ColorSpace",
    b"BitsPerComponent",
    b"ImageMask",
    b"Mask",
    b"Decode",
    b"Interpolate",
    b"SMask",
    b"Filter",
    b"DecodeParms",
    b"Intent",
    b"Matte",
    b"SMaskInData",
    b"Length",
];
const FORM: [&[u8]; 10] = [
    b"Type",
    b"Subtype",
    b"FormType",
    b"BBox",
    b"Matrix",
    b"Resources",
    b"Group",
    b"Filter",
    b"DecodeParms",
    b"Length",
];
const FONT: [&[u8]; 20] = [
    b"Type",
    b"Subtype",
    b"BaseFont",
    b"Encoding",
    b"ToUnicode",
    b"FirstChar",
    b"LastChar",
    b"Widths",
    b"FontDescriptor",
    b"DescendantFonts",
    b"CIDToGIDMap",
    b"CIDSystemInfo",
    b"DW",
    b"W",
    b"DW2",
    b"W2",
    b"CharProcs",
    b"FontBBox",
    b"FontMatrix",
    b"Resources",
];
/// Sin `CharSet` ni `CIDSet`: listan los glifos usados en todo el documento.
const DESCRIPTOR: [&[u8]; 22] = [
    b"Type",
    b"FontName",
    b"FontFamily",
    b"FontStretch",
    b"FontWeight",
    b"Flags",
    b"FontBBox",
    b"ItalicAngle",
    b"Ascent",
    b"Descent",
    b"Leading",
    b"CapHeight",
    b"XHeight",
    b"StemV",
    b"StemH",
    b"AvgWidth",
    b"MaxWidth",
    b"MissingWidth",
    b"FontFile",
    b"FontFile2",
    b"FontFile3",
    b"Style",
];
const PATTERN: [&[u8]; 14] = [
    b"Type",
    b"PatternType",
    b"PaintType",
    b"TilingType",
    b"BBox",
    b"XStep",
    b"YStep",
    b"Matrix",
    b"Resources",
    b"Shading",
    b"ExtGState",
    b"Filter",
    b"DecodeParms",
    b"Length",
];
const GSTATE: [&[u8]; 26] = [
    b"Type", b"LW", b"LC", b"LJ", b"ML", b"D", b"RI", b"OP", b"op", b"OPM", b"Font", b"BG", b"BG2",
    b"UCR", b"UCR2", b"TR", b"TR2", b"HT", b"FL", b"SM", b"SA", b"BM", b"SMask", b"CA", b"ca",
    b"AIS",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Generic,
    XObject,
    Font,
    Descriptor,
    Pattern,
    GState,
    Properties,
}

fn category_kind(category: &[u8]) -> Kind {
    match category {
        b"XObject" => Kind::XObject,
        b"Font" => Kind::Font,
        b"Pattern" => Kind::Pattern,
        b"ExtGState" => Kind::GState,
        b"Properties" => Kind::Properties,
        _ => Kind::Generic,
    }
}

/// `value`, o el objeto al que apunta.
pub(super) fn resolve<'a>(doc: &'a Document, value: &'a Object) -> &'a Object {
    doc.dereference(value).map_or(value, |(_, found)| found)
}

/// El diccionario de `value`, sea un diccionario o un flujo.
pub(super) fn dict_of<'a>(doc: &'a Document, value: &'a Object) -> Option<&'a Dictionary> {
    match resolve(doc, value) {
        Object::Dictionary(dict) => Some(dict),
        Object::Stream(stream) => Some(&stream.dict),
        _ => None,
    }
}

pub(super) fn name_of<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> &'a [u8] {
    dict.get(key)
        .ok()
        .and_then(|v| resolve(doc, v).as_name().ok())
        .unwrap_or_default()
}

/// El recurso `name` de la categoría `category`.
pub(super) fn resource<'a>(
    doc: &'a Document,
    resources: &'a Dictionary,
    category: &[u8],
    name: &[u8],
) -> Option<&'a Object> {
    dict_of(doc, resources.get(category).ok()?)?.get(name).ok()
}

/// `key` en la página o en sus antepasados.
fn inherited<'a>(doc: &'a Document, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut node = page;
    for _ in 0..MAX_DEPTH {
        if let Ok(value) = node.get(key) {
            return Some(resolve(doc, value));
        }
        node = dict_of(doc, node.get(b"Parent").ok()?)?;
    }
    None
}

/// Una página del documento de partida.
pub(super) struct PageSource {
    pub id: ObjectId,
    pub resources: Dictionary,
    /// Todos sus flujos de contenido, uno tras otro.
    pub content: Vec<u8>,
    pub content_ids: BTreeSet<ObjectId>,
}

/// # Errors
/// `InvalidOutput` si el contenido no se puede leer (qpdf no pudo descomprimirlo).
pub(super) fn page_source(doc: &Document, id: ObjectId) -> SpResult<PageSource> {
    let page = doc.get_dictionary(id).map_err(|_| unreviewable())?;
    let resources = inherited(doc, page, b"Resources")
        .and_then(|r| r.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    let mut parts: Vec<&Object> = Vec::new();
    if let Ok(contents) = page.get(b"Contents") {
        match resolve(doc, contents) {
            Object::Array(items) => parts.extend(items),
            _ => parts.push(contents),
        }
    }
    let mut content = Vec::new();
    let mut content_ids = BTreeSet::new();
    for part in parts {
        if let Object::Reference(id) = part {
            content_ids.insert(*id);
        }
        match resolve(doc, part) {
            Object::Stream(stream) if !stream.dict.has(b"Filter") => {
                content.extend_from_slice(&stream.content);
                content.push(b'\n');
            }
            Object::Null => {}
            _ => return Err(unreviewable()),
        }
    }
    Ok(PageSource {
        id,
        resources,
        content,
        content_ids,
    })
}

/// Los nombres de recursos usados, por categoría.
type Used = BTreeMap<&'static [u8], BTreeSet<Vec<u8>>>;

/// Lo que `content` nombra en `resources`, incluido lo que piden los formularios, patrones y
/// fuentes Type 3 que no traen recursos propios (usan los de quien los llama).
fn used_names(
    doc: &Document,
    content: &[u8],
    resources: &Dictionary,
    used: &mut Used,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) {
    for operation in operations(content) {
        let Some((category, name)) = operation.resource() else {
            continue;
        };
        used.entry(category).or_default().insert(name.to_vec());
        let Some(Object::Reference(id)) = resource(doc, resources, category, name) else {
            continue;
        };
        if depth >= MAX_DEPTH || !seen.insert(*id) {
            continue;
        }
        let Ok(object) = doc.get_object(*id) else {
            continue;
        };
        let streams: Vec<&Stream> = match object {
            Object::Stream(stream) if !stream.dict.has(b"Resources") => vec![stream],
            Object::Dictionary(font)
                if name_of(doc, font, b"Subtype") == b"Type3" && !font.has(b"Resources") =>
            {
                font.get(b"CharProcs")
                    .ok()
                    .and_then(|p| dict_of(doc, p))
                    .map(|procs| {
                        procs
                            .iter()
                            .filter_map(|(_, p)| resolve(doc, p).as_stream().ok())
                            .collect()
                    })
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };
        for stream in streams {
            // Las imágenes no tienen contenido que leer.
            if name_of(doc, &stream.dict, b"Subtype") != b"Image" {
                let plain = plain(stream);
                used_names(doc, &plain, resources, used, seen, depth + 1);
            }
        }
    }
}

/// Los datos de un flujo, descomprimidos si se puede.
pub(super) fn plain(stream: &Stream) -> Vec<u8> {
    if stream.dict.has(b"Filter") {
        stream
            .decompressed_content()
            .unwrap_or_else(|_| stream.content.clone())
    } else {
        stream.content.clone()
    }
}

/// Un enlace que se va a rehacer.
pub(super) enum Target {
    Uri(Vec<u8>),
    /// Página de destino (índice base 0) y el resto del destino (`/XYZ 0 0 0`).
    Page(usize, Vec<Object>),
}

/// Lo que se puede decir de un enlace de una página conservada.
pub(super) struct Link {
    pub dict: Dictionary,
    pub target: Target,
}

/// El valor de `name` en el árbol de nombres `node`.
fn in_name_tree<'a>(
    doc: &'a Document,
    node: &'a Object,
    name: &[u8],
    depth: usize,
) -> Option<&'a Object> {
    let node = dict_of(doc, node)?;
    if let Some(pairs) = node
        .get(b"Names")
        .ok()
        .and_then(|n| resolve(doc, n).as_array().ok())
    {
        for pair in pairs.chunks(2) {
            let [key, value] = pair else { continue };
            if resolve(doc, key).as_str().is_ok_and(|k| k == name) {
                return Some(value);
            }
        }
    }
    let kids = resolve(doc, node.get(b"Kids").ok()?).as_array().ok()?;
    kids.iter()
        .take_while(|_| depth < MAX_DEPTH)
        .find_map(|kid| in_name_tree(doc, kid, name, depth + 1))
}

/// El destino como lista: directo, con nombre o dentro de `/D`.
fn destination<'a>(doc: &'a Document, value: &'a Object) -> Option<&'a Vec<Object>> {
    let catalog = doc.catalog().ok()?;
    let mut value = resolve(doc, value);
    for _ in 0..4 {
        value = match value {
            Object::Array(items) => return Some(items),
            Object::Name(name) => {
                let dests = dict_of(doc, catalog.get(b"Dests").ok()?)?;
                resolve(doc, dests.get(name).ok()?)
            }
            Object::String(name, _) => {
                let names = dict_of(doc, catalog.get(b"Names").ok()?)?;
                resolve(doc, in_name_tree(doc, names.get(b"Dests").ok()?, name, 0)?)
            }
            Object::Dictionary(dict) => resolve(doc, dict.get(b"D").ok()?),
            _ => return None,
        };
    }
    None
}

/// Solo números (o listas de números): lo que puede llevar el aspecto de un enlace.
fn numbers(doc: &Document, value: &Object, depth: usize) -> Option<Object> {
    match resolve(doc, value) {
        n @ (Object::Integer(_) | Object::Real(_) | Object::Null) => Some(n.clone()),
        Object::Array(items) if depth < 3 => items
            .iter()
            .map(|v| numbers(doc, v, depth + 1))
            .collect::<Option<Vec<_>>>()
            .map(Object::Array),
        _ => None,
    }
}

/// Los enlaces de la página y si se ha descartado alguno. `pages` da el índice de cada objeto de
/// página.
pub(super) fn links(
    doc: &Document,
    page: ObjectId,
    pages: &HashMap<ObjectId, usize>,
) -> (Vec<Link>, bool) {
    let mut found = Vec::new();
    let mut dropped = false;
    let annotations = doc
        .get_dictionary(page)
        .ok()
        .and_then(|p| p.get(b"Annots").ok())
        .and_then(|a| resolve(doc, a).as_array().ok());
    for annotation in annotations.into_iter().flatten() {
        let Some(annotation) = dict_of(doc, annotation) else {
            continue;
        };
        if name_of(doc, annotation, b"Subtype") != b"Link" {
            continue;
        }
        let action = annotation.get(b"A").ok().and_then(|a| dict_of(doc, a));
        let wanted = match action {
            Some(action) => match name_of(doc, action, b"S") {
                b"URI" => action
                    .get(b"URI")
                    .ok()
                    .and_then(|u| resolve(doc, u).as_str().ok())
                    .map(|u| Target::Uri(u.to_vec())),
                b"GoTo" => action.get(b"D").ok().and_then(|d| internal(doc, d, pages)),
                _ => None,
            },
            None => annotation
                .get(b"Dest")
                .ok()
                .and_then(|d| internal(doc, d, pages)),
        };
        let mut dict = dictionary! { "Type" => "Annot", "Subtype" => "Link" };
        for key in [&b"Rect"[..], b"Border", b"C", b"QuadPoints", b"F"] {
            if let Some(value) = annotation.get(key).ok().and_then(|v| numbers(doc, v, 0)) {
                dict.set(key, value);
            }
        }
        if let Ok(Object::Name(highlight)) = annotation.get(b"H") {
            dict.set("H", Object::Name(highlight.clone()));
        }
        match wanted {
            Some(target) if dict.has(b"Rect") => found.push(Link { dict, target }),
            _ => dropped = true,
        }
    }
    (found, dropped)
}

fn internal(doc: &Document, value: &Object, pages: &HashMap<ObjectId, usize>) -> Option<Target> {
    let items = destination(doc, value)?;
    let Object::Reference(page) = items.first()? else {
        return None;
    };
    let rest = items[1..]
        .iter()
        .map(|v| match resolve(doc, v) {
            n @ (Object::Integer(_) | Object::Real(_) | Object::Name(_) | Object::Null) => {
                Some(n.clone())
            }
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Target::Page(*pages.get(page)?, rest))
}

/// La copia que se está armando.
pub(super) struct Builder<'a> {
    src: &'a Document,
    dst: Document,
    done: HashMap<(ObjectId, Kind), ObjectId>,
    tree: ObjectId,
    /// Una por página, reservadas desde el principio para que los enlaces puedan señalarlas.
    pages: Vec<ObjectId>,
}

impl<'a> Builder<'a> {
    pub fn new(src: &'a Document, pages: usize) -> Self {
        let mut dst = Document::with_version(src.version.clone());
        let tree = dst.new_object_id();
        let pages = (0..pages).map(|_| dst.new_object_id()).collect();
        Self {
            src,
            dst,
            done: HashMap::new(),
            tree,
            pages,
        }
    }

    /// La página `index` es `picture` llenando una hoja de las medidas de `shape`.
    pub fn image_page(&mut self, index: usize, picture: Picture, shape: &Shape) {
        let (w, h) = shape.size;
        let (colors, space) = if picture.gray {
            (1, "DeviceGray")
        } else {
            (3, "DeviceRGB")
        };
        let mut dict = dictionary! {
            "Type" => "XObject", "Subtype" => "Image",
            "Width" => i64::from(picture.width), "Height" => i64::from(picture.height),
            "ColorSpace" => space, "BitsPerComponent" => 8,
        };
        if picture.jpeg {
            dict.set("Filter", "DCTDecode");
        } else {
            dict.set("Filter", "FlateDecode");
            dict.set(
                "DecodeParms",
                dictionary! {
                    "Predictor" => 12, "Colors" => colors, "Columns" => i64::from(picture.width),
                },
            );
        }
        let image = self.dst.add_object(Stream::new(dict, picture.data));
        let content = self.dst.add_object(Stream::new(
            Dictionary::new(),
            format!("q {w:.4} 0 0 {h:.4} 0 0 cm /Im Do Q").into_bytes(),
        ));
        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => self.tree,
            "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im" => image } },
            "Contents" => content,
        };
        if (shape.unit - 1.0).abs() > f64::EPSILON {
            page.set("UserUnit", shape.unit as f32);
        }
        self.dst.objects.insert(self.pages[index], page.into());
    }

    /// La página `index` tal como es: su contenido, lo que este nombra y sus enlaces.
    ///
    /// # Errors
    /// `InvalidOutput` si no se puede leer.
    pub fn kept_page(
        &mut self,
        index: usize,
        source: &PageSource,
        links: Vec<Link>,
    ) -> SpResult<()> {
        let src = self.src;
        let original = src.get_dictionary(source.id).map_err(|_| unreviewable())?;
        let mut page = dictionary! { "Type" => "Page", "Parent" => self.tree };
        for key in [
            &b"MediaBox"[..],
            b"CropBox",
            b"BleedBox",
            b"TrimBox",
            b"ArtBox",
            b"Rotate",
            b"UserUnit",
        ] {
            if let Some(value) = inherited(src, original, key) {
                // `TrimBox` y compañía no se heredan, pero los antepasados no son páginas.
                let value = numbers(src, value, 0).ok_or_else(unreviewable)?;
                page.set(key, value);
            }
        }
        if let Ok(group) = original.get(b"Group") {
            let group = self.copy(group, Kind::Generic, 0);
            page.set("Group", group);
        }
        let mut used = Used::new();
        used_names(
            src,
            &source.content,
            &source.resources,
            &mut used,
            &mut HashSet::new(),
            0,
        );
        let resources = self.resources(&source.resources, &used, 0);
        page.set("Resources", resources);
        let content = self
            .dst
            .add_object(Stream::new(Dictionary::new(), source.content.clone()));
        page.set("Contents", content);
        let annotations: Vec<Object> = links
            .into_iter()
            .map(|mut link| {
                match link.target {
                    Target::Uri(uri) => {
                        link.dict.set(
                            "A",
                            dictionary! { "S" => "URI", "URI" => Object::string_literal(uri) },
                        );
                    }
                    Target::Page(target, rest) => {
                        let mut dest = vec![Object::Reference(self.pages[target])];
                        dest.extend(rest);
                        link.dict.set("Dest", dest);
                    }
                }
                self.dst.add_object(link.dict).into()
            })
            .collect();
        if !annotations.is_empty() {
            page.set("Annots", annotations);
        }
        self.dst.objects.insert(self.pages[index], page.into());
        Ok(())
    }

    pub fn finish(mut self) -> Document {
        let count = i64::try_from(self.pages.len()).unwrap_or(i64::MAX);
        let kids: Vec<Object> = self.pages.iter().map(|&id| id.into()).collect();
        self.dst.objects.insert(
            self.tree,
            dictionary! { "Type" => "Pages", "Count" => count, "Kids" => kids }.into(),
        );
        let catalog = self
            .dst
            .add_object(dictionary! { "Type" => "Catalog", "Pages" => self.tree });
        self.dst.trailer.set("Root", catalog);
        self.dst
    }

    /// Solo los recursos que se usan.
    fn resources(&mut self, resources: &Dictionary, used: &Used, depth: usize) -> Dictionary {
        let src = self.src;
        let mut kept = Dictionary::new();
        for category in CATEGORIES {
            let Some(entries) = resources.get(category).ok().and_then(|c| dict_of(src, c)) else {
                continue;
            };
            let mut chosen = Dictionary::new();
            for (name, value) in entries.iter() {
                // Los espacios por defecto se usan sin nombrarlos.
                let implicit = category == b"ColorSpace" && name.starts_with(b"Default");
                if implicit || used.get(category).is_some_and(|n| n.contains(name)) {
                    let value = self.copy(value, category_kind(category), depth + 1);
                    chosen.set(name.clone(), value);
                }
            }
            if !chosen.is_empty() {
                kept.set(category, chosen);
            }
        }
        if let Ok(sets) = resources.get(b"ProcSet") {
            let sets = self.copy(sets, Kind::Generic, depth + 1);
            kept.set("ProcSet", sets);
        }
        kept
    }

    fn copy(&mut self, value: &Object, kind: Kind, depth: usize) -> Object {
        let src = self.src;
        if depth > MAX_DEPTH * 2 {
            return Object::Null;
        }
        match value {
            Object::Reference(id) => {
                if let Some(&new) = self.done.get(&(*id, kind)) {
                    return Object::Reference(new);
                }
                let Ok(object) = src.get_object(*id) else {
                    return Object::Null;
                };
                // Reservado antes de copiar: corta los ciclos.
                let new = self.dst.new_object_id();
                self.done.insert((*id, kind), new);
                let copy = self.copy(object, kind, depth + 1);
                self.dst.objects.insert(new, copy);
                Object::Reference(new)
            }
            Object::Array(items) => Object::Array(
                items
                    .iter()
                    .map(|v| self.copy(v, kind, depth + 1))
                    .collect(),
            ),
            Object::Dictionary(dict) => match self.dictionary(dict, kind, None, depth) {
                Some(dict) => Object::Dictionary(dict),
                None => Object::Null,
            },
            Object::Stream(stream) => {
                match self.dictionary(&stream.dict, kind, Some(stream), depth) {
                    Some(dict) => {
                        let mut copy = Stream::new(dict, stream.content.clone());
                        copy.allows_compression = true;
                        Object::Stream(copy)
                    }
                    None => Object::Null,
                }
            }
            other => other.clone(),
        }
    }

    /// Las claves de `dict` que pasan a la copia. `None` si no es un recurso.
    fn dictionary(
        &mut self,
        dict: &Dictionary,
        kind: Kind,
        stream: Option<&Stream>,
        depth: usize,
    ) -> Option<Dictionary> {
        let src = self.src;
        let of_type = name_of(src, dict, b"Type");
        if FOREIGN.contains(&of_type) {
            return None;
        }
        if kind == Kind::Properties {
            return Some(self.properties(dict));
        }
        let subtype = name_of(src, dict, b"Subtype");
        let allowed: Option<&[&[u8]]> = match kind {
            Kind::XObject => match subtype {
                b"Image" => Some(&IMAGE),
                b"Form" => Some(&FORM),
                _ => return None,
            },
            Kind::Font => Some(&FONT),
            Kind::Descriptor => Some(&DESCRIPTOR),
            Kind::Pattern => Some(&PATTERN),
            Kind::GState => Some(&GSTATE),
            Kind::Generic | Kind::Properties => None,
        };
        let mut copy = Dictionary::new();
        for (key, value) in dict.iter() {
            let key = key.as_slice();
            let wanted = match allowed {
                // `TK` y `UseBlackPtComp` no caben en la lista de estados gráficos.
                Some(keys) => {
                    keys.contains(&key)
                        || (kind == Kind::GState && matches!(key, b"TK" | b"UseBlackPtComp"))
                }
                None => !NEVER.contains(&key),
            };
            if !wanted || key == b"Length" {
                continue;
            }
            let value = match (kind, key) {
                (Kind::XObject | Kind::Pattern | Kind::Font, b"Resources") => {
                    let Some(resources) = dict_of(src, value) else {
                        continue;
                    };
                    let used = self.content_names(dict, resources, stream);
                    Object::Dictionary(self.resources(resources, &used, depth + 1))
                }
                (Kind::XObject, b"SMask" | b"Mask") => self.copy(value, Kind::XObject, depth + 1),
                (Kind::Font, b"DescendantFonts") => {
                    let fonts = resolve(src, value).clone();
                    self.copy(&fonts, Kind::Font, depth + 1)
                }
                (Kind::Font, b"FontDescriptor") => self.copy(value, Kind::Descriptor, depth + 1),
                (Kind::Font, b"CharProcs") => {
                    let mut procs = Dictionary::new();
                    for (name, glyph) in dict_of(src, value).into_iter().flat_map(Dictionary::iter)
                    {
                        let glyph = self.copy(glyph, Kind::Generic, depth + 1);
                        procs.set(name.clone(), glyph);
                    }
                    Object::Dictionary(procs)
                }
                (Kind::Pattern, b"ExtGState") => self.copy(value, Kind::GState, depth + 1),
                (Kind::GState, b"Font") => match resolve(src, value).as_array() {
                    Ok(items) if items.len() == 2 => {
                        let font = self.copy(&items[0], Kind::Font, depth + 1);
                        Object::Array(vec![font, resolve(src, &items[1]).clone()])
                    }
                    _ => continue,
                },
                (Kind::GState, b"SMask") => match dict_of(src, value) {
                    Some(mask) => {
                        let mut kept = Dictionary::new();
                        for key in [&b"Type"[..], b"S", b"BC", b"TR"] {
                            if let Ok(value) = mask.get(key) {
                                let value = self.copy(value, Kind::Generic, depth + 1);
                                kept.set(key, value);
                            }
                        }
                        if let Ok(group) = mask.get(b"G") {
                            let group = self.copy(group, Kind::XObject, depth + 1);
                            kept.set("G", group);
                        }
                        Object::Dictionary(kept)
                    }
                    // `/None`.
                    None => resolve(src, value).clone(),
                },
                _ => self.copy(value, Kind::Generic, depth + 1),
            };
            copy.set(key, value);
        }
        Some(copy)
    }

    /// Lo que nombra el contenido de un formulario, un patrón o una fuente Type 3.
    fn content_names(
        &self,
        dict: &Dictionary,
        resources: &Dictionary,
        stream: Option<&Stream>,
    ) -> Used {
        let src = self.src;
        let mut used = Used::new();
        let mut seen = HashSet::new();
        if let Some(stream) = stream {
            used_names(src, &plain(stream), resources, &mut used, &mut seen, 0);
        }
        let procs = dict.get(b"CharProcs").ok().and_then(|p| dict_of(src, p));
        for (_, glyph) in procs.into_iter().flat_map(Dictionary::iter) {
            if let Ok(glyph) = resolve(src, glyph).as_stream() {
                used_names(src, &plain(glyph), resources, &mut used, &mut seen, 0);
            }
        }
        used
    }

    /// Una lista de propiedades de contenido marcado: lo justo para que se vea y se lea igual.
    fn properties(&mut self, dict: &Dictionary) -> Dictionary {
        let src = self.src;
        if matches!(name_of(src, dict, b"Type"), b"OCG" | b"OCMD") {
            return dictionary! { "Type" => "OCG", "Name" => Object::string_literal("") };
        }
        let mut kept = Dictionary::new();
        for key in [&b"MCID"[..], b"ActualText"] {
            if let Ok(value) = dict.get(key) {
                kept.set(key, resolve(src, value).clone());
            }
        }
        kept
    }
}
