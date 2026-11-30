//! A qué tamaño se dibuja cada imagen: se siguen los operadores `q`, `Q`, `cm` y `Do` de las
//! páginas, sus formularios y sus patrones de mosaico.
//!
//! Falla en cerrado:
//! - lo que se dibuja en un espacio que no se mide (anotaciones, fuentes Type3, máscaras suaves) y
//!   lo que alcanza un contenido con dudas de lectura (imágenes en línea, cadenas sin cerrar…)
//!   queda marcado como [`Use::fixed`];
//! - se deja de medir ([`Usage::gave_up`]) si un contenido no se puede descomprimir con seguridad
//!   (filtro raro o indirecto, Flate cortado), si no se sabe **qué** se dibuja (un nombre que no
//!   está en los recursos de quien lo usa, que `PDFium` buscaría en los de la página; un destino
//!   sin `/Subtype` directo) o si se pasa de algún tope de memoria o trabajo.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use flate2::{Decompress, FlushDecompress, Status};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use sp_core::{JobCtx, SpError, SpResult};

/// Formularios y patrones anidados que se siguen.
const MAX_DEPTH: usize = 12;
/// Tope de un flujo de contenido descomprimido (y de los de una página juntos).
const MAX_CONTENT: usize = 16 << 20;
/// Bytes de contenido que se descomprimen en todo el documento.
const MAX_DECODED: usize = 256 << 20;
/// Operadores de una página (unos 40 bytes cada uno, más su nombre); se sueltan al terminarla.
const MAX_PAGE_OPS: usize = 1_000_000;
/// Operadores de formularios y patrones, que se guardan: en todo el documento.
const MAX_KEPT_OPS: usize = 1_000_000;
/// `q` sin cerrar a la vez.
const MAX_STATES: usize = 4096;
/// Operadores ejecutados y entradas de recursos miradas en todo el documento.
const MAX_STEPS: usize = 20_000_000;
/// Cada cuántos pasos se mira si se ha cancelado.
const CHECK_EVERY: usize = 4096;
/// Filtros encadenados que se deshacen.
const MAX_FILTERS: usize = 4;
/// Largo de un nombre (el límite del PDF son 127 bytes).
const MAX_NAME: usize = 127;
/// Antepasados que se siguen buscando lo heredado.
const MAX_PARENTS: usize = 64;

/// La parte lineal de una matriz del PDF: `[a, b, c, d]`.
type Matrix = [f64; 4];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0];

/// Dónde se dibuja una imagen. Las medidas son en pulgadas y las mayores de todos sus usos.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Use {
    /// Lado largo de la mayor página que la dibuja.
    pub page_long: f64,
    /// Lo que mide dibujado su ancho y su alto.
    pub width: f64,
    pub height: f64,
    /// Hay algún uso que no se puede medir: no se toca.
    pub fixed: bool,
}

#[derive(Debug, PartialEq)]
enum Op {
    Save,
    Restore,
    Transform(Matrix),
    Draw(Vec<u8>),
    /// `scn`/`SCN` con un nombre: un patrón.
    Paint(Vec<u8>),
}

/// Lo que importa de un flujo de contenido.
#[derive(Debug)]
struct Content {
    ops: Vec<Op>,
    /// Se ha entendido entero.
    sure: bool,
}

/// Lo que se ha podido saber.
#[derive(Debug, Default)]
pub(crate) struct Usage {
    /// Las imágenes que dibujan las páginas. Las que no aparecen no se usan en ninguna.
    pub images: HashMap<ObjectId, Use>,
    /// Se dejó de medir: de ninguna imagen se sabe a qué tamaño se ve y `images` va vacío.
    pub gave_up: bool,
}

/// Por qué se deja de recorrer.
enum Stop {
    GiveUp,
    Failed(SpError),
}

impl From<SpError> for Stop {
    fn from(error: SpError) -> Self {
        Self::Failed(error)
    }
}

type Walk = Result<(), Stop>;

