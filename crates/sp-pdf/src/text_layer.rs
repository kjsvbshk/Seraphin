//! Capa de texto invisible sobre las páginas originales de un PDF, con lopdf: la página de solo
//! texto que produce Tesseract entra como un XObject de formulario, sin tocar ni recomprimir nada
//! de lo que ya había.
//!
//! El dibujo de la capa va **delante** del contenido original (dentro de su propio `q` … `Q`):
//! así parte del estado gráfico inicial y nada de lo que el original deje a medias (matriz,
//! recorte, `q` sin cerrar, `Q` de más, texto o imagen sin terminar) la mueve ni la esconde. Como
//! el texto es invisible, el orden de pintado no cambia la página.
//!
//! # Lo que no se conserva tal cual
//! El documento se reescribe entero. Los datos de los flujos van byte a byte, pero los números
//! reales de los diccionarios pasan por `f32` (lopdf) y pueden cambiar de cifras, como los lee
//! PDFium. Una firma digital deja de valer ([`LayeredPdf::is_signed`]).
//!
//! En una página que ya tenía unos pocos caracteres sobre una foto (menos de 20 con imágenes en
//! media página o más, decisión D6) el OCR puede reconocerlos otra vez: quedan duplicados al
//! extraer el texto.
//!
//! # Nada de pérdidas silenciosas
//! lopdf lee con manga ancha y puede dejar un flujo sin datos o saltarse un objeto sin decirlo:
//! [`LayeredPdf::load`] rechaza esos archivos. Quien guarda la copia debe además comparar cómo se
//! ve con el original.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::Write;
use std::path::Path;

use lopdf::xref::{XrefEntry, XrefRecovery, XrefType};
use lopdf::{
    DecompressError, Dictionary, Document, LoadOptions, Object, ObjectId, SaveOptions, Stream,
    dictionary,
};
use sp_core::{ErrorCode, SpError, SpResult};

/// Tope del PDF al que se le puede añadir la capa.
const MAX_INPUT: u64 = 512 << 20;
/// Tope del contenido descomprimido de la página de una capa.
const MAX_LAYER_CONTENT: usize = 64 << 20;
/// Topes de lo que lopdf carga de un archivo (que podría estar hecho para agotar la memoria):
/// objetos, y bytes de todos los flujos de objetos ya descomprimidos.
const LOAD_LIMITS: Budget = Budget {
    objects: 1_000_000,
    stream_bytes: 256 << 20,
    exceeded: false,
};
/// Profundidad máxima del árbol de páginas y de los objetos de una capa.
const MAX_DEPTH: usize = 64;
/// Nombre del XObject de la capa (con sufijo si la página ya lo usa).
const NAME: &str = "SpOcr";

/// Mensaje para un PDF cifrado: el OCR no los acepta.
pub const OCR_PROTECTED: &str = "El PDF está protegido con contraseña: quítasela primero \
                                 con «Desbloquear».";
const DAMAGED: &str = "No se pudo añadir la capa de texto a este PDF.";

/// Capa de texto de una página. Su `Debug` no muestra el PDF (lleva el texto dentro).
#[derive(Clone)]
pub struct TextLayer {
    /// Índice de la página (desde 0).
    pub page: usize,
    /// PDF de una página, del tamaño de la imagen reconocida (ya derecha), con texto invisible.
    pub pdf: Vec<u8>,
    /// Giro horario que se aplicó a la imagen de la página antes de reconocerla.
    pub rotation: u16,
}

impl fmt::Debug for TextLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextLayer")
            .field("page", &self.page)
            .field("pdf_bytes", &self.pdf.len())
            .field("rotation", &self.rotation)
            .finish()
    }
}

/// Matriz que lleva el espacio de una capa de `layer_w`×`layer_h` puntos (la página puesta
/// derecha) al de una página recortada a `crop` (`[x0, y0, x1, y1]`) que se ve girada
/// `page_rotate` grados y a la que además se giró `ocr_rotation` para leerla.
#[must_use]
pub fn layer_matrix(
    crop: [f32; 4],
    page_rotate: u16,
    ocr_rotation: u16,
    layer_w: f32,
    layer_h: f32,
) -> [f32; 6] {
    let [a, b, c, d, e, f] = match (page_rotate % 360 + ocr_rotation % 360) % 360 {
        90 => [0.0, 1.0, -1.0, 0.0, layer_h, 0.0],
        180 => [-1.0, 0.0, 0.0, -1.0, layer_w, layer_h],
        270 => [0.0, -1.0, 1.0, 0.0, 0.0, layer_w],
        _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    };
    [a, b, c, d, e + crop[0], f + crop[1]]
}

