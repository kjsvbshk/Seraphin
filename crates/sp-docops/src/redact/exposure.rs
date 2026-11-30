//! Qué comparte una página con las tachadas.
//!
//! Una imagen, un formulario, un flujo de contenido, una fuente Type 3 o unos símbolos JBIG2 que
//! usa una página tachada pueden llevar lo tachado, se vea o no en las demás. Quien comparta algo
//! de eso (el mismo objeto o, en imágenes y flujos, una copia byte a byte) pasa a ser imagen.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::rebuild::{PageSource, dict_of, name_of, plain, resolve, resource};
use super::scan::{Token, operations};

/// Formularios dentro de formularios que se siguen.
const MAX_DEPTH: usize = 32;
/// Flujos más pequeños que esto no se comparan (un `q` suelto, un píxel).
const MIN_COMPARED: usize = 64;

/// Lo que dibuja una página.
#[derive(Default)]
pub(super) struct Marks {
    objects: HashSet<ObjectId>,
    data: HashSet<Vec<u8>>,
    /// Tiene contenido en capas.
    pub layered: bool,
    /// No se pudo revisar entera.
    incomplete: bool,
}

impl Marks {
    pub fn add(&mut self, other: Self) {
        self.objects.extend(other.objects);
        self.data.extend(other.data);
        self.layered |= other.layered;
        self.incomplete |= other.incomplete;
    }

    /// `true` si comparten algo, o no se puede asegurar que no.
    pub fn shares(&self, redacted: &Self) -> bool {
        self.incomplete
            || redacted.incomplete
            || !self.objects.is_disjoint(&redacted.objects)
            || !self.data.is_disjoint(&redacted.data)
    }

    fn data(&mut self, bytes: &[u8]) {
        if bytes.len() >= MIN_COMPARED {
            self.data.insert(bytes.to_vec());
        }
    }
}

struct Walk<'a> {
    doc: &'a Document,
    marks: Marks,
    /// Objetos ya recorridos (basta una vez, y corta los ciclos).
    seen: HashSet<ObjectId>,
}

impl Walk<'_> {
    fn content(&mut self, content: &[u8], resources: &Dictionary, depth: usize) {
        if depth > MAX_DEPTH {
            self.marks.incomplete = true;
            return;
        }
        let doc = self.doc;
        for operation in operations(content) {
            match operation.operator.as_slice() {
                b"BI" => {
                    if let Some((_, data)) = &operation.inline {
                        self.marks.data(data);
                    }
                }
                b"BDC" | b"DP"
                    if operation.operands.first().and_then(Token::name) == Some(b"OC") =>
                {
                    self.marks.layered = true;
                }
                _ => {}
            }
            let Some((category, name)) = operation.resource() else {
                continue;
            };
            let Some(value) = resource(doc, resources, category, name) else {
                continue;
            };
            match category {
                b"XObject" | b"Pattern" | b"Shading" => self.drawn(value, resources, depth),
                b"Font" => self.font(value, resources, depth),
                b"ExtGState" => {
                    let group = dict_of(doc, value)
                        .and_then(|g| dict_of(doc, g.get(b"SMask").ok()?))
                        .and_then(|mask| mask.get(b"G").ok());
                    if let Some(group) = group {
                        self.drawn(group, resources, depth);
                    }
                }
                _ => {}
            }
        }
    }

    /// Una imagen, un formulario, un patrón o un degradado.
    fn drawn(&mut self, value: &Object, resources: &Dictionary, depth: usize) {
        let doc = self.doc;
        if let Object::Reference(id) = value {
            self.marks.objects.insert(*id);
            if !self.seen.insert(*id) {
                return;
            }
        }
        let Ok(stream) = resolve(doc, value).as_stream() else {
            return;
        };
        if stream.dict.has(b"OC") {
            self.marks.layered = true;
        }
        if name_of(doc, &stream.dict, b"Subtype") == b"Image" {
            self.image(stream, depth);
            return;
        }
        let own = stream
            .dict
            .get(b"Resources")
            .ok()
            .and_then(|r| dict_of(doc, r));
        let content = plain(stream);
        // Un degradado no es contenido: sus datos no son operadores.
        if !stream.dict.has(b"ShadingType") {
            self.content(&content, own.unwrap_or(resources), depth + 1);
        }
    }

    fn image(&mut self, stream: &Stream, depth: usize) {
        let doc = self.doc;
        self.marks.data(&stream.content);
        // La máscara dice tanto como la imagen (un escaneado puede guardar así el texto).
        for key in [&b"SMask"[..], b"Mask"] {
            if let Ok(Object::Reference(id)) = stream.dict.get(key) {
                self.marks.objects.insert(*id);
                if depth < MAX_DEPTH
                    && self.seen.insert(*id)
                    && let Ok(mask) = doc.get_object(*id).and_then(Object::as_stream)
                {
                    self.image(mask, depth + 1);
                }
            }
        }
        let parameters = stream
            .dict
            .get(b"DecodeParms")
            .ok()
            .map(|p| resolve(doc, p));
        let all: Vec<&Object> = match parameters {
            Some(Object::Array(items)) => items.iter().collect(),
            Some(other) => vec![other],
            None => Vec::new(),
        };
        for entry in all {
            let globals = dict_of(doc, entry).and_then(|d| d.get(b"JBIG2Globals").ok());
            if let Some(globals) = globals {
                if let Object::Reference(id) = globals {
                    self.marks.objects.insert(*id);
                }
                if let Ok(symbols) = resolve(doc, globals).as_stream() {
                    self.marks.data(&symbols.content);
                }
            }
        }
    }

    /// Solo las Type 3 importan: sus glifos son dibujos.
    fn font(&mut self, value: &Object, resources: &Dictionary, depth: usize) {
        let doc = self.doc;
        let Some(font) = dict_of(doc, value) else {
            return;
        };
        if name_of(doc, font, b"Subtype") != b"Type3" {
            return;
        }
        if let Object::Reference(id) = value {
            self.marks.objects.insert(*id);
            if !self.seen.insert(*id) {
                return;
            }
        }
        let own = font.get(b"Resources").ok().and_then(|r| dict_of(doc, r));
        let procs = font.get(b"CharProcs").ok().and_then(|p| dict_of(doc, p));
        for (_, glyph) in procs.into_iter().flat_map(Dictionary::iter) {
            if let Object::Reference(id) = glyph {
                self.marks.objects.insert(*id);
            }
            if let Ok(glyph) = resolve(doc, glyph).as_stream() {
                let content = plain(glyph);
                self.marks.data(&content);
                self.content(&content, own.unwrap_or(resources), depth + 1);
            }
        }
    }
}

pub(super) fn marks(doc: &Document, page: &PageSource) -> Marks {
    let mut walk = Walk {
        doc,
        marks: Marks::default(),
        seen: HashSet::new(),
    };
    // Los flujos de contenido de la página, si llevan algo.
    for &id in &page.content_ids {
        if let Ok(stream) = doc.get_object(id).and_then(Object::as_stream)
            && stream.content.len() >= MIN_COMPARED
        {
            walk.marks.objects.insert(id);
        }
    }
    walk.marks.data(&page.content);
    walk.content(&page.content, &page.resources, 0);
    walk.marks
}