/// Recorre las páginas de `doc`.
///
/// # Errors
/// `Cancelled` y `Timeout`.
pub(crate) fn find(doc: &Document, ctx: &JobCtx) -> SpResult<Usage> {
    let mut walker = Walker {
        doc,
        ctx,
        uses: HashMap::new(),
        parsed: HashMap::new(),
        tainted: HashSet::new(),
        active: Vec::new(),
        page_resources: empty(),
        page_long: 0.0,
        decoded: 0,
        kept: 0,
        steps: 0,
    };
    match walker.document() {
        Ok(()) => Ok(Usage {
            images: walker.uses,
            gave_up: false,
        }),
        Err(Stop::GiveUp) => Ok(Usage {
            images: HashMap::new(),
            gave_up: true,
        }),
        Err(Stop::Failed(error)) => Err(error),
    }
}

/// Un diccionario vacío para lo que no tiene recursos.
fn empty() -> &'static Dictionary {
    static EMPTY: std::sync::LazyLock<Dictionary> = std::sync::LazyLock::new(Dictionary::new);
    &EMPTY
}

struct Walker<'a> {
    doc: &'a Document,
    ctx: &'a JobCtx,
    uses: HashMap<ObjectId, Use>,
    /// Formularios y patrones ya leídos: sus operadores cuentan en `kept`.
    parsed: HashMap<ObjectId, Rc<Content>>,
    tainted: HashSet<ObjectId>,
    /// Formularios y patrones que se están recorriendo (para no seguir ciclos).
    active: Vec<ObjectId>,
    /// Recursos de la página en curso: donde `PDFium` busca lo que no encuentra.
    page_resources: &'a Dictionary,
    /// Lado largo, en pulgadas, de la página que se está recorriendo.
    page_long: f64,
    decoded: usize,
    kept: usize,
    steps: usize,
}

impl<'a> Walker<'a> {
    fn resolve(&self, object: &'a Object) -> Option<&'a Object> {
        self.doc.dereference(object).ok().map(|(_, o)| o)
    }

    fn dict(&self, object: Option<&'a Object>) -> Option<&'a Dictionary> {
        match self.resolve(object?)? {
            Object::Dictionary(dict) => Some(dict),
            Object::Stream(stream) => Some(&stream.dict),
            _ => None,
        }
    }

    fn inherited(&self, page: ObjectId, key: &[u8]) -> Option<&'a Object> {
        let mut node = self.doc.get_dictionary(page).ok()?;
        for _ in 0..MAX_PARENTS {
            if let Ok(value) = node.get(key) {
                return self.resolve(value);
            }
            let parent = node.get(b"Parent").and_then(Object::as_reference).ok()?;
            node = self.doc.get_dictionary(parent).ok()?;
        }
        None
    }

    fn numbers<const N: usize>(&self, object: &'a Object) -> Option<[f64; N]> {
        let items = self.resolve(object)?.as_array().ok()?;
        let mut out = [0.0; N];
        if items.len() != N {
            return None;
        }
        for (slot, item) in out.iter_mut().zip(items) {
            *slot = f64::from(self.resolve(item)?.as_float().ok()?);
        }
        Some(out)
    }

    /// Cuenta trabajo hecho.
    fn step(&mut self, count: usize) -> Walk {
        let before = self.steps;
        self.steps = self.steps.saturating_add(count);
        if before / CHECK_EVERY != self.steps / CHECK_EVERY {
            self.ctx.check()?;
        }
        if self.steps > MAX_STEPS {
            return Err(Stop::GiveUp);
        }
        Ok(())
    }

    fn document(&mut self) -> Walk {
        for page in self.doc.get_pages().into_values() {
            self.ctx.check()?;
            self.page(page)?;
        }
        // Las apariencias que pueda generar un visor a partir del formulario.
        if let Some(defaults) = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| self.dict(c.get(b"AcroForm").ok()))
            .and_then(|form| form.get(b"DR").ok())
        {
            self.taint(defaults)?;
        }
        Ok(())
    }

