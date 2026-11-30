//! Poner contenido nuevo encima de las páginas con `qpdf --overlay`, sin que lopdf toque el
//! documento del usuario: lo que se añade va en un PDF aparte, con una página por destino.
//!
//! Comprobado con qpdf 12.4.2:
//! - qpdf convierte la página de destino y la de superposición en dos formularios y los dibuja uno
//!   tras otro, así que lo que la página deje a medias (`q`, `cm`, recortes) no afecta a lo nuevo.
//!   Anotaciones, marcadores y cifrado se conservan; lo que comparten las páginas superpuestas
//!   (imágenes, fuentes) se copia una sola vez;
//! - la página superpuesta se encaja en el `TrimBox` del destino (si no hay, `CropBox`, y si no,
//!   `MediaBox`) tal como se ve: tiene en cuenta `/Rotate` (propio o heredado) y `/UserUnit`. La
//!   reduce si sobra, pero no la amplía, así que tiene que medir justo eso, en puntos;
//! - **el formulario de la página de destino se recorta a esa misma caja**: lo que se ve fuera de
//!   un `TrimBox` pequeño desaparecería. Por eso, mientras se superpone, el `TrimBox` es el
//!   `MediaBox` y después se devuelve el que había;
//! - qpdf no gira lo que no es un múltiplo entero de 90 (un visor sí puede): esas páginas se
//!   rechazan.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sp_core::{ErrorCode, SpError, SpResult};
use sp_organize::{parse_ranges, path_text};

use crate::job::Job;
use crate::objects::{Objects, RawObjects, rewrite, unreviewable};

/// Lado mínimo, en unidades del PDF, de lo que se ve de una página.
const MIN_SIDE: f64 = 1.0;
/// Antepasados que se siguen buscando lo heredado (por si hay un ciclo).
const MAX_DEPTH: usize = 64;

/// Aviso para cuando [`Boxes::tagged`]: la página pasa a ser un formulario y las etiquetas
/// apuntaban a su contenido.
pub(crate) const TAGGED: &str = "El PDF tenía etiquetas de accesibilidad: en las páginas modificadas pueden dejar de funcionar en la copia.";

/// `[x0, y0, x1, y1]` con `x0 <= x1` e `y0 <= y1`.
pub(crate) type Rect = [f64; 4];

/// Sobre qué zona de la página se coloca lo nuevo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reference {
    /// `TrimBox` (lo que queda tras cortar) dentro de lo que se ve: numerar y marca de agua.
    Trim,
    /// Lo que enseña un visor, `CropBox ∩ MediaBox`: lo que el usuario coloca sobre la página.
    Viewer,
}

/// La zona de una página donde se puede poner algo, tal como se ve.
pub(crate) struct VisibleBox {
    /// Página, base 1.
    pub page: u32,
    /// Ancho y alto en puntos de la zona de [`Reference`], ya girada. Con [`Reference::Trim`] es
    /// `TrimBox`, si no `CropBox`, si no `MediaBox`, y siempre dentro de lo que enseña un visor.
    pub width: f32,
    pub height: f32,
    /// Puntos por unidad de la página (`/UserUnit`).
    pub unit: f32,
    /// Tamaño de la página de superposición: el `MediaBox` como se ve.
    sheet: (f32, f32),
    /// Dónde empieza la zona dentro de ella.
    offset: (f32, f32),
    object: String,
    /// El `MediaBox`, si hay que ponerlo de `TrimBox` mientras se superpone.
    override_trim: Option<Rect>,
    /// El `TrimBox` que tenía la página.
    trim: Option<Value>,
}

/// Las páginas en las que se va a superponer algo.
pub(crate) struct Boxes {
    pub pages: Vec<VisibleBox>,
    /// El documento tiene estructura de accesibilidad.
    pub tagged: bool,
    objects: Objects,
}

/// Lo que va encima de una página.
pub(crate) struct StampPage {
    /// Página de destino, base 1.
    pub target: u32,
    /// Operadores sobre la zona visible: el origen es su esquina inferior izquierda tal como se
    /// ve y mide [`VisibleBox::width`] × [`VisibleBox::height`] puntos. Lo que se salga se recorta.
    pub content: Vec<u8>,
}

/// Lo que usan los operadores. Los objetos (fuentes, imágenes, estados gráficos) se añaden a
/// `doc` y se nombran en `resources`, que comparten todas las páginas: cada uno se guarda una vez.
pub(crate) struct Overlay {
    pub doc: Document,
    pub resources: Dictionary,
}