/// Escribe en `out` una copia de `input` con la capa de cada página de `layers`. El original solo
/// se lee.
///
/// # Errors
/// Los de [`LayeredPdf::load`], [`LayeredPdf::add_layer`] y [`LayeredPdf::save`].
pub fn add_text_layers(input: &Path, layers: &[TextLayer], out: &mut dyn Write) -> SpResult<()> {
    let mut pdf = LayeredPdf::load(input, None)?;
    for layer in layers {
        pdf.add_layer(layer)?;
    }
    pdf.save(out)
}

/// Un PDF cargado para añadirle capas de texto y guardarlo como copia.
pub struct LayeredPdf {
    doc: Document,
    pages: Vec<ObjectId>,
    /// Páginas (objetos) que ya llevan capa.
    done: HashSet<ObjectId>,
    /// El original usa flujos de objetos o xref en flujo: la copia también, para no crecer.
    compact: bool,
}

impl fmt::Debug for LayeredPdf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayeredPdf")
            .field("pages", &self.pages.len())
            .finish_non_exhaustive()
    }
}

impl LayeredPdf {
    /// Carga `input` y comprueba que se puede reescribir sin perder nada. Con `expected_pages`,
    /// además, que tiene esas páginas (las que ve quien las renderiza).
    ///
    /// # Errors
    /// `TooLarge` (más de 512 MiB, o demasiados objetos); `Unsupported` si está cifrado, aunque
    /// sea solo con contraseña de propietario; `CorruptPdf` si no se puede reescribir con
    /// fidelidad; `Io`.
    pub fn load(input: &Path, expected_pages: Option<usize>) -> SpResult<Self> {
        check_layer_input_size(std::fs::metadata(input)?.len())?;
        let doc = load_bounded(&std::fs::read(input)?, LOAD_LIMITS)?;
        // lopdf abre solo los que tienen la contraseña de usuario vacía: también se rechazan.
        if doc.was_encrypted() || doc.trailer.has(b"Encrypt") {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                OCR_PROTECTED,
            ));
        }
        // Una tabla rehecha a ojo puede traer objetos de menos o de una revisión vieja.
        if doc.xref_recovery == Some(XrefRecovery::Reconstructed) {
            return Err(damaged("tabla de referencias rehecha"));
        }
        if loses_objects(&doc) {
            return Err(damaged("hay objetos que no se pudieron leer"));
        }
        let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
        if expected_pages.is_some_and(|n| n != pages.len()) {
            return Err(damaged("no coincide el número de páginas"));
        }
        let compact = matches!(
            doc.reference_table.cross_reference_type,
            XrefType::CrossReferenceStream
        ) || doc
            .reference_table
            .entries
            .values()
            .any(|e| matches!(e, XrefEntry::Compressed { .. }));
        Ok(Self {
            doc,
            pages,
            done: HashSet::new(),
            compact,
        })
    }

    /// `true` si el documento está firmado: la marca `SigFlags` del formulario o algún campo de
    /// firma con valor.
    #[must_use]
    pub fn is_signed(&self) -> bool {
        is_signed(&self.doc)
    }

    /// Añade la capa a su página. Una página repetida en el árbol solo la recibe una vez.
    ///
    /// # Errors
    /// `CorruptPdf` si la página no existe o la capa no sirve.
    pub fn add_layer(&mut self, layer: &TextLayer) -> SpResult<()> {
        let page = *self
            .pages
            .get(layer.page)
            .ok_or_else(|| damaged("falta una página"))?;
        if self.done.insert(page) {
            add_layer(&mut self.doc, page, layer)?;
        }
        Ok(())
    }

    /// Los objetos, para quien además de añadir capas tenga que editarlos (comprimir). Valen las
    /// mismas garantías de carga; lo que se cambie y cómo se vea la copia es cosa suya.
    pub fn document_mut(&mut self) -> &mut Document {
        &mut self.doc
    }

    /// Escribe la copia en `out`.
    ///
    /// # Errors
    /// `Io`.
    pub fn save(mut self, out: &mut dyn Write) -> SpResult<()> {
        // Fuera lo propio del xref y de los flujos de objetos del original: se generan de nuevo.
        self.doc.objects.retain(|_, object| {
            !object
                .type_name()
                .is_ok_and(|t| matches!(t, b"ObjStm" | b"XRef" | b"Linearized"))
        });
        for key in [
            "Type",
            "W",
            "Index",
            "Filter",
            "DecodeParms",
            "Length",
            "Prev",
            "XRefStm",
        ] {
            self.doc.trailer.remove(key.as_bytes());
        }
        if self.compact {
            let options = SaveOptions::builder()
                .use_object_streams(true)
                .use_xref_streams(true)
                .max_objects_per_stream(1000)
                .compression_level(9)
                .build();
            self.doc.save_with_options(&mut &mut *out, options)?;
        } else {
            self.doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
            self.doc.save_to(&mut &mut *out)?;
        }
        out.flush()?;
        Ok(())
    }
}