    fn page(&mut self, page: ObjectId) -> Walk {
        let media = self
            .inherited(page, b"MediaBox")
            .and_then(|o| self.numbers::<4>(o));
        let long = media.map_or(792.0, |[x0, y0, x1, y1]| {
            (x1 - x0).abs().max((y1 - y0).abs())
        });
        let dict = self.doc.get_dictionary(page).map_err(|_| Stop::GiveUp)?;
        let unit = match dict.get(b"UserUnit") {
            Err(_) => 1.0,
            Ok(value) => match self.resolve(value).and_then(|v| v.as_float().ok()) {
                Some(unit) if unit.is_finite() && unit > 0.0 => f64::from(unit),
                _ => return Err(Stop::GiveUp),
            },
        };
        let inches = unit / 72.0;
        self.page_long = long * inches;

        let resources = match self.inherited(page, b"Resources") {
            Some(Object::Dictionary(resources)) => resources,
            _ => empty(),
        };
        self.page_resources = resources;
        let content = self.page_content(dict)?;
        self.walk(&content, resources, [inches, 0.0, 0.0, inches], 0)?;

        // Las anotaciones encajan su apariencia en un recuadro: no se miden.
        let annotations = dict.get(b"Annots").ok().and_then(|a| self.resolve(a));
        let Some(Object::Array(annotations)) = annotations else {
            return Ok(());
        };
        for annotation in annotations {
            self.step(1)?;
            let Some(appearance) = self.dict(Some(annotation)).and_then(|a| a.get(b"AP").ok())
            else {
                continue;
            };
            self.taint(appearance)?;
            if self.lacks_resources(appearance, 0) {
                self.taint_dict(resources)?;
            }
        }
        Ok(())
    }

    /// Alguna apariencia no trae recursos propios (podría usar los de la página).
    fn lacks_resources(&self, object: &'a Object, depth: usize) -> bool {
        match self.resolve(object) {
            Some(Object::Stream(stream)) => !stream.dict.has(b"Resources"),
            Some(Object::Dictionary(states)) if depth < 2 => states
                .iter()
                .any(|(_, state)| self.lacks_resources(state, depth + 1)),
            _ => false,
        }
    }