impl Overlay {
    pub fn new() -> Self {
        Self {
            doc: Document::with_version("1.7"),
            resources: Dictionary::new(),
        }
    }
}

#[derive(Deserialize)]
struct Report {
    pages: Vec<PageRef>,
    qpdf: RawObjects,
}

#[derive(Deserialize)]
struct PageRef {
    object: String,
}

/// Las páginas pedidas (`None` = todas las del documento, que tiene `pages`), en su orden y una
/// sola vez: como las quieren [`visible_boxes`] y [`apply_overlay`].
///
/// # Errors
/// Los de [`parse_ranges`]; `NoPages` si no queda ninguna.
pub(crate) fn selected_pages(ranges: Option<&str>, pages: u32) -> SpResult<Vec<u32>> {
    let selected = match ranges {
        None => (1..=pages).collect(),
        Some(text) => {
            let mut chosen = parse_ranges(text, pages)?;
            chosen.sort_unstable();
            chosen.dedup();
            chosen
        }
    };
    if selected.is_empty() {
        return Err(SpError::new(ErrorCode::NoPages));
    }
    Ok(selected)
}

/// Los objetos y la referencia de cada página, en orden.
pub(crate) fn read(
    job: &mut Job<'_>,
    source: &str,
    password: Option<&str>,
) -> SpResult<(Objects, Vec<String>)> {
    let report = job
        .json::<Report>(source, password, &["--json-key=pages", "--json-key=qpdf"])?
        .ok_or_else(unreviewable)?;
    let pages = report.pages.into_iter().map(|p| p.object).collect();
    Ok((Objects::new(report.qpdf), pages))
}

/// El diccionario de la página `number` (base 1) y su referencia.
pub(crate) fn page<'a>(
    objects: &'a Objects,
    refs: &[String],
    number: u32,
) -> SpResult<(String, &'a Value)> {
    let reference = usize::try_from(number)
        .ok()
        .and_then(|n| refs.get(n.checked_sub(1)?));
    reference
        .and_then(|r| Some((r.clone(), objects.all.get(r)?.as_ref()?)))
        .ok_or_else(unreviewable)
}

/// Las zonas visibles de las páginas `targets` (base 1) de `input`, en ese orden.
///
/// # Errors
/// `Unsupported` si alguna no tiene nada visible, o su giro o su escala no son válidos;
/// `InvalidOutput` si no se puede leer la estructura; los de [`sp_organize::Qpdf::run`].
pub(crate) fn visible_boxes(
    job: &mut Job<'_>,
    input: &str,
    password: Option<&str>,
    targets: &[u32],
    reference: Reference,
) -> SpResult<Boxes> {
    let (objects, refs) = read(job, input, password)?;
    let pages = targets
        .iter()
        .map(|&number| {
            let (object, dict) = page(&objects, &refs, number)?;
            visible_box(&objects, number, object, dict, reference)
        })
        .collect::<SpResult<_>>()?;
    let catalog = objects.get(&objects.trailer, "/Root");
    let tagged = !objects.get(catalog, "/StructTreeRoot").is_null();
    Ok(Boxes {
        pages,
        tagged,
        objects,
    })
}

/// `key` en la página o en sus antepasados.
pub(crate) fn inherited<'a>(objects: &'a Objects, page: &'a Value, key: &str) -> &'a Value {
    let mut node = page;
    for _ in 0..MAX_DEPTH {
        let value = objects.get(node, key);
        let parent = objects.get(node, "/Parent");
        if !value.is_null() || parent.is_null() {
            return value;
        }
        node = parent;
    }
    &Value::Null
}

pub(crate) fn rectangle(objects: &Objects, value: &Value) -> Option<Rect> {
    let numbers: Vec<f64> = objects
        .resolve(value)
        .as_array()?
        .iter()
        .map(|v| objects.resolve(v).as_f64())
        .collect::<Option<_>>()?;
    let [a, b, c, d] = numbers[..] else {
        return None;
    };
    Some([a.min(c), b.min(d), a.max(c), b.max(d)])
}

/// La parte común, si tiene un tamaño que se vea.
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let common = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (common[2] - common[0] >= MIN_SIDE && common[3] - common[1] >= MIN_SIDE).then_some(common)
}