/// Lo que le queda por cargar a lopdf.
#[derive(Debug, Clone, Copy)]
struct Budget {
    objects: usize,
    stream_bytes: usize,
    exceeded: bool,
}

impl Budget {
    /// Descuenta un objeto; `false` si ya no cabe.
    fn admit(&mut self, object: &Object) -> bool {
        let stream_bytes = match object {
            // Los flujos de objetos son lo único que lopdf descomprime al cargar (además del
            // xref): se miden antes de que lo haga.
            Object::Stream(s) if s.dict.has_type(b"ObjStm") => {
                match s.get_plain_content_with_limit(self.stream_bytes) {
                    Ok(content) => content.len(),
                    Err(lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded {
                        ..
                    })) => usize::MAX,
                    // Ilegible: lopdf tampoco lo abrirá, y lo que falte se detecta después.
                    Err(_) => 0,
                }
            }
            _ => 0,
        };
        let left = self
            .objects
            .checked_sub(1)
            .zip(self.stream_bytes.checked_sub(stream_bytes));
        match left {
            Some((objects, stream_bytes)) if !self.exceeded => {
                self.objects = objects;
                self.stream_bytes = stream_bytes;
                true
            }
            _ => {
                self.exceeded = true;
                false
            }
        }
    }
}

thread_local! {
    /// El filtro de lopdf es un `fn` sin estado; sin `rayon`, carga en el hilo que lo llama.
    static BUDGET: Cell<Budget> = const { Cell::new(LOAD_LIMITS) };
}

/// Filtro de carga: deja fuera lo que pase de los topes (y así no se descomprime).
fn within_budget(id: ObjectId, object: &mut Object) -> Option<(ObjectId, Object)> {
    let mut budget = BUDGET.get();
    let admitted = budget.admit(object);
    BUDGET.set(budget);
    // lopdf solo usa el objeto devuelto para los miembros de un flujo de objetos, que nunca son
    // flujos: de los flujos no hace falta copiar nada.
    admitted.then(|| match object {
        Object::Stream(_) => (id, Object::Null),
        other => (id, other.clone()),
    })
}

/// Carga el documento sin pasar de `limits`.
fn load_bounded(bytes: &[u8], limits: Budget) -> SpResult<Document> {
    BUDGET.set(limits);
    let options = LoadOptions {
        filter: Some(within_budget),
        ..LoadOptions::default()
    };
    let doc = Document::load_mem_with_options(bytes, options);
    if BUDGET.get().exceeded {
        return Err(SpError::with_detail(
            ErrorCode::TooLarge,
            "el PDF tiene demasiados objetos",
        ));
    }
    doc.map_err(damaged)
}

/// Ver [`LayeredPdf::is_signed`].
fn is_signed(doc: &Document) -> bool {
    let get = |dict: &'_ Dictionary, key: &[u8]| -> Option<Object> {
        let value = dict.get(key).ok()?;
        doc.dereference(value).ok().map(|(_, v)| v.clone())
    };
    let Some(Object::Dictionary(form)) = doc.catalog().ok().and_then(|c| get(c, b"AcroForm"))
    else {
        return false;
    };
    if get(&form, b"SigFlags").is_some_and(|f| f.as_i64().is_ok_and(|f| f & 1 != 0)) {
        return true;
    }
    // Campos y sus hijos; `/FT` se hereda.
    let mut seen = HashSet::new();
    let mut pending: Vec<(Object, bool)> = match get(&form, b"Fields") {
        Some(Object::Array(fields)) => fields.into_iter().map(|f| (f, false)).collect(),
        _ => return false,
    };
    while let Some((field, inherited_sig)) = pending.pop() {
        if let Object::Reference(id) = field
            && !seen.insert(id)
        {
            continue;
        }
        let Ok((_, Object::Dictionary(field))) = doc.dereference(&field) else {
            continue;
        };
        let sig = match field.get(b"FT").and_then(Object::as_name) {
            Ok(kind) => kind == b"Sig",
            Err(_) => inherited_sig,
        };
        if sig && get(field, b"V").is_some_and(|v| v != Object::Null) {
            return true;
        }
        if let Some(Object::Array(kids)) = get(field, b"Kids") {
            pending.extend(kids.into_iter().map(|k| (k, sig)));
        }
    }
    false
}