    /// El contenido sin filtros, contado en los topes. Se deja de medir si no se puede saber cuál
    /// es, no cabe en `limit` o ya se ha descomprimido demasiado.
    fn decode(&mut self, stream: &'a Stream, limit: usize) -> Result<Cow<'a, [u8]>, Stop> {
        self.ctx.check()?;
        let decoded = plain(stream, limit).ok_or(Stop::GiveUp)?;
        self.decoded += decoded.len();
        if self.decoded > MAX_DECODED {
            return Err(Stop::GiveUp);
        }
        Ok(decoded)
    }

    /// El contenido de la página: sus flujos seguidos.
    fn page_content(&mut self, page: &'a Dictionary) -> Result<Content, Stop> {
        let mut bytes = Vec::new();
        let parts: Vec<&Object> = match page.get(b"Contents") {
            Err(_) => Vec::new(),
            Ok(contents) => match self.resolve(contents) {
                Some(Object::Array(items)) => items.iter().collect(),
                _ => vec![contents],
            },
        };
        for part in parts {
            self.step(1)?;
            let Some(Object::Stream(stream)) = self.resolve(part) else {
                return Err(Stop::GiveUp);
            };
            let decoded = self.decode(stream, MAX_CONTENT.saturating_sub(bytes.len()))?;
            bytes.extend_from_slice(&decoded);
            bytes.push(b'\n');
        }
        parse(&bytes, MAX_PAGE_OPS).ok_or(Stop::GiveUp)
    }

    /// El contenido de un formulario o patrón, que se lee una sola vez.
    fn stream_content(&mut self, id: ObjectId, stream: &'a Stream) -> Result<Rc<Content>, Stop> {
        if let Some(content) = self.parsed.get(&id) {
            return Ok(Rc::clone(content));
        }
        let bytes = self.decode(stream, MAX_CONTENT)?;
        let content = parse(&bytes, MAX_KEPT_OPS - self.kept).ok_or(Stop::GiveUp)?;
        self.kept += content.ops.len();
        let content = Rc::new(content);
        self.parsed.insert(id, Rc::clone(&content));
        Ok(content)
    }

    /// Recorre `content`, que empieza con la matriz `base` y nombra lo de `resources`.
    fn walk(
        &mut self,
        content: &Content,
        resources: &'a Dictionary,
        base: Matrix,
        depth: usize,
    ) -> Walk {
        if depth > MAX_DEPTH {
            return Err(Stop::GiveUp);
        }
        self.step(1)?;
        if !content.sure {
            // Lo que no se ha leído puede dibujar cualquier cosa de los suyos o de la página.
            self.taint_dict(resources)?;
            self.taint_dict(self.page_resources)?;
        }
        let xobjects = self.dict(resources.get(b"XObject").ok());
        let patterns = self.dict(resources.get(b"Pattern").ok());
        let mut current = base;
        let mut saved = Vec::new();
        for op in &content.ops {
            self.step(1)?;
            match op {
                Op::Save if saved.len() >= MAX_STATES => return Err(Stop::GiveUp),
                Op::Save => saved.push(current),
                // Como los visores: un `Q` de más no hace nada.
                Op::Restore => current = saved.pop().unwrap_or(current),
                Op::Transform(m) => current = concat(*m, current),
                Op::Draw(name) => {
                    let (id, stream) = xobjects
                        .and_then(|x| x.get(name).ok())
                        .and_then(|o| o.as_reference().ok())
                        .and_then(|id| match self.doc.get_object(id) {
                            Ok(Object::Stream(stream)) => Some((id, stream)),
                            _ => None,
                        })
                        // No se sabe qué se ha dibujado.
                        .ok_or(Stop::GiveUp)?;
                    self.draw(id, stream, resources, current, depth)?;
                }
                // Los patrones se miden aparte; aquí solo que sea de los recursos que se miran.
                Op::Paint(name) => {
                    if !patterns.is_some_and(|p| p.has(name)) {
                        return Err(Stop::GiveUp);
                    }
                }
            }
        }
        self.patterns(resources, base, depth)?;
        self.unmeasured(resources)
    }

    fn draw(
        &mut self,
        id: ObjectId,
        stream: &'a Stream,
        resources: &'a Dictionary,
        current: Matrix,
        depth: usize,
    ) -> Walk {
        match stream.dict.get(b"Subtype").and_then(Object::as_name) {
            Ok(b"Image") => {
                let width = current[0].hypot(current[1]);
                let height = current[2].hypot(current[3]);
                let page_long = self.page_long;
                let seen = self.uses.entry(id).or_default();
                if width.is_finite() && height.is_finite() {
                    seen.page_long = seen.page_long.max(page_long);
                    seen.width = seen.width.max(width);
                    seen.height = seen.height.max(height);
                } else {
                    seen.fixed = true;
                }
                Ok(())
            }
            Ok(b"Form") => self.nested(id, stream, resources, current, depth),
            // Sin `/Subtype` directo no se sabe qué hará el visor con ello.
            _ => Err(Stop::GiveUp),
        }
    }

    /// Un formulario o patrón: su `/Matrix` sobre `outer`, y sus recursos o los de quien lo usa.
    fn nested(
        &mut self,
        id: ObjectId,
        stream: &'a Stream,
        resources: &'a Dictionary,
        outer: Matrix,
        depth: usize,
    ) -> Walk {
        // Un patrón sin recursos propios se ve a sí mismo en los heredados.
        if self.active.contains(&id) {
            return Ok(());
        }
        let matrix = match stream.dict.get(b"Matrix") {
            Err(_) => IDENTITY,
            Ok(value) => match self.numbers::<6>(value) {
                Some([a, b, c, d, _, _]) => [a, b, c, d],
                None => return Err(Stop::GiveUp),
            },
        };
        let own = match stream.dict.get(b"Resources") {
            Err(_) => resources,
            Ok(value) => self.dict(Some(value)).ok_or(Stop::GiveUp)?,
        };
        let content = self.stream_content(id, stream)?;
        self.active.push(id);
        self.walk(&content, own, concat(matrix, outer), depth + 1)?;
        self.active.pop();
        Ok(())
    }

    /// Los patrones de mosaico de `resources` (estén en uso o no): su espacio es el del contenido
    /// que los nombra, no el del momento de pintar.
    fn patterns(&mut self, resources: &'a Dictionary, base: Matrix, depth: usize) -> Walk {
        let Some(patterns) = self.dict(resources.get(b"Pattern").ok()) else {
            return Ok(());
        };
        for (_, pattern) in patterns.iter() {
            self.step(1)?;
            let Ok(id) = pattern.as_reference() else {
                continue;
            };
            if let Ok(Object::Stream(stream)) = self.doc.get_object(id) {
                self.nested(id, stream, resources, base, depth)?;
            }
        }
        Ok(())
    }

    /// Lo que dibuja imágenes en un espacio que no se sigue: fuentes Type3 y máscaras suaves.
    fn unmeasured(&mut self, resources: &'a Dictionary) -> Walk {
        if let Some(fonts) = self.dict(resources.get(b"Font").ok()) {
            for (_, font) in fonts.iter() {
                self.step(1)?;
                let Some(dict) = self.dict(Some(font)) else {
                    continue;
                };
                if dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(&b"Type3"[..]) {
                    self.taint(font)?;
                    if !dict.has(b"Resources") {
                        self.taint_dict(resources)?;
                        self.taint_dict(self.page_resources)?;
                    }
                }
            }
        }
        if let Some(states) = self.dict(resources.get(b"ExtGState").ok()) {
            for (_, state) in states.iter() {
                self.step(1)?;
                let Some(dict) = self.dict(Some(state)) else {
                    continue;
                };
                let mask = self.dict(dict.get(b"SMask").ok());
                if mask.is_some() || dict.has(b"Font") {
                    self.taint(state)?;
                }
                let group = mask.and_then(|m| self.dict(m.get(b"G").ok()));
                if group.is_some_and(|g| !g.has(b"Resources")) {
                    self.taint_dict(resources)?;
                    self.taint_dict(self.page_resources)?;
                }
            }
        }
        Ok(())
    }

    /// Marca como fijo todo lo que se alcanza desde `object`.
    fn taint(&mut self, object: &'a Object) -> Walk {
        self.taint_all(vec![object])
    }

    fn taint_dict(&mut self, dict: &'a Dictionary) -> Walk {
        self.step(dict.len())?;
        self.taint_all(dict.iter().map(|(_, value)| value).collect())
    }

    fn taint_all(&mut self, mut pending: Vec<&'a Object>) -> Walk {
        // Sin subir por el árbol de páginas.
        fn below(dict: &Dictionary) -> impl Iterator<Item = &Object> {
            dict.iter()
                .filter(|(key, _)| !matches!(key.as_slice(), b"Parent" | b"P"))
                .map(|(_, value)| value)
        }
        while let Some(object) = pending.pop() {
            self.step(1)?;
            match object {
                Object::Reference(id) => {
                    if !self.tainted.insert(*id) {
                        continue;
                    }
                    let Ok(target) = self.doc.get_object(*id) else {
                        continue;
                    };
                    // También lo que no diga ser una imagen: su `/Subtype` puede ser indirecto.
                    if matches!(target, Object::Stream(_)) {
                        self.uses.entry(*id).or_default().fixed = true;
                    }
                    pending.push(target);
                }
                Object::Array(items) => pending.extend(items),
                Object::Dictionary(dict) => pending.extend(below(dict)),
                Object::Stream(stream) => pending.extend(below(&stream.dict)),
                _ => {}
            }
        }
        Ok(())
    }
}

// --- Descompresión --------------------------------------------------------------------------------

/// Los datos sin filtros, de como mucho `limit` bytes; `None` si no es seguro cuáles son: filtro o
/// parámetros indirectos o desconocidos, predictor, datos externos o comprimidos a medias. lopdf
/// devolvería en esos casos los bytes tal cual o solo el principio, sin avisar.
fn plain(stream: &Stream, limit: usize) -> Option<Cow<'_, [u8]>> {
    let dict = &stream.dict;
    if dict.has(b"F") || dict.has(b"FFilter") || !simple_parameters(dict) {
        return None;
    }
    let filters: Vec<&[u8]> = match dict.get(b"Filter") {
        Err(_) | Ok(Object::Null) => Vec::new(),
        Ok(Object::Name(name)) => vec![name],
        Ok(Object::Array(names)) if names.len() <= MAX_FILTERS => names
            .iter()
            .map(|n| n.as_name().ok())
            .collect::<Option<_>>()?,
        Ok(_) => return None,
    };
    let mut data = Cow::Borrowed(stream.content.as_slice());
    for filter in filters {
        data = Cow::Owned(match filter {
            b"FlateDecode" => inflate(&data, limit)?,
            b"ASCII85Decode" => text_filter(filter, &data, b"~>", limit)?,
            b"ASCIIHexDecode" => text_filter(filter, &data, b">", limit)?,
            _ => return None,
        });
    }
    (data.len() <= limit).then_some(data)
}