/// Lo que enseña un visor de una página: el `MediaBox`, su parte visible (`CropBox ∩ MediaBox`) y
/// el giro en grados (0, 90, 180 o 270).
#[derive(Clone)]
pub(crate) struct View {
    pub media: Rect,
    pub shown: Rect,
    pub turn: i64,
}

fn refuse_page(number: u32, why: &str) -> SpError {
    SpError::with_user_detail(
        ErrorCode::Unsupported,
        format!("La página {number} {why}: no se generó ninguna copia."),
    )
}

/// # Errors
/// `Unsupported` si no tiene nada visible o su giro no es de cuartos de vuelta.
pub(crate) fn view(objects: &Objects, number: u32, page: &Value) -> SpResult<View> {
    let invisible = || refuse_page(number, "no tiene ninguna zona visible");
    let media = rectangle(objects, inherited(objects, page, "/MediaBox")).ok_or_else(invisible)?;
    let crop = inherited(objects, page, "/CropBox");
    // Lo que enseña un visor.
    let shown =
        intersect(rectangle(objects, crop).unwrap_or(media), media).ok_or_else(invisible)?;
    let rotate = inherited(objects, page, "/Rotate");
    let turn = if rotate.is_null() {
        0
    } else {
        rotate
            .as_i64()
            .filter(|r| r % 90 == 0)
            .ok_or_else(|| refuse_page(number, "tiene un giro que no es de cuartos de vuelta"))?
            .rem_euclid(360)
    };
    Ok(View { media, shown, turn })
}

fn visible_box(
    objects: &Objects,
    number: u32,
    object: String,
    page: &Value,
    reference: Reference,
) -> SpResult<VisibleBox> {
    let refuse = |why: &str| refuse_page(number, why);
    let View { media, shown, turn } = view(objects, number, page)?;
    let crop = inherited(objects, page, "/CropBox");
    // `TrimBox` no se hereda.
    let trim = Some(objects.get(page, "/TrimBox")).filter(|t| !t.is_null());
    let area = match reference {
        Reference::Trim => trim
            .and_then(|t| rectangle(objects, t))
            .and_then(|t| intersect(t, shown))
            .unwrap_or(shown),
        Reference::Viewer => shown,
    };

    let unit = objects.get(page, "/UserUnit");
    let unit = if unit.is_null() {
        1.0
    } else {
        unit.as_f64()
            .filter(|u| u.is_finite() && *u > 0.0)
            .ok_or_else(|| refuse("tiene una escala no válida"))?
    };

    // Sobre la página como se ve (girada en el sentido del reloj, origen abajo a la izquierda):
    // tamaño de la hoja, dónde empieza la zona y cuánto mide.
    let [x0, y0, x1, y1] = media;
    let [a0, b0, a1, b1] = area;
    let (sheet, offset, size) = match turn {
        90 => ((y1 - y0, x1 - x0), (b0 - y0, x1 - a1), (b1 - b0, a1 - a0)),
        180 => ((x1 - x0, y1 - y0), (x1 - a1, y1 - b1), (a1 - a0, b1 - b0)),
        270 => ((y1 - y0, x1 - x0), (y1 - b1, a0 - x0), (b1 - b0, a1 - a0)),
        _ => ((x1 - x0, y1 - y0), (a0 - x0, b0 - y0), (a1 - a0, b1 - b0)),
    };
    let points = |(a, b): (f64, f64)| ((a * unit) as f32, (b * unit) as f32);
    let (width, height) = points(size);

    // La caja en la que qpdf encaja y recorta la página.
    let used = match trim {
        Some(trim) => rectangle(objects, trim),
        None if crop.is_null() => Some(media),
        None => rectangle(objects, crop),
    };
    Ok(VisibleBox {
        page: number,
        width,
        height,
        unit: unit as f32,
        sheet: points(sheet),
        offset: points(offset),
        object,
        override_trim: (used != Some(media)).then_some(media),
        trim: trim.map(|t| match t.as_array() {
            // Con los números a la vista: las referencias cambian al reescribir.
            Some(items) => items.iter().map(|v| objects.resolve(v).clone()).collect(),
            None => t.clone(),
        }),
    })
}