/// Comprueba que un PDF de `len` bytes no supera el tope para añadirle la capa.
///
/// # Errors
/// `TooLarge`.
pub fn check_layer_input_size(len: u64) -> SpResult<()> {
    if len > MAX_INPUT {
        return Err(SpError::with_detail(
            ErrorCode::TooLarge,
            "el PDF supera los 512 MiB",
        ));
    }
    Ok(())
}

/// La causa se descarta: podría llevar contenido del documento.
fn damaged<E>(_cause: E) -> SpError {
    SpError::with_user_detail(ErrorCode::CorruptPdf, DAMAGED)
}

/// `true` si algo alcanzable desde el trailer está en la tabla de referencias pero no se cargó
/// (lopdf salta lo que no entiende), un flujo que se quedó sin datos sin declarar `/Length 0`, o
/// un diccionario de flujo que lopdf leyó sin su flujo: guardar el documento lo perdería.
fn loses_objects(doc: &Document) -> bool {
    let mut seen = HashSet::new();
    let mut pending: Vec<&Object> = doc.trailer.iter().map(|(_, value)| value).collect();
    while let Some(object) = pending.pop() {
        match object {
            Object::Reference(id) => {
                if !seen.insert(*id) {
                    continue;
                }
                match doc.objects.get(id) {
                    Some(target) => pending.push(target),
                    // Una referencia a algo que el archivo no promete es válida (vale `null`).
                    None if promised(doc, *id) => return true,
                    None => {}
                }
            }
            Object::Array(items) => pending.extend(items),
            Object::Dictionary(dict) => {
                // `stream` sin fin de línea: lopdf se queda solo con el diccionario. Se delata por
                // `/Length` junto a `/Filter`, o por ser de un tipo que siempre es un flujo.
                let stream_only = dict.has(b"Filter")
                    || dict.has_type(b"Metadata")
                    || dict.has_type(b"EmbeddedFile");
                if dict.has(b"Length") && stream_only {
                    return true;
                }
                pending.extend(dict.iter().map(|(_, value)| value));
            }
            Object::Stream(stream) => {
                // Sin `/Length`, con uno sin resolver o que pasa del final, queda vacío.
                let empty_by_right = match stream.dict.get_deref(b"Length", doc) {
                    Ok(Object::Integer(len)) => *len == 0,
                    Ok(Object::Real(len)) => *len == 0.0,
                    _ => false,
                };
                if stream.content.is_empty() && !empty_by_right {
                    return true;
                }
                pending.extend(stream.dict.iter().map(|(_, value)| value));
            }
            _ => {}
        }
    }
    false
}

/// `true` si la tabla de referencias dice que el objeto existe.
fn promised(doc: &Document, (number, generation): ObjectId) -> bool {
    match doc.reference_table.get(number) {
        Some(&XrefEntry::Normal {
            offset,
            generation: listed,
        }) => offset > 0 && listed == generation,
        Some(XrefEntry::Compressed { .. }) => generation == 0,
        Some(XrefEntry::Free | XrefEntry::UnusableFree) | None => false,
    }
}

/// El valor de `key` en la página o en el primer antepasado que lo tenga, ya sin referencias.
fn inherited<'a>(doc: &'a Document, page: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut node = doc.get_dictionary(page).ok()?;
    for _ in 0..MAX_DEPTH {
        if let Ok(value) = node.get(key) {
            return doc.dereference(value).ok().map(|(_, value)| value);
        }
        let parent = node.get(b"Parent").and_then(Object::as_reference).ok()?;
        node = doc.get_dictionary(parent).ok()?;
    }
    None
}

/// Una caja `[x0, y0, x1, y1]` heredable, con las esquinas ordenadas; `None` si falta o no tiene
/// área.
fn page_box(doc: &Document, page: ObjectId, key: &[u8]) -> Option<[f32; 4]> {
    let items = inherited(doc, page, key)?.as_array().ok()?;
    let mut v = [0.0_f32; 4];
    if items.len() != v.len() {
        return None;
    }
    for (slot, item) in v.iter_mut().zip(items) {
        *slot = doc.dereference(item).ok()?.1.as_float().ok()?;
    }
    let r = [
        v[0].min(v[2]),
        v[1].min(v[3]),
        v[0].max(v[2]),
        v[1].max(v[3]),
    ];
    has_area(r).then_some(r)
}