/// `/DecodeParms` sin nada que haya que deshacer: valores directos y sin predictor.
fn simple_parameters(dict: &Dictionary) -> bool {
    let simple = |params: &Object| match params {
        Object::Null => true,
        Object::Dictionary(params) => params.iter().all(|(key, value)| match value {
            Object::Integer(n) => key.as_slice() != b"Predictor" || *n == 1,
            Object::Boolean(_) => true,
            _ => false,
        }),
        _ => false,
    };
    match dict.get(b"DecodeParms") {
        Err(_) => true,
        Ok(Object::Array(items)) => items.iter().all(simple),
        Ok(params) => simple(params),
    }
}

/// Flate completo (hasta su final) y de como mucho `limit` bytes.
fn inflate(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut inflater = Decompress::new(true);
    let mut out = Vec::new();
    loop {
        if out.len() == out.capacity() {
            if out.len() > limit {
                return None;
            }
            out.reserve_exact(out.len().max(32 << 10).min(limit + 1 - out.len()));
        }
        let read = inflater.total_in();
        let written = inflater.total_out();
        let rest = data.get(usize::try_from(read).ok()?..)?;
        let status = inflater
            .decompress_vec(rest, &mut out, FlushDecompress::None)
            .ok()?;
        if status == Status::StreamEnd {
            return (out.len() <= limit).then_some(out);
        }
        // Sin avanzar: faltan datos.
        if inflater.total_in() == read && inflater.total_out() == written {
            return None;
        }
    }
}