/// Escribe en `out` una copia de `input` con `pages` encima. `boxes` son las de [`visible_boxes`]
/// para esas mismas páginas, en orden creciente y sin repetir; `password` es la de `input`, cuyo
/// cifrado conserva la copia.
///
/// # Errors
/// `InvalidOutput` si no se puede leer la estructura; `Io`; los de [`sp_organize::Qpdf::run`].
pub(crate) fn apply_overlay(
    job: &mut Job<'_>,
    input: &str,
    password: Option<&str>,
    boxes: &Boxes,
    overlay: Overlay,
    pages: &[StampPage],
    out: &Path,
) -> SpResult<()> {
    let matched = !pages.is_empty()
        && pages.len() == boxes.pages.len()
        && pages
            .iter()
            .zip(&boxes.pages)
            .all(|(p, b)| p.target == b.page)
        && pages.windows(2).all(|w| w[0].target < w[1].target);
    if !matched {
        return Err(SpError::with_detail(
            ErrorCode::EngineFailed,
            "superposición mal formada",
        ));
    }
    let sheets = job.work.path().join("superposicion.pdf");
    write_sheets(overlay, &boxes.pages, pages, &sheets)?;
    job.ctx.check()?;

    let changes: Map<String, Value> = boxes
        .pages
        .iter()
        .filter_map(|b| {
            let media = b.override_trim?;
            let dict = boxes.objects.all.get(&b.object)?.as_ref()?;
            Some(with_trim(&b.object, dict, Some(json!(media))))
        })
        .collect();
    let restore = !changes.is_empty();
    let middle = job.work.path().join("superpuesto.pdf");
    let targets: Vec<String> = pages.iter().map(|p| p.target.to_string()).collect();
    let options = [
        "--overlay".to_owned(),
        path_text(&sheets)?.to_owned(),
        "--from=1-z".to_owned(),
        format!("--to={}", targets.join(",")),
        "--".to_owned(),
    ];
    rewrite(
        job,
        input,
        password,
        boxes.objects.update(changes),
        &options,
        if restore { &middle } else { out },
    )?;
    // Si no se puede borrar, se va con el temporal.
    let _ = fs::remove_file(&sheets);

    if restore {
        // qpdf ha renumerado los objetos: se buscan otra vez por página.
        let middle_text = path_text(&middle)?;
        let (objects, refs) = read(job, middle_text, password)?;
        let mut changes = BTreeMap::new();
        for b in boxes.pages.iter().filter(|b| b.override_trim.is_some()) {
            let (object, dict) = page(&objects, &refs, b.page)?;
            let (key, value) = with_trim(&object, dict, b.trim.clone());
            changes.insert(key, value);
        }
        let update = objects.update(changes.into_iter().collect());
        rewrite(job, middle_text, password, update, &[], out)?;
        let _ = fs::remove_file(&middle);
    }
    Ok(())
}

/// El cambio que deja la página con ese `TrimBox`, o sin ninguno.
fn with_trim(object: &str, dict: &Value, trim: Option<Value>) -> (String, Value) {
    let mut dict = dict.clone();
    if let Some(map) = dict.as_object_mut() {
        match trim {
            Some(trim) => map.insert("/TrimBox".to_owned(), trim),
            None => map.remove("/TrimBox"),
        };
    }
    (format!("obj:{object}"), json!({ "value": dict }))
}

/// El PDF de superposición.
fn write_sheets(
    overlay: Overlay,
    boxes: &[VisibleBox],
    pages: &[StampPage],
    path: &Path,
) -> SpResult<()> {
    let Overlay { mut doc, resources } = overlay;
    let resources = doc.add_object(resources);
    let tree = doc.new_object_id();
    let kids: Vec<Object> = boxes
        .iter()
        .zip(pages)
        .map(|(b, stamp)| {
            let (x, y) = b.offset;
            let mut content = format!(
                "q 1 0 0 1 {x:.4} {y:.4} cm 0 0 {:.4} {:.4} re W n\n",
                b.width, b.height
            )
            .into_bytes();
            content.extend_from_slice(&stamp.content);
            content.extend_from_slice(b"\nQ");
            let content = doc.add_object(Stream::new(Dictionary::new(), content));
            let page = dictionary! {
                "Type" => "Page",
                "Parent" => tree,
                "MediaBox" => vec![0.into(), 0.into(), b.sheet.0.into(), b.sheet.1.into()],
                "Resources" => resources,
                "Contents" => content,
            };
            doc.add_object(page).into()
        })
        .collect();
    let count = i64::try_from(kids.len()).unwrap_or(i64::MAX);
    doc.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Count" => count, "Kids" => kids }.into(),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", catalog);
    doc.save(path)?;
    Ok(())
}