fn has_area(r: [f32; 4]) -> bool {
    r.iter().all(|v| v.is_finite()) && r[2] > r[0] && r[3] > r[1]
}

/// La caja que PDFium renderiza: `CropBox` ∩ `MediaBox`.
fn visible_box(doc: &Document, page: ObjectId) -> [f32; 4] {
    // Sin `MediaBox`, PDFium toma carta.
    let media = page_box(doc, page, b"MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let Some(crop) = page_box(doc, page, b"CropBox") else {
        return media;
    };
    let both = [
        crop[0].max(media[0]),
        crop[1].max(media[1]),
        crop[2].min(media[2]),
        crop[3].min(media[3]),
    ];
    if has_area(both) { both } else { media }
}

/// `/Rotate` heredable como 0, 90, 180 o 270, con el mismo redondeo que PDFium.
fn page_rotation(doc: &Document, page: ObjectId) -> u16 {
    let degrees = inherited(doc, page, b"Rotate")
        .and_then(|value| value.as_float().ok())
        .unwrap_or(0.0) as i64;
    // Entre 0 y 3: cabe de sobra.
    ((degrees / 90).rem_euclid(4) * 90) as u16
}

/// La primera página de la capa como XObject de formulario dentro de `doc`, con su `MediaBox`.
fn import_form(doc: &mut Document, pdf: &[u8]) -> SpResult<(ObjectId, [f32; 4])> {
    let layer = Document::load_mem(pdf).map_err(damaged)?;
    let page = *layer
        .get_pages()
        .values()
        .next()
        .ok_or_else(|| damaged("capa sin páginas"))?;
    let media = page_box(&layer, page, b"MediaBox").ok_or_else(|| damaged("capa sin tamaño"))?;
    let content = layer
        .get_page_content_with_limit(page, MAX_LAYER_CONTENT)
        .map_err(damaged)?;
    let resources = match inherited(&layer, page, b"Resources") {
        Some(resources) => import(&layer, doc, resources, &mut HashMap::new(), 0)?,
        None => Object::Dictionary(Dictionary::new()),
    };
    let mut form = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => media.iter().map(|v| Object::Real(*v)).collect::<Vec<_>>(),
            "Resources" => resources,
        },
        content,
    );
    form.compress().map_err(damaged)?;
    let id = doc.try_add_object(form).map_err(damaged)?;
    Ok((id, media))
}

/// Copia `object` de `src` a `dst` con todo lo que referencia, con identificadores nuevos.
/// `copied` lleva lo ya copiado (y corta los ciclos).
fn import(
    src: &Document,
    dst: &mut Document,
    object: &Object,
    copied: &mut HashMap<ObjectId, ObjectId>,
    depth: usize,
) -> SpResult<Object> {
    if depth > MAX_DEPTH {
        return Err(damaged("capa demasiado anidada"));
    }
    let next = depth + 1;
    Ok(match object {
        Object::Reference(id) => {
            if let Some(new) = copied.get(id) {
                return Ok(Object::Reference(*new));
            }
            let new = dst.try_new_object_id().map_err(damaged)?;
            copied.insert(*id, new);
            let target = src.get_object(*id).map_err(damaged)?;
            let value = import(src, dst, target, copied, next)?;
            dst.objects.insert(new, value);
            Object::Reference(new)
        }
        Object::Array(items) => Object::Array(
            items
                .iter()
                .map(|item| import(src, dst, item, copied, next))
                .collect::<SpResult<_>>()?,
        ),
        Object::Dictionary(dict) => Object::Dictionary(import_dict(src, dst, dict, copied, next)?),
        Object::Stream(stream) => {
            let mut stream = stream.clone();
            stream.dict = import_dict(src, dst, &stream.dict, copied, next)?;
            Object::Stream(stream)
        }
        other => other.clone(),
    })
}

fn import_dict(
    src: &Document,
    dst: &mut Document,
    dict: &Dictionary,
    copied: &mut HashMap<ObjectId, ObjectId>,
    depth: usize,
) -> SpResult<Dictionary> {
    let mut out = Dictionary::new();
    for (key, value) in dict.iter() {
        out.set(key.clone(), import(src, dst, value, copied, depth)?);
    }
    Ok(out)
}