/// `ASCII85Decode` o `ASCIIHexDecode` con su marca de final.
fn text_filter(filter: &[u8], data: &[u8], end: &[u8], limit: usize) -> Option<Vec<u8>> {
    if !data.trim_ascii_end().ends_with(end) {
        return None;
    }
    let mut dict = Dictionary::new();
    dict.set("Filter", Object::Name(filter.to_vec()));
    Stream::new(dict, data.to_vec())
        .get_plain_content_with_limit(limit)
        .ok()
}

/// `m` aplicada antes que `current` (como `cm`).
fn concat(m: Matrix, current: Matrix) -> Matrix {
    [
        m[0] * current[0] + m[1] * current[2],
        m[0] * current[1] + m[1] * current[3],
        m[2] * current[0] + m[3] * current[2],
        m[2] * current[1] + m[3] * current[3],
    ]
}

// --- Lectura del contenido ---------------------------------------------------------------------

/// Un operando, sin copiar nada del contenido.
#[derive(Debug, Clone, Copy)]
enum Operand<'a> {
    Number(f64),
    Name(&'a [u8]),
    Other,
}

/// Los últimos operandos: ningún operador que se mire usa más de seis.
#[derive(Default)]
struct Operands<'a> {
    last: [Option<Operand<'a>>; 6],
}

impl<'a> Operands<'a> {
    fn push(&mut self, operand: Operand<'a>) {
        self.last.rotate_left(1);
        self.last[5] = Some(operand);
    }

    fn clear(&mut self) {
        self.last = [None; 6];
    }

    /// El nombre que va justo antes del operador.
    fn name(&self) -> Option<Vec<u8>> {
        match self.last[5] {
            Some(Operand::Name(raw)) => Some(name(raw)),
            _ => None,
        }
    }

    /// La parte lineal de los seis números de `cm`.
    fn matrix(&self) -> Option<Matrix> {
        let mut numbers = [0.0; 6];
        for (slot, operand) in numbers.iter_mut().zip(self.last) {
            match operand {
                Some(Operand::Number(n)) => *slot = n,
                _ => return None,
            }
        }
        let [a, b, c, d, _, _] = numbers;
        Some([a, b, c, d])
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, 0 | b'\t' | b'\n' | 0x0C | b'\r' | b' ')
}

fn is_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// El final de la palabra que empieza en `at`.
fn word_end(bytes: &[u8], at: usize) -> usize {
    bytes[at..]
        .iter()
        .position(|&b| is_space(b) || is_delimiter(b))
        .map_or(bytes.len(), |n| at + n)
}

/// El nombre con sus `#xx` resueltos.
fn name(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        let escaped = raw
            .get(at + 1..at + 3)
            .filter(|_| raw[at] == b'#')
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(raw[at]);
                at += 1;
            }
        }
    }
    out
}