/// El diccionario que es `value` (directo o referenciado); vacío si no lo es.
fn owned_dict(doc: &Document, value: Option<&Object>) -> Dictionary {
    value
        .and_then(|value| doc.dereference(value).ok())
        .and_then(|(_, value)| value.as_dict().ok())
        .cloned()
        .unwrap_or_default()
}

/// Dibuja la capa en la página `page`. Solo cambia el diccionario de esa página: los recursos y
/// arrays que comparta con otras se copian.
fn add_layer(doc: &mut Document, page: ObjectId, layer: &TextLayer) -> SpResult<()> {
    let crop = visible_box(doc, page);
    let rotate = page_rotation(doc, page);
    let (form, media) = import_form(doc, &layer.pdf)?;

    // Tamaño que la página tiene puesta derecha: la capa se ajusta exactamente a él (Tesseract
    // redondea, y con resoluciones muy bajas usa otra).
    let (cw, ch) = (crop[2] - crop[0], crop[3] - crop[1]);
    let (w, h) = if (rotate + layer.rotation % 360).is_multiple_of(180) {
        (cw, ch)
    } else {
        (ch, cw)
    };
    let (sx, sy) = (w / (media[2] - media[0]), h / (media[3] - media[1]));
    let [a, b, c, d, e, f] = layer_matrix(crop, rotate, layer.rotation, w, h);
    let (a, b, c, d) = (a * sx, b * sx, c * sy, d * sy);
    let e = e - (a * media[0] + c * media[1]);
    let f = f - (b * media[0] + d * media[1]);

    // Copia propia de los recursos que la página ve (suyos o heredados).
    let mut resources = owned_dict(doc, inherited(doc, page, b"Resources"));
    let mut xobjects = owned_dict(doc, resources.get(b"XObject").ok());
    let name = std::iter::once(NAME.to_owned())
        .chain((1..).map(|n| format!("{NAME}{n}")))
        .find(|name| !xobjects.has(name.as_bytes()))
        .ok_or_else(|| damaged("sin nombre libre"))?;
    xobjects.set(name.as_str(), form);
    resources.set("XObject", xobjects);

    let draw = format!("q {a:.6} {b:.6} {c:.6} {d:.6} {e:.4} {f:.4} cm /{name} Do Q\n");
    let draw = doc
        .try_add_object(Stream::new(Dictionary::new(), draw.into_bytes()))
        .map_err(damaged)?;
    let mut contents = vec![Object::Reference(draw)];
    let dict = doc.get_dictionary(page).map_err(damaged)?;
    match dict.get(b"Contents") {
        // Puede ser un flujo o un array de flujos indirecto.
        Ok(Object::Reference(id)) => match doc.get_object(*id) {
            Ok(Object::Array(items)) => contents.extend(items.iter().cloned()),
            _ => contents.push(Object::Reference(*id)),
        },
        Ok(Object::Array(items)) => contents.extend(items.iter().cloned()),
        _ => {}
    }

    let dict = doc
        .get_object_mut(page)
        .and_then(Object::as_dict_mut)
        .map_err(damaged)?;
    dict.set("Contents", contents);
    dict.set("Resources", resources);
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Un PDF con un flujo de objetos (xref en flujo) y `extra` diccionarios.
    fn compact_pdf(extra: usize) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages = doc.add_object(dictionary! {
            "Type" => "Pages", "Kids" => Vec::<Object>::new(), "Count" => 0,
        });
        let many: Vec<Object> = (0..extra)
            .map(|i| doc.add_object(dictionary! { "N" => i as i64 }).into())
            .collect();
        let catalog = doc.add_object(dictionary! {
            "Type" => "Catalog", "Pages" => pages, "Extra" => many,
        });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_modern(&mut out).unwrap();
        out
    }

    #[test]
    fn loading_stops_at_the_object_and_stream_limits() {
        let bytes = compact_pdf(300);
        let limits = |objects, stream_bytes| Budget {
            objects,
            stream_bytes,
            exceeded: false,
        };
        assert!(load_bounded(&bytes, LOAD_LIMITS).is_ok());
        for tight in [limits(100, 1 << 20), limits(10_000, 64)] {
            let err = load_bounded(&bytes, tight).unwrap_err();
            assert_eq!(err.code, ErrorCode::TooLarge);
        }
        // El tope no se queda puesto para la siguiente carga.
        assert!(load_bounded(&bytes, LOAD_LIMITS).is_ok());
    }
}