/// La posición tras la cadena literal que empieza en `at` (en el `(`); `None` si no se cierra.
fn skip_string(bytes: &[u8], mut at: usize) -> Option<usize> {
    let mut depth = 0usize;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// La posición tras el `EI` de los datos de una imagen en línea que empiezan en `at`.
fn skip_inline_data(bytes: &[u8], at: usize) -> Option<usize> {
    (at + 1..bytes.len().saturating_sub(1))
        .find(|&i| {
            &bytes[i..i + 2] == b"EI"
                && is_space(bytes[i - 1])
                && bytes
                    .get(i + 2)
                    .is_none_or(|&b| is_space(b) || is_delimiter(b))
        })
        .map(|i| i + 2)
}

/// Saca los operadores que cambian dónde se dibuja. Ante cualquier duda, `sure: false`; `None` si
/// hay más de `max_ops`.
fn parse(bytes: &[u8], max_ops: usize) -> Option<Content> {
    let mut ops = Vec::new();
    let mut operands = Operands::default();
    let mut sure = true;
    let mut at = 0;
    while at < bytes.len() {
        if ops.len() > max_ops {
            return None;
        }
        let b = bytes[at];
        match b {
            _ if is_space(b) => at += 1,
            b'%' => {
                at = bytes[at..]
                    .iter()
                    .position(|&b| b == b'\n' || b == b'\r')
                    .map_or(bytes.len(), |n| at + n);
            }
            b'(' => {
                operands.push(Operand::Other);
                at = skip_string(bytes, at).unwrap_or_else(|| {
                    sure = false;
                    bytes.len()
                });
            }
            b'<' if bytes.get(at + 1) != Some(&b'<') => {
                operands.push(Operand::Other);
                match bytes[at..].iter().position(|&b| b == b'>') {
                    Some(n) => at += n + 1,
                    None => {
                        sure = false;
                        at = bytes.len();
                    }
                }
            }
            b'<' | b'>' => at += if bytes.get(at + 1) == Some(&b) { 2 } else { 1 },
            b'[' | b']' | b'{' | b'}' | b')' => at += 1,
            b'/' => {
                let end = word_end(bytes, at + 1);
                let raw = &bytes[at + 1..end];
                // `#xx` ocupa tres bytes por cada uno del nombre.
                sure &= raw.len() <= 3 * MAX_NAME;
                operands.push(Operand::Name(&raw[..raw.len().min(3 * MAX_NAME)]));
                at = end;
            }
            _ => {
                let end = word_end(bytes, at);
                let word = &bytes[at..end];
                at = end;
                if b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.') {
                    match std::str::from_utf8(word).ok().and_then(|w| w.parse().ok()) {
                        Some(number) => operands.push(Operand::Number(number)),
                        None => {
                            sure = false;
                            operands.push(Operand::Other);
                        }
                    }
                    continue;
                }
                match word {
                    b"true" | b"false" | b"null" => {
                        operands.push(Operand::Other);
                        continue;
                    }
                    b"q" => ops.push(Op::Save),
                    b"Q" => ops.push(Op::Restore),
                    b"cm" => match operands.matrix() {
                        Some(m) => ops.push(Op::Transform(m)),
                        None => sure = false,
                    },
                    b"Do" => match operands.name() {
                        Some(name) => ops.push(Op::Draw(name)),
                        None => sure = false,
                    },
                    b"scn" | b"SCN" => ops.extend(operands.name().map(Op::Paint)),
                    // Dónde acaban los datos binarios es una suposición.
                    b"ID" => {
                        sure = false;
                        at = skip_inline_data(bytes, at).unwrap_or(bytes.len());
                    }
                    _ => {}
                }
                operands.clear();
            }
        }
    }
    (ops.len() <= max_ops).then_some(Content { ops, sure })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lopdf::dictionary;

    use super::*;

    fn draw(name: &str) -> Op {
        Op::Draw(name.as_bytes().to_vec())
    }

    #[test]
    fn reads_only_what_moves_or_draws() {
        let content = parse(
            b"q % /No Do\n2 0 0 3 4 5 cm (texto \\) /No Do (anidado)) Tj <2f4e6f20446f> Tj \
              /P <</MCID 0 /N (x)>> BDC [(a)-3(b)] TJ /Im#201 Do EMC 0.5 /P0 scn 1 0 0 RG Q",
            100,
        )
        .unwrap();

        assert!(content.sure);
        assert_eq!(
            content.ops,
            [
                Op::Save,
                Op::Transform([2.0, 0.0, 0.0, 3.0]),
                draw("Im 1"),
                Op::Paint(b"P0".to_vec()),
                Op::Restore
            ]
        );
    }

    #[test]
    fn doubts_are_reported() {
        for bytes in [
            &b"(sin cerrar /A Do"[..],
            b"<0a",
            b"1 0 0 cm",
            b"1 0 0 1-2 0 0 cm",
            b"Do",
            b"BI /W 1 /H 1 ID x EI /A Do",
        ] {
            let content = parse(bytes, 100).unwrap();
            assert!(!content.sure, "{}", String::from_utf8_lossy(bytes));
        }
        // Lo que sigue a la imagen en línea se sigue leyendo.
        let content = parse(b"BI ID (( EI /A Do", 100).unwrap();
        assert_eq!(content.ops, [draw("A")]);
    }

    #[test]
    fn stops_at_the_operator_limit() {
        assert!(parse(b"q q q", 3).is_some());
        assert!(parse(b"q q q q", 3).is_none());
        assert!(parse(&b"q ".repeat(1000), 3).is_none());
    }

    /// Un documento de `pages` páginas que comparten el contenido `content` y dibujan `forms`
    /// formularios con ese mismo contenido.
    fn document(pages: usize, content: &[u8], forms: usize) -> Document {
        let mut doc = Document::with_version("1.7");
        let tree = doc.new_object_id();
        let mut xobjects = Dictionary::new();
        let mut draws = String::new();
        for n in 0..forms {
            let form = doc.add_object(Stream::new(
                dictionary! { "Subtype" => "Form" },
                content.to_vec(),
            ));
            xobjects.set(format!("F{n}"), form);
            draws.push_str(&format!("/F{n} Do "));
        }
        let page_content = if forms == 0 {
            content.to_vec()
        } else {
            draws.into_bytes()
        };
        let shared = doc.add_object(Stream::new(Dictionary::new(), page_content));
        let kids: Vec<Object> = (0..pages)
            .map(|_| {
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => tree, "Contents" => shared,
                    "Resources" => dictionary! { "XObject" => xobjects.clone() },
                })
                .into()
            })
            .collect();
        let count = i64::try_from(pages).unwrap();
        doc.objects.insert(
            tree,
            dictionary! { "Type" => "Pages", "Count" => count, "Kids" => kids }.into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        doc.trailer.set("Root", catalog);
        doc
    }

    #[test]
    fn page_operators_do_not_add_up_but_kept_ones_do() {
        let gave_up = |doc: &Document| {
            let ctx = JobCtx::for_test(sp_core::CancelToken::new());
            find(doc, &ctx).unwrap().gave_up
        };
        // 1500 páginas corrientes: más de un millón de operadores, ninguno guardado.
        assert!(!gave_up(&document(1500, &b"q Q ".repeat(400), 0)));
        // Una sola página que pasa de su tope.
        assert!(gave_up(&document(1, &b"q Q ".repeat(600_000), 0)));
        // Dos formularios, que sí se guardan, y que juntos pasan.
        assert!(!gave_up(&document(1, &b"q Q ".repeat(300_000), 1)));
        assert!(gave_up(&document(1, &b"q Q ".repeat(300_000), 2)));
    }

    #[test]
    fn only_complete_and_bounded_streams_are_decoded() {
        use std::io::Write as _;

        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(&b"q Q ".repeat(10_000)).unwrap();
        let data = z.finish().unwrap();

        assert_eq!(inflate(&data, 40_000).map(|d| d.len()), Some(40_000));
        assert_eq!(inflate(&data, 39_999), None);
        assert_eq!(inflate(&data[..data.len() / 2], 1 << 20), None);
        assert_eq!(inflate(b"nada", 1 << 20), None);
    }

    #[test]
    fn cancelling_stops_the_walk_inside_a_page() {
        let cancel = sp_core::CancelToken::new();
        let ctx = JobCtx::for_test(cancel.clone());
        let doc = Document::new();
        let mut walker = Walker {
            doc: &doc,
            ctx: &ctx,
            uses: HashMap::new(),
            parsed: HashMap::new(),
            tainted: HashSet::new(),
            active: Vec::new(),
            page_resources: empty(),
            page_long: 1.0,
            decoded: 0,
            kept: 0,
            steps: 0,
        };
        let content = parse(&b"q Q ".repeat(CHECK_EVERY), MAX_PAGE_OPS).unwrap();
        cancel.cancel();

        let stopped = walker.walk(&content, empty(), IDENTITY, 0);

        assert!(matches!(stopped, Err(Stop::Failed(_))));
        assert!(walker.steps <= CHECK_EVERY);
    }
}
